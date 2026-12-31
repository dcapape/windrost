//! The commands that `cmd` runs itself: those that change something of its own, such as `cd` or
//! `set`, and those it shares with `ordenes.exe`.

use crate::batch::Batch;
use crate::expand::{current_folder, date, time, unquoted};
use crate::parse::{self, Node, is_separator};
use crate::{
    Shell, arithmetic, assoc, complain, launch, links, open_with_its_program, put, split_name,
};
use ordenes::line::{explain, function};
use ordenes::words::variable;
use ordenes::{folders, report, say};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::{env, ptr};

const BAD_SYNTAX: &str = "La sintaxis del comando no es correcta.";
const NO_PATH: &str = "El sistema no puede encontrar la ruta especificada.";

/// The ones the common library runs.
const SHARED: [&str; 14] = [
    "cls", "copy", "del", "dir", "erase", "md", "mkdir", "move", "rd", "ren", "rename", "rmdir",
    "type", "ver",
];
const OWN: [&str; 27] = [
    "assoc", "break", "call", "cd", "chdir", "color", "date", "echo", "endlocal", "exit", "ftype",
    "goto", "mklink", "path", "pause", "popd", "prompt", "pushd", "rem", "set", "setlocal",
    "shift", "start", "time", "title", "verify", "vol",
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetConsoleMode(console: usize, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: usize, mode: u32) -> i32;
    fn GetConsoleScreenBufferInfo(console: usize, info: *mut ScreenInfo) -> i32;
    fn SetConsoleTextAttribute(console: usize, attribute: u16) -> i32;
    fn FillConsoleOutputAttribute(
        console: usize,
        attribute: u16,
        count: u32,
        from: u32,
        done: *mut u32,
    ) -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn ReadConsoleW(
        console: usize,
        text: *mut u16,
        size: u32,
        read: *mut u32,
        control: *const u8,
    ) -> i32;
    fn FindFirstFileW(path: *const u16, data: *mut FindData) -> isize;
    fn FindClose(search: isize) -> i32;
}

#[repr(C)]
#[derive(Default)]
pub struct ScreenInfo {
    pub size: [u16; 2],
    pub cursor: [u16; 2],
    attributes: u16,
    window: [u16; 4],
    largest: [u16; 2],
}

