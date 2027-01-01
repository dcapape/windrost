//! Four-level page tables. Each process has its own root table; the upper half of all of them
//! points to the same kernel tables.

use super::swap;
use super::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::arch::{cpu, processor};
use crate::sync::SpinLock;
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

pub(super) const PRESENT: u64 = 1 << 0;
pub const WRITE: u64 = 1 << 1;
/// Accessible in user mode.
pub const USER: u64 = 1 << 2;
/// Uncached, for device registers.
pub const NO_CACHE: u64 = 1 << 3 | 1 << 4;
/// For the memory of the screen: writes are gathered before going out. It is the entry of the table
/// of memory types that the bootloader leaves with that one.
pub const WRITE_COMBINING: u64 = 1 << 3 | 1 << 7;
const HUGE: u64 = 1 << 7;
// The bits that the CPU leaves free.
/// The frame does not belong to this process: it belongs to an image used by several.
pub(super) const SHARED: u64 = 1 << 9;
/// It can be written, but on doing so it gets its own copy.
pub(super) const COPY: u64 = 1 << 10;
/// Requested and still without a frame, which it is given when touched. It already has its
/// permissions.
pub(super) const LAZY: u64 = 1 << 11;
/// Its contents are in the page file. Instead of the address of the frame it has the place there.
pub(super) const AWAY: u64 = 1 << 52;
/// It is not memory of the computer but of a device: it is not in the direct map, and what kind of memory it
/// is does not change with its permissions.
pub(super) const DEVICE: u64 = 1 << 53;
/// The CPU sets it when the page is used.
const ACCESSED: u64 = 1 << 5;
/// And this one, when it is written to.
const DIRTY: u64 = 1 << 6;
pub const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;

const ENTRIES: usize = 512;
/// Entries of the root that belong to the process; the rest, to the kernel.
const USER_ENTRIES: usize = ENTRIES / 2;

/// Serializes the changes to the tables.
static TABLES: SpinLock<()> = SpinLock::new(());

/// The root that Limine left. The kernel threads use it.
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);

fn slot(table: u64, virt: u64, level: u32) -> *mut u64 {
    let index = (virt >> (12 + 9 * level)) as usize % ENTRIES;
    // SAFETY: `table` is a table of 512 entries, accessible through the direct map.
    unsafe { phys_to_virt::<u64>(table).add(index) }
}

/// Prepares the kernel areas. Their second-level tables are created now, so that all the processes
/// share them.
pub(super) fn init(regions: &[u64]) -> Result<(), OutOfMemory> {
    let root = cpu::cr3();
    KERNEL_ROOT.store(root, Ordering::Relaxed);
    for &base in regions {
        let entry = slot(root, base, 3);
        // SAFETY: the active table is always valid.
        unsafe {
            assert!(*entry == 0, "la zona {base:#x} ya está ocupada");
            *entry = frames::allocate()? | PRESENT | WRITE;
        }
    }
    Ok(())
}

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Relaxed)
}

/// For kernel addresses any root will do: it uses the active one.
pub fn current_root() -> u64 {
    cpu::cr3()
}

/// Creates the root of a process, with the lower half empty.
pub fn new_root() -> Result<u64, OutOfMemory> {
    let root = frames::allocate()?;
    // SAFETY: both tables have 512 entries and do not overlap.
    unsafe {
        phys_to_virt::<u64>(kernel_root())
            .add(USER_ENTRIES)
            .copy_to_nonoverlapping(
                phys_to_virt::<u64>(root).add(USER_ENTRIES),
                ENTRIES - USER_ENTRIES,
            );
    }
    Ok(root)
}

/// Frees the lower half of a root, with all its memory, and the root itself.
///
/// # Safety
/// The root must come from `new_root` and must not be active.
pub(super) unsafe fn free_root(root: u64) {
    assert!(root != cpu::cr3(), "no se puede liberar la tabla activa");
    /// Frees what hangs from the first `count` entries of a table.
    unsafe fn free_entries(table: u64, count: usize, level: u32) {
        for index in 0..count {
            // SAFETY: they are tables of the process, which nobody uses any more.
            unsafe {
                let entry = *phys_to_virt::<u64>(table).add(index);
                if entry & PRESENT != 0 {
                    if level > 0 {
                        free_entries(entry & ADDRESS, ENTRIES, level - 1);
                    }
                    if level > 0 || entry & SHARED == 0 {
                        frames::free(entry & ADDRESS);
                    }
                } else if entry & AWAY != 0 {
                    swap::forget(slot_of(entry));
                }
            }
        }
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        free_entries(root, USER_ENTRIES, 3);
        frames::free(root);
    }
}

