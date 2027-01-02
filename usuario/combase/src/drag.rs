//! Drag and drop, between windows of any program.
//!
//! The source asks who is under the pointer. A window with an `IDropTarget` is called as it is if
//! it is of this same thread, and through `carry.rs` if it is not. Two kinds of windows also take
//! things without OLE: those that want `WM_DROPFILES`, as in Windows, and the text boxes of
//! `user32`, which in Windows take nothing.

use crate::carry::{self, Patience, ask, packed};
use crate::lazy::lazy;
use crate::medium::{Format, MEMORY, new_block};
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
const COPY: u32 = 1;
const MOVE: u32 = 2;
const LINK: u32 = 4;
/// `CF_UNICODETEXT` and `CF_HDROP`.
const TEXT: u16 = 13;
const FILES: u16 = 15;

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
    fn GetAncestor(window: u64, kind: u32) -> u64;
    fn GetWindowLongW(window: u64, index: i32) -> i32;
    fn GetWindowThreadProcessId(window: u64, process: *mut u32) -> u32;
    fn LoadCursorW(module: u64, name: u64) -> u64;
    fn MsgWaitForMultipleObjects(count: u32, handles: *const u64, all: i32, ms: u32, mask: u32) -> u32;
    fn PeekMessageW(message: *mut [u64; 6], window: u64, first: u32, last: u32, flags: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    fn ReleaseCapture() -> i32;
    fn ScreenToClient(window: u64, point: *mut Point) -> i32;
    fn SetCapture(window: u64) -> u64;
    fn SetCursor(cursor: u64) -> u64;
    fn TranslateMessage(message: *const [u64; 6]) -> i32;
    fn WindowFromPoint(point: Point) -> u64;
    fn WindrostDropOver(window: u64, x: i32, y: i32, is_over: i32) -> i64;
    fn WindrostDropText(window: u64, at: i64, moves: i32, text: *const u16) -> i32;
}

/// `POINTL`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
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
    // With which the sources of other threads find it.
    carry::own_receiver();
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

/// The target of a window of this thread. It comes with a reference, in case the program removes it
/// in the meantime.
fn own_target(window: u64) -> Option<u64> {
    let targets = TARGETS.lock();
    // SAFETY: it has no requirements.
    let thread = unsafe { GetCurrentThreadId() };
    let mut own = targets.iter().filter(|target| target.thread == thread);
    let object = own.find(|target| target.window == window)?.object;
    // SAFETY: while it is in the list it is alive.
    unsafe { add_reference(object) };
    Some(object)
}

/// Whether a window of this thread has a target.
pub fn has_target(window: u64) -> bool {
    let targets = TARGETS.lock();
    // SAFETY: it has no requirements.
    let thread = unsafe { GetCurrentThreadId() };
    let mut targets = targets.iter();
    targets.any(|target| target.window == window && target.thread == thread)
}

/// Calls the target of a window of this thread. `what` is one of the numbers of `ask`. Returns what
/// it would do with the data, or nothing if it has no target.
pub unsafe fn call_target(
    what: u64,
    window: u64,
    data: u64,
    keys: u32,
    point: Point,
    allowed: u32,
) -> Option<u32> {
    type Enter = unsafe extern "system" fn(u64, u64, u32, Point, *mut u32) -> i32;
    type Over = unsafe extern "system" fn(u64, u32, Point, *mut u32) -> i32;
    type Leave = unsafe extern "system" fn(u64) -> i32;
    let target = own_target(window)?;
    let mut effect = allowed;
    // SAFETY: the reference lasts until the end.
    unsafe {
        let status = match what {
            ask::ENTER => method::<Enter>(target, 3)(target, data, keys, point, &mut effect),
            ask::OVER => method::<Over>(target, 4)(target, keys, point, &mut effect),
            ask::LEAVE => method::<Leave>(target, 5)(target),
            _ => method::<Enter>(target, 6)(target, data, keys, point, &mut effect),
        };
        release(target);
        let is_done = match what {
            ask::DROP => status >= 0,
            _ => status == S_OK,
        };
        Some(if is_done { effect } else { DROPEFFECT_NONE })
    }
}

/// Who would receive what is being dragged.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// A target of this thread.
    Own(u64),
    /// One of another thread, and its receiver.
    Other(u64, u64),
    /// A window that wants `WM_DROPFILES`.
    Files(u64),
    /// A text box of `user32`.
    Field(u64),
}

