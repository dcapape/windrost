//! `chcp`, `timeout`, `choice` and `clip`: the ones that deal with the console and the clipboard.

use ordenes::line::{Line, invalid_switch, last_error, wide};
use ordenes::{Result, failure, print, say};
use std::ffi::c_void;
use std::io::{self, IsTerminal, Read};
use std::ptr;
use std::thread::sleep;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

/// `INPUT_RECORD`, with what matters of a key.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Record {
    kind: u16,
    unused: u16,
    is_down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    letter: u16,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> Handle;
    fn GetNumberOfConsoleInputEvents(console: Handle, count: *mut u32) -> i32;
    fn ReadConsoleInputW(console: Handle, to: *mut Record, count: u32, read: *mut u32) -> i32;
    fn GetConsoleOutputCP() -> u32;
    fn SetConsoleCP(page: u32) -> i32;
    fn SetConsoleOutputCP(page: u32) -> i32;
    fn GlobalAlloc(flags: u32, size: usize) -> Handle;
    fn GlobalLock(memory: Handle) -> *mut c_void;
    fn GlobalUnlock(memory: Handle) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(window: Handle) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: Handle) -> Handle;
    fn CloseClipboard() -> i32;
}

pub fn chcp(arguments: &[String]) -> Result<u8> {
    let [page] = arguments else {
        if !arguments.is_empty() {
            return Err(failure(
                1,
                format!("Parameter format not correct - {}", arguments[1]),
            ));
        }
        // SAFETY: it has no requirements.
        say!("Active code page: {}", unsafe { GetConsoleOutputCP() });
        return Ok(0);
    };
    let bad = || failure(1, format!("Parameter format not correct - {page}"));
    let page = page.parse().map_err(|_| bad())?;
    // SAFETY: they have no requirements.
    if unsafe { SetConsoleCP(page) == 0 || SetConsoleOutputCP(page) == 0 } {
        return Err(failure(1, "Invalid code page"));
    }
    say!("Active code page: {page}");
    Ok(0)
}

/// The letter of a key that has been pressed, if there is one. The ones without a letter are zero.
fn key() -> Option<char> {
    const KEY: u16 = 1;
    const MODIFIERS: [u16; 6] = [0x10, 0x11, 0x12, 0x14, 0x90, 0x91];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let console = GetStdHandle(-10_i32 as u32);
        loop {
            let mut count = 0;
            if GetNumberOfConsoleInputEvents(console, &mut count) == 0 || count == 0 {
                return None;
            }
            let mut record = Record::default();
            if ReadConsoleInputW(console, &mut record, 1, &mut count) == 0 {
                return None;
            }
            if record.kind == KEY && record.is_down != 0 && !MODIFIERS.contains(&record.key) {
                return Some(char::from_u32(record.letter as u32).unwrap_or('\0'));
            }
        }
    }
}

const STEP: Duration = Duration::from_millis(30);

pub fn timeout(arguments: &[String]) -> Result<u8> {
    const SYNTAX: &str = "ERROR: Invalid syntax.\r\nType \"TIMEOUT /?\" for usage.";
    let mut line = Line::parse(arguments, &["t=", "nobreak"], false, |_| failure(1, SYNTAX))?;
    let time = line.value("t").map(str::to_owned);
    let time = time
        .or_else(|| line.rest.pop())
        .ok_or_else(|| failure(1, SYNTAX))?;
    if !line.rest.is_empty() {
        return Err(failure(1, SYNTAX));
    }
    let seconds = time
        .parse::<i64>()
        .ok()
        .filter(|time| (-1..=99999).contains(time));
    let seconds = seconds.ok_or_else(|| {
        let text = "ERROR: Invalid value for timeout (/T) specified. Valid range is -1 to 99999 \
                    seconds.";
        failure(1, text)
    })?;
    if !io::stdin().is_terminal() {
        let text = "ERROR: Input redirection is not supported, exiting the process immediately.";
        return Err(failure(1, text));
    }
    let can_skip = !line.has("nobreak");
    // What had been typed before does not count.
    while key().is_some() {}
    if seconds < 0 {
        match can_skip {
            true => print(format_args!("\r\nPress any key to continue ...")),
            false => print(format_args!("\r\nPress CTRL+C to quit ...")),
        }
        while !(key().is_some() && can_skip) {
            sleep(STEP);
        }
        say!("");
        return Ok(0);
    }
    let what = match can_skip {
        true => "press a key to continue ...",
        false => "press CTRL+C to quit ...",
    };
    let start = Instant::now();
    let width = seconds.to_string().len();
    let mut shown = None;
    print(format_args!("\r\n"));
    loop {
        let left = seconds - start.elapsed().as_secs() as i64;
        if shown != Some(left) {
            shown = Some(left);
            print(format_args!(
                "\rWaiting for {:>width$} seconds, {what}",
                left.max(0)
            ));
        }
        if left <= 0 || (key().is_some() && can_skip) {
            break;
        }
        sleep(STEP);
    }
    say!("");
    Ok(0)
}