/// Maps a page. Mapping over another one is a kernel bug, unless it was `LAZY`.
pub fn map(root: u64, virt: u64, phys: u64, flags: u64) -> Result<(), OutOfMemory> {
    assert!(
        (virt | phys).is_multiple_of(PAGE_SIZE),
        "página sin alinear"
    );
    set(root, virt, phys | flags | PRESENT)
}

/// Records that a page is entitled to a frame, which it will get when touched.
pub(super) fn promise(root: u64, virt: u64, flags: u64) -> Result<(), OutOfMemory> {
    set(root, virt, flags | LAZY)
}

/// Sets the entry of a page that has no frame, with whatever tables are needed.
fn set(root: u64, virt: u64, value: u64) -> Result<(), OutOfMemory> {
    let _lock = TABLES.lock();
    // The user permission must be in all the levels; the last one decides.
    let user = if virt >> 63 == 0 { USER } else { 0 };
    let mut table = root;
    for level in (1..=3).rev() {
        let entry = slot(table, virt, level);
        // SAFETY: valid tables are walked with the lock held.
        unsafe {
            if *entry & PRESENT == 0 {
                *entry = frames::allocate()? | PRESENT | WRITE | user;
            }
            assert!(
                *entry & HUGE == 0,
                "{virt:#x} está dentro de una página grande"
            );
            table = *entry & ADDRESS;
        }
    }
    let entry = slot(table, virt, 0);
    // SAFETY: same as above.
    unsafe {
        assert!(*entry & PRESENT == 0, "{virt:#x} ya está mapeada");
        *entry = value;
    }
    Ok(())
}

/// Changes the frame of a page that already has one. Until `processor::forget` is called, some
/// processor may keep using the previous one.
pub(super) fn replace(root: u64, virt: u64, phys: u64, flags: u64) {
    let _lock = TABLES.lock();
    let entry = last(root, virt).expect("la página existe");
    // SAFETY: `last` returns a valid entry.
    unsafe {
        assert!(*entry & PRESENT != 0, "{virt:#x} no tiene marco");
        *entry = phys | flags | PRESENT;
    }
}

/// Allocates a frame filled with zeros and maps it.
pub fn map_new(root: u64, virt: u64, flags: u64) -> Result<(), OutOfMemory> {
    let phys = frames::allocate()?;
    map(root, virt, phys, flags).inspect_err(|_| {
        // SAFETY: the frame was never mapped.
        unsafe { frames::free(phys) };
    })
}

/// Removes a page and returns the frame it occupied. The intermediate tables are kept: they will be
/// needed again in the same area.
///
/// # Safety
/// Nobody may still be using that memory.
pub unsafe fn unmap(root: u64, virt: u64) -> Option<u64> {
    let phys = remove(root, virt)? & ADDRESS;
    processor::forget(root, virt..virt + PAGE_SIZE);
    Some(phys)
}

/// Removes the pages in a range, whose frames are not freed.
///
/// # Safety
/// Nobody may still be using that memory.
pub unsafe fn unmap_all(root: u64, range: Range<u64>) {
    let mut any = false;
    for page in range.clone().step_by(PAGE_SIZE as usize) {
        any |= remove(root, page).is_some();
    }
    if any {
        processor::forget(root, range);
    }
}

/// Like `unmap`, but it returns the whole entry, and some processor may still remember the page:
/// its frame cannot be touched until `processor::forget` is called.
fn remove(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let entry = last(root, virt)?;
    // SAFETY: `last` returns a valid entry.
    Some(unsafe { entry.replace(0) }).filter(|&value| value != 0)
}

