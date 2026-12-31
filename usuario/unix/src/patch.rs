//! `patch`: applies the changes that `diff -u` or `git diff` write.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::args::{self, Known, Parsed, Takes};

const OPTIONS: &[Known] = &[
    ('p', "strip", Takes::Value),
    ('i', "input", Takes::Value),
    ('d', "directory", Takes::Value),
    ('o', "output", Takes::Value),
    ('r', "reject-file", Takes::Value),
    ('F', "fuzz", Takes::Value),
    ('R', "reverse", Takes::Nothing),
    ('N', "forward", Takes::Nothing),
    ('f', "force", Takes::Nothing),
    ('t', "batch", Takes::Nothing),
    ('s', "quiet", Takes::Nothing),
    ('s', "silent", Takes::Nothing),
    ('b', "backup", Takes::Nothing),
    ('z', "suffix", Takes::Value),
    ('E', "remove-empty-files", Takes::Nothing),
    ('u', "unified", Takes::Nothing),
    ('l', "ignore-whitespace", Takes::Nothing),
    ('D', "dry-run", Takes::Nothing),
    ('B', "binary", Takes::Nothing),
    ('M', "no-backup-if-mismatch", Takes::Nothing),
    ('v', "verbose", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

const HELP: &str = "\
Usage: patch [option ...] [file [patch]]
  -p num, --strip=num     take that many folders from the names
  -i file, --input=file   read it from the file, and not from the input
  -d dir, --directory=dir go to that folder first
  -o file, --output=file  write the result there
  -R, --reverse           undo it
  -N, --forward           skip what seems to be already applied
  -F num, --fuzz=num      how many lines around may be different (2)
  -b, --backup            keep the file as it was, with .orig
  -E                      delete the files that are left empty
  -l                      the blanks may be different
  -s, --quiet             only say what fails
      --dry-run           do not change anything
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Both,
    Old,
    New,
}

#[derive(Clone)]
struct Hunk {
    /// Where it starts in each file.
    starts: [usize; 2],
    lines: Vec<(Side, Vec<u8>)>,
}

impl Hunk {
    fn reversed(&self) -> Self {
        let turn = |side| match side {
            Side::Both => Side::Both,
            Side::Old => Side::New,
            Side::New => Side::Old,
        };
        let lines = self
            .lines
            .iter()
            .map(|(side, line)| (turn(*side), line.clone()));
        Self {
            starts: [self.starts[1], self.starts[0]],
            lines: lines.collect(),
        }
    }

    fn side(&self, without: Side) -> Vec<&[u8]> {
        let lines = self.lines.iter().filter(|(side, _)| *side != without);
        lines.map(|(_, line)| line.as_slice()).collect()
    }

    /// The lines around, before and after the changes.
    fn context(&self) -> (usize, usize) {
        let is_context = |line: &&(Side, Vec<u8>)| line.0 == Side::Both;
        let before = self.lines.iter().take_while(is_context).count();
        (
            before,
            self.lines.iter().rev().take_while(is_context).count(),
        )
    }
}

/// What there is to do with a file. Without a name it is `/dev/null`: there is none.
#[derive(Default)]
struct Change {
    names: [Option<String>; 2],
    is_rename: bool,
    hunks: Vec<Hunk>,
}

fn header_name(line: &str) -> Option<String> {
    // The date goes after a tab.
    let name = line.split('\t').next().unwrap_or("").trim_end();
    let name = match name
        .strip_prefix('"')
        .and_then(|name| name.strip_suffix('"'))
    {
        Some(quoted) => unquote(quoted),
        None => name.to_owned(),
    };
    (name != "/dev/null").then_some(name)
}

/// The names that `git` writes in quotes, with their bytes in octal.
fn unquote(text: &str) -> String {
    let (mut bytes, mut rest) = (vec![], text.as_bytes());
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'\\' {
            bytes.push(*first);
            continue;
        }
        match after {
            [
                a @ b'0'..=b'3',
                b @ b'0'..=b'7',
                c @ b'0'..=b'7',
                after @ ..,
            ] => {
                bytes.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
                rest = after;
            }
            [c, after @ ..] => {
                bytes.push(match c {
                    b'n' => b'\n',
                    b't' => b'\t',
                    _ => *c,
                });
                rest = after;
            }
            [] => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn range(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// `@@ -1,2 +1,3 @@`
fn hunk_header(line: &str) -> Option<[(usize, usize); 2]> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    Some([range(old)?, range(new)?])
}

fn parse(data: &[u8]) -> Result<Vec<Change>, String> {
    let lines: Vec<&[u8]> = data.split_inclusive(|byte| *byte == b'\n').collect();
    let text = |index: usize| {
        let line = lines.get(index).copied().unwrap_or_default();
        String::from_utf8_lossy(line)
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    };
    let mut changes: Vec<Change> = vec![];
    // The one that `git` announces, which may have no hunks if it is only renamed.
    let mut git: Option<Change> = None;
    let mut at = 0;
    while at < lines.len() {
        let line = text(at);
        if line.starts_with("diff --git ") {
            changes.extend(git.take().filter(|change| change.is_rename));
            git = Some(Change::default());
        } else if let Some(change) = &mut git {
            if let Some(name) = line.strip_prefix("rename from ") {
                change.names[0] = header_name(name).map(|name| format!("a/{name}"));
            } else if let Some(name) = line.strip_prefix("rename to ") {
                change.names[1] = header_name(name).map(|name| format!("b/{name}"));
                change.is_rename = true;
            } else if line == "GIT binary patch" {
                return Err("git binary diffs are not supported.".into());
            }
        }
        let next = text(at + 1);
        if line.starts_with("*** ") && next.starts_with("--- ") && text(at + 2).starts_with("*****")
        {
            return Err("context diffs are not supported, only the unified ones".into());
        }
        if line.starts_with("--- ")
            && next.starts_with("+++ ")
            && hunk_header(&text(at + 2)).is_some()
        {
            let is_rename = git.take().is_some_and(|change| change.is_rename);
            let mut change = Change {
                names: [header_name(&line[4..]), header_name(&next[4..])],
                is_rename,
                hunks: vec![],
            };
            at += 2;
            while let Some(ranges) = hunk_header(&text(at)) {
                at += 1;
                change.hunks.push(hunk(&lines, &mut at, ranges)?);
            }
            changes.push(change);
            continue;
        }
        // One without names, for the file that is given.
        if let Some(ranges) = hunk_header(&line) {
            if changes.is_empty() {
                changes.push(Change::default());
            }
            at += 1;
            let hunk = hunk(&lines, &mut at, ranges)?;
            if let Some(change) = changes.last_mut() {
                change.hunks.push(hunk);
            }
            continue;
        }
        at += 1;
    }
    changes.extend(git.filter(|change| change.is_rename));
    Ok(changes)
}

fn hunk(lines: &[&[u8]], at: &mut usize, ranges: [(usize, usize); 2]) -> Result<Hunk, String> {
    let [mut old, mut new] = ranges.map(|(_, count)| count);
    let mut hunk = Hunk {
        starts: ranges.map(|(start, _)| start),
        lines: vec![],
    };
    loop {
        let line = lines.get(*at).copied().unwrap_or_default();
        if line.first() == Some(&b'\\') {
            // "\ No newline at end of file" is for the previous one.
            if let Some((_, last)) = hunk.lines.last_mut() {
                last.pop_if(|byte| *byte == b'\n');
                last.pop_if(|byte| *byte == b'\r');
            }
            *at += 1;
            continue;
        }
        if old == 0 && new == 0 {
            return Ok(hunk);
        }
        let malformed = || {
            format!(
                "malformed patch at line {}: {}",
                *at + 1,
                String::from_utf8_lossy(line)
            )
        };
        let (side, text) = match line {
            [b' ', text @ ..] => (Side::Both, text),
            [b'-', text @ ..] => (Side::Old, text),
            [b'+', text @ ..] => (Side::New, text),
            // Some programs take the blanks from the end of the lines.
            [b'\n', ..] | [b'\r', b'\n'] | [b'\t', ..] => (Side::Both, line),
            [] => return Err("unexpected end of file in patch".into()),
            _ => return Err(malformed()),
        };
        if side != Side::New {
            old = old.checked_sub(1).ok_or_else(malformed)?;
        }
        if side != Side::Old {
            new = new.checked_sub(1).ok_or_else(malformed)?;
        }
        hunk.lines.push((side, text.to_vec()));
        *at += 1;
    }
}

struct Applied {
    data: Vec<u8>,
    failed: Vec<usize>,
    /// Some hunk was not exactly where it should be.
    is_moved: bool,
    messages: Vec<String>,
}

struct Rules {
    fuzz: usize,
    ignore_blanks: bool,
}

fn body(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

impl Rules {
    fn is_same(&self, left: &[u8], right: &[u8], ignore_ends: bool) -> bool {
        if self.ignore_blanks {
            let words = |line: &[u8]| {
                let words = line
                    .split(u8::is_ascii_whitespace)
                    .filter(|word| !word.is_empty());
                words.map(<[u8]>::to_vec).collect::<Vec<_>>()
            };
            return words(left) == words(right);
        }
        left == right
            || ignore_ends
                && body(left) == body(right)
                && left.ends_with(b"\n") == right.ends_with(b"\n")
    }
}

fn apply(data: &[u8], hunks: &[Hunk], rules: &Rules) -> Applied {
    let lines: Vec<&[u8]> = data.split_inclusive(|byte| *byte == b'\n').collect();
    // With the ends of the lines of Windows in the file and not in the patch, those of the file stay.
    let has_cr = |line: &[u8]| line.ends_with(b"\r\n");
    let file_cr = lines.first().is_some_and(|line| has_cr(line));
    let patch_cr = hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .any(|(_, line)| has_cr(line));
    let ignore_ends = file_cr != patch_cr;
    let mut applied = Applied {
        data: Vec::with_capacity(data.len()),
        failed: vec![],
        is_moved: false,
        messages: vec![],
    };
    // What has already been copied, and how much the lines have moved.
    let (mut done, mut offset, mut grown) = (0, 0isize, 0isize);
    for (index, hunk) in hunks.iter().enumerate() {
        let old = hunk.side(Side::New);
        let new_count = hunk.side(Side::Old).len();
        // One that takes nothing goes after its line, and not in its place.
        let first = hunk.starts[0].saturating_sub(usize::from(!old.is_empty()));
        let (before, after) = hunk.context();
        let mut found = None;
        'fuzz: for fuzz in 0..=rules.fuzz.min(before.max(after)) {
            let most = before.max(after);
            let cut = |context: usize| (fuzz + context).saturating_sub(most).min(context);
            let (top, bottom) = (cut(before), cut(after));
            let part = &old[top..old.len() - bottom];
            let wanted = first as isize + offset + top as isize;
            let last = lines.len() as isize - part.len() as isize - bottom as isize;
            let fits = |place: isize| {
                place >= (done + top) as isize
                    && place <= last
                    && part
                        .iter()
                        .zip(&lines[place as usize..])
                        .all(|(left, right)| rules.is_same(left, right, ignore_ends))
            };
            // With less before than after, it is at the start of the file, and nowhere else.
            let is_start = before < after && hunk.starts[0] <= 1;
            let is_end = after < before && fuzz == 0;
            let reach = if old.is_empty() || is_start {
                0
            } else {
                lines.len() as isize
            };
            for distance in 0..=reach {
                for place in [wanted + distance, wanted - distance] {
                    if fits(place) && !(is_end && distance > 0 && place != last) {
                        found = Some((place as usize - top, top, bottom, fuzz));
                        break 'fuzz;
                    }
                }
            }
        }
        let number = index + 1;
        let Some((place, top, bottom, fuzz)) = found else {
            applied.failed.push(index);
            let at = (first as isize + 1 + grown).max(1);
            applied
                .messages
                .push(format!("Hunk #{number} FAILED at {at}."));
            continue;
        };
        let moved = place as isize - first as isize;
        if moved != 0 || fuzz > 0 {
            applied.is_moved = true;
            let mut text = format!("Hunk #{number} succeeded at {}", place as isize + 1 + grown);
            if fuzz > 0 {
                text += &format!(" with fuzz {fuzz}");
            }
            if moved != 0 {
                let plural = if moved.abs() == 1 { "" } else { "s" };
                text += &format!(" (offset {moved} line{plural})");
            }
            applied.messages.push(text + ".");
        }
        offset = moved;
        lines[done..place + top]
            .iter()
            .for_each(|line| applied.data.extend_from_slice(line));
        let mut at = place + top;
        for (side, line) in &hunk.lines[top..hunk.lines.len() - bottom] {
            // The lines around stay as they are in the file.
            if *side != Side::New {
                if *side == Side::Both {
                    applied.data.extend_from_slice(lines[at]);
                }
                at += 1;
                continue;
            }
            match line.strip_suffix(b"\n") {
                Some(text) if ignore_ends => {
                    applied
                        .data
                        .extend_from_slice(text.strip_suffix(b"\r").unwrap_or(text));
                    applied
                        .data
                        .extend_from_slice(if file_cr { b"\r\n" } else { b"\n" });
                }
                _ => applied.data.extend_from_slice(line),
            }
        }
        done = at;
        grown += new_count as isize - old.len() as isize;
    }
    lines[done..]
        .iter()
        .for_each(|line| applied.data.extend_from_slice(line));
    applied
}

fn strip(name: &str, count: Option<usize>) -> Option<String> {
    let name = name.replace('\\', "/");
    let Some(count) = count else {
        return name.rsplit('/').next().map(str::to_owned);
    };
    let mut rest = name.as_str();
    for _ in 0..count {
        rest = rest.split_once('/')?.1.trim_start_matches('/');
    }
    (!rest.is_empty()).then(|| rest.to_owned())
}

/// The patches come from outside: they cannot leave the folder.
fn is_safe(name: &str) -> bool {
    let has_drive = name.as_bytes().get(1) == Some(&b':');
    !name.starts_with('/') && !has_drive && name.split('/').all(|part| part != "..")
}

struct Patch {
    options: Parsed,
    strip: Option<usize>,
    rules: Rules,
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    match run(args) {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            eprintln!("patch: **** {error}");
            2
        }
    }
}

fn run(args: Vec<String>) -> Result<bool, String> {
    let options = args::parse(OPTIONS, args)?;
    if options.has('h') {
        crate::say(HELP);
        return Ok(true);
    }
    let number = |option| match options.value(option) {
        Some(text) => {
            let error = || format!("'{text}' is not a number");
            text.parse::<usize>().map(Some).map_err(|_| error())
        }
        None => Ok(None),
    };
    let patch = Patch {
        strip: number('p')?,
        rules: Rules {
            fuzz: number('F')?.unwrap_or(2),
            ignore_blanks: options.has('l'),
        },
        options,
    };
    let options = &patch.options;
    if let Some(folder) = options.value('d') {
        let error = |error| {
            format!(
                "Can't change to directory {folder} : {}",
                crate::reason(&error)
            )
        };
        std::env::set_current_dir(crate::path(folder)).map_err(error)?;
    }
    let input = options
        .value('i')
        .or(options.operands.get(1).map(String::as_str))
        .unwrap_or("-");
    let error = |error| format!("Can't open patch file {input} : {}", crate::reason(&error));
    let changes = parse(&crate::read(input).map_err(error)?)?;
    if changes.is_empty() {
        return Err("Only garbage was found in the patch input.".into());
    }
    let mut is_done = true;
    for change in &changes {
        is_done &= patch.change(change)?;
    }
    Ok(is_done)
}

impl Patch {
    fn say(&self, text: &str) {
        if !self.options.has('s') {
            crate::say(&format!("{text}\n"));
        }
    }

    /// The file that it is about.
    fn find(&self, names: &[Option<String>; 2]) -> Result<Option<PathBuf>, String> {
        if let Some(name) = self.options.operands.first() {
            return Ok(Some(crate::path(name)));
        }
        let names: Vec<_> = names
            .iter()
            .flatten()
            .filter_map(|name| strip(name, self.strip))
            .collect();
        if let Some(name) = names.iter().find(|name| !is_safe(name)) {
            return Err(format!("Ignoring potentially dangerous file name {name}"));
        }
        let existing = names.iter().find(|name| Path::new(name).is_file());
        Ok(existing.or(names.last()).map(PathBuf::from))
    }

    fn change(&self, change: &Change) -> Result<bool, String> {
        let mut names = change.names.clone();
        let mut hunks = change.hunks.clone();
        let mut is_reverse = self.options.has('R');
        if is_reverse {
            names.reverse();
            hunks = hunks.iter().map(Hunk::reversed).collect();
        }
        let is_new = names[0].is_none() && names[1].is_some();
        let is_deleted = names[1].is_none() && names[0].is_some();
        let Some(path) = self.find(&names)? else {
            crate::say("can't find file to patch\n");
            return Ok(false);
        };
        let shown = path.to_string_lossy().replace('\\', "/");
        let failed =
            |error: io::Error| format!("Can't change file {shown} : {}", crate::reason(&error));
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let creates = is_new || hunks.first().is_some_and(|hunk| hunk.starts[0] == 0);
                if !creates {
                    crate::say(&format!("can't find file to patch: {shown}\n"));
                    return Ok(false);
                }
                vec![]
            }
            Err(error) => return Err(failed(error)),
        };
        let is_dry = self.options.has('D');
        let what = if is_dry { "checking" } else { "patching" };
        self.say(&match self.options.value('o') {
            Some(output) => format!("{what} file {output} (read from {shown})"),
            None => format!("{what} file {shown}"),
        });
        let mut applied = apply(&data, &hunks, &self.rules);
        if applied.failed.first() == Some(&0) || is_new && !data.is_empty() {
            let reversed: Vec<_> = hunks.iter().map(Hunk::reversed).collect();
            let other = apply(&data, &reversed, &self.rules);
            if other.failed.is_empty() {
                let what = if is_reverse {
                    "Unreversed"
                } else {
                    "Reversed (or previously applied)"
                };
                if self.options.has('t') {
                    self.say(&format!("{what} patch detected!  Assuming -R."));
                    applied = other;
                    is_reverse = !is_reverse;
                } else {
                    let forced = self.options.has('f');
                    let end = if forced {
                        "Applying it anyway."
                    } else {
                        "Skipping patch."
                    };
                    crate::say(&format!("{what} patch detected!  {end}\n"));
                    if !forced {
                        applied.failed = (0..hunks.len()).collect();
                        applied.data.clone_from(&data);
                        applied.messages.clear();
                    }
                }
            }
        }
        let is_whole = applied.failed.is_empty();
        let mut is_skipped = false;
        for message in &applied.messages {
            if !is_whole || !self.options.has('s') {
                crate::say(&format!("{message}\n"));
            }
        }
        if !is_whole {
            let reject = match self.options.value('r') {
                Some(name) => crate::path(name),
                None => PathBuf::from(format!("{shown}.rej")),
            };
            let (count, all) = (applied.failed.len(), hunks.len());
            let plural = if all == 1 { "" } else { "s" };
            is_skipped = applied.data == data && count == all && applied.messages.is_empty();
            let what = if is_skipped { "ignored" } else { "FAILED" };
            let mut text = format!("{count} out of {all} hunk{plural} {what}");
            if !is_dry && reject.as_os_str() != "-" {
                text += &format!(" -- saving rejects to file {}", reject.to_string_lossy());
                let rejected = applied.failed.iter().map(|index| &hunks[*index]);
                fs::write(&reject, rejects(&names, rejected)).map_err(failed)?;
            }
            crate::say(&(text + "\n"));
        }
        if is_dry {
            return Ok(is_whole);
        }
        if let Some(output) = self.options.value('o') {
            let written = match output {
                "-" => crate::output().write_all(&applied.data),
                _ => fs::write(crate::path(output), &applied.data),
            };
            written.map_err(failed)?;
            return Ok(is_whole);
        }
        let is_imperfect = (applied.is_moved || !is_whole) && !self.options.has('M') && !is_skipped;
        if (self.options.has('b') || is_imperfect) && path.exists() {
            let suffix = self.options.value('z').unwrap_or(".orig");
            fs::write(format!("{shown}{suffix}"), &data).map_err(failed)?;
        }
        if applied.data.is_empty() && is_whole && (is_deleted || self.options.has('E')) {
            fs::remove_file(&path).map_err(failed)?;
            // And the folders that are left empty, which are the ones that are deleted.
            let mut folder = path.parent();
            while let Some(empty) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
                if fs::remove_dir(empty).is_err() {
                    break;
                }
                folder = empty.parent();
            }
            return Ok(true);
        }
        let mut target = path.clone();
        if change.is_rename && is_whole && self.options.operands.is_empty() {
            let new = &names[usize::from(is_reverse == self.options.has('R'))];
            let new = new
                .as_ref()
                .and_then(|name| strip(name, self.strip.or(Some(1))));
            if let Some(new) = new.filter(|new| is_safe(new)) {
                target = new.into();
            }
        }
        if let Some(folder) = target
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
        {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        if applied.data != data || !path.exists() || target != path {
            crate::replace(&target, &applied.data).map_err(failed)?;
        }
        if target != path && path.exists() {
            fs::remove_file(&path).map_err(failed)?;
        }
        Ok(is_whole)
    }
}

fn rejects<'a>(names: &[Option<String>; 2], hunks: impl Iterator<Item = &'a Hunk>) -> Vec<u8> {
    let name = |index: usize| names[index].as_deref().unwrap_or("/dev/null");
    let mut all = format!("--- {}\n+++ {}\n", name(0), name(1)).into_bytes();
    for hunk in hunks {
        let [old, new] = hunk.starts;
        let (olds, news) = (hunk.side(Side::New).len(), hunk.side(Side::Old).len());
        all.extend(format!("@@ -{old},{olds} +{new},{news} @@\n").bytes());
        for (side, line) in &hunk.lines {
            all.push(match side {
                Side::Both => b' ',
                Side::Old => b'-',
                Side::New => b'+',
            });
            all.extend_from_slice(line);
            if !line.ends_with(b"\n") {
                all.extend(b"\n\\ No newline at end of file\n");
            }
        }
    }
    all
}
