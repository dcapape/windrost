//! `robocopy`: leaves a folder like another one.

use crate::{attributes, forfiles};
use ordenes::line::{Line, Output, explain};
use ordenes::words::{full, matches, name};
use ordenes::{Failure, Result, failure};
use std::collections::BTreeMap;
use std::fs::{self, File, FileTimes, Metadata};
use std::io::{self, Write};
use std::os::windows::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

// What it ends with, together.
const COPIED: u8 = 1;
const EXTRA: u8 = 2;
const MISMATCHED: u8 = 4;
const FAILED: u8 = 8;
const FATAL: u8 = 16;

const SWITCHES: [&str; 73] = [
    "s",
    "e",
    "lev:",
    "z",
    "b",
    "zb",
    "j",
    "efsraw",
    "copy:",
    "dcopy:",
    "sec",
    "copyall",
    "nocopy",
    "secfix",
    "timfix",
    "purge",
    "mir",
    "mov",
    "move",
    "a+:",
    "a-:",
    "create",
    "fat",
    "256",
    "ipg:",
    "sj",
    "sl",
    "mt:",
    "nodcopy",
    "nooffload",
    "compress",
    "a",
    "m",
    "ia:",
    "xa:",
    "xc",
    "xn",
    "xo",
    "xx",
    "xl",
    "is",
    "it",
    "im",
    "max:",
    "min:",
    "maxage:",
    "minage:",
    "maxlad:",
    "minlad:",
    "xj",
    "xjd",
    "xjf",
    "fft",
    "dst",
    "r:",
    "w:",
    "tbd",
    "l",
    "x",
    "v",
    "ts",
    "fp",
    "bytes",
    "ns",
    "nc",
    "nfl",
    "ndl",
    "np",
    "eta",
    "log:",
    "log+:",
    "tee",
    "njh",
];
const MORE_SWITCHES: [&str; 4] = ["njs", "unilog:", "unilog+:", "unicode"];

fn fatal(text: impl std::fmt::Display) -> Failure {
    failure(FATAL, text)
}

/// How many of each kind: all, copied, skipped, mismatched, failed and extra.
type Count = [u64; 6];
const ALL: usize = 0;
const DONE: usize = 1;
const SKIPPED: usize = 2;
const MISMATCH: usize = 3;
const FAILURE: usize = 4;
const EXTRAS: usize = 5;

struct Robot {
    line: Line,
    patterns: Vec<String>,
    without_files: Vec<String>,
    without_folders: Vec<String>,
    levels: usize,
    retries: u32,
    wait: Duration,
    /// Sizes and dates of the files that are wanted.
    sizes: [Option<u64>; 2],
    days: [Option<i64>; 2],
    code: u8,
    folders: Count,
    files: Count,
    bytes: Count,
    log: Option<File>,
    output: Output,
}

fn day(time: u64) -> i64 {
    (time / (86_400 * 10_000_000)) as i64
}

impl Robot {
    fn has(&self, name: &str) -> bool {
        self.line.has(name)
    }

    fn write(&mut self, text: &str) {
        if self.log.is_none() || self.has("tee") {
            self.output.line(text);
        }
        if let Some(log) = &mut self.log {
            let _ = write!(log, "{text}\r\n");
        }
    }

    fn purges(&self) -> bool {
        self.has("purge") || self.has("mir")
    }

    /// Whether a name, or a whole path, is among those that are left out.
    fn is_out(list: &[String], path: &Path) -> bool {
        let whole = full(&path.to_string_lossy());
        list.iter().any(|one| {
            matches(one, &name(path)) || one.contains('\\') && matches(&full(one), &whole)
        })
    }

    fn size(&self, bytes: u64) -> String {
        const UNITS: [(u64, &str); 3] = [(1 << 30, "g"), (1 << 20, "m"), (1 << 10, "k")];
        let unit = UNITS
            .iter()
            .find(|(size, _)| bytes >= *size && !self.has("bytes"));
        match unit {
            Some((size, letter)) if *size > 1 << 10 => {
                format!("{:.1} {letter}", bytes as f64 / *size as f64)
            }
            _ => bytes.to_string(),
        }
    }

    fn show_file(&mut self, kind: &str, size: u64, path: &Path) {
        if self.has("nfl") {
            return;
        }
        let shown = match self.has("fp") {
            true => full(&path.to_string_lossy()),
            false => name(path),
        };
        let kind = if self.has("nc") { "" } else { kind };
        let size = if self.has("ns") {
            String::new()
        } else {
            self.size(size)
        };
        self.write(&format!("\t{kind:>12}  \t{size:>8}\t{shown}"));
    }

