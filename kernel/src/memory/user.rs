//! Address space of a process: the lower half is its own and the upper half, the kernel's.
//!
//! The kernel never uses a user pointer directly: `read` and `write` walk the page tables, check
//! the permissions and copy through the direct map. A bad pointer gives an error, not a page fault.
//!
//! What a program requests takes up no memory until it touches it. What it reads from an executable
//! is the same memory for all the programs that use it, and on writing to it, it gets a copy.

use super::paging::{
    self, AWAY, COPY, NO_CACHE, NO_EXECUTE, PRESENT, SHARED, USER, WRITE, WRITE_COMBINING,
};
use super::{PAGE_SIZE, frames, phys_to_virt, swap};
use crate::arch::processor;
use crate::job::Job;
use crate::pe::{Image, Placement};
use crate::scheduler;
use crate::section::{Body, Section};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{MemoryBasicInformation, Status, memory};
use comun::random;
use core::mem::{MaybeUninit, size_of};
use core::ops::Range;
use core::slice;
use core::sync::atomic::{AtomicU64, Ordering};

/// Reservations start at multiples of 64 KiB, as in Windows.
pub const GRANULARITY: u64 = 0x1_0000;
const LOWEST: u64 = 0x1_0000;
/// The last 64 KiB are left unused: that way a `syscall` instruction can never return to a
/// non-canonical address.
pub const HIGHEST: u64 = 0x0000_7FFF_FFFF_0000;

/// Pages entitled to a frame of their own, of all the processes.
static COMMITTED: AtomicU64 = AtomicU64::new(0);

/// The pages requested by all the processes together and how many are allowed. They can exceed the
/// memory there is, because hardly any program uses everything it requests. If it still runs out,
/// whoever touches a new page gets an exception.
pub fn commitment() -> (u64, u64) {
    (
        COMMITTED.load(Ordering::Relaxed),
        2 * frames::stats().1 as u64 + swap::room().0,
    )
}

/// Requests pages that do not belong to any process, but to those that share them.
pub fn charge_shared(pages: u64) -> Result<(), Status> {
    let (committed, limit) = commitment();
    if committed.saturating_add(pages) > limit {
        return Err(Status::COMMITMENT_LIMIT);
    }
    COMMITTED.fetch_add(pages, Ordering::Relaxed);
    Ok(())
}

pub fn discharge_shared(pages: u64) {
    COMMITTED.fetch_sub(pages, Ordering::Relaxed);
}

/// Where the memory that a program requests without saying where begins. Not all of them can cope
/// with it being just anywhere, and they say so in their file.
#[derive(Clone, Copy, PartialEq)]
pub enum Scatter {
    /// At the lowest address.
    None,
    /// Not much further up.
    Low,
    /// Anywhere in a terabyte, and the stacks each on their own side.
    Wide,
}

/// The terabyte. It is far from the addresses that executables usually ask for.
const WIDE_AREA: Range<u64> = 0x100_0000_0000..0x200_0000_0000;
const LOW_SLOTS: u64 = 256;

pub struct AddressSpace {
    root: u64,
    /// The first place that is looked at.
    lowest: u64,
    scatter: Scatter,
    /// Reserved regions, by their start.
    regions: BTreeMap<u64, Region>,
    // Page counts. They also change on reading, with `&self`.
    /// With a frame of their own.
    private: AtomicU64,
    /// With the frame of an image, which others can use.
    shared: AtomicU64,
    /// Entitled to one of their own, whether they already have it or not.
    committed: AtomicU64,
    peak_used: AtomicU64,
    peak_committed: AtomicU64,
    /// Bytes of reserved addresses.
    reserved: u64,
    peak_reserved: u64,
    /// The pages that the program wants always in memory.
    locked: BTreeSet<u64>,
    /// The reservations of which it wants to know what has been written.
    watched: BTreeSet<u64>,
    /// The pages that the program hands out itself: the frame of each one, and where it is. The
    /// number it is given is not that of the frame, which is nobody's business.
    physical: BTreeMap<u64, (u64, Option<u64>)>,
    next_physical: u64,
    /// Where to go on looking for pages that are not used.
    hand: AtomicU64,
    /// The jobs the process is in, which also keep count, and its number.
    jobs: Vec<Arc<Job>>,
    process: u64,
}

/// How much a process takes up, in bytes.
#[derive(Clone, Copy, Default)]
pub struct Usage {
    /// What it is using, with the parts of its DLLs that others may be using.
    pub memory: u64,
    pub peak_memory: u64,
    /// Of the above, what is only its own.
    pub private: u64,
    /// What it has requested only for itself, even if it does not use it yet.
    pub committed: u64,
    pub peak_committed: u64,
    pub reserved: u64,
    pub peak_reserved: u64,
}

struct Region {
    size: u64,
    /// The one requested on reserving it, only to report it.
    protection: u32,
    kind: u32,
    /// In a stack, the lowest address it can grow to.
    stack_limit: Option<u64>,
    /// The image its contents come from.
    image: Option<Arc<Placement>>,
    /// The shared memory it shows.
    view: Option<View>,
    /// The program puts its own pages in it.
    is_physical: bool,
    /// There is nothing yet: it waits for something to be put in its place.
    is_placeholder: bool,
}

/// A piece of a section placed in a process.
struct View {
    body: Arc<Body>,
    /// At which page of the section it starts.
    first: u64,
    /// What the process changes is only its own.
    copies: bool,
    /// Whether the others see what it changes.
    writes: bool,
    /// Whether it can be given write permission.
    can_write: bool,
    /// Whether a copy of the process also has it.
    is_inherited: bool,
}

impl Drop for View {
    fn drop(&mut self) {
        if self.writes {
            self.body.remove_writer();
        }
    }
}

impl Region {
    /// Whether its contents belong only to the process, and not to a file or a section.
    fn is_private(&self) -> bool {
        self.image.is_none() && self.view.is_none() && !self.is_physical
    }
}

/// What has happened on touching a page that the CPU could not access.
pub enum Touch {
    /// Now it can.
    Done,
    /// The stack has reached its limit.
    Overflow,
    /// It is entitled to it, but there is no memory or the disk cannot be read.
    Failed(Status),
    NotMine,
}

// What the CPU gives on a page fault.
const WRITING: u64 = 1 << 1;
const EXECUTING: u64 = 1 << 4;

/// Part of the stack that is set aside to be able to handle its own overflow.
const STACK_RESERVE: u64 = 0x8000;
const STACK_SIZES: core::ops::RangeInclusive<u64> = 0x2_0000..=0x400_0000;

