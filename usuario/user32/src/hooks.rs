//! Hooks (`SetWindowsHookEx`): functions of the program that see the messages of one of its threads
//! before the windows do. For all programs at once there are only the ones that see the keyboard
//! and the mouse before anyone else (`WH_KEYBOARD_LL` and `WH_MOUSE_LL`): the kernel asks those, in
//! the thread that installed them.

use crate::native::{
    LOW_KEY, LOW_MOUSE, Message, Point, error, operation, request, set_error, thread_id,
};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// What each one sees.
mod kind {
    /// What goes through the loop of a dialog box, a menu or a bar.
    pub const FILTER: i32 = -1;
    /// The same, and earlier. It is for all programs, but here only for the one that installs it.
    pub const SYSTEM_FILTER: i32 = 6;
    pub const KEYBOARD: i32 = 2;
    pub const GET_MESSAGE: i32 = 3;
    /// What is sent to windows, before they handle it.
    pub const SENT: i32 = 4;
    /// What happens to the windows, and may be prevented. Programs made with MFC find out with it
    /// about each window that they create.
    pub const WINDOWS: i32 = 5;
    pub const MOUSE: i32 = 7;
    /// The same as `SENT`, with what they have answered.
    pub const ANSWERED: i32 = 12;
    /// The keyboard and the mouse of all programs.
    pub const LOW_KEYBOARD: i32 = 13;
    pub const LOW_MOUSE: i32 = 14;
}

/// The first thing the function receives: whether the message is removed from the queue or only
/// peeked at.
const ACTION: i32 = 0;
const NO_REMOVE: i32 = 3;

pub type Procedure = unsafe extern "system" fn(i32, u64, u64) -> u64;

#[derive(Clone, Copy)]
struct Hook {
    handle: u64,
    kind: i32,
    thread: u32,
    procedure: Procedure,
}

struct Hooks {
    /// The last ones set, at the end: they are the first to find out.
    all: Vec<Hook>,
    /// Those running in each thread, nested in one another.
    running: BTreeMap<u32, Vec<Hook>>,
    next: u64,
}

static HOOKS: Lock<Hooks> = Lock::new(Hooks {
    all: Vec::new(),
    running: BTreeMap::new(),
    next: 0x1_0001,
});

/// How many are installed: almost always none, which avoids a search on every message.
static COUNT: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExW(
    kind: i32,
    procedure: Option<Procedure>,
    _module: u64,
    thread: u32,
) -> u64 {
    let own = thread_id();
    // The system-wide ones belong to the thread that installs them.
    let (is_known, thread) = match kind {
        kind::KEYBOARD
        | kind::GET_MESSAGE
        | kind::SENT
        | kind::WINDOWS
        | kind::MOUSE
        | kind::ANSWERED => (thread != 0, thread),
        kind::FILTER | kind::SYSTEM_FILTER => match thread {
            0 => (true, own),
            _ => (true, thread),
        },
        kind::LOW_KEYBOARD | kind::LOW_MOUSE => (thread == 0, own),
        _ => (false, thread),
    };
    let Some(procedure) = procedure.filter(|_| is_known) else {
        const INVALID_FILTER: u32 = 1427;
        set_error(match procedure {
            None => INVALID_FILTER,
            Some(_) => error::INVALID_PARAMETER,
        });
        return 0;
    };
    let mut hooks = HOOKS.lock();
    let handle = hooks.next;
    hooks.next += 2;
    hooks.all.push(Hook {
        handle,
        kind,
        thread,
        procedure,
    });
    COUNT.store(hooks.all.len(), Relaxed);
    drop(hooks);
    // Whoever has fewer rights cannot see what is typed for everyone.
    if !tell_kernel(kind, true) {
        let mut hooks = HOOKS.lock();
        hooks.all.retain(|hook| hook.handle != handle);
        COUNT.store(hooks.all.len(), Relaxed);
        return 0;
    }
    handle
}