    /// What has to be done with a file, and its name in the list. `None` if it is skipped.
    fn class(&self, data: &Metadata, old: Option<&Metadata>) -> (&'static str, bool) {
        let Some(old) = old else {
            return ("New File", !self.has("xl"));
        };
        // With `/fft`, as in FAT, times are only good to two seconds.
        let near = if self.has("fft") { 20_000_000 } else { 0 };
        let (new, old_time) = (data.last_write_time(), old.last_write_time());
        if new.abs_diff(old_time) <= near {
            if data.len() != old.len() {
                return ("Changed", !self.has("xc"));
            }
            let tweaked = data.file_attributes() & 0x27 != old.file_attributes() & 0x27;
            return match tweaked {
                true => ("Tweaked", self.has("it")),
                false => ("Same", self.has("is")),
            };
        }
        match new > old_time {
            true => ("Newer", !self.has("xn")),
            false => ("Older", !self.has("xo")),
        }
    }

    fn is_wanted(&self, path: &Path, data: &Metadata) -> bool {
        let own = data.file_attributes();
        let mask = |name| self.line.value(name).and_then(attributes::mask);
        let [smallest, largest] = self.sizes;
        let [oldest, newest] = self.days;
        let day = day(data.last_write_time());
        !(Self::is_out(&self.without_files, path)
            || mask("ia").is_some_and(|mask| own & mask == 0)
            || mask("xa").is_some_and(|mask| own & mask != 0)
            || (self.has("a") || self.has("m")) && own & attributes::ARCHIVE == 0
            || smallest.is_some_and(|size| data.len() < size)
            || largest.is_some_and(|size| data.len() > size)
            || oldest.is_some_and(|oldest| day < oldest)
            || newest.is_some_and(|newest| day > newest))
    }

    /// Does something as many times as asked if it fails.
    fn insist(&mut self, what: &str, path: &Path, action: impl Fn() -> io::Result<()>) -> bool {
        for turn in 0..=self.retries {
            let Err(error) = action() else {
                return true;
            };
            let code = error.raw_os_error().unwrap_or(0);
            let path = full(&path.to_string_lossy());
            self.write(&format!("ERROR {code} (0x{code:08X}) {what} {path}"));
            self.write(&explain(&error));
            if turn < self.retries {
                let seconds = self.wait.as_secs();
                self.write(&format!("Waiting {seconds} seconds... Retrying..."));
                sleep(self.wait);
            }
        }
        self.write("ERROR: RETRY LIMIT EXCEEDED.");
        self.write("");
        self.code |= FAILED;
        false
    }

    fn copy(&mut self, source: &Path, target: &Path, data: &Metadata) -> bool {
        let flags = self.line.value("copy").unwrap_or("DAT").to_uppercase();
        let only_names = self.has("create");
        let add = self
            .line
            .value("a+")
            .and_then(attributes::mask)
            .unwrap_or(0);
        let remove = self
            .line
            .value("a-")
            .and_then(attributes::mask)
            .unwrap_or(0);
        self.insist("Copying File", source, || {
            if let Ok(old) = fs::metadata(target)
                && old.file_attributes() & attributes::READ_ONLY != 0
            {
                attributes::set(target, old.file_attributes() & !attributes::READ_ONLY)?;
            }
            if only_names {
                File::create(target)?;
            } else {
                fs::copy(source, target)?;
            }
            // `fs::copy` leaves the date and the attributes; what is not wanted is removed.
            if !flags.contains('A') {
                attributes::set(target, attributes::ARCHIVE)?;
            }
            if add | remove != 0 {
                let own = fs::metadata(target)?.file_attributes();
                attributes::set(target, own & !remove | add)?;
            }
            if flags.contains('T') && !only_names {
                let file = File::options().write(true).open(target);
                // The read-only ones already have it from the copy.
                if let (Ok(file), Ok(time)) = (file, data.modified()) {
                    file.set_times(FileTimes::new().set_modified(time))?;
                }
            }
            Ok(())
        })
    }

    fn remove(&mut self, path: &Path, is_folder: bool) -> bool {
        self.insist("Deleting", path, || {
            let own = fs::symlink_metadata(path)?.file_attributes();
            if own & attributes::READ_ONLY != 0 {
                attributes::set(path, own & !attributes::READ_ONLY)?;
            }
            match is_folder {
                true => fs::remove_dir_all(path),
                false => fs::remove_file(path),
            }
        })
    }

