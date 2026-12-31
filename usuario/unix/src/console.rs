//! The console: what is written in it, its size, its keys, and `tput`.

use std::fs::File;
use std::io::{self, IsTerminal, Write};

/// The output of the program. If it is a console, what is not text is changed so that it can be
/// shown.
pub struct Output {
    file: File,
    is_console: bool,
    /// The start of a character whose end has not come yet.
    pending: Vec<u8>,
}

impl Default for Output {
    fn default() -> Self {
        #[cfg(windows)]
        let file = {
            use std::os::windows::io::AsHandle;
            io::stdout()
                .as_handle()
                .try_clone_to_owned()
                .map(File::from)
        };
        #[cfg(not(windows))]
        let file = {
            use std::os::fd::AsFd;
            io::stdout().as_fd().try_clone_to_owned().map(File::from)
        };
        // Without an output there is nobody to tell.
        let Ok(file) = file else {
            std::process::exit(1);
        };
        Self {
            file,
            is_console: io::stdout().is_terminal(),
            pending: vec![],
        }
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.is_console {
            return self.file.write(bytes);
        }
        self.pending.extend_from_slice(bytes);
        let whole = match str::from_utf8(&self.pending) {
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            _ => self.pending.len(),
        };
        let text = String::from_utf8_lossy(&self.pending[..whole]);
        io::stdout().write_all(text.as_bytes())?;
        self.pending.drain(..whole);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.is_console {
            io::stdout().flush()
        } else {
            Ok(())
        }
    }
}

