//! Messages: retrieving, dispatching and sending them.

use crate::native::*;
use crate::window::with;
use crate::{
    Bool, FALSE, Procedure, TRUE, copy_data, edit, finger, frame, hooks, input, narrow, notice, raw,
    shared, watch_devices, window,
};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

/// Calls the function of a window.
pub fn call(procedure: Procedure, window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: it is the one the program has given for this.
    unsafe { procedure(window, message, wparam, lparam) }
}

/// Delivers a message to a window of this thread.
fn deliver(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    match message {
        notice::PLACE => return window::place_packed(window, wparam, lparam) as u64,
        notice::SHOW => return window::ShowWindow(window, wparam as i32) as u64,
        notice::DESTROY => return window::destroy_with_parent(window) as u64,
        notice::DROP_OVER => return edit::drops::receive_over(window, wparam, lparam),
        // Before the program sees it, so that it already finds the new ones.
        wm::SETTING_CHANGE => crate::appearance::refresh(),
        _ => {}
    }
    let procedure = with(window, |window| window.procedure).unwrap_or(0);
    if procedure == 0 {
        return 0;
    }
    // SAFETY: it is the function the class was registered with, or the one that replaces it.
    let procedure = unsafe { core::mem::transmute::<u64, Procedure>(procedure) };
    let go = || call(procedure, window, message, wparam, lparam);
    match message {
        finger::FIRST..=finger::LAST => finger::deliver(window, message, wparam, go),
        _ => go(),
    }
}

/// Delivers a message that was sent, not retrieved from the queue: the hooks see it too.
pub fn deliver_sent(window: u64, message: u32, wparam: u64, lparam: u64, is_foreign: bool) -> u64 {
    let go = || deliver(window, message, wparam, lparam);
    match message {
        notice::PLACE | notice::SHOW | notice::DESTROY | notice::DROP_OVER => go(),
        _ => hooks::sent(window, (message, wparam, lparam), is_foreign, go),
    }
}

/// Handles what other threads send.
fn answer(retrieved: &Retrieved) {
    let Message {
        window,
        message,
        wparam,
        lparam,
        ..
    } = retrieved.message;
    let result = match message {
        LOW_KEY | LOW_MOUSE => hooks::low(&retrieved.message),
        notice::ABOUT_FINGER => finger::answer(wparam),
        notice::COPY_DATA => copy_data::receive(window, wparam, lparam),
        notice::GET_TEXT => shared::receive_text(window, wm::GET_TEXT, wparam, lparam),
        notice::SET_TEXT => shared::receive_text(window, wm::SET_TEXT, wparam, lparam),
        notice::SETTING_CHANGE => shared::receive_text(window, wm::SETTING_CHANGE, wparam, lparam),
        notice::DRIVES_CHANGED => watch_devices::receive(window, wparam, lparam),
        notice::DROP_TEXT => shared::receive_drop(window, wparam, lparam),
        notice::DROP_FILES => shared::receive_files(window, wparam, lparam),
        _ => deliver_sent(window, message, wparam, lparam, true),
    };
    let _ = request(operation::REPLY, 0, [retrieved.reply, result, 0, 0]);
}

/// Sends a message and waits for the answer, at most `ms`.
pub fn send_within(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    ms: u32,
) -> Result<u64, Status> {
    let thread = with(window, |window| window.thread);
    if thread == Some(thread_id()) {
        return Ok(deliver_sent(window, message, wparam, lparam, false));
    }
    let Some(info) = info(window) else {
        return Err(Status::INVALID_HANDLE);
    };
    // SAFETY: it only reads the TEB.
    if info.process != unsafe { GetCurrentProcessId() } {
        // Pointers are not valid in another process.
        match message {
            wm::GET_TEXT => {
                let target = lparam as *mut u16;
                return unsafe { shared::get_text(window, info.process, target, wparam, ms) };
            }
            wm::SET_TEXT => {
                let text = lparam as *const u16;
                let what = (notice::SET_TEXT, 0);
                return unsafe { shared::send_text(window, info.process, what, text, ms) };
            }
            wm::SETTING_CHANGE if lparam != 0 => {
                let text = lparam as *const u16;
                let what = (notice::SETTING_CHANGE, wparam);
                return unsafe { shared::send_text(window, info.process, what, text, ms) };
            }
            copy_data::COPY_DATA => {
                return unsafe { copy_data::send(window, info.process, wparam, lparam, ms) };
            }
            shared::WM_DROP_FILES => {
                return unsafe { shared::send_files(window, info.process, wparam, ms) };
            }
            wm::NC_CALC_SIZE | wm::GET_MIN_MAX_INFO => return Ok(0),
            _ => {}
        }
    }
    exchange(window, message, wparam, lparam, ms)
}

