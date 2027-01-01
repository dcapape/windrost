//! The memory of the drivers: what they ask for (pool), the lists of blocks that they keep at hand
//! and the descriptions of memory (MDL).

use super::layout::{Irp, ListEntry, Lookaside, Mdl};
use crate::memory::user::HIGHEST;
use crate::memory::{PAGE_SIZE, paging};
use crate::process::Process;
use crate::scheduler;
use crate::sync::SpinLock;
use alloc::alloc::{alloc, alloc_zeroed, dealloc};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::alloc::Layout;

const PAGE: usize = PAGE_SIZE as usize;
/// What goes before a small block: its size. The alignment is that of the blocks of Windows.
const HEADER: usize = 16;

/// Those that take up a page or more start on one, as the drivers expect, and do not have a header.
static LARGE: SpinLock<BTreeMap<usize, usize>> = SpinLock::new(BTreeMap::new());

fn small(size: usize) -> Layout {
    Layout::from_size_align(size + HEADER, HEADER).expect("cabe en una página")
}

/// A block, or null.
pub fn allocate(size: usize, zeroed: bool) -> *mut u8 {
    let take = |layout| {
        // SAFETY: it is never empty.
        unsafe {
            match zeroed {
                true => alloc_zeroed(layout),
                false => alloc(layout),
            }
        }
    };
    if size >= PAGE {
        let Ok(layout) = Layout::from_size_align(size, PAGE) else {
            return core::ptr::null_mut();
        };
        let block = take(layout);
        if !block.is_null() {
            LARGE.lock().insert(block as usize, size);
        }
        return block;
    }
    let block = take(small(size));
    if block.is_null() {
        return block;
    }
    // SAFETY: the block has room for the header and for what was asked for.
    unsafe {
        block.cast::<usize>().write(size);
        block.add(HEADER)
    }
}

/// # Safety
/// It must come from `allocate`, and nobody may use it any more.
pub unsafe fn free(block: *mut u8) {
    if block.is_null() {
        return;
    }
    if (block as usize).is_multiple_of(PAGE) {
        let size = LARGE.lock().remove(&(block as usize));
        if let Some(size) = size {
            let layout = Layout::from_size_align(size, PAGE).expect("se pidió con esta forma");
            // SAFETY: the caller guarantees it.
            unsafe { dealloc(block, layout) };
            return;
        }
    }
    // SAFETY: the caller guarantees it: the header goes before.
    unsafe {
        let start = block.sub(HEADER);
        let size = start.cast::<usize>().read();
        assert!(
            size < PAGE,
            "un controlador libera lo que no es suyo (BAD_POOL_CALLER)"
        );
        dealloc(start, small(size));
    }
}

pub extern "win64" fn allocate_pool(_kind: u32, size: usize) -> *mut u8 {
    allocate(size, false)
}

pub extern "win64" fn allocate_pool_with_tag(_kind: u32, size: usize, _tag: u32) -> *mut u8 {
    allocate(size, false)
}

pub extern "win64" fn allocate_pool_with_priority(
    _kind: u32,
    size: usize,
    _tag: u32,
    _priority: u32,
) -> *mut u8 {
    allocate(size, false)
}

/// `ExAllocatePool2`: with zeros, unless it is asked not to.
pub extern "win64" fn allocate_pool_2(flags: u64, size: usize, _tag: u32) -> *mut u8 {
    const UNINITIALIZED: u64 = 2;
    allocate(size, flags & UNINITIALIZED == 0)
}

pub unsafe extern "win64" fn free_pool(block: *mut u8) {
    unsafe { free(block) };
}

pub unsafe extern "win64" fn free_pool_with_tag(block: *mut u8, _tag: u32) {
    unsafe { free(block) };
}

// `SLIST_HEADER`: how many there are, how many times it has changed and the first one, as the
// processor changes them at once in Windows. Here with a lock.

static LISTS: SpinLock<()> = SpinLock::new(());

unsafe fn update_list(head: *mut [u64; 2], first: u64, change: i64) {
    unsafe {
        let depth = ((*head)[0] as u16).wrapping_add_signed(change as i16);
        let sequence = ((*head)[0] >> 16).wrapping_add(1);
        *head = [depth as u64 | sequence << 16, first];
    }
}

