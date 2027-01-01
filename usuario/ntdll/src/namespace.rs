//! The folders where the names of the objects are, the links between them, the private namespaces
//! and the objects that are only for waiting for each other or setting memory aside.

use crate::bridge::is_key;
use crate::heap::{RtlAllocateHeap, RtlFreeHeap};
use crate::path::units;
use crate::syscalls::{
    NtCreateExtra, NtObjectControl, NtOpenNamedObject, NtQueryStateOfObject, NtSetIoCompletion,
};
use alloc::vec;
use alloc::vec::Vec;
use comun::nt::{IoStatus, ObjectAttributes, Status, UnicodeString, control, object, state};
use core::{ptr, slice};

const OPEN_IF: u32 = 0x80;

fn units_of(data: &[u8]) -> Vec<u16> {
    let (units, _) = data.as_chunks();
    units.iter().map(|&unit| u16::from_le_bytes(unit)).collect()
}

/// A text of the kernel about an object.
fn text(operation: u32, handle: u64, index: u64) -> Result<Vec<u16>, Status> {
    let mut found = vec![0_u8; 512];
    loop {
        let mut needed = 0_u32;
        let (at, size) = (found.as_mut_ptr() as u64, found.len() as u64);
        let needed_at = &raw mut needed as u64;
        // SAFETY: the kernel does not write beyond that size.
        let status = unsafe { NtObjectControl(operation, handle, index, at, size, needed_at) };
        if status == Status::INFO_LENGTH_MISMATCH && needed as usize > found.len() {
            found.resize(needed as usize, 0);
            continue;
        }
        // The end of a list is not a failure, but a warning.
        if status != Status::SUCCESS {
            return Err(status);
        }
        found.truncate(needed as usize);
        return Ok(units_of(&found));
    }
}

unsafe fn create(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    kind: u32,
    data: &[u8],
) -> Status {
    let (at, size) = (data.as_ptr(), data.len() as u32);
    unsafe { NtCreateExtra(target, access, attributes, kind, at, size) }
}

macro_rules! openers {
    ($($name:ident = $kind:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut u64,
            access: u32,
            attributes: *const ObjectAttributes,
        ) -> Status {
            unsafe { NtOpenNamedObject(target, access, attributes, object::$kind) }
        }
    )* };
}

openers! {
    NtOpenDirectoryObject = DIRECTORY;
    NtOpenSymbolicLinkObject = SYMBOLIC_LINK;
    NtOpenKeyedEvent = KEYED_EVENT;
}

// --- Folders and links ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateDirectoryObject(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe { create(target, access, attributes, object::DIRECTORY, &[]) }
}

