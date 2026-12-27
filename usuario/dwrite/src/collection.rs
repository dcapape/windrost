//! Conjuntos de letras: colecciones por familias, listas sueltas y cómo hacerlos.

use crate::face::{self, NORMAL_WIDTH, style_name, style_of};
use crate::fonts::{self, Family, File, Font};
use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, NO_FONT, S_OK, not_done, nothing, strings, text};
use alloc::string::ToString;
use alloc::vec::Vec;
use comun::user::Lock;

const COLLECTIONS: [u128; 2] = [
    0xA84CEE02_3EEA_4EEE_A827_87C1A02A0FCC,
    0x53585141_D9F8_4095_8321_D73CF6BD116C,
];
const SET: u128 = 0x53585141_D9F8_4095_8321_D73CF6BD116B;
const FAMILIES: [u128; 2] = [
    0x1A0D8438_1D97_4EC1_AEF9_A2FB86ED6ACB,
    0xDA20D8EF_812A_4C43_9802_62EC4ABD7ADD,
];
const FONT: u128 = 0xACD16696_8C14_4F5D_877E_FE3FC1D32737;
const BUILDERS: [u128; 2] = [
    0x2F642AFE_9C68_4F40_B8BE_457401AFCB3D,
    0x3FF7715F_3CDC_4DC6_9B72_EC5621DCCAFD,
];
const LOADERS: [u128; 2] = [
    0x727CAD4E_D6AF_4C9E_8A08_D695B11CAA49,
    0xDC102F47_A12D_4B1C_822D_9E117E33043F,
];

type Fonts = Vec<&'static Font>;

// --- Colección ---

pub struct CollectionData {
    fonts: Fonts,
    families: Vec<Family>,
}

type Collection = Object<CollectionData>;

static COLLECTION: Table<9> = Table([
    query_collection as *const (),
    Collection::add_reference as *const (),
    Collection::release as *const (),
    family_count as *const (),
    family as *const (),
    find_family as *const (),
    font_from_face as *const (),
    // IDWriteFontCollection1
    set_of as *const (),
    family as *const (),
]);

pub fn collection(fonts: &[&'static Font]) -> u64 {
    let data = CollectionData {
        fonts: fonts.to_vec(),
        families: fonts::families(fonts),
    };
    Collection::create(&COLLECTION, data)
}

/// Las letras de una colección. Sin colección, las del sistema.
pub unsafe fn fonts_of<'a>(collection: u64) -> &'a [&'static Font] {
    match collection {
        0 => fonts::system(),
        _ => unsafe { &Collection::at(collection).data.fonts },
    }
}

unsafe extern "system" fn query_collection(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &COLLECTIONS) }
}

unsafe extern "system" fn family_count(this: u64) -> u32 {
    unsafe { Collection::at(this) }.data.families.len() as u32
}

unsafe extern "system" fn family(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let families = &Collection::at(this).data.families;
        let found = families.get(index as usize);
        *target = found.map_or(0, |family| List::create(&LIST, family.clone()));
        if found.is_some() { S_OK } else { E_INVALIDARG }
    }
}

unsafe extern "system" fn find_family(
    this: u64,
    name: *const u16,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    unsafe {
        let name = text::read(name);
        let families = &Collection::at(this).data.families;
        let found = families.iter().position(|f| text::same(&f.name, &name));
        *index = found.map_or(u32::MAX, |at| at as u32);
        *exists = found.is_some() as i32;
    }
    S_OK
}

unsafe extern "system" fn font_from_face(this: u64, face: u64, target: *mut u64) -> i32 {
    unsafe {
        let font = face::font_of(face);
        let families = &Collection::at(this).data.families;
        let is_it = |other: &&Font| core::ptr::eq(*other, font);
        let found = families.iter().find(|f| f.fonts.iter().any(is_it));
        *target = found.map_or(0, |family| member(font, family));
        if found.is_some() { S_OK } else { NO_FONT }
    }
}