/// Whether the object has a format, in a block of memory.
unsafe fn has(data: u64, format: u16) -> bool {
    type Has = unsafe extern "system" fn(u64, *const Format) -> i32;
    unsafe { method::<Has>(data, 5)(data, &Format::new(format)) == S_OK }
}

unsafe fn block_in(data: u64, format: u16) -> Option<Vec<u8>> {
    let found = unsafe { carry::data_in(data, &Format::new(format)) };
    found
        .ok()
        .filter(|(kind, _)| *kind == MEMORY)
        .map(|found| found.1)
}

/// The paths of a `DROPFILES`, one in each line.
fn paths_as_text(files: &[u8]) -> Vec<u16> {
    const WIDE: usize = 16;
    let number = |at: usize| Some(u32::from_le_bytes(*files.get(at..)?.first_chunk()?));
    let (Some(start), Some(1..)) = (number(0), number(WIDE)) else {
        return Vec::new();
    };
    let units = files
        .get(start as usize..)
        .unwrap_or(&[])
        .as_chunks::<2>()
        .0;
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let paths = units.split(|&unit| unit == 0);
    let paths: Vec<&[u16]> = paths.take_while(|path| !path.is_empty()).collect();
    paths.join(&[0x0D, 0x0A][..])
}

fn pointer() -> Point {
    let mut point = Point::default();
    // SAFETY: there is room for a point.
    unsafe { GetCursorPos(&mut point) };
    point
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
    /// The number with which other threads ask for the data, and who attends to them.
    number: u64,
    receiver: u64,
    source: u64,
    allowed: u32,
    has_files: bool,
    has_text: bool,
    /// The window under the pointer, and who receives in it.
    window: u64,
    over: Option<Place>,
    /// Where it would go in a text box.
    at: i64,
    effect: u32,
}

impl Drag {
    /// Who receives what is dropped on a window: itself or the closest of those that contain it.
    unsafe fn place_in(&self, window: u64) -> Option<Place> {
        const PARENT: u32 = 1;
        const EXTENDED_STYLE: i32 = -20;
        const ACCEPT_FILES: i32 = 0x10;
        const JUST_ASK: i32 = 2;
        let (mut next, mut field) = (window, None);
        let mut receiver = None;
        unsafe {
            while next != 0 && GetWindowThreadProcessId(next, core::ptr::null_mut()) != 0 {
                if has_target(next) {
                    return Some(Place::Own(next));
                }
                let thread = GetWindowThreadProcessId(next, core::ptr::null_mut());
                let other = match receiver {
                    Some((known, other)) if known == thread => other,
                    _ => carry::receiver_of(next),
                };
                receiver = Some((thread, other));
                if other != 0
                    && other != self.receiver
                    && let Some(1) =
                        carry::request(other, ask::HAS_TARGET, &[next], &[], Patience::Short)
                {
                    return Some(Place::Other(next, other));
                }
                if self.has_files && GetWindowLongW(next, EXTENDED_STYLE) & ACCEPT_FILES != 0 {
                    return Some(Place::Files(next));
                }
                if field.is_none() && (self.has_text || self.has_files) {
                    let point = pointer();
                    let at = WindrostDropOver(next, point.x, point.y, JUST_ASK);
                    field = (at >= 0).then_some(Place::Field(next));
                }
                next = GetAncestor(next, PARENT);
            }
        }
        // The program that has a target around the text box comes first, as in Windows.
        field
    }

    /// Calls a target of OLE.
    unsafe fn call(&self, place: Place, what: u64, keys: u32, point: Point) -> u32 {
        let effect = match place {
            Place::Own(window) => unsafe {
                call_target(what, window, self.data, keys, point, self.allowed)
            },
            Place::Other(window, other) => {
                let brings = matches!(what, ask::ENTER | ask::DROP);
                if brings {
                    // The other side releases it.
                    carry::add_one(self.number);
                }
                let patience = match what {
                    ask::DROP => Patience::Endless,
                    _ => Patience::Short,
                };
                let (keys, allowed) = (keys as u64, self.allowed as u64);
                let numbers = [
                    window,
                    keys,
                    packed(point),
                    allowed,
                    self.receiver,
                    self.number,
                ];
                carry::request(other, what, &numbers, &[], patience)
            }
            _ => None,
        };
        effect.unwrap_or(DROPEFFECT_NONE)
    }

    unsafe fn leave(&mut self) {
        match self.over.take() {
            Some(Place::Field(window)) => {
                unsafe { WindrostDropOver(window, 0, 0, 0) };
            }
            Some(Place::Files(_)) | None => {}
            Some(place) => {
                unsafe { self.call(place, ask::LEAVE, 0, Point::default()) };
            }
        }
        self.effect = DROPEFFECT_NONE;
    }

