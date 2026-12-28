//! How to write a text: font, size and layout (`IDWriteTextFormat1`), and the typographic options
//! (`IDWriteTypography`).

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, Reference, S_OK, text};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

pub const FORMAT: u128 = 0x9C906818_31D7_4FD3_A151_7C5E225DB55A;
pub const FORMAT_1: u128 = 0x5F174B49_0D8B_4CFB_8BCA_F1CCE9D06C67;
pub const FORMAT_2: u128 = 0xF67E0EDD_9E3D_4ECC_8C32_4183253DFE70;
const TYPOGRAPHY: u128 = 0x55F1112B_1DC2_4B3C_9541_F46894ED85B6;

/// The font of a piece of text.
#[derive(Clone, PartialEq)]
pub struct Style {
    pub family: String,
    /// `IDWriteFontCollection`, or zero for the system's.
    pub collection: Reference,
    pub weight: u32,
    pub style: u32,
    pub stretch: u32,
    pub size: f32,
    pub typography: Reference,
}

/// `DWRITE_LINE_SPACING`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Spacing {
    method: u32,
    height: f32,
    baseline: f32,
    leading: f32,
    gap: u32,
}

impl Spacing {
    /// The height of a line and where its baseline goes, according to what its glyphs measure.
    pub fn apply(&self, ascent: f32, descent: f32) -> (f32, f32) {
        const UNIFORM: u32 = 1;
        const PROPORTIONAL: u32 = 2;
        let height = ascent + descent;
        match self.method {
            UNIFORM => (self.height, self.baseline),
            PROPORTIONAL => (height * self.height, ascent * self.baseline),
            _ => (height, ascent),
        }
    }

    fn is_right(&self) -> bool {
        self.method <= 2 && self.height >= 0.0 && (0.0..=1.0).contains(&self.leading)
    }
}

/// How a text is arranged in its box.
#[derive(Clone)]
pub struct Paragraph {
    pub align: u32,
    pub paragraph: u32,
    pub wrap: u32,
    pub reading: u32,
    pub flow: u32,
    pub tab: f32,
    /// How far it is trimmed, and from which delimiter the end is kept.
    pub trimming: [u32; 3],
    /// `IDWriteInlineObject` that says that text is missing.
    pub sign: Reference,
    pub spacing: Spacing,
    /// Whether the last line that fits is also broken.
    pub last_wraps: bool,
    /// Whether in columns all the letters that can be are put upright.
    pub vertical: u32,
    optical: u32,
}

#[derive(Clone)]
pub struct FormatData {
    pub style: Style,
    pub locale: String,
    pub fallback: Reference,
    pub paragraph: Paragraph,
    /// How many times it has changed, to know whether what is already laid out is still valid.
    pub changes: u32,
}

impl Paragraph {
    /// Whether writing is in columns.
    pub fn is_vertical(&self) -> bool {
        self.reading >= 2
    }
}

impl FormatData {
    fn change(&mut self) -> &mut Paragraph {
        self.changes = self.changes.wrapping_add(1);
        &mut self.paragraph
    }
}

pub type Format = Object<Lock<FormatData>>;

/// The functions shared by the format and the layout.
pub const COMMON: [*const (); 25] = [
    set_align as *const (),
    set_paragraph as *const (),
    set_wrap as *const (),
    set_reading as *const (),
    set_flow as *const (),
    set_tab as *const (),
    set_trimming as *const (),
    set_spacing as *const (),
    align as *const (),
    paragraph as *const (),
    wrap as *const (),
    reading as *const (),
    flow as *const (),
    tab as *const (),
    trimming as *const (),
    spacing as *const (),
    collection as *const (),
    family_length as *const (),
    family as *const (),
    weight as *const (),
    style as *const (),
    stretch as *const (),
    size as *const (),
    locale_length as *const (),
    locale as *const (),
];

/// Those of `IDWriteTextFormat1`, which the layout also has.
pub const MORE: [*const (); 8] = [
    set_vertical as *const (),
    vertical as *const (),
    set_last_wraps as *const (),
    last_wraps as *const (),
    set_optical as *const (),
    optical as *const (),
    set_fallback as *const (),
    fallback as *const (),
];

/// And those of `IDWriteTextFormat2`.
pub const SPACING: [*const (); 2] = [set_whole_spacing as *const (), whole_spacing as *const ()];

