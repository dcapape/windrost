//! What the drivers of devices need of the memory: their registers, memory in a row, and what the
//! devices read and write on their own (DMA). On these computers the devices see the same addresses
//! as the memory has, and what the processor has in its cache: the only thing to be careful with is
//! how far each one reaches.

use super::layout::{DeviceObject, Irp, Mdl};
use super::{dispatcher, memory, pnp};
use crate::arch::cpu::DISPATCH_LEVEL;
use crate::memory::paging::{self, NO_CACHE, NO_EXECUTE, WRITE, WRITE_COMBINING};
use crate::memory::{DRIVERS_IO_BASE, PAGE_SIZE, frames, phys_to_virt};
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

// Registers.

/// How many pages each one has, by where it is.
static MAPPED: SpinLock<BTreeMap<u64, u64>> = SpinLock::new(BTreeMap::new());

fn map(start: u64, size: usize, flags: u64) -> u64 {
    /// They are not used twice, so nobody reaches another device with an old address.
    static NEXT: AtomicU64 = AtomicU64::new(DRIVERS_IO_BASE);
    if size == 0 || start.checked_add(size as u64).is_none() {
        return 0;
    }
    let within = start % PAGE_SIZE;
    let pages = (within + size as u64).div_ceil(PAGE_SIZE);
    // One free page between them, for whoever goes too far.
    let place = NEXT.fetch_add((pages + 1) * PAGE_SIZE, Relaxed);
    for page in 0..pages {
        let at = page * PAGE_SIZE;
        let root = paging::kernel_root();
        if paging::map(root, place + at, start - within + at, flags | NO_EXECUTE).is_err() {
            unmap_pages(place, page);
            return 0;
        }
    }
    MAPPED.lock().insert(place, pages);
    place + within
}

fn unmap_pages(place: u64, pages: u64) {
    for page in 0..pages {
        // SAFETY: the driver has finished with it. The frame is that of the device.
        unsafe { paging::unmap(paging::kernel_root(), place + page * PAGE_SIZE) };
    }
}

/// `MmMapIoSpace`.
pub extern "win64" fn map_io(start: u64, size: usize, cache: u32) -> u64 {
    const CACHED: u32 = 1;
    const COMBINED: u32 = 2;
    let kind = match cache {
        CACHED => 0,
        COMBINED => WRITE_COMBINING,
        _ => NO_CACHE,
    };
    map(start, size, WRITE | kind)
}

/// `MmMapIoSpaceEx`, with the protections of the pages of a program.
pub extern "win64" fn map_io_protected(start: u64, size: usize, protection: u32) -> u64 {
    const READ_ONLY: u32 = 0x02;
    const READ_WRITE: u32 = 0x04;
    const PAGE_NO_CACHE: u32 = 0x200;
    const PAGE_COMBINED: u32 = 0x400;
    let access = match protection & 0xFF {
        READ_ONLY => 0,
        READ_WRITE => WRITE,
        _ => return 0,
    };
    let kind = match protection & (PAGE_NO_CACHE | PAGE_COMBINED) {
        0 => 0,
        PAGE_COMBINED => WRITE_COMBINING,
        _ => NO_CACHE,
    };
    map(start, size, access | kind)
}

pub extern "win64" fn unmap_io(address: u64, _size: usize) {
    let place = address & !(PAGE_SIZE - 1);
    let pages = MAPPED.lock().remove(&place);
    unmap_pages(place, pages.unwrap_or(0));
}

// Memory in a row.

/// How many frames each one has, by its address.
static TOGETHER: SpinLock<BTreeMap<u64, usize>> = SpinLock::new(BTreeMap::new());

/// `last`: the highest address that will do.
fn together(size: usize, first: u64, last: u64, boundary: u64) -> *mut u8 {
    let count = size.div_ceil(PAGE_SIZE as usize);
    if count == 0 {
        return null_mut();
    }
    let Ok(frame) = frames::allocate_within(count, first..last.saturating_add(1), boundary) else {
        return null_mut();
    };
    let address: *mut u8 = phys_to_virt(frame);
    TOGETHER.lock().insert(address as u64, count);
    address
}

pub extern "win64" fn allocate_together(size: usize, last: u64) -> *mut u8 {
    together(size, 0, last, 0)
}

