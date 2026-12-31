//! Bitmaps (`RTL_BITMAP`): which bits are set, and where there are several in a row.

use alloc::vec::Vec;

/// `RTL_BITMAP`.
#[repr(C)]
pub struct Bitmap {
    count: u32,
    words: *mut u32,
}

impl Bitmap {
    unsafe fn get(&self, bit: u32) -> bool {
        unsafe { *self.words.add(bit as usize / 32) >> (bit % 32) & 1 != 0 }
    }

    unsafe fn set(&self, start: u32, count: u32, value: bool) {
        for bit in start..start.saturating_add(count).min(self.count) {
            unsafe {
                let word = self.words.add(bit as usize / 32);
                let mask = 1 << (bit % 32);
                *word = if value { *word | mask } else { *word & !mask };
            }
        }
    }

    /// Where the first `count` consecutive bits with that value start. It searches from `hint`, and
    /// if not, from the beginning.
    unsafe fn find(&self, count: u32, hint: u32, value: bool) -> Option<u32> {
        let hint = if hint < self.count { hint } else { 0 };
        let last = self.count.checked_sub(count)?;
        let fits =
            |&start: &u32| (start..start + count).all(|bit| unsafe { self.get(bit) } == value);
        (hint..=last).chain(0..hint.min(last + 1)).find(fits)
    }
}

