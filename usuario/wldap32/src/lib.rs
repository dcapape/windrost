//! `wldap32.dll` of windrost: directories of users and computers (LDAP). There is no client, so no
//! session gets to open and the rest never has one to work with. What does not need a server is
//! real: the texts of the errors, the conversions and the lists.

#![no_std]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

comun::runtime!();

mod numbers;

use alloc::vec::Vec;
use core::slice;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SUCCESS: u32 = 0;
const PARAM_ERROR: u32 = 0x59;
const NOT_SUPPORTED: u32 = 0x5C;

static LAST: AtomicU32 = AtomicU32::new(SUCCESS);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        other: u64,
        used: u64,
    ) -> i32;
}

// --- What needs a server ---

/// Opening a session: there is none, and `LdapGetLastError` says why.
extern "C" fn no_session() -> u64 {
    LAST.store(NOT_SUPPORTED, Relaxed);
    0
}

extern "C" fn not_supported() -> u32 {
    LAST.store(NOT_SUPPORTED, Relaxed);
    NOT_SUPPORTED
}

/// Those that give the number of the message sent, or this one if it could not be.
extern "C" fn no_message() -> u32 {
    LAST.store(NOT_SUPPORTED, Relaxed);
    u32::MAX
}

/// Without a session.
extern "C" fn bad_session() -> u32 {
    PARAM_ERROR
}

/// What is looked for in an answer: there is none.
extern "C" fn nothing() -> u64 {
    0
}

/// Releasing what has never been given.
extern "C" fn release() -> u32 {
    SUCCESS
}

/// `LBER_ERROR`.
extern "C" fn no_element() -> u32 {
    u32::MAX
}

// --- What does not ---

extern "C" fn last_error() -> u32 {
    LAST.load(Relaxed)
}

/// How many there are in a list that ends in a null.
unsafe extern "C" fn count(list: *const u64) -> u32 {
    if list.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let there = |&at: &usize| unsafe { *list.add(at) } != 0;
    (0..).take_while(there).count() as u32
}

/// The result codes of RFC 4511, and those that a client adds.
macro_rules! errors {
    ($($code:literal: $text:literal => $windows:literal;)*) => {
        fn describe(code: u32) -> (*const u8, *const u16) {
            match code {
                $($code => {
                    const LONG: [u16; $text.len() + 1] = widen($text);
                    (concat!($text, "\0").as_ptr(), const { &LONG }.as_ptr())
                })*
                _ => {
                    const TEXT: &str = "Unknown Error";
                    const LONG: [u16; TEXT.len() + 1] = widen(TEXT);
                    (c"Unknown Error".as_ptr().cast(), const { &LONG }.as_ptr())
                }
            }
        }

        fn to_windows(code: u32) -> u32 {
            const GENERAL: u32 = 31;
            match code {
                $($code => $windows,)*
                _ => GENERAL,
            }
        }
    };
}

const fn widen<const N: usize>(text: &str) -> [u16; N] {
    let mut units = [0; N];
    let mut at = 0;
    while at < text.len() {
        units[at] = text.as_bytes()[at] as u16;
        at += 1;
    }
    units
}

