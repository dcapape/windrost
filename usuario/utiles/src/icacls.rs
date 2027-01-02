//! `icacls`: shows and changes the permissions of files. The options and what it writes are those of
//! Windows. What a file inherits is worked out by the kernel each time, so a change in a folder
//! reaches everything inside it at once.

use crate::protection::{
    Descriptor, Entry, NONE_MAPPED, Protected, account, from_text, name_of, open,
};
use crate::protection::{to_text, words};
use comun::access::{self, ALLOW, DENY, FILES, FOLDERS, INHERITED, ONLY_CHILDREN, ONLY_INHERITED};
use comun::nt::{file, integrity};
use ordenes::line::Output;
use ordenes::words::{children, has_wildcards, matches, split};
use ordenes::{Failure, Result, failure, help};
use std::path::{Path, PathBuf};
use std::{fs, io};

/// The rights that are several at once, the largest first.
const SIMPLE: [(&str, u32); 6] = [
    ("F", access::ALL),
    ("M", access::MODIFY),
    ("RX", access::READ | access::EXECUTE),
    ("R", access::READ),
    // Unlike the others, it does not include reading the permissions.
    ("W", access::WRITE & !file::READ_CONTROL),
    ("D", file::DELETE | file::SYNCHRONIZE),
];
/// And those that are only one.
const SINGLE: [(&str, u32); 20] = [
    ("DE", file::DELETE),
    ("Rc", file::READ_CONTROL),
    ("WDAC", file::WRITE_DAC),
    ("WO", file::WRITE_OWNER),
    ("S", file::SYNCHRONIZE),
    ("AS", 0x0100_0000),
    ("MA", 0x0200_0000),
    ("GR", file::GENERIC_READ),
    ("GW", file::GENERIC_WRITE),
    ("GE", file::GENERIC_EXECUTE),
    ("GA", file::GENERIC_ALL),
    ("RD", file::READ_DATA),
    ("WD", file::WRITE_DATA),
    ("AD", file::APPEND_DATA),
    ("REA", 8),
    ("WEA", 0x10),
    ("X", file::EXECUTE),
    ("DC", file::DELETE_CHILD),
    ("RA", file::READ_ATTRIBUTES),
    ("WA", file::WRITE_ATTRIBUTES),
];
const EXTENDS: [(&str, u8); 5] = [
    ("(I)", INHERITED),
    ("(OI)", FILES),
    ("(CI)", FOLDERS),
    ("(NP)", ONLY_CHILDREN),
    ("(IO)", ONLY_INHERITED),
];
const LEVELS: [(&str, &str, u32); 3] = [
    ("L", "Low", integrity::LOW),
    ("M", "Medium", integrity::MEDIUM),
    ("H", "High", integrity::HIGH),
];

// --- Written as text ---

fn show_rights(rights: u32) -> String {
    let mut names = Vec::new();
    let mut left = rights;
    for (name, value) in SIMPLE {
        // Once something has been said, it is not said again with a smaller one.
        if rights & value == value && left & value & !file::SYNCHRONIZE & !file::READ_CONTROL != 0 {
            let covers = left & value & !(file::SYNCHRONIZE | file::READ_CONTROL);
            let whole = value & !(file::SYNCHRONIZE | file::READ_CONTROL);
            if covers == whole || name == "W" && left & (file::WRITE_DATA | file::APPEND_DATA) != 0
            {
                names.push(name);
                left &= !value;
            }
        }
    }
    for (name, value) in SINGLE {
        if left & value != 0 {
            names.push(name);
            left &= !value;
        }
    }
    match names.is_empty() {
        true => "(N)".into(),
        false => format!("({})", names.join(",")),
    }
}

fn show_flags(flags: u8) -> String {
    let named = EXTENDS.iter().filter(|(_, flag)| flags & flag != 0);
    named.map(|(name, _)| *name).collect()
}

fn show_entry(entry: &Entry) -> String {
    let (who, flags) = (name_of(&entry.who), show_flags(entry.flags));
    match entry.kind {
        access::LABEL => {
            let policies = [("NW", 1), ("NR", 2), ("NX", 4)];
            let policies = policies.iter().filter(|(_, bit)| entry.rights & bit != 0);
            let policies: Vec<_> = policies.map(|(name, _)| *name).collect();
            format!("{who}:{flags}({})", policies.join(","))
        }
        // Denying everything is having no access.
        DENY if entry.rights | file::SYNCHRONIZE == access::ALL => format!("{who}:{flags}(N)"),
        DENY => format!("{who}:{flags}(DENY){}", show_rights(entry.rights)),
        _ => format!("{who}:{flags}{}", show_rights(entry.rights)),
    }
}

