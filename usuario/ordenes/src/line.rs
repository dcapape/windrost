//! What the commands with Windows' own words share: `utiles.exe`, `redes.exe` and those of `cmd.exe`
//! that write in English.

use crate::{Failure, Result, failure, pages, raw_output};
use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::io::{self, BufWriter, Write};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(library: usize, name: *const c_char) -> *const c_void;
    fn LoadLibraryA(name: *const c_char) -> usize;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A function of a DLL that is only loaded when it is needed. They are not freed.
pub fn function(library: &CStr, name: &CStr) -> Option<*const c_void> {
    // SAFETY: the texts end in a null.
    let found = unsafe { GetProcAddress(LoadLibraryA(library.as_ptr()), name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

/// The last thing that went wrong in Windows, in words.
pub fn last_error() -> Failure {
    explain(&io::Error::last_os_error()).into()
}

/// Windows' words for the usual failures; the system's own ones for the rest.
pub fn explain(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(2) => "The system cannot find the file specified.".into(),
        Some(3) => "The system cannot find the path specified.".into(),
        Some(5) => "Access is denied.".into(),
        Some(32) => {
            "The process cannot access the file because it is being used by another process.".into()
        }
        Some(80 | 183) => "Cannot create a file when that file already exists.".into(),
        Some(112) => "There is not enough space on the disk.".into(),
        Some(145) => "The directory is not empty.".into(),
        _ => error.to_string(),
    }
}

/// The output, for the commands that write a lot. If nobody is reading any more, it ends.
pub struct Output(BufWriter<File>);

impl Default for Output {
    fn default() -> Self {
        Self::new()
    }
}

impl Output {
    pub fn new() -> Self {
        Self(BufWriter::with_capacity(1 << 16, raw_output()))
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        if self.0.write_all(bytes).is_err() {
            std::process::exit(1);
        }
    }

    pub fn text(&mut self, text: &str) {
        self.bytes(&pages::encode(text));
    }

    pub fn line(&mut self, text: &str) {
        self.text(text);
        self.bytes(b"\r\n");
    }
}

/// The switches and the rest of a command line.
#[derive(Default)]
pub struct Line {
    /// In lowercase and without the slash, with their value.
    pub switches: Vec<(String, Option<String>)>,
    pub rest: Vec<String>,
}

impl Line {
    /// Separates the switches the command knows from the rest. The ones that end in `:` may have a
    /// value stuck after a colon, and those in `=` need one, there or in the next argument. Several
    /// can go together: `/s/e`. With `dash`, `-n` is the same as `/n`.
    pub fn parse(
        arguments: &[String],
        known: &[&str],
        dash: bool,
        error: impl Fn(&str) -> Failure,
    ) -> Result<Self> {
        let mut line = Self::default();
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            let is_switch = argument.starts_with('/')
                || dash && argument.starts_with('-') && argument.len() > 1;
            if !is_switch {
                line.rest.push(argument.clone());
                continue;
            }
            let whole = [&argument[1..]];
            let parts: Vec<&str> = match find(known, whole[0]) {
                Some(_) => whole.to_vec(),
                None => argument[1..].split('/').collect(),
            };
            for part in parts {
                let Some((name, value, needs)) = find(known, part) else {
                    return Err(error(argument));
                };
                let value = match value {
                    None if needs => Some(arguments.next().ok_or_else(|| error(argument))?.clone()),
                    value => value,
                };
                line.switches.push((name.to_owned(), value));
            }
        }
        Ok(line)
    }

    pub fn has(&self, name: &str) -> bool {
        self.switches.iter().any(|(other, _)| other == name)
    }

    /// The value of the last switch with that name.
    pub fn value(&self, name: &str) -> Option<&str> {
        let mut all = self.switches.iter().rev();
        all.find(|(other, _)| other == name)?.1.as_deref()
    }

    pub fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let all = self.switches.iter().filter(move |(other, _)| other == name);
        all.filter_map(|(_, value)| value.as_deref())
    }
}

/// Which switch it is, its value and whether it needs one.
fn find<'a>(known: &[&'a str], text: &str) -> Option<(&'a str, Option<String>, bool)> {
    known.iter().find_map(|entry| {
        let name = entry.trim_end_matches([':', '=']);
        let start = text.get(..name.len())?;
        if !start.eq_ignore_ascii_case(name) {
            return None;
        }
        let needs = entry.ends_with('=');
        match &text[name.len()..] {
            "" => Some((name, None, needs)),
            rest if entry.len() > name.len() => {
                Some((name, Some(rest.strip_prefix(':')?.to_owned()), needs))
            }
            _ => None,
        }
    })
}

/// The usual complaint about a switch.
pub fn invalid_switch(argument: &str) -> Failure {
    failure(1, format!("Invalid switch - {argument}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(arguments: &[&str], known: &[&str], dash: bool) -> Option<Line> {
        let arguments: Vec<String> = arguments.iter().map(|&one| one.to_owned()).collect();
        Line::parse(&arguments, known, dash, invalid_switch).ok()
    }

    #[test]
    fn switches_go_together_or_apart() {
        let found = line(
            &["/S/E", "a", "/D:1-2-2020", "/I"],
            &["s", "e", "d:", "i"],
            false,
        );
        let found = found.unwrap();
        assert!(found.has("s") && found.has("e") && found.has("i"));
        assert_eq!(found.value("d"), Some("1-2-2020"));
        assert_eq!(found.rest, ["a"]);
        assert!(line(&["/z"], &["s"], false).is_none());
        // `/exclude` is not `/e` followed by something.
        assert!(line(&["/exclude:a"], &["e"], false).is_none());
    }

    #[test]
    fn values_come_after() {
        let found = line(&["-n", "3", "/W:5", "host"], &["n=", "w="], true).unwrap();
        assert_eq!((found.value("n"), found.value("w")), (Some("3"), Some("5")));
        assert_eq!(found.rest, ["host"]);
        assert!(line(&["-n"], &["n="], true).is_none());
        assert_eq!(line(&["-n"], &["n"], false).unwrap().rest, ["-n"]);
    }
}
