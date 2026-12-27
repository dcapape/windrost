//! Cómo escribir un texto: letra, tamaño y colocación (`IDWriteTextFormat1`), y las
//! opciones de las letras (`IDWriteTypography`).

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, Reference, S_OK, text};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

pub const FORMAT: u128 = 0x9C906818_31D7_4FD3_A151_7C5E225DB55A;
const FORMAT_1: u128 = 0x5F174B49_0D8B_4CFB_8BCA_F1CCE9D06C67;
const TYPOGRAPHY: u128 = 0x55F1112B_1DC2_4B3C_9541_F46894ED85B6;

/// La letra de un trozo de texto.
#[derive(Clone)]
pub struct Style {
    pub family: String,
    /// `IDWriteFontCollection`, o cero para las del sistema.
    pub collection: Reference,
    pub weight: u32,
    pub style: u32,
    pub stretch: u32,
    pub size: f32,
    pub typography: Reference,
}

#[derive(Clone)]
pub struct FormatData {
    pub style: Style,
    pub locale: String,
    pub tab: f32,
    pub fallback: Reference,
    /// Lo que se guarda solo para contestarlo, por el número de su función en la tabla.
    kept: [u32; 5],
    trimming: [u32; 3],
    sign: Reference,
    spacing: (u32, f32, f32),
}

pub type Format = Object<Lock<FormatData>>;

/// Las funciones que comparten el formato y la colocación.
pub const COMMON: [*const (); 25] = [
    keep::<0> as *const (), // SetTextAlignment
    keep::<1> as *const (), // SetParagraphAlignment
    keep::<2> as *const (), // SetWordWrapping
    keep::<3> as *const (), // SetReadingDirection
    keep::<4> as *const (), // SetFlowDirection
    set_tab as *const (),
    set_trimming as *const (),
    set_spacing as *const (),
    kept::<0> as *const (),
    kept::<1> as *const (),
    kept::<2> as *const (),
    kept::<3> as *const (),
    kept::<4> as *const (),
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

static TABLE: Table<36> = {
    let own = [
        crate::not_done as *const (), // SetVerticalGlyphOrientation
        crate::nothing as *const (),
        crate::accepted as *const (), // SetLastLineWrapping
        crate::nothing as *const (),
        crate::accepted as *const (), // SetOpticalAlignment
        crate::nothing as *const (),
        set_fallback as *const (),
        fallback as *const (),
    ];
    let mut table = [query_format as *const (); 36];
    table[1] = Format::add_reference as *const ();
    table[2] = Format::release as *const ();
    let mut at = 0;
    while at < COMMON.len() {
        table[3 + at] = COMMON[at];
        at += 1;
    }
    let mut at = 0;
    while at < own.len() {
        table[3 + COMMON.len() + at] = own[at];
        at += 1;
    }
    Table(table)
};

pub fn create(style: Style, locale: String) -> u64 {
    let tab = style.size * 4.0;
    let data = FormatData {
        style,
        locale,
        tab,
        fallback: Reference(0),
        kept: [0; 5],
        trimming: [0; 3],
        sign: Reference(0),
        spacing: (0, 0.0, 0.0),
    };
    Format::create(&TABLE, Lock::new(data))
}

/// Vale para un formato y para una colocación, que empieza por el suyo.
pub unsafe fn data<'a>(this: u64) -> &'a Lock<FormatData> {
    unsafe { &Format::at(this).data }
}

unsafe extern "system" fn query_format(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FORMAT, FORMAT_1]) }
}

unsafe extern "system" fn keep<const WHICH: usize>(this: u64, value: u32) -> i32 {
    unsafe { data(this) }.lock().kept[WHICH] = value;
    S_OK
}

unsafe extern "system" fn kept<const WHICH: usize>(this: u64) -> u32 {
    unsafe { data(this) }.lock().kept[WHICH]
}

unsafe extern "system" fn set_tab(this: u64, width: f32) -> i32 {
    if width <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe { data(this) }.lock().tab = width;
    S_OK
}

unsafe extern "system" fn tab(this: u64) -> f32 {
    unsafe { data(this) }.lock().tab
}

unsafe extern "system" fn set_trimming(this: u64, options: *const [u32; 3], sign: u64) -> i32 {
    unsafe {
        let mut data = data(this).lock();
        data.trimming = *options;
        data.sign = Reference::new(sign);
    }
    S_OK
}

unsafe extern "system" fn trimming(this: u64, options: *mut [u32; 3], sign: *mut u64) -> i32 {
    unsafe {
        let data = data(this).lock();
        *options = data.trimming;
        data.sign.give(sign);
    }
    S_OK
}

unsafe extern "system" fn set_spacing(this: u64, method: u32, line: f32, baseline: f32) -> i32 {
    unsafe { data(this) }.lock().spacing = (method, line, baseline);
    S_OK
}

unsafe extern "system" fn spacing(
    this: u64,
    method: *mut u32,
    line: *mut f32,
    baseline: *mut f32,
) -> i32 {
    unsafe { (*method, *line, *baseline) = data(this).lock().spacing };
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
    unsafe { data(this).lock().fallback = Reference::new(fallback) };
    S_OK
}

unsafe extern "system" fn fallback(this: u64, target: *mut u64) -> i32 {
    unsafe { data(this).lock().fallback.give(target) };
    S_OK
}

// --- Opciones de las letras ---

/// `DWRITE_FONT_FEATURE`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Feature {
    /// Sus cuatro letras.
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

/// Si las letras se acercan por parejas: siempre, salvo que se pida que no.
pub unsafe fn is_kerned(typography: u64) -> bool {
    const NOT_KERNED: Feature = Feature {
        name: *b"kern",
        value: 0,
    };
    if typography == 0 {
        return true;
    }
    let features = unsafe { Typography::at(typography) }.data.lock();
    !features.contains(&NOT_KERNED)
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
