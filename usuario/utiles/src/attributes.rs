//! `attrib`: shows and changes the attributes of files.

use ordenes::line::{Line, Output, explain};
use ordenes::words::{children, full, has_wildcards, matches, name, split};
use ordenes::{Result, failure};
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const READ_ONLY: u32 = 1;
pub const HIDDEN: u32 = 2;
pub const SYSTEM: u32 = 4;
pub const ARCHIVE: u32 = 0x20;
const NORMAL: u32 = 0x80;
const OFFLINE: u32 = 0x1000;
const NOT_INDEXED: u32 = 0x2000;
/// The ones `SetFileAttributesW` accepts.
const CAN_CHANGE: u32 = READ_ONLY | HIDDEN | SYSTEM | ARCHIVE | OFFLINE | NOT_INDEXED | 0x100;
/// The letters, with the column in which each one is shown.
const LETTERS: [(char, u32, usize); 6] = [
    ('A', ARCHIVE, 0),
    ('S', SYSTEM, 3),
    ('H', HIDDEN, 4),
    ('R', READ_ONLY, 5),
    ('O', OFFLINE, 7),
    ('I', NOT_INDEXED, 8),
];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
}

/// Leaves a file with those attributes.
pub fn set(path: &Path, attributes: u32) -> io::Result<()> {
    let attributes = match attributes & CAN_CHANGE {
        0 => NORMAL,
        some => some,
    };
    // SAFETY: the text ends in a null.
    match unsafe {
        SetFileAttributesW(
            ordenes::line::wide(&path.to_string_lossy()).as_ptr(),
            attributes,
        )
    } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// The letters of the attributes a word names, such as `RASH`.
pub fn mask(letters: &str) -> Option<u32> {
    letters.chars().try_fold(0, |mask, letter| {
        let letter = letter.to_ascii_uppercase();
        let found = LETTERS.iter().find(|(other, ..)| *other == letter)?;
        Some(mask | found.1)
    })
}

struct Change {
    add: u32,
    remove: u32,
    below: bool,
    folders: bool,
}

impl Change {
    fn apply(&self, path: &Path, output: &mut Output) -> io::Result<()> {
        let old = fs::symlink_metadata(path)?.file_attributes();
        if self.add | self.remove == 0 {
            let mut text = [b' '; 21];
            for (letter, attribute, column) in LETTERS {
                if old & attribute != 0 {
                    text[column] = letter as u8;
                }
            }
            output.bytes(&text);
            output.line(&full(&path.to_string_lossy()));
            return Ok(());
        }
        let blocked = [(HIDDEN, "hidden"), (SYSTEM, "system")];
        let blocked = blocked
            .iter()
            .find(|(one, _)| old & one != 0 && (self.add | self.remove) & (HIDDEN | SYSTEM) == 0);
        if let Some((_, kind)) = blocked {
            let place = full(&path.to_string_lossy());
            output.line(&format!("Not resetting {kind} file - {place}"));
            return Ok(());
        }
        set(path, old & !self.remove | self.add)
    }

    fn walk(&self, folder: &str, pattern: &str, output: &mut Output) -> usize {
        let mut count = 0;
        let mut folders: Vec<PathBuf> = Vec::new();
        for entry in children(folder).unwrap_or_default() {
            let path = Path::new(folder).join(entry.file_name());
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if matches(pattern, &name(&path)) && (!is_folder || self.folders) {
                count += 1;
                if let Err(error) = self.apply(&path, output) {
                    output.line(&format!("{} - {}", explain(&error), path.display()));
                }
            }
            if is_folder {
                folders.push(path);
            }
        }
        if self.below {
            for folder in folders {
                count += self.walk(&folder.to_string_lossy(), pattern, output);
            }
        }
        count
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let bad = |argument: &str| failure(1, format!("Parameter format not correct - {argument}"));
    let line = Line::parse(arguments, &["s", "d", "l"], false, bad)?;
    let (mut add, mut remove) = (0, 0);
    let mut paths = Vec::new();
    for word in &line.rest {
        let (target, letters) = match word.split_at_checked(1) {
            Some(("+", letters)) => (&mut add, letters),
            Some(("-", letters)) => (&mut remove, letters),
            _ => {
                paths.push(word.replace('/', "\\"));
                continue;
            }
        };
        *target |= mask(letters)
            .filter(|&mask| mask != 0)
            .ok_or_else(|| bad(word))?;
    }
    if add & remove != 0 {
        return Err(bad(arguments.first().map_or("", String::as_str)));
    }
    if paths.is_empty() {
        paths.push("*".into());
    }
    let change = Change {
        add,
        remove,
        below: line.has("s"),
        folders: line.has("d"),
    };
    let mut output = Output::new();
    let mut code = 0;
    for path in &paths {
        let (folder, pattern) = split(path);
        let is_one = !has_wildcards(pattern) && !change.below;
        if is_one && fs::symlink_metadata(path).is_ok() {
            if let Err(error) = change.apply(Path::new(path), &mut output) {
                output.line(&format!("{} - {path}", explain(&error)));
                code = 1;
            }
        } else if is_one || change.walk(folder, pattern, &mut output) == 0 {
            output.line(&format!("File not found - {path}"));
            code = 1;
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        assert_eq!(mask("rH"), Some(READ_ONLY | HIDDEN));
        assert_eq!(mask("z"), None);
    }
}
