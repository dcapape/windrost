//! The contents of a shortcut (`.lnk`), as described by Microsoft in [MS-SHLLINK].

use alloc::vec::Vec;

/// The header: its size and `CLSID_ShellLink`.
const START: [u8; 20] = [
    0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];
const HEADER: usize = 0x4C;

/// Which parts it has.
const HAS_LIST: u32 = 1;
const HAS_PLACE: u32 = 2;
/// Description, path from the shortcut, folder, arguments and icon.
const HAS_TEXT: [u32; 5] = [4, 8, 0x10, 0x20, 0x40];
const IS_WIDE: u32 = 0x80;
const HAS_VARIABLES: u32 = 0x200;
/// All of the above, which are computed when saving.
pub const PARTS: u32 = 0xFF | HAS_VARIABLES;

/// `EnvironmentVariableDataBlock`: its size, its signature and where each text is.
const VARIABLES: u32 = 0xA000_0001;
const VARIABLES_SIZE: usize = 0x314;
const VARIABLES_NARROW: usize = 8;
const VARIABLES_WIDE: usize = 268;
/// What fits in each one, including the null.
const LONGEST: usize = 260;

/// What is recorded about the target when saving.
#[derive(Clone, Copy, Default)]
pub struct Seen {
    pub attributes: u32,
    /// Creation, last access and last change.
    pub times: [u64; 3],
    pub size: u32,
}

#[derive(Clone)]
pub struct Link {
    /// Where it leads, maybe with variables such as `%SystemRoot%`.
    pub path: Vec<u16>,
    /// The other paths it contains, in case that one does not exist. They are only read.
    pub others: Vec<Vec<u16>>,
    pub description: Vec<u16>,
    /// The path from the shortcut's folder. It is only read.
    pub relative: Vec<u16>,
    pub folder: Vec<u16>,
    pub arguments: Vec<u16>,
    pub icon: Vec<u16>,
    pub icon_index: i32,
    pub hot_key: u16,
    pub show: i32,
    /// The Explorer list of something that is not on the disk, just as it came. It is only saved if
    /// there is no path.
    pub list: Vec<u8>,
    /// The flags that do not say which parts there are, such as running as administrator.
    pub options: u32,
    /// The blocks at the end, except the one with the variables.
    pub blocks: Vec<Vec<u8>>,
}

impl Link {
    pub const fn new() -> Self {
        Self {
            path: Vec::new(),
            others: Vec::new(),
            description: Vec::new(),
            relative: Vec::new(),
            folder: Vec::new(),
            arguments: Vec::new(),
            icon: Vec::new(),
            icon_index: 0,
            hot_key: 0,
            show: 1,
            list: Vec::new(),
            options: 0,
            blocks: Vec::new(),
        }
    }