/// `WIN32_FIND_DATAW`: out of all this, only the name matters.
#[repr(C)]
struct FindData {
    before: [u32; 11],
    name: [u16; 260],
    short_name: [u16; 14],
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Separates the name of an internal command from what follows it, which may be attached: `cd..`,
/// `echo.`, `dir/b`.
pub fn split(text: &str) -> Option<(&'static str, &str)> {
    let end = text.find(|c: char| !c.is_ascii_alphabetic());
    let (name, rest) = text.split_at(end.unwrap_or(text.len()));
    let mut all = SHARED.into_iter().chain(OWN);
    let name = all.find(|other| other.eq_ignore_ascii_case(name))?;
    match rest.chars().next() {
        None => {}
        Some(c) if is_separator(c) || "/\\:([]+".contains(c) => {}
        // `ver.exe` is a program, and `cd..` is not.
        Some('.') if name == "echo" || launch::find(split_name(text).0).is_none() => {}
        _ => return None,
    }
    Some((name, rest))
}

/// The words after a command. Each `/` starts another: `/s/q` is two options.
fn arguments(text: &str) -> Vec<String> {
    let mut list = Vec::new();
    for word in parse::words(text) {
        let mut argument = String::new();
        let mut quoted = false;
        for c in word.chars() {
            match c {
                '"' => {
                    quoted = !quoted;
                    continue;
                }
                '/' if !quoted && !argument.is_empty() => {
                    list.push(std::mem::take(&mut argument));
                }
                _ => {}
            }
            argument.push(c);
        }
        if !argument.is_empty() {
            list.push(argument);
        }
    }
    list
}

/// What is shown before each command, according to `PROMPT`.
pub fn prompt() -> String {
    let format = match variable("PROMPT") {
        format if format.is_empty() => "$P$G".to_owned(),
        format => format,
    };
    let mut text = String::new();
    let mut letters = format.chars();
    while let Some(c) = letters.next() {
        if c != '$' {
            text.push(c);
            continue;
        }
        match letters.next().map(|c| c.to_ascii_uppercase()) {
            Some('P') => text += &current_folder(),
            Some('G') => text.push('>'),
            Some('L') => text.push('<'),
            Some('N') => text.extend(current_folder().chars().next()),
            Some('D') => text += &date(),
            Some('T') => text += &time(),
            Some('V') => text += concat!("windrost ", env!("CARGO_PKG_VERSION")),
            Some('Q') => text.push('='),
            Some('B') => text.push('|'),
            Some('A') => text.push('&'),
            Some('C') => text.push('('),
            Some('F') => text.push(')'),
            Some('S') => text.push(' '),
            Some('E') => text.push('\x1b'),
            Some('H') => text += "\x08 \x08",
            Some('_') => text += "\r\n",
            Some('$') => text.push('$'),
            _ => {}
        }
    }
    text
}

/// A path with the case its folders really have.
pub fn real_case(path: &str) -> String {
    let (mut result, rest) = match path.get(..3) {
        Some(root) if root.ends_with(":\\") => (root.to_uppercase(), &path[3..]),
        _ => return path.to_owned(),
    };
    for part in rest.split('\\').filter(|part| !part.is_empty()) {
        if !result.ends_with('\\') {
            result.push('\\');
        }
        let mut data = FindData {
            before: [0; 11],
            name: [0; 260],
            short_name: [0; 14],
        };
        // SAFETY: the pointers are valid during the call, and the search is closed.
        let found = unsafe {
            let search = FindFirstFileW(wide(&format!("{result}{part}")).as_ptr(), &mut data);
            search != -1 && FindClose(search) != 0
        };
        let end = data.name.iter().position(|&c| c == 0).unwrap_or(0);
        match found {
            true => result += &String::from_utf16_lossy(&data.name[..end]),
            false => result += part,
        }
    }
    result
}

/// Changes folder. With `drive`, also if it is on another disk.
/// What `popd` goes back to, and the letter that `pushd` had given.
pub struct Pushed {
    before: PathBuf,
    drive: Option<String>,
}

/// `\\server\share`, and what goes after it.
fn split_remote(path: &str) -> Option<(&str, &str)> {
    let names = path.strip_prefix(r"\\")?;
    // These are other things: `\\?\` and `\\.\`.
    if names.starts_with(['?', '.']) {
        return None;
    }
    let share = names.find('\\')? + 1;
    let end = names[share..]
        .find('\\')
        .map_or(names.len(), |at| share + at);
    let (remote, rest) = path.split_at(2 + end);
    Some((remote, rest.trim_start_matches('\\')))
}

/// Gives a folder of another computer the last letter that is free.
fn connect(remote: &str) -> Result<String, String> {
    const DISK: u32 = 1;
    const REDIRECT: u32 = 0x80;
    type Use = unsafe extern "system" fn(
        usize,
        *const Resource,
        *const u16,
        *const u16,
        u32,
        *mut u16,
        *mut u32,
        *mut u32,
    ) -> u32;
    #[repr(C)]
    struct Resource {
        numbers: [u32; 4],
        texts: [*const u16; 4],
    }
    let none = std::ptr::null();
    let name = wide(remote);
    let resource = Resource {
        numbers: [0, DISK, 0, 0],
        texts: [none, name.as_ptr(), none, none],
    };
    let mut drive = [0u16; 8];
    let (mut size, mut result) = (drive.len() as u32, 0);
    let connect = function(c"mpr.dll", c"WNetUseConnectionW").ok_or(NO_PATH)?;
    // SAFETY: it is of that type, and the pointers are valid during the call.
    let error = unsafe {
        let connect: Use = std::mem::transmute(connect);
        let target = drive.as_mut_ptr();
        connect(
            0,
            &resource,
            none,
            none,
            REDIRECT,
            target,
            &mut size,
            &mut result,
        )
    };
    match error {
        0 => {
            let end = drive.iter().position(|&unit| unit == 0);
            Ok(String::from_utf16_lossy(
                &drive[..end.unwrap_or(drive.len())],
            ))
        }
        error => Err(explain(&io::Error::from_raw_os_error(error as i32))),
    }
}

fn disconnect(drive: &str) {
    type Cancel = unsafe extern "system" fn(*const u16, u32, i32) -> u32;
    if let Some(cancel) = function(c"mpr.dll", c"WNetCancelConnection2W") {
        let drive = wide(drive);
        // SAFETY: it is of that type, and the name ends in a null.
        unsafe {
            std::mem::transmute::<*const std::ffi::c_void, Cancel>(cancel)(drive.as_ptr(), 0, 1)
        };
    }
}

fn enter(path: &str, drive: bool) -> Result<(), &'static str> {
    let path = path.replace('/', "\\");
    if path.starts_with(r"\\") {
        return Err("CMD no admite las rutas UNC como directorio actual. Use pushd.");
    }
    let current = current_folder();
    let other = path.get(1..2) == Some(":")
        && !path[..1].eq_ignore_ascii_case(current.get(..1).unwrap_or_default());
    if other && !drive {
        // Windows remembers a folder per disk; here there is only one, which does not change.
        return match Path::new(&path).is_dir() {
            true => Ok(()),
            false => Err(NO_PATH),
        };
    }
    if !Path::new(&path).exists() {
        return Err(NO_PATH);
    }
    let path = real_case(&ordenes::words::full(&path));
    env::set_current_dir(path).map_err(|_| "El nombre del directorio no es válido.")
}

