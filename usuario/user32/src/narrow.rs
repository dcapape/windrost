//! Messages with texts between the functions ending in `A` and those ending in `W`: if the sender
//! and the receiver do not use the same kind of character, they are converted.

use crate::native::{info, wm};
use crate::text::{give, give_narrow, units, wide};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

/// What a message carries.
enum Carries {
    /// A text ending in a null in `lparam`.
    Text,
    /// Space for a text; `wparam` units fit.
    Space,
    /// Space for whatever its length is, which this other message tells.
    Measured(u32),
    /// Space for a text without a null; how many fit goes in the first unit.
    Line,
    /// What describes a window inside another, with its class and its title.
    Document,
    /// Nothing, but the answer is the length of what this other message gives.
    Length(u32),
}

const LIST_GET: u32 = 0x189;
const LIST_LENGTH: u32 = 0x18A;
const COMBO_GET: u32 = 0x148;
const COMBO_LENGTH: u32 = 0x149;

/// Lists drawn by the program can store numbers instead of texts.
fn has_strings(window: u64, flag: u32) -> bool {
    const OWNER_DRAWN: u32 = 0x30;
    info(window).is_some_and(|info| info.style & OWNER_DRAWN == 0 || info.style & flag != 0)
}

fn carries(window: u64, message: u32) -> Option<Carries> {
    let found = match message {
        wm::SET_TEXT | 0xC2 => Carries::Text,
        wm::GET_TEXT => Carries::Space,
        wm::GET_TEXT_LENGTH => Carries::Length(wm::GET_TEXT),
        0xC4 => Carries::Line,
        0x180 | 0x181 | 0x18C | 0x18D | 0x18F | 0x196 | 0x1A2 => Carries::Text,
        LIST_GET => Carries::Measured(LIST_LENGTH),
        LIST_LENGTH => Carries::Length(LIST_GET),
        0x143 | 0x145 | 0x14A | 0x14C | 0x14D | 0x158 => Carries::Text,
        COMBO_GET => Carries::Measured(COMBO_LENGTH),
        COMBO_LENGTH => Carries::Length(COMBO_GET),
        0x220 => Carries::Document,
        _ => return None,
    };
    let strings = match message {
        0x180..=0x1A2 => has_strings(window, 0x40),
        0x143..=0x158 => has_strings(window, 0x200),
        _ => true,
    };
    strings.then_some(found)
}

/// A message from someone who uses `A` to someone who uses `W`. `send` delivers it.
pub fn to_wide(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    send: &dyn Fn(u32, u64, u64) -> u64,
) -> u64 {
    let Some(carries) = carries(window, message) else {
        return send(message, wparam, lparam);
    };
    // Each letter takes at least one byte: this space is enough.
    let ask = |message: u32, wparam: u64, room: usize| {
        let mut text = alloc::vec![0u16; room + 1];
        let answer = send(message, wparam, text.as_mut_ptr() as u64);
        let count = text.iter().position(|&unit| unit == 0).unwrap_or(room);
        text.truncate(count);
        (answer, text)
    };
    // SAFETY: the sender of the message answers for its pointers.
    unsafe {
        match carries {
            Carries::Text if lparam == 0 => send(message, wparam, lparam),
            Carries::Text => {
                let text = wide(lparam as *const u8);
                send(message, wparam, text.as_ptr() as u64)
            }
            Carries::Document => {
                let (document, _texts) = crate::mdi::Document::widened(lparam);
                send(message, wparam, &raw const document as u64)
            }
            Carries::Space => {
                let (_, text) = ask(message, wparam, wparam as usize);
                give_narrow(&text, lparam as *mut u8, wparam as i32) as u64
            }
            Carries::Measured(length) => {
                let room = send(length, wparam, 0);
                if room as i32 == -1 {
                    return room;
                }
                let (_, text) = ask(message, wparam, room as usize);
                give_narrow(&text, lparam as *mut u8, i32::MAX) as u64
            }
            Carries::Line => {
                let target = lparam as *mut u8;
                let room = target.cast::<u16>().read_unaligned();
                let mut text = alloc::vec![0u16; room as usize + 1];
                text[0] = room;
                let count = send(message, wparam, text.as_mut_ptr() as u64) as usize;
                let text = String::from_utf16_lossy(&text[..count.min(room as usize)]);
                let mut count = text.len().min(room as usize);
                while !text.is_char_boundary(count) {
                    count -= 1;
                }
                core::ptr::copy_nonoverlapping(text.as_ptr(), target, count);
                if count < room as usize {
                    *target.add(count) = 0;
                }
                count as u64
            }
            Carries::Length(get) => {
                let length = send(message, wparam, lparam);
                if length as i32 <= 0 {
                    return length;
                }
                let wparam = match get {
                    wm::GET_TEXT => length + 1,
                    _ => wparam,
                };
                let (_, text) = ask(get, wparam, length as usize);
                String::from_utf16_lossy(&text).len() as u64
            }
        }
    }
}