fn page_flags(protection: u32) -> Result<u64, Status> {
    const EXECUTABLE: u32 = memory::EXECUTE
        | memory::EXECUTE_READ
        | memory::EXECUTE_READ_WRITE
        | memory::EXECUTE_WRITE_COPY;
    let protection = match protection & EXECUTABLE {
        0 => protection,
        _ => protection & !memory::TARGETS,
    };
    Ok(match protection {
        // Present, but not for user mode.
        memory::NO_ACCESS => NO_EXECUTE,
        memory::READ_ONLY => USER | NO_EXECUTE,
        memory::READ_WRITE | memory::WRITE_COPY => USER | WRITE | NO_EXECUTE,
        memory::EXECUTE | memory::EXECUTE_READ => USER,
        memory::EXECUTE_READ_WRITE | memory::EXECUTE_WRITE_COPY => USER | WRITE,
        _ => return Err(Status::INVALID_PAGE_PROTECTION),
    })
}

fn protection_of(entry: u64) -> u32 {
    match (
        entry & USER != 0,
        entry & (WRITE | COPY) != 0,
        entry & NO_EXECUTE == 0,
    ) {
        (false, ..) => memory::NO_ACCESS,
        (_, false, false) => memory::READ_ONLY,
        (_, true, false) => memory::READ_WRITE,
        (_, false, true) => memory::EXECUTE_READ,
        (_, true, true) => memory::EXECUTE_READ_WRITE,
    }
}

/// Whole pages that a range touches.
fn pages(base: u64, size: u64) -> Result<Range<u64>, Status> {
    let end = base.checked_add(size).ok_or(Status::INVALID_PARAMETER)?;
    if size == 0 || end > HIGHEST {
        return Err(Status::INVALID_PARAMETER);
    }
    Ok(base / PAGE_SIZE * PAGE_SIZE..end.next_multiple_of(PAGE_SIZE))
}

fn each_page(range: &Range<u64>) -> impl Iterator<Item = u64> + use<> {
    range.clone().step_by(PAGE_SIZE as usize)
}

fn any_place() -> u64 {
    let slots = (WIDE_AREA.end - WIDE_AREA.start) / GRANULARITY;
    WIDE_AREA.start + random::below(slots) * GRANULARITY
}

impl AddressSpace {
    pub fn new(scatter: Scatter) -> Result<Self, Status> {
        Ok(Self {
            root: paging::new_root().map_err(|_| Status::NO_MEMORY)?,
            lowest: match scatter {
                Scatter::None => LOWEST,
                Scatter::Low => LOWEST + random::below(LOW_SLOTS) * GRANULARITY,
                Scatter::Wide => any_place(),
            },
            scatter,
            regions: BTreeMap::new(),
            private: AtomicU64::new(0),
            shared: AtomicU64::new(0),
            committed: AtomicU64::new(0),
            peak_used: AtomicU64::new(0),
            peak_committed: AtomicU64::new(0),
            reserved: 0,
            peak_reserved: 0,
            locked: BTreeSet::new(),
            watched: BTreeSet::new(),
            physical: BTreeMap::new(),
            next_physical: 1,
            hand: AtomicU64::new(0),
            jobs: Vec::new(),
            process: 0,
        })
    }

    /// From now on, what the process has requested also counts in those jobs.
    pub fn join(&mut self, process: u64, jobs: &[Arc<Job>]) {
        self.process = process;
        let committed = self.committed.load(Ordering::Relaxed) * PAGE_SIZE;
        jobs.iter().for_each(|job| job.charge(committed, committed));
        self.jobs.extend_from_slice(jobs);
    }

    pub fn usage(&self) -> Usage {
        let bytes = |pages: &AtomicU64| pages.load(Ordering::Relaxed) * PAGE_SIZE;
        Usage {
            memory: bytes(&self.private) + bytes(&self.shared),
            peak_memory: bytes(&self.peak_used),
            private: bytes(&self.private),
            committed: bytes(&self.committed),
            peak_committed: bytes(&self.peak_committed),
            reserved: self.reserved,
            peak_reserved: self.peak_reserved,
        }
    }

    /// Counts requested pages.
    fn charge(&self, pages: u64) {
        COMMITTED.fetch_add(pages, Ordering::Relaxed);
        let committed = self.committed.fetch_add(pages, Ordering::Relaxed) + pages;
        self.peak_committed.fetch_max(committed, Ordering::Relaxed);
        for job in &self.jobs {
            job.charge(pages * PAGE_SIZE, committed * PAGE_SIZE);
        }
    }

    fn discharge(&self, pages: u64) {
        COMMITTED.fetch_sub(pages, Ordering::Relaxed);
        self.committed.fetch_sub(pages, Ordering::Relaxed);
        self.jobs
            .iter()
            .for_each(|job| job.discharge(pages * PAGE_SIZE));
    }

    /// Maps a page that had no frame, and counts it.
    fn add_page(&self, page: u64, frame: u64, flags: u64) -> Result<(), Status> {
        paging::map(self.root, page, frame, flags).map_err(|_| Status::NO_MEMORY)?;
        let kind = match flags & SHARED {
            0 => &self.private,
            _ => &self.shared,
        };
        kind.fetch_add(1, Ordering::Relaxed);
        let used = self.private.load(Ordering::Relaxed) + self.shared.load(Ordering::Relaxed);
        self.peak_used.fetch_max(used, Ordering::Relaxed);
        Ok(())
    }

    /// Maps a new frame, with a copy of another one if given.
    fn add_private(&self, page: u64, source: Option<u64>, flags: u64) -> Result<(), Status> {
        let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
        if let Some(source) = source {
            copy_frame(source, frame);
        }
        self.add_page(page, frame, flags).inspect_err(|_| {
            // SAFETY: the frame was never mapped.
            unsafe { frames::free(frame) };
        })
    }

    /// Sends up to `wanted` pages to the page file, starting with those that have gone longest without
    /// being used. Returns how many.
    pub fn send_away(&self, wanted: usize) -> usize {
        let mut sent = 0;
        while sent < wanted {
            let mut pages = [0; swap::TOGETHER];
            let count = self.idle_pages(&mut pages[..(wanted - sent).min(swap::TOGETHER)]);
            if count == 0 {
                break;
            }
            match self.send_these_away(&pages[..count]) {
                Ok(count) => sent += count,
                Err(_) => break,
            }
        }
        sent
    }

    /// Looks for pages that have not been used lately. It goes round at most twice: the first time
    /// around it may find them all in use.
    fn idle_pages(&self, found: &mut [u64]) -> usize {
        let (mut page, mut count, mut rounds) = (self.hand.load(Ordering::Relaxed), 0, 0);
        while count < found.len() && rounds < 3 {
            let region = self.region(page).or_else(|| {
                self.regions
                    .range(page..)
                    .next()
                    .map(|(&at, one)| (at, one))
            });
            let Some((start, region)) = region else {
                (page, rounds) = (0, rounds + 1);
                continue;
            };
            page = page.max(start);
            while page < start + region.size && count < found.len() {
                let stays = self.locked.contains(&page) || self.watched.contains(&start);
                if !stays && paging::is_idle(self.root, page) && !found[..count].contains(&page) {
                    found[count] = page;
                    count += 1;
                }
                let step = paging::granularity(self.root, page);
                page = (page / step + 1) * step;
            }
        }
        self.hand.store(page, Ordering::Relaxed);
        count
    }