pub extern "win64" fn allocate_together_cached(
    size: usize,
    first: u64,
    last: u64,
    boundary: u64,
    _cache: u32,
) -> *mut u8 {
    together(size, first, last, boundary)
}

pub extern "win64" fn free_together(address: *mut u8) {
    let count = TOGETHER.lock().remove(&(address as u64));
    if let Some(count) = count {
        // SAFETY: the driver has finished with it.
        unsafe { frames::free_together(physical(address), count) };
    }
}

pub extern "win64" fn free_together_cached(address: *mut u8, _size: usize, _cache: u32) {
    free_together(address);
}

/// Only for what `together` gives.
fn physical(address: *mut u8) -> u64 {
    address as u64 - phys_to_virt::<u8>(0) as u64
}

// What the devices touch on their own.

/// `DEVICE_DESCRIPTION`, of which only the first two versions are known.
#[repr(C)]
pub struct Description {
    version: u32,
    is_master: u8,
    scatters: u8,
    on_demand: u8,
    repeats: u8,
    is_32_bit: u8,
    ignores_count: u8,
    reserved: u8,
    is_64_bit: u8,
    bus: u32,
    channel: u32,
    interface: u32,
    width: u32,
    speed: u32,
    maximum: u32,
    port: u32,
}

/// `DMA_ADAPTER`, and after it, what only the kernel knows.
#[repr(C)]
pub struct Adapter {
    version: u16,
    size: u16,
    operations: *const Operations,
    /// Where it no longer reaches.
    limit: u64,
    /// It takes the memory in pieces.
    scatters: bool,
}

type Control = unsafe extern "win64" fn(*mut DeviceObject, *mut Irp, *mut Registers, u64) -> u32;
type Scattered = unsafe extern "win64" fn(*mut DeviceObject, *mut Irp, *mut Pieces, u64);

/// `DMA_OPERATIONS`.
#[repr(C)]
struct Operations {
    size: u32,
    put: extern "win64" fn(*mut Adapter),
    allocate_common: unsafe extern "win64" fn(*mut Adapter, u32, *mut u64, u8) -> *mut u8,
    free_common: extern "win64" fn(*mut Adapter, u32, u64, *mut u8, u8),
    allocate_channel:
        unsafe extern "win64" fn(*mut Adapter, *mut DeviceObject, u32, Control, u64) -> Status,
    flush: unsafe extern "win64" fn(*mut Adapter, *mut Mdl, *mut Registers, u64, u32, u8) -> u8,
    free_channel: extern "win64" fn(*mut Adapter),
    free_registers: unsafe extern "win64" fn(*mut Adapter, *mut Registers, u32),
    transfer:
        unsafe extern "win64" fn(*mut Adapter, *mut Mdl, *mut Registers, u64, *mut u32, u8) -> u64,
    alignment: extern "win64" fn(*mut Adapter) -> u32,
    counter: extern "win64" fn(*mut Adapter) -> u32,
    scatter: unsafe extern "win64" fn(
        *mut Adapter,
        *mut DeviceObject,
        *mut Mdl,
        u64,
        u32,
        Scattered,
        u64,
        u8,
    ) -> Status,
    gather: unsafe extern "win64" fn(*mut Adapter, *mut Pieces, u8),
    measure:
        unsafe extern "win64" fn(*mut Adapter, *mut Mdl, u64, u32, *mut u32, *mut u32) -> Status,
    scatter_into: unsafe extern "win64" fn(
        *mut Adapter,
        *mut DeviceObject,
        *mut Mdl,
        u64,
        u32,
        Scattered,
        u64,
        u8,
        *mut Pieces,
        u32,
    ) -> Status,
    describe: extern "win64" fn(*mut Adapter, *mut Pieces, *mut Mdl, *mut *mut Mdl) -> Status,
}

static OPERATIONS: Operations = Operations {
    size: size_of::<Operations>() as u32,
    put,
    allocate_common,
    free_common,
    allocate_channel,
    flush,
    free_channel,
    free_registers,
    transfer,
    alignment,
    counter,
    scatter,
    gather,
    measure,
    scatter_into,
    describe,
};

