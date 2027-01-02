//! The heaps: that of the process and those that programs create. Each block is preceded by its
//! size and by which heap it is from, because whoever frees it does not always say so.
//!
//! Small blocks are reused by size, medium ones come from a list of gaps and large ones are
//! requested directly from the kernel. A heap is made of regions, where one block follows another
//! without anything in between, so that they can be walked.

use crate::exception::RtlRaiseStatus;
use crate::sync::{CriticalSection, Guard, Lock};
use crate::syscalls::{NtAllocateVirtualMemory, NtFreeVirtualMemory, NtProtectVirtualMemory};
use crate::teb;
use alloc::vec::Vec;
use comun::holes::{HoleList, UNIT};
use comun::nt::{CURRENT_PROCESS, Status, memory};
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const GENERATE_EXCEPTIONS: u32 = 4;
const ZERO_MEMORY: u32 = 8;
const IN_PLACE_ONLY: u32 = 0x10;
/// The block keeps a value of the program.
const WITH_VALUE: u32 = 0x100;
/// Three marks of the program.
const USER_FLAGS: u32 = 0xE00;
/// The tag goes in twelve bits.
const TAG_SHIFT: u32 = 18;
const MOST_TAGS: usize = 0xFFF;
const EXECUTABLE: u32 = 0x4_0000;

const GROWTH: usize = 1024 * 1024;
const FIRST_GROWTH: usize = 64 * 1024;
const HEADER: usize = UNIT;
/// Sizes, with the header, up to which each method is used.
const SMALL: usize = 1024;
const LARGE: usize = 512 * 1024;

/// They distinguish a valid block from anything else, in the lower half of its second number. A
/// gap has an address there, which is a multiple of 16.
const IN_USE: u32 = 0x434F_4C4D;
/// A small one that waits to be used again. Its size goes in the other half.
const FREED: u32 = 0x434F_4C45;
// In the other half of a block in use: the heap, in twelve bits, and what follows.
const OWN_BLOCK: u64 = 1 << 44;
const HAS_VALUE: u64 = 1 << 45;
const FLAGS_AT: u32 = 46;
const TAG_AT: u32 = 52;

/// At the start of each region.
#[repr(C)]
struct Region {
    next: *mut Region,
    /// With this start. The lowest bit says that it is the program's own memory.
    size: usize,
}

const GIVEN: usize = 1;

impl Region {
    fn start(&self) -> usize {
        &raw const *self as usize
    }

    fn end(&self) -> usize {
        self.start() + (self.size & !GIVEN)
    }
}

/// At the start of a large block.
#[repr(C)]
struct Large {
    next: *mut Large,
    previous: *mut Large,
    size: usize,
    reserved: usize,
}

struct Tag {
    /// With its null.
    name: Vec<u16>,
    count: TagCount,
}

/// `RTL_HEAP_TAG_INFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TagCount {
    allocations: u32,
    frees: u32,
    bytes: usize,
}

struct State {
    holes: HoleList,
    /// Free blocks of each small size, linked to each other.
    small: [*mut u8; SMALL / UNIT + 1],
    regions: *mut Region,
    large: *mut Large,
    /// How much has been asked of the kernel, and how much is in blocks in use.
    committed: usize,
    used: usize,
    tags: Vec<Tag>,
}

pub struct Heap {
    state: Lock<State>,
    /// What `HeapLock` takes, and the thread that has it.
    outer: CriticalSection,
    held: AtomicU64,
    flags: u32,
    index: usize,
    /// Zero if it can grow without limit.
    maximum: usize,
}

static PROCESS: Heap = Heap::new(0, 0, 0);

/// Those that the program has created, with zero in the place of that of the process.
const MOST_HEAPS: usize = 4096;
static CREATED: [AtomicU64; MOST_HEAPS] = [const { AtomicU64::new(0) }; MOST_HEAPS];

/// Handle of the heap of the process.
pub fn handle() -> u64 {
    &raw const PROCESS as u64
}

/// The one of a handle. The parts of this DLL give a zero for that of the process.
fn heap_of(handle: u64) -> &'static Heap {
    if handle == 0 || handle == self::handle() {
        return &PROCESS;
    }
    // SAFETY: as in Windows, a handle that is not one ends the program.
    let heap = unsafe { &*(handle as *const Heap) };
    let is_valid = CREATED.get(heap.index).map(|one| one.load(Relaxed)) == Some(handle);
    assert!(is_valid, "montículo no válido");
    heap
}