    /// Not all of them may fit together in the file: returns how many have gone.
    fn send_these_away(&self, pages: &[u64]) -> Result<usize, Status> {
        let mut entries = [0; swap::TOGETHER];
        let mut taken = [0; swap::TOGETHER];
        let count = pages.len();
        for (at, &page) in pages.iter().enumerate() {
            entries[at] = paging::send_away(self.root, page);
            taken[at] = paging::address_of(entries[at]);
        }
        let first = pages.iter().min().copied().unwrap_or_default();
        let last = pages.iter().max().copied().unwrap_or_default();
        processor::forget(self.root, first..last + PAGE_SIZE);
        // From here on nobody can change them: whoever touches them waits for this lock.
        let stored = swap::store(&taken[..count]);
        let count = stored.as_ref().map_or(0, |&(_, count)| count);
        for (&page, &entry) in pages.iter().zip(&entries).skip(count) {
            paging::restore(self.root, page, entry);
        }
        let (slot, _) = stored?;
        for (at, &page) in pages[..count].iter().enumerate() {
            paging::settle_away(self.root, page, entries[at], slot + at as u64);
            // SAFETY: no processor remembers it.
            unsafe { frames::free(taken[at]) };
        }
        self.private.fetch_sub(count as u64, Ordering::Relaxed);
        Ok(count)
    }

    /// Repeats something as long as memory is missing and there is somewhere to get it from.
    fn with_room<T>(&self, action: impl Fn() -> Result<T, Status>) -> Result<T, Status> {
        /// Between all of them, a few seconds.
        const TRIES: usize = 100;
        const PAUSE_MS: u64 = 20;
        let mut result = action();
        for _ in 0..TRIES {
            if !matches!(result, Err(Status::NO_MEMORY)) || !swap::has_room() {
                break;
            }
            if self.send_away(swap::TOGETHER) == 0 {
                // It has nothing of its own, or the file is growing.
                swap::hurry();
                scheduler::sleep_ms(PAUSE_MS);
            }
            result = action();
        }
        swap::hurry();
        result
    }

    /// Makes a page usable now, and returns it: if it had no frame it gives it one, and if it is
    /// going to change and belongs to everyone, it makes a copy.
    fn settle(&self, page: u64, entry: u64, writing: bool) -> Result<u64, Status> {
        if entry & PRESENT != 0 && (!writing || entry & SHARED == 0 || entry & WRITE != 0) {
            return Ok(entry);
        }
        self.with_room(|| self.try_to_settle(page, entry, writing))
    }

    /// Brings a page back from the page file.
    fn bring_back(&self, page: u64, entry: u64) -> Result<(), Status> {
        let flags = entry & (USER | WRITE | COPY | NO_EXECUTE);
        let slot = paging::slot_of(entry);
        let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
        swap::fetch(slot, frame)
            .and_then(|()| self.add_page(page, frame, flags))
            .inspect_err(|_| {
                // SAFETY: the frame was never mapped.
                unsafe { frames::free(frame) };
            })?;
        swap::forget(slot);
        Ok(())
    }

    fn try_to_settle(&self, page: u64, entry: u64, writing: bool) -> Result<u64, Status> {
        let flags = entry & (USER | WRITE | COPY | NO_EXECUTE);
        let own = match flags & COPY {
            0 => flags,
            _ => flags & !COPY | WRITE,
        };
        let found = self.region(page);
        let view = found.and_then(|(start, region)| {
            let view = region.view.as_ref()?;
            Some((view, view.first + (page - start) / PAGE_SIZE))
        });
        if entry & PRESENT != 0 {
            if let Some((view, index)) = view.filter(|(view, _)| !view.copies) {
                // Now it is known that it is going to change.
                let frame = view.body.frame(index, true)?;
                paging::replace(self.root, page, frame, own | SHARED);
                processor::forget(self.root, page..page + PAGE_SIZE);
                return paging::entry(self.root, page).ok_or(Status::ACCESS_VIOLATION);
            }
            let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
            copy_frame(paging::address_of(entry), frame);
            paging::replace(self.root, page, frame, own);
            processor::forget(self.root, page..page + PAGE_SIZE);
            self.shared.fetch_sub(1, Ordering::Relaxed);
            self.private.fetch_add(1, Ordering::Relaxed);
            self.charge(1);
        } else if entry & AWAY != 0 {
            self.bring_back(page, entry)?;
        } else if let Some((view, index)) = view {
            let frame = view.body.frame(index, writing && !view.copies)?;
            if writing && view.copies {
                self.add_private(page, Some(frame), own)?;
                self.charge(1);
            } else {
                // Until it is written to, it is not known whether it changes.
                let flags = match own & WRITE {
                    0 => own,
                    _ if writing => own,
                    _ => own & !WRITE | COPY,
                };
                self.add_page(page, frame, flags | SHARED)?;
            }
        } else {
            let image = found.and_then(|(_, region)| region.image.as_ref());
            match image {
                Some(image) if !image.is_blank(page) => {
                    let frame = image.frame(page)?;
                    if writing {
                        self.add_private(page, Some(frame), own)?;
                        self.charge(1);
                    } else {
                        let copied = match own & WRITE {
                            0 => own,
                            _ => own & !WRITE | COPY,
                        };
                        self.add_page(page, frame, copied | SHARED)?;
                    }
                }
                _ => {
                    self.add_private(page, None, own)?;
                    if image.is_some() {
                        self.charge(1);
                    }
                }
            }
        }
        paging::entry(self.root, page).ok_or(Status::ACCESS_VIOLATION)
    }

    /// The reservation an address is in, and where it starts.
    fn region(&self, address: u64) -> Option<(u64, &Region)> {
        let (&start, region) = self.regions.range(..=address).next_back()?;
        (address < start + region.size).then_some((start, region))
    }

    pub fn root(&self) -> u64 {
        self.root
    }

    /// The first place from an address on where that fits.
    fn first_gap(&self, from: u64, size: u64) -> Option<u64> {
        let mut start = match self.region(from) {
            Some((other, region)) => (other + region.size).next_multiple_of(GRANULARITY),
            None => from,
        };
        for (&other, region) in self.regions.range(start..) {
            if start + size <= other {
                break;
            }
            start = (other + region.size).next_multiple_of(GRANULARITY);
        }
        (start + size <= HIGHEST).then_some(start)
    }

