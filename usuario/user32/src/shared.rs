//! What a message carries to a window of another process, where addresses are of no use: it goes in a
//! section that both of them map.

use crate::message::exchange;
use crate::narrow;
use crate::native::*;
use crate::text::units;
use crate::{Bool, message, notice, window};
use comun::nt::Status;
use core::ptr;

const NO_FILE: u64 = u64::MAX;
const THIS_PROCESS: u64 = u64::MAX;
const READ_WRITE: u32 = 4;
const MAP_WRITE: u32 = 2;
const DUPLICATE_ACCESS: u32 = 0x40;
const CLOSE_SOURCE: u32 = 1;
const SAME_ACCESS: u32 = 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> Bool;
    fn CreateFileMappingW(
        file: u64,
        security: u64,
        protection: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> u64;
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> Bool;
    fn DuplicateHandle(
        from: u64,
        handle: u64,
        to: u64,
        target: *mut u64,
        access: u32,
        inherit: Bool,
        options: u32,
    ) -> Bool;
    fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> u64;
    fn OpenProcess(access: u32, inherit: Bool, id: u32) -> u64;
    fn UnmapViewOfFile(address: u64) -> Bool;
}

/// The side of who sends.
pub struct Shared {
    section: u64,
    pub view: *mut u8,
    /// The other process, and what it calls the section.
    other: u64,
    given: u64,
}

impl Shared {
    /// With zeros.
    pub fn new(process: u32, size: usize) -> Result<Self, Status> {
        let mut shared = Self {
            section: 0,
            view: ptr::null_mut(),
            other: 0,
            given: 0,
        };
        // SAFETY: what is opened here is closed when it is dropped.
        unsafe {
            let nameless = ptr::null();
            shared.section = CreateFileMappingW(NO_FILE, 0, READ_WRITE, 0, size as u32, nameless);
            if shared.section == 0 {
                return Err(Status::NO_MEMORY);
            }
            shared.view = MapViewOfFile(shared.section, MAP_WRITE, 0, 0, 0) as *mut u8;
            if shared.view.is_null() {
                return Err(Status::NO_MEMORY);
            }
            shared.other = OpenProcess(DUPLICATE_ACCESS, 0, process);
            let (section, other) = (shared.section, shared.other);
            let given = &mut shared.given;
            let is_given = other != 0
                && DuplicateHandle(THIS_PROCESS, section, other, given, 0, 0, SAME_ACCESS) != 0;
            is_given.then_some(shared).ok_or(Status::ACCESS_DENIED)
        }
    }

    /// The other one receives the section in `lparam`.
    pub fn send(&self, window: u64, notice: u32, wparam: u64, ms: u32) -> Result<u64, Status> {
        let result = exchange(window, notice, wparam, self.given, ms);
        // If it is only late, it will still open the section.
        if matches!(result, Err(error) if error != Status::TIMEOUT) {
            let nowhere = ptr::null_mut();
            // SAFETY: it closes that of the other one, which has not received it.
            unsafe { DuplicateHandle(self.other, self.given, 0, nowhere, 0, 0, CLOSE_SOURCE) };
        }
        result
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: each thing was opened by `new`.
        unsafe {
            if !self.view.is_null() {
                UnmapViewOfFile(self.view as u64);
            }
            for handle in [self.section, self.other] {
                if handle != 0 {
                    CloseHandle(handle);
                }
            }
        }
    }
}

/// The side of who receives.
pub struct Received {
    pub view: *mut u8,
}

impl Received {
    pub fn open(section: u64) -> Option<Self> {
        // SAFETY: the section belongs to this process since it was given.
        let view = unsafe {
            let view = MapViewOfFile(section, MAP_WRITE, 0, 0, 0);
            CloseHandle(section);
            view as *mut u8
        };
        (!view.is_null()).then_some(Self { view })
    }
}

impl Drop for Received {
    fn drop(&mut self) {
        // SAFETY: it was mapped by `open`.
        unsafe { UnmapViewOfFile(self.view as u64) };
    }
}

// --- The texts of the windows ---