fn thread_id() -> u64 {
    // SAFETY: the environment block is always valid.
    unsafe { (*teb()).thread_id }
}

fn block_size(size: usize) -> Option<usize> {
    size.checked_add(HEADER)?.checked_next_multiple_of(UNIT)
}

/// New memory from the kernel, filled with zeros.
fn map(size: usize, protection: u32) -> Option<(usize, usize)> {
    let (mut base, mut length) = (0, size as u64);
    let kind = memory::RESERVE | memory::COMMIT;
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut length, kind, protection)
    };
    status
        .is_success()
        .then_some((base as usize, length as usize))
}

unsafe fn unmap(base: usize) {
    let (mut base, mut size) = (base as u64, 0);
    unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, memory::RELEASE) };
}

/// What there is at an address of a region.
struct Item {
    start: usize,
    /// With the header.
    total: usize,
    is_used: bool,
}

unsafe fn item_at(start: usize) -> Item {
    // SAFETY: the caller guarantees that a block or a gap starts there.
    let [first, second] = unsafe { *(start as *const [usize; 2]) };
    let (total, is_used) = match second as u32 {
        IN_USE => {
            let extra = if second as u64 & HAS_VALUE != 0 {
                UNIT
            } else {
                0
            };
            let total = first.checked_add(extra).and_then(block_size);
            (total.unwrap_or(0), true)
        }
        FREED => (second >> 32, false),
        _ => (first, false),
    };
    Item {
        start,
        total,
        is_used,
    }
}

impl State {
    const fn new() -> Self {
        Self {
            holes: HoleList::new(),
            small: [ptr::null_mut(); SMALL / UNIT + 1],
            regions: ptr::null_mut(),
            large: ptr::null_mut(),
            committed: 0,
            used: 0,
            tags: Vec::new(),
        }
    }

    /// Adds a region at the end, so that a walk that has started also finds it.
    unsafe fn add_region(&mut self, base: usize, size: usize, given: usize) {
        unsafe {
            let region = base as *mut Region;
            region.write(Region {
                next: ptr::null_mut(),
                size: size | given,
            });
            let mut link = &raw mut self.regions;
            while !(*link).is_null() {
                link = &raw mut (**link).next;
            }
            *link = region;
            self.committed += size;
            self.holes.insert(base + UNIT, size - UNIT);
        }
    }

    fn take(&mut self, heap: &Heap, total: usize) -> *mut u8 {
        if total <= SMALL {
            let first = &mut self.small[total / UNIT];
            if !first.is_null() {
                let block = *first;
                // SAFETY: a free block starts with the pointer to the next one.
                *first = unsafe { *block.cast::<*mut u8>() };
                return block;
            }
        }
        let block = self.holes.take(total, UNIT);
        if !block.is_null() {
            return block;
        }
        let least = total + UNIT;
        let growth = match heap.index {
            0 => GROWTH,
            _ => self.committed.clamp(FIRST_GROWTH, GROWTH),
        };
        // With little memory, or close to the limit, it settles for just enough.
        let grow = |size| {
            let fits = heap.maximum == 0 || self.committed + size <= heap.maximum;
            fits.then(|| map(size, heap.protection())).flatten()
        };
        let Some((base, length)) = grow(least.max(growth)).or_else(|| grow(least)) else {
            return ptr::null_mut();
        };
        // SAFETY: nobody uses the new memory.
        unsafe { self.add_region(base, length, 0) };
        self.holes.take(total, UNIT)
    }

    unsafe fn give(&mut self, block: *mut u8, total: usize) {
        unsafe {
            if total <= SMALL {
                let first = &mut self.small[total / UNIT];
                let mark = FREED as usize | total << 32;
                block.cast::<[usize; 2]>().write([*first as usize, mark]);
                *first = block;
            } else {
                self.holes.insert(block as usize, total);
            }
        }
    }

    fn take_large(&mut self, heap: &Heap, total: usize) -> *mut u8 {
        let needed = total + size_of::<Large>();
        if heap.maximum != 0 && self.committed + needed > heap.maximum {
            return ptr::null_mut();
        }
        let Some((base, size)) = map(needed, heap.protection()) else {
            return ptr::null_mut();
        };
        let large = base as *mut Large;
        // SAFETY: nobody uses the new memory, and those of the list are valid.
        unsafe {
            large.write(Large {
                next: self.large,
                previous: ptr::null_mut(),
                size,
                reserved: 0,
            });
            if let Some(next) = self.large.as_mut() {
                next.previous = large;
            }
            self.large = large;
            self.committed += size;
            large.add(1).cast()
        }
    }

