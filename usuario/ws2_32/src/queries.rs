//! `dnsapi`: asking the DNS servers for any kind of record, and not only for addresses.

use crate::names::{self, HOST_NAME, Version, skip_name, u16_at};
use crate::native::{LocalAlloc, LocalFree};
use crate::{error, names::read_name};
use alloc::string::String;
use alloc::vec::Vec;
use core::net::IpAddr;
use core::{ptr, slice};

const SUCCESS: u32 = 0;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const MORE_DATA: u32 = 234;
const TIMEOUT: u32 = 1460;
const NOT_ENOUGH_MEMORY: u32 = 8;
const SERVER_FAILURE: u32 = 9002;
const NAME_ERROR: u32 = 9003;
const ACCESS_DENIED: u32 = 5;
const NO_RECORDS: u32 = 9501;
const NOT_CACHED: u32 = 9701;
const NO_SERVERS: u32 = 9852;

mod kind {
    pub const ADDRESS: u16 = 1;
    pub const SERVER: u16 = 2;
    pub const ALIAS: u16 = 5;
    pub const AUTHORITY: u16 = 6;
    pub const POINTER: u16 = 12;
    pub const MAIL: u16 = 15;
    pub const TEXT: u16 = 16;
    pub const LONG_ADDRESS: u16 = 28;
    pub const SERVICE: u16 = 33;
    pub const REDIRECTION: u16 = 39;
    /// It only carries options of the message itself.
    pub const OPTIONS: u16 = 41;
}

// --- The records ---

/// `DNS_RECORD`, without the data, which goes behind.
#[repr(C)]
pub struct Record {
    next: *mut Record,
    name: *mut u8,
    kind: u16,
    length: u16,
    flags: u32,
    seconds: u32,
    reserved: u32,
}

const HEADER: usize = size_of::<Record>();

/// How the texts are given.
#[derive(Clone, Copy, PartialEq)]
enum Texts {
    Wide = 1,
    Utf8 = 2,
    Ansi = 3,
}

/// The data of a record. The addresses of its texts are not known until it is in its place: in the
/// meantime they are noted down.
struct Builder {
    texts: Texts,
    data: Vec<u8>,
    strings: Vec<u8>,
    /// Where each address goes, from the start of the record, and where its text starts among the
    /// texts.
    addresses: Vec<(usize, usize)>,
}

impl Builder {
    fn new(texts: Texts, name: &str) -> Self {
        let mut new = Self {
            texts,
            data: Vec::new(),
            strings: Vec::new(),
            addresses: Vec::new(),
        };
        let start = new.keep(name.as_bytes());
        new.addresses.push((size_of::<u64>(), start));
        new
    }

    /// Stores a text and says where.
    fn keep(&mut self, text: &[u8]) -> usize {
        let start = self.strings.len();
        if self.texts == Texts::Wide {
            let text = String::from_utf8_lossy(text);
            let units = text.encode_utf16().chain([0]);
            self.strings.extend(units.flat_map(u16::to_le_bytes));
        } else {
            self.strings.extend(text.iter().chain(&[0]));
            // That the next one, if it is an address, stays aligned.
            self.strings
                .resize(self.strings.len().next_multiple_of(2), 0);
        }
        start
    }

    /// The address of a text, in the data.
    fn text(&mut self, text: &[u8]) {
        let start = self.keep(text);
        self.addresses.push((HEADER + self.data.len(), start));
        self.data.extend([0; 8]);
    }

    fn numbers(&mut self, numbers: impl IntoIterator<Item = u16>) {
        self.data
            .extend(numbers.into_iter().flat_map(u16::to_le_bytes));
    }

