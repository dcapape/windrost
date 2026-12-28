//! What is in a folder, and how it is shown.

use super::names::{extension, extension_start, join};
use crate::dialog::{ended, lower, units, until_end};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

const DIRECTORY: u32 = 0x10;

pub struct Entry {
    pub name: Vec<u16>,
    pub is_folder: bool,
    pub size: u64,
    pub time: u64,
    /// Its position in `Kinds`.
    pub kind: usize,
}

/// A kind of file: its icon and what it is called.
struct Kind {
    key: Vec<u16>,
    image: i32,
    name: Vec<u16>,
}

/// The kinds that have come up, so as not to ask for each file.
pub struct Kinds {
    known: Vec<Kind>,
    pub images: u64,
}

impl Kinds {
    pub fn new() -> Self {
        const SIDE: i32 = 16;
        const COLORS: u32 = 0x20;
        const MASK: u32 = 1;
        Self {
            known: Vec::new(),
            // SAFETY: no lleva punteros.
            images: unsafe { ImageList_Create(SIDE, SIDE, COLORS | MASK, 8, 8) },
        }
    }

    pub fn image(&self, kind: usize) -> i32 {
        self.known[kind].image
    }

    pub fn name(&self, kind: usize) -> &[u16] {
        &self.known[kind].name
    }

    /// The kind of something on the disk. For a file the extension is enough.
    pub fn of(&mut self, path: &[u16], is_folder: bool) -> usize {
        const SMALL_ICON: u32 = 0x100 | 1;
        const TYPE: u32 = 0x400;
        const PRETEND: u32 = 0x10;
        const NORMAL: u32 = 0x80;
        let is_drive = path.len() <= 3;
        let key = match (is_drive, is_folder) {
            (true, _) => units("\\"),
            (_, true) => units("/"),
            _ => lower(extension(path)),
        };
        if let Some(at) = self.known.iter().position(|kind| kind.key == key) {
            return at;
        }
        let path = ended(path);
        let mut info = FileInfo {
            icon: 0,
            index: 0,
            attributes: 0,
            name: [0; 260],
            kind: [0; 80],
        };
        let attributes = if is_folder { DIRECTORY } else { NORMAL };
        let (size, flags) = (size_of::<FileInfo>() as u32, SMALL_ICON | TYPE | PRETEND);
        // SAFETY: the text ends in a null, and the icon belongs to whoever requests it.
        let image = unsafe {
            SHGetFileInfoW(path.as_ptr(), attributes, &mut info, size, flags);
            let image = ImageList_ReplaceIcon(self.images, -1, info.icon);
            DestroyIcon(info.icon);
            image
        };
        self.known.push(Kind {
            key,
            image,
            name: until_end(&info.kind).to_vec(),
        });
        self.known.len() - 1
    }
}

impl Drop for Kinds {
    fn drop(&mut self) {
        // SAFETY: the list is ours.
        unsafe { ImageList_Destroy(self.images) };
    }
}

pub fn matches(name: &[u16], patterns: &[u16]) -> bool {
    let (name, patterns) = (ended(name), ended(patterns));
    // SAFETY: the texts end in a null.
    unsafe { PathMatchSpecW(name.as_ptr(), patterns.as_ptr()) != 0 }
}

/// The drives there are, such as `C:\`.
pub fn drives() -> Vec<Vec<u16>> {
    // SAFETY: it only reads a number.
    let present = unsafe { GetLogicalDrives() };
    let letters = (0..26u16).filter(|at| present >> at & 1 != 0);
    letters
        .map(|at| [b'A' as u16 + at, 0x3A, 0x5C].to_vec())
        .collect()
}

/// What is shown of a folder, or nothing if it cannot be read. The empty one is the computer, with
/// its drives.
pub fn list(
    folder: &[u16],
    patterns: &[u16],
    shows_hidden: bool,
    kinds: &mut Kinds,
) -> Option<Vec<Entry>> {
    const HIDDEN: u32 = 2;
    if folder.is_empty() {
        let entry = |name: Vec<u16>| Entry {
            kind: kinds.of(&name, true),
            name,
            is_folder: true,
            size: 0,
            time: 0,
        };
        return Some(drives().into_iter().map(entry).collect());
    }
    let search = ended(&join(folder, &units("*")));
    let mut entries = Vec::new();
    // SAFETY: it is a slot for the data, and the text ends in a null.
    unsafe {
        let mut found: Found = core::mem::zeroed();
        let search = FindFirstFileW(search.as_ptr(), &mut found);
        if search == u64::MAX {
            // An empty drive does not even have `.`.
            return super::names::is_folder(folder).then_some(entries);
        }
        loop {
            let name = until_end(&found.name);
            let is_folder = found.attributes & DIRECTORY != 0;
            let is_special = name == [0x2E] || name == [0x2E, 0x2E];
            let is_shown = shows_hidden || found.attributes & HIDDEN == 0;
            if !is_special && is_shown && (is_folder || matches(name, patterns)) {
                let [low, high] = found.times[2];
                entries.push(Entry {
                    kind: kinds.of(&join(folder, name), is_folder),
                    name: name.to_vec(),
                    is_folder,
                    size: (found.size_high as u64) << 32 | found.size_low as u64,
                    time: (high as u64) << 32 | low as u64,
                });
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    Some(entries)
}

pub mod column {
    pub const NAME: i32 = 0;
    pub const TIME: i32 = 1;
    pub const KIND: i32 = 2;
    pub const SIZE: i32 = 3;
}

/// Folders always go first.
pub fn sort(entries: &mut [Entry], kinds: &Kinds, column: i32, descending: bool) {
    let by_name = |a: &[u16], b: &[u16]| {
        let (a, b) = (ended(a), ended(b));
        // SAFETY: the texts end in a null.
        unsafe { StrCmpLogicalW(a.as_ptr(), b.as_ptr()) }.cmp(&0)
    };
    entries.sort_by(|a, b| {
        let order = match column {
            column::TIME => a.time.cmp(&b.time),
            column::SIZE => a.size.cmp(&b.size),
            column::KIND => by_name(kinds.name(a.kind), kinds.name(b.kind)),
            _ => Ordering::Equal,
        };
        let order = order.then_with(|| by_name(&a.name, &b.name));
        let order = if descending { order.reverse() } else { order };
        b.is_folder.cmp(&a.is_folder).then(order)
    });
}

impl Entry {
    /// What is read in a column.
    pub fn text(&self, kinds: &Kinds, column: i32) -> Vec<u16> {
        match column {
            column::NAME => self.name.clone(),
            column::TIME if self.time != 0 => date(self.time),
            column::KIND => kinds.name(self.kind).to_vec(),
            column::SIZE if !self.is_folder => size(self.size),
            _ => Vec::new(),
        }
    }

    /// How far the name without the extension reaches, which is what is selected when changing it.
    pub fn stem(&self) -> usize {
        match extension_start(&self.name) {
            Some(at) if at > 1 && !self.is_folder => at - 1,
            _ => self.name.len(),
        }
    }
}

fn date(time: u64) -> Vec<u16> {
    let (mut local, mut parts) = (0, [0; 8]);
    // SAFETY: the pointers are valid.
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    let [year, month, _, day, hour, minute, ..] = parts;
    units(&alloc::format!(
        "{day:02}/{month:02}/{year} {hour}:{minute:02}"
    ))
}

/// In KB, rounded up and with dots every three digits.
fn size(bytes: u64) -> Vec<u16> {
    let digits = alloc::format!("{}", bytes.div_ceil(1024));
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text.push_str(" KB");
    units(&text)
}
