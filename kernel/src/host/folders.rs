//! The folders that the computer shares with the machine, as VirtualBox offers them. What they look
//! like to programs is in `fs/shared.rs`.

use super::service::{self, Failure, MOST_DATA, NO_MEMORY, Pages, Parameter, Service, Way, number};
use super::{Host, service::withdraw};
use crate::sync::Mutex;
use crate::time::UNITS_PER_SECOND;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;

const NAME: &str = "VBoxSharedFolders";

/// What is asked of the service.
mod function {
    pub const MAPPINGS: u32 = 1;
    pub const CREATE: u32 = 3;
    pub const CLOSE: u32 = 4;
    pub const READ: u32 = 5;
    pub const WRITE: u32 = 6;
    pub const LIST: u32 = 8;
    pub const INFORMATION: u32 = 9;
    pub const REMOVE: u32 = 11;
    pub const UNMAP: u32 = 13;
    pub const RENAME: u32 = 14;
    pub const FLUSH: u32 = 15;
    pub const MAP: u32 = 17;
    pub const MAPPING: u32 = 21;
}

/// How to open something.
pub use comun::redirector::flag;

/// The size of what describes a file, and where each thing is.
const INFO: usize = 92;
const MODIFIED: usize = 24;
const CREATED: usize = 40;
const MODE: usize = 48;
/// What describes a file goes in the request to open after the handle, the result and the flags.
const CREATE_INFO: usize = 16;

/// The Windows attributes, within the mode.
const DOS_SHIFT: u32 = 16;
const DOS_DIRECTORY: u32 = 0x10;
const TYPE_MASK: u32 = 0o170_000;
const TYPE_DIRECTORY: u32 = 0o040_000;

const NO_MORE_FILES: i32 = -201;
/// From 1601, which is when our time starts, to 1970.
const EPOCH: i64 = 11_644_473_600 * UNITS_PER_SECOND;
const NANOSECONDS_PER_UNIT: i64 = 1_000_000_000 / UNITS_PER_SECOND;

type Result<T = ()> = core::result::Result<T, Status>;

fn status(error: i32) -> Status {
    match error {
        -2 => Status::INVALID_PARAMETER,
        -4 => Status::INVALID_HANDLE,
        -8 => Status::NO_MEMORY,
        -12 | -37 => Status::NOT_SUPPORTED,
        -38 => Status::ACCESS_DENIED,
        -58 | -104 => Status::OBJECT_NAME_INVALID,
        -102 => Status::OBJECT_NAME_NOT_FOUND,
        -103 => Status::OBJECT_PATH_NOT_FOUND,
        -105 => Status::OBJECT_NAME_COLLISION,
        -113 => Status::MEDIA_WRITE_PROTECTED,
        -114 => Status::SHARING_VIOLATION,
        -116 => Status::FILE_LOCK_CONFLICT,
        -118 => Status::CANNOT_DELETE,
        -119 => Status::NOT_SAME_DEVICE,
        -120 => Status::NAME_TOO_LONG,
        -125 => Status::DIRECTORY_NOT_EMPTY,
        -126 => Status::NOT_A_DIRECTORY,
        -127 | -139 => Status::FILE_IS_A_DIRECTORY,
        -128 | -152 => Status::DISK_FULL,
        _ => Status::IO_DEVICE_ERROR,
    }
}

struct Line {
    /// The one for the calls, and the one that withdraws those that get no answer.
    calls: Host,
    other: Host,
    client: u32,
}

impl Line {
    fn connect(by: &Host) -> Option<Self> {
        let (calls, other) = (by.another()?, by.another()?);
        match Service::connect(&calls, NAME) {
            Ok(Service { client, .. }) => Some(Self {
                calls,
                other,
                client,
            }),
            Err(Failure::Refused(_)) => None,
            Err(Failure::Lost) => {
                give_up(calls, &other);
                None
            }
        }
    }
}

/// Stops using the page of a call without an answer.
fn give_up(calls: Host, other: &Host) {
    if !withdraw(&calls, other) {
        core::mem::forget(calls);
    }
}

