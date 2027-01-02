//! What has been read from the disk of `C:`, or written on it, kept in the memory that nobody else
//! uses. It is given back as soon as someone asks for it: for the rest of the kernel, and for the
//! programs, it counts as free.
//!
//! It is of whole pages of the disk, not of files, so it also has the folders and the tables of the
//! volume. Writing does not wait in it: what is written goes to the disk in the same order as without
//! it, which is what the journal needs.
//!
//! Its lock is only held for a page at a time, and no memory is asked for meanwhile: who gives memory
//! away (`frames::allocate`) may be holding that of the heap, and takes this one.

use super::disk::{MAX_SECTORS, Result, SECTOR};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::sync::SpinLock;
use alloc::vec::Vec;
use core::slice;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

const PAGE: usize = PAGE_SIZE as usize;
/// Sectors in a page.
const EACH: u32 = (PAGE / SECTOR) as u32;
/// It does not grow when there are fewer free frames than this: it uses its own again. It is over what
/// makes the programs go to the page file, whose contents would otherwise be kept here.
const SPARE: usize = 8 * frames::KERNEL_RESERVE;
/// The most pages that it may have: 4 GiB.
const MOST: usize = 1 << 20;
/// How many frames are given back at a time.
const TOGETHER: usize = 32;
const STRIPES: usize = 256;
/// Pages that go together in a stripe.
const STRIPE: u32 = 32;
/// Sectors that are read in advance the first time that somebody seems to be going on. Each time it is
/// twice as much.
const AHEAD: u32 = 32;
/// Instead of a slot.
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Slot {
    /// Which one of the disk it is, and the frame where it is kept.
    page: u32,
    frame: u32,
    /// The next one in its bucket or, if it is not used, the next one that is not.
    next: u32,
    older: u32,
    newer: u32,
}

/// Someone who reads the disk in order.
#[derive(Clone, Copy)]
struct Stream {
    /// The sector after the last one that has been read for them.
    next: u32,
    ahead: u32,
}

struct Cache {
    /// The disk it is of, or zero.
    owner: u32,
    slots: Vec<Slot>,
    buckets: Vec<u32>,
    unused: u32,
    newest: u32,
    oldest: u32,
    /// How many writes there have been, and which one was the last in each stripe of the disk: what
    /// was being read meanwhile is not kept, because it may be from before.
    writes: u64,
    stripes: [u64; STRIPES],
    streams: [Stream; 8],
    /// The stream that is forgotten next.
    turn: usize,
}

static CACHE: SpinLock<Cache> = SpinLock::new(Cache {
    owner: 0,
    slots: Vec::new(),
    buckets: Vec::new(),
    unused: NONE,
    newest: NONE,
    oldest: NONE,
    writes: 0,
    stripes: [0; STRIPES],
    streams: [Stream { next: 0, ahead: 0 }; 8],
    turn: 0,
});

/// Frames that it has now, and the most that it has had.
static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
/// The pages that it may have, if an administrator has said so.
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);
static FOUND: AtomicUsize = AtomicUsize::new(0);
static MISSED: AtomicUsize = AtomicUsize::new(0);

/// The number of a disk, to tell it apart from the others.
pub fn new_owner() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Relaxed)
}

fn bytes(frame: u32) -> &'static mut [u8] {
    // SAFETY: only who holds the lock looks at the frames of the slots, or who has just taken one.
    unsafe { slice::from_raw_parts_mut(phys_to_virt(u64::from(frame) * PAGE_SIZE), PAGE) }
}

fn free(frame: u32) {
    // SAFETY: it came from `frames`, and no slot has it any more.
    unsafe { frames::free(u64::from(frame) * PAGE_SIZE) };
}

impl Cache {
    fn bucket(&self, page: u32) -> usize {
        page.wrapping_mul(0x9E37_79B1) as usize % self.buckets.len()
    }

    fn find(&self, page: u32) -> Option<usize> {
        let mut at = *self.buckets.get(self.bucket(page))?;
        while at != NONE {
            let slot = &self.slots[at as usize];
            if slot.page == page {
                return Some(at as usize);
            }
            at = slot.next;
        }
        None
    }

    fn detach(&mut self, at: usize) {
        let Slot { older, newer, .. } = self.slots[at];
        match newer {
            NONE => self.newest = older,
            _ => self.slots[newer as usize].older = older,
        }
        match older {
            NONE => self.oldest = newer,
            _ => self.slots[older as usize].newer = newer,
        }
    }

    fn attach(&mut self, at: usize) {
        let newest = self.newest;
        (self.slots[at].older, self.slots[at].newer) = (newest, NONE);
        match newest {
            NONE => self.oldest = at as u32,
            _ => self.slots[newest as usize].newer = at as u32,
        }
        self.newest = at as u32;
    }

    fn use_now(&mut self, at: usize) {
        if self.newest != at as u32 {
            self.detach(at);
            self.attach(at);
        }
    }