pub unsafe extern "win64" fn initialize_list(head: *mut [u64; 2]) {
    unsafe { *head = [0; 2] };
}

pub unsafe extern "win64" fn push_entry(head: *mut [u64; 2], entry: *mut u64) -> u64 {
    let _guard = LISTS.lock();
    unsafe {
        let first = (*head)[1] & !15;
        *entry = first;
        update_list(head, entry as u64, 1);
        first
    }
}

pub unsafe extern "win64" fn pop_entry(head: *mut [u64; 2]) -> u64 {
    let _guard = LISTS.lock();
    unsafe {
        let first = (*head)[1] & !15;
        if first != 0 {
            update_list(head, *(first as *const u64), -1);
        }
        first
    }
}

pub unsafe extern "win64" fn flush_list(head: *mut [u64; 2]) -> u64 {
    let _guard = LISTS.lock();
    unsafe {
        let first = (*head)[1] & !15;
        *head = [0; 2];
        first
    }
}

pub unsafe extern "win64" fn query_depth(head: *const [u64; 2]) -> u16 {
    unsafe { (*head)[0] as u16 }
}

pub unsafe extern "win64" fn initialize_lookaside(
    list: *mut Lookaside,
    allocate: u64,
    free: u64,
    _flags: u32,
    size: usize,
    tag: u32,
    _depth: u16,
) {
    const DEPTH: u16 = 4;
    const MOST: u16 = 256;
    let or = |given: u64, own: u64| if given == 0 { own } else { given };
    unsafe {
        list.write(core::mem::zeroed());
        (*list).depth = DEPTH;
        (*list).maximum = MOST;
        (*list).tag = tag;
        (*list).size = size as u32;
        (*list).allocate = or(allocate, allocate_pool_with_tag as *const () as u64);
        (*list).free = or(free, free_pool as *const () as u64);
        ListEntry::init(&raw mut (*list).link);
    }
}

pub unsafe extern "win64" fn delete_lookaside(list: *mut Lookaside) {
    unsafe {
        let free: unsafe extern "win64" fn(u64) = core::mem::transmute((*list).free);
        let mut entry = flush_list(&raw mut (*list).list);
        while entry != 0 {
            let next = *(entry as *const u64);
            free(entry);
            entry = next;
        }
    }
}

// Descriptions of memory.

/// The memory of a program that a driver has locked. It works with a copy, which goes back to the
/// program when the driver finishes: what both write at the same time is not seen until then.
struct Locked {
    process: Arc<Process>,
    address: u64,
    copy: Vec<u8>,
    /// Where the copy starts: at the same place in its page.
    start: usize,
    goes_back: bool,
}

static LOCKED: SpinLock<BTreeMap<usize, Locked>> = SpinLock::new(BTreeMap::new());

/// `MmSizeOfMdl`.
pub extern "win64" fn mdl_size_exported(address: u64, length: usize) -> usize {
    mdl_size(address, length as u32)
}

pub fn mdl_size(address: u64, length: u32) -> usize {
    let pages = (address % PAGE_SIZE + length as u64).div_ceil(PAGE_SIZE);
    size_of::<Mdl>() + pages as usize * 8
}

/// # Safety
/// There must be room for it (`mdl_size`).
pub unsafe fn describe(mdl: *mut Mdl, address: u64, length: u32) {
    unsafe {
        mdl.write(Mdl {
            next: core::ptr::null_mut(),
            size: mdl_size(address, length).min(i16::MAX as usize) as i16,
            flags: 0,
            process: 0,
            mapped: 0,
            start: address & !(PAGE_SIZE - 1),
            byte_count: length,
            byte_offset: (address % PAGE_SIZE) as u32,
        });
    }
}

/// Records that what it describes can be used at that address of the kernel.
///
/// # Safety
/// The description must be valid, and the memory, of the kernel.
pub unsafe fn set_mapped(mdl: *mut Mdl, mapped: u64, flags: i16) {
    unsafe {
        (*mdl).mapped = mapped;
        (*mdl).flags |= flags;
        let frames = mdl.add(1).cast::<u64>();
        let pages = (mdl_size(mapped, (*mdl).byte_count) - size_of::<Mdl>()) / 8;
        for index in 0..pages {
            let page = (mapped & !(PAGE_SIZE - 1)) + index as u64 * PAGE_SIZE;
            let frame = paging::translate(paging::kernel_root(), page);
            frames.add(index).write(frame.unwrap_or(0) / PAGE_SIZE);
        }
    }
}