/// `WM_GETTEXT`: the window itself has to say it, because that of a field is not its title.
pub unsafe fn get_text(
    window: u64,
    process: u32,
    target: *mut u16,
    size: u64,
    ms: u32,
) -> Result<u64, Status> {
    /// Without knowing the length, or if it grows.
    const LEAST: u64 = 1024;
    if target.is_null() || size == 0 {
        return Ok(0);
    }
    // With little room, there is no need to ask for the length first.
    let size = match size {
        ..=LEAST => size,
        _ => {
            let length = exchange(window, wm::GET_TEXT_LENGTH, 0, 0, ms)?;
            size.min(length.saturating_add(1).max(LEAST))
        }
    };
    let shared = Shared::new(process, size as usize * 2)?;
    let copied = shared
        .send(window, notice::GET_TEXT, size, ms)?
        .min(size - 1);
    // SAFETY: the section and the target have room for that size.
    unsafe {
        let text = shared.view.cast::<u16>();
        ptr::copy_nonoverlapping(text, target, copied as usize);
        *target.add(copied as usize) = 0;
    }
    Ok(copied)
}

/// `WM_SETTEXT` or `WM_SETTINGCHANGE`, by their own message.
pub unsafe fn send_text(
    window: u64,
    process: u32,
    (message, wparam): (u32, u64),
    text: *const u16,
    ms: u32,
) -> Result<u64, Status> {
    // SAFETY: whoever calls ends the text in a null.
    let text = match text.is_null() {
        true => &[],
        false => unsafe { units(text) },
    };
    let shared = Shared::new(process, (text.len() + 1) * 2)?;
    // SAFETY: there is room for the text, and the null was already there.
    unsafe { ptr::copy_nonoverlapping(text.as_ptr(), shared.view.cast(), text.len()) };
    shared.send(window, message, wparam, ms)
}

/// Gives the window one of the three. `size` is the one of the room, or its `wparam`.
pub fn receive_text(window: u64, message: u32, size: u64, section: u64) -> u64 {
    let Some(received) = Received::open(section) else {
        return 0;
    };
    let text = received.view as u64;
    let send =
        |message, wparam, lparam| message::deliver_sent(window, message, wparam, lparam, true);
    match window::is_wide(window) {
        Some(false) => narrow::from_wide(window, message, size, text, &send),
        _ => send(message, size, text),
    }
}

// --- What is dropped ---

/// A text for a text box (`notice::DROP_TEXT`).
pub fn receive_drop(window: u64, place: u64, section: u64) -> u64 {
    let Some(received) = Received::open(section) else {
        return 0;
    };
    // SAFETY: `send_text` ends it in a null.
    let text = unsafe { units(received.view.cast()) };
    crate::edit::drops::put(window, (place >> 1) as usize, place & 1 != 0, text) as u64
}

pub const WM_DROP_FILES: u32 = 0x0233;

/// `WM_DROPFILES`, whose block is of no use in another process. It is freed here, because whoever
/// receives it frees its own. Returns one if it has arrived.
pub unsafe fn send_files(window: u64, process: u32, block: u64, ms: u32) -> Result<u64, Status> {
    // SAFETY: the caller answers for the block.
    unsafe {
        let data = GlobalLock(block);
        if data.is_null() {
            return Ok(0);
        }
        let size = GlobalSize(block);
        let shared = Shared::new(process, size);
        if let Ok(shared) = &shared {
            ptr::copy_nonoverlapping(data, shared.view, size);
        }
        GlobalUnlock(block);
        let answer = shared?.send(window, notice::DROP_FILES, size as u64, ms)?;
        if answer == 1 {
            GlobalFree(block);
        }
        Ok(answer)
    }
}

/// Leaves it in the queue of the window, as if it came from this process.
pub fn receive_files(window: u64, size: u64, section: u64) -> u64 {
    const MOVABLE: u32 = 2;
    let Some(received) = Received::open(section) else {
        return 0;
    };
    let size = size as usize;
    // SAFETY: the section has that size, which `send_files` has given.
    unsafe {
        let block = GlobalAlloc(MOVABLE, size);
        let target = GlobalLock(block);
        if target.is_null() {
            return 0;
        }
        ptr::copy_nonoverlapping(received.view, target, size);
        GlobalUnlock(block);
        let is_left = message::post(window, WM_DROP_FILES, block, 0);
        if !is_left {
            GlobalFree(block);
        }
        is_left as u64
    }
}
