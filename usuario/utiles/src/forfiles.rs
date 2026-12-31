//! `forfiles`: runs a command for each file.

use ordenes::line::{Line, explain};
use ordenes::words::{children, matches, name};
use ordenes::{Result, failure, say};
use std::fs::Metadata;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const SYNTAX: &str = "ERROR: Invalid argument/option.\r\nType \"FORFILES /?\" for usage.";
const DAY: i64 = 24 * 60 * 60 * 10_000_000;

/// Days since 1601, of a date in the calendar.
fn day_number(year: i64, month: i64, day: i64) -> i64 {
    // The years start in March, so that the odd day comes last.
    let (year, month) = if month < 3 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1;
    days - 584_694
}

/// `dd/mm/yyyy`, which is how windrost writes them, or `yyyy-mm-dd`.
pub fn parse_date(text: &str) -> Option<i64> {
    let parts: Vec<i64> = text
        .split(['/', '-', '.'])
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let (year, month, day) = match parts[..] {
        [year, month, day] if year > 31 => (year, month, day),
        [day, month, year] => (year, month, day),
        _ => return None,
    };
    let fine =
        (1601..=9999).contains(&year) && (1..=12).contains(&month) && (1..=31).contains(&day);
    fine.then(|| day_number(year, month, day))
}

/// Which files, according to `/d`: the ones changed since that day, or until it.
struct Since {
    after: bool,
    day: i64,
}

impl Since {
    fn parse(text: &str) -> Option<Self> {
        let (after, rest) = match text.split_at_checked(1)? {
            ("+", rest) => (true, rest),
            ("-", rest) => (false, rest),
            _ => (true, text),
        };
        let day = match rest.parse::<i64>() {
            Ok(days) => {
                let now = std::time::SystemTime::now();
                let since = now.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
                let today = since / 86_400 + day_number(1970, 1, 1);
                if after { today + days } else { today - days }
            }
            Err(_) => parse_date(rest)?,
        };
        Some(Self { after, day })
    }

    fn fits(&self, data: &Metadata) -> bool {
        let day = data.last_write_time() as i64 / DAY;
        if self.after {
            day >= self.day
        } else {
            day <= self.day
        }
    }
}

/// `0x22` is the letter with that number.
fn letters(command: &str) -> String {
    let mut text = String::new();
    let mut rest = command;
    while let Some(at) = rest.to_ascii_lowercase().find("0x") {
        text += &rest[..at];
        let digits = rest.get(at + 2..at + 4);
        match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(letter) => {
                text.push(letter as char);
                rest = &rest[at + 4..];
            }
            None => {
                text += &rest[at..at + 2];
                rest = &rest[at + 2..];
            }
        }
    }
    text + rest
}

fn fill(command: &str, path: &Path, relative: &Path, data: &Metadata) -> String {
    let quoted = |text: String| format!("\"{text}\"");
    let part = |part: Option<&std::ffi::OsStr>| {
        quoted(part.unwrap_or_default().to_string_lossy().into_owned())
    };
    let date = ordenes::folders::date(data.last_write_time());
    let (date, time) = date.split_once(' ').unwrap_or((&date, ""));
    // The longest first: `@fname` before `@f…`.
    let values = [
        ("@relpath", quoted(format!(".\\{}", relative.display()))),
        ("@fname", part(path.file_stem())),
        (
            "@fsize",
            if data.is_dir() { 0 } else { data.len() }.to_string(),
        ),
        ("@fdate", date.to_owned()),
        ("@ftime", time.trim().to_owned()),
        (
            "@isdir",
            if data.is_dir() { "TRUE" } else { "FALSE" }.to_owned(),
        ),
        ("@file", quoted(name(path))),
        ("@path", quoted(path.display().to_string())),
        ("@ext", part(path.extension())),
    ];
    let mut text = String::new();
    let mut rest = command;
    while let Some(at) = rest.find('@') {
        text += &rest[..at];
        rest = &rest[at..];
        let is_it = |(name, _): &&(&str, String)| {
            rest.get(..name.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(name))
        };
        match values.iter().find(is_it) {
            Some((name, value)) => {
                text += value;
                rest = &rest[name.len()..];
            }
            None => {
                text.push('@');
                rest = &rest[1..];
            }
        }
    }
    text + rest
}

struct Walk {
    mask: String,
    below: bool,
    since: Option<Since>,
    command: String,
    found: bool,
}

impl Walk {
    fn folder(&mut self, folder: &Path, relative: &Path) -> Result {
        let entries = children(&folder.to_string_lossy());
        for entry in entries.map_err(|error| format!("ERROR: {}", explain(&error)))? {
            let Ok(data) = entry.metadata() else {
                continue;
            };
            let (path, relative) = (entry.path(), relative.join(entry.file_name()));
            let is_wanted = matches(&self.mask, &name(&path))
                && self.since.as_ref().is_none_or(|since| since.fits(&data));
            if is_wanted {
                self.found = true;
                self.open(&fill(&self.command, &path, &relative, &data), folder)?;
            }
            if self.below && data.is_dir() {
                self.folder(&path, &relative)?;
            }
        }
        Ok(())
    }

    fn open(&self, command: &str, folder: &Path) -> Result {
        let command = command.trim();
        let (program, rest) = match command.strip_prefix('"') {
            Some(inside) => inside.split_once('"').unwrap_or((inside, "")),
            None => command.split_once(' ').unwrap_or((command, "")),
        };
        // `raw_arg`: the quotes belong to whoever wrote the command.
        let mut command = Command::new(program);
        command.raw_arg(rest.trim_start()).current_dir(folder);
        let missing = |_| format!("ERROR: The system cannot find the file specified: {program}");
        command.status().map_err(missing)?;
        Ok(())
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let known = ["p=", "m=", "s", "c=", "d="];
    let line = Line::parse(arguments, &known, false, |_| failure(1, SYNTAX))?;
    if !line.rest.is_empty() {
        return Err(failure(1, SYNTAX));
    }
    let since = match line.value("d") {
        Some(text) => Some(Since::parse(text).ok_or_else(|| failure(1, "ERROR: Invalid date."))?),
        None => None,
    };
    let start = line.value("p").unwrap_or(".").replace('/', "\\");
    let start = PathBuf::from(ordenes::words::full(&start));
    if !start.is_dir() {
        return Err(failure(1, "ERROR: The directory name is invalid."));
    }
    let mut walk = Walk {
        mask: line.value("m").unwrap_or("*").to_owned(),
        below: line.has("s"),
        since,
        command: letters(line.value("c").unwrap_or("cmd /c echo @file")),
        found: false,
    };
    // Windows leaves an empty line before what the commands write.
    say!("");
    walk.folder(&start, Path::new(""))?;
    let _ = std::io::stdout().flush();
    match walk.found {
        true => Ok(0),
        false => Err(failure(
            1,
            "ERROR: No files found with the specified search criteria.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(day_number(1601, 1, 1), 0);
        assert_eq!(day_number(1970, 1, 1), 134_774);
        assert_eq!(parse_date("01/01/1970"), Some(134_774));
        assert_eq!(parse_date("1970-01-02"), Some(134_775));
        assert_eq!(parse_date("1/13/2026"), None);
    }

    #[test]
    fn numbers_are_letters() {
        assert_eq!(letters("echo 0x22a0X22 0xzz"), "echo \"a\" 0xzz");
    }
}