/// `IoGetDmaAdapter`. Null for the devices that do not work with memory on their own.
pub unsafe extern "win64" fn adapter(
    device: *mut DeviceObject,
    description: *const Description,
    registers: *mut u32,
) -> *mut Adapter {
    /// The third has other functions, and drivers have to do without them on old systems.
    const LAST_VERSION: u32 = 2;
    let own = unsafe { &*description };
    if own.version > LAST_VERSION || own.is_master == 0 || pnp::pci(device).is_none() {
        return null_mut();
    }
    if !registers.is_null() {
        unsafe { *registers = (own.maximum / PAGE_SIZE as u32).saturating_add(2) };
    }
    let limit = match (own.is_64_bit, own.is_32_bit) {
        (0, 0) => 1 << 24,
        (0, _) => 1 << 32,
        _ => u64::MAX,
    };
    Box::into_raw(Box::new(Adapter {
        version: 1,
        size: size_of::<[u64; 2]>() as u16,
        operations: &OPERATIONS,
        limit,
        scatters: own.scatters != 0,
    }))
}

extern "win64" fn put(adapter: *mut Adapter) {
    // SAFETY: it was made above, and the driver has finished with it.
    drop(unsafe { Box::from_raw(adapter) });
}

unsafe extern "win64" fn allocate_common(
    adapter: *mut Adapter,
    size: u32,
    place: *mut u64,
    _is_cached: u8,
) -> *mut u8 {
    let limit = unsafe { (*adapter).limit };
    let address = together(size as usize, 0, limit - 1, 0);
    if !address.is_null() {
        unsafe { *place = physical(address) };
    }
    address
}

extern "win64" fn free_common(_: *mut Adapter, _size: u32, _place: u64, address: *mut u8, _: u8) {
    free_together(address);
}

/// Memory that the device reaches, instead of some that it does not.
struct Bounce {
    copy: *mut u8,
    original: *mut u8,
    size: usize,
}

impl Bounce {
    unsafe fn new(limit: u64, original: *mut u8, size: usize, is_write: bool) -> Option<Self> {
        let copy = together(size, 0, limit - 1, 0);
        if copy.is_null() {
            return None;
        }
        if is_write {
            unsafe { copy.copy_from_nonoverlapping(original, size) };
        }
        Some(Self {
            copy,
            original,
            size,
        })
    }

    /// What the device has left goes to its place.
    unsafe fn give_back(&self) {
        unsafe { self.original.copy_from_nonoverlapping(self.copy, self.size) };
    }
}

impl Drop for Bounce {
    fn drop(&mut self) {
        free_together(self.copy);
    }
}

/// A piece of what an MDL describes that is in a row: where it is, for the device and for the
/// kernel, and how long it is.
struct Run {
    place: u64,
    address: *mut u8,
    size: usize,
}

/// The first one from an address on, which is that of whoever made the MDL. Only pages that are all
/// on the same side of the limit.
unsafe fn run(mdl: *mut Mdl, address: u64, size: usize, limit: u64) -> Option<Run> {
    unsafe {
        let start = (*mdl).start + u64::from((*mdl).byte_offset);
        let offset = address.checked_sub(start)?;
        let left = u64::from((*mdl).byte_count).checked_sub(offset)?;
        let size = size.min(left as usize);
        if size == 0 || (*mdl).mapped == 0 {
            return None;
        }
        let frames = mdl.add(1).cast::<u64>();
        let from_page = u64::from((*mdl).byte_offset) + offset;
        let first = (from_page / PAGE_SIZE) as usize;
        let within = from_page % PAGE_SIZE;
        let place = *frames.add(first) * PAGE_SIZE;
        let is_near = |place: u64| place + PAGE_SIZE <= limit;
        let mut length = (PAGE_SIZE - within) as usize;
        let mut page = 1;
        while length < size {
            let next = *frames.add(first + page) * PAGE_SIZE;
            if next != place + page as u64 * PAGE_SIZE || is_near(next) != is_near(place) {
                break;
            }
            length += PAGE_SIZE as usize;
            page += 1;
        }
        Some(Run {
            place: place + within,
            address: ((*mdl).mapped + offset) as *mut u8,
            size: length.min(size),
        })
    }
}

/// What `IoMapTransfer` uses: the copies that it has needed.
struct Registers(Vec<Bounce>);