pub unsafe extern "win64" fn allocate_mdl(
    address: u64,
    length: u32,
    is_secondary: u8,
    _quota: u8,
    irp: *mut Irp,
) -> *mut Mdl {
    let mdl = allocate(mdl_size(address, length), true).cast::<Mdl>();
    if mdl.is_null() {
        return mdl;
    }
    unsafe {
        describe(mdl, address, length);
        if !irp.is_null() {
            let mut place = &raw mut (*irp).mdl;
            if is_secondary != 0 {
                while !(*place).is_null() {
                    place = &raw mut (**place).next;
                }
            }
            *place = mdl;
        }
    }
    mdl
}

pub unsafe extern "win64" fn free_mdl(mdl: *mut Mdl) {
    unsafe { free(mdl.cast()) };
}

pub unsafe extern "win64" fn build_mdl(mdl: *mut Mdl) {
    unsafe {
        let address = (*mdl).start + (*mdl).byte_offset as u64;
        set_mapped(mdl, address, Mdl::NONPAGED_POOL);
    }
}

pub unsafe extern "win64" fn build_partial_mdl(
    source: *const Mdl,
    target: *mut Mdl,
    address: u64,
    length: u32,
) {
    unsafe {
        let start = (*source).start + (*source).byte_offset as u64;
        let offset = address.wrapping_sub(start);
        let length = match length {
            0 => (*source).byte_count - offset as u32,
            length => length,
        };
        describe(target, address, length);
        set_mapped(
            target,
            (*source).mapped + offset,
            Mdl::MAPPED | Mdl::PARTIAL | Mdl::PARTIAL_MAPPED,
        );
    }
}

/// `MmProbeAndLockPages`, which raises what this returns if it is not zero.
pub unsafe extern "win64" fn lock_pages(mdl: *mut Mdl, _mode: u8, operation: u32) -> Status {
    const READ: u32 = 0;
    let (address, length) =
        unsafe { ((*mdl).start + (*mdl).byte_offset as u64, (*mdl).byte_count) };
    if address >= HIGHEST {
        unsafe { set_mapped(mdl, address, Mdl::MAPPED | Mdl::LOCKED) };
        return Status::SUCCESS;
    }
    let Some(thread) = scheduler::current_thread() else {
        return Status::ACCESS_VIOLATION;
    };
    let start = (address % PAGE_SIZE) as usize;
    let mut copy = Vec::new();
    // From the start of a page, as the original.
    if copy
        .try_reserve_exact(start + length as usize + PAGE)
        .is_err()
    {
        return Status::INSUFFICIENT_RESOURCES;
    }
    copy.resize(start + length as usize + PAGE, 0);
    let start = (copy.as_ptr() as usize).next_multiple_of(PAGE) - copy.as_ptr() as usize + start;
    let process = thread.process.clone();
    let part = &mut copy[start..start + length as usize];
    if let Err(error) = process.space.lock().read(address, part) {
        return error;
    }
    let goes_back = operation != READ;
    if goes_back && let Err(error) = process.space.lock().write(address, part) {
        return error;
    }
    let mapped = part.as_ptr() as u64;
    let locked = Locked {
        process,
        address,
        copy,
        start,
        goes_back,
    };
    LOCKED.lock().insert(mdl as usize, locked);
    let writes = if goes_back { Mdl::WRITE } else { 0 };
    unsafe { set_mapped(mdl, mapped, Mdl::MAPPED | Mdl::LOCKED | writes) };
    Status::SUCCESS
}

pub unsafe extern "win64" fn unlock_pages(mdl: *mut Mdl) {
    let locked = LOCKED.lock().remove(&(mdl as usize));
    unsafe {
        (*mdl).flags &= !(Mdl::MAPPED | Mdl::LOCKED | Mdl::WRITE);
        (*mdl).mapped = 0;
        let length = (*mdl).byte_count as usize;
        if let Some(locked) = locked {
            super::when_possible(move || {
                if locked.goes_back {
                    let data = &locked.copy[locked.start..locked.start + length];
                    // If the program no longer has that memory, there is nobody to give it to.
                    _ = locked.process.space.lock().write(locked.address, data);
                }
            });
        }
    }
}