    fn folder(&mut self, source: &Path, target: &Path, level: usize) {
        /// What is in a folder, by its name in lowercase.
        type Entries = BTreeMap<String, (PathBuf, Metadata)>;
        let list = |folder: &Path| -> io::Result<Entries> {
            let mut found = Entries::new();
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let path = entry.path();
                // Through the links, except those that lead nowhere.
                let data = fs::metadata(&path).or_else(|_| entry.metadata())?;
                found.insert(
                    entry.file_name().to_string_lossy().to_lowercase(),
                    (path, data),
                );
            }
            Ok(found)
        };
        self.folders[ALL] += 1;
        let entries = match list(source) {
            Ok(entries) => entries,
            Err(error) => {
                let code = error.raw_os_error().unwrap_or(0);
                let path = full(&source.to_string_lossy());
                self.write(&format!(
                    "ERROR {code} (0x{code:08X}) Scanning Source Directory {path}"
                ));
                self.write(&explain(&error));
                self.code |= FAILED;
                self.folders[FAILURE] += 1;
                return;
            }
        };
        let mut old = list(target).unwrap_or_default();
        let is_new = !target.is_dir();
        let only_shown = self.has("l");
        let files: Vec<_> = entries
            .iter()
            .filter(|(key, (_, data))| {
                !data.is_dir() && self.patterns.iter().any(|pattern| matches(pattern, key))
            })
            .collect();
        if !self.has("ndl") {
            let kind = if is_new { "New Dir" } else { "" };
            let path = full(&source.to_string_lossy());
            let count = files.len();
            let end = if path.ends_with('\\') { "" } else { "\\" };
            self.write(&format!("\t{kind:>12}  \t{count:>8}\t{path}{end}"));
        }
        if is_new && !only_shown {
            let created = self.insist("Creating Destination Directory", target, || {
                fs::create_dir_all(target)
            });
            if !created {
                self.folders[FAILURE] += 1;
                return;
            }
        }
        self.folders[if is_new { DONE } else { SKIPPED }] += 1;

        for (key, (path, data)) in files {
            let before = old.remove(key);
            let size = data.len();
            self.files[ALL] += 1;
            self.bytes[ALL] += size;
            if !self.is_wanted(path, data) {
                self.files[SKIPPED] += 1;
                self.bytes[SKIPPED] += size;
                continue;
            }
            if before.as_ref().is_some_and(|(_, old)| old.is_dir()) {
                self.files[MISMATCH] += 1;
                self.code |= MISMATCHED;
                self.show_file("*Mismatch", size, path);
                continue;
            }
            let (kind, is_due) = self.class(data, before.as_ref().map(|(_, old)| old));
            if !is_due {
                self.files[SKIPPED] += 1;
                self.bytes[SKIPPED] += size;
                if self.has("v") {
                    self.show_file(&kind.to_lowercase(), size, path);
                }
                continue;
            }
            self.show_file(kind, size, path);
            let to = target.join(name(path));
            if !only_shown && !self.has("nocopy") && !self.copy(path, &to, data) {
                self.files[FAILURE] += 1;
                self.bytes[FAILURE] += size;
                continue;
            }
            self.code |= COPIED;
            self.files[DONE] += 1;
            self.bytes[DONE] += size;
            if !only_shown {
                if self.has("m") {
                    let own = data.file_attributes() & !attributes::ARCHIVE;
                    let _ = attributes::set(path, own);
                }
                if self.has("mov") || self.has("move") {
                    self.remove(path, false);
                }
            }
        }

        let below = ["s", "e", "mir", "move"].iter().any(|one| self.has(one));
        let folders: Vec<_> = entries
            .iter()
            .filter(|(_, (_, data))| data.is_dir())
            .collect();
        for (key, (path, _)) in folders {
            let before = old.remove(key);
            let is_link = fs::symlink_metadata(path).is_ok_and(|data| {
                data.file_type().is_symlink() || data.file_type().is_symlink_dir()
            });
            if !below
                || self.levels != 0 && level >= self.levels
                || Self::is_out(&self.without_folders, path)
                || is_link && (self.has("xj") || self.has("xjd"))
            {
                continue;
            }
            if before.is_some_and(|(_, old)| !old.is_dir()) {
                self.folders[MISMATCH] += 1;
                self.code |= MISMATCHED;
                continue;
            }
            // `/s` leaves out the empty ones.
            let is_empty = || fs::read_dir(path).is_ok_and(|mut all| all.next().is_none());
            if !["e", "mir"].iter().any(|one| self.has(one)) && is_empty() {
                continue;
            }
            self.folder(path, &target.join(name(path)), level + 1);
            if self.has("move") && !only_shown {
                let _ = fs::remove_dir(path);
            }
        }