/// The function of the driver is called right away: there are always enough.
unsafe extern "win64" fn allocate_channel(
    _adapter: *mut Adapter,
    device: *mut DeviceObject,
    _count: u32,
    control: Control,
    context: u64,
) -> Status {
    const FREE: u32 = 2;
    let registers = Box::into_raw(Box::new(Registers(Vec::new())));
    let before = dispatcher::raise_irql(DISPATCH_LEVEL.max(crate::arch::cpu::irql()));
    let action = unsafe { control(device, (*device).current_irp, registers, context) };
    dispatcher::lower_irql(before);
    if action == FREE {
        // SAFETY: it was made here, and the driver says that it does not need it.
        drop(unsafe { Box::from_raw(registers) });
    }
    Status::SUCCESS
}

extern "win64" fn free_channel(_adapter: *mut Adapter) {}

unsafe extern "win64" fn free_registers(_: *mut Adapter, registers: *mut Registers, _count: u32) {
    if !registers.is_null() {
        // SAFETY: it was made in `allocate_channel`.
        drop(unsafe { Box::from_raw(registers) });
    }
}

/// `MapTransfer`: where the device finds the first piece. `size` stays with how long it is. Those
/// that do not take pieces need it whole.
unsafe extern "win64" fn transfer(
    adapter: *mut Adapter,
    mdl: *mut Mdl,
    registers: *mut Registers,
    address: u64,
    size: *mut u32,
    is_write: u8,
) -> u64 {
    unsafe {
        let Adapter {
            limit, scatters, ..
        } = *adapter;
        let wanted = *size as usize;
        let Some(run) = run(mdl, address, wanted, limit) else {
            *size = 0;
            return 0;
        };
        let is_far = run.place + run.size as u64 > limit;
        let is_short = !scatters && run.size < wanted;
        if !is_far && !is_short || registers.is_null() {
            *size = run.size as u32;
            return run.place;
        }
        // It is in a row for the kernel, up to the end of what is described.
        let end = (*mdl).start + u64::from((*mdl).byte_offset) + u64::from((*mdl).byte_count);
        let whole = match is_short {
            true => wanted.min((end - address) as usize),
            false => run.size,
        };
        let Some(bounce) = Bounce::new(limit, run.address, whole, is_write != 0) else {
            *size = 0;
            return 0;
        };
        let place = physical(bounce.copy);
        (*registers).0.push(bounce);
        *size = whole as u32;
        place
    }
}

unsafe extern "win64" fn flush(
    _adapter: *mut Adapter,
    _mdl: *mut Mdl,
    registers: *mut Registers,
    _address: u64,
    _size: u32,
    is_write: u8,
) -> u8 {
    if !registers.is_null() {
        let bounces = unsafe { core::mem::take(&mut (*registers).0) };
        if is_write == 0 {
            // SAFETY: the originals last until the driver ends the request.
            bounces.iter().for_each(|one| unsafe { one.give_back() });
        }
    }
    1
}

extern "win64" fn alignment(_adapter: *mut Adapter) -> u32 {
    1
}

/// Only for the channels of the old ones.
extern "win64" fn counter(_adapter: *mut Adapter) -> u32 {
    0
}

/// `SCATTER_GATHER_LIST`: how many there are, and after it, each one.
#[repr(C)]
pub struct Pieces {
    count: u32,
    /// Here, the copies that have been needed.
    bounces: *mut Vec<Bounce>,
}

/// `SCATTER_GATHER_ELEMENT`.
#[repr(C)]
struct Piece {
    place: u64,
    size: u32,
    reserved: u64,
}

fn pieces_size(count: usize) -> usize {
    size_of::<Pieces>() + count * size_of::<Piece>()
}