errors! {
    0x00: "Success" => 0;
    0x01: "Operations Error" => 31;
    0x02: "Protocol Error" => 31;
    0x03: "Timelimit Exceeded" => 1460;
    0x04: "Sizelimit Exceeded" => 234;
    0x05: "Compare False" => 31;
    0x06: "Compare True" => 0;
    0x07: "Authentication Method Not Supported" => 5;
    0x08: "Strong Authentication Required" => 5;
    0x0A: "Referral" => 31;
    0x0B: "Administration Limit Exceeded" => 31;
    0x0C: "Unavailable Critical Extension" => 50;
    0x0D: "Confidentiality Required" => 31;
    0x0E: "SASL Bind in Progress" => 31;
    0x10: "No Such Attribute" => 31;
    0x11: "Undefined Type" => 31;
    0x12: "Inappropriate Matching" => 31;
    0x13: "Constraint Violation" => 31;
    0x14: "Attribute or Value Exists" => 183;
    0x15: "Invalid Syntax" => 87;
    0x20: "No Such Object" => 2;
    0x21: "Alias Problem" => 31;
    0x22: "Invalid DN Syntax" => 87;
    0x24: "Alias Dereference Problem" => 31;
    0x30: "Inappropriate Authentication" => 5;
    0x31: "Invalid Credentials" => 1326;
    0x32: "Insufficient Rights" => 5;
    0x33: "Busy" => 170;
    0x34: "Unavailable" => 1722;
    0x35: "Unwilling To Perform" => 31;
    0x36: "Loop Detected" => 31;
    0x40: "Naming Violation" => 87;
    0x41: "Object Class Violation" => 87;
    0x42: "Not Allowed on Non-Leaf" => 31;
    0x43: "Not Allowed on RDN" => 31;
    0x44: "Already Exists" => 183;
    0x45: "No Object Class Modifications" => 31;
    0x50: "Other" => 31;
    0x51: "Server Down" => 58;
    0x52: "Local Error" => 31;
    0x53: "Encoding Error" => 31;
    0x54: "Decoding Error" => 31;
    0x55: "Timeout" => 1460;
    0x56: "Unknown Authentication" => 31;
    0x57: "Filter Error" => 87;
    0x58: "User Cancelled" => 1223;
    0x59: "Parameter Error" => 87;
    0x5A: "No Memory" => 8;
    0x5B: "Connect Error" => 1225;
    0x5C: "Not Supported" => 50;
    0x5D: "Control Not Found" => 31;
    0x5E: "No Results Returned" => 259;
    0x5F: "More Results To Return" => 234;
    0x60: "Client Loop" => 31;
    0x61: "Referral Limit Exceeded" => 31;
}

/// The program does not release it.
extern "C" fn text_of(code: u32) -> *const u8 {
    describe(code).0
}

extern "C" fn wide_text_of(code: u32) -> *const u16 {
    describe(code).1
}

extern "C" fn map_error(code: u32) -> u32 {
    to_windows(code)
}

const UTF8: u32 = 65001;

unsafe extern "C" fn to_unicode(source: *const u8, size: i32, target: *mut u16, room: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { MultiByteToWideChar(UTF8, 0, source, size, target, room) }
}

unsafe extern "C" fn to_utf8(source: *const u16, size: i32, target: *mut u8, room: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { WideCharToMultiByte(UTF8, 0, source, size, target, room, 0, 0) }
}

/// Any bytes, written so that they can go in a filter (RFC 4515): `\XX`, whether or not they need
/// it. It gives the size with its null if there is no room.
unsafe fn escape<T: From<u8>>(source: *const u8, size: u32, target: *mut T, room: u32) -> u32 {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let needed = size as usize * 3 + 1;
    if target.is_null() {
        return needed as u32;
    }
    if (room as usize) < needed {
        return PARAM_ERROR;
    }
    // SAFETY: the caller guarantees both sizes.
    unsafe {
        let source = match size {
            0 => &[],
            _ => slice::from_raw_parts(source, size as usize),
        };
        let pairs = source.iter().flat_map(|&byte| {
            [
                b'\\',
                DIGITS[byte as usize >> 4],
                DIGITS[byte as usize & 15],
            ]
        });
        let whole: Vec<u8> = pairs.chain([0]).collect();
        for (at, byte) in whole.into_iter().enumerate() {
            target.add(at).write(byte.into());
        }
    }
    SUCCESS
}

unsafe extern "C" fn escape_narrow(
    source: *const u8,
    size: u32,
    target: *mut u8,
    room: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { escape(source, size, target, room) }
}

/// Here the room is also in characters.
unsafe extern "C" fn escape_wide(source: *const u8, size: u32, target: *mut u16, room: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { escape(source, size, target, room) }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_wldap32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
