//! Qué letra usar cuando la elegida no tiene un carácter (`IDWriteFontFallback`).

use crate::fonts::{self, Font};
use crate::object::{Object, Table, query};
use crate::shape::{self, Kind};
use crate::{E_INVALIDARG, Reference, S_OK, analyzer, collection, text};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;
use unicode_script::UnicodeScript;

const FALLBACK: u128 = 0xEFA008F9_F7A1_48BF_B05C_F224713CC0FF;
const BUILDER: u128 = 0xFD882D06_8ABA_4FB8_B849_8BE8B73E14DE;

/// Para estos caracteres, estas familias por orden.
#[derive(Clone)]
struct Mapping {
    ranges: Vec<[u32; 2]>,
    families: Vec<String>,
    collection: Reference,
    /// Solo para textos en ese idioma y con esa letra, si no están vacíos.
    locale: String,
    base: String,
    /// Lo que hay que agrandarlas.
    scale: f32,
}

/// La letra que se quería.
pub struct Wanted<'a> {
    pub family: &'a str,
    /// Lo gruesa y lo ancha.
    pub weight: [u32; 2],
    pub is_italic: bool,
    pub locale: &'a str,
}

/// La que toca a un carácter, y de qué parte de la lista sale.
pub struct Found {
    pub font: &'static Font,
    pub scale: f32,
    collection: Reference,
    place: [usize; 2],
}

type Fallback = Object<Vec<Mapping>>;

static TABLE: Table<4> = Table([
    query_fallback as *const (),
    Fallback::add_reference as *const (),
    Fallback::release as *const (),
    map as *const (),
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
        locale: String::new(),
        base: String::new(),
        scale: 1.0,
    };
    Fallback::create(&TABLE, alloc::vec![mapping])
}

/// La primera letra que tenga ese carácter, con el estilo más parecido.
pub unsafe fn find(fallback: u64, c: u32, wanted: &Wanted) -> Option<Found> {
    let mappings = unsafe { &Fallback::at(fallback).data };
    mappings.iter().enumerate().find_map(|(at, mapping)| {
        let is_for = |own: &str, asked: &str| own.is_empty() || text::same(own, asked);
        if !is_for(&mapping.locale, wanted.locale) || !is_for(&mapping.base, wanted.family) {
            return None;
        }
        let mut ranges = mapping.ranges.iter();
        let range = ranges.position(|[first, last]| (*first..=*last).contains(&c))?;
        let fonts = unsafe { collection::fonts_of(*mapping.collection) };
        let font = mapping.families.iter().find_map(|family| {
            let found = fonts::matching(fonts, family, wanted.weight, wanted.is_italic);
            let first = found.into_iter().next();
            first
                .and_then(|font| font.now().ok())
                .filter(|font| font.glyph(c) != 0)
        })?;
        Some(Found {
            font,
            scale: mapping.scale,
            collection: mapping.collection.clone(),
            place: [at, range],
        })
    })
}

/// De dónde sale la letra de un trozo del texto.
#[derive(PartialEq)]
enum From {
    Own,
    Other([usize; 2]),
    Nowhere,
}

/// `MapCharacters`: hasta dónde llega la letra del primer carácter, y cuál es.
unsafe extern "system" fn map(
    this: u64,
    source: u64,
    start: u32,
    length: u32,
    collection: u64,
    family: *const u16,
    weight: u32,
    style: u32,
    stretch: u32,
    mapped: *mut u32,
    target: *mut u64,
    scale: *mut f32,
) -> i32 {
    unsafe {
        (*mapped, *target, *scale) = (0, 0, 1.0);
        let text = match analyzer::read(source, start, length) {
            Ok(text) => text,
            Err(status) => return status,
        };
        let family = text::read(family);
        let locale = analyzer::locale(source, start);
        let wanted = Wanted {
            family: &family,
            weight: [weight, stretch],
            is_italic: style != 0,
            locale: &locale,
        };
        let fonts = collection::fonts_of(collection);
        let own = fonts::matching(fonts, &family, wanted.weight, wanted.is_italic);
        let own = own.first().and_then(|font| font.now().ok());
        let mut first = None;
        for c in char::decode_utf16(text) {
            let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
            // Lo que no se ve y los acentos van con lo de antes.
            let follows = shape::kind(c as u32) != Kind::Glyph
                || c.script() == unicode_script::Script::Inherited;
            if first.is_some() && follows {
                *mapped += c.len_utf16() as u32;
                continue;
            }
            let has_own = own.is_some_and(|font| font.glyph(c as u32) != 0);
            let from = match has_own {
                true => From::Own,
                false => match find(this, c as u32, &wanted) {
                    Some(found) => {
                        let place = From::Other(found.place);
                        if first.is_none() {
                            *target = collection::member_of(found.font, *found.collection);
                            *scale = found.scale;
                        }
                        place
                    }
                    None => From::Nowhere,
                },
            };
            match &first {
                Some(first) if *first != from => break,
                Some(_) => {}
                None => first = Some(from),
            }
            *mapped += c.len_utf16() as u32;
        }
        if let (Some(From::Own), Some(own)) = (first, own) {
            *target = collection::member_of(own, collection);
        }
    }
    S_OK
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
    locale: *const u16,
    base: *const u16,
    scale: f32,
) -> i32 {
    if ranges.is_null() || families.is_null() || scale <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe {
        let families = slice::from_raw_parts(families, family_count as usize);
        let mapping = Mapping {
            ranges: slice::from_raw_parts(ranges, range_count as usize).to_vec(),
            families: families.iter().map(|&name| text::read(name)).collect(),
            collection: Reference::new(collection),
            locale: text::read(locale),
            base: text::read(base),
            scale,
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
