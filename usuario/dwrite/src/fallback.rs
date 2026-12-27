//! Qué letra usar cuando la elegida no tiene un carácter (`IDWriteFontFallback`).

use crate::fonts::{self, Font};
use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, Reference, S_OK, collection, not_done, text};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;

const FALLBACK: u128 = 0xEFA008F9_F7A1_48BF_B05C_F224713CC0FF;
const BUILDER: u128 = 0xFD882D06_8ABA_4FB8_B849_8BE8B73E14DE;

/// Para estos caracteres, estas familias por orden.
#[derive(Clone)]
struct Mapping {
    ranges: Vec<[u32; 2]>,
    families: Vec<String>,
    collection: Reference,
}

type Fallback = Object<Vec<Mapping>>;

static TABLE: Table<4> = Table([
    query_fallback as *const (),
    Fallback::add_reference as *const (),
    Fallback::release as *const (),
    not_done as *const (), // MapCharacters
]);

/// El del sistema: cualquier carácter, con cualquiera de sus letras.
pub fn system() -> u64 {
    let mapping = Mapping {
        ranges: alloc::vec![[0, char::MAX as u32]],
        families: [
            "Segoe UI",
            "Courier New",
            "Segoe UI Symbol",
            "Noto Sans Symbols",
        ]
        .map(ToString::to_string)
        .to_vec(),
        collection: Reference(0),
    };
    Fallback::create(&TABLE, alloc::vec![mapping])
}

/// La primera letra que tenga ese carácter, con el estilo más parecido.
pub unsafe fn find(fallback: u64, c: u32, weight: u32, is_italic: bool) -> Option<&'static Font> {
    let mappings = unsafe { &Fallback::at(fallback).data };
    let fits = |mapping: &&Mapping| {
        let mut ranges = mapping.ranges.iter();
        ranges.any(|[first, last]| (*first..=*last).contains(&c))
    };
    mappings.iter().filter(fits).find_map(|mapping| {
        let fonts = unsafe { collection::fonts_of(*mapping.collection) };
        mapping.families.iter().find_map(|family| {
            let font = fonts::matching(fonts, family, weight, is_italic)
                .first()
                .copied()?;
            (font.glyph(c) != 0).then_some(font)
        })
    })
}

unsafe extern "system" fn query_fallback(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FALLBACK]) }
}

type Builder = Object<Lock<Vec<Mapping>>>;

static BUILDER_TABLE: Table<6> = Table([
    query_builder as *const (),
    Builder::add_reference as *const (),
    Builder::release as *const (),
    add as *const (),
    add_all as *const (),
    build as *const (),
]);

pub fn builder() -> u64 {
    Builder::create(&BUILDER_TABLE, Lock::new(Vec::new()))
}

unsafe extern "system" fn query_builder(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[BUILDER]) }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn add(
    this: u64,
    ranges: *const [u32; 2],
    range_count: u32,
    families: *const *const u16,
    family_count: u32,
    collection: u64,
    _locale: *const u16,
    _base_family: *const u16,
    _scale: f32,
) -> i32 {
    if ranges.is_null() || families.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let families = slice::from_raw_parts(families, family_count as usize);
        let mapping = Mapping {
            ranges: slice::from_raw_parts(ranges, range_count as usize).to_vec(),
            families: families.iter().map(|&name| text::read(name)).collect(),
            collection: Reference::new(collection),
        };
        Builder::at(this).data.lock().push(mapping);
    }
    S_OK
}

unsafe extern "system" fn add_all(this: u64, fallback: u64) -> i32 {
    unsafe {
        let added = &Fallback::at(fallback).data;
        Builder::at(this).data.lock().extend_from_slice(added);
    }
    S_OK
}

unsafe extern "system" fn build(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = Fallback::create(&TABLE, Builder::at(this).data.lock().clone()) };
    S_OK
}