// --- What is asked for ---

/// `(OI)(CI)` and the like in front of the rights.
fn read_flags(mut text: &str) -> (u8, &str) {
    let mut flags = 0;
    'next: loop {
        for (name, flag) in EXTENDS {
            let head = text.get(..name.len());
            if head.is_some_and(|head| head.eq_ignore_ascii_case(name)) {
                flags |= flag;
                text = &text[name.len()..];
                continue 'next;
            }
        }
        return (flags & !INHERITED, text);
    }
}

fn read_rights(text: &str) -> Option<u32> {
    if let Some(inside) = text.strip_prefix('(') {
        let names = inside.strip_suffix(')')?.split(',');
        return names
            .map(|name| {
                let name = name.trim();
                let mut all = SIMPLE.iter().chain(&SINGLE);
                let found = all.find(|(other, _)| other.eq_ignore_ascii_case(name));
                match name.eq_ignore_ascii_case("N") {
                    true => Some(0),
                    false => found.map(|(_, value)| *value),
                }
            })
            .try_fold(0, |all, value| Some(all | value?));
    }
    // The simple ones can go in a row, without anything in between.
    let mut text = text.to_ascii_uppercase();
    if text == "N" {
        return Some(0);
    }
    let mut rights = 0;
    while !text.is_empty() {
        let (name, value) = SIMPLE.iter().find(|(name, _)| text.starts_with(name))?;
        rights |= value;
        text.drain(..name.len());
    }
    (rights != 0).then_some(rights)
}

/// `who:rights`.
fn read_entry(text: &str, kind: u8) -> std::result::Result<Entry, Failure> {
    let (who, rights) = text.split_once(':').ok_or_else(|| wrong(text))?;
    let who = account(who).ok_or_else(|| unknown(who))?;
    let (flags, rights) = read_flags(rights);
    let rights = read_rights(rights).ok_or_else(|| wrong(text))?;
    Ok(match (kind, rights) {
        // No access is the same as denying everything.
        (DENY, 0) | (ALLOW, 0) => Entry {
            kind: DENY,
            flags,
            rights: access::ALL,
            who,
        },
        // As in Windows, the simple ones also deny waiting for it, and then programs cannot open it
        // for anything: `D` closes it, and `(DE)` only denies deleting it.
        (DENY, rights) => Entry {
            kind,
            flags,
            rights,
            who,
        },
        (_, rights) => Entry {
            kind,
            flags,
            rights: rights | file::SYNCHRONIZE,
            who,
        },
    })
}

fn wrong(argument: &str) -> Failure {
    failure(87, format!("Invalid parameter \"{argument}\""))
}