        // What is only in the target. What has been left out on purpose is not touched.
        for (key, (path, data)) in old {
            let is_folder = data.is_dir();
            let is_ours = match is_folder {
                true => below && !Self::is_out(&self.without_folders, &path),
                false => {
                    self.patterns.iter().any(|pattern| matches(pattern, &key))
                        && !Self::is_out(&self.without_files, &path)
                }
            };
            if !is_ours || entries.contains_key(&key) || self.has("xx") && !self.purges() {
                continue;
            }
            self.code |= EXTRA;
            if is_folder {
                self.folders[EXTRAS] += 1;
                if !self.has("ndl") {
                    let path = full(&path.to_string_lossy());
                    self.write(&format!("\t{:>12}  \t{:>8}\t{path}\\", "*EXTRA Dir", -1));
                }
            } else {
                self.files[EXTRAS] += 1;
                self.bytes[EXTRAS] += data.len();
                self.show_file("*EXTRA File", data.len(), &path);
            }
            if self.purges() && !only_shown {
                self.remove(&path, is_folder);
            }
        }
    }

    fn header(&mut self, source: &str, target: &str) {
        const LINE: &str =
            "-------------------------------------------------------------------------------";
        let options: Vec<String> = self
            .line
            .switches
            .iter()
            .map(|(name, value)| match value {
                Some(value) => format!("/{}:{value}", name.to_uppercase()),
                None => format!("/{}", name.to_uppercase()),
            })
            .collect();
        let end = |path: &str| if path.ends_with('\\') { "" } else { "\\" };
        let mut lines = vec![
            LINE.to_owned(),
            "   ROBOCOPY     ::     Robust File Copy for Windows".to_owned(),
            LINE.to_owned(),
            String::new(),
            format!("   Source : {source}{}", end(source)),
            format!("     Dest : {target}{}", end(target)),
            String::new(),
            format!("    Files : {}", self.patterns.join(" ")),
            String::new(),
            format!("  Options : {}", options.join(" ")),
            String::new(),
            LINE.to_owned(),
            String::new(),
        ];
        for line in lines.drain(..) {
            self.write(&line);
        }
    }

    fn summary(&mut self, time: Duration) {
        self.write("");
        self.write(&"-".repeat(78));
        self.write("");
        let titles = ["Total", "Copied", "Skipped", "Mismatch", "FAILED", "Extras"];
        let row = |title: &str, cells: Vec<String>| {
            let cells: String = cells.iter().map(|cell| format!("{cell:>10}")).collect();
            format!("{title:>9} {cells}")
        };
        let mut lines = vec![row("", titles.map(str::to_owned).to_vec())];
        for (title, count) in [("Dirs :", self.folders), ("Files :", self.files)] {
            lines.push(row(title, count.map(|one| one.to_string()).to_vec()));
        }
        lines.push(row(
            "Bytes :",
            self.bytes.map(|one| self.size(one)).to_vec(),
        ));
        let seconds = time.as_secs();
        lines.push(format!(
            "  Times : {:>10}",
            format!(
                "{}:{:02}:{:02}",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60
            )
        ));
        for line in lines {
            self.write(&line);
        }
        self.write("");
    }
}

/// `10k`, `5m` or a number.
fn parse_size(text: &str) -> Option<u64> {
    let text = text.to_lowercase();
    let (digits, unit) = match text.trim_end_matches(['k', 'm', 'g']) {
        digits if digits.len() == text.len() => (digits, 0),
        digits => (digits, " kmg".find(&text[digits.len()..])?),
    };
    digits.parse::<u64>().ok()?.checked_mul(1 << (unit * 10))
}

/// A number of days ago, or a date such as `20261230`.
fn parse_age(text: &str) -> Option<i64> {
    let number = text.parse::<i64>().ok()?;
    if number < 1900 {
        let now = std::time::SystemTime::now();
        let since = now.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
        return Some(since / 86_400 + 134_774 - number);
    }
    let date = format!(
        "{}-{}-{}",
        number / 10_000,
        number / 100 % 100,
        number % 100
    );
    forfiles::parse_date(&date)
}