pub fn choice(arguments: &[String]) -> Result<u8> {
    let bad = |text: &str| {
        failure(
            255,
            format!("ERROR: {text}\r\nType \"CHOICE /?\" for usage."),
        )
    };
    let known = ["c=", "n", "cs", "t=", "d=", "m="];
    let line = Line::parse(arguments, &known, false, |_| bad("Invalid syntax."))?;
    if !line.rest.is_empty() {
        return Err(bad("Invalid syntax."));
    }
    let is_exact = line.has("cs");
    let fold = |c: char| if is_exact { c } else { c.to_ascii_uppercase() };
    let choices: Vec<char> = line.value("c").unwrap_or("YN").chars().map(fold).collect();
    let is_repeated = |(index, c): (usize, &char)| choices[..index].contains(c);
    if choices.is_empty() || choices.iter().enumerate().any(is_repeated) {
        return Err(bad("Invalid syntax. Duplicate or missing choices."));
    }
    let index = |c: char| choices.iter().position(|&one| one == fold(c));
    let automatic = match (line.value("t"), line.value("d")) {
        (None, None) => None,
        (Some(time), Some(default)) => {
            let time = time.parse::<u64>().ok().filter(|&time| time < 10_000);
            let default = default.chars().next().and_then(index);
            Some((
                time.ok_or_else(|| bad("Invalid syntax. The timeout must be from 0 to 9999."))?,
                default.ok_or_else(|| bad("Invalid syntax. The default is not a choice."))?,
            ))
        }
        _ => return Err(bad("Invalid syntax. /T and /D go together.")),
    };
    if let Some(text) = line.value("m") {
        print(format_args!("{text}"));
    }
    if !line.has("n") {
        let list: Vec<String> = choices.iter().map(char::to_string).collect();
        let space = if line.has("m") { " " } else { "" };
        print(format_args!("{space}[{}]?", list.join(",")));
    }
    let start = Instant::now();
    let is_console = io::stdin().is_terminal();
    let chosen = loop {
        if let Some((time, default)) = automatic
            && start.elapsed().as_secs() >= time
        {
            break default;
        }
        let letter = if is_console {
            let Some(letter) = key() else {
                sleep(STEP);
                continue;
            };
            letter
        } else {
            let mut byte = [0];
            match io::stdin().read(&mut byte) {
                Ok(1) => byte[0] as char,
                _ => match automatic {
                    Some((_, default)) => break default,
                    None => {
                        return Err(failure(
                            255,
                            "ERROR: The file is either empty or does not contain the valid choices.",
                        ));
                    }
                },
            }
        };
        match index(letter) {
            Some(chosen) => break chosen,
            // The bell.
            None if is_console => print(format_args!("\x07")),
            None => {}
        }
    };
    say!("{}", choices[chosen]);
    Ok(chosen as u8 + 1)
}

/// What is in the input, as text, whichever way it is written.
fn decode(data: &[u8]) -> String {
    let units = |data: &[u8]| -> String {
        let units = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or('\u{fffd}'))
            .collect()
    };
    match data {
        [0xFF, 0xFE, rest @ ..] => units(rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

pub fn clip(arguments: &[String]) -> Result<u8> {
    const MOVEABLE: u32 = 2;
    const UNICODE: u32 = 13;
    if let Some(argument) = arguments.first() {
        return Err(invalid_switch(argument));
    }
    let mut data = Vec::new();
    io::stdin().read_to_end(&mut data)?;
    let text = wide(&decode(&data));
    // SAFETY: the memory has room for the text, and belongs to the clipboard once it is given.
    unsafe {
        // Another program may have it open for a moment.
        let mut tries = (0..20).map(|_| {
            sleep(STEP);
            OpenClipboard(ptr::null_mut()) != 0
        });
        if OpenClipboard(ptr::null_mut()) == 0 && !tries.any(|is_open| is_open) {
            return Err(last_error());
        }
        EmptyClipboard();
        let memory = GlobalAlloc(MOVEABLE, size_of_val(&text[..]));
        let target = GlobalLock(memory);
        let mut done = false;
        if !target.is_null() {
            ptr::copy_nonoverlapping(text.as_ptr(), target.cast(), text.len());
            GlobalUnlock(memory);
            done = !SetClipboardData(UNICODE, memory).is_null();
        }
        let error = last_error();
        CloseClipboard();
        if !done {
            return Err(error);
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_understood() {
        assert_eq!(decode(b"a\xC3\xB1"), "añ");
        assert_eq!(decode(b"\xFF\xFEa\0b\0"), "ab");
    }
}
