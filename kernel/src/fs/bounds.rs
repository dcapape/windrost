//! Where a disk may be written. Each one starts without anywhere, until it is known what is its own.

use core::ops::Range;

#[derive(Default)]
pub struct Bounds([Range<u32>; 2]);

impl Bounds {
    pub fn new(volume: Range<u32>, journal: Range<u32>) -> Self {
        Self([volume, journal])
    }

    /// Whether all those sectors are in one of the places.
    pub fn allow(&self, sector: u32, count: usize) -> bool {
        let end = sector as u64 + count as u64;
        let mut places = self.0.iter();
        places.any(|place| place.start <= sector && end <= place.end as u64)
    }
}