    unsafe fn give_large(&mut self, block: *mut u8) {
        unsafe {
            let large = block.cast::<Large>().sub(1);
            let Large {
                next,
                previous,
                size,
                ..
            } = *large;
            match previous.as_mut() {
                Some(previous) => previous.next = next,
                None => self.large = next,
            }
            if let Some(next) = next.as_mut() {
                next.previous = previous;
            }
            self.committed -= size;
            unmap(large as usize);
        }
    }

    fn count(&mut self, mark: usize, change: impl FnOnce(&mut TagCount)) {
        let tag = mark >> TAG_AT;
        if tag != 0
            && let Some(tag) = self.tags.get_mut(tag - 1)
        {
            change(&mut tag.count);
        }
    }

    /// Joins the small ones that are free with their neighbours.
    fn join(&mut self) {
        for index in 1..self.small.len() {
            let mut block = core::mem::replace(&mut self.small[index], ptr::null_mut());
            while !block.is_null() {
                // SAFETY: they are free blocks of that size, linked to each other.
                unsafe {
                    let next = *block.cast::<*mut u8>();
                    self.holes.insert(block as usize, index * UNIT);
                    block = next;
                }
            }
        }
    }

    /// The region in which an address is, with its place in the list.
    fn region_of(&self, address: usize) -> Option<(usize, &Region)> {
        self.each_region()
            .enumerate()
            .find(|(_, region)| (region.start()..region.end()).contains(&address))
    }

    fn each_region(&self) -> impl Iterator<Item = &Region> {
        // SAFETY: those of the list are valid while the lock is held.
        let mut next = unsafe { self.regions.as_ref() };
        core::iter::from_fn(move || {
            let region = next?;
            next = unsafe { region.next.as_ref() };
            Some(region)
        })
    }

    fn each_large(&self) -> impl Iterator<Item = &Large> {
        // SAFETY: as before.
        let mut next = unsafe { self.large.as_ref() };
        core::iter::from_fn(move || {
            let large = next?;
            next = unsafe { large.next.as_ref() };
            Some(large)
        })
    }

    /// Whether everything follows one another as it should.
    fn is_healthy(&self) -> bool {
        self.each_region().all(|region| {
            let (mut at, end) = (region.start() + UNIT, region.end());
            while at < end {
                // SAFETY: each one starts where the one before ends.
                let total = unsafe { item_at(at) }.total;
                if total < UNIT || total % UNIT != 0 || total > end - at {
                    return false;
                }
                at += total;
            }
            true
        }) && self.each_large().all(|large| {
            let block = &raw const *large as usize + size_of::<Large>();
            // SAFETY: its header follows it.
            let item = unsafe { item_at(block) };
            item.is_used && item.total + size_of::<Large>() <= large.size
        })
    }

    /// Whether a block in use starts at that address, just after its header.
    fn has(&self, block: usize) -> bool {
        let Some(start) = block.checked_sub(HEADER) else {
            return false;
        };
        let is_large = |large: &Large| &raw const *large as usize + size_of::<Large>() == start;
        if self.each_large().any(is_large) {
            return true;
        }
        let Some((_, region)) = self.region_of(start) else {
            return false;
        };
        let mut at = region.start() + UNIT;
        while at < start {
            // SAFETY: each one starts where the one before ends.
            match unsafe { item_at(at) }.total {
                0 => return false,
                total => at += total,
            }
        }
        // SAFETY: something starts there, if it is the same.
        at == start && unsafe { item_at(at) }.is_used
    }
}

impl Heap {
    const fn new(flags: u32, index: usize, maximum: usize) -> Self {
        Self {
            state: Lock::new(State::new()),
            outer: CriticalSection::new(),
            held: AtomicU64::new(0),
            flags,
            index,
            maximum,
        }
    }

    fn protection(&self) -> u32 {
        match self.flags & EXECUTABLE {
            0 => memory::READ_WRITE,
            _ => memory::EXECUTE_READ_WRITE,
        }
    }