/// Whoever connects, and the connection. All the calls go through it, one at a time.
static LINE: Mutex<(Option<Host>, Option<Line>)> = Mutex::new((None, None));

pub fn init(host: Host) {
    LINE.lock().0 = Some(host);
}

/// Which connection this is: a machine that recovers its state has another one, and what it had
/// open is no longer open.
pub fn session() -> u64 {
    const SESSION: u32 = 217;
    let line = LINE.lock();
    let answer = line.0.as_ref().and_then(|host| host.ask(SESSION, [0; 2]));
    answer.map_or(0, |[low, high]| (high as u64) << 32 | low as u64)
}

fn call<T>(action: impl FnOnce(&Service) -> service::Result<T>) -> Result<T> {
    let mut guard = LINE.lock();
    let (host, line) = &mut *guard;
    let host = host.as_ref().ok_or(Status::OBJECT_PATH_NOT_FOUND)?;
    if line.is_none() {
        *line = Line::connect(host);
    }
    let used = line.as_ref().ok_or(Status::IO_DEVICE_ERROR)?;
    let service = Service {
        host: &used.calls,
        client: used.client,
    };
    match action(&service) {
        Ok(value) => Ok(value),
        Err(Failure::Refused(error)) => Err(status(error)),
        Err(Failure::Lost) => {
            if let Some(Line { calls, other, .. }) = line.take() {
                give_up(calls, &other);
            }
            Err(Status::IO_TIMEOUT)
        }
    }
}

/// A text as the service wants it: its size with the null, its length and the units.
fn text(text: &str) -> service::Result<(Pages, usize)> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let Ok(size) = u16::try_from(units.len() * 2) else {
        return Err(Failure::Refused(-120));
    };
    let words = [size, size - 2].into_iter().chain(units);
    let data: Vec<u8> = words.flat_map(u16::to_le_bytes).collect();
    let pages = Pages::holding(&data).ok_or(NO_MEMORY)?;
    Ok((pages, data.len()))
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(core::array::from_fn(|i| data[at + i]))
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(core::array::from_fn(|i| data[at + i]))
}

/// A text that the service has left.
fn text_at(data: &[u8], at: usize) -> String {
    let length = u16_at(data, at + 2) as usize;
    let bytes = data.get(at + 4..at + 4 + length).unwrap_or_default();
    let units = bytes.as_chunks().0.iter();
    let units = units.map(|&unit| u16::from_le_bytes(unit));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// What is known about a file.
#[derive(Clone, Copy, Debug)]
pub struct Info {
    /// Those of Windows.
    pub attributes: u8,
    pub size: u64,
    pub created: i64,
    pub modified: i64,
}

impl Info {
    fn at(data: &[u8]) -> Self {
        const KNOWN: u32 = 0x27;
        let mode = u32_at(data, MODE);
        let is_directory =
            mode >> DOS_SHIFT & DOS_DIRECTORY != 0 || mode & TYPE_MASK == TYPE_DIRECTORY;
        let own = (mode >> DOS_SHIFT & KNOWN) as u8;
        let time = |at| u64_at(data, at) as i64 / NANOSECONDS_PER_UNIT + EPOCH;
        Self {
            attributes: own | if is_directory { DOS_DIRECTORY as u8 } else { 0 },
            size: if is_directory { 0 } else { u64_at(data, 0) },
            created: time(CREATED),
            modified: time(MODIFIED),
        }
    }

    pub fn is_directory(&self) -> bool {
        self.attributes as u32 & DOS_DIRECTORY != 0
    }
}

/// What has happened when opening something.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    NoPath,
    NoFile,
    Exists,
    Created,
    Replaced,
}

/// A folder that the computer offers.
#[derive(PartialEq, Eq, Debug)]
pub struct Mapping {
    pub root: u32,
    pub name: String,
    /// The letter that the user wants for it, or nothing.
    pub place: String,
    pub is_writable: bool,
}

