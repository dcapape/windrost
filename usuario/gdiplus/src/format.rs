//! How a text is laid out: aligned, trimmed, with which margin.

use crate::records::{MAGIC, Reader, floats, number};
use crate::{Failure, Result, api, at, discard, give, list, put};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::AcqRel, Ordering::Acquire};

pub const RIGHT_TO_LEFT: i32 = 1;
pub const TRAILING_SPACES: i32 = 0x800;
pub const NO_WRAP: i32 = 0x1000;
pub const LINE_LIMIT: i32 = 0x2000;
pub const NO_CLIP: i32 = 0x4000;
const NO_FIT_BLACK_BOX: i32 = 4;

/// `StringAlignment`.
pub const CENTER: i32 = 1;
pub const FAR: i32 = 2;

/// `StringTrimming`.
pub const NO_TRIM: i32 = 0;
const TRIM_CHARACTER: i32 = 1;
pub const TRIM_WORD: i32 = 2;
pub const ELLIPSIS: i32 = 3;
pub const ELLIPSIS_WORD: i32 = 4;
pub const ELLIPSIS_PATH: i32 = 5;

#[derive(Clone)]
pub struct Format {
    pub flags: i32,
    pub align: i32,
    pub line_align: i32,
    pub trimming: i32,
    /// `HotkeyPrefix`: what to do with "&".
    pub hotkey: i32,
    /// How far the text is from the sides, for each pixel of font size.
    pub margin: f32,
    /// How much each letter is stretched.
    pub tracking: f32,
    first_tab: f32,
    pub tabs: Vec<f32>,
    /// `CharacterRange`: the first one and how many.
    pub ranges: Vec<[i32; 2]>,
    language: u16,
    /// Which digits the numbers are written with. Only kept.
    digits: (u16, i32),
}

impl Format {
    pub const fn new(flags: i32, language: u16) -> Self {
        Self {
            flags,
            align: 0,
            line_align: 0,
            trimming: TRIM_CHARACTER,
            hotkey: 0,
            margin: 1.0 / 6.0,
            tracking: 1.03,
            first_tab: 0.0,
            tabs: Vec::new(),
            ranges: Vec::new(),
            language,
            digits: (0, 0),
        }
    }

    pub fn write(&self, target: &mut Vec<u8>) {
        let (language, substitution) = self.digits;
        for value in [
            MAGIC,
            self.flags as u32,
            self.language as u32,
            self.align as u32,
            self.line_align as u32,
            substitution as u32,
            language as u32,
            self.first_tab.to_bits(),
            self.hotkey as u32,
            self.margin.to_bits(),
            self.margin.to_bits(),
            self.tracking.to_bits(),
            self.trimming as u32,
            self.tabs.len() as u32,
            self.ranges.len() as u32,
        ] {
            number(target, value);
        }
        floats(target, &self.tabs);
        let ranges = self.ranges.as_flattened();
        ranges
            .iter()
            .for_each(|&value| number(target, value as u32));
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        reader.version()?;
        let flags = reader.whole()?;
        let mut format = Self::new(flags, reader.number()? as u16);
        format.align = reader.whole()?;
        format.line_align = reader.whole()?;
        let substitution = reader.whole()?;
        format.digits = (reader.number()? as u16, substitution);
        format.first_tab = reader.float()?;
        format.hotkey = reader.whole()?;
        // Both margins are always the same.
        [format.margin, _, format.tracking] = reader.floats()?;
        format.trimming = reader.whole()?;
        let (tabs, ranges) = (reader.count()?, reader.count()?);
        format.tabs = (0..tabs).map(|_| reader.float()).collect::<Result<_>>()?;
        let mut range = || Ok([reader.whole()?, reader.whole()?]);
        format.ranges = (0..ranges).map(|_| range()).collect::<Result<_>>()?;
        Ok(format)
    }

    /// Without margins: the text measures what its letters do.
    fn typographic() -> Self {
        Self {
            trimming: NO_TRIM,
            margin: 0.0,
            tracking: 1.0,
            ..Self::new(NO_FIT_BLACK_BOX | LINE_LIMIT | NO_CLIP, 0)
        }
    }
}

