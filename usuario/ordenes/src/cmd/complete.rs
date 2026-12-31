//! The line that is typed at the prompt, and the Tab key, which completes the name of a file as in
//! Windows: Tab goes to the next one that starts like that, and Shift+Tab, to the previous one.
//!
//! The console edits the line. It stops at the Tab and gives what there is up to the cursor, and
//! here it is changed and given back so that it goes on from there.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::{fs, io, ptr};

const TAB: u16 = 9;
const CONTROL_Z: char = '\x1A';
/// What fits in a line of Windows.
const MOST: usize = 8191;
/// What separates a name from what goes before it, if it is not inside quotation marks.
const SEPARATORS: &str = " \t&|<>()@,;=";
/// What makes a name need quotation marks.
const SPECIAL: &str = " &()[]{}^=;!'+,`~";
/// The commands that only want folders.
const OF_FOLDERS: [&str; 7] = ["cd", "chdir", "md", "mkdir", "rd", "rmdir", "pushd"];

/// `CONSOLE_READCONSOLE_CONTROL`.
#[repr(C)]
struct Control {
    length: u32,
    initial: u32,
    wakeup: u32,
    key_state: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Position {
    x: i16,
    y: i16,
}

/// `CONSOLE_SCREEN_BUFFER_INFO`.
#[repr(C)]
struct Screen {
    size: Position,
    cursor: Position,
    attributes: u16,
    window: [i16; 4],
    maximum: Position,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> isize;
    fn ReadConsoleW(
        console: isize,
        target: *mut u16,
        size: u32,
        count: *mut u32,
        control: *mut Control,
    ) -> i32;
    fn WriteConsoleW(
        console: isize,
        text: *const u16,
        size: u32,
        count: *mut u32,
        reserved: *const u8,
    ) -> i32;
    fn GetConsoleScreenBufferInfo(console: isize, info: *mut Screen) -> i32;
    fn SetConsoleCursorPosition(console: isize, at: Position) -> i32;
    fn FillConsoleOutputCharacterW(
        console: isize,
        character: u16,
        count: u32,
        at: Position,
        written: *mut u32,
    ) -> i32;
    fn SetLastError(error: u32);
}

/// What has happened at the prompt.
pub enum Typed {
    Line(String),
    /// Ctrl+C.
    Interrupted,
    End,
}

/// The names that a word can be, and which one is written.
struct Choice {
    names: Vec<String>,
    current: usize,
    /// The line up to the word, and the whole line with the one that is written.
    before: String,
    line: String,
}

/// Reads a line from the console, which has to be the input.
pub fn read_line() -> Typed {
    const ABORTED: i32 = 995;
    const SHIFT: u32 = 0x10;
    let mut buffer = vec![0u16; MOST];
    let mut initial = 0;
    let mut choice: Option<Choice> = None;
    loop {
        let mut control = Control {
            length: size_of::<Control>() as u32,
            initial: initial as u32,
            wakeup: 1 << TAB,
            key_state: 0,
        };
        let mut count = 0;
        // SAFETY: the pointers are valid during the call.
        let (done, error) = unsafe {
            SetLastError(0);
            let input = GetStdHandle(-10_i32 as u32);
            let target = buffer.as_mut_ptr();
            let done = ReadConsoleW(input, target, MOST as u32, &mut count, &mut control);
            (done, io::Error::last_os_error().raw_os_error())
        };
        let read = &buffer[..(count as usize).min(MOST)];
        if done == 0 {
            return Typed::End;
        }
        if read.is_empty() {
            return match error {
                Some(ABORTED) => Typed::Interrupted,
                _ => Typed::End,
            };
        }
        let Some(tab) = read.iter().position(|&unit| unit == TAB) else {
            let line = String::from_utf16_lossy(read);
            let line = line.trim_end_matches(['\r', '\n']);
            // As in Windows, what goes after Ctrl+Z does not count.
            return Typed::Line(line.split(CONTROL_Z).next().unwrap_or_default().to_owned());
        };
        let typed = String::from_utf16_lossy(&read[..tab]);
        let is_back = control.key_state & SHIFT != 0;
        choice = match choice.filter(|choice| choice.line == typed) {
            Some(mut old) => {
                let count = old.names.len();
                let step = if is_back { count - 1 } else { 1 };
                old.current = (old.current + step) % count;
                Some(old)
            }
            None => start(&typed, is_back),
        };
        let line = match &mut choice {
            Some(choice) => {
                choice.line = format!("{}{}", choice.before, choice.names[choice.current]);
                choice.line.clone()
            }
            None => typed.clone(),
        };
        let units: Vec<u16> = line.encode_utf16().collect();
        // Without room for anything else, it stays as it was.
        let units = match units.len() < MOST - 2 {
            true => units,
            false => typed.encode_utf16().collect(),
        };
        // Those of control are shown with two, such as `^A`.
        let cells = typed.chars().map(|c| if c < ' ' { 2 } else { 1 }).sum();
        show(cells, &units, choice.is_none());
        buffer[..units.len()].copy_from_slice(&units);
        initial = units.len();
    }
}

/// Changes on the screen what was typed, of `old` cells, for `line`.
fn show(old: usize, line: &[u16], beep: bool) {
    let mut count = 0;
    // SAFETY: the pointers are valid during the calls. If the output is not a console, they do
    // nothing.
    unsafe {
        let output = GetStdHandle(-11_i32 as u32);
        let mut screen: Screen = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(output, &mut screen) == 0 {
            return;
        }
        let columns = (screen.size.x as usize).max(1);
        let cells = columns * screen.size.y as usize;
        let cursor = screen.cursor.y as usize * columns + screen.cursor.x as usize;
        let start = cursor.saturating_sub(old);
        let at = Position {
            x: (start % columns) as i16,
            y: (start / columns) as i16,
        };
        // What went after the cursor is not in the line any more either.
        let rest = cells.saturating_sub(start) as u32;
        FillConsoleOutputCharacterW(output, ' ' as u16, rest, at, &mut count);
        SetConsoleCursorPosition(output, at);
        WriteConsoleW(
            output,
            line.as_ptr(),
            line.len() as u32,
            &mut count,
            ptr::null(),
        );
        if beep {
            WriteConsoleW(output, &7, 1, &mut count, ptr::null());
        }
    }
}

/// Where the last word of a line starts, and whether its quotation marks are still open.
fn last_word(line: &str) -> usize {
    let (mut start, mut quoted) = (0, false);
    for (at, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            c if !quoted && SEPARATORS.contains(c) => start = at + c.len_utf8(),
            _ => {}
        }
    }
    start
}