    /// Its state, when no other thread has it with `HeapLock`.
    fn open(&self) -> Guard<'_, State> {
        loop {
            let state = self.state.lock();
            let held = self.held.load(Relaxed);
            if held == 0 || held == thread_id() {
                return state;
            }
            drop(state);
            self.outer.enter();
            self.outer.leave();
        }
    }

    fn allocate(&self, flags: u32, size: usize) -> *mut u8 {
        let flags = flags | self.flags;
        let extra = if flags & WITH_VALUE != 0 { UNIT } else { 0 };
        let Some(total) = size.checked_add(extra).and_then(block_size) else {
            return self.fail(flags);
        };
        let mut mark = IN_USE as u64 | (self.index as u64) << 32;
        mark |= u64::from((flags & USER_FLAGS) >> 9) << FLAGS_AT;
        mark |= u64::from(flags >> TAG_SHIFT & 0xFFF) << TAG_AT;
        if extra != 0 {
            mark |= HAS_VALUE;
        }
        let mut state = self.open();
        let block = if total >= LARGE {
            mark |= OWN_BLOCK;
            state.take_large(self, total)
        } else {
            state.take(self, total)
        };
        if block.is_null() {
            drop(state);
            return self.fail(flags);
        }
        state.used += total;
        state.count(mark as usize, |tag| {
            tag.allocations += 1;
            tag.bytes += total;
        });
        drop(state);
        // SAFETY: the block starts with room for the header, and has that size.
        unsafe {
            block.cast::<[usize; 2]>().write([size, mark as usize]);
            if extra != 0 {
                block.add(total - UNIT).cast::<[u64; 2]>().write([0; 2]);
            }
            let block = block.add(HEADER);
            // What comes from the kernel for a large one is already zero.
            if flags & ZERO_MEMORY != 0 && total < LARGE {
                block.write_bytes(0, size);
            }
            block
        }
    }

    fn fail(&self, flags: u32) -> *mut u8 {
        if flags & GENERATE_EXCEPTIONS != 0 {
            // SAFETY: the program has asked for it.
            unsafe { RtlRaiseStatus(Status::NO_MEMORY) }
        }
        ptr::null_mut()
    }
}

/// Header of a block in use, and the heap that it is from.
unsafe fn header(block: *mut u8) -> (*mut [usize; 2], &'static Heap) {
    let header = unsafe { block.sub(HEADER) }.cast::<[usize; 2]>();
    let mark = unsafe { (*header)[1] };
    assert!(mark as u32 == IN_USE, "bloque no válido");
    let heap = match mark >> 32 & (MOST_HEAPS - 1) {
        0 => &PROCESS,
        index => heap_of(CREATED[index].load(Relaxed)),
    };
    (header, heap)
}

/// From that of the process.
pub fn allocate(size: usize) -> *mut u8 {
    PROCESS.allocate(0, size)
}