/// The two that GDI+ provides ready-made are always the same, and are not deleted.
static DEFAULT: AtomicPtr<Format> = AtomicPtr::new(null_mut());
static TYPOGRAPHIC: AtomicPtr<Format> = AtomicPtr::new(null_mut());

fn shared(place: &AtomicPtr<Format>, make: fn() -> Format) -> *mut Format {
    let old = place.load(Acquire);
    if !old.is_null() {
        return old;
    }
    let new = Box::into_raw(Box::new(make()));
    match place.compare_exchange(null_mut(), new, AcqRel, Acquire) {
        Ok(_) => new,
        Err(old) => {
            // SAFETY: another thread has been faster, and nobody has seen this one.
            drop(unsafe { Box::from_raw(new) });
            old
        }
    }
}

/// A property that is stored and read as is.
macro_rules! fields {
    ($($set:ident $get:ident $field:ident;)*) => { api! { $(
        fn $set(format: *mut Format, value: i32) {
            at(format)?.$field = value;
        }

        fn $get(format: *mut Format, target: *mut i32) {
            put(target, at(format)?.$field)?;
        }
    )* } };
}

fields! {
    GdipSetStringFormatFlags GdipGetStringFormatFlags flags;
    GdipSetStringFormatAlign GdipGetStringFormatAlign align;
    GdipSetStringFormatLineAlign GdipGetStringFormatLineAlign line_align;
    GdipSetStringFormatTrimming GdipGetStringFormatTrimming trimming;
    GdipSetStringFormatHotkeyPrefix GdipGetStringFormatHotkeyPrefix hotkey;
}

api! {
    fn GdipCreateStringFormat(flags: i32, language: u16, target: *mut *mut Format) {
        give(target, Format::new(flags, language))?;
    }

    fn GdipStringFormatGetGenericDefault(target: *mut *mut Format) {
        put(target, shared(&DEFAULT, || Format::new(0, 0)))?;
    }

    fn GdipStringFormatGetGenericTypographic(target: *mut *mut Format) {
        put(target, shared(&TYPOGRAPHIC, Format::typographic))?;
    }

    fn GdipCloneStringFormat(format: *mut Format, target: *mut *mut Format) {
        give(target, at(format)?.clone())?;
    }

    fn GdipDeleteStringFormat(format: *mut Format) {
        if ![&DEFAULT, &TYPOGRAPHIC].iter().any(|shared| shared.load(Acquire) == format) {
            discard(format)?;
        }
    }

    fn GdipSetStringFormatMeasurableCharacterRanges(
        format: *mut Format, count: i32, ranges: *const [i32; 2],
    ) {
        /// It does not allow more.
        const MOST: i32 = 32;
        if count > MOST {
            return Err(Failure::Win32);
        }
        at(format)?.ranges = list(ranges, count)?.to_vec();
    }

    fn GdipGetStringFormatMeasurableCharacterRangeCount(format: *mut Format, target: *mut i32) {
        put(target, at(format)?.ranges.len() as i32)?;
    }

    fn GdipSetStringFormatTabStops(
        format: *mut Format, first: f32, count: i32, tabs: *const f32,
    ) {
        let format = at(format)?;
        format.tabs = list(tabs, count)?.to_vec();
        format.first_tab = first;
    }

    fn GdipGetStringFormatTabStopCount(format: *mut Format, target: *mut i32) {
        put(target, at(format)?.tabs.len() as i32)?;
    }

    fn GdipGetStringFormatTabStops(
        format: *mut Format, count: i32, first: *mut f32, tabs: *mut f32,
    ) {
        let format = at(format)?;
        put(first, format.first_tab)?;
        for (index, &tab) in format.tabs.iter().take(count.max(0) as usize).enumerate() {
            put(tabs.add(index), tab)?;
        }
    }

    fn GdipSetStringFormatDigitSubstitution(format: *mut Format, language: u16, digits: i32) {
        at(format)?.digits = (language, digits);
    }

    fn GdipGetStringFormatDigitSubstitution(
        format: *mut Format, language: *mut u16, digits: *mut i32,
    ) {
        let own = at(format)?.digits;
        if !language.is_null() {
            put(language, own.0)?;
        }
        if !digits.is_null() {
            put(digits, own.1)?;
        }
    }
}
