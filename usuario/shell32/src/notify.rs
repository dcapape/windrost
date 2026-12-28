//! The notification area: the icons that programs put next to the clock.
//!
//! As in Windows, whoever draws the taskbar has a window of the class `Shell_TrayWnd`, and each
//! request reaches it as a `WM_COPYDATA`. Without that window there is no notification area, and
//! everything fails.

use crate::lazy::lazy;
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, S_OK, SetLastError};
use alloc::vec::Vec;
use core::{ptr, slice};

type Bool = i32;

lazy! { c"user32.dll":
    fn FindWindowW(class: *const u16, title: *const u16) -> u64;
    fn SendMessageTimeoutW(
        window: u64,
        message: u32,
        wide: u64,
        long: u64,
        flags: u32,
        ms: u32,
        result: *mut u64
    ) -> u64;
}

/// `COPYDATASTRUCT`.
#[repr(C)]
struct CopyData {
    kind: u64,
    size: u32,
    data: *const u8,
}

const SIGNATURE: u32 = 0x3475_3423;
/// What the messages are about.
const NOTIFY: u64 = 1;
const PLACE: u64 = 3;

/// Asks the taskbar. `None` if there is none, or if it does not answer.
fn ask(sender: u64, kind: u64, data: &[u8]) -> Option<u64> {
    const COPY_DATA: u32 = 0x004A;
    const ABORT_IF_HUNG: u32 = 2;
    const PATIENCE: u32 = 4000;
    const FILE_NOT_FOUND: u32 = 2;
    let class = terminated(&wide("Shell_TrayWnd"));
    let copy = CopyData {
        kind,
        size: data.len() as u32,
        data: data.as_ptr(),
    };
    let mut result = 0;
    // SAFETY: the texts end in a null, and the data lives during the call.
    unsafe {
        let window = FindWindowW(class.as_ptr(), ptr::null());
        if window == 0 {
            SetLastError(FILE_NOT_FOUND);
            return None;
        }
        let copy = &raw const copy as u64;
        let flags = ABORT_IF_HUNG;
        let sent = SendMessageTimeoutW(
            window,
            COPY_DATA,
            sender,
            copy,
            flags,
            PATIENCE,
            &mut result,
        );
        (sent != 0).then_some(result)
    }
}

/// Where the parts of a `NOTIFYICONDATA` start.
struct Shape {
    /// Bytes of a letter.
    letter: usize,
    /// The tip of the first version was shorter.
    first_version: usize,
    whole: usize,
    state: usize,
    text: usize,
    version: usize,
    title: usize,
    flags: usize,
    id: usize,
    balloon_icon: usize,
}

const WIDE: Shape = Shape {
    letter: 2,
    first_version: 168,
    whole: 976,
    state: 296,
    text: 304,
    version: 816,
    title: 820,
    flags: 948,
    id: 952,
    balloon_icon: 968,
};
const NARROW: Shape = Shape {
    letter: 1,
    first_version: 104,
    whole: 528,
    state: 168,
    text: 176,
    version: 432,
    title: 436,
    flags: 500,
    id: 504,
    balloon_icon: 520,
};
const WINDOW: usize = 8;
const ICON: usize = 32;
const TIP: usize = 40;

