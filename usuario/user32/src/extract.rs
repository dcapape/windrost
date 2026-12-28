//! Icons of a program without loading it: its resources are read from the file.

use crate::icon::{from_file, from_group};
use crate::text::units;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SetFilePointerEx(file: u64, distance: i64, new: *mut i64, from: u32) -> i32;
}

const ICON: u32 = 3;
const ICON_GROUP: u32 = 14;
/// None of the parts needed should be larger than this.
const LARGEST: usize = 16 << 20;

struct File(u64);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { CloseHandle(self.0) };
    }
}

impl File {
    unsafe fn open(name: *const u16) -> Option<Self> {
        const READ: u32 = 0x8000_0000;
        const SHARE_ALL: u32 = 7;
        const OPEN_EXISTING: u32 = 3;
        let file = unsafe { CreateFileW(name, READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0) };
        (file != u64::MAX).then_some(Self(file))
    }

    fn read(&self, at: usize, size: usize) -> Option<Vec<u8>> {
        if size > LARGEST {
            return None;
        }
        let (mut data, mut read) = (alloc::vec![0; size], 0);
        // SAFETY: the available room is stated.
        let done = unsafe {
            SetFilePointerEx(self.0, at as i64, core::ptr::null_mut(), 0) != 0
                && ReadFile(self.0, data.as_mut_ptr(), size as u32, &mut read, 0) != 0
        };
        (done && read as usize == size).then_some(data)
    }
}

fn half(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

/// The resources of an executable.
struct Resources {
    file: File,
    /// Where they start in the file.
    start: usize,
    /// What must be subtracted from a memory address to get a place in the file. It is always the
    /// same: they are all in one section.
    shift: usize,
}

/// An entry of one of its tables: its number or the place of its name, and where it leads.
type Entry = (u32, usize);

const BELOW: usize = 0x8000_0000;

impl Resources {
    fn open(file: File) -> Option<Self> {
        const SECTION: usize = 40;
        const PLUS: usize = 0x20B;
        let dos = file.read(0, 64)?;
        if !dos.starts_with(b"MZ") {
            return None;
        }
        let header_at = word(&dos, 60)?;
        let header = file.read(header_at, 24 + 136)?;
        if !header.starts_with(b"PE\0\0") {
            return None;
        }
        let directories = if half(&header, 24)? == PLUS { 112 } else { 96 };
        let address = word(&header, 24 + directories + 2 * 8)?;
        let sections_at = header_at + 24 + half(&header, 20)?;
        let sections = file.read(sections_at, half(&header, 6)? * SECTION)?;
        for section in sections.as_chunks::<SECTION>().0 {
            let (base, size, at) = (word(section, 12)?, word(section, 16)?, word(section, 20)?);
            if address != 0 && (base..base + size).contains(&address) {
                return Some(Self {
                    file,
                    start: address - base + at,
                    shift: base.checked_sub(at)?,
                });
            }
        }
        None
    }

    fn table(&self, at: usize) -> Option<Vec<Entry>> {
        let head = self.file.read(self.start + at, 16)?;
        let count = half(&head, 12)? + half(&head, 14)?;
        let entries = self.file.read(self.start + at + 16, count * 8)?;
        let entries = entries.as_chunks::<8>().0.iter();
        entries
            .map(|entry| Some((word(entry, 0)? as u32, word(entry, 4)?)))
            .collect()
    }

    /// The resources of a type.
    fn list(&self, kind: u32) -> Option<Vec<Entry>> {
        let kinds = self.table(0)?;
        let &(_, at) = kinds
            .iter()
            .find(|&&(id, at)| id == kind && at & BELOW != 0)?;
        self.table(at - BELOW)
    }

    /// The data of one, in the first language it has.
    fn data(&self, (_, mut at): Entry) -> Option<Vec<u8>> {
        if at & BELOW != 0 {
            at = self.table(at - BELOW)?.first()?.1;
        }
        let place = self.file.read(self.start + at, 16)?;
        self.file
            .read(word(&place, 0)?.checked_sub(self.shift)?, word(&place, 4)?)
    }
}

/// Extracts icons from a program, a DLL or an `.ico` file, from a given one onwards; if the number
/// is negative, the one that has it as its name, and if it is -1, it only says how many there are.
/// Of the size, only the width is looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PrivateExtractIconsW(
    name: *const u16,
    index: i32,
    width: i32,
    _height: i32,
    icons: *mut u64,
    ids: *mut u32,
    count: u32,
    _flags: u32,
) -> u32 {
    const NOT_FOUND: u32 = u32::MAX;
    if name.is_null() || unsafe { units(name) }.is_empty() {
        return NOT_FOUND;
    }
    let Some(file) = (unsafe { File::open(name) }) else {
        return NOT_FOUND;
    };
    let size = width & 0xFFFF;
    let give = |at: u32, icon: u64, id: u32| {
        // SAFETY: the caller says how many fit.
        unsafe {
            icons.add(at as usize).write(icon);
            if !ids.is_null() {
                ids.add(at as usize).write(id);
            }
        }
    };
    let only_count = icons.is_null() || count == 0;
    if let Some(head) = file.read(0, 6)
        && head[..4] == [0, 0, 1, 0]
    {
        if only_count {
            return 1;
        }
        // Smaller and smaller pieces are requested until the end is found.
        let mut length = LARGEST;
        let data = loop {
            match file.read(0, length) {
                None if length > 1024 => length = length * 3 / 4,
                other => break other.unwrap_or_default(),
            }
        };
        let icon = from_file(&data, size, true);
        give(0, icon, 0);
        return (icon != 0) as u32;
    }
    let Some(resources) = Resources::open(file) else {
        return 0;
    };
    let groups = resources.list(ICON_GROUP).unwrap_or_default();
    if only_count {
        return groups.len() as u32;
    }
    let first = match index {
        0.. => index as usize,
        _ => {
            let id = index.unsigned_abs();
            groups
                .iter()
                .position(|&(other, _)| other == id)
                .unwrap_or(groups.len())
        }
    };
    let images = resources.list(ICON).unwrap_or_default();
    let mut given = 0;
    for &group in groups.iter().skip(first).take(count as usize) {
        let load = |number: u16| {
            let image = images.iter().find(|&&(id, _)| id == number as u32)?;
            resources.data(*image)
        };
        let data = resources.data(group).unwrap_or_default();
        let icon = from_group(&data, size, true, load);
        if icon != 0 {
            give(given, icon, group.0);
            given += 1;
        }
    }
    given
}
