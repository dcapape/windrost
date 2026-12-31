//! The extended attributes of the files: a few names with a small value each, which only NTFS keeps.
//! And the name of the volumes.

use super::*;

/// One of those that a file has.
#[derive(Clone)]
pub struct Extended {
    /// `FILE_NEED_EA` or nothing.
    flags: u8,
    name: Vec<u8>,
    value: Vec<u8>,
}

/// Before the name: where the next one is, the flags and both lengths.
const HEADER: usize = 8;
/// Whoever does not understand it must not open the file.
const NEEDED: u8 = 0x80;
/// Of all those of a file.
const MOST: usize = 0xFFFF;

fn is_valid_name(name: &[u8]) -> bool {
    const FORBIDDEN: &[u8] = b"\\/:*?\"<>|,+=[];";
    let is_valid = |&c: &u8| c >= b' ' && !FORBIDDEN.contains(&c);
    !name.is_empty() && name.iter().all(is_valid)
}

/// Reads a list, as programs give it or as it is in the disk.
pub fn decode(data: &[u8]) -> Result<Vec<Extended>> {
    const WRONG: Status = Status::EXTENDED_LIST_INCONSISTENT;
    let mut all: Vec<Extended> = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let entry = &data[at..];
        let header = entry.first_chunk::<HEADER>().ok_or(WRONG)?;
        let next = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let (flags, name_length) = (header[4], header[5] as usize);
        let value_length = u16::from_le_bytes([header[6], header[7]]) as usize;
        let value_at = HEADER + name_length + 1;
        let name = entry.get(HEADER..value_at - 1).ok_or(WRONG)?;
        let value = entry.get(value_at..value_at + value_length).ok_or(WRONG)?;
        if !is_valid_name(name) {
            return Err(Status::INVALID_EXTENDED_NAME);
        }
        let name = name.to_ascii_uppercase();
        all.retain(|one| one.name != name);
        all.push(Extended {
            flags: flags & NEEDED,
            name,
            value: value.to_vec(),
        });
        if next == 0 {
            break;
        }
        if next < value_at + value_length || !next.is_multiple_of(4) {
            return Err(WRONG);
        }
        at += next;
    }
    Ok(all)
}

impl Extended {
    /// Adds it after others. In the disk each one says how much it takes, also the last one.
    fn encode(&self, data: &mut Vec<u8>, next: u32) {
        data.extend_from_slice(&next.to_le_bytes());
        data.extend_from_slice(&[self.flags, self.name.len() as u8]);
        data.extend_from_slice(&(self.value.len() as u16).to_le_bytes());
        data.extend_from_slice(&self.name);
        data.push(0);
        data.extend_from_slice(&self.value);
    }

    fn length(&self) -> usize {
        HEADER + self.name.len() + 1 + self.value.len()
    }
}