    /// Tells the target where the mouse is.
    unsafe fn moved(&mut self, keys: u32, point: Point) {
        unsafe {
            let window = WindowFromPoint(point);
            let is_new = window != self.window;
            if is_new {
                let place = self.place_in(window);
                self.window = window;
                // Between two windows inside the same target nothing changes.
                if place != self.over {
                    self.leave();
                    self.over = place;
                    if let Some(place @ (Place::Own(_) | Place::Other(..))) = place {
                        self.effect = self.call(place, ask::ENTER, keys, point) & self.allowed;
                        return;
                    }
                }
            }
            self.effect = match self.over {
                None => DROPEFFECT_NONE,
                // Never moving: the source would delete them.
                Some(Place::Files(_)) => match self.allowed & COPY {
                    0 => self.allowed & LINK,
                    copy => copy,
                },
                Some(Place::Field(window)) => {
                    self.at = WindrostDropOver(window, point.x, point.y, 1);
                    match self.at {
                        ..0 => DROPEFFECT_NONE,
                        _ => self.text_effect(keys),
                    }
                }
                Some(place) => self.call(place, ask::OVER, keys, point) & self.allowed,
            };
        }
    }

    /// Text is moved unless Ctrl is pressed, and the paths of files are only copied.
    fn text_effect(&self, keys: u32) -> u32 {
        const CONTROL: u32 = 8;
        let wanted = match !self.has_text || keys & CONTROL != 0 {
            true => COPY,
            false => MOVE,
        };
        match self.allowed & wanted {
            0 => self.allowed & COPY,
            wanted => wanted,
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
        if self.effect == DROPEFFECT_NONE {
            unsafe { self.leave() };
            return DROPEFFECT_NONE;
        }
        unsafe {
            match self.over.take() {
                None => DROPEFFECT_NONE,
                Some(Place::Files(window)) => match self.drop_files(window, point) {
                    true => self.effect,
                    false => DROPEFFECT_NONE,
                },
                Some(Place::Field(window)) => self.drop_text(window),
                Some(place) => self.call(place, ask::DROP, keys, point),
            }
        }
    }

    /// `WM_DROPFILES`. The block belongs to whoever receives it.
    unsafe fn drop_files(&self, window: u64, mut point: Point) -> bool {
        const DROP_FILES: u32 = 0x233;
        unsafe {
            let Some(mut files) = block_in(self.data, FILES).filter(|files| files.len() > 20)
            else {
                return false;
            };
            // Inside the window, as it says after the first number.
            ScreenToClient(window, &mut point);
            files[4..8].copy_from_slice(&point.x.to_le_bytes());
            files[8..12].copy_from_slice(&point.y.to_le_bytes());
            files[12..16].fill(0);
            let block = new_block(&files);
            block != 0 && PostMessageW(window, DROP_FILES, block, 0) != 0
        }
    }

    unsafe fn drop_text(&self, window: u64) -> u32 {
        unsafe {
            let mut text = match self.has_text {
                true => {
                    let data = block_in(self.data, TEXT).unwrap_or_default();
                    let units = data.as_chunks::<2>().0.iter();
                    let units = units.map(|&unit| u16::from_le_bytes(unit));
                    units.take_while(|&unit| unit != 0).collect()
                }
                false => paths_as_text(&block_in(self.data, FILES).unwrap_or_default()),
            };
            text.push(0);
            let moves = self.effect == MOVE;
            match WindrostDropText(window, self.at, moves as i32, text.as_ptr()) {
                0 => DROPEFFECT_NONE,
                _ => self.effect,
            }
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
                let (keys, point) = (pressed(), pointer());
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
    unsafe {
        // A window that is not visible receives the mouse while it lasts.
        let capture = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, 0, 0, 0, 0);
        if capture == 0 {
            return E_OUTOFMEMORY;
        }
        add_reference(data);
        add_reference(source);
        let number = carry::hold(data);
        let mut drag = Drag {
            data,
            number,
            receiver: carry::own_receiver(),
            source,
            allowed,
            has_files: has(data, FILES),
            has_text: has(data, TEXT),
            window: 0,
            over: None,
            at: -1,
            effect: DROPEFFECT_NONE,
        };
        SetCapture(capture);
        let (status, done) = drag.run(capture);
        if GetCapture() == capture {
            ReleaseCapture();
        }
        DestroyWindow(capture);
        carry::drop_one(number);
        release(source);
        release(data);
        *effect = done;
        status
    }
}