    /// A single block with everything. Null if there is no memory.
    fn finish(self, kind: u16, section: u32, seconds: u32) -> *mut Record {
        const ZEROED: u32 = 0x40;
        const CHARSET_SHIFT: u32 = 3;
        // The program may look at the whole union: its largest member takes up 40 bytes.
        let strings = HEADER + self.data.len().max(40).next_multiple_of(8);
        // SAFETY: the block has room for everything that is copied, and it is aligned to 16.
        unsafe {
            let block = LocalAlloc(ZEROED, strings + self.strings.len());
            if block.is_null() {
                return ptr::null_mut();
            }
            let (data, texts) = (&self.data, &self.strings);
            block
                .add(HEADER)
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
            block
                .add(strings)
                .copy_from_nonoverlapping(texts.as_ptr(), texts.len());
            let record = block as *mut Record;
            (*record).kind = kind;
            (*record).length = data.len() as u16;
            (*record).flags = section | (self.texts as u32) << CHARSET_SHIFT;
            (*record).seconds = seconds;
            for (at, start) in self.addresses {
                block
                    .add(at)
                    .cast::<*mut u8>()
                    .write(block.add(strings + start));
            }
            record
        }
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?))
}

/// Translates the data of a record from how it travels to how Windows gives it. `None` if it is
/// malformed.
fn translate(
    builder: &mut Builder,
    message: &[u8],
    kind: u16,
    at: usize,
    size: usize,
) -> Option<()> {
    let data = message.get(at..at + size)?;
    // The root has an empty name.
    let name = |at| match *message.get(at)? {
        0 => Some(String::new()),
        _ => read_name(message, at),
    };
    match kind {
        kind::ADDRESS if size != 4 => return None,
        kind::LONG_ADDRESS if size != 16 => return None,
        kind::SERVER | kind::ALIAS | kind::POINTER | kind::REDIRECTION => {
            builder.text(name(at)?.as_bytes());
        }
        kind::MAIL => {
            builder.text(name(at + 2)?.as_bytes());
            builder.numbers([u16_at(data, 0)?, 0]);
        }
        kind::SERVICE => {
            builder.text(name(at + 6)?.as_bytes());
            builder.numbers([u16_at(data, 0)?, u16_at(data, 2)?, u16_at(data, 4)?, 0]);
        }
        kind::AUTHORITY => {
            let second = skip_name(message, at)?;
            let numbers = skip_name(message, second)?;
            builder.text(name(at)?.as_bytes());
            builder.text(name(second)?.as_bytes());
            for index in 0..5 {
                let number = u32_at(message, numbers + index * 4)?;
                builder.data.extend(number.to_le_bytes());
            }
        }
        kind::TEXT => {
            let mut pieces = Vec::new();
            let mut rest = data;
            while let [length, after @ ..] = rest {
                let (piece, after) = after.split_at_checked(*length as usize)?;
                pieces.push(piece);
                rest = after;
            }
            // How many there are and their addresses, which are aligned.
            builder.data.extend((pieces.len() as u64).to_le_bytes());
            pieces.into_iter().for_each(|piece| builder.text(piece));
        }
        // The addresses go in network order, and the rest are not known here.
        _ => builder.data.extend(data),
    }
    Some(())
}

/// The records of an answer, linked, and whether there was any that answered the question.
fn collect(message: &[u8], question: usize, texts: Texts) -> Option<(List, bool)> {
    const ANSWER: u32 = 1;
    const ADDITIONAL: u32 = 3;
    let (answers, authorities) = (u16_at(message, 6)?, u16_at(message, 8)?);
    let additional = u16_at(message, 10)?;
    let total = answers as usize + authorities as usize + additional as usize;
    let mut list = List::new();
    let mut at = question;
    for index in 0..total {
        // What is left out at the end of a truncated message is not a problem.
        let Some(end) = skip_name(message, at) else {
            break;
        };
        let Some(size) = u16_at(message, end + 8) else {
            break;
        };
        let (kind, seconds) = (u16_at(message, end)?, u32_at(message, end + 4)?);
        let name = read_name(message, at).unwrap_or_default();
        at = end + 10 + size as usize;
        let section = match index {
            _ if index < answers as usize => ANSWER,
            _ if index < answers as usize + authorities as usize => continue,
            _ => ADDITIONAL,
        };
        if kind == kind::OPTIONS {
            continue;
        }
        let mut builder = Builder::new(texts, &name);
        if translate(&mut builder, message, kind, end + 10, size as usize).is_some() {
            list.push(builder.finish(kind, section, seconds))?;
        }
    }
    Some((list, answers > 0))
}