    /// `whole` is the target with its variables already expanded.
    ///
    /// If there is a path, the identifier list is left out, because Windows would not understand
    /// the windrost one, and without it uses the path with variables.
    pub fn write(&self, whole: &[u16], seen: Seen) -> Vec<u8> {
        let is_local = matches!(whole, [_, colon, bar, ..] if [*colon, *bar] == [0x3A, 0x5C]);
        // Even if there are no variables: it is where Windows takes it from if there is no list.
        let has_variables = !self.path.is_empty() && self.path.len() < LONGEST;
        let texts = self.texts();
        let has_list = self.path.is_empty() && !self.list.is_empty();
        let mut flags = self.options & !PARTS | IS_WIDE;
        for (text, flag) in texts.iter().zip(HAS_TEXT) {
            if !text.is_empty() {
                flags |= flag;
            }
        }
        if has_list {
            flags |= HAS_LIST;
        }
        if is_local {
            flags |= HAS_PLACE;
        }
        if has_variables {
            flags |= HAS_VARIABLES;
        }
        let mut file = START.to_vec();
        file.extend(flags.to_le_bytes());
        file.extend(seen.attributes.to_le_bytes());
        file.extend(seen.times.iter().flat_map(|time| time.to_le_bytes()));
        file.extend(seen.size.to_le_bytes());
        file.extend(self.icon_index.to_le_bytes());
        file.extend(self.show.to_le_bytes());
        file.extend(self.hot_key.to_le_bytes());
        file.resize(HEADER, 0);
        if has_list {
            file.extend((self.list.len() as u16).to_le_bytes());
            file.extend(&self.list);
        }
        if is_local {
            file.extend(place(whole));
        }
        for text in texts.into_iter().filter(|text| !text.is_empty()) {
            let text = &text[..text.len().min(u16::MAX as usize)];
            file.extend((text.len() as u16).to_le_bytes());
            file.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        if has_variables {
            let start = file.len();
            file.extend((VARIABLES_SIZE as u32).to_le_bytes());
            file.extend(VARIABLES.to_le_bytes());
            file.extend(narrow(&self.path));
            file.resize(start + VARIABLES_WIDE, 0);
            file.extend(self.path.iter().flat_map(|unit| unit.to_le_bytes()));
            file.resize(start + VARIABLES_SIZE, 0);
        }
        self.blocks.iter().for_each(|block| file.extend(block));
        file.extend([0; 4]);
        file
    }

    fn texts(&self) -> [&Vec<u16>; 5] {
        [
            &self.description,
            &self.relative,
            &self.folder,
            &self.arguments,
            &self.icon,
        ]
    }

    /// `None` if it is not a shortcut or it is truncated.
    pub fn read(file: &[u8]) -> Option<Self> {
        if !file.starts_with(&START) || file.len() < HEADER {
            return None;
        }
        let flags = long(file, 20)?;
        let mut link = Self {
            icon_index: long(file, 56)? as i32,
            show: long(file, 60)? as i32,
            hot_key: short(file, 64)?,
            options: flags & !PARTS,
            ..Self::new()
        };
        let mut rest = &file[HEADER..];
        if flags & HAS_LIST != 0 {
            let size = short(rest, 0)? as usize;
            let (list, after) = rest[2..].split_at_checked(size)?;
            match path_of_list(list) {
                Some(path) => link.others.push(path),
                None => link.list = list.to_vec(),
            }
            rest = after;
        }
        if flags & HAS_PLACE != 0 {
            let (place, after) = rest.split_at_checked(long(rest, 0)? as usize)?;
            link.others.extend(local_path(place));
            rest = after;
        }
        let texts = [
            &mut link.description,
            &mut link.relative,
            &mut link.folder,
            &mut link.arguments,
            &mut link.icon,
        ];
        for (text, flag) in texts.into_iter().zip(HAS_TEXT) {
            if flags & flag == 0 {
                continue;
            }
            let length = short(rest, 0)? as usize;
            let unit = if flags & IS_WIDE != 0 { 2 } else { 1 };
            let (own, after) = rest[2..].split_at_checked(length * unit)?;
            *text = match unit {
                2 => units(own).collect(),
                _ => own.iter().map(|&c| c as u16).collect(),
            };
            rest = after;
        }
        // The blocks come next, each with its size, until one that has none.
        while let Some(size @ 8..) = long(rest, 0).map(|size| size as usize) {
            let Some((block, after)) = rest.split_at_checked(size) else {
                break;
            };
            if long(block, 4) == Some(VARIABLES) && flags & HAS_VARIABLES != 0 {
                let wide = block.get(VARIABLES_WIDE..).unwrap_or(&[]);
                let mut path: Vec<_> = units(wide).take_while(|&unit| unit != 0).collect();
                if path.is_empty() {
                    path = until_null(&block[VARIABLES_NARROW..]);
                }
                if !path.is_empty() {
                    link.path = path;
                }
            } else {
                link.blocks.push(block.to_vec());
            }
            rest = after;
        }
        // The disk path goes before the one from the list.
        link.others.reverse();
        if link.path.is_empty() && !link.others.is_empty() {
            link.path = link.others.remove(0);
        }
        Some(link)
    }
}

/// The path of an Explorer identifier list, from the drive and each name. Its format is not
/// documented: this is what can be seen in the ones it writes.
fn path_of_list(mut list: &[u8]) -> Option<Vec<u16>> {
    const KIND: u8 = 0x70;
    const DRIVE: u8 = 0x20;
    const ENTRY: u8 = 0x30;
    const BACKSLASH: u16 = 0x5C;
    let mut path: Vec<u16> = Vec::new();
    while let Some(size @ 3..) = short(list, 0) {
        let (item, after) = list.split_at_checked(size as usize)?;
        list = after;
        match item[2] & KIND {
            DRIVE => path = until_null(&item[3..]),
            ENTRY if !path.is_empty() => {
                if path.last() != Some(&BACKSLASH) {
                    path.push(BACKSLASH);
                }
                path.extend(name_of_entry(item)?);
            }
            // "This PC" and other folders that are not on the disk.
            _ => {}
        }
    }
    (!path.is_empty()).then_some(path)
}

/// The name of a file or a folder. The full one goes in a block at the end, depending on its
/// version; the one at the front is the short one.
fn name_of_entry(item: &[u8]) -> Option<Vec<u16>> {
    const IS_WIDE_NAME: u8 = 4;
    const NAME: usize = 14;
    const MARK: u32 = 0xBEEF_0004;
    let wide_at = |data: &[u8], at: usize| {
        let name = units(data.get(at..)?).take_while(|&unit| unit != 0);
        Some(name.collect::<Vec<_>>()).filter(|name| !name.is_empty())
    };
    if item[2] & IS_WIDE_NAME != 0 {
        return wide_at(item, NAME);
    }
    let name = until_null(item.get(NAME..)?);
    let block = item.get((NAME + name.len() + 1).next_multiple_of(2)..);
    let whole = block.filter(|block| long(block, 4) == Some(MARK));
    let whole = whole.and_then(|block| {
        let at = match short(block, 2)? {
            ..3 => return None,
            3..7 => 20,
            7 => 38,
            8 => 42,
            _ => 46,
        };
        wide_at(block, at)
    });
    whole.or(Some(name))
}

/// `LinkInfo`: the path on a disk of this computer.
fn place(path: &[u16]) -> Vec<u8> {
    const SIZES: u32 = 0x24;
    const LOCAL: u32 = 1;
    const FIXED: u32 = 3;
    /// The disk: its size, its type, its number and where its name is, which is empty.
    const DRIVE: [u32; 4] = [0x11, FIXED, 0, 0x10];
    let mut narrow = narrow(path);
    narrow.push(0);
    let local = SIZES + DRIVE[0];
    // What follows the path in a shared folder: here, just its null.
    let suffix = local + narrow.len() as u32;
    let wide = suffix + 1;
    let wide_suffix = wide + (path.len() as u32 + 1) * 2;
    let size = wide_suffix + 2;
    let numbers = [
        size,
        SIZES,
        LOCAL,
        SIZES,
        local,
        0,
        suffix,
        wide,
        wide_suffix,
    ];
    let mut place: Vec<u8> = Vec::new();
    place.extend(numbers.iter().chain(&DRIVE).flat_map(|n| n.to_le_bytes()));
    place.push(0);
    place.extend(narrow);
    place.push(0);
    place.extend(path.iter().flat_map(|unit| unit.to_le_bytes()));
    place.extend([0; 4]);
    place
}

fn local_path(place: &[u8]) -> Option<Vec<u16>> {
    const LOCAL: u32 = 1;
    /// With this header size, or a larger one, it also has the texts in Unicode.
    const WITH_WIDE: u32 = 0x24;
    if long(place, 8)? & LOCAL == 0 {
        return None;
    }
    let text = |narrow_at: usize, wide_at: usize| {
        if long(place, 4)? >= WITH_WIDE {
            let wide = place.get(long(place, wide_at)? as usize..)?;
            return Some(units(wide).take_while(|&unit| unit != 0).collect());
        }
        let narrow = place.get(long(place, narrow_at)? as usize..)?;
        Some(until_null(narrow))
    };
    let mut path: Vec<u16> = text(16, 28)?;
    path.extend(text(24, 32).unwrap_or_default());
    Some(path)
}

/// In the Western European alphabet, with "?" in place of what it lacks.
fn narrow(text: &[u16]) -> Vec<u8> {
    let narrow = |&unit: &u16| u8::try_from(unit).unwrap_or(b'?');
    text.iter().map(narrow).collect()
}

fn until_null(text: &[u8]) -> Vec<u16> {
    let text = text.iter().take_while(|&&c| c != 0);
    text.map(|&c| c as u16).collect()
}

fn units(bytes: &[u8]) -> impl Iterator<Item = u16> {
    let units = bytes.as_chunks::<2>().0.iter();
    units.map(|&unit| u16::from_le_bytes(unit))
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u16::from_le_bytes(*bytes))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*bytes))
}
