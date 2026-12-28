//! The property sets of a document: the title, who made it… `IPropertySetStorage` and
//! `IPropertyStorage`, on top of any `IStorage`. Each set is an inner file, written as [MS-OLEPS]
//! says.

use crate::lazy::lazy;
use crate::object::{Object, Table, add_reference, guid, interface, method, query, release};
use crate::storage::now;
use crate::variant::{PropVariantClear, PropVariantCopy};
use crate::{CoTaskMemAlloc, CoTaskMemFree, E_INVALIDARG, S_FALSE, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

pub const SET_STORAGE: u128 = interface(0x13A);
const PROPERTIES: u128 = interface(0x138);
const LIST: u128 = interface(0x139);
const SET_LIST: u128 = interface(0x13B);
const STREAM: u128 = interface(0x0C);
const STORAGE: u128 = interface(0x0B);

const NOT_FOUND: i32 = 0x8003_0002_u32 as i32;
const DENIED: i32 = 0x8003_0005_u32 as i32;
const BAD_POINTER: i32 = 0x8003_0009_u32 as i32;
const BAD_HEADER: i32 = 0x8003_00FB_u32 as i32;
const BAD_NAME: i32 = 0x8003_00FC_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// `ERROR_NOT_SUPPORTED`.
const NOT_SUPPORTED: i32 = 0x8007_0032_u32 as i32;
const BAD_KIND: i32 = 0x8003_0057_u32 as i32;

type Done<T = ()> = Result<T, i32>;
type Guid = [u8; 16];
type Value = [u64; 3];

fn status(result: Done) -> i32 {
    result.err().unwrap_or(S_OK)
}

/// The reserved numbers.
const DICTIONARY: u32 = 0;
const CODE_PAGE: u32 = 1;
const FIRST_USABLE: u32 = 2;
const FIRST_RESERVED: u32 = 0x8000_0000;

const UNICODE: u16 = 1200;
const UTF8: u16 = 65001;

mod kind {
    pub const EMPTY: u16 = 0;
    pub const NULL: u16 = 1;
    pub const I2: u16 = 2;
    pub const BSTR: u16 = 8;
    pub const VARIANT: u16 = 12;
    pub const TEXT: u16 = 30;
    pub const WIDE_TEXT: u16 = 31;
    pub const BLOB: u16 = 65;
    pub const BLOB_OBJECT: u16 = 70;
    pub const CLIPBOARD: u16 = 71;
    pub const CLASS: u16 = 72;
    pub const VECTOR: u16 = 0x1000;
}

/// What one of those that go as is takes up.
fn plain_size(kind: u16) -> Option<usize> {
    Some(match kind {
        kind::EMPTY | kind::NULL => 0,
        16 | 17 => 1,
        2 | 11 | 18 => 2,
        3 | 4 | 10 | 19 | 22 | 23 => 4,
        5..=7 | 20 | 21 | 64 => 8,
        _ => return None,
    })
}

// --- Code pages ---

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetACP() -> u32;
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        from: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        from: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        default: u64,
        used: u64,
    ) -> i32;
}

fn own_page() -> u16 {
    // SAFETY: it has no requirements.
    unsafe { GetACP() as u16 }
}

fn widen(data: &[u8], page: u16) -> Vec<u16> {
    if page == UNICODE {
        let units = data.as_chunks::<2>().0.iter();
        return units.map(|unit| u16::from_le_bytes(*unit)).collect();
    }
    let mut target = alloc::vec![0; data.len()];
    // SAFETY: it is told how much fits, and no letter takes more than its bytes.
    let count = unsafe {
        let (room, start) = (target.len() as i32, target.as_mut_ptr());
        MultiByteToWideChar(
            page as u32,
            0,
            data.as_ptr(),
            data.len() as i32,
            start,
            room,
        )
    };
    target.truncate(count.max(0) as usize);
    target
}

fn narrow(text: &[u16], page: u16) -> Vec<u8> {
    if page == UNICODE {
        return text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    }
    let mut target = alloc::vec![0; text.len() * 4];
    // SAFETY: likewise: four bytes per letter are enough.
    let count = unsafe {
        let (room, start) = (target.len() as i32, target.as_mut_ptr());
        let size = text.len() as i32;
        WideCharToMultiByte(page as u32, 0, text.as_ptr(), size, start, room, 0, 0)
    };
    target.truncate(count.max(0) as usize);
    target
}

fn until_zero<T: Copy + Default + PartialEq>(text: &[T]) -> &[T] {
    let end = text.iter().position(|&unit| unit == T::default());
    &text[..end.unwrap_or(text.len())]
}

// --- Escribir ---

fn long(target: &mut Vec<u8>, value: u32) {
    target.extend_from_slice(&value.to_le_bytes());
}

/// Everything starts at a multiple of four.
fn pad(target: &mut Vec<u8>, start: usize) {
    while !(target.len() - start).is_multiple_of(4) {
        target.push(0);
    }
}

unsafe fn wide_at<'a>(text: *const u16) -> &'a [u16] {
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = (0..)
            .take_while(|&at| !text.is_null() && *text.add(at) != 0)
            .count();
        if text.is_null() {
            &[]
        } else {
            core::slice::from_raw_parts(text, length)
        }
    }
}

unsafe fn narrow_at<'a>(text: *const u8) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    unsafe {
        match text.is_null() {
            true => &[],
            false => core::ffi::CStr::from_ptr(text.cast()).to_bytes(),
        }
    }
}

/// A text in the set's code page, with its size in front and its null behind.
fn put_text(target: &mut Vec<u8>, text: &[u16], page: u16) {
    let zero = if page == UNICODE { 2 } else { 1 };
    let mut data = narrow(text, page);
    data.resize(data.len() + zero, 0);
    long(target, data.len() as u32);
    target.extend(data);
}