/// Tells the kernel whether this thread has any system-wide hook. Returns whether it accepts it.
fn tell_kernel(kind: i32, on: bool) -> bool {
    let low = match kind {
        kind::LOW_KEYBOARD => LOW_KEY,
        kind::LOW_MOUSE => LOW_MOUSE,
        _ => return true,
    };
    request(operation::LOW_HOOK, 0, [low as u64, on as u64, 0, 0]).is_ok()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExA(
    kind: i32,
    procedure: Option<Procedure>,
    module: u64,
    thread: u32,
) -> u64 {
    SetWindowsHookExW(kind, procedure, module, thread)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnhookWindowsHookEx(handle: u64) -> Bool {
    let mut hooks = HOOKS.lock();
    let found = hooks.all.iter().position(|hook| hook.handle == handle);
    if let Some(at) = found {
        let gone = hooks.all.remove(at);
        COUNT.store(hooks.all.len(), Relaxed);
        let same = |hook: &Hook| (hook.kind, hook.thread) == (gone.kind, gone.thread);
        let last = !hooks.all.iter().any(same);
        drop(hooks);
        if last && gone.thread == thread_id() {
            tell_kernel(gone.kind, false);
        }
        return TRUE;
    }
    drop(hooks);
    const INVALID_HOOK: u32 = 1404;
    set_error(INVALID_HOOK);
    FALSE
}

/// Passes the notification to the one installed before the one that is running. As in Windows, it
/// does not matter which hook is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNextHookEx(_: u64, code: i32, wparam: u64, lparam: u64) -> u64 {
    let current = {
        let hooks = HOOKS.lock();
        let running = hooks.running.get(&thread_id());
        running.and_then(|running| running.last().copied())
    };
    match current {
        // SAFETY: the data is what the caller has received.
        Some(hook) => unsafe { call(hook.kind, hook.handle, code, wparam, lparam) },
        None => 0,
    }
}

/// Calls the last hook of this thread installed before `before`.
unsafe fn call(kind: i32, before: u64, code: i32, wparam: u64, lparam: u64) -> u64 {
    if COUNT.load(Relaxed) == 0 {
        return 0;
    }
    let thread = thread_id();
    let hook = {
        let mut hooks = HOOKS.lock();
        // The numbers are increasing, so this works even if `before` is no longer there.
        let mine =
            |hook: &&Hook| (hook.kind, hook.thread) == (kind, thread) && hook.handle < before;
        let Some(hook) = hooks.all.iter().rev().find(mine).copied() else {
            return 0;
        };
        hooks.running.entry(thread).or_default().push(hook);
        hook
    };
    // SAFETY: it is a function of the program with what it expects. No lock is held.
    let result = unsafe { (hook.procedure)(code, wparam, lparam) };
    let mut hooks = HOOKS.lock();
    if let Some(running) = hooks.running.get_mut(&thread) {
        running.pop();
        if running.is_empty() {
            hooks.running.remove(&thread);
        }
    }
    result
}

/// Shows a message to the two that filter. If either answers yes, it must not be handled.
///
/// # Safety
///
/// `message` must be a message that can be modified.
pub unsafe fn filter(message: *mut Message, code: i32) -> bool {
    [kind::SYSTEM_FILTER, kind::FILTER]
        .into_iter()
        // SAFETY: it is what they expect.
        .any(|kind| unsafe { call(kind, u64::MAX, code, 0, message as u64) } != 0)
}

/// `CBT_CREATEWND`.
#[repr(C)]
struct Creation {
    /// The `CREATESTRUCT`.
    create: u64,
    /// The window that it goes behind.
    after: u64,
}

/// `CBTACTIVATESTRUCT`.
#[repr(C)]
struct Activation {
    by_mouse: Bool,
    active: u64,
}

/// Whether a hook prevents a window from being created. It does not know about any message yet.
///
/// # Safety
///
/// `create` must be the address of its `CREATESTRUCT`.
pub unsafe fn prevents_creation(window: u64, create: u64) -> bool {
    const CREATE: i32 = 3;
    let data = Creation { create, after: 0 };
    // SAFETY: it is what they expect, and it lives until they return.
    unsafe {
        call(
            kind::WINDOWS,
            u64::MAX,
            CREATE,
            window,
            &raw const data as u64,
        ) != 0
    }
}

/// Whether a hook prevents a window from being destroyed.
pub fn prevents_destruction(window: u64) -> bool {
    const DESTROY: i32 = 4;
    // SAFETY: it is what they expect.
    unsafe { call(kind::WINDOWS, u64::MAX, DESTROY, window, 0) != 0 }
}

/// Whether a hook prevents a window from becoming the active one instead of `active`.
pub fn prevents_activation(window: u64, active: u64, by_mouse: bool) -> bool {
    const ACTIVATE: i32 = 5;
    let by_mouse = by_mouse as Bool;
    let data = Activation { by_mouse, active };
    // SAFETY: it is what they expect, and it lives until they return.
    unsafe {
        call(
            kind::WINDOWS,
            u64::MAX,
            ACTIVATE,
            window,
            &raw const data as u64,
        ) != 0
    }
}

/// Removes the one that has that function.
#[unsafe(no_mangle)]
pub extern "system" fn UnhookWindowsHook(kind: i32, procedure: Option<Procedure>) -> Bool {
    let handle = {
        let hooks = HOOKS.lock();
        let is_it = |hook: &&Hook| {
            let same = procedure.is_some_and(|own| own as usize == hook.procedure as usize);
            hook.kind == kind && same
        };
        hooks.all.iter().rev().find(is_it).map(|hook| hook.handle)
    };
    UnhookWindowsHookEx(handle.unwrap_or(0))
}

/// `KBDLLHOOKSTRUCT`.
#[repr(C)]
struct LowKey {
    key: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: u64,
}

/// `MSLLHOOKSTRUCT`.
#[repr(C)]
struct LowMouse {
    at: Point,
    data: u32,
    flags: u32,
    time: u32,
    extra: u64,
}

/// Answers the kernel, which shows a key or some mouse input before giving it to anyone. If it is
/// not zero, no window receives it.
pub fn low(message: &Message) -> u64 {
    let (wparam, lparam, time) = (message.wparam, message.lparam, message.time);
    let kind = wparam as u32 as u64;
    // SAFETY: each hook receives what corresponds to it, and it lives until the hook returns.
    unsafe {
        if message.message == LOW_KEY {
            let data = LowKey {
                key: (wparam >> 32) as u32,
                scan: lparam as u32,
                flags: (lparam >> 32) as u32,
                time,
                extra: 0,
            };
            let data = &raw const data as u64;
            return call(kind::LOW_KEYBOARD, u64::MAX, ACTION, kind, data);
        }
        let data = LowMouse {
            at: Point {
                x: lparam as i32,
                y: (lparam >> 32) as i32,
            },
            data: (wparam >> 32) as u32,
            flags: 0,
            time,
            extra: 0,
        };
        call(
            kind::LOW_MOUSE,
            u64::MAX,
            ACTION,
            kind,
            &raw const data as u64,
        )
    }
}

/// `MOUSEHOOKSTRUCTEX`.
#[repr(C)]
struct Mouse {
    at: Point,
    window: u64,
    hit: u32,
    extra: u64,
    data: u32,
}

/// Shows the hooks a keyboard or mouse message. Returns whether they discard it.
pub fn discards(message: &Message, is_mouse: bool, keep: bool) -> bool {
    const FIRST_OUTSIDE: u32 = 0xA0;
    const LAST_OUTSIDE: u32 = 0xAD;
    const FIRST_KEY: u32 = 0x100;
    const LAST_KEY: u32 = 0x107;
    const CLIENT: u32 = 1;
    let code = if keep { NO_REMOVE } else { ACTION };
    let newest = u64::MAX;
    // SAFETY: each hook receives what corresponds to it, and it lives until the hook returns.
    unsafe {
        if is_mouse {
            let is_outside = (FIRST_OUTSIDE..=LAST_OUTSIDE).contains(&message.message);
            let data = Mouse {
                at: Point {
                    x: message.x,
                    y: message.y,
                },
                window: message.window,
                hit: match is_outside {
                    true => message.wparam as u32,
                    false => CLIENT,
                },
                extra: 0,
                data: message.wparam as u32 & 0xFFFF_0000,
            };
            let data = &raw const data as u64;
            return call(kind::MOUSE, newest, code, message.message as u64, data) != 0;
        }
        let is_key = (FIRST_KEY..=LAST_KEY).contains(&message.message);
        let is_character = !matches!(message.message & 3, 0 | 1);
        is_key
            && !is_character
            && call(kind::KEYBOARD, newest, code, message.wparam, message.lparam) != 0
    }
}

/// Shows the hooks what the program is about to receive, and they can change it.
pub fn retrieved(message: &mut Message, keep: bool) {
    let message = &raw mut *message as u64;
    // SAFETY: the message lives until it returns.
    unsafe { call(kind::GET_MESSAGE, u64::MAX, ACTION, !keep as u64, message) };
}

/// `CWPRETSTRUCT`. Without the first field it is `CWPSTRUCT`.
#[repr(C)]
struct Sent {
    result: u64,
    lparam: u64,
    wparam: u64,
    message: u32,
    window: u64,
}

/// Shows the hooks a message sent to a window, before and after it is handled with `deliver`. They
/// cannot change it. Windows does not do what its documentation says: it reports the ones that come
/// from another thread, not its own.
pub fn sent(
    window: u64,
    (message, wparam, lparam): (u32, u64, u64),
    is_foreign: bool,
    deliver: impl FnOnce() -> u64,
) -> u64 {
    if COUNT.load(Relaxed) == 0 {
        return deliver();
    }
    let mut data = Sent {
        result: 0,
        lparam,
        wparam,
        message,
        window,
    };
    // SAFETY: the data lives until each hook returns.
    unsafe {
        let before = &raw const data.lparam as u64;
        call(kind::SENT, u64::MAX, ACTION, is_foreign as u64, before);
        data.result = deliver();
        let after = &raw const data as u64;
        call(kind::ANSWERED, u64::MAX, ACTION, is_foreign as u64, after);
    }
    data.result
}