/// `D:`: pasa a ese disco.
pub fn change_drive(drive: &str) -> i32 {
    let current = current_folder();
    if current
        .get(..2)
        .is_some_and(|other| other.eq_ignore_ascii_case(drive))
    {
        return 0;
    }
    match env::set_current_dir(format!("{}\\", drive.to_uppercase())) {
        Ok(()) => 0,
        Err(_) => {
            complain("El sistema no puede encontrar la unidad especificada.");
            1
        }
    }
}

/// The attribute of a console, if it is one.
fn screen() -> Option<(usize, ScreenInfo)> {
    let mut info = ScreenInfo::default();
    // SAFETY: the pointer is valid during the call.
    unsafe {
        let console = launch::standard(1) as usize;
        (GetConsoleScreenBufferInfo(console, &mut info) != 0).then_some((console, info))
    }
}

/// `color 0a`: background and text of the whole screen.
fn color(text: &str) -> i32 {
    let text = text.trim();
    let value = match text {
        "" => Some(7),
        _ if text.len() <= 2 => u16::from_str_radix(text, 16).ok(),
        _ => None,
    };
    let value = value.filter(|value| value >> 4 != value & 15);
    let (Some(value), Some((console, info))) = (value, screen()) else {
        return 1;
    };
    let count = info.size[0] as u32 * info.size[1] as u32;
    let mut done = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe {
        SetConsoleTextAttribute(console, value);
        FillConsoleOutputAttribute(console, value, count, 0, &mut done);
    }
    0
}

/// Waits for a key to be pressed.
fn pause() {
    put("Presione una tecla para continuar . . . ");
    let mut mode = 0;
    // SAFETY: the pointers are valid during the calls, and the console is left as it was.
    unsafe {
        let console = launch::standard(0) as usize;
        if GetConsoleMode(console, &mut mode) != 0 {
            let (mut key, mut read) = (0, 0);
            SetConsoleMode(console, 0);
            ReadConsoleW(console, &mut key, 1, &mut read, ptr::null());
            SetConsoleMode(console, mode);
        } else {
            let _ = io::stdin().read(&mut [0]);
        }
    }
    say!("");
}