/// Pages that have been removed.
#[derive(Default)]
pub struct Released {
    /// Those that had a frame of their own.
    pub private: u64,
    /// Those that had the frame of an image, which is still in use.
    pub shared: u64,
    /// Those that had never got one.
    pub lazy: u64,
    /// Those that were in the page file.
    pub away: u64,
}

/// Removes the pages in a range and frees their memory. It notifies the other processors once every
/// many pages, not on each one.
///
/// # Safety
/// Nobody may still be using that memory.
pub unsafe fn release(root: u64, range: Range<u64>) -> Released {
    const BATCH: usize = 128;
    let mut removed = [0; BATCH];
    let (mut waiting, mut total) = (0, Released::default());
    let (mut page, mut first) = (range.start, range.start);
    while page < range.end {
        match remove(root, page) {
            None => {}
            Some(entry) if entry & AWAY != 0 => {
                swap::forget(slot_of(entry));
                total.away += 1;
            }
            Some(entry) if entry & PRESENT == 0 => total.lazy += 1,
            Some(entry) => {
                removed[waiting] = entry;
                waiting += 1;
            }
        }
        // Skips in one go whatever does not even have tables: it can be huge.
        let step = granularity(root, page);
        page = (page / step + 1) * step;
        if waiting == BATCH || page >= range.end && waiting > 0 {
            processor::forget(root, first..page.min(range.end));
            for &entry in &removed[..waiting] {
                if entry & SHARED != 0 {
                    total.shared += 1;
                    continue;
                }
                total.private += 1;
                // SAFETY: nobody remembers it any more.
                unsafe { frames::free(entry & ADDRESS) };
            }
            (waiting, first) = (0, page);
        }
    }
    total
}

/// Whether the page has a frame of its own that has not been used since the last time this was
/// asked.
pub(super) fn is_idle(root: u64, virt: u64) -> bool {
    let _lock = TABLES.lock();
    let Some(entry) = last(root, virt) else {
        return false;
    };
    // SAFETY: `last` returns a valid entry, and the CPU only changes it atomically.
    let entry = unsafe { AtomicU64::from_ptr(entry) };
    let value = entry.load(Ordering::Relaxed);
    if value & PRESENT == 0 || value & SHARED != 0 {
        return false;
    }
    // A processor that still remembers the page may not set it again: it only makes the page look
    // less used than it is.
    entry.fetch_and(!ACCESSED, Ordering::Relaxed) & ACCESSED == 0
}

/// Whether the page has been written to. With `forgetting`, from now on it has not: some processor
/// may not notice until `processor::forget`.
pub(super) fn is_written(root: u64, virt: u64, forgetting: bool) -> bool {
    let _lock = TABLES.lock();
    let Some(entry) = last(root, virt) else {
        return false;
    };
    // SAFETY: as in `is_idle`.
    let entry = unsafe { AtomicU64::from_ptr(entry) };
    let before = match forgetting {
        true => entry.fetch_and(!DIRTY, Ordering::Relaxed),
        false => entry.load(Ordering::Relaxed),
    };
    before & PRESENT != 0 && before & DIRTY != 0
}

/// Notes down that the kernel has written to a page of the program, which the CPU does not see.
pub(super) fn note_written(root: u64, virt: u64) {
    let _lock = TABLES.lock();
    if let Some(entry) = last(root, virt) {
        // SAFETY: as in `is_idle`.
        unsafe { AtomicU64::from_ptr(entry) }.fetch_or(DIRTY, Ordering::Relaxed);
    }
}

/// Takes the frame away from a page, which keeps its permissions, and returns its entry. Until
/// `processor::forget` is called, some processor may keep using it.
pub(super) fn send_away(root: u64, virt: u64) -> u64 {
    let _lock = TABLES.lock();
    let entry = last(root, virt).expect("la página existe");
    // SAFETY: as in `is_idle`.
    let entry = unsafe { AtomicU64::from_ptr(entry) };
    // Nobody sees it halfway: whoever touches it waits for the lock of the address space.
    entry.fetch_and(!PRESENT, Ordering::SeqCst)
}

/// Records where the contents of a page that `send_away` has taken the frame from are.
pub(super) fn settle_away(root: u64, virt: u64, entry: u64, slot: u64) {
    let flags = entry & (USER | WRITE | COPY | NO_EXECUTE);
    change(root, virt, slot * PAGE_SIZE | flags | AWAY);
}