/// The records that are going to be given, which are freed if in the end they are not.
struct List {
    first: *mut Record,
    last: *mut Record,
}

impl List {
    fn new() -> Self {
        let none = ptr::null_mut();
        Self {
            first: none,
            last: none,
        }
    }

    fn push(&mut self, record: *mut Record) -> Option<()> {
        if record.is_null() {
            return None;
        }
        if self.last.is_null() {
            self.first = record;
        } else {
            // SAFETY: it is one of ours.
            unsafe { (*self.last).next = record };
        }
        self.last = record;
        Some(())
    }

    fn give(mut self) -> *mut Record {
        core::mem::replace(&mut self.first, ptr::null_mut())
    }
}

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: nobody else has them.
        unsafe { free_records(self.first) };
    }
}

unsafe fn free_records(mut record: *mut Record) {
    while !record.is_null() {
        // SAFETY: each one is a block of `Builder::finish`.
        unsafe {
            let next = (*record).next;
            LocalFree(record.cast());
            record = next;
        }
    }
}

// --- The queries ---

fn windows_error(error: i32) -> u32 {
    match error {
        error::HOST_NOT_FOUND => NAME_ERROR,
        error::NO_DATA => NO_RECORDS,
        error::NO_RECOVERY => NO_SERVERS,
        error::TRY_AGAIN => TIMEOUT,
        error::ACCESS_DENIED => ACCESS_DENIED,
        _ => SERVER_FAILURE,
    }
}

/// The addresses that are known without asking: those of this computer and those already written.
fn known(name: &str, kind: u16, texts: Texts) -> Option<Result<List, u32>> {
    /// A day.
    const SECONDS: u32 = 86_400;
    let version = match kind {
        kind::ADDRESS => Version::Short,
        kind::LONG_ADDRESS => Version::Long,
        _ => return None,
    };
    let is_own = name.eq_ignore_ascii_case("localhost") || name.eq_ignore_ascii_case(HOST_NAME);
    if !is_own && name.parse::<IpAddr>().is_err() {
        return None;
    }
    let found = match names::addresses(name, version) {
        Ok(found) => found,
        Err(_) => return Some(Err(NO_RECORDS)),
    };
    let mut list = List::new();
    for endpoint in found {
        let mut builder = Builder::new(texts, name);
        match endpoint.ip() {
            IpAddr::V4(address) => builder.data.extend(address.octets()),
            IpAddr::V6(address) => builder.data.extend(address.octets()),
        }
        if list.push(builder.finish(kind, 1, SECONDS)).is_none() {
            return Some(Err(NOT_ENOUGH_MEMORY));
        }
    }
    Some(Ok(list))
}

fn query(name: &str, kind: u16, options: u32, texts: Texts) -> Result<List, u32> {
    /// Only what is stored from before: nothing is.
    const NO_WIRE: u32 = 0x10;
    if let Some(found) = known(name, kind, texts) {
        return found;
    }
    if options & NO_WIRE != 0 {
        return Err(NOT_CACHED);
    }
    let question = names::question(name, kind).ok_or(INVALID_NAME)?;
    let message = names::converse(&question).map_err(windows_error)?;
    match message[3] & 0xF {
        0 => {}
        // The codes of the servers are in Windows from 9000 on.
        code => return Err(9000 + code as u32),
    }
    let (list, is_answered) = collect(&message, question.len(), texts).ok_or(SERVER_FAILURE)?;
    if is_answered {
        Ok(list)
    } else {
        Err(NO_RECORDS)
    }
}