unsafe extern "system" fn set_of(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = set(Collection::at(this).data.fonts.clone()) };
    S_OK
}

// --- Familia, que vale también como lista ---

type List = Object<Family>;

static LIST: Table<9> = Table([
    query_list as *const (),
    List::add_reference as *const (),
    List::release as *const (),
    list_collection as *const (),
    list_count as *const (),
    list_font as *const (),
    // IDWriteFontFamily
    list_names as *const (),
    first_matching as *const (),
    all_matching as *const (),
]);

unsafe extern "system" fn query_list(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FAMILIES) }
}

unsafe extern "system" fn list_collection(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = collection(&List::at(this).data.fonts) };
    S_OK
}

unsafe extern "system" fn list_count(this: u64) -> u32 {
    unsafe { List::at(this) }.data.fonts.len() as u32
}

unsafe extern "system" fn list_font(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let family = &List::at(this).data;
        let found = family.fonts.get(index as usize);
        *target = found.map_or(0, |font| member(font, family));
        if found.is_some() { S_OK } else { E_INVALIDARG }
    }
}

unsafe extern "system" fn list_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(List::at(this).data.name.clone()) };
    S_OK
}

unsafe fn best(this: u64, weight: u32, style: u32) -> Family {
    let family = unsafe { &List::at(this).data };
    Family {
        name: family.name.clone(),
        fonts: fonts::matching(&family.fonts, &family.name, weight, style != 0),
    }
}

unsafe extern "system" fn first_matching(
    this: u64,
    weight: u32,
    _stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let family = best(this, weight, style);
        *target = family.fonts.first().map_or(0, |font| member(font, &family));
        if *target != 0 { S_OK } else { NO_FONT }
    }
}

unsafe extern "system" fn all_matching(
    this: u64,
    weight: u32,
    _stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe { *target = List::create(&LIST, best(this, weight, style)) };
    S_OK
}

// --- Letra de una familia ---

type Member = Object<(&'static Font, Family)>;

static MEMBER: Table<14> = Table([
    query_member as *const (),
    Member::add_reference as *const (),
    Member::release as *const (),
    member_family as *const (),
    member_weight as *const (),
    member_stretch as *const (),
    member_style as *const (),
    nothing as *const (), // IsSymbolFont
    member_names as *const (),
    face::no_strings as *const (),
    member_simulations as *const (),
    member_metrics as *const (),
    member_has as *const (),
    member_face as *const (),
]);

fn member(font: &'static Font, family: &Family) -> u64 {
    Member::create(&MEMBER, (font, family.clone()))
}

unsafe fn member_font(this: u64) -> &'static Font {
    unsafe { Member::at(this).data.0 }
}

unsafe extern "system" fn query_member(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FONT]) }
}

unsafe extern "system" fn member_family(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = List::create(&LIST, Member::at(this).data.1.clone()) };
    S_OK
}

unsafe extern "system" fn member_weight(this: u64) -> u32 {
    unsafe { member_font(this) }.weight
}

extern "system" fn member_stretch(_: u64) -> u32 {
    NORMAL_WIDTH
}

unsafe extern "system" fn member_style(this: u64) -> u32 {
    style_of(unsafe { member_font(this) })
}

unsafe extern "system" fn member_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(style_name(member_font(this)).to_string()) };
    S_OK
}

unsafe extern "system" fn member_simulations(this: u64) -> u32 {
    face::simulated(unsafe { member_font(this) })
}

unsafe extern "system" fn member_metrics(this: u64, target: *mut face::Metrics) {
    unsafe { target.write(face::metrics(member_font(this))) }
}

unsafe extern "system" fn member_has(this: u64, c: u32, target: *mut i32) -> i32 {
    unsafe { *target = (member_font(this).glyph(c) != 0) as i32 };
    S_OK
}

unsafe extern "system" fn member_face(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = face::face(member_font(this)) };
    S_OK
}

// --- Conjunto suelto ---

type Set = Object<Fonts>;