/// The content of a value, whose eighth byte `value` points to.
unsafe fn put_content(target: &mut Vec<u8>, kind: u16, value: *const u8, page: u16) -> Done {
    let start = target.len();
    // SAFETY: the caller guarantees it.
    unsafe {
        let pointer = value.cast::<*const u8>().read_unaligned();
        let bytes = |data: *const u8, size: u32| match data.is_null() {
            true => &[][..],
            false => core::slice::from_raw_parts(data, size as usize),
        };
        match kind {
            kind::TEXT => {
                let text = widen(narrow_at(pointer), own_page());
                put_text(target, &text, page);
            }
            kind::BSTR => put_text(target, wide_at(pointer.cast()), page),
            kind::WIDE_TEXT => {
                let text = wide_at(pointer.cast());
                long(target, text.len() as u32 + 1);
                target.extend(text.iter().chain(&[0]).flat_map(|unit| unit.to_le_bytes()));
            }
            kind::BLOB | kind::BLOB_OBJECT => {
                let size = value.cast::<u32>().read();
                long(target, size);
                target.extend_from_slice(bytes(value.add(8).cast::<*const u8>().read(), size));
            }
            kind::CLIPBOARD if pointer.is_null() => return Err(BAD_KIND),
            // How much it measures counting the format, the format and the data.
            kind::CLIPBOARD => {
                let size = pointer.cast::<u32>().read();
                long(target, size);
                target.extend_from_slice(bytes(pointer.add(4), 4));
                let data = pointer.add(8).cast::<*const u8>().read();
                target.extend_from_slice(bytes(data, size.saturating_sub(4)));
            }
            kind::CLASS if pointer.is_null() => return Err(BAD_KIND),
            kind::CLASS => target.extend_from_slice(bytes(pointer, 16)),
            _ => {
                let size = plain_size(kind).ok_or(NOT_SUPPORTED)?;
                target.extend_from_slice(bytes(value, size as u32));
            }
        }
    }
    pad(target, start);
    Ok(())
}

/// A whole value: its type, and the content.
unsafe fn put_value(target: &mut Vec<u8>, value: *const u8, page: u16) -> Done {
    // SAFETY: the caller guarantees it.
    unsafe {
        let kind = value.cast::<u16>().read();
        long(target, kind as u32);
        let content = value.add(8);
        if kind & kind::VECTOR == 0 {
            return put_content(target, kind, content, page);
        }
        let simple = kind & !kind::VECTOR;
        let count = content.cast::<u32>().read() as usize;
        let list = content.add(8).cast::<*const u8>().read();
        long(target, count as u32);
        let start = target.len();
        for at in 0..count {
            match (simple, plain_size(simple)) {
                (kind::VARIANT, _) => put_value(target, list.add(at * 24), page)?,
                (kind::CLASS, _) => {
                    target.extend_from_slice(core::slice::from_raw_parts(list.add(at * 16), 16));
                }
                // In a list they go inside, and not by address.
                (kind::CLIPBOARD, _) => {
                    let place = list.add(at * 16);
                    put_content(target, simple, (&raw const place).cast(), page)?;
                }
                (_, Some(size)) => {
                    let data = core::slice::from_raw_parts(list.add(at * size), size);
                    target.extend_from_slice(data);
                }
                _ => put_content(target, simple, list.add(at * 8), page)?,
            }
        }
        pad(target, start);
    }
    Ok(())
}

// --- Leer ---

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    page: u16,
}