/// Several `OBJECT_DIRECTORY_INFORMATION`, each one with a name and its type, up to an empty one,
/// and then the texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryDirectoryObject(
    folder: u64,
    target: *mut UnicodeString,
    size: u32,
    is_single: u8,
    restarts: u8,
    context: *mut u32,
    needed: *mut u32,
) -> Status {
    const MORE_ENTRIES: Status = Status(0x105);
    const ENTRY: usize = 2 * size_of::<UnicodeString>();
    if context.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let first = if restarts != 0 {
        0
    } else {
        unsafe { *context }
    };
    let mut found: Vec<Vec<u16>> = Vec::new();
    // The empty one of the end is also counted.
    let mut used = ENTRY;
    let end = loop {
        let index = first as u64 + found.len() as u64;
        let mut entry = match text(control::LIST_DIRECTORY, folder, index) {
            Ok(entry) => entry,
            Err(status) => break status,
        };
        // The name already ends in a zero, and the type needs its own.
        entry.push(0);
        let more = ENTRY + entry.len() * 2;
        if used + more > size as usize {
            if found.is_empty() {
                used += more;
                break Status::BUFFER_TOO_SMALL;
            }
            break MORE_ENTRIES;
        }
        used += more;
        found.push(entry);
        if is_single != 0 {
            break Status::SUCCESS;
        }
    };
    if !needed.is_null() {
        unsafe { *needed = used as u32 };
    }
    match end {
        Status::NO_MORE_ENTRIES if !found.is_empty() => {}
        MORE_ENTRIES | Status::SUCCESS => {}
        error => return error,
    }
    // SAFETY: everything fits, as has been measured.
    unsafe {
        let mut texts = target.add(2 * (found.len() + 1)).cast::<u16>();
        for (index, entry) in found.iter().enumerate() {
            let name = entry.iter().position(|&unit| unit == 0).unwrap_or_default();
            texts.copy_from_nonoverlapping(entry.as_ptr(), entry.len());
            let kind = entry.len() - name - 2;
            for (place, start, length) in [(0, 0, name), (1, name + 1, kind)] {
                *target.add(2 * index + place) = UnicodeString {
                    length: length as u16 * 2,
                    maximum_length: length as u16 * 2 + 2,
                    buffer: texts.add(start),
                };
            }
            texts = texts.add(entry.len());
        }
        target.add(2 * found.len()).write_bytes(0, 2);
        *context = first + found.len() as u32;
    }
    match end {
        MORE_ENTRIES => MORE_ENTRIES,
        _ => Status::SUCCESS,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateSymbolicLinkObject(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    leads_to: *const UnicodeString,
) -> Status {
    if leads_to.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let found = unsafe { units(&*leads_to) };
    let data: Vec<u8> = found.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    unsafe { create(target, access, attributes, object::SYMBOLIC_LINK, &data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySymbolicLinkObject(
    link: u64,
    target: *mut UnicodeString,
    needed: *mut u32,
) -> Status {
    let found = match text(control::READ_LINK, link, 0) {
        Ok(found) => found,
        Err(status) => return status,
    };
    let size = found.len() * 2;
    unsafe {
        if !needed.is_null() {
            *needed = size as u32 + 2;
        }
        let room = (*target).maximum_length as usize;
        if room < size {
            return Status::BUFFER_TOO_SMALL;
        }
        let buffer = (*target).buffer;
        buffer.copy_from_nonoverlapping(found.as_ptr(), found.len());
        if room >= size + 2 {
            *buffer.add(found.len()) = 0;
        }
        (*target).length = size as u16;
    }
    Status::SUCCESS
}

/// Its name stays even if nobody has it open.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMakePermanentObject(handle: u64) -> Status {
    unsafe { NtObjectControl(control::MAKE_PERMANENT, handle, 1, 0, 0, 0) }
}

/// Its name disappears when the last one is closed, as usual.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMakeTemporaryObject(handle: u64) -> Status {
    unsafe { NtObjectControl(control::MAKE_PERMANENT, handle, 0, 0, 0, 0) }
}

// --- Private namespaces ---

/// `OBJECT_BOUNDARY_DESCRIPTOR`: a name and who can enter, one after another.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Boundary {
    version: u32,
    items: u32,
    size: u32,
    flags: u32,
}

const NAME: u32 = 1;
const GROUP: u32 = 2;
const LEVEL: u32 = 3;

unsafe fn whole<'a>(descriptor: *const Boundary) -> &'a [u8] {
    match unsafe { descriptor.as_ref() } {
        Some(header) => unsafe { slice::from_raw_parts(descriptor.cast(), header.size as usize) },
        None => &[],
    }
}

/// The same one with one more entry, in a new block.
fn extended(before: &[u8], flags: u32, kind: u32, data: &[u8]) -> *mut Boundary {
    const HEADER: usize = size_of::<Boundary>();
    let start = before.len().max(HEADER);
    let size = (start + 8 + data.len()).next_multiple_of(8);
    // SAFETY: the block has that size.
    unsafe {
        let new = RtlAllocateHeap(comun::user::process_heap(), 0, size);
        if new.is_null() {
            return ptr::null_mut();
        }
        new.write_bytes(0, size);
        new.copy_from_nonoverlapping(before.as_ptr(), before.len());
        let header = new.cast::<Boundary>();
        if before.is_empty() {
            (*header).version = 1;
            (*header).flags = flags;
        }
        (*header).items += 1;
        (*header).size = size as u32;
        let entry = new.add(start);
        *entry.cast::<[u32; 2]>() = [kind, (size - start) as u32];
        entry
            .add(8)
            .copy_from_nonoverlapping(data.as_ptr(), data.len());
        header
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateBoundaryDescriptor(
    name: *const UnicodeString,
    flags: u32,
) -> *mut Boundary {
    const WITH_PACKAGE: u32 = 1;
    if name.is_null() || flags & !WITH_PACKAGE != 0 {
        return ptr::null_mut();
    }
    let name = unsafe { units(&*name) };
    if name.is_empty() {
        return ptr::null_mut();
    }
    let data: Vec<u8> = name.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    // The programs here do not belong to any package, so there is none to add.
    extended(&[], flags, NAME, &data)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteBoundaryDescriptor(descriptor: *mut Boundary) {
    unsafe { RtlFreeHeap(comun::user::process_heap(), 0, descriptor.cast()) };
}

unsafe fn add(place: *mut *mut Boundary, sid: *const u8, is_level: bool) -> Status {
    const INVALID_SID: Status = Status(0xC000_0078);
    if place.is_null() || unsafe { *place }.is_null() || sid.is_null() {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees that it is a whole identifier.
    let sid = unsafe {
        let numbers = *sid.add(1) as usize;
        slice::from_raw_parts(sid, 8 + 4 * numbers)
    };
    let Some(sid) = comun::access::sid(sid) else {
        return INVALID_SID;
    };
    if is_level != comun::access::level_of(sid).is_some() {
        return INVALID_SID;
    }
    let kind = if is_level { LEVEL } else { GROUP };
    unsafe {
        let before = *place;
        let new = extended(whole(before), 0, kind, sid);
        if new.is_null() {
            return Status::NO_MEMORY;
        }
        *place = new;
        RtlDeleteBoundaryDescriptor(before);
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddSIDToBoundaryDescriptor(
    descriptor: *mut *mut Boundary,
    sid: *const u8,
) -> Status {
    unsafe { add(descriptor, sid, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddIntegrityLabelToBoundaryDescriptor(
    descriptor: *mut *mut Boundary,
    sid: *const u8,
) -> Status {
    unsafe { add(descriptor, sid, true) }
}

unsafe fn enter(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    descriptor: *const Boundary,
    creates: bool,
) -> Status {
    // SAFETY: the caller guarantees the pointers.
    let given = unsafe { attributes.as_ref() }.map_or(0, |given| given.attributes);
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: ptr::null(),
        attributes: given & !OPEN_IF | if creates { OPEN_IF } else { 0 },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let data = unsafe { whole(descriptor) };
    unsafe { create(target, access, &attributes, object::NAMESPACE, data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreatePrivateNamespace(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    descriptor: *const Boundary,
) -> Status {
    unsafe { enter(target, access, attributes, descriptor, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenPrivateNamespace(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    descriptor: *const Boundary,
) -> Status {
    unsafe { enter(target, access, attributes, descriptor, false) }
}

/// Nobody else can enter, nor find what is inside. Those that have something open keep it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeletePrivateNamespace(namespace: u64) -> Status {
    unsafe { NtObjectControl(control::DELETE_NAMESPACE, namespace, 0, 0, 0, 0) }
}

// --- Keyed events ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateKeyedEvent(
    target: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    flags: u32,
) -> Status {
    match flags {
        0 => unsafe { create(target, access, attributes, object::KEYED_EVENT, &[]) },
        _ => Status::INVALID_PARAMETER,
    }
}

unsafe fn meet(event: u64, key: u64, options: u64, timeout: *const i64) -> Status {
    if key & 1 != 0 {
        return Status(0xC000_00EF); // STATUS_INVALID_PARAMETER_1
    }
    unsafe { NtObjectControl(control::MEET, event, key, options, timeout as u64, 0) }
}

fn alertable(answer: u8) -> u64 {
    if answer != 0 { 2 } else { 0 }
}

/// Without an event, it uses the one that every program has.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForKeyedEvent(
    event: u64,
    key: u64,
    is_alertable: u8,
    timeout: *const i64,
) -> Status {
    unsafe { meet(event, key, alertable(is_alertable), timeout) }
}

/// It does not return until someone has waited.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtReleaseKeyedEvent(
    event: u64,
    key: u64,
    is_alertable: u8,
    timeout: *const i64,
) -> Status {
    unsafe { meet(event, key, 1 | alertable(is_alertable), timeout) }
}

// --- Reserves ---

/// So that a notice does not fail for lack of memory: to call a function in a thread, or to post
/// to a completion port.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAllocateReserveObject(
    target: *mut u64,
    attributes: *const ObjectAttributes,
    kind: u32,
) -> Status {
    const EVERYTHING: u32 = 0xF_0003;
    match kind {
        0 | 1 => unsafe {
            create(
                target,
                EVERYTHING,
                attributes,
                object::RESERVE,
                &[kind as u8],
            )
        },
        _ => Status::INVALID_PARAMETER,
    }
}

/// Whether a handle is of an object of that type.
pub fn check_type(handle: u64, wanted: &str) -> Status {
    if is_key(handle) {
        return Status::OBJECT_TYPE_MISMATCH;
    }
    let (mut numbers, mut found, mut needed) = ([0; 4], [0_u8; 128], 0);
    // SAFETY: the kernel does not write beyond that size.
    let status = unsafe {
        let (at, size) = (found.as_mut_ptr(), found.len() as u32);
        NtQueryStateOfObject(handle, state::TYPE, &mut numbers, at, size, &mut needed)
    };
    if status.is_failure() {
        return status;
    }
    let found = found.get(..needed as usize).unwrap_or_default();
    match units_of(found).iter().copied().eq(wanted.encode_utf16()) {
        true => Status::SUCCESS,
        false => Status::OBJECT_TYPE_MISMATCH,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetIoCompletionEx(
    port: u64,
    reserve: u64,
    key: u64,
    context: u64,
    status: u32,
    information: u64,
) -> Status {
    match check_type(reserve, "IoCompletionReserve") {
        Status::SUCCESS => unsafe { NtSetIoCompletion(port, key, context, status, information) },
        error => error,
    }
}

/// The threads of the pool here are made by `ntdll`, and nobody can create one of these objects:
/// whatever the handle is, it is of something else.
#[unsafe(no_mangle)]
pub extern "system" fn NtWorkerFactoryWorkerReady(factory: u64) -> Status {
    check_type(factory, "TpWorkerFactory")
}

/// A place where anyone leaves messages and this program reads them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateMailslotFile(
    handle: *mut u64,
    _access: u32,
    attributes: *const ObjectAttributes,
    io: *mut IoStatus,
    options: u32,
    capacity: u32,
    largest: u32,
    timeout: *const i64,
) -> Status {
    let last = options as u64 | (capacity as u64) << 32;
    let place = attributes as u64;
    unsafe {
        let status = NtObjectControl(
            control::CREATE_MAILSLOT,
            handle as u64,
            place,
            largest as u64,
            timeout as u64,
            last,
        );
        if status.is_success() && !io.is_null() {
            *io = IoStatus {
                status: 0,
                information: comun::nt::file::CREATED,
            };
        }
        status
    }
}