    /// Forgets that one, and returns its frame.
    fn remove(&mut self, at: usize) -> u32 {
        self.detach(at);
        let Slot {
            page, frame, next, ..
        } = self.slots[at];
        let bucket = self.bucket(page);
        if self.buckets[bucket] == at as u32 {
            self.buckets[bucket] = next;
        } else {
            let mut before = self.buckets[bucket] as usize;
            while self.slots[before].next != at as u32 {
                before = self.slots[before].next as usize;
            }
            self.slots[before].next = next;
        }
        self.slots[at].next = self.unused;
        self.unused = at as u32;
        HELD.fetch_sub(1, Relaxed);
        frame
    }

    fn remove_oldest(&mut self) -> Option<u32> {
        (self.oldest != NONE).then(|| self.remove(self.oldest as usize))
    }

    /// Returns the frame if there is no slot for it.
    fn add(&mut self, page: u32, frame: u32) -> Option<u32> {
        let at = self.unused;
        if at == NONE {
            return Some(frame);
        }
        let bucket = self.bucket(page);
        let slot = &mut self.slots[at as usize];
        self.unused = slot.next;
        (slot.page, slot.frame, slot.next) = (page, frame, self.buckets[bucket]);
        self.buckets[bucket] = at;
        self.attach(at as usize);
        PEAK.fetch_max(HELD.fetch_add(1, Relaxed) + 1, Relaxed);
        None
    }

    fn stripe(page: u32) -> usize {
        (page / STRIPE) as usize % STRIPES
    }

    /// How many sectors more it is worth reading after those, which are not here.
    fn ahead(&mut self, range: &core::ops::Range<u32>) -> u32 {
        let known = self
            .streams
            .iter_mut()
            .find(|one| one.next == range.start && one.next != 0);
        if let Some(stream) = known {
            stream.ahead = (stream.ahead * 2).clamp(AHEAD, MAX_SECTORS as u32);
            let ahead = stream.ahead;
            let room = (MAX_SECTORS as u32).saturating_sub(range.end - range.start);
            let ahead = ahead.min(room) / EACH * EACH;
            stream.next = range.end + ahead;
            return ahead;
        }
        self.streams[self.turn] = Stream {
            next: range.end,
            ahead: 0,
        };
        self.turn = (self.turn + 1) % self.streams.len();
        0
    }
}

/// Forgets everything, and from now on it is of that disk.
pub fn start(owner: u32) {
    let count = frames::stats().1.min(MOST);
    if CACHE.lock().slots.is_empty() {
        let (mut slots, mut buckets) = (Vec::new(), Vec::new());
        let room = slots.try_reserve_exact(count);
        if room.and(buckets.try_reserve_exact(count)).is_err() {
            return;
        }
        slots.extend((1..=count as u32).map(|next| Slot {
            page: 0,
            frame: 0,
            next: if next == count as u32 { NONE } else { next },
            older: NONE,
            newer: NONE,
        }));
        buckets.resize(count, NONE);
        let mut cache = CACHE.lock();
        if cache.slots.is_empty() {
            core::mem::swap(&mut cache.slots, &mut slots);
            core::mem::swap(&mut cache.buckets, &mut buckets);
            cache.unused = 0;
        }
    }
    CACHE.lock().owner = 0;
    give_back(usize::MAX);
    CACHE.lock().owner = owner;
}

/// Gives that many frames back, starting with those that have gone longest without being used.
/// Returns how many.
pub fn give_back(wanted: usize) -> usize {
    let mut given = 0;
    while given < wanted {
        let mut taken = [0; TOGETHER];
        let mut count = 0;
        {
            let mut cache = CACHE.lock();
            while count < TOGETHER.min(wanted - given)
                && let Some(frame) = cache.remove_oldest()
            {
                taken[count] = frame;
                count += 1;
            }
        }
        if count == 0 {
            break;
        }
        taken[..count].iter().copied().for_each(free);
        given += count;
    }
    given
}

/// Frames that it has, which are given to whoever asks for them.
pub fn held() -> usize {
    HELD.load(Relaxed)
}

/// Sets how many pages it may have at most.
pub fn set_limit(pages: usize) {
    LIMIT.store(pages, Relaxed);
    give_back(held().saturating_sub(pages));
}

/// How it is, in pages.
pub struct State {
    pub held: usize,
    pub peak: usize,
    pub limit: usize,
    /// Pages that were here when they were needed, and those that were not.
    pub found: usize,
    pub missed: usize,
}

pub fn state() -> State {
    State {
        held: held(),
        peak: PEAK.load(Relaxed),
        // Zero if there is none.
        limit: match CACHE.lock().owner {
            0 => 0,
            _ => LIMIT.load(Relaxed).min(frames::stats().1),
        },
        found: FOUND.load(Relaxed),
        missed: MISSED.load(Relaxed),
    }
}

