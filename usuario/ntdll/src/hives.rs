//! Parts of the registry as files, the queries with a table (`RtlQueryRegistryValues`), the
//! notices of several keys and the changes that are all made or none (`RXact`).

use crate::bridge::{
    NtCreateKey, NtDeleteKey, NtDeleteValueKey, NtFlushKey, NtOpenKey, NtSetValueKey, is_key,
    key_name, locate, read_value, status_of,
};
use crate::file::named;
use crate::heap::{RtlAllocateHeap, RtlFreeHeap};
use crate::keys::{READ, WRITE, find_key};
use crate::path::{from_pointer, units};
use crate::syscalls::{NtClose, NtReadFile, NtWaitForSingleObject, NtWriteFile};
use crate::variables::RtlExpandEnvironmentStrings_U;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use comun::nt::{IoStatus, ObjectAttributes, Status, UnicodeString};
use core::{ptr, slice};

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const LINK: u32 = 6;
const MULTI_SZ: u32 = 7;

fn bytes_of(text: &[u16]) -> Vec<u8> {
    text.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

fn units_of(data: &[u8]) -> Vec<u16> {
    let (units, _) = data.as_chunks();
    units.iter().map(|&unit| u16::from_le_bytes(unit)).collect()
}

/// String that points to a text without a null at the end.
fn string(text: &[u16]) -> UnicodeString {
    let size = size_of_val(text) as u16;
    UnicodeString {
        length: size,
        maximum_length: size,
        buffer: text.as_ptr().cast_mut(),
    }
}

// --- As files ---

/// The errors that only these give.
fn hive_status(error: u32) -> Status {
    const NOT_REGISTRY_FILE: Status = Status(0xC000_015C);
    const CANNOT_DELETE: Status = Status(0xC000_0121);
    match error {
        1017 => NOT_REGISTRY_FILE,
        1015 => Status(0xC000_014D), // STATUS_REGISTRY_CORRUPT
        3 => Status(0xC000_003A),    // STATUS_OBJECT_PATH_NOT_FOUND
        32 => Status(0xC000_0043),   // STATUS_SHARING_VIOLATION
        87 => Status::INVALID_PARAMETER,
        80 | 183 => Status(0xC000_0035), // STATUS_OBJECT_NAME_COLLISION
        5 => Status::ACCESS_DENIED,
        19 => CANNOT_DELETE,
        error => status_of(error),
    }
}

/// The path of a file as `kernel32` wants it.
unsafe fn file_path(attributes: *const ObjectAttributes) -> Result<Vec<u16>, Status> {
    // SAFETY: the caller guarantees it.
    let attributes = unsafe { attributes.as_ref() }.ok_or(Status::INVALID_PARAMETER)?;
    if attributes.root_directory != 0 {
        return Err(Status::NOT_SUPPORTED);
    }
    // SAFETY: as before.
    let name = unsafe { attributes.object_name.as_ref() }.ok_or(Status::INVALID_PARAMETER)?;
    let prefix: Vec<u16> = r"\??\".encode_utf16().collect();
    let name = units(name);
    let name = name.strip_prefix(&prefix[..]).unwrap_or(name);
    Ok(name.iter().copied().chain([0]).collect())
}

fn all_done(result: Result<Status, Status>) -> Status {
    result.unwrap_or_else(|status| status)
}

/// `REG_STANDARD_FORMAT`, that of `NtSaveKey`.
const STANDARD_FORMAT: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSaveKeyEx(key: u64, file: u64, format: u32) -> Status {
    let save = kernel32!("MiOsHiveOfKey" as fn(u64, u32, *mut *mut u8, *mut u32) -> u32);
    let (mut data, mut size) = (ptr::null_mut(), 0);
    // SAFETY: the pointers are valid during the calls, and the block has that size.
    unsafe {
        match save(key, format, &mut data, &mut size) {
            0 => {}
            error => return hive_status(error),
        }
        let status = write(file, slice::from_raw_parts(data, size as usize));
        kernel32!("LocalFree" as fn(*mut u8) -> u64)(data);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSaveKey(key: u64, file: u64) -> Status {
    // SAFETY: the same requirements.
    unsafe { NtSaveKeyEx(key, file, STANDARD_FORMAT) }
}

/// Waits for what has just been asked of a file.
unsafe fn finish(file: u64, status: Status, io: &IoStatus) -> Status {
    if status != Status::PENDING {
        return status;
    }
    // SAFETY: the kernel checks the handle.
    unsafe { NtWaitForSingleObject(file, 0, ptr::null()) };
    Status(io.status as u32)
}

fn write(file: u64, data: &[u8]) -> Status {
    let mut io = IoStatus::default();
    let (at, start, size) = (0, data.as_ptr(), data.len() as u32);
    // SAFETY: the kernel checks the handle, and the rest is valid until it ends.
    unsafe {
        let asked = NtWriteFile(file, 0, 0, 0, &mut io, start, size, &at, ptr::null());
        finish(file, asked, &io)
    }
}

fn read(file: u64) -> Result<Vec<u8>, Status> {
    const PIECE: usize = 1 << 20;
    let mut data = Vec::new();
    loop {
        let start = data.len();
        data.resize(start + PIECE, 0);
        let (mut io, at) = (IoStatus::default(), start as i64);
        let target = data[start..].as_mut_ptr();
        // SAFETY: as before.
        let status = unsafe {
            let size = PIECE as u32;
            let asked = NtReadFile(file, 0, 0, 0, &mut io, target, size, &at, ptr::null());
            finish(file, asked, &io)
        };
        let count = match status {
            Status::END_OF_FILE => 0,
            status if status.is_failure() => return Err(status),
            _ => io.information as usize,
        };
        data.truncate(start + count);
        if count < PIECE {
            return Ok(data);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRestoreKey(key: u64, file: u64, flags: u32) -> Status {
    let data = match crate::rights::need(comun::privilege::RESTORE).and_then(|()| read(file)) {
        Ok(data) => data,
        Err(status) => return status,
    };
    let restore = kernel32!("MiOsKeyFromHive" as fn(u64, *const u8, u32, u32) -> u32);
    // SAFETY: the block has that size.
    hive_status(unsafe { restore(key, data.as_ptr(), data.len() as u32, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtLoadKey(
    target: *const ObjectAttributes,
    source: *const ObjectAttributes,
) -> Status {
    // SAFETY: the same requirements.
    unsafe { NtLoadKey2(target, source, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtLoadKey2(
    target: *const ObjectAttributes,
    source: *const ObjectAttributes,
    flags: u32,
) -> Status {
    // SAFETY: the same requirements.
    unsafe {
        NtLoadKeyEx(
            target,
            source,
            flags,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    }
}

/// The ones for a single program, or that are not written, are not possible: `flags`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtLoadKeyEx(
    target: *const ObjectAttributes,
    source: *const ObjectAttributes,
    flags: u32,
    _trust_class: u64,
    event: u64,
    access: u32,
    root: *mut u64,
    _io: *mut IoStatus,
) -> Status {
    /// `REG_NO_LAZY_FLUSH`: here nothing is written until it is asked for.
    const NO_LAZY_FLUSH: u32 = 4;
    if flags & !NO_LAZY_FLUSH != 0 || event != 0 {
        return Status::NOT_SUPPORTED;
    }
    let load = kernel32!("RegLoadKeyW" as fn(u64, *const u16, *const u16) -> u32);
    all_done((|| {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            let (key, name) = locate(target)?;
            let file = file_path(source)?;
            hive_status(load(key, name.as_ptr(), file.as_ptr())).ok()?;
            Ok(match root.is_null() {
                true => Status::SUCCESS,
                false => NtOpenKey(root, access, target),
            })
        }
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtUnloadKey(target: *const ObjectAttributes) -> Status {
    let unload = kernel32!("MiOsUnloadKey" as fn(u64, *const u16) -> u32);
    // SAFETY: the caller guarantees the pointer.
    match unsafe { locate(target) } {
        Ok((key, name)) => hive_status(unsafe { unload(key, name.as_ptr()) }),
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtReplaceKey(
    new: *const ObjectAttributes,
    key: u64,
    old: *const ObjectAttributes,
) -> Status {
    let replace = kernel32!("RegReplaceKeyW" as fn(u64, *const u16, *const u16, *const u16) -> u32);
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        match (file_path(new), file_path(old)) {
            (Ok(new), Ok(old)) => {
                hive_status(replace(key, ptr::null(), new.as_ptr(), old.as_ptr()))
            }
            (Err(status), _) | (_, Err(status)) => status,
        }
    }
}

// --- What is known about a key ---

/// Only the date of the last change can be changed. The rest is for 32-bit programs, for looking
/// for errors or for whoever makes the registry.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationKey(
    key: u64,
    class: u32,
    data: *const u8,
    size: u32,
) -> Status {
    const WRITE_TIME: u32 = 0;
    const CLASSES: u32 = 6;
    if !is_key(key) {
        return Status::INVALID_HANDLE;
    }
    match class {
        WRITE_TIME if size != 8 => Status::INFO_LENGTH_MISMATCH,
        WRITE_TIME => {
            let touch = kernel32!("MiOsTouchKey" as fn(u64, i64) -> u32);
            // SAFETY: the caller guarantees the size.
            status_of(unsafe { touch(key, data.cast::<i64>().read_unaligned()) })
        }
        1..CLASSES => Status::NOT_SUPPORTED,
        _ => Status::INVALID_INFO_CLASS,
    }
}

/// What the thread that waits for two keys has.
struct Wait {
    /// It is set with the first change of any of them.
    changed: u64,
    /// The second key, if there is one, which is closed at the end.
    other: u64,
    /// What the program gave, copied.
    event: u64,
    /// The thread that asked for it, if it has to be interrupted, and with what.
    thread: u64,
    routine: u64,
    context: u64,
    io: u64,
}

impl Wait {
    fn new() -> Box<Self> {
        let new_event = kernel32!("CreateEventW" as fn(u64, i32, i32, u64) -> u64);
        Box::new(Self {
            // SAFETY: it is given neither permissions nor a name.
            changed: unsafe { new_event(0, 1, 0, 0) },
            other: 0,
            event: 0,
            thread: 0,
            routine: 0,
            context: 0,
            io: 0,
        })
    }

    /// Keeps what the program wants to happen then. Any of the two may be missing.
    fn tell(&mut self, event: u64, routine: u64, context: u64, io: u64) -> Status {
        const SAME_ACCESS: u32 = 2;
        const CURRENT: u64 = u64::MAX;
        let copy =
            kernel32!("DuplicateHandle" as fn(u64, u64, u64, *mut u64, u32, i32, u32) -> i32);
        (self.routine, self.context, self.io) = (routine, context, io);
        // SAFETY: there is room for the copies.
        let is_done = unsafe {
            let from = comun::nt::CURRENT_THREAD;
            (event == 0 || copy(CURRENT, event, CURRENT, &mut self.event, 0, 0, SAME_ACCESS) != 0)
                && (routine == 0
                    || copy(CURRENT, from, CURRENT, &mut self.thread, 0, 0, SAME_ACCESS) != 0)
        };
        match is_done {
            true => Status::SUCCESS,
            false => Status::INVALID_HANDLE,
        }
    }

    /// Leaves it to a thread of its own.
    fn leave(self: Box<Self>) -> Status {
        let new_thread = kernel32!("CreateThread" as fn(u64, u64, u64, *mut Wait, u32, u64) -> u64);
        let wait = Box::into_raw(self);
        // SAFETY: the thread keeps it or, if there is none, it is still here.
        unsafe {
            match new_thread(0, 0, wait_for_keys as *const () as u64, wait, 0, 0) {
                0 => {
                    drop(Box::from_raw(wait));
                    Status::NO_MEMORY
                }
                thread => {
                    NtClose(thread);
                    Status::PENDING
                }
            }
        }
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        for handle in [self.changed, self.other, self.event, self.thread] {
            if handle != 0 {
                // SAFETY: they are its own.
                unsafe { NtClose(handle) };
            }
        }
    }
}

/// Watches a key and, when it changes, sets an event, interrupts this thread with a routine, or
/// both.
pub fn watch_with_routine(
    key: u64,
    [event, routine, context, io]: [u64; 4],
    filter: u32,
    tree: i32,
) -> Status {
    let watch = kernel32!("RegNotifyChangeKeyValue" as fn(u64, i32, u32, u64, i32) -> u32);
    let mut wait = Wait::new();
    match wait.tell(event, routine, context, io) {
        Status::SUCCESS => {}
        status => return status,
    }
    // SAFETY: the event is there until the thread ends.
    match status_of(unsafe { watch(key, tree, filter, wait.changed, 1) }) {
        status if status.is_failure() => status,
        _ => wait.leave(),
    }
}

unsafe extern "system" fn wait_for_keys(wait: *mut Wait) -> u32 {
    // SAFETY: whoever creates the thread leaves it for it.
    unsafe {
        let wait = Box::from_raw(wait);
        NtWaitForSingleObject(wait.changed, 0, ptr::null());
        if wait.event != 0 {
            crate::syscalls::NtSetEvent(wait.event, ptr::null_mut());
        }
        if wait.thread != 0 {
            let (thread, routine) = (wait.thread, wait.routine);
            crate::syscalls::NtQueueApcThread(thread, routine, wait.context, wait.io, 0);
        }
    }
    0
}

/// The part of the registry that a key is in: what Windows has in a file of its own.
fn hive_of(key: u64) -> Result<Vec<u16>, Status> {
    /// `\REGISTRY\MACHINE\SOFTWARE`, with nothing before the first one.
    const PARTS: usize = 4;
    let name = crate::bridge::key_name(key)?;
    let parts: Vec<&[u16]> = name
        .split(|&unit| unit == b'\\' as u16)
        .take(PARTS)
        .collect();
    Ok(parts.join(&(b'\\' as u16)))
}

/// Like `NtNotifyChangeKey`, with one more key, which has to be in another part of the registry.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtNotifyChangeMultipleKeys(
    key: u64,
    count: u32,
    others: *const ObjectAttributes,
    event: u64,
    routine: u64,
    context: u64,
    io: *mut IoStatus,
    filter: u32,
    tree: u8,
    buffer: *mut u8,
    size: u32,
    asynchronous: u8,
) -> Status {
    const NOTIFY: u32 = 0x10;
    let later = asynchronous;
    // SAFETY: the same requirements.
    unsafe {
        if count == 0 {
            return crate::keys::NtNotifyChangeKey(
                key, event, routine, context, io, filter, tree, buffer, size, later,
            );
        }
        // As in Windows, one more and no other.
        if count != 1 || others.is_null() {
            return Status::INVALID_PARAMETER;
        }
        if !is_key(key) {
            return Status::INVALID_HANDLE;
        }
        let mut other = 0;
        let status = NtOpenKey(&mut other, NOTIFY, others);
        if status.is_failure() {
            return status;
        }
        let watch = kernel32!("RegNotifyChangeKeyValue" as fn(u64, i32, u32, u64, i32) -> u32);
        let mut wait = Wait::new();
        wait.other = other;
        match (hive_of(key), hive_of(other)) {
            (Ok(one), Ok(two)) if one != two => {}
            (Err(status), _) | (_, Err(status)) => return status,
            _ => return Status::INVALID_PARAMETER,
        }
        if later != 0 {
            let status = wait.tell(event, routine, context, io as u64);
            if status.is_failure() {
                return status;
            }
        }
        for key in [key, other] {
            let status = status_of(watch(key, (tree != 0) as i32, filter, wait.changed, 1));
            if status.is_failure() {
                return status;
            }
        }
        if !io.is_null() {
            *io = IoStatus {
                status: Status::NOTIFY_ENUM_DIR.0.into(),
                information: 0,
            };
        }
        if later == 0 {
            NtWaitForSingleObject(wait.changed, 0, ptr::null());
            return Status::NOTIFY_ENUM_DIR;
        }
        wait.leave()
    }
}

// --- With a table ---

type Routine = unsafe extern "system" fn(*const u16, u32, *const u8, u32, u64, *mut u8) -> Status;

/// `RTL_QUERY_REGISTRY_TABLE`.
#[repr(C)]
pub struct Entry {
    routine: Option<Routine>,
    flags: u32,
    name: *const u16,
    context: *mut u8,
    default_kind: u32,
    default: *const u8,
    default_size: u32,
}

const SUBKEY: u32 = 1;
const TOP_KEY: u32 = 2;
const REQUIRED: u32 = 4;
const NO_VALUE: u32 = 8;
const NO_EXPAND: u32 = 0x10;
const DIRECT: u32 = 0x20;
const DELETE: u32 = 0x40;
const TYPE_CHECK: u32 = 0x100;

fn is_text(kind: u32) -> bool {
    matches!(kind, SZ | EXPAND_SZ | LINK)
}

/// The text with its variables changed for what they are worth.
unsafe fn expand(list: *const u16, text: &[u16]) -> Result<Vec<u16>, Status> {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    let source = string(&text[..end]);
    let mut target = string(&[]);
    let mut needed = 0;
    // SAFETY: the sizes are those of the texts.
    unsafe {
        RtlExpandEnvironmentStrings_U(list, &source, &mut target, &mut needed);
        let mut text = vec![0_u16; needed as usize / 2];
        target.buffer = text.as_mut_ptr();
        target.maximum_length = needed.min(u16::MAX as u32) as u16;
        RtlExpandEnvironmentStrings_U(list, &source, &mut target, &mut needed).ok()?;
        Ok(text)
    }
}

/// Copies a text to where the program says, asking for the memory if there is none.
unsafe fn give_text(target: *mut UnicodeString, text: &[u16]) -> Status {
    let size = size_of_val(text);
    if size > u16::MAX as usize {
        return Status::BUFFER_TOO_SMALL;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let target = &mut *target;
        if target.buffer.is_null() {
            target.buffer = RtlAllocateHeap(0, 0, size).cast();
            if target.buffer.is_null() {
                return Status::NO_MEMORY;
            }
            target.maximum_length = size as u16;
        } else if (target.maximum_length as usize) < size {
            return Status::BUFFER_TOO_SMALL;
        }
        target
            .buffer
            .copy_from_nonoverlapping(text.as_ptr(), text.len());
        target.length = size.saturating_sub(2) as u16;
    }
    Status::SUCCESS
}

/// What there is in `EntryContext` before is how much room there is, unless it fits in a number.
unsafe fn give_bytes(target: *mut u8, kind: u32, data: &[u8]) -> Status {
    // SAFETY: the caller guarantees the room.
    unsafe {
        let copy = |at: usize| {
            target
                .add(at)
                .copy_from_nonoverlapping(data.as_ptr(), data.len())
        };
        if data.len() <= 4 {
            copy(0);
            return Status::SUCCESS;
        }
        let room = target.cast::<i32>().read_unaligned();
        if room < 0 {
            if data.len() > room.unsigned_abs() as usize {
                return Status::BUFFER_TOO_SMALL;
            }
            copy(0);
        } else {
            if data.len() + 8 > room as usize {
                return Status::BUFFER_TOO_SMALL;
            }
            target.cast::<u32>().write_unaligned(data.len() as u32);
            target.cast::<u32>().add(1).write_unaligned(kind);
            copy(8);
        }
    }
    Status::SUCCESS
}

/// Gives a value to the program as its entry says.
unsafe fn report(
    entry: &Entry,
    name: *const u16,
    kind: u32,
    data: &[u8],
    context: u64,
    list: *const u16,
) -> Status {
    let expands = entry.flags & NO_EXPAND == 0;
    // SAFETY: the caller guarantees the entry.
    unsafe {
        if entry.flags & DIRECT != 0 {
            // The expected type goes in the last byte of the default one.
            if entry.flags & TYPE_CHECK != 0 && entry.default_kind >> 24 != kind {
                return Status(0xC000_0024); // STATUS_OBJECT_TYPE_MISMATCH
            }
            if entry.context.is_null() {
                return Status::INVALID_PARAMETER;
            }
            return match kind {
                EXPAND_SZ if expands => match expand(list, &units_of(data)) {
                    Ok(text) => give_text(entry.context.cast(), &text),
                    Err(status) => status,
                },
                kind if is_text(kind) || kind == MULTI_SZ && !expands => {
                    let mut text = units_of(data);
                    if text.last() != Some(&0) {
                        text.push(0);
                    }
                    give_text(entry.context.cast(), &text)
                }
                MULTI_SZ => Status::INVALID_PARAMETER,
                _ => give_bytes(entry.context, kind, data),
            };
        }
        let Some(routine) = entry.routine else {
            return Status::SUCCESS;
        };
        let call = |kind, data: &[u8]| {
            let size = data.len() as u32;
            routine(name, kind, data.as_ptr(), size, context, entry.context)
        };
        match kind {
            EXPAND_SZ if expands => match expand(list, &units_of(data)) {
                Ok(text) => call(SZ, &bytes_of(&text)),
                Err(status) => status,
            },
            MULTI_SZ if expands => {
                let text = units_of(data);
                for part in text.split(|&unit| unit == 0) {
                    if part.is_empty() {
                        break;
                    }
                    let status = call(SZ, &bytes_of(&[part, &[0]].concat()));
                    if status.is_failure() && status != Status::BUFFER_TOO_SMALL {
                        return status;
                    }
                }
                Status::SUCCESS
            }
            _ => call(kind, data),
        }
    }
}

/// The value that an entry brings for when it is not in the registry.
unsafe fn default_of(entry: &Entry) -> Vec<u8> {
    let size = entry.default_size as usize;
    // SAFETY: the caller guarantees the size, or that the texts end in zero.
    unsafe {
        if size != 0 {
            return slice::from_raw_parts(entry.default, size).to_vec();
        }
        let start = entry.default.cast::<u16>();
        match entry.default_kind & 0xFF_FFFF {
            kind if is_text(kind) => bytes_of(&[from_pointer(start), &[0]].concat()),
            MULTI_SZ => {
                let mut all = Vec::new();
                loop {
                    let part = from_pointer(start.add(all.len()));
                    all.extend(part);
                    all.push(0);
                    if part.is_empty() {
                        return bytes_of(&all);
                    }
                }
            }
            _ => Vec::new(),
        }
    }
}

/// What the program sees of the data of a value: Windows gives the lists of texts that are not
/// split with one more zero.
fn seen(entry: &Entry, kind: u32, mut data: Vec<u8>) -> Vec<u8> {
    if kind == MULTI_SZ && entry.flags & (NO_EXPAND | DIRECT) == NO_EXPAND {
        data.extend([0; 2]);
    }
    data
}

/// The name of a value, its type and its data.
type Value = (Vec<u16>, u32, Vec<u8>);

fn values_of(key: u64) -> Result<Vec<Value>, Status> {
    let mut values = Vec::new();
    for index in 0.. {
        match crate::bridge::value_at(key, index) {
            Ok(value) => values.push(value),
            Err(Status::NO_MORE_ENTRIES) => break,
            Err(status) => return Err(status),
        }
    }
    Ok(values)
}

unsafe fn query(
    relative: u32,
    path: *const u16,
    mut entry: *const Entry,
    context: u64,
    list: *const u16,
) -> Result<(), Status> {
    // SAFETY: the caller guarantees the table, which ends in an entry with neither routine nor name.
    unsafe {
        let top = find_key(relative, path, READ, false)?;
        let mut inner = None;
        let mut is_missing = false;
        while let Some(now) = entry
            .as_ref()
            .filter(|e| e.routine.is_some() || !e.name.is_null())
        {
            entry = entry.add(1);
            let is_required = now.flags & REQUIRED != 0;
            if now.flags & (SUBKEY | TOP_KEY) != 0 {
                (inner, is_missing) = (None, false);
            }
            let mut every_value = now.name.is_null();
            if now.flags & SUBKEY != 0 {
                if now.name.is_null() {
                    return Err(Status::INVALID_PARAMETER);
                }
                let name = string(from_pointer(now.name));
                let mut attributes = named(&name);
                attributes.root_directory = top.handle;
                let mut handle = 0;
                match NtOpenKey(&mut handle, READ, &attributes) {
                    Status::SUCCESS => inner = Some(crate::keys::Key::own(handle)),
                    status if is_required => return Err(status),
                    // What is asked of it is then as if it were empty.
                    _ => is_missing = true,
                }
                if now.routine.is_none() || now.flags & DIRECT != 0 {
                    continue;
                }
                every_value = true;
            }
            let key = inner.as_ref().unwrap_or(&top).handle;
            if now.flags & NO_VALUE != 0 {
                if let Some(routine) = now.routine {
                    routine(now.name, 0, ptr::null(), 0, context, now.context).ok()?;
                }
                continue;
            }
            if now.flags & DIRECT != 0 && (every_value || now.routine.is_some()) {
                return Err(Status::INVALID_PARAMETER);
            }
            let finish = |status: Status| match status {
                // The program sees it, and it goes on with the rest.
                Status::BUFFER_TOO_SMALL if now.flags & DIRECT == 0 => Ok(()),
                status => status.ok().map(|_| ()),
            };
            let delete = |name: &[u16]| {
                if now.flags & DELETE == 0 {
                    return;
                }
                // The key is only open for reading: whoever cannot change it, does not.
                let same = string(&[]);
                let mut attributes = named(&same);
                attributes.root_directory = key;
                let mut handle = 0;
                if NtOpenKey(&mut handle, WRITE, &attributes) == Status::SUCCESS {
                    NtDeleteValueKey(handle, &string(name));
                    NtClose(handle);
                }
            };
            if every_value {
                let values = if is_missing {
                    Vec::new()
                } else {
                    values_of(key)?
                };
                if values.is_empty() && is_required {
                    return Err(Status::OBJECT_NAME_NOT_FOUND);
                }
                for (name, kind, data) in values {
                    let ended = [&name[..], &[0]].concat();
                    let data = seen(now, kind, data);
                    finish(report(now, ended.as_ptr(), kind, &data, context, list))?;
                    delete(&name);
                }
                continue;
            }
            let name = from_pointer(now.name);
            let found = match is_missing {
                true => Err(Status::OBJECT_NAME_NOT_FOUND),
                false => read_value(key, &string(name)),
            };
            match found {
                Ok((kind, data)) => {
                    let data = seen(now, kind, data);
                    finish(report(now, now.name, kind, &data, context, list))?;
                    delete(name);
                }
                Err(_) if is_required => return Err(Status::OBJECT_NAME_NOT_FOUND),
                // Without a type there is no default value, and nothing is said.
                Err(_) if now.default_kind & 0xFF_FFFF == 0 || now.default.is_null() => {}
                Err(_) => {
                    let kind = now.default_kind & 0xFF_FFFF;
                    let entry = Entry {
                        flags: now.flags & !TYPE_CHECK,
                        ..ptr::read(now)
                    };
                    let data = default_of(now);
                    finish(report(&entry, now.name, kind, &data, context, list))?;
                }
            }
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryRegistryValues(
    relative: u32,
    path: *const u16,
    table: *const Entry,
    context: u64,
    environment: *const u16,
) -> Status {
    // SAFETY: the same requirements.
    match unsafe { query(relative, path, table, context, environment) } {
        Ok(()) => Status::SUCCESS,
        Err(status) => status,
    }
}

/// The same: the other one, in Windows, did not check something.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryRegistryValuesEx(
    relative: u32,
    path: *const u16,
    table: *const Entry,
    context: u64,
    environment: *const u16,
) -> Status {
    // SAFETY: the same requirements.
    unsafe { RtlQueryRegistryValues(relative, path, table, context, environment) }
}

// --- All or none ---

/// `RTL_RXACT_CONTEXT`. The pending changes are noted in the key `RXACT` of the root before making
/// them: if the power goes off halfway, whoever opens it later finishes them.
#[repr(C)]
pub struct Changes {
    root: u64,
    own: u64,
    is_valid: u8,
    log: *mut Log,
}

/// `RTL_RXACT_LOG`, followed by the changes.
#[repr(C)]
struct Log {
    count: u32,
    size: u32,
    used: u32,
}

const HEADER: usize = size_of::<Log>();
const LOG_NAME: &str = "Log";
const REMOVE: u32 = 1;
const SET: u32 = 2;
const INVALID_STATE: Status = Status(0xC000_011C);
/// Instead of the operation.
const WITHOUT_KEY: u32 = 0;
const COMMIT_FAILURE: Status = Status(0xC000_011D);
const STATE_CREATED: Status = Status(0x4000_0004);
const COMMIT_NECESSARY: Status = Status(0x8000_0018);

/// A pending change. Each one is noted as its numbers followed by the names and the data.
struct Change<'a> {
    operation: u32,
    kind: u32,
    /// The key, from the root.
    path: Vec<u16>,
    value: Vec<u16>,
    data: &'a [u8],
}

impl<'a> Change<'a> {
    fn write(&self) -> Vec<u8> {
        let sizes = [self.path.len() * 2, self.value.len() * 2, self.data.len()];
        let mut all = Vec::new();
        for number in [self.operation, self.kind] {
            all.extend(number.to_le_bytes());
        }
        all.extend(sizes.iter().flat_map(|&size| (size as u32).to_le_bytes()));
        all.extend(bytes_of(&self.path));
        all.extend(bytes_of(&self.value));
        all.extend(self.data);
        all
    }

    /// The first one, and the rest.
    fn read(from: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let (numbers, mut rest) = from.split_at_checked(20)?;
        let (numbers, _) = numbers.as_chunks();
        let number = |at: usize| u32::from_le_bytes(numbers[at]);
        let mut take = |size: u32| {
            let (part, left) = rest.split_at_checked(size as usize)?;
            rest = left;
            Some(part)
        };
        let change = Self {
            operation: number(0),
            kind: number(1),
            path: units_of(take(number(2))?),
            value: units_of(take(number(3))?),
            data: take(number(4))?,
        };
        Some((change, rest))
    }

    /// Doing it twice is the same as doing it once.
    fn make(&self, root: u64) -> Status {
        const MISSING: Status = Status::OBJECT_NAME_NOT_FOUND;
        const ALL: u32 = 0xF_003F;
        let path = string(&self.path);
        let value = string(&self.value);
        let mut attributes = named(&path);
        attributes.root_directory = root;
        let mut key = 0;
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            let status = match self.operation {
                SET => {
                    let (class, state) = (ptr::null(), ptr::null_mut());
                    NtCreateKey(&mut key, WRITE, &attributes, 0, class, 0, state)
                }
                _ => NtOpenKey(&mut key, ALL, &attributes),
            };
            if status.is_failure() {
                let is_done = self.operation == REMOVE && status == MISSING;
                return if is_done { Status::SUCCESS } else { status };
            }
            let status = match self.operation {
                SET => {
                    let size = self.data.len() as u32;
                    NtSetValueKey(key, &value, 0, self.kind, self.data.as_ptr(), size)
                }
                _ if self.value.is_empty() => NtDeleteKey(key),
                _ => NtDeleteValueKey(key, &value),
            };
            NtClose(key);
            match status {
                MISSING if self.operation == REMOVE => Status::SUCCESS,
                status => status,
            }
        }
    }
}

/// Whether any of them was added without a key.
fn lacks_key(mut left: &[u8]) -> bool {
    while let Some((change, rest)) = Change::read(left) {
        if change.operation == WITHOUT_KEY {
            return true;
        }
        left = rest;
    }
    false
}

/// Makes every noted change.
fn make_all(root: u64, mut left: &[u8]) -> Status {
    while !left.is_empty() {
        let Some((change, rest)) = Change::read(left) else {
            return COMMIT_FAILURE;
        };
        if change.make(root).is_failure() {
            return COMMIT_FAILURE;
        }
        left = rest;
    }
    Status::SUCCESS
}

fn log_name() -> Vec<u16> {
    LOG_NAME.encode_utf16().collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeRXact(
    root: u64,
    commit: u8,
    result: *mut *mut Changes,
) -> Status {
    const CREATED: u32 = 1;
    const ALL: u32 = 0xF_003F;
    let name: Vec<u16> = "RXACT".encode_utf16().collect();
    let name = string(&name);
    let mut attributes = named(&name);
    attributes.root_directory = root;
    let (mut own, mut state) = (0, 0);
    // SAFETY: the caller guarantees the pointer, and the rest is valid during the calls.
    unsafe {
        let status = NtCreateKey(&mut own, ALL, &attributes, 0, ptr::null(), 0, &mut state);
        if status.is_failure() {
            return status;
        }
        let context = RtlAllocateHeap(0, 0, size_of::<Changes>()).cast::<Changes>();
        if context.is_null() {
            NtClose(own);
            return Status::NO_MEMORY;
        }
        context.write(Changes {
            root,
            own,
            is_valid: 1,
            log: ptr::null_mut(),
        });
        *result = context;
        if state == CREATED {
            return STATE_CREATED;
        }
        // Something that was left halfway.
        let log = log_name();
        match read_value(own, &string(&log)) {
            Ok((_, data)) if !data.is_empty() => {
                if commit == 0 {
                    return COMMIT_NECESSARY;
                }
                let status = make_all(root, &data);
                if status == Status::SUCCESS {
                    NtDeleteValueKey(own, &string(&log));
                }
                status
            }
            _ => Status::SUCCESS,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlStartRXact(context: *mut Changes) -> Status {
    const FIRST_SIZE: usize = 0x1000;
    // SAFETY: the caller guarantees it.
    unsafe {
        if !(*context).log.is_null() {
            return INVALID_STATE;
        }
        let log = RtlAllocateHeap(0, 0, FIRST_SIZE).cast::<Log>();
        if log.is_null() {
            return Status::NO_MEMORY;
        }
        log.write(Log {
            count: 0,
            size: FIRST_SIZE as u32,
            used: HEADER as u32,
        });
        (*context).log = log;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAbortRXact(context: *mut Changes) -> Status {
    // SAFETY: the caller guarantees it.
    unsafe {
        if (*context).log.is_null() {
            return INVALID_STATE;
        }
        RtlFreeHeap(0, 0, (*context).log.cast());
        (*context).log = ptr::null_mut();
    }
    Status::SUCCESS
}

/// The path of a key from the root, with something after it.
unsafe fn path_from(root: u64, key: u64, rest: &[u16]) -> Result<Vec<u16>, Status> {
    const SEPARATOR: u16 = b'\\' as u16;
    if key == u64::MAX {
        return Ok(rest.to_vec());
    }
    let (root, key) = (key_name(root)?, key_name(key)?);
    let inner = key
        .strip_prefix(&root[..])
        .ok_or(Status::INVALID_PARAMETER)?;
    let inner = match inner {
        [SEPARATOR, inner @ ..] => inner,
        [] => inner,
        _ => return Err(Status::INVALID_PARAMETER),
    };
    let parts = [inner, rest];
    let parts: Vec<&[u16]> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    Ok(parts.join(&SEPARATOR))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAttributeActionToRXact(
    context: *mut Changes,
    operation: u32,
    path: *const UnicodeString,
    key: u64,
    value: *const UnicodeString,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let context = &mut *context;
        if context.log.is_null() {
            return INVALID_STATE;
        }
        if !matches!(operation, REMOVE | SET) {
            return Status::INVALID_PARAMETER;
        }
        let rest = path.as_ref().map_or(&[][..], units);
        // Without a key nothing is said until it is applied, as in Windows.
        let (operation, path) = match key {
            0 => (WITHOUT_KEY, Vec::new()),
            _ => match path_from(context.root, key, rest) {
                Ok(path) => (operation, path),
                Err(status) => return status,
            },
        };
        let change = Change {
            operation,
            kind,
            path,
            value: value
                .as_ref()
                .map_or(Vec::new(), |name| units(name).to_vec()),
            data: match operation == SET && !data.is_null() {
                true => slice::from_raw_parts(data, size as usize),
                false => &[],
            },
        }
        .write();
        let used = (*context.log).used as usize;
        let needed = used + change.len();
        if needed > (*context.log).size as usize {
            let size = needed.next_power_of_two();
            let new = RtlAllocateHeap(0, 0, size);
            if new.is_null() {
                return Status::NO_MEMORY;
            }
            new.copy_from_nonoverlapping(context.log.cast(), used);
            RtlFreeHeap(0, 0, context.log.cast());
            context.log = new.cast();
            (*context.log).size = size as u32;
        }
        let end = context.log.cast::<u8>().add(used);
        end.copy_from_nonoverlapping(change.as_ptr(), change.len());
        (*context.log).used = needed as u32;
        (*context.log).count += 1;
    }
    Status::SUCCESS
}

/// The one of a key: the value is the one without a name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddActionToRXact(
    context: *mut Changes,
    operation: u32,
    path: *const UnicodeString,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    // SAFETY: the same requirements.
    unsafe {
        let none = ptr::null();
        RtlAddAttributeActionToRXact(context, operation, path, u64::MAX, none, kind, data, size)
    }
}

unsafe fn apply(context: *mut Changes, flush: bool) -> Status {
    const BINARY: u32 = 3;
    // SAFETY: the caller guarantees the pointer.
    unsafe {
        let Changes { root, own, log, .. } = *context;
        if log.is_null() {
            return INVALID_STATE;
        }
        let size = (*log).used as usize - HEADER;
        let data = slice::from_raw_parts(log.cast::<u8>().add(HEADER), size);
        if lacks_key(data) {
            return Status::INVALID_HANDLE;
        }
        let name = log_name();
        let name = string(&name);
        let status = NtSetValueKey(own, &name, 0, BINARY, data.as_ptr(), size as u32);
        if status.is_failure() {
            return status;
        }
        if flush {
            NtFlushKey(own);
        }
        let status = make_all(root, data);
        if status.is_failure() {
            return status;
        }
        NtDeleteValueKey(own, &name);
        if flush {
            NtFlushKey(own);
        }
        RtlAbortRXact(context)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlApplyRXact(context: *mut Changes) -> Status {
    // SAFETY: the same requirements.
    unsafe { apply(context, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlApplyRXactNoFlush(context: *mut Changes) -> Status {
    // SAFETY: the same requirements.
    unsafe { apply(context, false) }
}