/// `MmMapLockedPagesSpecifyCache`. Only for the kernel: what is described is already there. A null
/// is that it cannot, and that is what comes out if it is for a program.
pub unsafe extern "win64" fn map_pages(
    mdl: *mut Mdl,
    mode: u8,
    _cache: u32,
    _address: u64,
    _bug_check: u32,
    _priority: u32,
) -> u64 {
    if mode != 0 {
        return 0;
    }
    unsafe { (*mdl).mapped }
}

pub unsafe extern "win64" fn map_pages_simple(mdl: *mut Mdl, mode: u8) -> u64 {
    unsafe { map_pages(mdl, mode, 0, 0, 0, 0) }
}

/// It stays where it was: it goes with the memory.
pub extern "win64" fn unmap_pages(_address: u64, _mdl: *mut Mdl) {}

pub extern "win64" fn physical_address(address: u64) -> u64 {
    paging::translate(paging::current_root(), address).unwrap_or(0)
}

pub extern "win64" fn is_address_valid(address: u64) -> u8 {
    paging::translate(paging::current_root(), address).is_some() as u8
}

/// What `ProbeForRead` and `ProbeForWrite` raise if it is not zero.
pub extern "win64" fn check_user(address: u64, length: usize, alignment: u32) -> Status {
    if length == 0 {
        return Status::SUCCESS;
    }
    if !address.is_multiple_of(alignment.max(1) as u64) {
        return Status::DATATYPE_MISALIGNMENT;
    }
    match address.checked_add(length as u64) {
        Some(end) if end <= HIGHEST => Status::SUCCESS,
        _ => Status::ACCESS_VIOLATION,
    }
}

/// The same, and that each page can be written.
pub extern "win64" fn check_user_write(address: u64, length: usize, alignment: u32) -> Status {
    let status = check_user(address, length, alignment);
    if status != Status::SUCCESS || length == 0 {
        return status;
    }
    let Some(thread) = scheduler::current_thread() else {
        return Status::ACCESS_VIOLATION;
    };
    let space = thread.process.space.lock();
    let last = address + length as u64 - 1;
    let first_page = address & !(PAGE_SIZE - 1);
    for page in (first_page..=last).step_by(PAGE) {
        let mut byte = [0];
        let place = page.max(address);
        let result = space
            .read(place, &mut byte)
            .and_then(|()| space.write(place, &byte));
        if let Err(error) = result {
            return error;
        }
    }
    Status::SUCCESS
}

// Whole pages, which are not of the pool.

/// `MmAllocatePagesForMdlEx`: here they are also mapped, and in a row. Without enough of them, none.
pub unsafe extern "win64" fn allocate_pages(
    first: u64,
    last: u64,
    _skip: u64,
    size: usize,
    _cache: u32,
    flags: u32,
) -> *mut Mdl {
    const DOES_NOT_ZERO: u32 = 1;
    let size = size.next_multiple_of(PAGE);
    let Some(length) = u32::try_from(size).ok().filter(|&length| length != 0) else {
        return core::ptr::null_mut();
    };
    let block = allocate(size, flags & DOES_NOT_ZERO == 0);
    if block.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let mdl = allocate_mdl(0, length, 0, 0, core::ptr::null_mut());
        if mdl.is_null() {
            free(block);
            return mdl;
        }
        set_mapped(mdl, block as u64, Mdl::MAPPED | Mdl::LOCKED);
        let pages = mdl.add(1).cast::<u64>();
        let pages = core::slice::from_raw_parts(pages, size / PAGE);
        let range = first / PAGE_SIZE..=last / PAGE_SIZE;
        if !pages.iter().all(|page| range.contains(page)) {
            free(block);
            free_mdl(mdl);
            return core::ptr::null_mut();
        }
        mdl
    }
}

/// `MmFreePagesFromMdl`. The description is still of the driver.
pub unsafe extern "win64" fn free_pages(mdl: *mut Mdl) {
    unsafe {
        (*mdl).flags &= !(Mdl::MAPPED | Mdl::LOCKED);
        free(core::mem::take(&mut (*mdl).mapped) as *mut u8);
    }
}