static FONT_SET: Table<13> = Table([
    query_set as *const (),
    Set::add_reference as *const (),
    Set::release as *const (),
    set_count as *const (),
    set_reference as *const (),
    not_done as *const (),
    not_done as *const (),
    not_done as *const (),
    not_done as *const (),
    not_done as *const (),
    not_done as *const (),
    set_matching as *const (),
    not_done as *const (),
]);

pub fn set(fonts: Fonts) -> u64 {
    Set::create(&FONT_SET, fonts)
}

pub unsafe fn collection_of_set(set: u64) -> u64 {
    collection(unsafe { &Set::at(set).data })
}

unsafe extern "system" fn query_set(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SET]) }
}

unsafe extern "system" fn set_count(this: u64) -> u32 {
    unsafe { Set::at(this) }.data.len() as u32
}

unsafe extern "system" fn set_reference(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let found = Set::at(this).data.get(index as usize);
        *target = found.map_or(0, |font| face::reference(font));
        if found.is_some() { S_OK } else { E_INVALIDARG }
    }
}

unsafe extern "system" fn set_matching(
    this: u64,
    name: *const u16,
    weight: u32,
    _stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let fonts = &Set::at(this).data;
        *target = set(fonts::matching(
            fonts,
            &text::read(name),
            weight,
            style != 0,
        ));
    }
    S_OK
}

// --- Para hacer conjuntos ---

type Builder = Object<Lock<Fonts>>;

static BUILDER: Table<8> = Table([
    query_builder as *const (),
    Builder::add_reference as *const (),
    Builder::release as *const (),
    add_with_properties as *const (),
    add_reference as *const (),
    add_set as *const (),
    build as *const (),
    add_file as *const (),
]);

pub fn builder() -> u64 {
    Builder::create(&BUILDER, Lock::new(Vec::new()))
}

unsafe extern "system" fn query_builder(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &BUILDERS) }
}

unsafe extern "system" fn add_with_properties(
    this: u64,
    reference: u64,
    _properties: u64,
    _count: u32,
) -> i32 {
    unsafe { add_reference(this, reference) }
}

unsafe extern "system" fn add_reference(this: u64, reference: u64) -> i32 {
    unsafe {
        Builder::at(this)
            .data
            .lock()
            .push(face::referred(reference))
    };
    S_OK
}

unsafe extern "system" fn add_set(this: u64, set: u64) -> i32 {
    unsafe {
        let added = &Set::at(set).data;
        Builder::at(this).data.lock().extend_from_slice(added);
    }
    S_OK
}

unsafe extern "system" fn build(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = set(Builder::at(this).data.lock().clone()) };
    S_OK
}

unsafe extern "system" fn add_file(this: u64, file: u64) -> i32 {
    let fonts = Font::all(unsafe { face::file_of(file) });
    if fonts.is_empty() {
        return crate::BAD_FILE;
    }
    unsafe { Builder::at(this).data.lock().extend(fonts) };
    S_OK
}

// --- Archivos que el programa tiene en memoria ---

type Loader = Object<Lock<u32>>;

static LOADER: Table<6> = Table([
    query_loader as *const (),
    Loader::add_reference as *const (),
    Loader::release as *const (),
    not_done as *const (), // CreateStreamFromKey
    load as *const (),
    loaded as *const (),
]);

pub fn loader() -> u64 {
    Loader::create(&LOADER, Lock::new(0))
}

unsafe extern "system" fn query_loader(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &LOADERS) }
}

/// Se queda una copia, así que da igual de quién sean los datos.
unsafe extern "system" fn load(
    this: u64,
    _factory: u64,
    data: *const u8,
    size: u32,
    _owner: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        let file = File::new(face::bytes(data, size).to_vec());
        *Loader::at(this).data.lock() += 1;
        *target = face::file(file);
    }
    S_OK
}

unsafe extern "system" fn loaded(this: u64) -> u32 {
    *unsafe { Loader::at(this) }.data.lock()
}
