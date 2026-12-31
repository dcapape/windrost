//! Drag and drop between windows of the same thread.
//!
//! In Windows it is also possible to drop in another program: COM carries the calls from one
//! process to another. windrost cannot do that, so the windows of others accept nothing.

use crate::lazy::lazy;
use crate::object::{add_reference, method, release};
use crate::{ALONE, CO_E_NOTINITIALIZED, E_INVALIDARG, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;

const DRAGDROP_S_DROP: i32 = 0x0004_0100;
const DRAGDROP_S_CANCEL: i32 = 0x0004_0101;
const DRAGDROP_S_USEDEFAULTCURSORS: i32 = 0x0004_0102;
const DRAGDROP_E_NOTREGISTERED: i32 = 0x8004_0100_u32 as i32;
const DRAGDROP_E_ALREADYREGISTERED: i32 = 0x8004_0101_u32 as i32;
const DRAGDROP_E_INVALIDHWND: i32 = 0x8004_0102_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const DROPEFFECT_NONE: u32 = 0;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

lazy! { c"user32.dll":
    fn CreateWindowExW(extended: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: u64, menu: u64, module: u64, extra: u64) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn DispatchMessageW(message: *const [u64; 6]) -> u64;
    fn GetCapture() -> u64;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn GetParent(window: u64) -> u64;
    fn GetWindowThreadProcessId(window: u64, process: *mut u32) -> u32;
    fn LoadCursorW(module: u64, name: u64) -> u64;
    fn MsgWaitForMultipleObjects(count: u32, handles: *const u64, all: i32, ms: u32, mask: u32) -> u32;
    fn PeekMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32, flags: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn ReleaseCapture() -> i32;
    fn SetCapture(window: u64) -> u64;
    fn SetCursor(cursor: u64) -> u64;
    fn TranslateMessage(message: *const [u64; 6]) -> i32;
    fn WindowFromPoint(point: Point) -> u64;
}

/// `POINTL`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Point {
    x: i32,
    y: i32,
}

struct Target {
    window: u64,
    thread: u32,
    object: u64,
}

static TARGETS: Lock<Vec<Target>> = Lock::new(Vec::new());