    /// Like `reserve`, for what must not be found from the address of anything else: the stacks and
    /// what the system keeps for each program.
    pub fn reserve_apart(&mut self, size: u64) -> Result<(u64, u64), Status> {
        const TRIES: usize = 8;
        if self.scatter == Scatter::Wide {
            for _ in 0..TRIES {
                if let Ok(found) = self.reserve(Some(any_place()), size) {
                    return Ok(found);
                }
            }
        }
        self.reserve(None, size)
    }

    /// Sets addresses aside without giving them memory. Returns the start and the size.
    pub fn reserve(&mut self, base: Option<u64>, size: u64) -> Result<(u64, u64), Status> {
        if size == 0 || size > HIGHEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let (start, end) = match base {
            Some(base) => {
                let start = base / GRANULARITY * GRANULARITY;
                let end = pages(base, size)?.end;
                if start < LOWEST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let before = self.regions.range(..end).next_back();
                if before.is_some_and(|(&other, region)| other + region.size > start) {
                    return Err(Status::CONFLICTING_ADDRESSES);
                }
                (start, end)
            }
            None => {
                let size = size.next_multiple_of(PAGE_SIZE);
                let start = self.first_gap(self.lowest, size);
                let start = start.or_else(|| self.first_gap(LOWEST, size));
                let start = start.ok_or(Status::NO_MEMORY)?;
                (start, start + size)
            }
        };
        let region = Region {
            size: end - start,
            protection: memory::READ_WRITE,
            kind: memory::PRIVATE,
            stack_limit: None,
            image: None,
            view: None,
            is_physical: false,
            is_placeholder: false,
        };
        self.regions.insert(start, region);
        self.reserved += end - start;
        self.peak_reserved = self.peak_reserved.max(self.reserved);
        Ok((start, end - start))
    }

    /// Records what a reservation is, for `query`.
    pub fn describe(&mut self, base: u64, kind: u32, protection: u32) {
        if let Some(region) = self.regions.get_mut(&base) {
            (region.kind, region.protection) = (kind, protection);
        }
    }