/// Columns and rows.
pub fn size() -> (usize, usize) {
    let variable = |name| {
        std::env::var(name)
            .ok()?
            .parse()
            .ok()
            .filter(|size| *size > 0)
    };
    let (columns, rows) = system::size().unwrap_or((80, 24));
    (
        variable("COLUMNS").unwrap_or(columns),
        variable("LINES").unwrap_or(rows),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

pub use system::Keys;

#[cfg(windows)]
mod system {
    use super::Key;
    use std::fs::File;
    use std::io;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct ScreenInfo {
        size: [i16; 2],
        cursor: [i16; 2],
        attributes: u16,
        /// Left, top, right and bottom.
        window: [i16; 4],
        largest: [i16; 2],
    }

    /// Only the ones of the keyboard are looked at.
    #[repr(C)]
    #[derive(Default)]
    struct Event {
        kind: u16,
        is_down: i32,
        repeats: u16,
        key: u16,
        scan: u16,
        character: u16,
        state: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleScreenBufferInfo(console: *mut u8, info: *mut ScreenInfo) -> i32;
        fn ReadConsoleInputW(
            console: *mut u8,
            event: *mut Event,
            length: u32,
            read: *mut u32,
        ) -> i32;
        fn GetConsoleMode(console: *mut u8, mode: *mut u32) -> i32;
        fn SetConsoleMode(console: *mut u8, mode: u32) -> i32;
    }

    pub fn size() -> Option<(usize, usize)> {
        let console = File::options()
            .read(true)
            .write(true)
            .open("CONOUT$")
            .ok()?;
        let mut info = ScreenInfo {
            size: [0; 2],
            cursor: [0; 2],
            attributes: 0,
            window: [0; 4],
            largest: [0; 2],
        };
        // SAFETY: the console is open and the structure is the one that the function fills in.
        let is_done =
            unsafe { GetConsoleScreenBufferInfo(console.as_raw_handle().cast(), &mut info) };
        let [left, top, right, bottom] = info.window;
        let length =
            |from: i16, to: i16| usize::try_from(to - from + 1).ok().filter(|size| *size > 0);
        if is_done == 0 {
            return None;
        }
        Some((length(left, right)?, length(top, bottom)?))
    }

    /// The keyboard, although the input is a file. When it is dropped, it is left as it was.
    pub struct Keys {
        console: File,
        mode: u32,
    }

    impl Keys {
        pub fn open() -> io::Result<Self> {
            let console = File::options().read(true).write(true).open("CONIN$")?;
            let mut mode = 0;
            // SAFETY: the console is open and the pointer is valid during the calls.
            unsafe {
                GetConsoleMode(console.as_raw_handle().cast(), &mut mode);
                // Neither lines, nor echo, nor Control-C apart.
                SetConsoleMode(console.as_raw_handle().cast(), mode & !7);
            }
            Ok(Self { console, mode })
        }

        pub fn next(&mut self) -> io::Result<Key> {
            loop {
                let (mut event, mut read) = (Event::default(), 0);
                // SAFETY: there is room for an event and the pointers are valid.
                let is_done = unsafe {
                    ReadConsoleInputW(
                        self.console.as_raw_handle().cast(),
                        &mut event,
                        1,
                        &mut read,
                    )
                };
                if is_done == 0 {
                    return Err(io::Error::last_os_error());
                }
                if event.kind != 1 || event.is_down == 0 {
                    continue;
                }
                return Ok(match event.key {
                    0x21 => Key::PageUp,
                    0x22 => Key::PageDown,
                    0x23 => Key::End,
                    0x24 => Key::Home,
                    0x25 => Key::Left,
                    0x26 => Key::Up,
                    0x27 => Key::Right,
                    0x28 => Key::Down,
                    _ => match char::from_u32(event.character.into()) {
                        Some(c) if c != '\0' => Key::Char(c),
                        _ => continue,
                    },
                });
            }
        }
    }

    impl Drop for Keys {
        fn drop(&mut self) {
            // SAFETY: the console is still open.
            unsafe { SetConsoleMode(self.console.as_raw_handle().cast(), self.mode) };
        }
    }
}

/// To test the programs where they are written.
#[cfg(not(windows))]
mod system {
    use super::Key;
    use std::io;

    pub fn size() -> Option<(usize, usize)> {
        None
    }

    pub struct Keys;

    impl Keys {
        pub fn open() -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub fn next(&mut self) -> io::Result<Key> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

pub fn tput(_: &str, args: Vec<String>) -> i32 {
    let mut args = args.into_iter().peekable();
    // The console is always the same one.
    while let Some(arg) = args.next_if(|arg| arg.starts_with('-')) {
        if arg == "-T" {
            args.next();
        }
    }
    let Some(name) = args.next() else {
        eprintln!("Usage: tput [-T terminal] capability [parameter ...]");
        return 2;
    };
    let numbers: Vec<u32> = args.filter_map(|arg| arg.parse().ok()).collect();
    let number = |index: usize| numbers.get(index).copied().unwrap_or(0);
    let color = |base: u32, bright: u32, extended: u32| match number(0) {
        color @ 0..=7 => format!("\x1B[{}m", base + color),
        color @ 8..=15 => format!("\x1B[{}m", bright + color - 8),
        color => format!("\x1B[{extended};5;{color}m"),
    };
    let text = match name.as_str() {
        "cols" => format!("{}\n", size().0),
        "lines" => format!("{}\n", size().1),
        "colors" => "256\n".into(),
        "longname" => "xterm with 256 colors\n".into(),
        "setaf" | "setf" => color(30, 90, 38),
        "setab" | "setb" => color(40, 100, 48),
        "cup" => format!("\x1B[{};{}H", number(0) + 1, number(1) + 1),
        "hpa" => format!("\x1B[{}G", number(0) + 1),
        "cuu" => format!("\x1B[{}A", number(0)),
        "cud" => format!("\x1B[{}B", number(0)),
        "cuf" => format!("\x1B[{}C", number(0)),
        "cub" => format!("\x1B[{}D", number(0)),
        _ => match name.as_str() {
            "sgr0" => "\x1B[m",
            "op" => "\x1B[39;49m",
            "bold" => "\x1B[1m",
            "dim" => "\x1B[2m",
            "sitm" => "\x1B[3m",
            "ritm" => "\x1B[23m",
            "smul" => "\x1B[4m",
            "rmul" => "\x1B[24m",
            "blink" => "\x1B[5m",
            "rev" | "smso" => "\x1B[7m",
            "rmso" => "\x1B[27m",
            "clear" => "\x1B[H\x1B[2J\x1B[3J",
            "home" => "\x1B[H",
            "el" => "\x1B[K",
            "el1" => "\x1B[1K",
            "ed" => "\x1B[J",
            "cuu1" => "\x1B[A",
            "cud1" => "\n",
            "cuf1" => "\x1B[C",
            "cub1" => "\x08",
            "cr" => "\r",
            "bel" => "\x07",
            "sc" => "\x1B7",
            "rc" => "\x1B8",
            "civis" => "\x1B[?25l",
            "cnorm" | "cvvis" => "\x1B[?25h",
            "smcup" => "\x1B[?1049h",
            "rmcup" => "\x1B[?1049l",
            "init" | "reset" => "\x1B[!p\x1B[m\x1B[?25h",
            _ => {
                eprintln!("tput: unknown terminfo capability '{name}'");
                return 4;
            }
        }
        .into(),
    };
    crate::say(&text);
    0
}