/// Thread of a window of this program, or zero.
unsafe fn thread_of(window: u64) -> u32 {
    let mut process = 0;
    unsafe {
        let thread = GetWindowThreadProcessId(window, &mut process);
        if process == GetCurrentProcessId() {
            thread
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterDragDrop(window: u64, object: u64) -> i32 {
    // It is the error Windows gives to whoever has not called `OleInitialize`.
    if state() & ALONE == 0 {
        return E_OUTOFMEMORY;
    }
    if object == 0 {
        return E_INVALIDARG;
    }
    let thread = unsafe { thread_of(window) };
    if thread == 0 {
        return DRAGDROP_E_INVALIDHWND;
    }
    {
        let mut targets = TARGETS.lock();
        if targets.iter().any(|target| target.window == window) {
            return DRAGDROP_E_ALREADYREGISTERED;
        }
        targets.push(Target {
            window,
            thread,
            object,
        });
    }
    unsafe { add_reference(object) };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RevokeDragDrop(window: u64) -> i32 {
    let removed = {
        let mut targets = TARGETS.lock();
        let at = targets.iter().position(|target| target.window == window);
        at.map(|at| targets.swap_remove(at))
    };
    match removed {
        Some(target) => {
            unsafe { release(target.object) };
            S_OK
        }
        // When a window is destroyed, its target remains registered: that is why it is checked
        // afterwards.
        None if unsafe { thread_of(window) } == 0 => DRAGDROP_E_INVALIDHWND,
        None => DRAGDROP_E_NOTREGISTERED,
    }
}

/// Target of the window at a point, or of the one that contains it. It comes with a reference, in
/// case the program removes it in the meantime.
unsafe fn target_at(point: Point) -> Option<(u64, u64)> {
    unsafe {
        let mut window = WindowFromPoint(point);
        while window != 0 {
            let found = {
                let targets = TARGETS.lock();
                let thread = GetCurrentThreadId();
                let mut own = targets.iter().filter(|target| target.thread == thread);
                own.find(|target| target.window == window)
                    .map(|target| target.object)
            };
            if let Some(object) = found {
                add_reference(object);
                return Some((window, object));
            }
            window = GetParent(window);
        }
        None
    }
}

/// Pressed buttons and keys, like those of the mouse messages, and Alt.
unsafe fn pressed() -> u32 {
    let keys = [
        (0x01, 0x01),
        (0x02, 0x02),
        (0x10, 0x04),
        (0x11, 0x08),
        (0x04, 0x10),
        (0x12, 0x20),
    ];
    let down = keys
        .iter()
        .filter(|(key, _)| unsafe { GetKeyState(*key) } < 0);
    down.map(|(_, bit)| bit).sum()
}

/// What is being dragged.
struct Drag {
    data: u64,
    source: u64,
    allowed: u32,
    /// Window and object it is over.
    over: Option<(u64, u64)>,
    effect: u32,
}

impl Drag {
    unsafe fn leave(&mut self) {
        type Leave = unsafe extern "system" fn(u64) -> i32;
        if let Some((_, target)) = self.over.take() {
            unsafe {
                method::<Leave>(target, 5)(target);
                release(target);
            }
        }
        self.effect = DROPEFFECT_NONE;
    }

    /// Tells the target where the mouse is.
    unsafe fn moved(&mut self, keys: u32, point: Point) {
        type Enter = unsafe extern "system" fn(u64, u64, u32, Point, *mut u32) -> i32;
        type Over = unsafe extern "system" fn(u64, u32, Point, *mut u32) -> i32;
        unsafe {
            let new = target_at(point);
            let mut effect = self.allowed;
            let status = match (self.over, new) {
                (Some(old), Some(new)) if old == new => {
                    release(new.1);
                    let target = old.1;
                    method::<Over>(target, 4)(target, keys, point, &mut effect)
                }
                (_, new) => {
                    self.leave();
                    let Some((_, target)) = new else {
                        return;
                    };
                    self.over = new;
                    method::<Enter>(target, 3)(target, self.data, keys, point, &mut effect)
                }
            };
            self.effect = match status {
                S_OK => effect & self.allowed,
                _ => DROPEFFECT_NONE,
            };
        }
    }

    /// The source can set its own pointer.
    unsafe fn show(&self) {
        type Feedback = unsafe extern "system" fn(u64, u32) -> i32;
        const ARROW: u64 = 32512;
        const NO: u64 = 32648;
        unsafe {
            let status = method::<Feedback>(self.source, 4)(self.source, self.effect);
            if status == DRAGDROP_S_USEDEFAULTCURSORS {
                let shape = match self.effect {
                    DROPEFFECT_NONE => NO,
                    _ => ARROW,
                };
                SetCursor(LoadCursorW(0, shape));
            }
        }
    }

    unsafe fn finish(&mut self, keys: u32, point: Point) -> u32 {
        type Drop = unsafe extern "system" fn(u64, u64, u32, Point, *mut u32) -> i32;
        if self.effect == DROPEFFECT_NONE {
            unsafe { self.leave() };
            return DROPEFFECT_NONE;
        }
        let Some((_, target)) = self.over.take() else {
            return DROPEFFECT_NONE;
        };
        let mut effect = self.allowed;
        unsafe {
            let status = method::<Drop>(target, 6)(target, self.data, keys, point, &mut effect);
            release(target);
            if status < 0 { DROPEFFECT_NONE } else { effect }
        }
    }

    /// Collects the messages. The mouse and the keyboard belong to the drag; the rest, to the
    /// windows. Returns whether it has to stop and whether Esc has been pressed.
    unsafe fn attend(&self) -> (bool, bool) {
        const REMOVE: u32 = 1;
        const QUIT: u32 = 0x12;
        const KEY_DOWN: u32 = 0x100;
        const ESCAPE: u64 = 0x1B;
        let (mut message, mut escape) = ([0u64; 6], false);
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
                match message[1] as u32 {
                    QUIT => {
                        PostQuitMessage(message[2] as i32);
                        return (true, escape);
                    }
                    KEY_DOWN if message[2] == ESCAPE => escape = true,
                    0x100..=0x109 | 0x200..=0x20E | 0xA0..=0xAD => {}
                    _ => {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
        }
        (false, escape)
    }

    unsafe fn run(&mut self, capture: u64) -> (i32, u32) {
        type Continue = unsafe extern "system" fn(u64, i32, u32) -> i32;
        /// With the mouse still, it also has to be notified: the target may be scrolling what it
        /// shows.
        const TURN_MS: u32 = 50;
        const ALL_INPUT: u32 = 0x4FF;
        unsafe {
            loop {
                let (quit, escape) = self.attend();
                // Another window may have captured the mouse.
                let lost = quit || GetCapture() != capture;
                let (keys, mut point) = (pressed(), Point::default());
                GetCursorPos(&mut point);
                let status = match lost {
                    true => DRAGDROP_S_CANCEL,
                    false => method::<Continue>(self.source, 3)(self.source, escape as i32, keys),
                };
                match status {
                    S_OK => {
                        self.moved(keys, point);
                        self.show();
                    }
                    DRAGDROP_S_DROP => {
                        self.moved(keys, point);
                        return (status, self.finish(keys, point));
                    }
                    _ => {
                        self.leave();
                        return (status, DROPEFFECT_NONE);
                    }
                }
                MsgWaitForMultipleObjects(0, core::ptr::null(), 0, TURN_MS, ALL_INPUT);
            }
        }
    }
}

/// Does not return until the data are dropped or the source stops it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DoDragDrop(
    data: u64,
    source: u64,
    allowed: u32,
    effect: *mut u32,
) -> i32 {
    if data == 0 || source == 0 || effect.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *effect = DROPEFFECT_NONE };
    if state() & ALONE == 0 {
        return CO_E_NOTINITIALIZED;
    }
    // "STATIC", with its null.
    let class = [0x53u16, 0x54, 0x41, 0x54, 0x49, 0x43, 0];
    let mut drag = Drag {
        data,
        source,
        allowed,
        over: None,
        effect: DROPEFFECT_NONE,
    };
    unsafe {
        // A window that is not visible receives the mouse while it lasts.
        let capture = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, 0, 0, 0, 0);
        if capture == 0 {
            return E_OUTOFMEMORY;
        }
        add_reference(data);
        add_reference(source);
        SetCapture(capture);
        let (status, done) = drag.run(capture);
        if GetCapture() == capture {
            ReleaseCapture();
        }
        DestroyWindow(capture);
        release(source);
        release(data);
        *effect = done;
        status
    }
}