const NOT_FOUND: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeBitMap(map: *mut Bitmap, words: *mut u32, count: u32) {
    unsafe { *map = Bitmap { count, words } };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetBits(map: *const Bitmap, start: u32, count: u32) {
    unsafe { (*map).set(start, count, true) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlClearBits(map: *const Bitmap, start: u32, count: u32) {
    unsafe { (*map).set(start, count, false) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetAllBits(map: *const Bitmap) {
    unsafe { (*map).set(0, u32::MAX, true) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlClearAllBits(map: *const Bitmap) {
    unsafe { (*map).set(0, u32::MAX, false) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTestBit(map: *const Bitmap, bit: u32) -> u8 {
    unsafe { (bit < (*map).count && (*map).get(bit)) as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindClearBitsAndSet(
    map: *const Bitmap,
    count: u32,
    hint: u32,
) -> u32 {
    unsafe {
        let found = RtlFindClearBits(map, count, hint);
        if found != NOT_FOUND {
            RtlSetBits(map, found, count);
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNumberOfSetBits(map: *const Bitmap) -> u32 {
    unsafe { (0..(*map).count).filter(|&bit| (*map).get(bit)).count() as u32 }
}

macro_rules! finders {
    ($($name:ident: $value:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(map: *const Bitmap, count: u32, hint: u32) -> u32 {
            unsafe { (*map).find(count, hint, $value).unwrap_or(NOT_FOUND) }
        }
    )* };
}

finders! {
    RtlFindClearBits: false;
    RtlFindSetBits: true;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindSetBitsAndClear(
    map: *const Bitmap,
    count: u32,
    hint: u32,
) -> u32 {
    unsafe {
        let found = RtlFindSetBits(map, count, hint);
        if found != NOT_FOUND {
            RtlClearBits(map, found, count);
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetBit(map: *const Bitmap, bit: u32) {
    unsafe { (*map).set(bit, 1, true) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlClearBit(map: *const Bitmap, bit: u32) {
    unsafe { (*map).set(bit, 1, false) };
}

/// Whether they are all like that. If they do not fit, or there are none, no.
unsafe fn are_all(map: *const Bitmap, start: u32, count: u32, value: bool) -> u8 {
    unsafe {
        let map = &*map;
        let end = start.checked_add(count).filter(|&end| end <= map.count);
        let same = |end| (start..end).all(|bit| map.get(bit) == value);
        (count > 0 && end.is_some_and(same)) as u8
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAreBitsSet(map: *const Bitmap, start: u32, count: u32) -> u8 {
    unsafe { are_all(map, start, count, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAreBitsClear(map: *const Bitmap, start: u32, count: u32) -> u8 {
    unsafe { are_all(map, start, count, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNumberOfClearBits(map: *const Bitmap) -> u32 {
    unsafe { (*map).count - RtlNumberOfSetBits(map) }
}

/// How many are like that among those of the piece that exist.
unsafe fn count_in(map: *const Bitmap, start: u32, count: u32, value: bool) -> u32 {
    unsafe {
        let map = &*map;
        let end = start.saturating_add(count).min(map.count);
        (start..end).filter(|&bit| map.get(bit) == value).count() as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNumberOfSetBitsInRange(
    map: *const Bitmap,
    start: u32,
    count: u32,
) -> u32 {
    unsafe { count_in(map, start, count, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNumberOfClearBitsInRange(
    map: *const Bitmap,
    start: u32,
    count: u32,
) -> u32 {
    unsafe { count_in(map, start, count, false) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlNumberOfSetBitsUlongPtr(bits: u64) -> u32 {
    bits.count_ones()
}

/// The position of the highest one, or -1.
#[unsafe(no_mangle)]
pub extern "system" fn RtlFindMostSignificantBit(bits: u64) -> i8 {
    63 - bits.leading_zeros() as i8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlFindLeastSignificantBit(bits: u64) -> i8 {
    match bits {
        0 => -1,
        bits => bits.trailing_zeros() as i8,
    }
}

/// Copies `count` bits. It stops where either of the two ends.
unsafe fn copy(source: &Bitmap, from: u32, target: &Bitmap, to: u32, count: u32) {
    let count = count
        .min(source.count.saturating_sub(from))
        .min(target.count.saturating_sub(to));
    for at in 0..count {
        unsafe { target.set(to + at, 1, source.get(from + at)) };
    }
}

/// The whole of the first one, in the second from that bit on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyBitMap(source: *const Bitmap, target: *const Bitmap, to: u32) {
    unsafe { copy(&*source, 0, &*target, to, u32::MAX) };
}

/// A piece of the first one, at the start of the second.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExtractBitMap(
    source: *const Bitmap,
    target: *const Bitmap,
    from: u32,
    count: u32,
) {
    unsafe { copy(&*source, from, &*target, 0, count) };
}

// --- Runs ---

/// `RTL_BITMAP_RUN`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Run {
    start: u32,
    count: u32,
}

impl Bitmap {
    /// The first run of bits with that value, from there on. It goes up to where it ends.
    unsafe fn next_run(&self, from: u32, value: bool) -> Option<Run> {
        let is = |&bit: &u32| unsafe { self.get(bit) } == value;
        let start = (from..self.count).find(is)?;
        let count = (start..self.count).take_while(is).count() as u32;
        Some(Run { start, count })
    }

    unsafe fn runs(&self, value: bool) -> impl Iterator<Item = Run> {
        let mut from = 0;
        core::iter::from_fn(move || {
            let run = unsafe { self.next_run(from, value) }?;
            from = run.start + run.count;
            Some(run)
        })
    }
}

/// The first ones, or the longest ones, which go from longest to shortest. Returns how many.
unsafe fn find_runs(
    map: *const Bitmap,
    target: *mut Run,
    room: u32,
    longest: u8,
    value: bool,
) -> u32 {
    unsafe {
        let runs = (*map).runs(value);
        let found: Vec<Run> = if longest != 0 {
            let mut all: Vec<Run> = runs.collect();
            all.sort_by_key(|run| core::cmp::Reverse(run.count));
            all.truncate(room as usize);
            all
        } else {
            runs.take(room as usize).collect()
        };
        target.copy_from_nonoverlapping(found.as_ptr(), found.len());
        found.len() as u32
    }
}

/// Leaves where it starts and returns how long it is: zero if there is none.
unsafe fn give(run: Option<Run>, start: *mut u32) -> u32 {
    unsafe {
        if let (Some(run), Some(start)) = (run, start.as_mut()) {
            *start = run.start;
        }
    }
    run.map_or(0, |run| run.count)
}

unsafe fn longest_run(map: *const Bitmap, start: *mut u32, value: bool) -> u32 {
    unsafe {
        // Of those that are just as long, the first one.
        let longest = |a: Run, b: Run| if b.count > a.count { b } else { a };
        give((*map).runs(value).reduce(longest), start)
    }
}

unsafe fn forward_run(map: *const Bitmap, from: u32, start: *mut u32, value: bool) -> u32 {
    unsafe {
        let run = (*map).next_run(from, value);
        // With none left, it is where the map ends.
        let none = Run {
            start: (*map).count,
            count: 0,
        };
        give(run.or(Some(none)), start)
    }
}

/// The one that ends at that bit, or the last one before it.
unsafe fn backward_run(map: *const Bitmap, from: u32, start: *mut u32, value: bool) -> u32 {
    unsafe {
        let map = &*map;
        let is = |&bit: &u32| map.get(bit) == value;
        let end = (0..from.saturating_add(1).min(map.count)).rev().find(is);
        let run = end.map(|end| {
            let count = (0..=end).rev().take_while(is).count() as u32;
            Run {
                start: end + 1 - count,
                count,
            }
        });
        give(run, start)
    }
}

macro_rules! runs {
    ($($value:literal: $several:ident $longest:ident $forward:ident $backward:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $several(
            map: *const Bitmap,
            target: *mut Run,
            room: u32,
            longest: u8,
        ) -> u32 {
            unsafe { find_runs(map, target, room, longest, $value) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $longest(map: *const Bitmap, start: *mut u32) -> u32 {
            unsafe { longest_run(map, start, $value) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $forward(
            map: *const Bitmap,
            from: u32,
            start: *mut u32,
        ) -> u32 {
            unsafe { forward_run(map, from, start, $value) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $backward(
            map: *const Bitmap,
            from: u32,
            start: *mut u32,
        ) -> u32 {
            unsafe { backward_run(map, from, start, $value) }
        }
    )* };
}

runs! {
    false: RtlFindClearRuns RtlFindLongestRunClear RtlFindNextForwardRunClear
        RtlFindLastBackwardRunClear;
    true: RtlFindSetRuns RtlFindLongestRunSet RtlFindNextForwardRunSet RtlFindLastBackwardRunSet;
}