fn new_block(data: &[u8]) -> Done<*mut u8> {
    let block = CoTaskMemAlloc(data.len().max(1));
    if block.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    // SAFETY: the block is of that size.
    unsafe { block.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    Ok(block)
}

fn wide_block(text: &[u16]) -> Done<*mut u8> {
    let units = text.iter().chain(&[0]);
    new_block(
        &units
            .flat_map(|unit| unit.to_ne_bytes())
            .collect::<Vec<u8>>(),
    )
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Done<&'a [u8]> {
        let end = self.at.checked_add(size).ok_or(BAD_HEADER)?;
        let taken = self.data.get(self.at..end).ok_or(BAD_HEADER)?;
        self.at = end;
        Ok(taken)
    }

    fn long(&mut self) -> Done<u32> {
        self.take(4)
            .map(|data| u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    }

    fn align(&mut self, start: usize) {
        self.at = start + (self.at - start).next_multiple_of(4);
    }

    fn text(&mut self) -> Done<Vec<u16>> {
        let size = self.long()? as usize;
        let text = widen(self.take(size)?, self.page);
        Ok(until_zero(&text).to_vec())
    }

    /// The content of a single one, in the last two numbers of a value.
    fn content(&mut self, kind: u16) -> Done<[u64; 2]> {
        lazy! { c"oleaut32.dll":
            fn SysAllocStringLen(text: *const u16, length: u32) -> u64;
        }
        let start = self.at;
        let found = match kind {
            kind::TEXT => {
                let text = narrow(&self.text()?, own_page());
                [new_block(&[&text[..], &[0]].concat())? as u64, 0]
            }
            kind::BSTR => {
                let text = self.text()?;
                // SAFETY: it is told how much it measures.
                [
                    unsafe { SysAllocStringLen(text.as_ptr(), text.len() as u32) },
                    0,
                ]
            }
            kind::WIDE_TEXT => {
                let size = self.long()? as usize * 2;
                let text = widen(self.take(size)?, UNICODE);
                [wide_block(until_zero(&text))? as u64, 0]
            }
            kind::BLOB | kind::BLOB_OBJECT => {
                let size = self.long()?;
                let data = self.take(size as usize)?;
                [size as u64, new_block(data)? as u64]
            }
            kind::CLIPBOARD => {
                let [first, second] = self.clipboard()?;
                let whole = [first.to_ne_bytes(), second.to_ne_bytes()].concat();
                [new_block(&whole)? as u64, 0]
            }
            kind::CLASS => [new_block(self.take(16)?)? as u64, 0],
            _ => {
                let data = self.take(plain_size(kind).ok_or(NOT_SUPPORTED)?)?;
                let mut value = [0; 8];
                value[..data.len()].copy_from_slice(data);
                [u64::from_ne_bytes(value), 0]
            }
        };
        self.align(start);
        Ok(found)
    }

    /// `CLIPDATA`: the size and the format, and where the data are.
    fn clipboard(&mut self) -> Done<[u64; 2]> {
        let size = self.long()?;
        let format = self.long()? as u64;
        let data = self.take(size.checked_sub(4).ok_or(BAD_HEADER)? as usize)?;
        Ok([size as u64 | format << 32, new_block(data)? as u64])
    }

    fn value(&mut self) -> Done<Value> {
        let kind = self.long()? as u16;
        if kind & kind::VECTOR == 0 {
            let [first, second] = self.content(kind)?;
            return Ok([kind as u64, first, second]);
        }
        let simple = kind & !kind::VECTOR;
        let count = self.long()? as usize;
        // Each element takes at least one byte: that way no excess is allocated.
        if count > self.data.len() - self.at {
            return Err(BAD_HEADER);
        }
        let start = self.at;
        let mut list: Vec<u8> = Vec::new();
        for _ in 0..count {
            let add = |list: &mut Vec<u8>, parts: &[u64]| {
                list.extend(parts.iter().flat_map(|part| part.to_ne_bytes()));
            };
            match (simple, plain_size(simple)) {
                (kind::VARIANT, _) => add(&mut list, &self.value()?),
                (kind::CLASS, _) => list.extend_from_slice(self.take(16)?),
                (kind::CLIPBOARD, _) => {
                    let own = self.at;
                    add(&mut list, &self.clipboard()?);
                    self.align(own);
                }
                (_, Some(size)) => list.extend_from_slice(self.take(size)?),
                (kind::BLOB | kind::BLOB_OBJECT, _) => return Err(NOT_SUPPORTED),
                _ => add(&mut list, &self.content(simple)?[..1]),
            }
        }
        self.align(start);
        Ok([kind as u64, count as u64, new_block(&list)? as u64])
    }
}

// --- A set ---

struct Property {
    number: u32,
    value: Value,
}

impl Drop for Property {
    fn drop(&mut self) {
        // SAFETY: the value is its own.
        unsafe { PropVariantClear((&raw mut self.value).cast()) };
    }
}

#[derive(Default)]
struct Set {
    properties: Vec<Property>,
    names: Vec<(u32, Vec<u16>)>,
    page: u16,
}

impl Set {
    fn read(data: &[u8]) -> Done<Self> {
        let mut head = Reader {
            data,
            at: 4,
            page: UNICODE,
        };
        let count = head.long()?;
        let mut places = Vec::new();
        for _ in 0..count {
            places.push((head.long()?, head.long()? as usize));
        }
        let at = |at: usize, page: u16| Reader { data, at, page };
        let mut own = Self {
            page: own_page(),
            ..Self::default()
        };
        // First of all, which code page the texts are in.
        if let Some(place) = places.iter().find(|place| place.0 == CODE_PAGE) {
            own.page = at(place.1, 0).value()?[1] as u16;
        }
        for (number, place) in places {
            let mut reader = at(place, own.page);
            match number {
                CODE_PAGE => {}
                DICTIONARY => {
                    for _ in 0..reader.long()? {
                        let (number, start) = (reader.long()?, reader.at + 4);
                        let mut size = reader.long()? as usize;
                        if own.page == UNICODE {
                            size *= 2;
                        }
                        let name = widen(reader.take(size)?, own.page);
                        if own.page == UNICODE {
                            reader.align(start);
                        }
                        own.names.push((number, until_zero(&name).to_vec()));
                    }
                }
                _ => match reader.value() {
                    Ok(value) => own.properties.push(Property { number, value }),
                    // One that is not understood does not spoil the others.
                    Err(NOT_SUPPORTED) => {}
                    Err(error) => return Err(error),
                },
            }
        }
        Ok(own)
    }

    fn write(&self) -> Done<Vec<u8>> {
        let mut parts: Vec<(u32, Vec<u8>)> = Vec::new();
        if !self.names.is_empty() {
            let mut data = Vec::new();
            long(&mut data, self.names.len() as u32);
            for (number, name) in &self.names {
                long(&mut data, *number);
                let start = data.len();
                let mut text = narrow(name, self.page);
                if self.page == UNICODE {
                    long(&mut data, name.len() as u32 + 1);
                    text.extend([0; 2]);
                    data.extend(text);
                    pad(&mut data, start);
                } else {
                    long(&mut data, text.len() as u32 + 1);
                    data.extend(text);
                    data.push(0);
                }
            }
            pad(&mut data, 0);
            parts.push((DICTIONARY, data));
        }
        let mut page = Vec::new();
        long(&mut page, kind::I2 as u32);
        long(&mut page, self.page as u32);
        parts.push((CODE_PAGE, page));
        for property in &self.properties {
            let mut data = Vec::new();
            // SAFETY: it is a value of our own.
            unsafe { put_value(&mut data, (&raw const property.value).cast(), self.page) }?;
            parts.push((property.number, data));
        }
        let head = 8 + parts.len() * 8;
        let size = head + parts.iter().map(|part| part.1.len()).sum::<usize>();
        let mut whole = Vec::with_capacity(size);
        long(&mut whole, size as u32);
        long(&mut whole, parts.len() as u32);
        let mut place = head;
        for (number, data) in &parts {
            long(&mut whole, *number);
            long(&mut whole, place as u32);
            place += data.len();
        }
        whole.extend(parts.into_iter().flat_map(|part| part.1));
        Ok(whole)
    }

    fn number_of(&self, name: &[u16]) -> Option<u32> {
        let same = |own: &[u16]| crate::compound::same(own, name);
        self.names
            .iter()
            .find(|(_, own)| same(own))
            .map(|own| own.0)
    }

    fn get(&self, number: u32) -> Option<&Property> {
        self.properties.iter().find(|own| own.number == number)
    }
}

/// The whole file: it may hold two sets, and the other one is stored as it is.
struct File {
    class: Guid,
    sections: Vec<(Guid, Vec<u8>)>,
}

impl File {
    fn read(data: &[u8]) -> Done<Self> {
        let mut reader = Reader {
            data,
            at: 0,
            page: 0,
        };
        if reader.long()? & 0xFFFF != 0xFFFE {
            return Err(BAD_HEADER);
        }
        reader.long()?;
        let id = |data: &[u8]| Guid::try_from(data).map_err(|_| BAD_HEADER);
        let class = id(reader.take(16)?)?;
        let mut sections = Vec::new();
        for _ in 0..reader.long()?.min(2) {
            let set = id(reader.take(16)?)?;
            let start = reader.long()? as usize;
            let mut inside = Reader {
                data,
                at: start,
                page: 0,
            };
            let size = inside.long()? as usize;
            let end = start.checked_add(size).ok_or(BAD_HEADER)?.min(data.len());
            sections.push((set, data[start..end].to_vec()));
        }
        Ok(Self { class, sections })
    }

    fn write(&self) -> Vec<u8> {
        /// Windows 10, with "it is Windows" in the high part.
        const SYSTEM: u32 = 0x0002_000A;
        let mut whole = Vec::new();
        long(&mut whole, 0xFFFE);
        long(&mut whole, SYSTEM);
        whole.extend_from_slice(&self.class);
        long(&mut whole, self.sections.len() as u32);
        let mut place = whole.len() + self.sections.len() * 20;
        for (set, data) in &self.sections {
            whole.extend_from_slice(set);
            long(&mut whole, place as u32);
            place += data.len().next_multiple_of(4);
        }
        for (_, data) in &self.sections {
            whole.extend_from_slice(data);
            pad(&mut whole, 0);
        }
        whole
    }
}

// --- The names of the files ---

const fn set_id(number: u128) -> Guid {
    let bytes = number.to_be_bytes();
    let mut id = [0; 16];
    let order = [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15];
    let mut at = 0;
    while at < 16 {
        id[at] = bytes[order[at]];
        at += 1;
    }
    id
}

const SUMMARY: Guid = set_id(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9);
const DOCUMENT: Guid = set_id(0xD5CDD502_2E9C_101B_9397_08002B2CF9AE);
/// It goes behind the previous one, in its file.
const OWN_PROPERTIES: Guid = set_id(0xD5CDD505_2E9C_101B_9397_08002B2CF9AE);

const NAMED: [(Guid, &str); 5] = [
    (SUMMARY, "SummaryInformation"),
    (DOCUMENT, "DocumentSummaryInformation"),
    (OWN_PROPERTIES, "DocumentSummaryInformation"),
    (set_id(0x56616F00_C154_11CE_8553_00AA00A1F95B), "GlobalInfo"),
    (
        set_id(0x56616400_C154_11CE_8553_00AA00A1F95B),
        "ImageContents",
    ),
];

const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz012345";
const MARK: u16 = 5;

/// A known one has its name. The others, the bits of the identifier five at a time, with an
/// uppercase letter when they start a byte.
fn name_of(set: &Guid) -> Vec<u16> {
    if let Some((_, name)) = NAMED.iter().find(|known| known.0 == *set) {
        return core::iter::once(MARK).chain(name.encode_utf16()).collect();
    }
    let bits = u128::from_le_bytes(*set);
    let letters = (0..128).step_by(5).map(|at| {
        let letter = LETTERS[(bits >> at & 31) as usize];
        let is_start = at % 8 == 0;
        (if is_start {
            letter.to_ascii_uppercase()
        } else {
            letter
        }) as u16
    });
    core::iter::once(MARK).chain(letters).collect()
}

fn id_of(name: &[u16]) -> Option<Guid> {
    let name = String::from_utf16(name.strip_prefix(&[MARK])?).ok()?;
    if let Some((id, _)) = NAMED
        .iter()
        .find(|known| known.1.eq_ignore_ascii_case(&name))
    {
        return Some(*id);
    }
    if name.len() != 26 {
        return None;
    }
    let mut bits = 0u128;
    for (at, letter) in name.bytes().enumerate() {
        let letter = letter.to_ascii_lowercase();
        let value = LETTERS.iter().position(|&own| own == letter)? as u128;
        // Only three fit in the last one.
        if at == 25 && value > 7 {
            return None;
        }
        bits |= value << (at * 5);
    }
    Some(bits.to_le_bytes())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FmtIdToPropStgName(set: *const Guid, target: *mut u16) -> i32 {
    if set.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it: thirty-two fit.
    unsafe {
        let name = name_of(&*set);
        target.copy_from_nonoverlapping(name.as_ptr(), name.len());
        target.add(name.len()).write(0);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropStgNameToFmtId(name: *const u16, target: *mut Guid) -> i32 {
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        let found = id_of(wide_at(name));
        *target = found.unwrap_or_default();
        if found.is_some() { S_OK } else { BAD_NAME }
    }
}

// --- `IPropertyStorage` ---

/// How it was made (`PROPSETFLAG_*`).
const NON_SIMPLE: u32 = 1;
const ANSI: u32 = 2;
const UNBUFFERED: u32 = 4;

struct Inside {
    set: Set,
    class: Guid,
    other: Option<(Guid, Vec<u8>)>,
    is_changed: bool,
    times: [u64; 3],
}

struct Properties {
    id: Guid,
    flags: u32,
    can_write: bool,
    /// Where it is stored.
    stream: u64,
    inside: Lock<Inside>,
}

type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
type SetSize = unsafe extern "system" fn(u64, u64) -> i32;
type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// Everything there is in an `IStream`.
unsafe fn read_stream(stream: u64) -> Done<Vec<u8>> {
    let mut all = Vec::new();
    // SAFETY: the caller guarantees it.
    unsafe {
        method::<Seek>(stream, 5)(stream, 0, 0, ptr::null_mut());
        let mut block = alloc::vec![0u8; 0x1000];
        loop {
            let mut done = 0;
            let size = block.len() as u32;
            let status = method::<Read>(stream, 3)(stream, block.as_mut_ptr(), size, &mut done);
            if status < 0 {
                return Err(status);
            }
            if done == 0 {
                return Ok(all);
            }
            all.extend_from_slice(&block[..done as usize]);
        }
    }
}

impl Properties {
    fn save(&self, inside: &mut Inside) -> Done {
        if !inside.is_changed {
            return Ok(());
        }
        let own = (self.id, inside.set.write()?);
        let mut sections = alloc::vec![own];
        if let Some(other) = &inside.other {
            sections.push(other.clone());
        }
        // The one for custom properties always goes second.
        sections.sort_by_key(|section| section.0 == OWN_PROPERTIES);
        let file = File {
            class: inside.class,
            sections,
        };
        let data = file.write();
        let mut done = 0;
        // SAFETY: the stream is its own.
        unsafe {
            let stream = self.stream;
            method::<Seek>(stream, 5)(stream, 0, 0, ptr::null_mut());
            let size = data.len() as u32;
            let status = method::<Write>(stream, 4)(stream, data.as_ptr(), size, &mut done);
            if status < 0 {
                return Err(status);
            }
            method::<SetSize>(stream, 6)(stream, data.len() as u64);
        }
        inside.is_changed = false;
        Ok(())
    }

    fn change(&self, work: impl FnOnce(&mut Inside) -> Done) -> i32 {
        if !self.can_write {
            return DENIED;
        }
        let mut inside = self.inside.lock();
        let result = work(&mut inside);
        inside.is_changed = true;
        inside.times[2] = now();
        let saved = match self.flags & UNBUFFERED {
            0 => Ok(()),
            _ => self.save(&mut inside),
        };
        status(result.and(saved))
    }
}

impl Drop for Properties {
    fn drop(&mut self) {
        _ = self.save(&mut self.inside.lock());
        // SAFETY: it is its own.
        unsafe { release(self.stream) };
    }
}

type Own = Object<Properties>;

static TABLE: Table<15> = Table([
    own_query as *const (),
    Own::add_reference as *const (),
    Own::release as *const (),
    read_multiple as *const (),
    write_multiple as *const (),
    delete_multiple as *const (),
    read_names as *const (),
    write_names as *const (),
    delete_names as *const (),
    commit as *const (),
    revert as *const (),
    enumerate as *const (),
    set_times as *const (),
    set_class as *const (),
    stat as *const (),
]);

/// `PROPSPEC`: a number or a name.
#[repr(C)]
#[derive(Clone, Copy)]
struct Asked {
    kind: u32,
    which: u64,
}

impl Asked {
    unsafe fn name<'a>(self) -> Option<&'a [u16]> {
        // SAFETY: the caller guarantees it.
        (self.kind == 0).then(|| unsafe { wide_at(self.which as *const u16) })
    }

    unsafe fn number(self, set: &Set) -> Option<u32> {
        match unsafe { self.name() } {
            Some(name) => set.number_of(name),
            None => Some(self.which as u32),
        }
    }
}

unsafe fn list<'a, T>(start: *const T, count: u32) -> &'a [T] {
    match count {
        0 => &[],
        // SAFETY: the caller guarantees it.
        count => unsafe { core::slice::from_raw_parts(start, count as usize) },
    }
}

unsafe extern "system" fn own_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[PROPERTIES]) }
}

