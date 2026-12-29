//! How GDI+ writes its objects: in the data of a region and in the EMF+ metafiles.

use crate::matrix::Matrix;
use crate::path::{CLOSE, CURVE, KIND, LINE, Path, START, WINDING};
use crate::{Failure, Point, Rect, Result};
use alloc::vec::Vec;

/// The version every object starts with: the one of GDI+ 1.1.
pub const MAGIC: u32 = 0xDBC0_1002;

/// Flags of the lists of points.
pub const COMPRESSED: u32 = 0x4000;
const IS_WINDING: u32 = 0x2000;
const RUNS: u32 = 0x1000;
const RELATIVE: u32 = 0x0800;

pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub const fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub const fn rest(&self) -> &'a [u8] {
        self.0
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let (own, rest) = self.0.split_at_checked(count).ok_or(Failure::Generic)?;
        self.0 = rest;
        Ok(own)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut own = [0; N];
        own.copy_from_slice(self.bytes(N)?);
        Ok(own)
    }

    /// The next bytes, to be read separately.
    pub fn piece(&mut self, count: usize) -> Result<Reader<'a>> {
        Ok(Reader(self.bytes(count)?))
    }

    pub fn number(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn whole(&mut self) -> Result<i32> {
        Ok(self.number()? as i32)
    }

    pub fn short(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }

    pub fn float(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.number()?))
    }

    pub fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut floats = [0.0; N];
        for float in &mut floats {
            *float = self.float()?;
        }
        Ok(floats)
    }

    pub fn point(&mut self) -> Result<Point> {
        let [x, y] = self.floats()?;
        Ok(Point::new(x, y))
    }

    pub fn rect(&mut self) -> Result<Rect> {
        let [x, y, width, height] = self.floats()?;
        Ok(Rect::new(x, y, width, height))
    }

    /// A rectangle in whole numbers, if `is_short`.
    pub fn some_rect(&mut self, is_short: bool) -> Result<Rect> {
        if !is_short {
            return self.rect();
        }
        let mut rect = [0.0; 4];
        for value in &mut rect {
            *value = self.short()? as f32;
        }
        let [x, y, width, height] = rect;
        Ok(Rect::new(x, y, width, height))
    }

    /// The version of an object, which has to be of GDI+.
    pub fn version(&mut self) -> Result {
        match self.number()? >> 12 == MAGIC >> 12 {
            true => Ok(()),
            false => Err(Failure::InvalidParameter),
        }
    }

    /// There cannot be more things than bytes: that way too much memory is never asked for.
    pub fn count(&mut self) -> Result<usize> {
        let count = self.number()? as usize;
        match count <= self.0.len() {
            true => Ok(count),
            false => Err(Failure::InvalidParameter),
        }
    }

    /// A number of one byte or two: in the first one, the highest bit says it.
    fn packed(&mut self) -> Result<f32> {
        let [first] = self.array()?;
        let sign = |value: i32, bits: u32| (value << (32 - bits)) >> (32 - bits);
        Ok(match first & 0x80 {
            0 => sign(first as i32, 7),
            _ => {
                let [second] = self.array()?;
                sign((first as i32 & 0x7F) << 8 | second as i32, 15)
            }
        } as f32)
    }

    pub fn points(&mut self, count: usize, flags: u32) -> Result<Vec<Point>> {
        let mut last = Point::default();
        let mut next = || {
            Ok(match flags {
                _ if flags & RELATIVE != 0 => {
                    let (x, y) = (self.packed()?, self.packed()?);
                    last = Point::new(last.x + x, last.y + y);
                    last
                }
                _ if flags & COMPRESSED != 0 => {
                    Point::new(self.short()? as f32, self.short()? as f32)
                }
                _ => self.point()?,
            })
        };
        (0..count).map(|_| next()).collect()
    }
}

pub fn number(target: &mut Vec<u8>, number: u32) {
    target.extend(number.to_le_bytes());
}

pub fn floats(target: &mut Vec<u8>, floats: &[f32]) {
    floats
        .iter()
        .for_each(|float| number(target, float.to_bits()));
}

/// Up to the next multiple of four.
pub fn fill_up(target: &mut Vec<u8>) {
    target.resize(target.len().next_multiple_of(4), 0);
}

/// Can they be written as whole numbers of two bytes?
pub fn is_short(values: impl IntoIterator<Item = f32>) -> bool {
    values.into_iter().all(|value| value == value as i16 as f32)
}

/// Writes the points, short if they can be; says whether they are.
pub fn write_points(target: &mut Vec<u8>, points: &[Point]) -> bool {
    let values = || points.iter().flat_map(|point| [point.x, point.y]);
    let is_short = is_short(values());
    for value in values() {
        match is_short {
            true => target.extend((value as i16).to_le_bytes()),
            false => number(target, value.to_bits()),
        }
    }
    is_short
}

pub fn write_path(path: &Path, target: &mut Vec<u8>) {
    number(target, MAGIC);
    number(target, path.points().len() as u32);
    let place = target.len();
    number(target, 0);
    let mut flags = match path.mode {
        WINDING => IS_WINDING,
        _ => 0,
    };
    if write_points(target, path.points()) {
        flags |= COMPRESSED;
    }
    target[place..place + 4].copy_from_slice(&flags.to_le_bytes());
    target.extend(path.kinds());
    fill_up(target);
}

pub fn read_path(reader: &mut Reader) -> Result<Path> {
    reader.version()?;
    let count = reader.count()?;
    let flags = reader.number()?;
    let points = reader.points(count, flags)?;
    let mut kinds: Vec<u8> = Vec::with_capacity(count);
    if flags & RUNS != 0 {
        // Two bytes for each run: how many, and which. The highest bit of the first one says that
        // they are curves.
        while kinds.len() < count {
            let &[length, kind] = reader.bytes(2)? else {
                return Err(Failure::Generic);
            };
            let length = (length & 0x3F).max(1) as usize;
            kinds.extend(core::iter::repeat_n(kind, length.min(count - kinds.len())));
        }
    } else {
        kinds.extend(reader.bytes(count)?);
    }
    // The first one starts a figure, whatever it says, and the curves are whole.
    let is_known = |kind: &u8| matches!(kind & KIND, START | LINE | CURVE);
    if !kinds.iter().all(is_known) {
        return Err(Failure::InvalidParameter);
    }
    if let Some(first) = kinds.first_mut() {
        *first = *first & CLOSE | START;
    }
    let mode = if flags & IS_WINDING != 0 { WINDING } else { 0 };
    Ok(Path::of(points, kinds, mode))
}

pub fn matrix(reader: &mut Reader) -> Result<Matrix> {
    Ok(Matrix(reader.floats()?))
}
