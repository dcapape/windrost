//! Passing an object to another thread of the same program. They all see the same memory, so what
//! is stored is the object itself, with one more reference. No thread acts as an intermediary:
//! whoever receives it calls it directly. It cannot be passed to another program.

use crate::object::{
    Object, Table, UNKNOWN, add_reference, guid, interface, method, query, release,
};
use crate::{E_INVALIDARG, Guid, S_OK};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering::*};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
/// Reading and writing an `IStream` are alike: data, size and how much has been done.
type Transfer = unsafe extern "system" fn(u64, *mut Packet, u32, *mut u32) -> i32;

/// What is written: something to recognize it, the program that did it and the object.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Packet {
    mark: u64,
    process: u64,
    object: u64,
}

/// For another thread of this program.
const IN_PROCESS: u32 = 3;
const MARK: u64 = u64::from_le_bytes(*b"mi-osCOM");

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalInterface(
    stream: u64,
    id: *const u8,
    object: u64,
    context: u32,
    _destination: u64,
    _flags: u32,
) -> i32 {
    const WRITE: usize = 4;
    if stream == 0 || object == 0 || id.is_null() {
        return E_INVALIDARG;
    }
    if context != IN_PROCESS {
        return E_NOTIMPL;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut own = 0;
        let status = method::<Query>(object, 0)(object, id, &mut own);
        if status != S_OK {
            return status;
        }
        let mut packet = Packet {
            mark: MARK,
            process: GetCurrentProcessId() as u64,
            object: own,
        };
        let (size, mut done) = (size_of::<Packet>() as u32, 0);
        let status = method::<Transfer>(stream, WRITE)(stream, &mut packet, size, &mut done);
        if status != S_OK {
            release(own);
        }
        status
    }
}

/// Takes out the stored object, with the reference it had.
unsafe fn take(stream: u64) -> Result<u64, i32> {
    const READ: usize = 3;
    if stream == 0 {
        return Err(E_INVALIDARG);
    }
    let mut packet = Packet::default();
    let (size, mut done) = (size_of::<Packet>() as u32, 0);
    // SAFETY: the caller guarantees it.
    let status = unsafe { method::<Transfer>(stream, READ)(stream, &mut packet, size, &mut done) };
    if status < 0 {
        return Err(status);
    }
    // SAFETY: it has no requirements.
    let process = unsafe { GetCurrentProcessId() } as u64;
    match done == size && packet.mark == MARK && packet.process == process {
        true => Ok(packet.object),
        false => Err(E_UNEXPECTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoUnmarshalInterface(
    stream: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        match take(stream) {
            Ok(object) => {
                let status = method::<Query>(object, 0)(object, id, target);
                release(object);
                status
            }
            Err(status) => status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoReleaseMarshalData(stream: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    match unsafe { take(stream) } {
        Ok(object) => {
            // SAFETY: nobody uses that reference any more.
            unsafe { release(object) };
            S_OK
        }
        Err(status) => status,
    }
}

// --- `IAgileReference` ---

const AGILE_REFERENCE: u128 = 0xC03F6A43_65A4_9818_987E_E0B810D2A6F2;

/// The stored object, which is released with the reference.
struct Kept(u64);

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: this reference is its own.
        unsafe { release(self.0) };
    }
}

static TABLE: Table<4> = Table([
    reference_query as *const (),
    Object::<Kept>::add_reference as *const (),
    Object::<Kept>::release as *const (),
    reference_resolve as *const (),
]);

unsafe extern "system" fn reference_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[AGILE_REFERENCE]) }
}

unsafe extern "system" fn reference_resolve(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let object = Object::<Kept>::at(this).data.0;
        method::<Query>(object, 0)(object, id, target)
    }
}

/// A reference to an object that any thread can use.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetAgileReference(
    _options: i32,
    _id: *const u8,
    object: u64,
    target: *mut u64,
) -> i32 {
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        add_reference(object);
        *target = Object::create(&TABLE, Kept(object));
    }
    S_OK
}

/// What a stored object takes up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetMarshalSizeMax(
    target: *mut u32,
    _id: *const u8,
    object: u64,
    context: u32,
    _destination: u64,
    _flags: u32,
) -> i32 {
    if target.is_null() || object == 0 {
        return E_INVALIDARG;
    }
    if context != IN_PROCESS {
        return E_NOTIMPL;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = size_of::<Packet>() as u32 };
    S_OK
}

