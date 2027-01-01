//! `WDFMEMORY`, and what is made with it: the lists of pieces of the same size, the texts and the
//! collections.

use crate::locks::Guarded;
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ptr::null_mut;

/// Who has to free it.
enum Owner {
    Here,
    /// The driver, or the request that it is of.
    Other,
    /// It is of a program, and was made to stay in its place.
    Locked(*mut Mdl),
}

pub struct Memory {
    address: Cell<*mut u8>,
    size: Cell<usize>,
    owner: Owner,
}

impl Body for Memory {
    const KIND: Kind = Kind::Memory;

    unsafe fn dispose(&self, _: Handle) {
        if let Owner::Locked(mdl) = self.owner {
            MmUnlockPages(mdl);
            IoFreeMdl(mdl);
        }
    }
}

impl Drop for Memory {
    /// The driver can use it until nobody refers to it.
    fn drop(&mut self) {
        if let Owner::Here = self.owner {
            // SAFETY: it was allocated in `allocate`, and nobody has it any more.
            unsafe { ExFreePoolWithTag(self.address.get(), crate::TAG) };
        }
    }
}

impl Memory {
    pub fn borrowed(address: *mut u8, size: usize) -> Self {
        Self {
            address: Cell::new(address),
            size: Cell::new(size),
            owner: Owner::Other,
        }
    }

    pub fn locked(address: *mut u8, size: usize, mdl: *mut Mdl) -> Self {
        Self {
            address: Cell::new(address),
            size: Cell::new(size),
            owner: Owner::Locked(mdl),
        }
    }

    pub unsafe fn allocate(size: usize, tag: u32) -> Result<Self> {
        let tag = if tag == 0 { crate::TAG } else { tag };
        let address = ExAllocatePoolWithTag(NON_PAGED, size.max(1), tag);
        if address.is_null() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        Ok(Self {
            address: Cell::new(address),
            size: Cell::new(size),
            owner: Owner::Here,
        })
    }
}

/// Where a part of a memory object is (`WDFMEMORY_OFFSET`).
#[repr(C)]
pub struct Offset {
    start: usize,
    length: usize,
}

impl Offset {
    pub fn new(start: usize, length: usize) -> Self {
        Self { start, length }
    }

    pub fn start(&self) -> usize {
        self.start
    }
}

pub unsafe fn part(memory: Handle, offset: *const Offset) -> Result<(*mut u8, usize)> {
    let own = body::<Memory>(memory);
    let (address, size) = (own.address.get(), own.size.get());
    if offset.is_null() {
        return Ok((address, size));
    }
    let Offset { start, length } = offset.read();
    let left = size.checked_sub(start).ok_or(INVALID_PARAMETER)?;
    let length = if length == 0 { left } else { length };
    if length > left {
        return Err(INTEGER_OVERFLOW);
    }
    Ok((address.add(start), length))
}

const INTEGER_OVERFLOW: i32 = 0xC000_0095_u32 as i32;

/// `WDF_MEMORY_DESCRIPTOR`.
#[repr(C)]
pub struct Descriptor {
    kind: u32,
    first: u64,
    second: u64,
}

pub unsafe fn described(descriptor: *const Descriptor) -> Result<(*mut u8, usize)> {
    const BUFFER: u32 = 1;
    const MDL: u32 = 2;
    const MEMORY: u32 = 3;
    if descriptor.is_null() {
        return Ok((null_mut(), 0));
    }
    let Descriptor {
        kind,
        first,
        second,
    } = descriptor.read();
    match kind {
        BUFFER => Ok((first as *mut u8, second as u32 as usize)),
        MDL => {
            let address = Mdl::system_address(first as *mut Mdl);
            if address.is_null() {
                return Err(INSUFFICIENT_RESOURCES);
            }
            Ok((address, second as u32 as usize))
        }
        MEMORY => part(first as Handle, second as *const Offset),
        _ => Err(INVALID_PARAMETER),
    }
}

pub unsafe extern "win64" fn create(
    globals: Handle,
    settings: *const Settings,
    _pool: u32,
    tag: u32,
    size: usize,
    result: *mut Handle,
    buffer: *mut *mut u8,
) -> i32 {
    if size == 0 {
        return INVALID_PARAMETER;
    }
    let memory = match Memory::allocate(size, tag) {
        Ok(memory) => memory,
        Err(error) => return error,
    };
    let address = memory.address.get();
    let status = object::create_into(globals, settings, memory, result);
    if is_good(status) && !buffer.is_null() {
        *buffer = address;
    }
    status
}