static TABLE: Table<38> = {
    let mut table = [query_format as *const (); 38];
    table[1] = Format::add_reference as *const ();
    table[2] = Format::release as *const ();
    let mut at = 0;
    while at < COMMON.len() {
        table[3 + at] = COMMON[at];
        at += 1;
    }
    let mut at = 0;
    while at < MORE.len() {
        table[3 + COMMON.len() + at] = MORE[at];
        at += 1;
    }
    table[36] = SPACING[0];
    table[37] = SPACING[1];
    Table(table)
};

pub fn create(style: Style, locale: String) -> u64 {
    let tab = style.size * 4.0;
    let data = FormatData {
        style,
        locale,
        fallback: Reference(0),
        paragraph: Paragraph {
            align: 0,
            paragraph: 0,
            wrap: 0,
            reading: 0,
            flow: 0,
            tab,
            trimming: [0; 3],
            sign: Reference(0),
            spacing: Spacing::default(),
            last_wraps: true,
            vertical: 0,
            optical: 0,
        },
        changes: 0,
    };
    Format::create(&TABLE, Lock::new(data))
}

/// Another one with the same font and the rest as if newly made, on a single line.
pub unsafe fn plain(format: u64) -> u64 {
    let (style, locale) = {
        let data = unsafe { data(format) }.lock();
        (data.style.clone(), data.locale.clone())
    };
    let made = create(style, locale);
    unsafe { set_wrap(made, 1) };
    made
}

/// Valid for a format and for a layout, which starts with its own.
pub unsafe fn data<'a>(this: u64) -> &'a Lock<FormatData> {
    unsafe { &Format::at(this).data }
}

unsafe extern "system" fn query_format(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FORMAT, FORMAT_1, FORMAT_2]) }
}

/// The ones that store a number, up to the highest valid one, and the ones that say it.
macro_rules! numbers {
    ($($set:ident $get:ident $field:ident $highest:expr;)*) => {$(
        unsafe extern "system" fn $set(this: u64, value: u32) -> i32 {
            if value > $highest {
                return E_INVALIDARG;
            }
            unsafe { data(this) }.lock().change().$field = value;
            S_OK
        }

        unsafe extern "system" fn $get(this: u64) -> u32 {
            unsafe { data(this) }.lock().paragraph.$field
        }
    )*};
}

numbers! {
    set_align align align 3;
    set_paragraph paragraph paragraph 2;
    set_wrap wrap wrap 4;
    set_vertical vertical vertical 1;
    set_optical optical optical 1;
    set_reading reading reading 3;
    set_flow flow flow 3;
}

unsafe extern "system" fn set_last_wraps(this: u64, value: i32) -> i32 {
    unsafe { data(this) }.lock().change().last_wraps = value != 0;
    S_OK
}

unsafe extern "system" fn last_wraps(this: u64) -> i32 {
    unsafe { data(this) }.lock().paragraph.last_wraps as i32
}

unsafe extern "system" fn set_tab(this: u64, width: f32) -> i32 {
    if width <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe { data(this) }.lock().change().tab = width;
    S_OK
}

unsafe extern "system" fn tab(this: u64) -> f32 {
    unsafe { data(this) }.lock().paragraph.tab
}

unsafe extern "system" fn set_trimming(this: u64, options: *const [u32; 3], sign: u64) -> i32 {
    unsafe {
        if options.is_null() || (*options)[0] > 2 {
            return E_INVALIDARG;
        }
        let sign = Reference::new(sign);
        let mut data = data(this).lock();
        let paragraph = data.change();
        paragraph.trimming = *options;
        paragraph.sign = sign;
    }
    S_OK
}

unsafe extern "system" fn trimming(this: u64, options: *mut [u32; 3], sign: *mut u64) -> i32 {
    unsafe {
        let data = data(this).lock();
        *options = data.paragraph.trimming;
        data.paragraph.sign.give(sign);
    }
    S_OK
}

unsafe extern "system" fn set_spacing(this: u64, method: u32, line: f32, baseline: f32) -> i32 {
    let spacing = Spacing {
        method,
        height: line,
        baseline,
        ..Spacing::default()
    };
    unsafe { set_whole_spacing(this, &spacing) }
}