/// Those there are now.
pub fn mappings() -> Result<Vec<Mapping>> {
    const MOST: usize = 64;
    const SIZE: usize = 8;
    const TEXT: usize = 1024;
    const WRITABLE: u64 = 1;
    let roots = call(|service| {
        let list = Pages::new(MOST * SIZE).ok_or(NO_MEMORY)?;
        let parameters = [
            Parameter::Number(0),
            Parameter::Number(MOST as u32),
            Parameter::Data(&list, MOST * SIZE, Way::FromHost),
        ];
        service.call(function::MAPPINGS, &parameters)?;
        let count = (number(service.host, 1) as usize).min(MOST);
        let data = list.read(count * SIZE);
        // The first number is always the same.
        let roots = (0..count).map(|at| u32_at(&data, at * SIZE + 4));
        Ok(roots.collect::<Vec<u32>>())
    })?;
    let mut found = Vec::new();
    for root in roots {
        let mapping = call(|service| {
            let empty = [(TEXT as u16 - 4).to_le_bytes(), [0; 2]].concat();
            let name = Pages::holding(&empty).ok_or(NO_MEMORY)?;
            let place = Pages::holding(&empty).ok_or(NO_MEMORY)?;
            // They are written over what says how much fits.
            let parameters = [
                Parameter::Number(root),
                Parameter::Data(&name, TEXT, Way::Both),
                Parameter::Data(&place, TEXT, Way::Both),
                Parameter::Long(0),
                Parameter::Number(0),
            ];
            service.call(function::MAPPING, &parameters)?;
            Ok(Mapping {
                root,
                name: text_at(&name.read(TEXT), 0),
                place: text_at(&place.read(TEXT), 0),
                is_writable: service::long(service.host, 3) & WRITABLE != 0,
            })
        });
        match mapping {
            Ok(mapping) => found.push(mapping),
            // It may have been removed in between.
            Err(Status::IO_TIMEOUT) => return Err(Status::IO_TIMEOUT),
            Err(_) => {}
        }
    }
    Ok(found)
}

/// Starts using a folder. Nothing can be opened in it before.
pub fn map(name: &str) -> Result<u32> {
    call(|service| {
        let (pages, size) = text(name)?;
        let parameters = [
            Parameter::Data(&pages, size, Way::ToHost),
            Parameter::Number(0),
            Parameter::Number('\\' as u32),
            // The case does not matter.
            Parameter::Number(0),
        ];
        service.call(function::MAP, &parameters)?;
        Ok(number(service.host, 1))
    })
}

pub fn unmap(root: u32) {
    // If it no longer exists, so much the better.
    _ = call(|service| service.call(function::UNMAP, &[Parameter::Number(root)]));
}

/// Opens something, or only looks at it. The handle is only valid if it exists in the end.
pub fn create(root: u32, path: &str, flags: u32, attributes: u32) -> Result<(u64, Outcome, Info)> {
    let mut opened = ask_for(root, path, flags, attributes)?;
    // On Linux, VirtualBox says the same when the folder where it should be is missing too.
    if opened.1 == Outcome::NoFile
        && let Some((folder, _)) = path.rsplit_once('\\')
        && !folder.is_empty()
    {
        let (_, outcome, info) = ask_for(root, folder, flag::LOOK_UP, 0)?;
        if outcome != Outcome::Exists || !info.is_directory() {
            opened.1 = Outcome::NoPath;
        }
    }
    Ok(opened)
}

fn ask_for(root: u32, path: &str, flags: u32, attributes: u32) -> Result<(u64, Outcome, Info)> {
    const SIZE: usize = CREATE_INFO + INFO;
    call(|service| {
        let mut request = [0; SIZE];
        request[..8].copy_from_slice(&u64::MAX.to_le_bytes());
        request[12..16].copy_from_slice(&flags.to_le_bytes());
        let mode = attributes << DOS_SHIFT;
        request[CREATE_INFO + MODE..][..4].copy_from_slice(&mode.to_le_bytes());
        let (name, name_size) = text(path)?;
        let pages = Pages::holding(&request).ok_or(NO_MEMORY)?;
        let parameters = [
            Parameter::Number(root),
            Parameter::Data(&name, name_size, Way::ToHost),
            Parameter::Data(&pages, SIZE, Way::Both),
        ];
        let result = service.call(function::CREATE, &parameters);
        let answer = pages.read(SIZE);
        let outcome = match u32_at(&answer, 8) {
            1 => Outcome::NoPath,
            2 => Outcome::NoFile,
            3 => Outcome::Exists,
            4 => Outcome::Created,
            5 => Outcome::Replaced,
            _ => return Err(result.err().unwrap_or(Failure::Refused(-38))),
        };
        // With folders, it says that they are not there and also that it has failed.
        if !matches!(outcome, Outcome::NoPath | Outcome::NoFile) {
            result?;
        }
        let info = Info::at(&answer[CREATE_INFO..]);
        Ok((u64_at(&answer, 0), outcome, info))
    })
}