/// Gives a page back the entry it had.
pub(super) fn restore(root: u64, virt: u64, entry: u64) {
    change(root, virt, entry);
}

fn change(root: u64, virt: u64, value: u64) {
    let _lock = TABLES.lock();
    let entry = last(root, virt).expect("la página existe");
    // SAFETY: `last` returns a valid entry.
    unsafe { *entry = value };
}

/// The place in the page file of an entry with `AWAY`.
pub(super) fn slot_of(entry: u64) -> u64 {
    (entry & ADDRESS) / PAGE_SIZE
}

/// Changes the permissions of a page and returns its previous entry. Until `processor::forget` is
/// called, some processor may keep using the previous ones.
pub(super) fn set_flags(root: u64, virt: u64, flags: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let entry = last(root, virt)?;
    // SAFETY: `last` returns a valid entry.
    let old = unsafe { *entry };
    if old == 0 {
        return None;
    }
    if old & DEVICE != 0 {
        const KIND: u64 = NO_CACHE | WRITE_COMBINING;
        // SAFETY: same as above.
        unsafe { *entry = old & (ADDRESS | PRESENT | SHARED | DEVICE | KIND) | flags };
        return Some(old);
    }
    // What is shared is never written to.
    let flags = match old & SHARED != 0 && flags & WRITE != 0 {
        true => flags & !WRITE | COPY,
        false => flags,
    };
    // SAFETY: same as above.
    unsafe { *entry = old & (ADDRESS | PRESENT | SHARED | LAZY | AWAY | DIRTY) | flags };
    Some(old)
}

/// Entry of a 4 KiB page, if it is mapped or has been requested (`LAZY`).
pub(super) fn entry(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    // SAFETY: `last` returns a valid entry.
    last(root, virt)
        .map(|entry| unsafe { *entry })
        .filter(|&value| value != 0)
}

/// Where the entry of a 4 KiB page is, if its tables exist.
fn last(root: u64, virt: u64) -> Option<*mut u64> {
    let mut table = root;
    for level in (1..=3).rev() {
        // SAFETY: valid tables are walked; the caller holds the lock.
        let value = unsafe { *slot(table, virt, level) };
        if value & PRESENT == 0 {
            return None;
        }
        assert!(
            value & HUGE == 0,
            "{virt:#x} está dentro de una página grande"
        );
        table = value & ADDRESS;
    }
    Some(slot(table, virt, 0))
}

/// Size of what is described by the last entry that exists for an address: one page, or a whole
/// unmapped stretch.
pub(super) fn granularity(root: u64, virt: u64) -> u64 {
    let _lock = TABLES.lock();
    let mut table = root;
    for level in (1..=3).rev() {
        // SAFETY: valid tables are walked with the lock held.
        let value = unsafe { *slot(table, virt, level) };
        if value & PRESENT == 0 || value & HUGE != 0 {
            return PAGE_SIZE << (9 * level);
        }
        table = value & ADDRESS;
    }
    PAGE_SIZE
}

/// Physical address of the frame an entry points to.
pub(super) fn address_of(entry: u64) -> u64 {
    entry & ADDRESS
}

/// Physical address that corresponds to a virtual one.
pub fn translate(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let (entry, level) = find(root, virt)?;
    let offset_mask = (PAGE_SIZE << (9 * level)) - 1;
    // SAFETY: `find` returns a valid entry.
    Some(unsafe { *entry } & ADDRESS & !offset_mask | virt & offset_mask)
}

/// Final entry of an address and its level (0: 4 KiB page).
fn find(root: u64, virt: u64) -> Option<(*mut u64, u32)> {
    let mut table = root;
    for level in (0..=3).rev() {
        let entry = slot(table, virt, level);
        // SAFETY: valid tables are walked; the caller holds the lock.
        let value = unsafe { *entry };
        if value & PRESENT == 0 {
            return None;
        }
        if level == 0 || value & HUGE != 0 {
            return Some((entry, level));
        }
        table = value & ADDRESS;
    }
    None
}