/// Whether what is typed before a word is a command that only wants folders.
fn wants_folder(before: &str) -> bool {
    let order = before.rsplit(['&', '|', '(']).next().unwrap_or_default();
    let order = order.trim_start_matches([' ', '\t', '@']);
    let name = order.split([' ', '\t', ',', ';', '=']).next();
    let name = name.unwrap_or_default().to_lowercase();
    // Without a space, the word is the command itself.
    name.len() < order.len() && OF_FOLDERS.contains(&name.as_str())
}

/// The folder of a word, with what separates it, and the start of the name.
fn split(word: &str) -> (&str, &str) {
    word.split_at(word.rfind(['\\', '/', ':']).map_or(0, |at| at + 1))
}

/// Whether a name is what is typed: it starts like that or, if it has them, follows its `*` and `?`.
fn matches(pattern: &[char], name: &[char]) -> bool {
    match (pattern.split_first(), name.split_first()) {
        (None, _) => name.is_empty(),
        (Some(('*', rest)), _) => (0..=name.len()).any(|skipped| matches(rest, &name[skipped..])),
        (Some(('?', rest)), Some((_, name))) => matches(rest, name),
        (Some((a, rest)), Some((b, name))) => {
            a.to_uppercase().eq(b.to_uppercase()) && matches(rest, name)
        }
        (Some(_), None) => false,
    }
}

fn quoted(name: &str) -> String {
    match name.contains(|c| SPECIAL.contains(c)) {
        true => format!("\"{name}\""),
        false => name.to_owned(),
    }
}

/// Looks for what the last word of the line can be.
fn start(line: &str, from_end: bool) -> Option<Choice> {
    let (before, word) = line.split_at(last_word(line));
    let word = word.replace('"', "");
    let (folder, name) = split(&word);
    let place = if folder.is_empty() { "." } else { folder };
    let only_folders = wants_folder(before);
    let mut pattern: Vec<char> = name.chars().collect();
    if !name.contains(['*', '?']) {
        pattern.push('*');
    }
    let found = fs::read_dir(place).ok()?.flatten().filter(|entry| {
        !only_folders || fs::metadata(entry.path()).is_ok_and(|data| data.is_dir())
    });
    let found = found.map(|entry| text_of(&entry.file_name()));
    let mut found: Vec<String> = found
        .filter(|name| matches(&pattern, &name.chars().collect::<Vec<_>>()))
        .collect();
    found.sort_by_cached_key(|name| name.to_uppercase());
    let names: Vec<_> = found
        .iter()
        .map(|name| quoted(&format!("{folder}{name}")))
        .collect();
    let current = if from_end {
        names.len().checked_sub(1)?
    } else {
        0
    };
    (!names.is_empty()).then(|| Choice {
        names,
        current,
        before: before.to_owned(),
        line: String::new(),
    })
}

fn text_of(name: &OsStr) -> String {
    String::from_utf16_lossy(&name.encode_wide().collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        let word = |line: &'static str| &line[last_word(line)..];
        assert_eq!(word("type one"), "one");
        assert_eq!(word("type one "), "");
        assert_eq!(word("type \"one two"), "\"one two");
        assert_eq!(
            word("type \"C:\\Program Files\"\\a"),
            "\"C:\\Program Files\"\\a"
        );
        assert_eq!(word("dir>out"), "out");
        assert_eq!(word("dir&cd x"), "x");
        assert_eq!(word("ma"), "ma");
    }

    #[test]
    fn folders() {
        assert!(wants_folder("cd "));
        assert!(wants_folder("dir & RD /s "));
        assert!(!wants_folder("type "));
        assert!(!wants_folder("cd"));
        assert!(!wants_folder("cd x & type "));
        assert_eq!(split("C:\\a\\b"), ("C:\\a\\", "b"));
        assert_eq!(split("C:b"), ("C:", "b"));
        assert_eq!(split("b"), ("", "b"));
    }

    #[test]
    fn names() {
        let matches = |pattern: &str, name: &str| {
            let chars = |text: &str| text.chars().collect::<Vec<_>>();
            super::matches(&chars(pattern), &chars(name))
        };
        assert!(matches("RE*", "readme.md"));
        assert!(matches("*.txt*", "a.txt"));
        assert!(!matches("b*", "abc"));
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("a.b"), "a.b");
    }
}
