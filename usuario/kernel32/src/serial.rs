//! Serial ports. windrost uses whichever there is for its own messages and does not let programs have
//! it: opening `COM1` fails, so no handle can belong to one. This is what Windows answers when it
//! is given, for example, a file.

use crate::text::wide;
use crate::{Bool, FALSE, TRUE, error, fail};

macro_rules! not_serial {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            const INVALID_FUNCTION: u32 = 1;
            fail(INVALID_FUNCTION)
        }
    )* };
}

not_serial! {
    ClearCommBreak ClearCommError EscapeCommFunction GetCommConfig GetCommMask
    GetCommModemStatus GetCommProperties GetCommState GetCommTimeouts PurgeComm SetCommBreak
    SetCommConfig SetCommMask SetCommState SetCommTimeouts SetupComm TransmitCommChar
    WaitCommEvent
}

/// There are none to open.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCommPorts(_ports: *mut u32, _size: u32, found: *mut u32) -> u32 {
    unsafe { *found = 0 };
    error::FILE_NOT_FOUND
}

/// `DCB`: how to talk through the port.
#[repr(C)]
pub struct Settings {
    length: u32,
    speed: u32,
    flags: u32,
    reserved: u16,
    limits: [u16; 2],
    byte_size: u8,
    parity: u8,
    stop_bits: u8,
    signs: [u8; 5],
    reserved_too: u16,
}

/// Understands `9600,n,8,1` and `baud=9600 parity=N data=8 stop=1`, perhaps with `COM1:` in front.
/// Whatever is not given stays as it is.
unsafe fn build(text: &str, target: *mut Settings) -> Option<()> {
    let text = match text.split_once(':') {
        Some((port, rest)) if port.to_ascii_uppercase().starts_with("COM") => rest,
        _ => text,
    };
    // SAFETY: the caller guarantees it.
    let settings = unsafe { &mut *target };
    let parity = |name: &str| "noems".find(&name.to_ascii_lowercase()[..]);
    let stops = |count: &str| ["1", "1.5", "2"].iter().position(|&known| known == count);
    let text = text.trim();
    if !text.contains('=') {
        let mut parts = text.split(',').map(str::trim);
        settings.speed = parts.next()?.parse().ok()?;
        if let Some(name) = parts.next() {
            settings.parity = parity(name).filter(|_| name.len() == 1)? as u8;
        }
        if let Some(bits) = parts.next() {
            settings.byte_size = bits.parse().ok()?;
        }
        if let Some(count) = parts.next() {
            settings.stop_bits = stops(count)? as u8;
        }
        return Some(());
    }
    for part in text.split_ascii_whitespace() {
        let (name, value) = part.split_once('=')?;
        let is_on = value.eq_ignore_ascii_case("on");
        let mut set = |place: u32, bits: u32, value: u32| {
            settings.flags = settings.flags & !(bits << place) | value << place;
        };
        match &name.to_ascii_lowercase()[..] {
            "baud" => settings.speed = value.parse().ok()?,
            "parity" => settings.parity = parity(value).filter(|_| value.len() == 1)? as u8,
            "data" => settings.byte_size = value.parse().ok()?,
            "stop" => settings.stop_bits = stops(value)? as u8,
            "octs" => set(2, 1, is_on as u32),
            "odsr" => set(3, 1, is_on as u32),
            "idsr" => set(6, 1, is_on as u32),
            "xon" => set(8, 3, if is_on { 3 } else { 0 }),
            "dtr" => set(
                4,
                3,
                if value.eq_ignore_ascii_case("hs") {
                    2
                } else {
                    is_on as u32
                },
            ),
            "rts" => set(
                12,
                3,
                match &value.to_ascii_lowercase()[..] {
                    "hs" => 2,
                    "tg" => 3,
                    _ => is_on as u32,
                },
            ),
            "to" => {}
            _ => return None,
        }
    }
    Some(())
}

fn answer(done: Option<()>) -> Bool {
    match done {
        Some(()) => TRUE,
        None => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBW(text: *const u16, target: *mut Settings) -> Bool {
    unsafe {
        let text = alloc::string::String::from_utf16_lossy(wide(text));
        answer(build(&text, target))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBA(text: *const u8, target: *mut Settings) -> Bool {
    if text.is_null() {
        return FALSE;
    }
    unsafe {
        let text = core::ffi::CStr::from_ptr(text.cast()).to_string_lossy();
        answer(build(&text, target))
    }
}
