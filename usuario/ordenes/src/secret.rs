//! Asking for a password: through the console, even if the input comes from somewhere else, and
//! without showing it.

use std::fs::OpenOptions;
use std::io;
use std::os::windows::io::AsRawHandle;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadConsoleW(
        console: usize,
        target: *mut u16,
        room: u32,
        read: *mut u32,
        control: usize,
    ) -> i32;
    fn WriteConsoleW(
        console: usize,
        text: *const u16,
        size: u32,
        written: *mut u32,
        reserved: usize,
    ) -> i32;
}

const PROCESSED: u32 = 1;
const WHOLE_LINES: u32 = 2;
const SHOWS_KEYS: u32 = 4;

fn write(console: usize, text: &str) -> io::Result<()> {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: the size is that of the text.
    match unsafe { WriteConsoleW(console, units.as_ptr(), units.len() as u32, &mut 0, 0) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// `None` if there is no console to ask on.
pub fn ask(question: &str) -> io::Result<Option<String>> {
    let open = |name| OpenOptions::new().read(true).write(true).open(name).ok();
    let (Some(input), Some(output)) = (open("CONIN$"), open("CONOUT$")) else {
        return Ok(None);
    };
    let [console, screen] = [&input, &output].map(|file| file.as_raw_handle() as usize);
    let mut mode = 0;
    // SAFETY: `input` stays open, and the pointer is valid during the call.
    unsafe {
        if crate::GetConsoleMode(console, &mut mode) == 0 {
            return Ok(None);
        }
        crate::SetConsoleMode(console, (mode | WHOLE_LINES | PROCESSED) & !SHOWS_KEYS);
    }
    let read = || {
        write(screen, question)?;
        let (mut line, mut part, mut size) = (Vec::new(), [0; 256], 0);
        while !line.contains(&(b'\n' as u16)) {
            // SAFETY: the room is that of `part`.
            let done = unsafe {
                let room = part.len() as u32;
                ReadConsoleW(console, part.as_mut_ptr(), room, &mut size, 0)
            };
            match (done, size) {
                (0, _) => return Err(io::Error::last_os_error()),
                (_, 0) => break,
                _ => line.extend(&part[..size as usize]),
            }
        }
        Ok(String::from_utf16_lossy(&line))
    };
    let line = read();
    // SAFETY: the same. It leaves it as it was.
    unsafe { crate::SetConsoleMode(console, mode) };
    _ = write(screen, "\r\n");
    Ok(Some(line?.trim_end_matches(['\r', '\n']).to_owned()))
}