fn unknown(who: &str) -> Failure {
    failure(
        0,
        format!("{who}: No mapping between account names and security IDs was done."),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Inheritance {
    Enable,
    /// It keeps what it inherited as its own.
    Copy,
    Remove,
}

enum Edit {
    /// If the second one is true, it replaces what that one had.
    Grant(Entry, bool),
    Deny(Entry),
    /// Which kinds.
    Remove(Vec<u8>, &'static [u8]),
}

enum Task {
    Show,
    Save(PathBuf),
    Restore(PathBuf, Vec<(Vec<u8>, Vec<u8>)>),
    Owner(Vec<u8>),
    Find(Vec<u8>),
    Verify,
    Reset,
    Change {
        inheritance: Option<Inheritance>,
        edits: Vec<Edit>,
        level: Option<Entry>,
    },
}

struct Options {
    task: Task,
    below: bool,
    goes_on: bool,
    itself: bool,
    quiet: bool,
}

fn read_level(text: &str) -> Option<Entry> {
    let (flags, name) = read_flags(text);
    let name = name.split(':').next().unwrap_or_default();
    let mut levels = LEVELS.iter();
    let level = levels.find(|(short, long, _)| {
        short.eq_ignore_ascii_case(name) || long.eq_ignore_ascii_case(name)
    })?;
    const NOT_UP: u32 = 1;
    Some(Entry {
        kind: access::LABEL,
        flags,
        rights: NOT_UP,
        who: access::level_sid(level.2).to_vec(),
    })
}

fn read_options(arguments: &[String]) -> std::result::Result<Options, Failure> {
    let (mut below, mut goes_on, mut itself, mut quiet) = (false, false, false, false);
    let (mut inheritance, mut edits, mut level) = (None, Vec::new(), None);
    let (mut other, mut substitutes) = (None, Vec::new());
    let mut left = arguments.iter().map(String::as_str).peekable();
    while let Some(argument) = left.next() {
        let option = argument.to_ascii_lowercase();
        let mut value = || left.next().ok_or_else(|| wrong(argument));
        let who = |name: &str| account(name).ok_or_else(|| unknown(name));
        let mut set = |task| match other.replace(task) {
            None => Ok(()),
            Some(_) => Err(wrong(argument)),
        };
        match option.as_str() {
            "/t" => below = true,
            "/c" => goes_on = true,
            "/l" => itself = true,
            "/q" => quiet = true,
            "/save" => set(Task::Save(value()?.into()))?,
            "/restore" => set(Task::Restore(value()?.into(), Vec::new()))?,
            "/setowner" => set(Task::Owner(who(value()?)?))?,
            "/findsid" => set(Task::Find(who(value()?)?))?,
            "/verify" => set(Task::Verify)?,
            "/reset" => set(Task::Reset)?,
            "/substitute" => {
                substitutes.push((who(value()?)?, who(value()?)?));
                while left.peek().is_some_and(|next| !next.starts_with('/')) {
                    let old = left.next().unwrap_or_default();
                    let new = left.next().ok_or_else(|| wrong(argument))?;
                    substitutes.push((who(old)?, who(new)?));
                }
            }
            "/inheritance:e" => inheritance = Some(Inheritance::Enable),
            "/inheritance:d" => inheritance = Some(Inheritance::Copy),
            "/inheritance:r" => inheritance = Some(Inheritance::Remove),
            "/setintegritylevel" => {
                let text = value()?;
                level = Some(read_level(text).ok_or_else(|| wrong(text))?);
            }
            "/grant" | "/grant:r" | "/deny" | "/remove" | "/remove:g" | "/remove:d" => {
                let mut count = 0;
                while let Some(text) = left.next_if(|next| !next.starts_with('/')) {
                    count += 1;
                    edits.push(match option.as_str() {
                        "/grant" => Edit::Grant(read_entry(text, ALLOW)?, false),
                        "/grant:r" => Edit::Grant(read_entry(text, ALLOW)?, true),
                        "/deny" => Edit::Deny(read_entry(text, DENY)?),
                        "/remove:g" => Edit::Remove(who(text)?, &[ALLOW]),
                        "/remove:d" => Edit::Remove(who(text)?, &[DENY]),
                        _ => Edit::Remove(who(text)?, &[ALLOW, DENY]),
                    });
                }
                if count == 0 {
                    return Err(wrong(argument));
                }
            }
            _ => return Err(wrong(argument)),
        }
    }
    let changes = inheritance.is_some() || !edits.is_empty() || level.is_some();
    let mut task = match (other, changes) {
        (None, false) => Task::Show,
        (None, true) => Task::Change {
            inheritance,
            edits,
            level,
        },
        (Some(task), false) => task,
        (Some(_), true) => return Err(failure(87, "The parameter is incorrect.")),
    };
    if !substitutes.is_empty() {
        match &mut task {
            Task::Restore(_, target) => *target = substitutes,
            _ => return Err(wrong("/substitute")),
        }
    }
    Ok(Options {
        task,
        below,
        goes_on,
        itself,
        quiet,
    })
}

// --- Changing a list ---

fn edit(list: &mut Vec<Entry>, edits: &[Edit], is_folder: bool) {
    let fit = |entry: &Entry| Entry {
        // In a file there is nothing to extend it to.
        flags: if is_folder { entry.flags } else { 0 },
        ..entry.clone()
    };
    for edit in edits {
        match edit {
            Edit::Grant(entry, _) if entry.kind == DENY => deny(list, fit(entry)),
            Edit::Grant(entry, replaces) => {
                let entry = fit(entry);
                let is_its = |other: &Entry| {
                    !other.is_inherited() && other.kind == ALLOW && other.who == entry.who
                };
                if *replaces {
                    list.retain(|other| !is_its(other));
                }
                let same = |other: &&mut Entry| is_its(other) && other.flags == entry.flags;
                match list.iter_mut().find(same) {
                    Some(old) => old.rights |= entry.rights,
                    None => list.push(entry),
                }
            }
            Edit::Deny(entry) => deny(list, fit(entry)),
            Edit::Remove(who, kinds) => {
                list.retain(|e| e.is_inherited() || e.who != *who || !kinds.contains(&e.kind));
            }
        }
    }
    // The order of Windows: its own before what it inherits, and what denies first.
    list.sort_by_key(|entry| {
        (
            entry.is_inherited(),
            !entry.is_inherited() && entry.kind != DENY,
        )
    });
}

fn deny(list: &mut Vec<Entry>, entry: Entry) {
    let is_its = |other: &Entry| {
        !other.is_inherited() && other.who == entry.who && other.flags == entry.flags
    };
    // What is denied stops being given.
    for old in list
        .iter_mut()
        .filter(|old| is_its(old) && old.kind == ALLOW)
    {
        // Without this one it would be of no use, not even after removing what is denied.
        old.rights &= !entry.rights | file::SYNCHRONIZE;
    }
    list.retain(|old| old.kind != ALLOW || old.rights & !file::SYNCHRONIZE != 0);
    match list.iter_mut().find(|old| is_its(old) && old.kind == DENY) {
        Some(old) => old.rights |= entry.rights,
        None => list.push(entry),
    }
}

// --- The files ---

/// What is said of all of them at the end.
#[derive(Default)]
struct Count {
    done: usize,
    failed: usize,
    code: u32,
}

struct Work {
    options: Options,
    output: Output,
    count: Count,
    saved: String,
}

impl Work {
    /// `relative` is its path from where they are saved.
    fn apply(&mut self, path: &Path, relative: &str) -> io::Result<()> {
        let itself = self.options.itself;
        let is_folder = || fs::metadata(path).is_ok_and(|data| data.is_dir());
        let place = path.display();
        match &self.options.task {
            Task::Show => {
                let read = open(path, file::READ_CONTROL, itself)?.protection()?;
                let place = place.to_string();
                let mut lines: Vec<String> = match &read.list {
                    // Without a list everyone can do everything.
                    None => vec!["Everyone:(F)".into()],
                    Some(list) => list.iter().map(show_entry).collect(),
                };
                lines.extend(read.label.iter().map(show_entry));
                for (index, line) in lines.iter().enumerate() {
                    match index {
                        0 => self.output.line(&format!("{place} {line}")),
                        _ => {
                            let margin = " ".repeat(place.chars().count());
                            self.output.line(&format!("{margin} {line}"));
                        }
                    }
                }
                if lines.is_empty() {
                    self.output.line(&place);
                }
                self.output.line("");
                return Ok(());
            }
            Task::Save(_) => {
                let text = to_text(&open(path, file::READ_CONTROL, itself)?)?;
                self.saved += &format!("{relative}\r\n{text}\r\n");
            }
            Task::Find(who) => {
                let read = open(path, file::READ_CONTROL, itself)?.protection()?;
                let mut list = read.list.iter().flatten();
                // What it inherits is found in its folder.
                if list.any(|entry| entry.who == *who && !entry.is_inherited()) {
                    self.output.line(&format!("SID Found: {place}."));
                }
                return Ok(());
            }
            Task::Verify => {
                let read = open(path, file::READ_CONTROL, itself)?.protection()?;
                let order = |e: &Entry| (e.is_inherited(), !e.is_inherited() && e.kind != DENY);
                if !read.list.iter().all(|list| list.is_sorted_by_key(order)) {
                    self.output
                        .line(&format!("{place}: Ace entries not in canonical order."));
                }
                return Ok(());
            }
            Task::Owner(owner) => {
                let new = Descriptor {
                    owner: owner.clone(),
                    ..Descriptor::default()
                };
                open(path, file::WRITE_OWNER, itself)?.protect(&new, access::OWNER_PART)?;
            }
            Task::Reset => {
                let new = Descriptor {
                    list: Some(Vec::new()),
                    ..Descriptor::default()
                };
                let parts = access::LIST_PART | access::UNPROTECT;
                open(path, file::WRITE_DAC, itself)?.protect(&new, parts)?;
            }
            Task::Change {
                inheritance,
                edits,
                level,
            } => {
                let lists = inheritance.is_some() || !edits.is_empty();
                let mut rights = file::READ_CONTROL;
                rights |= if lists { file::WRITE_DAC } else { 0 };
                rights |= if level.is_some() {
                    file::WRITE_OWNER
                } else {
                    0
                };
                let opened = open(path, rights, itself)?;
                if lists {
                    let mut new = opened.protection()?;
                    let list = new.list.get_or_insert_with(Vec::new);
                    match inheritance {
                        Some(Inheritance::Enable) => new.is_protected = false,
                        Some(Inheritance::Copy) => {
                            new.is_protected = true;
                            list.iter_mut().for_each(|entry| entry.flags &= !INHERITED);
                        }
                        Some(Inheritance::Remove) => {
                            new.is_protected = true;
                            list.retain(|entry| !entry.is_inherited());
                        }
                        None => {}
                    }
                    edit(list, edits, is_folder());
                    let how = match new.is_protected {
                        true => access::PROTECT,
                        false => access::UNPROTECT,
                    };
                    opened.protect(&new, access::LIST_PART | how)?;
                }
                if let Some(level) = level {
                    let flags = if is_folder() { level.flags } else { 0 };
                    let new = Descriptor {
                        label: Some(Entry {
                            flags,
                            ..level.clone()
                        }),
                        ..Descriptor::default()
                    };
                    opened.protect(&new, access::LABEL_PART)?;
                }
            }
            Task::Restore(..) => {}
        }
        if !self.options.quiet {
            self.output.line(&format!("processed file: {place}"));
        }
        Ok(())
    }

    /// Whether to go on.
    fn note(&mut self, path: &Path, result: io::Result<()>) -> bool {
        match result {
            Ok(()) => self.count.done += 1,
            Err(error) => {
                self.count.failed += 1;
                self.count.code = error.raw_os_error().unwrap_or(1) as u32;
                let text = format!("{}: {}", path.display(), words(&error));
                self.output.line(&text);
                return self.options.goes_on;
            }
        }
        true
    }

    fn visit(&mut self, path: &Path, relative: &str) -> bool {
        let result = self.apply(path, relative);
        self.note(path, result)
    }

    /// Everything inside a folder whose name fits.
    fn walk(&mut self, folder: &Path, relative: &str, pattern: &str) -> bool {
        let inside = match children(&folder.to_string_lossy()) {
            Ok(inside) => inside,
            Err(error) => return self.note(&folder.join("*"), Err(error)),
        };
        for entry in inside {
            let path = folder.join(entry.file_name());
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = match relative.is_empty() {
                true => name.clone(),
                false => format!("{relative}\\{name}"),
            };
            if matches(pattern, &name) && !self.visit(&path, &relative) {
                return false;
            }
            // Links are not followed: they could go round in circles.
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if self.options.below && is_folder && !self.walk(&path, &relative, pattern) {
                return false;
            }
        }
        true
    }

    fn all(&mut self, target: &str) {
        let trimmed = match target.trim_end_matches('\\') {
            drive if drive.len() == 2 && drive.ends_with(':') => target,
            "" => target,
            trimmed => trimmed,
        };
        let (folder, name) = split(trimmed);
        if has_wildcards(name) {
            let folder = if folder.is_empty() { "." } else { folder };
            let before = self.count.done + self.count.failed;
            // The path is shown as it was given.
            let start = if folder == "." { "" } else { folder };
            self.walk(Path::new(start), "", name);
            if self.count.done + self.count.failed == before {
                let missing = io::Error::from_raw_os_error(2);
                self.note(Path::new(target), Err(missing));
            }
            return;
        }
        let path = Path::new(trimmed);
        if self.visit(path, name)
            && self.options.below
            && fs::metadata(path).is_ok_and(|data| data.is_dir())
        {
            self.walk(path, name, "*");
        }
    }

    fn restore(&mut self, folder: &str, from: &Path, changes: &[(Vec<u8>, Vec<u8>)]) {
        let units = match fs::read(from) {
            Ok(data) => data,
            Err(error) => {
                self.note(from, Err(error));
                return;
            }
        };
        let units = units
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit));
        let text = String::from_utf16_lossy(&units.collect::<Vec<_>>());
        let mut lines = text.trim_start_matches('\u{FEFF}').lines();
        while let (Some(name), Some(rules)) = (lines.next(), lines.next()) {
            let path = Path::new(folder).join(name);
            let result = from_text(rules, |entry| {
                if let Some((_, new)) = changes.iter().find(|(old, _)| *old == entry.who) {
                    entry.who = new.clone();
                }
            });
            let result = result.and_then(|new| {
                let how = match new.is_protected {
                    true => access::PROTECT,
                    false => access::UNPROTECT,
                };
                let opened = open(&path, file::WRITE_DAC, self.options.itself)?;
                opened.protect(&new, access::LIST_PART | how)
            });
            if result.is_ok() && !self.options.quiet {
                self.output
                    .line(&format!("processed file: {}", path.display()));
            }
            if !self.note(&path, result) {
                return;
            }
        }
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let Some((target, rest)) = arguments.split_first() else {
        help::show("icacls");
        return Ok(0);
    };
    let options = match read_options(rest) {
        Ok(options) => options,
        // An unknown account counts as a file that has failed.
        Err(failure) if failure.code == 0 => {
            ordenes::say!("{}", failure.text);
            finish(&Count {
                done: 0,
                failed: 1,
                code: NONE_MAPPED,
            });
        }
        Err(failure) => return Err(failure),
    };
    let mut work = Work {
        options,
        output: Output::new(),
        count: Count::default(),
        saved: String::new(),
    };
    if let Task::Restore(from, changes) = &work.options.task {
        let (from, changes) = (from.clone(), changes.clone());
        work.restore(target, &from, &changes);
    } else {
        work.all(target);
    }
    if let Task::Save(to) = &work.options.task {
        let to = to.clone();
        let data: Vec<u8> = work
            .saved
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        if let Err(error) = fs::write(&to, data) {
            work.note(&to, Err(error));
        }
    }
    let Work { output, count, .. } = work;
    drop(output);
    finish(&count)
}

/// The codes of Windows do not fit in what the other commands return.
fn finish(count: &Count) -> ! {
    ordenes::say!(
        "Successfully processed {} files; Failed processing {} files",
        count.done,
        count.failed
    );
    std::process::exit(count.code as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rights_and_back() {
        let shown = [
            (access::ALL, "(F)"),
            (access::MODIFY, "(M)"),
            (0x12_00A9, "(RX)"),
            (0x12_0089, "(R)"),
            (0x10_0116, "(W)"),
            (0x11_0000, "(D)"),
            (0x12_01BF, "(RX,W)"),
            (0x12_0116, "(W,Rc)"),
            (4, "(AD)"),
            (0x10_0001, "(S,RD)"),
            (0, "(N)"),
        ];
        for (rights, text) in shown {
            assert_eq!(show_rights(rights), text, "{rights:x}");
        }
        assert_eq!(read_rights("F"), Some(access::ALL));
        assert_eq!(read_rights("RXW"), Some(0x12_01BF));
        assert_eq!(read_rights("(RX,W)"), Some(0x12_01BF));
        assert_eq!(read_rights("(rd,wd)"), Some(3));
        assert_eq!(read_rights("Z"), None);
        assert_eq!(read_flags("(OI)(ci)F"), (FILES | FOLDERS, "F"));
    }

    #[test]
    fn grants_and_denies() {
        let entry = |kind, rights| Entry {
            kind,
            flags: 0,
            rights,
            who: access::USERS.to_vec(),
        };
        let inherited = Entry {
            flags: INHERITED,
            ..entry(ALLOW, access::ALL)
        };
        let mut list = vec![inherited.clone()];
        edit(
            &mut list,
            &[Edit::Grant(entry(ALLOW, 0x12_01BF), false)],
            false,
        );
        assert_eq!(list, [entry(ALLOW, 0x12_01BF), inherited.clone()]);
        edit(&mut list, &[Edit::Deny(entry(DENY, 0x116))], false);
        let left = [
            entry(DENY, 0x116),
            entry(ALLOW, 0x12_00A9),
            inherited.clone(),
        ];
        assert_eq!(list, left);
        let users = access::USERS.to_vec();
        edit(&mut list, &[Edit::Remove(users, &[ALLOW, DENY])], false);
        assert_eq!(list, [inherited]);
    }
}