unsafe extern "system" fn read_multiple(
    this: u64,
    count: u32,
    asked: *const Asked,
    target: *mut Value,
) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe {
        let inside = Own::at(this).data.inside.lock();
        let set = &inside.set;
        let mut found = 0;
        for (at, asked) in list(asked, count).iter().enumerate() {
            let target = target.add(at);
            target.write([0; 3]);
            let number = asked.number(set);
            if number == Some(CODE_PAGE) {
                target.write([kind::I2 as u64, set.page as u64, 0]);
                found += 1;
            } else if let Some(own) = number.and_then(|number| set.get(number)) {
                let status = PropVariantCopy(target.cast(), (&raw const own.value).cast());
                if status != S_OK {
                    return status;
                }
                found += 1;
            }
        }
        if found == 0 { S_FALSE } else { S_OK }
    }
}

unsafe extern "system" fn write_multiple(
    this: u64,
    count: u32,
    asked: *const Asked,
    values: *const Value,
    first: u32,
) -> i32 {
    unsafe {
        let (asked, values) = (list(asked, count), list(values, count));
        // Before touching anything, check that all of them can be stored.
        for value in values {
            if let Err(error) = put_value(&mut Vec::new(), (&raw const *value).cast(), UNICODE) {
                return error;
            }
        }
        let mut gone = Vec::new();
        let status = Own::at(this).data.change(|inside| {
            let set = &mut inside.set;
            for (asked, value) in asked.iter().zip(values) {
                let number = match asked.number(set) {
                    Some(CODE_PAGE) if set.properties.is_empty() => {
                        set.page = value[1] as u16;
                        continue;
                    }
                    Some(DICTIONARY | CODE_PAGE) => return Err(E_INVALIDARG),
                    Some(number) => number,
                    // One with a name and no number: the first free one.
                    None => {
                        let is_free = |number: &u32| {
                            set.get(*number).is_none()
                                && !set.names.iter().any(|name| name.0 == *number)
                        };
                        let mut all = first.max(FIRST_USABLE)..FIRST_RESERVED;
                        let number = all.find(is_free).ok_or(E_INVALIDARG)?;
                        let name = asked.name().unwrap_or_default().to_vec();
                        set.names.push((number, name));
                        number
                    }
                };
                let mut copy = [0; 3];
                match PropVariantCopy((&raw mut copy).cast(), (&raw const *value).cast()) {
                    S_OK => {}
                    error => return Err(error),
                }
                let new = Property {
                    number,
                    value: copy,
                };
                match set.properties.iter_mut().find(|own| own.number == number) {
                    Some(old) => gone.push(core::mem::replace(old, new)),
                    None => set.properties.push(new),
                }
            }
            Ok(())
        });
        // Releasing them may call the program: once without the lock.
        drop(gone);
        status
    }
}