pub fn run(arguments: &[String]) -> Result<u8> {
    // `/xf` and `/xd` take everything up to the next switch.
    let mut without: [Vec<String>; 2] = Default::default();
    let mut others = Vec::new();
    let mut list = None;
    for argument in arguments {
        let lower = argument.to_lowercase();
        match lower.as_str() {
            "/xf" => list = Some(0),
            "/xd" => list = Some(1),
            _ if lower.starts_with('/') => {
                list = None;
                others.push(argument.clone());
            }
            _ => match list {
                Some(index) => {
                    without[index].push(argument.replace('/', "\\").trim_end_matches('\\').into());
                }
                None => others.push(argument.clone()),
            },
        }
    }
    let known: Vec<&str> = SWITCHES.into_iter().chain(MORE_SWITCHES).collect();
    let line = Line::parse(&others, &known, false, |argument| {
        fatal(format!("\r\nERROR : Invalid Parameter #1 : \"{argument}\""))
    })?;
    let [source, target, patterns @ ..] = &line.rest[..] else {
        let text = "\r\nERROR : No Destination Directory Specified.\r\n\r\n       Simple Usage :: \
                    ROBOCOPY source destination /MIR\r\n\r\n             source :: Source \
                    Directory (drive:\\path or \\\\server\\share\\path).\r\n        destination :: \
                    Destination Dir  (drive:\\path or \\\\server\\share\\path).\r\n               \
                    /MIR :: Mirror a complete directory tree.\r\n\r\n    For more usage \
                    information run ROBOCOPY /?";
        return Err(fatal(text));
    };
    let whole = |path: &str| full(&path.replace('/', "\\"));
    let (source, target) = (whole(source), whole(target));
    let number = |name: &str, default: u32| match line.value(name) {
        Some(text) => text.parse().map_err(|_| {
            fatal(format!(
                "\r\nERROR : Invalid Parameter : \"/{}:{text}\"",
                name.to_uppercase()
            ))
        }),
        None => Ok(default),
    };
    let (retries, wait, levels) = (number("r", 1_000_000)?, number("w", 30)?, number("lev", 0)?);
    let mut log = None;
    for name in ["log", "unilog", "log+", "unilog+"] {
        if let Some(path) = line.value(name) {
            let is_more = name.ends_with('+');
            let mut options = File::options();
            options
                .create(true)
                .append(is_more)
                .write(true)
                .truncate(!is_more);
            let file = options.open(path);
            log = Some(file.map_err(|error| fatal(format!("{path}: {}", explain(&error))))?);
        }
    }
    let patterns = match patterns {
        [] => vec!["*.*".to_owned()],
        some => some.to_vec(),
    };
    let [without_files, without_folders] = without;
    let mut robot = Robot {
        sizes: ["min", "max"].map(|name| line.value(name).and_then(parse_size)),
        days: ["maxage", "minage"].map(|name| line.value(name).and_then(parse_age)),
        patterns,
        without_files,
        without_folders,
        levels: levels as usize,
        retries,
        wait: Duration::from_secs(wait.into()),
        code: 0,
        folders: [0; 6],
        files: [0; 6],
        bytes: [0; 6],
        log,
        output: Output::new(),
        line,
    };
    if !robot.has("njh") {
        robot.header(&source, &target);
    }
    if !Path::new(&source).is_dir() {
        robot.write(&format!(
            "ERROR 2 (0x00000002) Accessing Source Directory {source}\\"
        ));
        robot.write("The system cannot find the file specified.");
        return Ok(FATAL);
    }
    let end = |path: &str| path.trim_end_matches('\\').to_lowercase() + "\\";
    let same = end(&source) == end(&target);
    if same || robot.purges() && end(&source).starts_with(&end(&target)) {
        // It would delete the source itself.
        robot.write("ERROR : The source is the destination, or is inside it.");
        return Ok(FATAL);
    }
    if end(&target).starts_with(&end(&source)) {
        // It would copy itself endlessly.
        robot
            .without_folders
            .push(target.trim_end_matches('\\').to_owned());
    }
    let start = Instant::now();
    robot.folder(Path::new(&source), Path::new(&target), 1);
    if !robot.has("njs") {
        robot.summary(start.elapsed());
    }
    Ok(robot.code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ages() {
        assert_eq!(parse_size("10"), Some(10));
        assert_eq!(parse_size("2K"), Some(2048));
        assert_eq!(parse_size("1m"), Some(1 << 20));
        assert_eq!(parse_size("x"), None);
        assert_eq!(parse_age("19700102"), Some(134_775));
    }
}