pub fn close(root: u32, handle: u64) {
    let parameters = [Parameter::Number(root), Parameter::Long(handle)];
    // There is nobody left to tell.
    _ = call(|service| service.call(function::CLOSE, &parameters));
}

pub fn flush(root: u32, handle: u64) -> Result {
    let parameters = [Parameter::Number(root), Parameter::Long(handle)];
    call(|service| service.call(function::FLUSH, &parameters))
}

/// Returns how much there was.
pub fn read(root: u32, handle: u64, offset: u64, buffer: &mut [u8]) -> Result<usize> {
    let mut done = 0;
    while done < buffer.len() {
        let part = &mut buffer[done..];
        let length = part.len().min(MOST_DATA);
        let count = call(|service| {
            let pages = Pages::new(length).ok_or(NO_MEMORY)?;
            let parameters = [
                Parameter::Number(root),
                Parameter::Long(handle),
                Parameter::Long(offset + done as u64),
                Parameter::Number(length as u32),
                Parameter::Data(&pages, length, Way::FromHost),
            ];
            service.call(function::READ, &parameters)?;
            let count = (number(service.host, 3) as usize).min(length);
            pages.copy_to(&mut part[..count]);
            Ok(count)
        })?;
        done += count;
        if count < length {
            break;
        }
    }
    Ok(done)
}

pub fn write(root: u32, handle: u64, offset: u64, data: &[u8]) -> Result {
    let mut done = 0;
    while done < data.len() {
        let part = &data[done..][..(data.len() - done).min(MOST_DATA)];
        let count = call(|service| {
            let pages = Pages::holding(part).ok_or(NO_MEMORY)?;
            let parameters = [
                Parameter::Number(root),
                Parameter::Long(handle),
                Parameter::Long(offset + done as u64),
                Parameter::Number(part.len() as u32),
                Parameter::Data(&pages, part.len(), Way::ToHost),
            ];
            service.call(function::WRITE, &parameters)?;
            Ok(number(service.host, 3) as usize)
        })?;
        if count == 0 {
            return Err(Status::DISK_FULL);
        }
        done += count;
    }
    Ok(())
}

/// What there is in a folder that is open. `all` is its path, ending in `\*`.
pub fn list(root: u32, handle: u64, all: &str) -> Result<Vec<(String, Info)>> {
    const RESTART: u32 = 2;
    const ROOM: usize = 64 << 10;
    /// Where the name is: before it goes the short one.
    const NAME: usize = INFO + 2 + 14 * 2;
    let mut found = Vec::new();
    let mut flags = RESTART;
    loop {
        let more = call(|service| {
            let (filter, filter_size) = text(all)?;
            let pages = Pages::new(ROOM).ok_or(NO_MEMORY)?;
            let parameters = [
                Parameter::Number(root),
                Parameter::Long(handle),
                Parameter::Number(flags),
                Parameter::Number(ROOM as u32),
                Parameter::Data(&filter, filter_size, Way::ToHost),
                Parameter::Data(&pages, ROOM, Way::FromHost),
                Parameter::Number(0),
                Parameter::Number(0),
            ];
            match service.call(function::LIST, &parameters) {
                Ok(()) => {}
                Err(Failure::Refused(NO_MORE_FILES)) => return Ok(false),
                Err(failure) => return Err(failure),
            }
            let size = (number(service.host, 3) as usize).min(ROOM);
            let (more, count) = (number(service.host, 6), number(service.host, 7));
            let data = pages.read(size);
            let mut at = 0;
            for _ in 0..count {
                if at + NAME + 4 > data.len() {
                    break;
                }
                found.push((text_at(&data, at + NAME), Info::at(&data[at..])));
                at += NAME + 4 + u16_at(&data, at + NAME) as usize;
            }
            Ok(more != 0 && count != 0)
        })?;
        if !more {
            return Ok(found);
        }
        flags = 0;
    }
}