/// A switch: `on`, `off` or nothing, which is asking.
fn switch(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

impl Shell {
    /// Runs an internal command. Returns whether it went well, which is not always what is left in
    /// `ERRORLEVEL`: many do not touch it.
    pub fn inside(&mut self, name: &str, rest: &str) -> i32 {
        if arguments(rest).first().is_some_and(|first| first == "/?") && ordenes::help::show(name) {
            return self.set(0);
        }
        if SHARED.contains(&name) {
            let code = report(ordenes::run(name, &arguments(rest))) as i32;
            if !matches!(name, "cls" | "rd" | "rmdir") {
                self.set(code);
            }
            return code;
        }
        // The first separator does not count.
        let text = rest.strip_prefix(is_separator).unwrap_or(rest);
        let trimmed = text.trim();
        match name {
            "echo" => self.say(rest),
            "set" => return self.set_variable(text),
            "cd" | "chdir" => return self.change_folder(rest),
            "pushd" => return self.push_folder(trimmed),
            "popd" => {
                let Some(folder) = self.folders.pop() else {
                    return 1;
                };
                let done = env::set_current_dir(folder.before).is_ok();
                if let Some(drive) = folder.drive {
                    disconnect(&drive);
                }
                return self.set(!done as i32);
            }
            "exit" => return self.exit(trimmed),
            "call" => return self.call(rest),
            "start" => return self.start(text),
            "path" => match trimmed {
                "" => say!("PATH={}", variable("PATH")),
                // SAFETY: this program has only one thread, as in the other cases.
                ";" => unsafe { env::remove_var("PATH") },
                _ => unsafe { env::set_var("PATH", trimmed) },
            },
            "prompt" => match text {
                "" => unsafe { env::set_var("PROMPT", "$P$G") },
                _ => unsafe { env::set_var("PROMPT", text) },
            },
            "title" => {
                // SAFETY: the text ends in a null.
                unsafe { SetConsoleTitleW(wide(text).as_ptr()) };
            }
            "color" => match color(text) {
                0 => {}
                code => return self.set(code),
            },
            "pause" => pause(),
            "date" => {
                match trimmed.to_ascii_lowercase().as_str() {
                    "/t" => say!("{} ", date()),
                    _ => say!("La fecha actual es: {}", date()),
                }
                self.set(0);
            }
            "time" => {
                let now = time();
                match trimmed.to_ascii_lowercase().as_str() {
                    "/t" => say!("{}", now[..5].replace(' ', "0")),
                    _ => say!("La hora actual es: {now}"),
                }
                self.set(0);
            }
            "verify" => {
                if trimmed.is_empty() {
                    say!("VERIFY está desactivado.");
                }
                self.set(0);
            }
            "vol" => {
                let folder = match trimmed {
                    "" => current_folder(),
                    drive => drive.to_owned(),
                };
                folders::show_volume(&folder);
                self.set(0);
            }
            "assoc" => {
                let code = report(assoc::assoc(text)) as i32;
                return self.set(code);
            }
            "ftype" => {
                let code = report(assoc::ftype(text)) as i32;
                return self.set(code);
            }
            "mklink" => {
                let code = report(links::mklink(&arguments(rest))) as i32;
                return self.set(code);
            }
            "goto" => return self.goto(text),
            "shift" => return self.shift(trimmed),
            "setlocal" => return self.begin_local(trimmed),
            "endlocal" => {
                self.end_local();
                if !self.values.batches.is_empty() {
                    self.set(0);
                }
            }
            // `rem` and `break` do nothing.
            _ => {}
        }
        if matches!(name, "path" | "prompt") {
            self.clear_error();
        }
        0
    }

    fn say(&mut self, rest: &str) {
        // `echo.` and the like write an empty line.
        let text = rest.strip_prefix(|c: char| is_separator(c) || "./\\:([]+".contains(c));
        let text = text.unwrap_or(rest);
        let is_plain = rest.is_empty() || rest.starts_with([' ', '\t']);
        if is_plain && text.trim().is_empty() {
            let state = if self.echo { "activado" } else { "desactivado" };
            return say!("ECHO está {state}.");
        }
        match switch(text).filter(|_| is_plain) {
            Some(echo) => self.echo = echo,
            None => say!("{text}"),
        }
    }

    /// In a `.cmd`, the commands that change variables clear the error of the previous one.
    fn clear_error(&mut self) {
        if self.values.batches.last().is_some_and(Batch::is_cmd) {
            self.set(0);
        }
    }

    fn exit(&mut self, text: &str) -> i32 {
        let option = text.get(..2).filter(|text| text.eq_ignore_ascii_case("/b"));
        let text = text[option.map_or(0, str::len)..].trim();
        if option.is_some() && !self.values.batches.is_empty() {
            // Without a number, `ERRORLEVEL` stays as it is.
            let code = match text {
                "" => 0,
                _ => self.set(leading_number(text)),
            };
            return self.leave(code);
        }
        let code = match text {
            "" => self.values.error_level,
            _ => leading_number(text),
        };
        let _ = io::stdout().flush();
        std::process::exit(code)
    }

    fn change_folder(&mut self, rest: &str) -> i32 {
        let mut path = rest.trim_matches(is_separator);
        let option = path.get(..2).filter(|text| text.eq_ignore_ascii_case("/d"));
        let has_drive = option.is_some();
        path = path[option.map_or(0, str::len)..].trim();
        let path = path.replace('"', "");
        if path.is_empty() {
            say!("{}", current_folder());
            return self.set(0);
        }
        let done = enter(&path, has_drive).inspect_err(|error| complain(error));
        self.set(done.is_err() as i32)
    }

    fn push_folder(&mut self, path: &str) -> i32 {
        if path.is_empty() {
            for folder in self.folders.iter().rev() {
                say!("{}", folder.before.display());
            }
            return self.set(0);
        }
        let before = env::current_dir().unwrap_or_default();
        let path = path.replace('"', "").replace('/', "\\");
        // It cannot be in a folder of another computer if it has no letter: it gives it one.
        let (path, drive) = match split_remote(&path) {
            Some((remote, rest)) => match connect(remote) {
                Ok(drive) => (format!("{drive}\\{rest}"), Some(drive)),
                Err(error) => {
                    complain(&error);
                    return self.set(1);
                }
            },
            None => (path, None),
        };
        let done = enter(&path, true);
        match (&done, drive) {
            (Ok(()), drive) => self.folders.push(Pushed { before, drive }),
            (Err(error), drive) => {
                complain(error);
                if let Some(drive) = drive {
                    disconnect(&drive);
                }
            }
        }
        self.set(done.is_err() as i32)
    }

    fn set_variable(&mut self, text: &str) -> i32 {
        let text = text.trim_start();
        match text.get(..2).map(str::to_ascii_lowercase).as_deref() {
            Some("/a") => return self.calculate(&text[2..]),
            Some("/p") => return self.ask_variable(text[2..].trim_start()),
            _ => {}
        }
        // With quotes in front, what counts is everything up to the last ones.
        let text = match text.strip_prefix('"') {
            Some(inside) => inside.rsplit_once('"').map_or(inside, |(inside, _)| inside),
            None => text,
        };
        let Some((name, value)) = text.split_once('=') else {
            return self.show_variables(text.trim_end());
        };
        if name.is_empty() {
            complain(BAD_SYNTAX);
            return self.set(1);
        }
        // SAFETY: this program has only one thread.
        unsafe {
            match value {
                "" => env::remove_var(name),
                _ => env::set_var(name, value),
            }
        }
        self.clear_error();
        0
    }

    /// Shows the variables that start like that.
    fn show_variables(&mut self, start: &str) -> i32 {
        let start = start.to_uppercase();
        let variables = env::vars_os().map(|(name, value)| {
            let text = |text: std::ffi::OsString| text.to_string_lossy().into_owned();
            (text(name), text(value))
        });
        let mut found: Vec<_> = variables
            .filter(|(name, _)| !name.starts_with('=') && name.to_uppercase().starts_with(&start))
            .collect();
        found.sort_by_key(|(name, _)| name.to_uppercase());
        for (name, value) in &found {
            say!("{name}={value}");
        }
        if found.is_empty() && !start.is_empty() {
            complain(&format!("La variable de entorno {start} no está definida"));
            return self.set(1);
        }
        0
    }

    fn calculate(&mut self, text: &str) -> i32 {
        if text.trim().is_empty() {
            complain(BAD_SYNTAX);
            return self.set(1);
        }
        match arithmetic::calculate(text) {
            Ok(result) => {
                // In a batch file it is not shown.
                if self.values.batches.is_empty() {
                    put(&result.to_string());
                }
                self.clear_error();
                0
            }
            Err(problem) => {
                complain(problem.text());
                self.set(problem as i32)
            }
        }
    }

    /// `set /p NOMBRE=pregunta`.
    fn ask_variable(&mut self, text: &str) -> i32 {
        let Some((name, question)) = unquoted_start(text).split_once('=') else {
            complain(BAD_SYNTAX);
            return self.set(1);
        };
        put(unquoted(question.trim_start()));
        let answer = ordenes::read_line().filter(|answer| !answer.is_empty());
        let Some(answer) = answer.filter(|_| !name.is_empty()) else {
            return self.set(1);
        };
        // SAFETY: this program has only one thread.
        unsafe { env::set_var(name, answer) };
        0
    }

    /// Runs a command, replacing its variables once more. Does not accept several at a time.
    fn call(&mut self, rest: &str) -> i32 {
        if rest.is_empty() {
            return self.set(1);
        }
        if rest.trim().is_empty() {
            return self.set(0);
        }
        // The `^` are removed once more, so Windows doubles them first, also between quotes.
        let text = match self.values.percent(rest) {
            Ok(text) => text.replace('^', "^^"),
            Err(problem) => {
                complain(&problem);
                return self.set(1);
            }
        };
        match parse::parse(&text) {
            // Redirections that appear now do not count.
            Ok(Node::Simple(text, _)) => match text.trim_start_matches(is_separator) {
                label if label.starts_with(':') => self.call_label(label),
                _ => self.simple(&text, true),
            },
            Ok(Node::If { .. } | Node::For { .. }) => {
                complain("call no puede hacer un if ni un for.");
                self.set(1)
            }
            Ok(_) => 0,
            Err(_) => {
                complain(BAD_SYNTAX);
                self.set(1)
            }
        }
    }

    /// Opens something without waiting for it, except with `/wait`.
    fn start(&mut self, text: &str) -> i32 {
        let mut rest = text.trim_start();
        let (mut waits, mut has_title) = (false, false);
        let mut folder = None;
        loop {
            rest = rest.trim_start_matches(is_separator);
            // The first thing in quotes, before or after the options, is the title of the window.
            if !has_title && let Some(inside) = rest.strip_prefix('"') {
                rest = inside.split_once('"').map_or("", |(_, rest)| rest);
                has_title = true;
                continue;
            }
            let Some(option) = rest.strip_prefix('/') else {
                break;
            };
            let end = option.find(|c| is_separator(c) || c == '/' || c == '"');
            let (option, after) = option.split_at(end.unwrap_or(option.len()));
            rest = after;
            let option = option.to_ascii_lowercase();
            match option.as_str() {
                "w" | "wait" => waits = true,
                // These take a value after them, and `/d` may have it attached.
                "d" | "node" | "affinity" | "machine" => {
                    rest = rest.trim_start_matches(is_separator);
                    let (value, after) = split_name(rest);
                    if option == "d" {
                        folder = Some(value.replace('"', ""));
                    }
                    rest = after;
                }
                _ => {}
            }
        }
        let child = match split(rest) {
            _ if rest.is_empty() => self.another("", "", None),
            Some(_) => self.another("/k ", rest, None),
            // Here there is no other window to stay in when a batch file ends.
            None => match address(rest) {
                Some(address) => open_with_its_program(address.as_ref(), "", folder.as_deref()),
                None => self.open_any(rest, folder.as_deref()),
            },
        };
        match child {
            Ok(child) if waits => {
                let code = child.wait();
                self.set(code);
                0
            }
            Ok(_) => 0,
            Err(error) => {
                complain(&error.text);
                // The number for "not found" is different from when it is opened without `start`.
                self.set(if error.level == 9009 {
                    9059
                } else {
                    error.level
                });
                1
            }
        }
    }
}

/// What is between quotes, if it starts with them.
fn unquoted_start(text: &str) -> &str {
    match text.strip_prefix('"') {
        Some(inside) => inside.rsplit_once('"').map_or(inside, |(inside, _)| inside),
        None => text,
    }
}

/// The address a text starts with, such as `https://example.com`. A single letter is a drive.
fn address(text: &str) -> Option<&str> {
    let text = match text.strip_prefix('"') {
        Some(inside) => inside.split('"').next()?,
        None => text.split_whitespace().next()?,
    };
    let (scheme, _) = text.split_once(':')?;
    let known = |c: char| c.is_ascii_alphanumeric() || "+-.".contains(c);
    let is_scheme = scheme.len() > 1 && scheme.chars().all(known);
    (is_scheme && scheme.starts_with(|c: char| c.is_ascii_alphabetic())).then_some(text)
}

/// The number a text starts with, or zero.
fn leading_number(text: &str) -> i32 {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit());
    let value = digits[..end.unwrap_or(digits.len())].parse::<i64>();
    (value.unwrap_or(0) * sign) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_can_go_stuck() {
        assert_eq!(split("cd.."), Some(("cd", "..")));
        assert_eq!(split("ECHO.hola"), Some(("echo", ".hola")));
        assert_eq!(split("dir/b sub"), Some(("dir", "/b sub")));
        assert_eq!(split("echoes"), None);
        assert_eq!(split("\"cd\""), None);
    }

    #[test]
    fn addresses_are_not_programs() {
        let page = "https://example.com/a?b=1,2";
        assert_eq!(address(&format!("{page} more")), Some(page));
        assert_eq!(address(&format!("\"{page}\"")), Some(page));
        assert_eq!(
            address("mailto:a@example.com"),
            Some("mailto:a@example.com")
        );
        assert_eq!(address(r"C:\Apps\a.exe https://example.com"), None);
        assert_eq!(address("notepad a:b"), None);
        assert_eq!(address("\"a b:c\""), None);
    }

    #[test]
    fn options_are_apart() {
        assert_eq!(arguments("/s/q \"a b\"/f"), ["/s", "/q", "a b", "/f"]);
        assert_eq!(arguments("\"a/b\""), ["a/b"]);
    }
}