/// The structure as it travels: with letters of 16 bits and handles of 32.
unsafe fn packed(message: u32, data: *const u8, shape: &Shape) -> Option<(u64, Vec<u8>)> {
    const TIP_LETTERS: usize = 128;
    const FIRST_TIP_LETTERS: usize = 64;
    const TEXT_LETTERS: usize = 256;
    const TITLE_LETTERS: usize = 64;
    /// `cbSize` of what is sent.
    const PACKED: u32 = 956;
    if data.is_null() {
        return None;
    }
    // SAFETY: the caller answers for as many bytes as its first field says.
    let given = unsafe {
        let size = data.cast::<u32>().read_unaligned() as usize;
        if size < shape.first_version {
            return None;
        }
        slice::from_raw_parts(data, size.min(shape.whole))
    };
    let mut all = given.to_vec();
    all.resize(shape.whole, 0);
    let bytes = |at: usize, count: usize| &all[at..at + count];
    let word = |at: usize| bytes(at, 4);
    let letters = |at: usize, count: usize| -> Vec<u8> {
        let mut text: Vec<u16> = match shape.letter {
            2 => {
                let units = bytes(at, count * 2).as_chunks::<2>().0.iter();
                units.map(|&unit| u16::from_le_bytes(unit)).collect()
            }
            _ => {
                let text = bytes(at, count).split(|&byte| byte == 0).next();
                alloc::string::String::from_utf8_lossy(text.unwrap_or_default())
                    .encode_utf16()
                    .collect()
            }
        };
        text.truncate(count - 1);
        text.resize(count, 0);
        text.into_iter().flat_map(u16::to_le_bytes).collect()
    };
    let tip = if given.len() == shape.first_version {
        let mut tip = letters(TIP, FIRST_TIP_LETTERS);
        tip.resize(TIP_LETTERS * 2, 0);
        tip
    } else {
        letters(TIP, TIP_LETTERS)
    };
    let window = u64::from_le_bytes(*bytes(WINDOW, 8).first_chunk()?);
    let parts: [&[u8]; 14] = [
        &SIGNATURE.to_le_bytes(),
        &message.to_le_bytes(),
        &PACKED.to_le_bytes(),
        word(WINDOW),
        // The number, the flags and the message for the window.
        bytes(WINDOW + 8, 12),
        word(ICON),
        &tip,
        // The state and its mask.
        bytes(shape.state, 8),
        &letters(shape.text, TEXT_LETTERS),
        word(shape.version),
        &letters(shape.title, TITLE_LETTERS),
        word(shape.flags),
        bytes(shape.id, 16),
        word(shape.balloon_icon),
    ];
    Some((window, parts.concat()))
}

unsafe fn notify(message: u32, data: *const u8, shape: &Shape) -> Bool {
    const INVALID_PARAMETER: u32 = 87;
    // SAFETY: the caller answers for the structure.
    match unsafe { packed(message, data, shape) } {
        Some((window, data)) => {
            ask(window, NOTIFY, &data).is_some_and(|answer| answer != 0) as Bool
        }
        None => {
            // SAFETY: it has no requirements.
            unsafe { SetLastError(INVALID_PARAMETER) };
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_NotifyIconW(message: u32, data: *const u8) -> Bool {
    unsafe { notify(message, data, &WIDE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_NotifyIconA(message: u32, data: *const u8) -> Bool {
    unsafe { notify(message, data, &NARROW) }
}

/// `NOTIFYICONIDENTIFIER`.
#[repr(C)]
pub struct Identifier {
    size: u32,
    window: u64,
    id: u32,
    guid: [u8; 16],
}

/// Where an icon is in the screen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Shell_NotifyIconGetRect(
    icon: *const Identifier,
    target: *mut [i32; 4],
) -> i32 {
    const CORNER: u32 = 1;
    const SIZE: u32 = 2;
    // SAFETY: the caller answers for the pointers.
    let Some(icon) = (unsafe { icon.as_ref() }) else {
        return E_INVALIDARG;
    };
    if icon.size as usize != size_of::<Identifier>() || target.is_null() {
        return E_INVALIDARG;
    }
    let pair = |what: u32| {
        let numbers = [SIGNATURE, what, 40, icon.window as u32, icon.id];
        let mut data = numbers.map(u32::to_le_bytes).concat();
        data.extend(icon.guid);
        let answer = ask(icon.window, PLACE, &data).filter(|&answer| answer != 0)?;
        Some((answer as i16 as i32, (answer >> 16) as i16 as i32))
    };
    let (Some((x, y)), Some((width, height))) = (pair(CORNER), pair(SIZE)) else {
        return E_FAIL;
    };
    // SAFETY: as above.
    unsafe { *target = [x, y, x + width, y + height] };
    S_OK
}