/// Sends a message to another thread and waits for its answer.
pub fn exchange(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    ms: u32,
) -> Result<u64, Status> {
    let mut reply = 0u64;
    let asked = [message as u64, wparam, lparam, address(&mut reply)];
    request(operation::SEND, window, asked)?;
    loop {
        let mut retrieved = Retrieved::default();
        let asked = [reply, ms as u64, address(&mut retrieved), 0];
        request(operation::AWAIT_REPLY, 0, asked)?;
        match retrieved.kind {
            Retrieved::REPLIED => return Ok(retrieved.message.lparam),
            Retrieved::SENT => answer(&retrieved),
            _ => return Err(Status::INVALID_HANDLE),
        }
    }
}

pub fn send(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    if window == 0 {
        return 0;
    }
    send_within(window, message, wparam, lparam, u32::MAX).unwrap_or(0)
}

pub fn post(window: u64, message: u32, wparam: u64, lparam: u64) -> bool {
    request(operation::POST, window, [message as u64, wparam, lparam, 0]).is_ok()
}

const BROADCAST: u64 = 0xFFFF;

#[unsafe(no_mangle)]
pub extern "system" fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    if window == BROADCAST {
        for window in children(0) {
            send(window, message, wparam, lparam);
        }
        return 1;
    }
    let go = |message, wparam, lparam| send(window, message, wparam, lparam);
    match window::is_wide(window) {
        Some(false) => narrow::from_wide(window, message, wparam, lparam, &go),
        _ => go(message, wparam, lparam),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SendMessageA(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    if window == BROADCAST {
        return SendMessageW(window, message, wparam, lparam);
    }
    let go = |message, wparam, lparam| send(window, message, wparam, lparam);
    match window::is_wide(window) {
        Some(false) => go(message, wparam, lparam),
        _ => narrow::to_wide(window, message, wparam, lparam, &go),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageTimeoutW(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    flags: u32,
    ms: u32,
    result: *mut u64,
) -> u64 {
    const ABORT_IF_HUNG: u32 = 2;
    if window == BROADCAST {
        // One that does not answer does not leave the others without it.
        for window in children(0) {
            // SAFETY: with what the caller has given.
            unsafe { SendMessageTimeoutW(window, message, wparam, lparam, flags, ms, result) };
        }
        return 1;
    }
    if flags & ABORT_IF_HUNG != 0 && crate::system::IsHungAppWindow(window) != FALSE {
        set_error(error::TIMEOUT);
        return 0;
    }
    match send_within(window, message, wparam, lparam, ms) {
        Ok(answer) => {
            if !result.is_null() {
                unsafe { *result = answer };
            }
            1
        }
        Err(Status::TIMEOUT) => {
            set_error(error::TIMEOUT);
            0
        }
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SendNotifyMessageW(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> Bool {
    // Whoever receives it later could no longer read the text: they are given it now.
    if window == BROADCAST && message == wm::SETTING_CHANGE && lparam != 0 {
        const ABORT_IF_HUNG: u32 = 2;
        const A_WHILE: u32 = 1000;
        let (flags, none) = (ABORT_IF_HUNG, core::ptr::null_mut());
        // SAFETY: nobody wants the answer.
        unsafe { SendMessageTimeoutW(window, message, wparam, lparam, flags, A_WHILE, none) };
        return TRUE;
    }
    if with(window, |window| window.thread) == Some(thread_id()) {
        send(window, message, wparam, lparam);
        return TRUE;
    }
    post(window, message, wparam, lparam) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> Bool {
    if window == 0 {
        return PostThreadMessageW(thread_id(), message, wparam, lparam);
    }
    if message == shared::WM_DROP_FILES
        && let Some(info) = info(window)
        // SAFETY: it only reads the TEB.
        && info.process != unsafe { GetCurrentProcessId() }
    {
        const PATIENCE_MS: u32 = 5000;
        // The other one leaves it in its own queue. SAFETY: the caller answers for the block.
        let sent = unsafe { shared::send_files(window, info.process, wparam, PATIENCE_MS) };
        return (sent == Ok(1)) as Bool;
    }
    post(window, message, wparam, lparam) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn PostMessageA(window: u64, message: u32, wparam: u64, lparam: u64) -> Bool {
    PostMessageW(window, message, wparam, lparam)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostThreadMessageW(
    thread: u32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> Bool {
    let asked = [thread as u64, message as u64, wparam, lparam];
    request(operation::POST_THREAD, 0, asked).is_ok() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn PostThreadMessageA(
    thread: u32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> Bool {
    PostThreadMessageW(thread, message, wparam, lparam)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostQuitMessage(code: i32) {
    let _ = request(operation::QUIT, 0, [code as u32 as u64, 0, 0, 0]);
}

/// Last message retrieved by each thread: `(time, position, pending answer)`.
static LAST: Lock<BTreeMap<u32, (u32, u64, u64)>> = Lock::new(BTreeMap::new());

/// Takes out of the queue one that was only looked at. What another thread sends goes first, and it
/// is waiting for its answer: if that comes instead, the other one is looked at again later.
fn remove(message: &Message) -> Result<(), Status> {
    let mut retrieved = Retrieved::default();
    let kind = message.message as u64;
    let asked = [address(&mut retrieved), kind, kind, 0];
    request(operation::GET_MESSAGE, message.window, asked)?;
    match retrieved.kind {
        Retrieved::SENT => answer(&retrieved),
        Retrieved::SYSTEM => notice::handle(&retrieved.message),
        _ => {}
    }
    Ok(())
}

/// Retrieves the next message for the program. What is not for it is handled here.
fn next(window: u64, (first, last): (u32, u32), flags: u32) -> Result<Option<Message>, Status> {
    if flags & operation::KEEP == 0 {
        finger::go_on();
    }
    loop {
        // SAFETY: it only passes to the kernel what is already drawn.
        unsafe { GdiFlush() };
        let mut retrieved = Retrieved::default();
        let target = address(&mut retrieved);
        let asked = [target, first as u64, last as u64, flags as u64];
        request(operation::GET_MESSAGE, window, asked)?;
        let keep = flags & operation::KEEP != 0;
        let message = match retrieved.kind {
            Retrieved::NONE => return Ok(None),
            Retrieved::SENT => {
                answer(&retrieved);
                continue;
            }
            Retrieved::SYSTEM => {
                notice::handle(&retrieved.message);
                continue;
            }
            Retrieved::MOUSE if !keep && raw::mouse(&retrieved.message) => continue,
            Retrieved::MOUSE => match input::locate(retrieved.message, keep) {
                Some(message)
                    if (first, last) == (0, 0) || (first..=last).contains(&message.message) =>
                {
                    message
                }
                _ if keep => {
                    // It is not for the program: it is removed and the next one is looked at.
                    remove(&retrieved.message)?;
                    continue;
                }
                _ => continue,
            },
            _ if retrieved.message.message == message::MOUSE_LEAVE
                && !frame::leave(retrieved.message.window, keep) =>
            {
                if keep {
                    remove(&retrieved.message)?;
                }
                continue;
            }
            _ if !keep && raw::key(&retrieved.message) => continue,
            _ => retrieved.message,
        };
        if hooks::discards(&message, retrieved.kind == Retrieved::MOUSE, keep) {
            if keep {
                remove(&retrieved.message)?;
            }
            continue;
        }
        let mut message = message;
        hooks::retrieved(&mut message, keep);
        let position = pack(message.x, message.y);
        LAST.lock().insert(thread_id(), (message.time, position, 0));
        if !keep {
            finger::retrieved(&message);
        }
        return Ok(Some(message));
    }
}

/// `-1` means only those that are not for any window.
fn filter(window: u64) -> u64 {
    if window as i64 == -1 {
        u64::MAX
    } else {
        window
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMessageW(
    target: *mut Message,
    window: u64,
    first: u32,
    last: u32,
) -> Bool {
    match next(filter(window), (first, last), operation::WAIT) {
        Ok(Some(message)) => {
            unsafe { *target = message };
            (message.message != wm::QUIT) as Bool
        }
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMessageA(
    target: *mut Message,
    window: u64,
    first: u32,
    last: u32,
) -> Bool {
    unsafe { GetMessageW(target, window, first, last) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekMessageW(
    target: *mut Message,
    window: u64,
    first: u32,
    last: u32,
    flags: u32,
) -> Bool {
    const REMOVE: u32 = 1;
    let keep = if flags & REMOVE != 0 {
        0
    } else {
        operation::KEEP
    };
    match next(filter(window), (first, last), keep) {
        Ok(Some(message)) => {
            if !target.is_null() {
                unsafe { *target = message };
            }
            TRUE
        }
        _ => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekMessageA(
    target: *mut Message,
    window: u64,
    first: u32,
    last: u32,
    flags: u32,
) -> Bool {
    unsafe { PeekMessageW(target, window, first, last, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispatchMessageW(message: *const Message) -> u64 {
    let Message {
        window,
        message,
        wparam,
        lparam,
        ..
    } = unsafe { *message };
    if message == wm::TIMER && lparam != 0 {
        type TimerProcedure = unsafe extern "system" fn(u64, u32, u64, u32);
        unsafe {
            let procedure = core::mem::transmute::<u64, TimerProcedure>(lparam);
            procedure(window, message, wparam, GetTickCount());
        }
        return 0;
    }
    if window == 0 {
        return 0;
    }
    deliver(window, message, wparam, lparam)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispatchMessageA(message: *const Message) -> u64 {
    unsafe { DispatchMessageW(message) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateMessage(message: *const Message) -> Bool {
    let message = unsafe { &*message };
    let kind = match message.message {
        wm::KEY_DOWN => wm::CHAR,
        wm::SYSTEM_KEY_DOWN => wm::SYSTEM_CHAR,
        wm::KEY_UP | wm::SYSTEM_KEY_UP => return TRUE,
        _ => return FALSE,
    };
    let mut character = 0u32;
    let asked = [message.lparam, address(&mut character), 0, 0];
    let _ = request(operation::CHARACTER, 0, asked);
    if character != 0 {
        post(message.window, kind, character as u64, message.lparam);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessageTime() -> i32 {
    LAST.lock()
        .get(&thread_id())
        .map_or(0, |last| last.0 as i32)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessagePos() -> u32 {
    LAST.lock()
        .get(&thread_id())
        .map_or(0, |last| last.1 as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessageExtraInfo() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMessageExtraInfo(_: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn InSendMessage() -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn InSendMessageEx(_: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ReplyMessage(_: u64) -> Bool {
    FALSE
}

/// Object used to wait for messages to reach this thread.
fn queue() -> Option<u64> {
    static QUEUES: Lock<BTreeMap<u32, u64>> = Lock::new(BTreeMap::new());
    let mut queues = QUEUES.lock();
    if let Some(&queue) = queues.get(&thread_id()) {
        return Some(queue);
    }
    let mut queue = 0u64;
    request(operation::QUEUE, 0, [address(&mut queue), 0, 0, 0]).ok()?;
    queues.insert(thread_id(), queue);
    Some(queue)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MsgWaitForMultipleObjectsEx(
    count: u32,
    handles: *const u64,
    ms: u32,
    _: u32,
    flags: u32,
) -> u32 {
    const WAIT_ALL: u32 = 1;
    const ALERTABLE: u32 = 2;
    const FAILED: u32 = u32::MAX;
    // SAFETY: it only passes to the kernel what is already drawn.
    unsafe { GdiFlush() };
    let mut all: Vec<u64> = match count {
        0 => Vec::new(),
        _ => unsafe { core::slice::from_raw_parts(handles, count as usize) }.to_vec(),
    };
    let Some(queue) = queue() else {
        return FAILED;
    };
    all.push(queue);
    // In units of 100 ns, and negative because it counts from now.
    let timeout = -(ms as i64 * 10_000);
    let timeout = match ms {
        u32::MAX => core::ptr::null(),
        _ => &raw const timeout,
    };
    let status = unsafe {
        NtWaitForMultipleObjects(
            all.len() as u32,
            all.as_ptr(),
            (flags & WAIT_ALL == 0) as u32,
            (flags & ALERTABLE != 0) as u8,
            timeout,
        )
    };
    match status {
        Status::TIMEOUT => 0x102,
        status if status.is_success() => status.0,
        _ => FAILED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MsgWaitForMultipleObjects(
    count: u32,
    handles: *const u64,
    all: Bool,
    ms: u32,
    mask: u32,
) -> u32 {
    let flags = (all != 0) as u32;
    unsafe { MsgWaitForMultipleObjectsEx(count, handles, ms, mask, flags) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitMessage() -> Bool {
    let none = core::ptr::null();
    let result = unsafe { MsgWaitForMultipleObjectsEx(0, none, u32::MAX, 0, 0) };
    (result == 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn GetQueueStatus(wanted: u32) -> u32 {
    let mut status = 0u32;
    let _ = request(operation::QUEUE_STATUS, 0, [address(&mut status), 0, 0, 0]);
    let status = status & wanted;
    status << 16 | status
}

#[unsafe(no_mangle)]
pub extern "system" fn GetInputState() -> Bool {
    const KEYS_AND_BUTTONS: u32 = 5;
    (GetQueueStatus(KEYS_AND_BUTTONS) != 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ChangeWindowMessageFilterEx(_: u64, _: u32, _: u32, _: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ChangeWindowMessageFilter(_: u32, _: u32) -> Bool {
    TRUE
}