/// How NTFS keeps them: the list, and a summary with the size that they had in OS/2, how many are
/// needed and the size of the list.
pub fn on_disk(all: &[Extended]) -> (Vec<u8>, [u8; 8]) {
    let mut data = Vec::new();
    for one in all {
        let whole = one.length().next_multiple_of(4);
        let end = data.len() + whole;
        one.encode(&mut data, whole as u32);
        data.resize(end, 0);
    }
    let packed: usize = all.iter().map(|one| one.length() - 4).sum();
    let needed = all.iter().filter(|one| one.flags & NEEDED != 0).count();
    let mut summary = [0; 8];
    summary[..2].copy_from_slice(&(packed as u16).to_le_bytes());
    summary[2..4].copy_from_slice(&(needed as u16).to_le_bytes());
    summary[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
    (data, summary)
}

/// Which ones are asked for.
pub enum Which {
    /// These names, as `FILE_GET_EA_INFORMATION` has them.
    Named(Vec<u8>),
    /// From that one on, counting from one.
    From(u32),
    /// Those that follow the last ones given.
    Next { restart: bool },
}

/// The names that a program asks for.
fn names(data: &[u8]) -> Result<Vec<Vec<u8>>> {
    const WRONG: Status = Status::EXTENDED_LIST_INCONSISTENT;
    const BEFORE: usize = 5;
    let (mut names, mut at) = (Vec::new(), 0);
    loop {
        let entry = data.get(at..).ok_or(WRONG)?;
        let header = entry.first_chunk::<BEFORE>().ok_or(WRONG)?;
        let next = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let name = entry
            .get(BEFORE..BEFORE + header[4] as usize)
            .ok_or(WRONG)?;
        if !is_valid_name(name) {
            return Err(Status::INVALID_EXTENDED_NAME);
        }
        names.push(name.to_ascii_uppercase());
        if next == 0 {
            return Ok(names);
        }
        if next <= BEFORE || !next.is_multiple_of(4) {
            return Err(WRONG);
        }
        at += next;
    }
}

impl OpenFile {
    fn extended(&self) -> Result<Vec<Extended>> {
        if self.outside.is_some() {
            return Err(Status::EXTENDED_NOT_SUPPORTED);
        }
        let data = self.files(|files| {
            let entry = files.entry(self.id)?;
            files.volume.extended(&entry)
        })?;
        decode(&data)
    }

    /// What `FileEaInformation` says: how much they take, or zero.
    pub fn extended_size(&self) -> u32 {
        let all = self.extended().unwrap_or_default();
        let size: usize = all.iter().map(|one| one.length() - 4).sum();
        match size {
            0 => 0,
            size => size as u32 + 4,
        }
    }

    /// As many as fit in `space`, and whether there were more.
    pub fn query_extended(
        &self,
        which: &Which,
        single: bool,
        space: usize,
    ) -> Result<(Vec<u8>, Status)> {
        self.require(file::READ_EXTENDED)?;
        let all = self.extended()?;
        let mut position = self.next_extended.lock();
        let (chosen, first) = match which {
            Which::Named(list) => {
                let find = |name: Vec<u8>| {
                    let found = all.iter().find(|one| one.name == name).cloned();
                    // Those that are not there have no value.
                    found.unwrap_or(Extended {
                        flags: 0,
                        name,
                        value: Vec::new(),
                    })
                };
                (names(list)?.into_iter().map(find).collect(), None)
            }
            _ if all.is_empty() => return Err(Status::NO_EXTENDED_ON_FILE),
            Which::From(index) => {
                let first = (*index as usize).checked_sub(1);
                let first = first.filter(|&at| at < all.len());
                let first = first.ok_or(Status::NONEXISTENT_EXTENDED)?;
                (all[first..].to_vec(), Some(first))
            }
            Which::Next { restart } => {
                let first = if *restart { 0 } else { *position };
                match all.get(first..) {
                    Some(rest) if !rest.is_empty() => (rest.to_vec(), Some(first)),
                    _ => return Err(Status::NO_MORE_EXTENDED),
                }
            }
        };
        let wanted: &[Extended] = if single { &chosen[..1] } else { &chosen };
        let (mut data, mut last, mut count) = (Vec::new(), 0, 0);
        for one in wanted {
            let start = data.len().next_multiple_of(4);
            if start + one.length() > space {
                break;
            }
            if count > 0 {
                let distance = (start - last) as u32;
                data.resize(start, 0);
                data[last..last + 4].copy_from_slice(&distance.to_le_bytes());
            }
            one.encode(&mut data, 0);
            (last, count) = (start, count + 1);
        }
        if count == 0 {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        if let Some(first) = first {
            *position = first + count;
        }
        let status = match count < wanted.len() {
            true => Status::BUFFER_OVERFLOW,
            false => Status::SUCCESS,
        };
        Ok((data, status))
    }

    /// Changes those that are given. Without a value, it takes them away.
    pub fn set_extended(&self, changes: Vec<Extended>) -> Result {
        self.require(file::WRITE_EXTENDED)?;
        let mut all = self.extended()?;
        for change in changes {
            let place = all.iter().position(|one| one.name == change.name);
            match (place, change.value.is_empty()) {
                (Some(at), true) => _ = all.remove(at),
                (Some(at), false) => all[at] = change,
                (None, true) => {}
                (None, false) => all.push(change),
            }
        }
        self.replace_extended(all)
    }

    /// Those of a file that has just been created, or whose contents have just been replaced.
    pub fn replace_extended(&self, all: Vec<Extended>) -> Result {
        if self.outside.is_some() {
            return match all.is_empty() {
                true => Ok(()),
                false => Err(Status::EXTENDED_NOT_SUPPORTED),
            };
        }
        let (data, summary) = on_disk(&all);
        if data.len() > MOST {
            return Err(Status::EXTENDED_TOO_LARGE);
        }
        self.files(|files| {
            let entry = files.entry(self.id)?;
            files.volume.set_extended(&entry, &data, &summary)
        })?;
        *self.next_extended.lock() = 0;
        Ok(())
    }

    /// Gives its volume a name.
    pub fn set_label(&self, label: &str) -> Result {
        self.require(file::WRITE_DATA)?;
        if self.outside.is_some() {
            return Err(Status::INVALID_DEVICE_REQUEST);
        }
        // That of a disk that is always there is of everyone.
        if !self.can_be_removed() {
            security::require(integrity::HIGH)?;
        }
        self.files(|files| files.volume.set_label(label))?;
        if let Some(local) = &self.local {
            *local.label.lock() = self.files(|files| Ok(files.volume.identity()?.1))?;
        }
        Ok(())
    }

    fn can_be_removed(&self) -> bool {
        let local = self.local.as_ref();
        local.is_some_and(|local| local.kind() == DriveMap::REMOVABLE)
    }
}
