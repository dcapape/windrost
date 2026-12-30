//! `setx`: saves environment variables for the programs opened from then on.

use ordenes::line::{Line, function, wide};
use ordenes::registry::{
    EXPAND_SZ, Path, READ, SZ, WRITE, is_text, number, text_data, units, until_null,
};
use ordenes::{Result, failure, say};
use std::ffi::c_void;

const USER: &str = r"HKCU\Environment";
const MACHINE: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
const SYNTAX: &str = "ERROR: Invalid syntax.\r\nType \"SETX /?\" for usage.";

/// Tells the windows, such as the desktop, that there are new variables.
fn announce() {
    type Send = unsafe extern "system" fn(
        window: usize,
        message: u32,
        wide: usize,
        long: *const u16,
        flags: u32,
        time: u32,
        result: *mut usize,
    ) -> isize;
    const EVERYONE: usize = 0xFFFF;
    const SETTING_CHANGE: u32 = 0x1A;
    const ABORT_IF_HUNG: u32 = 2;
    let Some(send) = function(c"user32.dll", c"SendMessageTimeoutW") else {
        return;
    };
    let mut result = 0;
    // SAFETY: it is the signature of that function, and the text lasts until the end of the call.
    unsafe {
        let send = std::mem::transmute::<*const c_void, Send>(send);
        let what = wide("Environment");
        send(
            EVERYONE,
            SETTING_CHANGE,
            0,
            what.as_ptr(),
            ABORT_IF_HUNG,
            1000,
            &mut result,
        );
    }
}

/// The value there is in a place of the registry: `HKLM\…\Name`.
fn from_registry(place: &str) -> Result<String> {
    let missing = || {
        failure(
            1,
            "ERROR: Unable to find the specified registry key or value.",
        )
    };
    let path = Path::parse(place).ok_or_else(missing)?;
    let (key, name) = path.split().ok_or_else(missing)?;
    let value = key
        .open(READ)
        .and_then(|key| key.value(name))
        .map_err(|_| missing())?;
    if is_text(value.kind) {
        return Ok(until_null(&units(&value.data)));
    }
    let number = number(value.kind, &value.data).ok_or_else(missing)?;
    Ok(number.to_string())
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let bad = || failure(1, SYNTAX);
    let line = Line::parse(arguments, &["m", "k="], false, |_| bad())?;
    let (name, value) = match (&line.rest[..], line.value("k")) {
        ([name, value], None) => (name, value.clone()),
        ([name], Some(place)) => (name, from_registry(place)?),
        _ => return Err(bad()),
    };
    if name.is_empty() || name.contains('=') {
        return Err(bad());
    }
    let place = if line.has("m") { MACHINE } else { USER };
    let kind = if value.matches('%').count() > 1 {
        EXPAND_SZ
    } else {
        SZ
    };
    let path = Path::parse(place).ok_or_else(bad)?;
    let done = path
        .create(WRITE)
        .and_then(|(key, _)| key.set(name, kind, &text_data(&value)));
    if done.is_err() {
        return Err(failure(1, "ERROR: Access to the registry path is denied."));
    }
    announce();
    say!("");
    say!("SUCCESS: Specified value was saved.");
    Ok(0)
}
