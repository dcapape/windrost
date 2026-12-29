//! Color tables (`ID2D1LookupTable3D`): what color replaces each one, for the effect that uses them.

use crate::formats;
use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::picture::{Pixel, mix};
use crate::target::own_factory;
use crate::types::{Format, LOOKUP_TABLE, RESOURCE};
use crate::{E_INVALIDARG, S_OK, give};
use alloc::vec::Vec;

pub struct Data {
    factory: Owned,
    /// How many there are for blue, for green and for red.
    counts: [usize; 3],
    colors: Vec<Pixel>,
}

type Lookup = Object<Data>;

static TABLE: Table<4> = Table([
    query_table as *const (),
    Lookup::add_reference as *const (),
    Lookup::release as *const (),
    factory as *const (),
]);

pub unsafe extern "system" fn create(
    this: u64,
    precision: u32,
    counts: *const [u32; 3],
    data: *const u8,
    size: u32,
    strides: *const [u32; 2],
    target: *mut u64,
) -> i32 {
    const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;
    /// The most a color can have.
    const MOST: u32 = 256;
    unsafe {
        *target = 0;
        // `D2D1_BUFFER_PRECISION`.
        let kind = match precision {
            1 => Format::RGBA,
            2 => Format::RGBA_SRGB,
            3 => Format::RGBA_16,
            4 => Format::RGBA_16F,
            5 => Format::RGBA_32F,
            _ => return E_INVALIDARG,
        };
        if counts.is_null() || data.is_null() || strides.is_null() {
            return E_INVALIDARG;
        }
        let (counts, strides) = (*counts, (*strides).map(|stride| stride as usize));
        if counts.iter().any(|count| !(2..=MOST).contains(count)) {
            return E_INVALIDARG;
        }
        let counts = counts.map(|count| count as usize);
        let each = formats::size_of(kind).unwrap_or(4);
        let row = counts[0] * each;
        if strides[0] < row || strides[1] < strides[0] * counts[1] {
            return E_INVALIDARG;
        }
        let needed = strides[1] * (counts[2] - 1) + strides[0] * (counts[1] - 1) + row;
        if (size as usize) < needed {
            return E_UNEXPECTED;
        }
        let data = core::slice::from_raw_parts(data, size as usize);
        let mut colors = Vec::with_capacity(counts.iter().product());
        for red in 0..counts[2] {
            for green in 0..counts[1] {
                let start = red * strides[1] + green * strides[0];
                let row = data[start..start + row].chunks_exact(each);
                colors.extend(row.map(|color| formats::read(kind, color)));
            }
        }
        let data = Data {
            factory: own_factory(this).clone(),
            counts,
            colors,
        };
        *target = Lookup::create(&TABLE, data);
    }
    S_OK
}

unsafe extern "system" fn query_table(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, LOOKUP_TABLE]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Lookup::at(this).data.factory, target) }
}

/// The table of an object, if it is one of these.
pub unsafe fn of<'a>(object: u64) -> Option<&'a Data> {
    // SAFETY: the caller guarantees it.
    unsafe { Lookup::is(object, &TABLE).then(|| &Lookup::at(object).data) }
}

impl Data {
    /// What replaces a color: a blend of the eight around it.
    pub fn find(&self, [red, green, blue, _]: Pixel) -> Pixel {
        let place = |value: f32, count: usize| {
            let at = value.clamp(0.0, 1.0) * (count - 1) as f32;
            let low = (at as usize).min(count - 2);
            (low, at - low as f32)
        };
        let [across, down, deep] = self.counts;
        let (x, along) = place(blue, across);
        let (y, below) = place(green, down);
        let (z, behind) = place(red, deep);
        let at = |x: usize, y: usize, z: usize| self.colors[(z * down + y) * across + x];
        let row = |y: usize, z: usize| mix(at(x, y, z), at(x + 1, y, z), along);
        let sheet = |z: usize| mix(row(y, z), row(y + 1, z), below);
        mix(sheet(z), sheet(z + 1), behind)
    }
}