unsafe extern "system" fn delete_multiple(this: u64, count: u32, asked: *const Asked) -> i32 {
    let mut gone = Vec::new();
    unsafe {
        Own::at(this).data.change(|inside| {
            let set = &mut inside.set;
            for asked in list(asked, count) {
                let Some(number) = asked.number(set) else {
                    continue;
                };
                if let Some(at) = set.properties.iter().position(|own| own.number == number) {
                    gone.push(set.properties.remove(at));
                }
                set.names.retain(|name| name.0 != number);
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn read_names(
    this: u64,
    count: u32,
    numbers: *const u32,
    target: *mut *mut u8,
) -> i32 {
    unsafe {
        let inside = Own::at(this).data.inside.lock();
        let mut found = 0;
        for (at, number) in list(numbers, count).iter().enumerate() {
            let name = inside.set.names.iter().find(|name| name.0 == *number);
            let copy = name.and_then(|name| wide_block(&name.1).ok());
            found += copy.is_some() as u32;
            target.add(at).write(copy.unwrap_or(ptr::null_mut()));
        }
        if found == 0 && count > 0 {
            S_FALSE
        } else {
            S_OK
        }
    }
}

unsafe extern "system" fn write_names(
    this: u64,
    count: u32,
    numbers: *const u32,
    names: *const *const u16,
) -> i32 {
    unsafe {
        Own::at(this).data.change(|inside| {
            let own = &mut inside.set.names;
            for (&number, &name) in list(numbers, count).iter().zip(list(names, count)) {
                own.retain(|name| name.0 != number);
                own.push((number, wide_at(name).to_vec()));
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn delete_names(this: u64, count: u32, numbers: *const u32) -> i32 {
    unsafe {
        Own::at(this).data.change(|inside| {
            let numbers = list(numbers, count);
            inside.set.names.retain(|name| !numbers.contains(&name.0));
            Ok(())
        })
    }
}

unsafe extern "system" fn commit(this: u64, _flags: u32) -> i32 {
    unsafe {
        let own = &Own::at(this).data;
        let mut inside = own.inside.lock();
        status(own.save(&mut inside))
    }
}

/// Goes back to what is saved.
unsafe extern "system" fn revert(this: u64) -> i32 {
    unsafe {
        let own = &Own::at(this).data;
        match read_stream(own.stream).and_then(|data| open_file(&data, &own.id)) {
            Ok(inside) => {
                let old = core::mem::replace(&mut *own.inside.lock(), inside);
                drop(old);
                S_OK
            }
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn set_times(
    this: u64,
    created: *const u64,
    used: *const u64,
    changed: *const u64,
) -> i32 {
    unsafe {
        let mut inside = Own::at(this).data.inside.lock();
        for (time, own) in [created, used, changed].into_iter().zip(&mut inside.times) {
            if !time.is_null() {
                *own = time.read_unaligned();
            }
        }
    }
    S_OK
}

unsafe extern "system" fn set_class(this: u64, class: *const Guid) -> i32 {
    unsafe {
        Own::at(this).data.change(|inside| {
            inside.class = class.read();
            Ok(())
        })
    }
}

/// `STATPROPSETSTG`.
#[repr(C)]
#[derive(Clone, Copy)]
struct SetState {
    id: Guid,
    class: Guid,
    flags: u32,
    /// Changed, created and used, which are aligned to four.
    times: [[u32; 2]; 3],
    system: u32,
}

fn halves(time: u64) -> [u32; 2] {
    [time as u32, (time >> 32) as u32]
}

unsafe extern "system" fn stat(this: u64, target: *mut SetState) -> i32 {
    if target.is_null() {
        return BAD_POINTER;
    }
    unsafe {
        let own = &Own::at(this).data;
        let inside = own.inside.lock();
        let [created, used, changed] = inside.times;
        *target = SetState {
            id: own.id,
            class: inside.class,
            flags: own.flags | if inside.set.page == UNICODE { 0 } else { ANSI },
            times: [halves(changed), halves(created), halves(used)],
            system: 0x0002_000A,
        };
    }
    S_OK
}

// --- The lists ---

/// `STATPROPSTG`.
#[repr(C)]
#[derive(Clone, Copy)]
struct PropertyState {
    name: *mut u8,
    number: u32,
    kind: u16,
}

/// What is given one by one.
trait Listed: Sized + 'static {
    const ID: u128;
    const TABLE: &'static Table<7>;
    type Given;
    fn given(&self) -> Self::Given;
    fn copy(&self) -> Self;
}

struct Walk<T> {
    all: Vec<T>,
    at: Lock<usize>,
}

fn new_list<T: Listed>(all: Vec<T>, at: usize) -> u64 {
    let at = Lock::new(at);
    Object::create(T::TABLE, Walk { all, at })
}

const fn list_table<T: Listed>() -> Table<7> {
    Table([
        list_query::<T> as *const (),
        Object::<Walk<T>>::add_reference as *const (),
        Object::<Walk<T>>::release as *const (),
        list_next::<T> as *const (),
        list_skip::<T> as *const (),
        list_reset::<T> as *const (),
        list_copy::<T> as *const (),
    ])
}

unsafe fn walk<'a, T: Listed>(this: u64) -> &'a Walk<T> {
    unsafe { &Object::at(this).data }
}

unsafe extern "system" fn list_query<T: Listed>(this: u64, id: *const u8, to: *mut u64) -> i32 {
    unsafe { query(this, id, to, &[T::ID]) }
}

unsafe extern "system" fn list_next<T: Listed>(
    this: u64,
    count: u32,
    target: *mut T::Given,
    done: *mut u32,
) -> i32 {
    unsafe {
        let walk = walk::<T>(this);
        let mut at = walk.at.lock();
        let mut given = 0;
        while given < count
            && let Some(one) = walk.all.get(*at)
        {
            target.add(given as usize).write(one.given());
            *at += 1;
            given += 1;
        }
        if !done.is_null() {
            *done = given;
        }
        if given == count { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn list_skip<T: Listed>(this: u64, count: u32) -> i32 {
    unsafe {
        let walk = walk::<T>(this);
        let mut at = walk.at.lock();
        let wanted = *at + count as usize;
        *at = wanted.min(walk.all.len());
        if *at == wanted { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn list_reset<T: Listed>(this: u64) -> i32 {
    unsafe { *walk::<T>(this).at.lock() = 0 };
    S_OK
}

unsafe extern "system" fn list_copy<T: Listed>(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let walk = walk::<T>(this);
        let all = walk.all.iter().map(T::copy).collect();
        *target = new_list(all, *walk.at.lock());
    }
    S_OK
}

struct Listing {
    name: Option<Vec<u16>>,
    number: u32,
    kind: u16,
}

impl Listed for Listing {
    const ID: u128 = LIST;
    const TABLE: &'static Table<7> = &list_table::<Self>();
    type Given = PropertyState;

    fn given(&self) -> PropertyState {
        let name = self.name.as_ref().and_then(|name| wide_block(name).ok());
        PropertyState {
            name: name.unwrap_or(ptr::null_mut()),
            number: self.number,
            kind: self.kind,
        }
    }

    fn copy(&self) -> Self {
        Self {
            name: self.name.clone(),
            ..*self
        }
    }
}

impl Listed for SetState {
    const ID: u128 = SET_LIST;
    const TABLE: &'static Table<7> = &list_table::<Self>();
    type Given = Self;

    fn given(&self) -> Self {
        *self
    }

    fn copy(&self) -> Self {
        *self
    }
}

unsafe extern "system" fn enumerate(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let inside = Own::at(this).data.inside.lock();
        let set = &inside.set;
        let all = set.properties.iter().map(|own| Listing {
            name: set
                .names
                .iter()
                .find(|name| name.0 == own.number)
                .map(|name| name.1.clone()),
            number: own.number,
            kind: own.value[0] as u16,
        });
        *target = new_list(all.collect(), 0);
    }
    S_OK
}

// --- Making and opening them ---

fn open_file(data: &[u8], id: &Guid) -> Done<Inside> {
    let mut file = File::read(data)?;
    let at = file.sections.iter().position(|section| section.0 == *id);
    let own = file.sections.remove(at.ok_or(NOT_FOUND)?);
    Ok(Inside {
        set: Set::read(&own.1)?,
        class: file.class,
        other: file.sections.pop(),
        is_changed: false,
        times: [0; 3],
    })
}

/// Takes ownership of the stream, also if it fails.
unsafe fn open_on(stream: u64, id: &Guid, flags: u32, can_write: bool) -> Done<u64> {
    // SAFETY: the caller guarantees it.
    let inside = unsafe { read_stream(stream) }.and_then(|data| open_file(&data, id));
    let inside = inside.inspect_err(|_| unsafe { release(stream) })?;
    let own = Properties {
        id: *id,
        flags,
        can_write,
        stream,
        inside: Lock::new(inside),
    };
    Ok(Object::create(&TABLE, own))
}

/// An empty one. Whatever there was of the file's other set is kept.
unsafe fn create_on(stream: u64, id: &Guid, class: &Guid, flags: u32) -> Done<u64> {
    // SAFETY: igual.
    let old = unsafe { read_stream(stream) }.and_then(|data| File::read(&data));
    let mut sections = old.map(|file| file.sections).unwrap_or_default();
    sections.retain(|section| section.0 != *id);
    let is_paired = [DOCUMENT, OWN_PROPERTIES].contains(id);
    let mut other = sections.pop().filter(|_| is_paired);
    if other.is_none() && *id == OWN_PROPERTIES {
        let first = Set {
            page: UTF8,
            ..Set::default()
        };
        other = Some((DOCUMENT, first.write()?));
    }
    let inside = Inside {
        set: Set {
            page: if flags & ANSI != 0 {
                own_page()
            } else {
                UNICODE
            },
            ..Set::default()
        },
        class: *class,
        other,
        is_changed: true,
        times: [now(); 3],
    };
    let own = Properties {
        id: *id,
        flags,
        can_write: true,
        stream,
        inside: Lock::new(inside),
    };
    let saved = own.save(&mut own.inside.lock());
    saved?;
    Ok(Object::create(&TABLE, own))
}

const CONTENTS: &str = "CONTENTS";

fn ended(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Opens or creates something inside an `IStorage`.
unsafe fn element(storage: u64, name: &[u16], mode: u32, is_new: bool, folder: bool) -> Done<u64> {
    type Create = unsafe extern "system" fn(u64, *const u16, u32, u32, u32, *mut u64) -> i32;
    type OpenStream = unsafe extern "system" fn(u64, *const u16, u64, u32, u32, *mut u64) -> i32;
    type OpenStorage =
        unsafe extern "system" fn(u64, *const u16, u64, u32, u64, u32, *mut u64) -> i32;
    let (mut made, name) = (0, name.as_ptr());
    // SAFETY: the caller guarantees it. The name ends in a null.
    let status = unsafe {
        match (is_new, folder) {
            (true, false) => method::<Create>(storage, 3)(storage, name, mode, 0, 0, &mut made),
            (true, true) => method::<Create>(storage, 5)(storage, name, mode, 0, 0, &mut made),
            (false, false) => {
                method::<OpenStream>(storage, 4)(storage, name, 0, mode, 0, &mut made)
            }
            (false, true) => {
                method::<OpenStorage>(storage, 6)(storage, name, 0, mode, 0, 0, &mut made)
            }
        }
    };
    if status < 0 { Err(status) } else { Ok(made) }
}

/// Those that are not simple go in a folder, inside `CONTENTS`.
unsafe fn inner(storage: u64, name: &[u16], mode: u32, is_new: bool) -> Done<u64> {
    let contents = ended(CONTENTS);
    // SAFETY: igual.
    unsafe {
        let folder = element(storage, name, mode, is_new, true)?;
        let stream = element(folder, &contents, mode, is_new, false);
        release(folder);
        stream
    }
}

unsafe fn create_in(storage: u64, id: &Guid, class: &Guid, flags: u32, mode: u32) -> Done<u64> {
    const CREATE: u32 = 0x1000;
    let name = [name_of(id), alloc::vec![0]].concat();
    // SAFETY: igual.
    unsafe {
        if flags & NON_SIMPLE != 0 {
            return create_on(inner(storage, &name, mode, true)?, id, class, flags);
        }
        // The second set is added to the file that is already there.
        let old = match *id == OWN_PROPERTIES || *id == DOCUMENT {
            true => element(storage, &name, mode & !CREATE, false, false),
            false => Err(NOT_FOUND),
        };
        let stream = match old {
            Ok(stream) => stream,
            Err(_) => element(storage, &name, mode, true, false)?,
        };
        create_on(stream, id, class, flags)
    }
}

unsafe fn open_in(storage: u64, id: &Guid, mode: u32) -> Done<u64> {
    let name = [name_of(id), alloc::vec![0]].concat();
    let can_write = mode & 3 != 0;
    // SAFETY: igual.
    unsafe {
        match element(storage, &name, mode, false, false) {
            Ok(stream) => open_on(stream, id, 0, can_write),
            Err(NOT_FOUND) => {
                let stream = inner(storage, &name, mode, false)?;
                open_on(stream, id, NON_SIMPLE, can_write)
            }
            Err(error) => Err(error),
        }
    }
}

// --- `IPropertySetStorage` ---

struct Sets {
    storage: u64,
}

impl Drop for Sets {
    fn drop(&mut self) {
        // SAFETY: it was added when making it.
        unsafe { release(self.storage) };
    }
}

type SetsOf = Object<Sets>;

static SETS_TABLE: Table<7> = Table([
    sets_query as *const (),
    SetsOf::add_reference as *const (),
    SetsOf::release as *const (),
    sets_create as *const (),
    sets_open as *const (),
    sets_delete as *const (),
    sets_enumerate as *const (),
]);

unsafe fn storage_of(this: u64) -> u64 {
    unsafe { SetsOf::at(this).data.storage }
}

/// For the rest, the storage is asked.
unsafe extern "system" fn sets_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if guid(id) == STORAGE {
            let storage = storage_of(this);
            return method::<Query>(storage, 0)(storage, id, target);
        }
        query(this, id, target, &[SET_STORAGE])
    }
}

unsafe fn give(target: *mut u64, made: Done<u64>) -> i32 {
    unsafe { *target = *made.as_ref().unwrap_or(&0) };
    status(made.map(drop))
}

unsafe extern "system" fn sets_create(
    this: u64,
    id: *const Guid,
    class: *const Guid,
    flags: u32,
    mode: u32,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let class = class.as_ref().copied().unwrap_or_default();
        give(
            target,
            create_in(storage_of(this), &*id, &class, flags, mode),
        )
    }
}

unsafe extern "system" fn sets_open(
    this: u64,
    id: *const Guid,
    mode: u32,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { give(target, open_in(storage_of(this), &*id, mode)) }
}

/// Custom properties are removed from the file; the other sets, with it.
unsafe extern "system" fn sets_delete(this: u64, id: *const Guid) -> i32 {
    type Destroy = unsafe extern "system" fn(u64, *const u16) -> i32;
    const DESTROY: usize = 12;
    /// Read and write, without sharing.
    const MODE: u32 = 0x12;
    unsafe {
        let (id, storage) = (&*id, storage_of(this));
        let name = [name_of(id), alloc::vec![0]].concat();
        if *id != OWN_PROPERTIES {
            return method::<Destroy>(storage, DESTROY)(storage, name.as_ptr());
        }
        let stream = match element(storage, &name, MODE, false, false) {
            Ok(stream) => stream,
            Err(error) => return error,
        };
        let result = read_stream(stream)
            .and_then(|data| File::read(&data))
            .map(|mut file| {
                file.sections.retain(|section| section.0 != *id);
                let data = file.write();
                let mut done = 0;
                method::<Seek>(stream, 5)(stream, 0, 0, ptr::null_mut());
                method::<Write>(stream, 4)(stream, data.as_ptr(), data.len() as u32, &mut done);
                method::<SetSize>(stream, 6)(stream, data.len() as u64);
            });
        release(stream);
        status(result)
    }
}

unsafe extern "system" fn sets_enumerate(this: u64, target: *mut u64) -> i32 {
    /// `STATSTG`: the name, the type, the size and the three dates.
    #[repr(C)]
    struct Statistics {
        name: *mut u16,
        kind: u32,
        size: u64,
        times: [u64; 3],
        rest: [u32; 8],
    }
    type Enumerate = unsafe extern "system" fn(u64, u32, u64, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, u32, *mut Statistics, *mut u32) -> i32;
    const ENUMERATE: usize = 11;
    const KIND_STORAGE: u32 = 1;
    unsafe {
        *target = 0;
        let storage = storage_of(this);
        let (mut all, mut elements) = (Vec::new(), 0);
        let status = method::<Enumerate>(storage, ENUMERATE)(storage, 0, 0, 0, &mut elements);
        if status < 0 {
            return status;
        }
        loop {
            let (mut found, mut done) = (core::mem::zeroed::<Statistics>(), 0);
            method::<Next>(elements, 3)(elements, 1, &mut found, &mut done);
            if done == 0 {
                break;
            }
            let id = id_of(wide_at(found.name));
            CoTaskMemFree(found.name.cast());
            let Some(id) = id else {
                continue;
            };
            all.push(SetState {
                id,
                class: [0; 16],
                flags: if found.kind == KIND_STORAGE {
                    NON_SIMPLE
                } else {
                    0
                },
                times: found.times.map(halves),
                system: 0,
            });
        }
        release(elements);
        *target = new_list(all, 0);
    }
    S_OK
}

/// The sets of a storage.
pub unsafe fn sets_of(storage: u64) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { add_reference(storage) };
    SetsOf::create(&SETS_TABLE, Sets { storage })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreatePropSetStg(
    storage: u64,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if storage == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = sets_of(storage) };
    S_OK
}

/// An `IStream`, or the `CONTENTS` of an `IStorage` if it is not simple.
unsafe fn place(object: u64, flags: u32, is_new: bool) -> Done<u64> {
    const MODE: u32 = 0x12;
    const CREATE: u32 = 0x1000;
    let is_simple = flags & NON_SIMPLE == 0;
    let id = set_id(if is_simple { STREAM } else { STORAGE });
    let mut found = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        let status = method::<Query>(object, 0)(object, id.as_ptr(), &mut found);
        if status < 0 {
            return Err(status);
        }
        if is_simple {
            return Ok(found);
        }
        let mode = if is_new { MODE | CREATE } else { MODE };
        let stream = element(found, &ended(CONTENTS), mode, is_new, false);
        release(found);
        stream
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreatePropStg(
    object: u64,
    id: *const Guid,
    class: *const Guid,
    flags: u32,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if object == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let class = class.as_ref().copied().unwrap_or_default();
        let made = place(object, flags, true);
        give(
            target,
            made.and_then(|stream| create_on(stream, &*id, &class, flags)),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenPropStg(
    object: u64,
    id: *const Guid,
    flags: u32,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if object == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let made = place(object, flags, false);
        give(
            target,
            made.and_then(|stream| open_on(stream, &*id, flags, true)),
        )
    }
}

// --- A single value, written ---

/// Without room, says how much it takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgConvertVariantToProperty(
    value: *const u8,
    page: u16,
    target: *mut u8,
    size: *mut u32,
    _number: u32,
    _reserved: u8,
    _indirect: *mut u32,
) -> *mut u8 {
    let mut data = Vec::new();
    unsafe {
        if put_value(&mut data, value, page).is_err() {
            *size = 0;
            return ptr::null_mut();
        }
        let room = core::mem::replace(&mut *size, data.len() as u32);
        if target.is_null() || (room as usize) < data.len() {
            return ptr::null_mut();
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        target
    }
}

/// It is not told how much it measures: what it says inside is trusted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgConvertPropertyToVariant(
    from: *const u8,
    page: u16,
    target: *mut Value,
    _memory: u64,
) -> u8 {
    const LARGEST: usize = isize::MAX as usize >> 16;
    unsafe {
        let data = core::slice::from_raw_parts(from, LARGEST);
        let value = Reader { data, at: 0, page }.value();
        *target = value.unwrap_or_default();
        // Says whether it was a text that has to be looked up separately, and none is.
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgPropertyLengthAsVariant(
    from: *const u8,
    size: u32,
    page: u16,
    _reserved: u8,
) -> u32 {
    unsafe {
        let data = core::slice::from_raw_parts(from, size as usize);
        match (Reader { data, at: 0, page }).value() {
            // At most, what it takes when written with two-byte letters.
            Ok(mut value) => {
                PropVariantClear((&raw mut value).cast());
                size * 2
            }
            Err(_) => 0,
        }
    }
}