/// A copy of something, for the functions that answer with one.
pub unsafe fn copy_into(
    globals: Handle,
    settings: *const Settings,
    data: &[u8],
    result: *mut Handle,
) -> i32 {
    let mut buffer = null_mut();
    let status = create(
        globals,
        settings,
        0,
        0,
        data.len().max(1),
        result,
        &mut buffer,
    );
    if is_good(status) {
        buffer.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    status
}

pub unsafe extern "win64" fn create_borrowed(
    globals: Handle,
    settings: *const Settings,
    buffer: *mut u8,
    size: usize,
    result: *mut Handle,
) -> i32 {
    if buffer.is_null() || size == 0 {
        return INVALID_PARAMETER;
    }
    object::create_into(globals, settings, Memory::borrowed(buffer, size), result)
}

pub unsafe extern "win64" fn get(_: Handle, memory: Handle, size: *mut usize) -> *mut u8 {
    let own = body::<Memory>(memory);
    if !size.is_null() {
        *size = own.size.get();
    }
    own.address.get()
}

/// Only for those that were made with memory of the driver.
pub unsafe extern "win64" fn assign(
    _: Handle,
    memory: Handle,
    buffer: *mut u8,
    size: usize,
) -> i32 {
    let own = body::<Memory>(memory);
    if !matches!(own.owner, Owner::Other) || buffer.is_null() || size == 0 {
        return INVALID_PARAMETER;
    }
    own.address.set(buffer);
    own.size.set(size);
    SUCCESS
}

unsafe fn within(memory: Handle, offset: usize, size: usize) -> Result<*mut u8> {
    let own = body::<Memory>(memory);
    let end = offset.checked_add(size).ok_or(INVALID_PARAMETER)?;
    if size == 0 {
        return Err(INVALID_PARAMETER);
    }
    if end > own.size.get() {
        return Err(BUFFER_TOO_SMALL);
    }
    Ok(own.address.get().add(offset))
}

pub unsafe extern "win64" fn copy_out(
    _: Handle,
    memory: Handle,
    offset: usize,
    buffer: *mut u8,
    size: usize,
) -> i32 {
    match within(memory, offset, size) {
        Ok(source) => {
            source.copy_to(buffer, size);
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn copy_in(
    _: Handle,
    memory: Handle,
    offset: usize,
    buffer: *const u8,
    size: usize,
) -> i32 {
    match within(memory, offset, size) {
        Ok(target) => {
            buffer.copy_to(target, size);
            SUCCESS
        }
        Err(error) => error,
    }
}

// `WDFLOOKASIDE`: the pool of the kernel is already quick for those of the same size.

struct Lookaside {
    size: usize,
    tag: u32,
    settings: Settings,
}

impl Body for Lookaside {
    const KIND: Kind = Kind::Lookaside;
}

pub unsafe extern "win64" fn create_lookaside(
    globals: Handle,
    settings: *const Settings,
    size: usize,
    _pool: u32,
    memory_settings: *const Settings,
    tag: u32,
    result: *mut Handle,
) -> i32 {
    if size == 0 {
        return INVALID_PARAMETER;
    }
    let own = Lookaside {
        size,
        tag,
        settings: Settings::of(memory_settings),
    };
    object::create_into(globals, settings, own, result)
}

pub unsafe extern "win64" fn from_lookaside(
    globals: Handle,
    lookaside: Handle,
    result: *mut Handle,
) -> i32 {
    let own = body::<Lookaside>(lookaside);
    create(
        globals,
        &own.settings,
        0,
        own.tag,
        own.size,
        result,
        null_mut(),
    )
}

// `WDFSTRING`.

struct Text {
    /// With its null.
    units: UnsafeCell<Vec<u16>>,
}

impl Body for Text {
    const KIND: Kind = Kind::Text;
}

pub unsafe extern "win64" fn create_text(
    globals: Handle,
    text: *const UnicodeString,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let units = UnsafeCell::new(UnicodeString::copy(text));
    object::create_into(globals, settings, Text { units }, result)
}

pub unsafe extern "win64" fn get_text(_: Handle, text: Handle, target: *mut UnicodeString) {
    *target = UnicodeString::of(&*body::<Text>(text).units.get());
}

/// Puts another one, which ends in a null.
pub unsafe fn set_text(text: Handle, units: &[u16]) -> i32 {
    *body::<Text>(text).units.get() = units.to_vec();
    SUCCESS
}

// `WDFCOLLECTION`.

struct Collection {
    all: Guarded<Vec<Handle>>,
}

impl Body for Collection {
    const KIND: Kind = Kind::Collection;

    unsafe fn dispose(&self, _: Handle) {
        let all = core::mem::take(&mut *self.all.lock());
        for one in all {
            object::leave(one);
        }
    }
}

pub unsafe extern "win64" fn create_collection(
    globals: Handle,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let all = Guarded::new(Vec::new());
    object::create_into(globals, settings, Collection { all }, result)
}

pub unsafe extern "win64" fn count(_: Handle, collection: Handle) -> u32 {
    body::<Collection>(collection).all.lock().len() as u32
}

pub unsafe extern "win64" fn add(_: Handle, collection: Handle, object: Handle) -> i32 {
    object::kind(object);
    object::refer(object);
    body::<Collection>(collection).all.lock().push(object);
    SUCCESS
}

pub unsafe extern "win64" fn remove(_: Handle, collection: Handle, object: Handle) {
    let found = {
        let mut all = body::<Collection>(collection).all.lock();
        let at = all.iter().position(|&one| one == object);
        at.map(|at| all.remove(at))
    };
    if let Some(found) = found {
        object::leave(found);
    }
}

pub unsafe extern "win64" fn remove_at(_: Handle, collection: Handle, at: u32) {
    let found = {
        let mut all = body::<Collection>(collection).all.lock();
        ((at as usize) < all.len()).then(|| all.remove(at as usize))
    };
    if let Some(found) = found {
        object::leave(found);
    }
}

pub unsafe extern "win64" fn item(_: Handle, collection: Handle, at: u32) -> Handle {
    let all = body::<Collection>(collection).all.lock();
    all.get(at as usize).copied().unwrap_or(null_mut())
}

pub unsafe extern "win64" fn first(globals: Handle, collection: Handle) -> Handle {
    item(globals, collection, 0)
}

pub unsafe extern "win64" fn last(_: Handle, collection: Handle) -> Handle {
    let all = body::<Collection>(collection).all.lock();
    all.last().copied().unwrap_or(null_mut())
}