/// Asks for something about an open file, or changes it. What comes back is written over it.
fn information(root: u32, handle: u64, what: u32, data: &mut [u8]) -> Result {
    call(|service| {
        let pages = Pages::holding(data).ok_or(NO_MEMORY)?;
        let parameters = [
            Parameter::Number(root),
            Parameter::Long(handle),
            Parameter::Number(what),
            Parameter::Number(data.len() as u32),
            Parameter::Data(&pages, data.len(), Way::Both),
        ];
        service.call(function::INFORMATION, &parameters)?;
        pages.copy_to(data);
        Ok(())
    })
}

const SET: u32 = 1;
const SIZE: u32 = 4;
const FILE: u32 = 8;
const VOLUME: u32 = 0x10;

pub fn info(root: u32, handle: u64) -> Result<Info> {
    let mut data = [0; INFO];
    // Nothing more than the usual.
    data[MODE + 4] = 1;
    information(root, handle, FILE, &mut data)?;
    Ok(Info::at(&data))
}

/// Changes the attributes and the dates; a zero keeps the existing value. Returns how it is left.
pub fn set_info(
    root: u32,
    handle: u64,
    attributes: u32,
    created: i64,
    modified: i64,
) -> Result<Info> {
    let mut data = [0; INFO];
    for (at, time) in [(CREATED, created), (MODIFIED, modified)] {
        if time > 0 {
            let time = (time - EPOCH).saturating_mul(NANOSECONDS_PER_UNIT);
            data[at..at + 8].copy_from_slice(&time.to_le_bytes());
        }
    }
    data[MODE..MODE + 4].copy_from_slice(&(attributes << DOS_SHIFT).to_le_bytes());
    data[MODE + 4] = 1;
    information(root, handle, SET | FILE, &mut data)?;
    Ok(Info::at(&data))
}

pub fn set_size(root: u32, handle: u64, size: u64) -> Result {
    let mut data = [0; INFO];
    data[..8].copy_from_slice(&size.to_le_bytes());
    data[MODE + 4] = 1;
    information(root, handle, SET | SIZE, &mut data)
}

/// The disk of the computer that has the folder.
pub struct Space {
    pub total: u64,
    pub free: u64,
    pub unit: u32,
    pub sector: u32,
    pub serial: u32,
}

pub fn space(root: u32, handle: u64) -> Result<Space> {
    let mut data = [0; 40];
    information(root, handle, VOLUME, &mut data)?;
    Ok(Space {
        total: u64_at(&data, 0),
        free: u64_at(&data, 8),
        unit: u32_at(&data, 16),
        sector: u32_at(&data, 20),
        serial: u32_at(&data, 24),
    })
}

/// Deletes a file or an empty folder.
pub fn remove(root: u32, path: &str, is_directory: bool) -> Result {
    call(|service| {
        let (name, size) = text(path)?;
        let parameters = [
            Parameter::Number(root),
            Parameter::Data(&name, size, Way::ToHost),
            Parameter::Number(if is_directory { 2 } else { 1 }),
        ];
        service.call(function::REMOVE, &parameters)
    })
}

pub fn rename(root: u32, from: &str, to: &str, is_directory: bool, replace: bool) -> Result {
    const REPLACE: u32 = 4;
    call(|service| {
        let ((from, from_size), (to, to_size)) = (text(from)?, text(to)?);
        let kind = if is_directory { 2 } else { 1 };
        let parameters = [
            Parameter::Number(root),
            Parameter::Data(&from, from_size, Way::ToHost),
            Parameter::Data(&to, to_size, Way::ToHost),
            Parameter::Number(kind | if replace { REPLACE } else { 0 }),
        ];
        service.call(function::RENAME, &parameters)
    })
}