/// Goes over what several MDLs in a row describe.
unsafe fn split(
    mut mdl: *mut Mdl,
    mut address: u64,
    size: u32,
    limit: u64,
) -> Result<Vec<Run>, Status> {
    let mut left = size as usize;
    let mut all = Vec::new();
    while left > 0 {
        if mdl.is_null() {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        match unsafe { run(mdl, address, left, limit) } {
            Some(run) => {
                left -= run.size;
                address += run.size as u64;
                all.push(run);
            }
            None => unsafe {
                mdl = (*mdl).next;
                if !mdl.is_null() {
                    address = (*mdl).start + u64::from((*mdl).byte_offset);
                }
            },
        }
    }
    Ok(all)
}

unsafe extern "win64" fn scatter(
    adapter: *mut Adapter,
    device: *mut DeviceObject,
    mdl: *mut Mdl,
    address: u64,
    size: u32,
    routine: Scattered,
    context: u64,
    is_write: u8,
) -> Status {
    unsafe {
        let none = null_mut();
        scatter_into(
            adapter, device, mdl, address, size, routine, context, is_write, none, 0,
        )
    }
}

/// `BuildScatterGatherList`. Without a place for the list, one is made.
unsafe extern "win64" fn scatter_into(
    adapter: *mut Adapter,
    device: *mut DeviceObject,
    mdl: *mut Mdl,
    address: u64,
    size: u32,
    routine: Scattered,
    context: u64,
    is_write: u8,
    target: *mut Pieces,
    room: u32,
) -> Status {
    unsafe {
        let limit = (*adapter).limit;
        let runs = match split(mdl, address, size, limit) {
            Ok(runs) => runs,
            Err(error) => return error,
        };
        let whole = pieces_size(runs.len());
        let is_own = target.is_null();
        if !is_own && (room as usize) < whole {
            return Status::BUFFER_TOO_SMALL;
        }
        let mut bounces = Vec::new();
        let mut places = Vec::new();
        for run in &runs {
            let is_far = run.place + run.size as u64 > limit;
            places.push(match is_far {
                false => run.place,
                true => match Bounce::new(limit, run.address, run.size, is_write != 0) {
                    Some(bounce) => {
                        let place = physical(bounce.copy);
                        bounces.push(bounce);
                        place
                    }
                    None => return Status::INSUFFICIENT_RESOURCES,
                },
            });
        }
        let list = match is_own {
            true => memory::allocate(whole, true).cast(),
            false => target,
        };
        if list.is_null() {
            return Status::INSUFFICIENT_RESOURCES;
        }
        list.write(Pieces {
            count: runs.len() as u32,
            bounces: Box::into_raw(Box::new(bounces)),
        });
        if is_own {
            OWN_LISTS.lock().push(list as u64);
        }
        let elements = list.add(1).cast::<Piece>();
        for (index, (run, place)) in runs.iter().zip(places).enumerate() {
            elements.add(index).write(Piece {
                place,
                size: run.size as u32,
                reserved: 0,
            });
        }
        let before = dispatcher::raise_irql(DISPATCH_LEVEL.max(crate::arch::cpu::irql()));
        routine(device, (*device).current_irp, list, context);
        dispatcher::lower_irql(before);
    }
    Status::SUCCESS
}

/// The lists that the kernel has made, and frees.
static OWN_LISTS: SpinLock<Vec<u64>> = SpinLock::new(Vec::new());

/// `PutScatterGatherList`.
unsafe extern "win64" fn gather(_adapter: *mut Adapter, list: *mut Pieces, is_write: u8) {
    unsafe {
        let bounces = Box::from_raw((*list).bounces);
        if is_write == 0 {
            bounces.iter().for_each(|one| one.give_back());
        }
        let is_own = {
            let mut own = OWN_LISTS.lock();
            let at = own.iter().position(|&one| one == list as u64);
            at.map(|at| own.swap_remove(at)).is_some()
        };
        if is_own {
            memory::free(list.cast());
        }
    }
}

/// `CalculateScatterGatherList`: the most that it could take.
unsafe extern "win64" fn measure(
    _adapter: *mut Adapter,
    _mdl: *mut Mdl,
    address: u64,
    size: u32,
    needed: *mut u32,
    registers: *mut u32,
) -> Status {
    let pages = (address % PAGE_SIZE + u64::from(size)).div_ceil(PAGE_SIZE);
    unsafe {
        *needed = pieces_size(pages as usize) as u32;
        if !registers.is_null() {
            *registers = pages as u32;
        }
    }
    Status::SUCCESS
}

extern "win64" fn describe(
    _adapter: *mut Adapter,
    _list: *mut Pieces,
    _original: *mut Mdl,
    _target: *mut *mut Mdl,
) -> Status {
    Status::NOT_SUPPORTED
}

const _: () = {
    assert!(core::mem::offset_of!(Description, is_64_bit) == 11);
    assert!(core::mem::offset_of!(Description, maximum) == 32);
    assert!(core::mem::offset_of!(Adapter, operations) == 8);
    assert!(core::mem::offset_of!(Operations, describe) == 120);
    assert!(size_of::<Pieces>() == 16);
    assert!(size_of::<Piece>() == 24);
};