    /// Fills a reservation with an image, which will be read as it is used.
    pub fn attach(&mut self, base: u64, image: Arc<Placement>) -> Result<(), Status> {
        // Before anything else, because which pages are counted depends on it.
        let region = self.regions.get_mut(&base);
        region.ok_or(Status::INVALID_PARAMETER)?.image = Some(image.clone());
        for (range, protection) in image.parts() {
            let flags = page_flags(protection)?;
            for page in each_page(&pages(range.start, range.end - range.start)?) {
                if paging::set_flags(self.root, page, flags).is_none() {
                    paging::promise(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
                }
            }
        }
        Ok(())
    }

    /// Shows a piece of a section. Returns where it has ended up and how large it is.
    pub fn attach_section(
        &mut self,
        base: Option<u64>,
        section: &Section,
        offset: u64,
        size: u64,
        protection: u32,
        may_write: bool,
        replaces: bool,
    ) -> Result<(u64, u64), Status> {
        // In the place of another thing, any page is valid.
        let unit = if replaces { PAGE_SIZE } else { GRANULARITY };
        if !offset.is_multiple_of(unit) {
            return Err(Status::MAPPED_ALIGNMENT);
        }
        let limit = section.size.next_multiple_of(PAGE_SIZE);
        let left = limit.checked_sub(offset).filter(|&left| left > 0);
        let left = left.ok_or(Status::INVALID_VIEW_SIZE)?;
        let size = if size == 0 { left } else { size };
        if size > left {
            return Err(Status::INVALID_VIEW_SIZE);
        }
        if !section.allows(protection) {
            return Err(Status::SECTION_PROTECTION);
        }
        let flags = page_flags(protection)?;
        let copies = matches!(protection, memory::WRITE_COPY | memory::EXECUTE_WRITE_COPY);
        if flags & WRITE != 0 && !copies && !may_write {
            return Err(Status::ACCESS_DENIED);
        }
        let (base, size) = match replaces {
            true => self.replace_placeholder(base.unwrap_or(0), size)?,
            false => self.reserve(base, size)?,
        };
        let can_write = !copies && may_write && section.allows(memory::READ_WRITE);
        let writes = can_write && flags & WRITE != 0;
        if writes {
            section.body.add_writer();
        }
        let view = View {
            body: section.body.clone(),
            first: offset / PAGE_SIZE,
            copies,
            writes,
            can_write,
            is_inherited: true,
        };
        if let Some(region) = self.regions.get_mut(&base) {
            region.view = Some(view);
        }
        self.describe(base, memory::MAPPED, protection);
        for page in each_page(&(base..base + size)) {
            if paging::promise(self.root, page, flags).is_err() {
                match replaces {
                    true => self.keep_placeholder(base, size)?,
                    false => self.release(base)?,
                };
                return Err(Status::NO_MEMORY);
            }
        }
        Ok((base, size))
    }

    /// Whether that piece of a section is there.
    pub fn shows(&self, base: u64, body: &Arc<Body>) -> bool {
        let region = self.regions.get(&base);
        let view = region.and_then(|region| region.view.as_ref());
        view.is_some_and(|view| Arc::ptr_eq(&view.body, body))
    }

    /// The copies of the process will not have this piece of a section.
    pub fn keep_apart(&mut self, base: u64) {
        let region = self.regions.get_mut(&base);
        if let Some(view) = region.and_then(|region| region.view.as_mut()) {
            view.is_inherited = false;
        }
    }

    /// Another one with the same in the same places. What is only of this one is copied, and what
    /// it shares is shared by both. Nobody may be using it meanwhile.
    pub fn duplicate(&self) -> Result<Self, Status> {
        const KEPT: u64 = USER | WRITE | COPY | NO_EXECUTE | NO_CACHE | WRITE_COMBINING;
        let own = self.committed.load(Ordering::Relaxed);
        let (committed, limit) = commitment();
        if committed + own > limit {
            return Err(Status::COMMITMENT_LIMIT);
        }
        let mut new = Self::new(self.scatter)?;
        new.lowest = self.lowest;
        for (&start, region) in &self.regions {
            let view = region.view.as_ref();
            // The pages that the program hands out are only its own.
            if region.is_physical || view.is_some_and(|view| !view.is_inherited) {
                continue;
            }
            let view = view.map(|view| {
                if view.writes {
                    view.body.add_writer();
                }
                View {
                    body: view.body.clone(),
                    ..*view
                }
            });
            let copy = Region {
                view,
                image: region.image.clone(),
                ..*region
            };
            let is_private = region.is_private();
            new.regions.insert(start, copy);
            new.reserved += region.size;
            let end = start + region.size;
            let mut page = start;
            while page < end {
                let Some(mut entry) = paging::entry(self.root, page) else {
                    let step = paging::granularity(self.root, page);
                    page = (page / step + 1) * step;
                    continue;
                };
                if entry & (PRESENT | AWAY) == AWAY {
                    entry = self.settle(page, entry, false)?;
                }
                let flags = entry & KEPT;
                let source = paging::address_of(entry);
                let is_own = entry & PRESENT != 0 && entry & SHARED == 0;
                if is_own {
                    new.with_room(|| new.add_private(page, Some(source), flags))?;
                } else if entry & PRESENT != 0 {
                    new.add_page(page, source, flags | SHARED)?;
                } else {
                    paging::promise(new.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
                }
                // Of an image or a section, only the pages it has copied count.
                if is_private || is_own {
                    new.charge(1);
                }
                page += PAGE_SIZE;
            }
        }
        new.peak_reserved = new.reserved;
        Ok(new)
    }

    /// Whether it is a piece of a section, which is only removed whole and in its own way.
    pub fn is_view(&self, address: u64) -> bool {
        self.region(address)
            .is_some_and(|(_, region)| region.view.is_some())
    }

    /// What it shows, to save it to its file.
    pub fn body_of(&self, address: u64) -> Option<Arc<Body>> {
        let view = self.region(address)?.1.view.as_ref()?;
        Some(view.body.clone())
    }

    /// Reserves a stack, which gets memory as it is used. Returns its start and its top.
    pub fn reserve_stack(&mut self, size: u64) -> Result<(u64, u64), Status> {
        let size = size
            .clamp(*STACK_SIZES.start(), *STACK_SIZES.end())
            .next_multiple_of(GRANULARITY);
        let (base, size) = self.reserve_apart(size)?;
        if let Some(region) = self.regions.get_mut(&base) {
            region.stack_limit = Some(base + STACK_RESERVE);
        }
        // The first page is always used.
        self.commit(base + size - PAGE_SIZE, PAGE_SIZE, memory::READ_WRITE)
            .inspect_err(|_| {
                let _ = self.release(base);
            })?;
        Ok((base, base + size))
    }

    /// Handles a page fault. `error` is the code the CPU gives.
    /// Which of the kinds of `PageFault_TypeGroup1` it is going to be, if it can be solved.
    pub fn fault_kind(&self, address: u64, error: u64) -> u8 {
        const TRANSITION: u8 = 10;
        const DEMAND_ZERO: u8 = 11;
        const COPY_ON_WRITE: u8 = 12;
        const HARD: u8 = 14;
        let page = address / PAGE_SIZE * PAGE_SIZE;
        match paging::entry(self.root, page) {
            Some(entry) if entry & PRESENT != 0 && error & WRITING != 0 => COPY_ON_WRITE,
            Some(entry) if entry & (PRESENT | AWAY) == AWAY => HARD,
            _ => match self.region(address) {
                Some((_, region)) if !region.is_private() => TRANSITION,
                _ => DEMAND_ZERO,
            },
        }
    }

    pub fn touch(&mut self, address: u64, error: u64) -> Touch {
        // Another thread of the process may have fixed it between the fault and now.
        if self.allows(address, error) {
            return Touch::Done;
        }
        if address >= HIGHEST {
            return Touch::NotMine;
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let Some(entry) = paging::entry(self.root, page) else {
            return self.touch_stack(address);
        };
        let writing = error & WRITING != 0;
        if entry & USER == 0
            || writing && entry & (WRITE | COPY) == 0
            || error & EXECUTING != 0 && entry & NO_EXECUTE != 0
        {
            return Touch::NotMine;
        }
        match self.settle(page, entry, writing) {
            Ok(_) => Touch::Done,
            Err(error) => Touch::Failed(error),
        }
    }

    /// Gives memory to a stack page that did not have it yet.
    fn touch_stack(&mut self, address: u64) -> Touch {
        let Some((&base, region)) = self.regions.range_mut(..=address).next_back() else {
            return Touch::NotMine;
        };
        match &mut region.stack_limit {
            Some(limit) if address < base + region.size => {
                if address < *limit {
                    // There is room left to handle the exception, but only once.
                    let last = base + PAGE_SIZE;
                    if *limit == last {
                        return Touch::NotMine;
                    }
                    *limit = last;
                    return Touch::Overflow;
                }
            }
            _ => return Touch::NotMine,
        }
        if self.grow(address) {
            Touch::Done
        } else {
            Touch::NotMine
        }
    }

    /// Whether the memory now allows the access that failed.
    fn allows(&self, address: u64, error: u64) -> bool {
        if address >= HIGHEST {
            return false;
        }
        paging::entry(self.root, address).is_some_and(|entry| {
            entry & PRESENT != 0
                && entry & USER != 0
                && (error & WRITING == 0 || entry & WRITE != 0)
                && (error & EXECUTING == 0 || entry & NO_EXECUTE == 0)
        })
    }

    fn grow(&self, address: u64) -> bool {
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let is_stack = self
            .region(page)
            .and_then(|(_, region)| region.stack_limit)
            .is_some_and(|limit| page >= limit);
        let grown = is_stack
            && paging::entry(self.root, page).is_none()
            && self
                .with_room(|| self.add_private(page, None, USER | WRITE | NO_EXECUTE))
                .is_ok();
        if grown {
            self.charge(1);
        }
        grown
    }

    /// Describes the equal pages there are from an address on.
    pub fn query(&self, address: u64) -> Result<MemoryBasicInformation, Status> {
        if address >= HIGHEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let Some((start, region)) = self.region(page) else {
            let next = self.regions.range(page..).next();
            return Ok(MemoryBasicInformation {
                base: page,
                size: next.map_or(HIGHEST, |(&start, _)| start) - page,
                state: memory::FREE,
                protection: memory::NO_ACCESS,
                ..Default::default()
            });
        };
        let state_of = |page| match paging::entry(self.root, page) {
            Some(entry) => (memory::COMMIT, protection_of(entry)),
            None => (memory::RESERVE, 0),
        };
        let (state, protection) = state_of(page);
        let end = start + region.size;
        let mut last = page + PAGE_SIZE;
        while last < end && state_of(last) == (state, protection) {
            // What does not even have tables is skipped in one go.
            let step = match state {
                memory::RESERVE => paging::granularity(self.root, last),
                _ => PAGE_SIZE,
            };
            last = (last / step + 1) * step;
        }
        Ok(MemoryBasicInformation {
            base: page,
            allocation_base: start,
            allocation_protection: region.protection,
            size: last.min(end) - page,
            state,
            protection,
            kind: region.kind,
            ..Default::default()
        })
    }

    /// Is the whole range within a single reservation?
    fn check_reserved(&self, range: &Range<u64>) -> Result<(), Status> {
        let region = self.regions.range(..=range.start).next_back();
        match region {
            Some((_, region)) if region.is_placeholder => Err(Status::CONFLICTING_ADDRESSES),
            Some((&start, region)) if range.end <= start + region.size => Ok(()),
            _ => Err(Status::CONFLICTING_ADDRESSES),
        }
    }

    /// Entitles a reserved range to memory filled with zeros: it will get it on use. The pages that
    /// already had it keep their contents. Returns the rounded range.
    pub fn commit(&mut self, base: u64, size: u64, protection: u32) -> Result<Range<u64>, Status> {
        let flags = page_flags(protection)?;
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        let wanted = ((range.end - range.start) / PAGE_SIZE) as usize;
        let (committed, limit) = commitment();
        let left = frames::stats().0 + swap::room().1 as usize;
        if wanted + frames::KERNEL_RESERVE > left || committed + wanted as u64 > limit {
            return Err(Status::NO_MEMORY);
        }
        self.check_not_physical(range.start)?;
        let is_image = self.region(range.start).is_some_and(|r| !r.1.is_private());
        if !self.jobs.is_empty() && !is_image {
            let is_new = |page: &u64| paging::entry(self.root, *page).is_none();
            let new = each_page(&range).filter(is_new).count() as u64 * PAGE_SIZE;
            let own = self.committed.load(Ordering::Relaxed) * PAGE_SIZE;
            let allows = |job: &Arc<Job>| job.allows(self.process, own, new);
            if new > 0 && !self.jobs.iter().all(allows) {
                return Err(Status::COMMITMENT_LIMIT);
            }
        }
        let mut changed = false;
        for page in each_page(&range) {
            match paging::set_flags(self.root, page, flags) {
                Some(old) => changed |= protection_of(old) != protection,
                None => {
                    // The previous check leaves a margin for the tables too.
                    paging::promise(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
                    if !is_image {
                        self.charge(1);
                    }
                }
            }
        }
        if changed {
            processor::forget(self.root, range.clone());
        }
        Ok(range)
    }

    pub fn decommit(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        for (_, place) in self.physical.values_mut() {
            *place = place.filter(|page| !range.contains(page));
        }
        if !self.locked.is_empty() {
            self.locked.retain(|page| !range.contains(page));
        }
        // SAFETY: they are pages of the process, and only it could be using them.
        let released = unsafe { paging::release(self.root, range.clone()) };
        self.private.fetch_sub(released.private, Ordering::Relaxed);
        self.shared.fetch_sub(released.shared, Ordering::Relaxed);
        let is_image = self.region(range.start).is_some_and(|r| !r.1.is_private());
        // Of an image or a section, only the pages it has copied count.
        let lazy = if is_image { 0 } else { released.lazy };
        self.discharge(released.private + released.away + lazy);
        Ok(range)
    }

    /// Frees a whole reservation, with its memory.
    pub fn release(&mut self, base: u64) -> Result<Range<u64>, Status> {
        let region = self.regions.get(&base).ok_or(Status::INVALID_PARAMETER)?;
        let size = region.size;
        let range = match region.is_placeholder {
            true => base..base + size,
            false => self.decommit(base, size)?,
        };
        self.regions.remove(&base);
        self.watched.remove(&base);
        self.reserved -= size;
        Ok(range)
    }

    /// Sets addresses aside for what will be put there later.
    pub fn reserve_placeholder(
        &mut self,
        base: Option<u64>,
        size: u64,
    ) -> Result<(u64, u64), Status> {
        let (base, size) = self.reserve(base, size)?;
        self.set_placeholder(base);
        Ok((base, size))
    }

    fn set_placeholder(&mut self, base: u64) {
        if let Some(region) = self.regions.get_mut(&base) {
            region.is_placeholder = true;
            (region.kind, region.protection) = (memory::PRIVATE, memory::NO_ACCESS);
        }
    }

    /// Leaves one of those as an ordinary reservation. It has to be the whole of it.
    pub fn replace_placeholder(&mut self, base: u64, size: u64) -> Result<(u64, u64), Status> {
        let size = size.checked_next_multiple_of(PAGE_SIZE);
        let region = self.regions.get_mut(&base);
        let region = region.filter(|one| one.is_placeholder && Some(one.size) == size);
        let region = region.ok_or(Status::CONFLICTING_ADDRESSES)?;
        region.is_placeholder = false;
        region.protection = memory::READ_WRITE;
        Ok((base, region.size))
    }

    /// Takes away what there is, but keeps its place. If there was nothing, it keeps that part separately from
    /// the rest.
    pub fn keep_placeholder(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let (start, region) = self.region(base).ok_or(Status::CONFLICTING_ADDRESSES)?;
        let (whole, is_placeholder) = (region.size, region.is_placeholder);
        let end = start + whole;
        let size = if size == 0 { end - base } else { size };
        let asked = pages(base, size)?;
        if asked.end > end {
            return Err(Status::CONFLICTING_ADDRESSES);
        }
        if asked == (start..end) {
            if is_placeholder {
                // There is nothing to split.
                return Err(Status::CONFLICTING_ADDRESSES);
            }
            self.release(start)?;
            self.reserve_part(start, whole);
            return Ok(asked);
        }
        if !is_placeholder {
            return Err(Status::CONFLICTING_ADDRESSES);
        }
        self.release(start)?;
        for part in [start..asked.start, asked.clone(), asked.end..end] {
            if !part.is_empty() {
                self.reserve_part(part.start, part.end - part.start);
            }
        }
        Ok(asked)
    }

    /// Joins several in a row.
    pub fn join_placeholders(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let asked = pages(base, size)?;
        let mut next = asked.start;
        while next < asked.end {
            let region = self.regions.get(&next).filter(|one| one.is_placeholder);
            next += region.ok_or(Status::CONFLICTING_ADDRESSES)?.size;
        }
        if next != asked.end {
            return Err(Status::CONFLICTING_ADDRESSES);
        }
        let starts: Vec<u64> = self
            .regions
            .range(asked.clone())
            .map(|one| *one.0)
            .collect();
        for start in starts {
            self.release(start)?;
        }
        self.reserve_part(asked.start, asked.end - asked.start);
        Ok(asked)
    }

    /// A placeholder where it is already known that there is nothing. It can start at any page.
    fn reserve_part(&mut self, start: u64, size: u64) {
        let region = Region {
            size,
            protection: memory::NO_ACCESS,
            kind: memory::PRIVATE,
            stack_limit: None,
            image: None,
            view: None,
            is_physical: false,
            is_placeholder: true,
        };
        self.regions.insert(start, region);
        self.reserved += size;
    }

    /// Keeps some pages in memory until `unlock`. Returns the whole ones.
    pub fn lock(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        const WORKING_SET_QUOTA: Status = Status(0xC000_00A1);
        /// Of all the memory, the part that a single program can keep.
        const SHARE: usize = 4;
        let range = pages(base, size)?;
        let new = each_page(&range).filter(|page| !self.locked.contains(page));
        let (_, total) = frames::stats();
        if self.locked.len() + new.count() > total / SHARE {
            return Err(WORKING_SET_QUOTA);
        }
        // First it is seen that all of them can be there.
        for page in each_page(&range) {
            let entry = paging::entry(self.root, page);
            let entry = entry.filter(|entry| entry & USER != 0);
            self.settle(page, entry.ok_or(Status::ACCESS_VIOLATION)?, false)?;
        }
        for page in each_page(&range) {
            // Another one may have been sent away to make room for the next.
            let entry = paging::entry(self.root, page).ok_or(Status::ACCESS_VIOLATION)?;
            self.settle(page, entry, false)?;
            self.locked.insert(page);
        }
        Ok(range)
    }

    pub fn unlock(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let range = pages(base, size)?;
        if each_page(&range).any(|page| !self.locked.contains(&page)) {
            return Err(Status::NOT_LOCKED);
        }
        self.locked.retain(|page| !range.contains(page));
        Ok(range)
    }

    /// From now on, `written` can be asked about that reservation.
    pub fn watch(&mut self, base: u64) {
        self.watched.insert(base);
    }

    /// The pages of a range that have been written to, up to `most`. With `forgetting`, from now
    /// on those have not.
    pub fn written(
        &self,
        base: u64,
        size: u64,
        most: usize,
        forgetting: bool,
    ) -> Result<Vec<u64>, Status> {
        let range = pages(base, size)?;
        let region = self.region(range.start);
        let is_watched = region.is_some_and(|(start, region)| {
            self.watched.contains(&start) && range.end <= start + region.size
        });
        if !is_watched {
            return Err(Status::INVALID_PARAMETER);
        }
        let written = each_page(&range);
        let written = written.filter(|&page| paging::is_written(self.root, page, forgetting));
        let written = written.take(most).collect();
        if forgetting {
            processor::forget(self.root, range);
        }
        Ok(written)
    }

    /// Frees everything, when there are no threads left that use it.
    pub fn clear(&mut self) {
        let bases: Vec<u64> = self.regions.keys().copied().collect();
        for base in bases {
            let _ = self.release(base);
        }
        let numbers: Vec<u64> = self.physical.keys().copied().collect();
        self.free_physical(&numbers);
    }

    // --- The pages that the program hands out itself ---

    fn check_not_physical(&self, address: u64) -> Result<(), Status> {
        match self.region(address) {
            Some((_, region)) if region.is_physical => Err(Status::INVALID_PAGE_PROTECTION),
            _ => Ok(()),
        }
    }

    /// Addresses in which only those pages can be put.
    pub fn reserve_physical(&mut self, base: Option<u64>, size: u64) -> Result<(u64, u64), Status> {
        let (base, size) = self.reserve(base, size)?;
        if let Some(region) = self.regions.get_mut(&base) {
            region.is_physical = true;
        }
        Ok((base, size))
    }

    /// Up to `wanted` pages, which will not leave the memory. Returns the number of each one.
    pub fn allocate_physical(&mut self, wanted: usize) -> Result<Vec<u64>, Status> {
        /// Of all the memory, the part that a single program can keep.
        const SHARE: usize = 4;
        let limit = frames::stats().1 / SHARE;
        let wanted = wanted.min(limit.saturating_sub(self.physical.len()));
        let mut numbers = Vec::new();
        while numbers.len() < wanted {
            let Ok(frame) = frames::allocate_spare() else {
                break;
            };
            self.physical.insert(self.next_physical, (frame, None));
            numbers.push(self.next_physical);
            self.next_physical += 1;
        }
        self.charge(numbers.len() as u64);
        self.private
            .fetch_add(numbers.len() as u64, Ordering::Relaxed);
        Ok(numbers)
    }

    /// Returns how many it has freed, up to the first one that does not exist.
    pub fn free_physical(&mut self, numbers: &[u64]) -> usize {
        for (done, number) in numbers.iter().enumerate() {
            let Some((frame, place)) = self.physical.remove(number) else {
                return done;
            };
            if let Some(page) = place {
                self.take_physical(page);
            }
            // SAFETY: it was in a single place, and no processor remembers it any more.
            unsafe { frames::free(frame) };
            self.discharge(1);
            self.private.fetch_sub(1, Ordering::Relaxed);
        }
        numbers.len()
    }

    /// Leaves an address without its page, which is still of the program.
    fn take_physical(&self, page: u64) {
        // SAFETY: the frame is not freed, and the other processors are told.
        if unsafe { paging::unmap(self.root, page) }.is_some() {
            self.shared.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Puts each page in its address, or nothing with a zero. They are all put or none is.
    pub fn map_physical(&mut self, pages: &[u64], numbers: &[u64]) -> Result<(), Status> {
        let targets: BTreeSet<u64> = pages.iter().copied().collect();
        for &page in pages {
            let is_there = self.region(page).is_some_and(|(_, one)| one.is_physical);
            if !page.is_multiple_of(PAGE_SIZE) || !is_there {
                return Err(Status::INVALID_PARAMETER);
            }
        }
        let used: Vec<u64> = numbers.iter().copied().filter(|&one| one != 0).collect();
        let different: BTreeSet<u64> = used.iter().copied().collect();
        if targets.len() != pages.len() || different.len() != used.len() {
            return Err(Status::INVALID_PARAMETER);
        }
        for number in &used {
            let (_, place) = self.physical.get(number).ok_or(Status::INVALID_PARAMETER)?;
            // It can only be in one place at a time.
            if place.is_some_and(|page| !targets.contains(&page)) {
                return Err(Status::CONFLICTING_ADDRESSES);
            }
        }
        for (_, place) in self.physical.values_mut() {
            *place = place.filter(|page| !targets.contains(page));
        }
        pages.iter().for_each(|&page| self.take_physical(page));
        for (&page, number) in pages.iter().zip(numbers) {
            let Some((frame, place)) = self.physical.get_mut(number) else {
                continue;
            };
            let frame = *frame;
            *place = Some(page);
            // It is not of the page: taking it away does not free it.
            let flags = USER | WRITE | NO_EXECUTE | SHARED;
            self.add_page(page, frame, flags).inspect_err(|_| {
                if let Some((_, place)) = self.physical.get_mut(number) {
                    *place = None;
                }
            })?;
        }
        Ok(())
    }

    /// Start of the reservation that contains an address.
    /// The programs and DLLs it has, and where.
    pub fn images(&self) -> Vec<(u64, Arc<Image>)> {
        let regions = self.regions.iter();
        let images = regions.filter_map(|(&base, region)| Some((base, region.image.as_ref()?)));
        images
            .map(|(base, placement)| (base, placement.image().clone()))
            .collect()
    }

    pub fn is_image(&self, base: u64) -> bool {
        self.regions
            .get(&base)
            .is_some_and(|region| region.image.is_some())
    }

    pub fn region_of(&self, address: u64) -> Option<u64> {
        self.region(address).map(|(start, _)| start)
    }

    /// Changes the protection and returns the one the first page had.
    pub fn protect(
        &mut self,
        base: u64,
        size: u64,
        protection: u32,
    ) -> Result<(Range<u64>, u32), Status> {
        let flags = page_flags(protection)?;
        let range = pages(base, size)?;
        self.check_not_physical(range.start)?;
        if each_page(&range).any(|page| paging::entry(self.root, page).is_none()) {
            return Err(Status::NOT_COMMITTED);
        }
        if let Some((&start, region)) = self.regions.range_mut(..=range.start).next_back()
            && base < start + region.size
            && let Some(view) = &mut region.view
            && flags & WRITE != 0
            && !view.copies
            && !view.writes
        {
            if !view.can_write {
                return Err(Status::SECTION_PROTECTION);
            }
            view.body.add_writer();
            view.writes = true;
        }
        let mut old = None;
        for page in each_page(&range) {
            old = old.or(paging::set_flags(self.root, page, flags));
        }
        processor::forget(self.root, range.clone());
        Ok((range, protection_of(old.unwrap_or_default())))
    }

    /// Walks the range page by page, with its pointer through the direct map.
    fn access(
        &self,
        address: u64,
        length: usize,
        required: u64,
        writing: bool,
        mut copy: impl FnMut(*mut u8, Range<usize>),
    ) -> Result<(), Status> {
        let end = address.checked_add(length as u64);
        if end.is_none_or(|end| end > HIGHEST) {
            return Err(Status::ACCESS_VIOLATION);
        }
        let mut done = 0;
        while done < length {
            let current = address + done as u64;
            let entry = paging::entry(self.root, current)
                .or_else(|| {
                    // It may be a part of the stack that has not been used yet.
                    self.grow(current)
                        .then(|| paging::entry(self.root, current))?
                })
                .ok_or(Status::ACCESS_VIOLATION)?;
            // What is pending a copy also accepts writes.
            let granted = match entry & COPY {
                0 => entry,
                _ => entry | WRITE,
            };
            if granted & required != required {
                return Err(Status::ACCESS_VIOLATION);
            }
            let page = current / PAGE_SIZE * PAGE_SIZE;
            let entry = self.settle(page, entry, writing)?;
            if writing && !self.watched.is_empty() {
                paging::note_written(self.root, page);
            }
            let offset = current % PAGE_SIZE;
            let count = (length - done).min((PAGE_SIZE - offset) as usize);
            let pointer = phys_to_virt(paging::address_of(entry) + offset);
            copy(pointer, done..done + count);
            done += count;
        }
        Ok(())
    }

    /// Copies from the memory of the process, if the process itself could read it.
    pub fn read(&self, address: u64, buffer: &mut [u8]) -> Result<(), Status> {
        self.access(address, buffer.len(), USER, false, |source, range| {
            let target = &mut buffer[range];
            // SAFETY: `access` gives `target.len()` bytes of a page of the process.
            unsafe { source.copy_to_nonoverlapping(target.as_mut_ptr(), target.len()) };
        })
    }

    /// Copies to the memory of the process, if the process itself could write it.
    pub fn write(&self, address: u64, data: &[u8]) -> Result<(), Status> {
        self.store(address, data, USER | WRITE)
    }

    /// Like `write`, but without looking at the protection: to prepare the process.
    pub fn initialize(&self, address: u64, data: &[u8]) -> Result<(), Status> {
        self.store(address, data, 0)
    }

    fn store(&self, address: u64, data: &[u8], required: u64) -> Result<(), Status> {
        self.access(address, data.len(), required, true, |target, range| {
            let source = &data[range];
            // SAFETY: `access` gives `source.len()` bytes of a page of the process.
            unsafe { target.copy_from_nonoverlapping(source.as_ptr(), source.len()) };
        })
    }

    /// Reads a structure.
    ///
    /// # Safety
    /// Any combination of bytes must be a valid `T`.
    pub unsafe fn read_value<T: Copy>(&self, address: u64) -> Result<T, Status> {
        let mut value = MaybeUninit::<T>::zeroed();
        // SAFETY: it is initialized to zeros and has that size.
        let bytes = unsafe { slice::from_raw_parts_mut(value.as_mut_ptr().cast(), size_of::<T>()) };
        self.read(address, bytes)?;
        // SAFETY: the caller guarantees it.
        Ok(unsafe { value.assume_init() })
    }

    /// Writes a structure, which must not have uninitialized padding.
    pub fn write_value<T: Copy>(&self, address: u64, value: &T) -> Result<(), Status> {
        self.write(address, bytes_of(value))
    }
}

fn copy_frame(from: u64, to: u64) {
    let (from, to) = (phys_to_virt::<u8>(from), phys_to_virt::<u8>(to));
    // SAFETY: they are two different frames, and the second one is new.
    unsafe { to.copy_from_nonoverlapping(from, PAGE_SIZE as usize) };
}

/// Reads an integer of 1, 2, 4 or 8 bytes of the current process without taking its lock, to be
/// able to do it with interrupts disabled. The page has to be in use.
pub fn peek(root: u64, address: u64, size: usize) -> Option<u64> {
    if !matches!(size, 1 | 2 | 4 | 8) || !address.is_multiple_of(size as u64) || address >= HIGHEST
    {
        return None;
    }
    const NEEDED: u64 = PRESENT | USER;
    let entry = paging::entry(root, address).filter(|entry| entry & NEEDED == NEEDED)?;
    let source: *const u8 = phys_to_virt(paging::address_of(entry) + address % PAGE_SIZE);
    let mut bytes = [0; 8];
    // SAFETY: it is memory of a present page, and the aligned value fits in it.
    unsafe { source.copy_to_nonoverlapping(bytes.as_mut_ptr(), size) };
    Some(u64::from_le_bytes(bytes))
}

/// The bytes of a `repr(C)` structure without padding between fields.
pub fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: it is initialized memory that lives as long as `value`.
    unsafe { slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        self.discharge(self.committed.load(Ordering::Relaxed));
        // SAFETY: the process has finished and no CPU uses these tables any more.
        unsafe { paging::free_root(self.root) };
        for &(frame, _) in self.physical.values() {
            // SAFETY: likewise.
            unsafe { frames::free(frame) };
        }
    }
}