unsafe extern "system" fn set_whole_spacing(this: u64, spacing: *const Spacing) -> i32 {
    unsafe {
        if spacing.is_null() || !(*spacing).is_right() {
            return E_INVALIDARG;
        }
        data(this).lock().change().spacing = *spacing;
    }
    S_OK
}

unsafe extern "system" fn whole_spacing(this: u64, target: *mut Spacing) -> i32 {
    unsafe { *target = data(this).lock().paragraph.spacing };
    S_OK
}

unsafe extern "system" fn spacing(
    this: u64,
    method: *mut u32,
    line: *mut f32,
    baseline: *mut f32,
) -> i32 {
    unsafe {
        let spacing = data(this).lock().paragraph.spacing;
        (*method, *line, *baseline) = (spacing.method, spacing.height, spacing.baseline);
    }
    S_OK
}

unsafe extern "system" fn collection(this: u64, target: *mut u64) -> i32 {
    unsafe { data(this).lock().style.collection.give(target) };
    S_OK
}

unsafe extern "system" fn family_length(this: u64) -> u32 {
    text::length(&unsafe { data(this) }.lock().style.family)
}

unsafe extern "system" fn family(this: u64, target: *mut u16, size: u32) -> i32 {
    unsafe { text::give(&data(this).lock().style.family, target, size) }
}

unsafe extern "system" fn weight(this: u64) -> u32 {
    unsafe { data(this) }.lock().style.weight
}

unsafe extern "system" fn style(this: u64) -> u32 {
    unsafe { data(this) }.lock().style.style
}

unsafe extern "system" fn stretch(this: u64) -> u32 {
    unsafe { data(this) }.lock().style.stretch
}

unsafe extern "system" fn size(this: u64) -> f32 {
    unsafe { data(this) }.lock().style.size
}

unsafe extern "system" fn locale_length(this: u64) -> u32 {
    text::length(&unsafe { data(this) }.lock().locale)
}

unsafe extern "system" fn locale(this: u64, target: *mut u16, size: u32) -> i32 {
    unsafe { text::give(&data(this).lock().locale, target, size) }
}

unsafe extern "system" fn set_fallback(this: u64, fallback: u64) -> i32 {
    unsafe {
        let fallback = Reference::new(fallback);
        let mut data = data(this).lock();
        data.change();
        data.fallback = fallback;
    }
    S_OK
}

unsafe extern "system" fn fallback(this: u64, target: *mut u64) -> i32 {
    unsafe { data(this).lock().fallback.give(target) };
    S_OK
}

// --- Typographic options ---

/// `DWRITE_FONT_FEATURE`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Feature {
    /// Its four letters.
    name: [u8; 4],
    value: u32,
}

type Typography = Object<Lock<Vec<Feature>>>;

static TYPOGRAPHY_TABLE: Table<6> = Table([
    query_typography as *const (),
    Typography::add_reference as *const (),
    Typography::release as *const (),
    add_feature as *const (),
    feature_count as *const (),
    feature as *const (),
]);

pub fn typography() -> u64 {
    Typography::create(&TYPOGRAPHY_TABLE, Lock::new(Vec::new()))
}

/// The options it requests, for all the text it is applied to.
pub unsafe fn features(typography: u64) -> Vec<harfrust::Feature> {
    if typography == 0 {
        return Vec::new();
    }
    let features = unsafe { Typography::at(typography) }.data.lock();
    features.iter().map(|own| own.over(0..usize::MAX)).collect()
}

impl Feature {
    /// Only for that piece of the text.
    pub fn over(&self, range: core::ops::Range<usize>) -> harfrust::Feature {
        harfrust::Feature::new(harfrust::Tag::new(&self.name), self.value, range)
    }
}

unsafe extern "system" fn query_typography(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TYPOGRAPHY]) }
}

unsafe extern "system" fn add_feature(this: u64, feature: Feature) -> i32 {
    unsafe { Typography::at(this) }.data.lock().push(feature);
    S_OK
}

unsafe extern "system" fn feature_count(this: u64) -> u32 {
    unsafe { Typography::at(this) }.data.lock().len() as u32
}

unsafe extern "system" fn feature(this: u64, index: u32, target: *mut Feature) -> i32 {
    unsafe {
        match Typography::at(this).data.lock().get(index as usize) {
            Some(feature) => *target = *feature,
            None => return E_INVALIDARG,
        }
    }
    S_OK
}