type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// An error, in four bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalHresult(stream: u64, mut error: i32) -> i32 {
    let mut done = 0;
    // SAFETY: the caller guarantees it.
    unsafe { method::<Read>(stream, 4)(stream, (&raw mut error).cast(), 4, &mut done) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoUnmarshalHresult(stream: u64, error: *mut i32) -> i32 {
    let mut done = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        match method::<Read>(stream, 3)(stream, error.cast(), 4, &mut done) {
            S_OK if done != 4 => E_UNEXPECTED,
            status => status,
        }
    }
}

// --- `CoCreateFreeThreadedMarshaler` ---

const MARSHAL: u128 = interface(3);
/// The class of whoever does it, which in Windows is also from the library.
const IN_PROCESS_CLASS: u128 = interface(0x33A);

/// It goes inside another object to say that it can be used from any thread. It has its own
/// `IUnknown`, for that other one, and that of `IMarshal`, which is the other one's.
#[repr(C)]
struct Marshaler {
    own: &'static Table<3>,
    marshal: &'static Table<9>,
    references: AtomicU32,
    /// The outer object, or itself if there is none.
    outer: u64,
}

static OWN: Table<3> = Table([
    own_query as *const (),
    own_add as *const (),
    own_release as *const (),
]);

static OF_MARSHAL: Table<9> = Table([
    outer_query as *const (),
    outer_add as *const (),
    outer_release as *const (),
    marshal_class as *const (),
    marshal_size as *const (),
    marshal_write as *const (),
    marshal_read as *const (),
    marshal_release as *const (),
    marshal_disconnect as *const (),
]);

const STEP: u64 = 8;

unsafe extern "system" fn own_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = match guid(id) {
            UNKNOWN => this,
            MARSHAL => this + STEP,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        // Each one counts in its own.
        add_reference(*target);
    }
    S_OK
}

unsafe extern "system" fn own_add(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    let marshaler = unsafe { &*(this as *const Marshaler) };
    marshaler.references.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn own_release(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    let left = unsafe { &*(this as *const Marshaler) }
        .references
        .fetch_sub(1, AcqRel)
        - 1;
    if left == 0 {
        // SAFETY: it was the last reference.
        drop(unsafe { Box::from_raw(this as *mut Marshaler) });
    }
    left
}

unsafe fn outer(this: u64) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { (*((this - STEP) as *const Marshaler)).outer }
}

type Count = unsafe extern "system" fn(u64) -> u32;

unsafe extern "system" fn outer_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { method::<Query>(outer(this), 0)(outer(this), id, target) }
}

unsafe extern "system" fn outer_add(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { method::<Count>(outer(this), 1)(outer(this)) }
}

unsafe extern "system" fn outer_release(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { method::<Count>(outer(this), 2)(outer(this)) }
}

unsafe extern "system" fn marshal_class(
    _: u64,
    _id: u64,
    _object: u64,
    context: u32,
    _destination: u64,
    _flags: u32,
    target: *mut Guid,
) -> i32 {
    if context != IN_PROCESS {
        return E_NOTIMPL;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = IN_PROCESS_CLASS.into() };
    S_OK
}

unsafe extern "system" fn marshal_size(
    _: u64,
    id: *const u8,
    object: u64,
    context: u32,
    destination: u64,
    flags: u32,
    target: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CoGetMarshalSizeMax(target, id, object, context, destination, flags) }
}

unsafe extern "system" fn marshal_write(
    _: u64,
    stream: u64,
    id: *const u8,
    object: u64,
    context: u32,
    destination: u64,
    flags: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CoMarshalInterface(stream, id, object, context, destination, flags) }
}

unsafe extern "system" fn marshal_read(
    _: u64,
    stream: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CoUnmarshalInterface(stream, id, target) }
}

unsafe extern "system" fn marshal_release(_: u64, stream: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { CoReleaseMarshalData(stream) }
}

extern "system" fn marshal_disconnect(_: u64, _reserved: u32) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateFreeThreadedMarshaler(outer: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let new = Box::into_raw(Box::new(Marshaler {
        own: &OWN,
        marshal: &OF_MARSHAL,
        references: AtomicU32::new(1),
        outer,
    }));
    // SAFETY: it is new, and nobody else has it yet.
    unsafe {
        if outer == 0 {
            (*new).outer = new as u64;
        }
        *target = new as u64;
    }
    S_OK
}