/// A message from someone who uses `W` to someone who uses `A`.
pub fn from_wide(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    send: &dyn Fn(u32, u64, u64) -> u64,
) -> u64 {
    let Some(carries) = carries(window, message) else {
        return send(message, wparam, lparam);
    };
    const MOST: usize = 3;
    let ask = |message: u32, wparam: u64, room: usize| {
        let mut text = alloc::vec![0u8; room + 1];
        send(message, wparam, text.as_mut_ptr() as u64);
        // SAFETY: the last byte is always null.
        let mut text = unsafe { wide(text.as_ptr()) };
        text.pop();
        text
    };
    // SAFETY: the sender of the message answers for its pointers.
    unsafe {
        match carries {
            Carries::Text if lparam == 0 => send(message, wparam, lparam),
            Carries::Text => {
                let text = units(lparam as *const u16);
                let mut bytes = alloc::vec![0u8; text.len() * MOST + 1];
                give_narrow(text, bytes.as_mut_ptr(), bytes.len() as i32);
                send(message, wparam, bytes.as_ptr() as u64)
            }
            // The receiver is always from here, and expects the wide ones.
            Carries::Document => send(message, wparam, lparam),
            Carries::Space => {
                let room = wparam as usize * MOST;
                let text = ask(message, room as u64 + 1, room + 1);
                give(&text, lparam as *mut u16, wparam as i32) as u64
            }
            Carries::Measured(length) => {
                let room = send(length, wparam, 0);
                if room as i32 == -1 {
                    return room;
                }
                let text = ask(message, wparam, room as usize);
                give(&text, lparam as *mut u16, i32::MAX) as u64
            }
            Carries::Line => {
                let target = lparam as *mut u16;
                let room = target.read_unaligned() as usize;
                let mut bytes: Vec<u8> = alloc::vec![0; room * MOST + 2];
                bytes[..2].copy_from_slice(&((room * MOST) as u16).to_le_bytes());
                let count = send(message, wparam, bytes.as_mut_ptr() as u64) as usize;
                let text = String::from_utf8_lossy(&bytes[..count.min(room * MOST)]);
                let text: Vec<u16> = text.encode_utf16().take(room).collect();
                core::ptr::copy_nonoverlapping(text.as_ptr(), target, text.len());
                text.len() as u64
            }
            Carries::Length(get) => {
                let length = send(message, wparam, lparam);
                if length as i32 <= 0 {
                    return length;
                }
                let wparam = match get {
                    wm::GET_TEXT => length + 1,
                    _ => wparam,
                };
                ask(get, wparam, length as usize).len() as u64
            }
        }
    }
}

/// The functions of the controls from here, which always expect `W` texts.
static OURS: Lock<Vec<u64>> = Lock::new(Vec::new());

pub fn add_ours(procedure: u64) {
    OURS.lock().push(procedure);
}

pub fn is_ours(procedure: u64) -> bool {
    OURS.lock().contains(&procedure)
}