/// Copies what there is from the beginning, up to the first page that is not here. Returns how much.
fn copy(owner: u32, sector: u32, buffer: &mut [u8]) -> usize {
    let mut done = 0;
    while done < buffer.len() {
        let sector = sector + (done / SECTOR) as u32;
        let skip = (sector % EACH) as usize * SECTOR;
        let part = (buffer.len() - done).min(PAGE - skip);
        let mut cache = CACHE.lock();
        if cache.owner != owner {
            break;
        }
        let Some(at) = cache.find(sector / EACH) else {
            break;
        };
        cache.use_now(at);
        let kept = bytes(cache.slots[at].frame);
        buffer[done..done + part].copy_from_slice(&kept[skip..skip + part]);
        done += part;
    }
    FOUND.fetch_add(done.div_ceil(PAGE), Relaxed);
    done
}

/// Keeps the whole pages of something that has just been read. `since` is how many writes there had been
/// before reading it.
fn keep(owner: u32, since: u64, sector: u32, data: &[u8]) {
    let first = sector.next_multiple_of(EACH);
    let skip = (first - sector) as usize * SECTOR;
    let pages = data.get(skip..).unwrap_or_default().as_chunks::<PAGE>().0;
    for (page, data) in (first / EACH..).zip(pages) {
        let limit = LIMIT.load(Relaxed);
        let new = match held() < limit {
            true => frames::allocate_unneeded(SPARE),
            false => None,
        };
        let mut left = new.map(|phys| (phys / PAGE_SIZE) as u32);
        {
            let mut cache = CACHE.lock();
            let is_right = cache.owner == owner
                && cache.stripes[Cache::stripe(page)] <= since
                && cache.find(page).is_none();
            if is_right {
                let frame = left.take().or_else(|| cache.remove_oldest());
                if let Some(frame) = frame {
                    bytes(frame).copy_from_slice(data);
                    left = cache.add(page, frame);
                }
            }
        }
        if let Some(frame) = left {
            free(frame);
        }
    }
}

/// Something has been written on the disk or, if it has gone wrong, it is not known what there is.
pub fn wrote(owner: u32, sector: u32, data: &[u8], is_right: bool) {
    let mut done = 0;
    let mut since = 0;
    while done < data.len() {
        let sector = sector + (done / SECTOR) as u32;
        let (page, skip) = (sector / EACH, (sector % EACH) as usize * SECTOR);
        let part = (data.len() - done).min(PAGE - skip);
        let mut forgotten = None;
        {
            let mut cache = CACHE.lock();
            if cache.owner != owner {
                return;
            }
            cache.writes += 1;
            since = cache.writes;
            cache.stripes[Cache::stripe(page)] = since;
            if let Some(at) = cache.find(page) {
                if is_right {
                    bytes(cache.slots[at].frame)[skip..skip + part]
                        .copy_from_slice(&data[done..done + part]);
                    cache.use_now(at);
                } else {
                    forgotten = Some(cache.remove(at));
                }
            }
        }
        if let Some(frame) = forgotten {
            free(frame);
        }
        done += part;
    }
    // What has just been written is often read soon. Whoever writes holds the disk, so nobody has
    // written anything else since.
    if is_right {
        keep(owner, since, sector, data);
    }
}

/// Reads whole sectors, asking the disk only for what is not here. `end` is where the disk ends. Each
/// request is of up to `MAX_SECTORS`.
pub fn read(
    owner: u32,
    end: u32,
    mut sector: u32,
    mut buffer: &mut [u8],
    mut request: impl FnMut(u32, &mut [[u8; SECTOR]]) -> Result,
) -> Result {
    loop {
        let done = copy(owner, sector, buffer);
        sector += (done / SECTOR) as u32;
        buffer = &mut buffer[done..];
        if buffer.is_empty() {
            return Ok(());
        }
        let size = buffer.len().min(MAX_SECTORS * SECTOR);
        let (part, rest) = buffer.split_at_mut(size);
        MISSED.fetch_add(size.div_ceil(PAGE), Relaxed);
        // Whole pages and, if somebody is going on, what comes next.
        let wanted = sector..sector + (size / SECTOR) as u32;
        let mut whole = sector / EACH * EACH..wanted.end.next_multiple_of(EACH).min(end);
        let has_room = held() > MAX_SECTORS || frames::is_unneeded(SPARE);
        let since = {
            let mut cache = CACHE.lock();
            if cache.owner == owner && has_room {
                whole.end = (whole.end + cache.ahead(&whole)).min(end);
            } else {
                whole = wanted.clone();
            }
            cache.writes
        };
        let count = (whole.end - whole.start) as usize;
        let mut room: Vec<[u8; SECTOR]> = Vec::new();
        let is_wider = whole != wanted && count <= MAX_SECTORS;
        if is_wider && room.try_reserve_exact(count).is_ok() {
            room.resize(count, [0; SECTOR]);
            // If there is something wrong in what nobody has asked for, it is left alone.
            if request(whole.start, &mut room).is_ok() {
                let skip = (sector - whole.start) as usize * SECTOR;
                let data = room.as_flattened();
                part.copy_from_slice(&data[skip..skip + size]);
                keep(owner, since, whole.start, data);
                (sector, buffer) = (wanted.end, rest);
                continue;
            }
        }
        request(sector, part.as_chunks_mut().0)?;
        keep(owner, since, sector, part);
        (sector, buffer) = (wanted.end, rest);
    }
}