/// The block tells which heap it is from.
pub unsafe fn free(block: *mut u8) {
    unsafe {
        let (header, heap) = header(block);
        let mark = (*header)[1];
        let total = item_at(header as usize).total;
        let mut state = heap.open();
        (*header)[1] = 0;
        state.used -= total;
        state.count(mark, |tag| {
            tag.frees += 1;
            tag.bytes = tag.bytes.saturating_sub(total);
        });
        // SAFETY: the block came from `allocate` with that size.
        match mark as u64 & OWN_BLOCK {
            0 => state.give(header.cast(), total),
            _ => state.give_large(header.cast()),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAllocateHeap(heap: u64, flags: u32, size: usize) -> *mut u8 {
    heap_of(heap).allocate(flags, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeHeap(_heap: u64, _flags: u32, block: *mut u8) -> u8 {
    /// Something that is not a block, or that is no longer one. With a 64-bit program it ends, but those of
    /// 32 bits that do it have always been told no.
    fn is_wrong(block: *mut u8) -> bool {
        use crate::loader::translated;
        // SAFETY: the word before is at least in the same page as its block.
        let mark = || unsafe { block.sub(HEADER).cast::<[usize; 2]>().read_unaligned()[1] };
        translated::is_active()
            && (!(block as usize).is_multiple_of(HEADER) || mark() as u32 != IN_USE)
    }

    if !block.is_null() {
        if is_wrong(block) {
            return 0;
        }
        unsafe { free(block) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReAllocateHeap(
    _heap: u64,
    flags: u32,
    block: *mut u8,
    size: usize,
) -> *mut u8 {
    unsafe {
        let (header, heap) = header(block);
        let flags = flags | heap.flags;
        let [old_size, mark] = *header;
        let extra = if mark as u64 & HAS_VALUE != 0 {
            UNIT
        } else {
            0
        };
        let old_total = item_at(header as usize).total;
        let new_total = size.checked_add(extra).and_then(block_size);
        // If it takes the same space, recording the size is enough.
        if new_total == Some(old_total) {
            (*header)[0] = size;
            if flags & ZERO_MEMORY != 0 && size > old_size {
                block.add(old_size).write_bytes(0, size - old_size);
            }
            return block;
        }
        if flags & IN_PLACE_ONLY != 0 {
            let fits = new_total.filter(|&total| total < old_total);
            let Some(total) = fits.filter(|_| mark as u64 & OWN_BLOCK == 0) else {
                return heap.fail(flags);
            };
            // What is left over is one more free block. The value goes at the end.
            let start = header.cast::<u8>();
            let mut state = heap.open();
            if extra != 0 {
                let value = start.add(old_total - UNIT).cast::<[u64; 2]>().read();
                start.add(total - UNIT).cast::<[u64; 2]>().write(value);
            }
            (*header)[0] = size;
            state.used -= old_total - total;
            state.give(start.add(total), old_total - total);
            return block;
        }
        let kept = flags & !(WITH_VALUE | USER_FLAGS | 0xFFF << TAG_SHIFT);
        let user = (mark >> FLAGS_AT & 7) as u32 * 0x200;
        let own = user | ((mark >> TAG_AT) as u32) << TAG_SHIFT;
        let own = own | if extra != 0 { WITH_VALUE } else { 0 };
        let new = heap.allocate(kept | own, size);
        if !new.is_null() {
            new.copy_from_nonoverlapping(block, old_size.min(size));
            if let (Some(from), Some(to)) = (value_of(block), value_of(new)) {
                *to = *from;
            }
            free(block);
        }
        new
    }
}

/// Where the value of the program is, if it has one.
unsafe fn value_of(block: *mut u8) -> Option<*mut u64> {
    unsafe {
        let (header, _) = header(block);
        let start = header.cast::<u8>();
        let total = item_at(header as usize).total;
        let has = (*header)[1] as u64 & HAS_VALUE != 0;
        has.then(|| start.add(total - UNIT).cast())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSizeHeap(_heap: u64, _flags: u32, block: *mut u8) -> usize {
    unsafe { (*header(block).0)[0] }
}

// --- Creating and destroying them ---

/// With an address, it uses that memory of the program first.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateHeap(
    flags: u32,
    base: usize,
    reserve: usize,
    commit: usize,
    _lock: u64,
    _parameters: u64,
) -> u64 {
    const GROWABLE: u32 = 2;
    const KEPT: u32 = GENERATE_EXCEPTIONS | ZERO_MEMORY | EXECUTABLE;
    let Some((place, _)) = map(size_of::<Heap>(), memory::READ_WRITE) else {
        return 0;
    };
    // Zero is that of the process.
    let mut free = CREATED.iter().enumerate().skip(1);
    let is_taken = |one: &AtomicU64| {
        one.compare_exchange(0, place as u64, Relaxed, Relaxed)
            .is_ok()
    };
    let Some((index, _)) = free.find(|(_, one)| is_taken(one)) else {
        // SAFETY: nobody uses it.
        unsafe { unmap(place) };
        return 0;
    };
    // Its own data also count.
    let maximum = match flags & GROWABLE {
        0 if reserve != 0 => reserve.next_multiple_of(0x1000).max(FIRST_GROWTH),
        _ => 0,
    };
    let heap = place as *mut Heap;
    // SAFETY: the memory has just been asked for, and that of the program is as it says.
    unsafe {
        heap.write(Heap::new(flags & KEPT, index, maximum));
        let mut state = (*heap).state.lock();
        if base != 0 {
            let start = base.next_multiple_of(UNIT);
            let size = (base + reserve.max(commit)).saturating_sub(start) & !(UNIT - 1);
            if size > 2 * UNIT {
                state.add_region(start, size, GIVEN);
            }
        } else if commit > FIRST_GROWTH
            && (maximum == 0 || commit < maximum)
            && let Some((base, size)) = map(commit + UNIT, (*heap).protection())
        {
            state.add_region(base, size, 0);
        }
    }
    place as u64
}

/// With everything that is inside. That of the process cannot be destroyed, and is returned.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDestroyHeap(handle: u64) -> u64 {
    let heap = heap_of(handle);
    if heap.index == 0 {
        return handle;
    }
    let mut state = heap.open();
    let tags = core::mem::take(&mut state.tags);
    let (mut region, mut large) = (state.regions, state.large);
    drop(state);
    drop(tags);
    // SAFETY: the program says that it no longer uses anything of it.
    unsafe {
        while let Some(now) = region.as_ref() {
            let (start, is_given) = (region as usize, now.size & GIVEN != 0);
            region = now.next;
            if !is_given {
                unmap(start);
            }
        }
        while let Some(now) = large.as_ref() {
            let start = large as usize;
            large = now.next;
            unmap(start);
        }
        CREATED[heap.index].store(0, Relaxed);
        unmap(handle as usize);
    }
    0
}

/// Adds memory of the program to it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExtendHeap(
    heap: u64,
    _flags: u32,
    base: usize,
    size: usize,
) -> Status {
    let start = base.next_multiple_of(UNIT);
    let size = base.saturating_add(size).saturating_sub(start) & !(UNIT - 1);
    if base == 0 || size <= 2 * UNIT {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the program gives it.
    unsafe { heap_of(heap).open().add_region(start, size, GIVEN) };
    Status::SUCCESS
}

/// How many there are, with those that fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetProcessHeaps(room: u32, target: *mut u64) -> u32 {
    let created = CREATED.iter().map(|one| one.load(Relaxed));
    let all = [handle()]
        .into_iter()
        .chain(created.filter(|&one| one != 0));
    let mut count = 0;
    for heap in all {
        if count < room as usize {
            unsafe { *target.add(count) = heap };
        }
        count += 1;
    }
    count as u32
}

// --- Looking at them ---

/// Nobody else can use it until it is released.
#[unsafe(no_mangle)]
pub extern "system" fn RtlLockHeap(heap: u64) -> u8 {
    let heap = heap_of(heap);
    heap.outer.enter();
    // Whoever was in the middle of something ends it first.
    let _state = heap.state.lock();
    heap.held.store(thread_id(), Relaxed);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlUnlockHeap(heap: u64) -> u8 {
    let heap = heap_of(heap);
    if heap.outer.owner_id() != thread_id() {
        return 0;
    }
    if heap.outer.depth() == 1 {
        heap.held.store(0, Relaxed);
    }
    heap.outer.leave();
    1
}

/// All of it, or a single block.
#[unsafe(no_mangle)]
pub extern "system" fn RtlValidateHeap(heap: u64, _flags: u32, block: usize) -> u8 {
    let state = heap_of(heap).open();
    match block {
        0 => state.is_healthy() as u8,
        block => state.has(block) as u8,
    }
}

/// `RTL_HEAP_WALK_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    data: usize,
    pub size: usize,
    overhead: u8,
    region: u8,
    pub flags: u16,
    /// Of a region: how much it takes, how much could be added, and where its blocks start and end.
    sizes: [u32; 2],
    pub first: usize,
    last: usize,
}

const BUSY: u16 = 1;
const REGION: u16 = 2;

fn describe(item: &Item, region: usize) -> Entry {
    // SAFETY: it is a block in use, whose size is the first number.
    let size = match item.is_used {
        true => unsafe { *(item.start as *const usize) },
        false => item.total - HEADER,
    };
    Entry {
        data: item.start + HEADER,
        size,
        overhead: (item.total - size).min(u8::MAX as usize) as u8,
        region: region as u8,
        flags: if item.is_used { BUSY } else { 0 },
        sizes: [0; 2],
        first: 0,
        last: 0,
    }
}

/// What comes after an entry: each region, followed by what is inside of it, and then the large
/// blocks.
fn after(state: &State, before: &Entry) -> Result<Entry, Status> {
    const CORRUPTION: Status = Status(0xC000_0374);
    let region_entry = |(index, region): (usize, &Region)| Entry {
        data: region.start(),
        size: region.end() - region.start(),
        overhead: 0,
        region: index as u8,
        flags: REGION,
        sizes: [(region.end() - region.start()) as u32, 0],
        first: region.start() + UNIT,
        last: region.end(),
    };
    let large_entry = |large: Option<&Large>| {
        let start = &raw const *large.ok_or(Status::NO_MORE_ENTRIES)? as usize;
        // SAFETY: its header follows it.
        let item = unsafe { item_at(start + size_of::<Large>()) };
        Ok(describe(&item, 0))
    };
    let first_large = || large_entry(state.each_large().next());
    if before.data == 0 {
        let first = state.each_region().enumerate().next();
        return first.map_or_else(first_large, |region| Ok(region_entry(region)));
    }
    let start = before.data
        - if before.flags & REGION != 0 {
            0
        } else {
            HEADER
        };
    let Some((index, region)) = state.region_of(start) else {
        let is_it = |large: &&Large| &raw const **large as usize + size_of::<Large>() == start;
        let mut rest = state.each_large().skip_while(|large| !is_it(large));
        rest.next().ok_or(Status::INVALID_PARAMETER)?;
        return large_entry(rest.next());
    };
    let next = match before.flags & REGION {
        0 => start + unsafe { item_at(start) }.total,
        _ => region.start() + UNIT,
    };
    if next == region.end() {
        let following = state.each_region().enumerate().nth(index + 1);
        return following.map_or_else(first_large, |region| Ok(region_entry(region)));
    }
    if next > region.end() || next == start {
        return Err(CORRUPTION);
    }
    // SAFETY: each one starts where the one before ends.
    let item = unsafe { item_at(next) };
    match item.total {
        UNIT.. if item.total <= region.end() - next => Ok(describe(&item, index)),
        _ => Err(CORRUPTION),
    }
}

/// The first time, with a zero as its address.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWalkHeap(heap: u64, entry: *mut Entry) -> Status {
    // SAFETY: the caller guarantees it.
    let entry = unsafe { &mut *entry };
    let state = heap_of(heap).open();
    match after(&state, entry) {
        Ok(next) => {
            *entry = next;
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// `RTL_HEAP_USAGE`: how much is in use, committed and reserved. The lists of blocks are left
/// empty.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUsageHeap(heap: u64, _flags: u32, target: *mut usize) -> Status {
    const SIZE: u32 = 128;
    let heap = heap_of(heap);
    let state = heap.open();
    unsafe {
        if *target.cast::<u32>() != SIZE {
            return Status::INFO_LENGTH_MISMATCH;
        }
        target.add(1).write_bytes(0, SIZE as usize / 8 - 1);
        let limit = heap.maximum.max(state.committed);
        let sizes = [state.used, state.committed, state.committed, limit];
        target.add(1).cast::<[usize; 4]>().write(sizes);
    }
    Status::SUCCESS
}

/// Joins what is free. Returns the largest block that fits without asking for more memory.
#[unsafe(no_mangle)]
pub extern "system" fn RtlCompactHeap(heap: u64, _flags: u32) -> usize {
    let mut state = heap_of(heap).open();
    state.join();
    let largest = state.holes.each().map(|(_, size)| size).max();
    largest.unwrap_or(0).saturating_sub(HEADER)
}

/// Fills with zeros what is free, so that nothing of what there was is left.
#[unsafe(no_mangle)]
pub extern "system" fn RtlZeroHeap(heap: u64, _flags: u32) -> Status {
    let mut state = heap_of(heap).open();
    state.join();
    for (start, size) in state.holes.each() {
        // SAFETY: nobody uses it, except its first two numbers.
        unsafe { ((start + UNIT) as *mut u8).write_bytes(0, size - UNIT) };
    }
    Status::SUCCESS
}

/// Makes it read-only, or no longer. Meanwhile nothing can be asked of it.
#[unsafe(no_mangle)]
pub extern "system" fn RtlProtectHeap(heap: u64, is_read_only: u8) {
    let heap = heap_of(heap);
    let state = heap.open();
    let protection = match (is_read_only, heap.flags & EXECUTABLE) {
        (0, _) => heap.protection(),
        (_, 0) => memory::READ_ONLY,
        _ => memory::EXECUTE_READ,
    };
    let regions = state.each_region();
    let regions = regions.map(|region| (region.start(), region.end() - region.start()));
    let large = state.each_large();
    let large = large.map(|large| (&raw const *large as usize, large.size));
    for (start, size) in regions.chain(large) {
        let (mut base, mut size, mut old) = (start as u64, size as u64, 0);
        // SAFETY: it is memory of the heap.
        unsafe {
            NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, protection, &mut old)
        };
    }
}

// --- What programs note in the blocks ---

/// Only in those that were asked for with that option.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetUserValueHeap(
    _heap: u64,
    _flags: u32,
    block: *mut u8,
    value: u64,
) -> u8 {
    match unsafe { value_of(block) } {
        Some(place) => {
            unsafe { *place = value };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetUserFlagsHeap(
    _heap: u64,
    _flags: u32,
    block: *mut u8,
    removed: u32,
    added: u32,
) -> u8 {
    if (removed | added) & !USER_FLAGS != 0 {
        return 0;
    }
    unsafe {
        let mark = &mut (*header(block).0)[1];
        *mark &= !((removed as usize >> 9) << FLAGS_AT);
        *mark |= (added as usize >> 9) << FLAGS_AT;
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetUserInfoHeap(
    _heap: u64,
    _flags: u32,
    block: *mut u8,
    value: *mut u64,
    flags: *mut u32,
) -> u8 {
    unsafe {
        let mark = (*header(block).0)[1];
        if !value.is_null() {
            *value = value_of(block).map_or(0, |place| *place);
        }
        if !flags.is_null() {
            *flags = ((mark >> FLAGS_AT & 7) as u32) << 9;
        }
    }
    1
}

/// Creates one tag for each name, up to an empty one, and returns the first as it is given when
/// asking for memory. `prefix` goes before all of them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateTagHeap(
    heap: u64,
    _flags: u32,
    prefix: *const u16,
    names: *const u16,
) -> u32 {
    let heap = heap_of(heap);
    let text = |start| unsafe { crate::path::from_pointer(start) };
    let prefix = text(prefix);
    let mut new = Vec::new();
    let mut next = names;
    while !next.is_null() && !text(next).is_empty() {
        let name = text(next);
        new.push(Tag {
            name: [prefix, name, &[0]].concat(),
            count: TagCount::default(),
        });
        next = next.wrapping_add(name.len() + 1);
    }
    // Memory cannot be asked for with the lock held: it may be the same heap.
    loop {
        let before = heap.open().tags.len();
        if new.is_empty() || before + new.len() > MOST_TAGS {
            return 0;
        }
        let mut all: Vec<Tag> = Vec::with_capacity(before + new.len());
        let mut state = heap.open();
        if state.tags.len() != before {
            continue;
        }
        all.append(&mut state.tags);
        all.append(&mut new);
        let old = core::mem::replace(&mut state.tags, all);
        drop(state);
        drop(old);
        return (before as u32 + 1) << TAG_SHIFT;
    }
}

/// The name of a tag, and how much it has been used since the last time that it was reset.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryTagHeap(
    heap: u64,
    _flags: u32,
    tag: u16,
    resets: u8,
    target: *mut TagCount,
) -> *const u16 {
    let mut state = heap_of(heap).open();
    let index = (tag as usize).wrapping_sub(1);
    let Some(tag) = state.tags.get_mut(index) else {
        return ptr::null();
    };
    if !target.is_null() {
        unsafe { *target = tag.count };
        if resets != 0 {
            tag.count = TagCount::default();
        }
    }
    tag.name.as_ptr()
}

// --- Options ---

const COMPATIBILITY: u32 = 0;
/// Small blocks are reused by size, as in the Windows low-fragmentation one.
const LOW_FRAGMENTATION: u32 = 2;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetHeapInformation(
    heap: u64,
    class: u32,
    data: *const u32,
    size: usize,
) -> Status {
    const END_ON_CORRUPTION: u32 = 1;
    const OPTIMIZE: u32 = 3;
    match class {
        COMPATIBILITY if size < size_of::<u32>() => Status::BUFFER_TOO_SMALL,
        // They are all of that kind.
        COMPATIBILITY => match unsafe { data.read_unaligned() } {
            LOW_FRAGMENTATION => Status::SUCCESS,
            _ => Status::UNSUCCESSFUL,
        },
        // It is always done.
        END_ON_CORRUPTION => Status::SUCCESS,
        OPTIMIZE => {
            for index in 0..MOST_HEAPS {
                let one = match (heap, index) {
                    (0, 0) => handle(),
                    (0, index) => CREATED[index].load(Relaxed),
                    (heap, 0) => heap,
                    _ => break,
                };
                if one != 0 {
                    RtlCompactHeap(one, 0);
                }
            }
            Status::SUCCESS
        }
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryHeapInformation(
    _heap: u64,
    class: u32,
    target: *mut u32,
    size: usize,
    needed: *mut usize,
) -> Status {
    const END_ON_CORRUPTION: u32 = 1;
    let answer = match class {
        COMPATIBILITY => LOW_FRAGMENTATION,
        END_ON_CORRUPTION => 1,
        _ => return Status::INVALID_PARAMETER,
    };
    unsafe {
        if !needed.is_null() {
            *needed = size_of::<u32>();
        }
        if size < size_of::<u32>() {
            return Status::BUFFER_TOO_SMALL;
        }
        *target = answer;
    }
    Status::SUCCESS
}

struct ProcessHeap;

#[global_allocator]
static ALLOCATOR: ProcessHeap = ProcessHeap;

// SAFETY: devuelve bloques disjuntos, alineados a 16 bytes.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > UNIT {
            return ptr::null_mut();
        }
        allocate(layout.size())
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        unsafe { free(block) };
    }
}