unsafe fn give(
    name: Option<String>,
    kind: u16,
    options: u32,
    texts: Texts,
    target: *mut *mut Record,
) -> u32 {
    let Some(name) = name.filter(|_| !target.is_null()) else {
        return INVALID_PARAMETER;
    };
    let (records, status) = match query(&name, kind, options, texts) {
        Ok(list) => (list.give(), SUCCESS),
        Err(error) => (ptr::null_mut(), error),
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = records };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_W(
    name: *const u16,
    kind: u16,
    options: u32,
    _servers: u64,
    target: *mut *mut Record,
    _reserved: u64,
) -> u32 {
    unsafe { give(names::wide(name), kind, options, Texts::Wide, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_UTF8(
    name: *const u8,
    kind: u16,
    options: u32,
    _servers: u64,
    target: *mut *mut Record,
    _reserved: u64,
) -> u32 {
    unsafe { give(names::narrow(name), kind, options, Texts::Utf8, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_A(
    name: *const u8,
    kind: u16,
    options: u32,
    _servers: u64,
    target: *mut *mut Record,
    _reserved: u64,
) -> u32 {
    unsafe { give(names::narrow(name), kind, options, Texts::Ansi, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsFree(data: *mut u8, kind: u32) {
    const RECORDS: u32 = 1;
    // SAFETY: the caller guarantees that it comes from here and what it is.
    unsafe {
        if kind == RECORDS {
            free_records(data.cast());
        } else if !data.is_null() {
            LocalFree(data);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsRecordListFree(records: *mut Record, _kind: u32) {
    unsafe { free_records(records) };
}

/// Forgets the answers of the servers. None is kept: each query asks again, so there is nothing to
/// empty and it cannot fail.
#[unsafe(no_mangle)]
pub extern "system" fn DnsFlushResolverCache() -> i32 {
    const TRUE: i32 = 1;
    TRUE
}

/// The same name, even if only one of them says that it is complete.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsNameCompare_W(one: *const u16, other: *const u16) -> i32 {
    let (one, other) = unsafe { (names::wide(one), names::wide(other)) };
    is_same(one, other) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsNameCompare_A(one: *const u8, other: *const u8) -> i32 {
    let (one, other) = unsafe { (names::narrow(one), names::narrow(other)) };
    is_same(one, other) as i32
}

fn is_same(one: Option<String>, other: Option<String>) -> bool {
    let (Some(one), Some(other)) = (one, other) else {
        return false;
    };
    let whole = |name: &str| String::from(name.strip_suffix('.').unwrap_or(name));
    whole(&one).eq_ignore_ascii_case(&whole(&other))
}

// --- The configuration ---

fn text_bytes(text: &str, texts: Texts) -> Vec<u8> {
    match texts {
        Texts::Wide => text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect(),
        _ => text.bytes().chain([0]).collect(),
    }
}

/// The servers and the names of the computer. There is no domain.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQueryConfig(
    wanted: u32,
    flags: u32,
    _adapter: *const u16,
    _reserved: u64,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    /// The answer goes in a new block, and `target` receives its address.
    const ALLOCATE: u32 = 1;
    const SERVERS: u32 = 6;
    if size.is_null() {
        return INVALID_PARAMETER;
    }
    let answer = match wanted {
        0 | 3 => text_bytes("", Texts::Wide),
        1 | 2 | 4 | 5 => text_bytes("", Texts::Utf8),
        12 | 15 => text_bytes(HOST_NAME, Texts::Wide),
        13 | 14 | 16 | 17 => text_bytes(HOST_NAME, Texts::Utf8),
        SERVERS => {
            let all = names::network_ready().map(|network| [network.dns, network.other_dns]);
            let mut all = all.unwrap_or_default().to_vec();
            all.retain(|&server| server != [0; 4]);
            if all.is_empty() {
                return NO_SERVERS;
            }
            // `IP4_ARRAY`: how many there are and each one.
            all.insert(0, (all.len() as u32).to_le_bytes());
            all.concat()
        }
        _ => return INVALID_PARAMETER,
    };
    // SAFETY: the caller guarantees the size and as much room as it says.
    unsafe {
        let room = size.replace(answer.len() as u32);
        if target.is_null() {
            return SUCCESS;
        }
        let place = if flags & ALLOCATE != 0 {
            let block = LocalAlloc(0, answer.len());
            target.cast::<*mut u8>().write_unaligned(block);
            if block.is_null() {
                return NOT_ENOUGH_MEMORY;
            }
            block
        } else if (room as usize) < answer.len() {
            return MORE_DATA;
        } else {
            target
        };
        slice::from_raw_parts_mut(place, answer.len()).copy_from_slice(&answer);
    }
    SUCCESS
}
