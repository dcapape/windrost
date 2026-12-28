//! Sets of fonts: collections by family, loose lists and how to make them.

use crate::fonts::{self, Alias, Family, Font};
use crate::object::{Object, Table, query};
use crate::strings::{self, Named};
use crate::{E_INVALIDARG, NO_FONT, Reference, S_OK, face, files, text};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;

const COLLECTIONS: [u128; 2] = [
    0xA84CEE02_3EEA_4EEE_A827_87C1A02A0FCC,
    0x53585141_D9F8_4095_8321_D73CF6BD116C,
];
const SET: u128 = 0x53585141_D9F8_4095_8321_D73CF6BD116B;
const FAMILIES: [u128; 3] = [
    0x1A0D8438_1D97_4EC1_AEF9_A2FB86ED6ACB,
    0xDA20D8EF_812A_4C43_9802_62EC4ABD7ADD,
    0xDA20D8EF_812A_4C43_9802_62EC4ABD7ADF,
];
const LISTS: [u128; 2] = [
    0x1A0D8438_1D97_4EC1_AEF9_A2FB86ED6ACB,
    0xDA20D8EF_812A_4C43_9802_62EC4ABD7ADE,
];
const FONTS: [u128; 3] = [
    0xACD16696_8C14_4F5D_877E_FE3FC1D32737,
    0xACD16696_8C14_4F5D_877E_FE3FC1D32738,
    0x29748ED6_8C9C_4A6A_BE0B_D912E8538944,
];
const BUILDERS: [u128; 2] = [
    0x2F642AFE_9C68_4F40_B8BE_457401AFCB3D,
    0x3FF7715F_3CDC_4DC6_9B72_EC5621DCCAFD,
];
type Fonts = Vec<&'static Font>;

// --- Collection ---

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

/// That of the system fonts. It is always the same one.
pub fn system() -> Reference {
    static SYSTEM: Lock<u64> = Lock::new(0);
    let mut own = SYSTEM.lock();
    if *own == 0 {
        *own = collection(fonts::system());
    }
    // SAFETY: that one is never released.
    unsafe { Reference::new(*own) }
}

/// The one the program says, or the system's.
unsafe fn whole(collection: u64) -> Reference {
    match collection {
        0 => system(),
        _ => unsafe { Reference::new(collection) },
    }
}

/// The fonts of a collection. Without a collection, the system's.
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
        *target = found.map_or(0, |family| {
            let collection = Reference::new(this);
            ListData::create(&FAMILY, family.clone(), collection)
        });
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
        *target = 0;
        if face == 0 {
            return E_INVALIDARG;
        }
        let font = face::font_of(face);
        let families = &Collection::at(this).data.families;
        let all = || families.iter().flat_map(|family| &family.fonts).copied();
        // The same font can be there under two names: the one with its own name goes first.
        let same = all().find(|other| core::ptr::eq(*other, font));
        let found = same.or_else(|| all().find(|other| face::is_like(other, font)));
        match found {
            Some(font) => *target = member_of(font, this),
            None => return NO_FONT,
        }
    }
    S_OK
}

unsafe extern "system" fn set_of(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = set(Collection::at(this).data.fonts.clone()) };
    S_OK
}

// --- Families and loose lists ---

#[derive(Clone)]
struct ListData {
    family: Family,
    /// Where it comes from.
    collection: Reference,
}

type List = Object<ListData>;

impl ListData {
    fn create<const N: usize>(
        table: &'static Table<N>,
        family: Family,
        collection: Reference,
    ) -> u64 {
        List::create(table, Self { family, collection })
    }
}

static FAMILY: Table<12> = Table([
    query_family as *const (),
    List::add_reference as *const (),
    List::release as *const (),
    list_collection as *const (),
    list_count as *const (),
    list_font as *const (),
    // IDWriteFontFamily
    list_names as *const (),
    first_matching as *const (),
    all_matching as *const (),
    // IDWriteFontFamily1
    list_locality as *const (),
    list_font as *const (),
    list_reference as *const (),
]);

static LIST: Table<9> = Table([
    query_list as *const (),
    List::add_reference as *const (),
    List::release as *const (),
    list_collection as *const (),
    list_count as *const (),
    list_font as *const (),
    // IDWriteFontList1
    list_locality as *const (),
    list_font as *const (),
    list_reference as *const (),
]);

unsafe extern "system" fn query_family(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FAMILIES) }
}

unsafe extern "system" fn query_list(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &LISTS) }
}

unsafe extern "system" fn list_collection(this: u64, target: *mut u64) -> i32 {
    unsafe { List::at(this).data.collection.give(target) };
    S_OK
}

unsafe extern "system" fn list_count(this: u64) -> u32 {
    unsafe { List::at(this) }.data.family.fonts.len() as u32
}

unsafe extern "system" fn list_font(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let list = &List::at(this).data;
        let found = list.family.fonts.get(index as usize);
        give_member(found.copied(), *list.collection, target)
    }
}

unsafe extern "system" fn list_locality(this: u64, index: u32) -> u32 {
    let fonts = unsafe { &List::at(this).data.family.fonts };
    let found = fonts.get(index as usize);
    found.map_or(0, |font| face::place_of(font))
}

unsafe extern "system" fn list_reference(this: u64, index: u32, target: *mut u64) -> i32 {
    unsafe {
        let found = List::at(this).data.family.fonts.get(index as usize);
        *target = found.map_or(0, |font| face::reference(font));
        if found.is_some() { S_OK } else { E_INVALIDARG }
    }
}

unsafe extern "system" fn list_names(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let family = &List::at(this).data.family;
        let names = family.fonts.first().map(|font| values(font, 1));
        *target = strings::create(names.unwrap_or_else(|| strings::english(&family.name)));
    }
    S_OK
}

/// Its own, with the most similar ones first. The ones that have to be simulated are already there
/// too.
unsafe fn best(this: u64, look: [u32; 2], style: u32) -> Family {
    let mut family = unsafe { &List::at(this).data.family }.clone();
    fonts::sort(&mut family.fonts, look, style != 0);
    family
}

unsafe extern "system" fn first_matching(
    this: u64,
    weight: u32,
    stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let family = best(this, [weight, stretch], style);
        let collection = *List::at(this).data.collection;
        let how = [fonts::is_bold_weight(weight), style != 0];
        let first = family.fonts.first().map(|font| font.alike(how));
        *target = 0;
        match first {
            Some(font) => give_member(Some(font), collection, target),
            None => NO_FONT,
        }
    }
}

unsafe extern "system" fn all_matching(
    this: u64,
    weight: u32,
    stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let collection = List::at(this).data.collection.clone();
        let family = best(this, [weight, stretch], style);
        *target = ListData::create(&LIST, family, collection);
    }
    S_OK
}

// --- Font of a family ---

type Member = Object<(&'static Font, Reference)>;

static MEMBER: Table<24> = Table([
    query_member as *const (),
    Member::add_reference as *const (),
    Member::release as *const (),
    member_family as *const (),
    member_weight as *const (),
    member_stretch as *const (),
    member_style as *const (),
    member_is_symbol as *const (),
    member_names as *const (),
    member_told as *const (),
    member_simulations as *const (),
    member_metrics as *const (),
    member_has as *const (),
    member_face as *const (),
    // IDWriteFont1
    member_more_metrics as *const (),
    member_panose as *const (),
    member_ranges as *const (),
    member_is_monospaced as *const (),
    // IDWriteFont2
    crate::colors::is_member_colored as *const (),
    // IDWriteFont3
    member_face as *const (),
    member_is_equal as *const (),
    member_reference as *const (),
    member_has_character as *const (),
    member_locality as *const (),
]);

unsafe extern "system" fn member_locality(this: u64) -> u32 {
    face::place_of(unsafe { member_font(this) })
}

/// The font within its collection, if it does not have to be downloaded first.
unsafe fn give_member(font: Option<&'static Font>, collection: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        match font.map(Font::now) {
            Some(Ok(font)) => *target = member_of(font, collection),
            Some(Err(status)) => return status,
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

/// The font within its collection. Without a collection, in the system's.
pub unsafe fn member_of(font: &'static Font, collection: u64) -> u64 {
    let font = font.arrived().unwrap_or(font);
    Member::create(&MEMBER, (font, unsafe { whole(collection) }))
}

pub unsafe fn member_font(this: u64) -> &'static Font {
    unsafe { Member::at(this).data.0 }
}

unsafe extern "system" fn query_member(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FONTS) }
}

unsafe extern "system" fn member_family(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let (font, own) = &Member::at(this).data;
        let families = &Collection::at(**own).data.families;
        let found = families.iter().find(|family| family.name == font.family);
        let family = found.cloned().unwrap_or_else(|| Family {
            name: font.family.clone(),
            fonts: alloc::vec![*font],
        });
        *target = ListData::create(&FAMILY, family, own.clone());
    }
    S_OK
}

unsafe extern "system" fn member_weight(this: u64) -> u32 {
    unsafe { member_font(this) }.weight
}

unsafe extern "system" fn member_stretch(this: u64) -> u32 {
    unsafe { member_font(this) }.width
}

unsafe extern "system" fn member_style(this: u64) -> u32 {
    face::style_of(unsafe { member_font(this) })
}

unsafe extern "system" fn member_is_symbol(this: u64) -> i32 {
    unsafe { member_font(this) }.is_symbol() as i32
}

unsafe extern "system" fn member_names(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = strings::create(face::face_names_of(member_font(this))) };
    S_OK
}

unsafe extern "system" fn member_told(
    this: u64,
    which: u32,
    target: *mut u64,
    exists: *mut i32,
) -> i32 {
    unsafe { face::told_of(member_font(this), which, target, exists) }
}

unsafe extern "system" fn member_simulations(this: u64) -> u32 {
    face::simulated(unsafe { member_font(this) })
}

unsafe extern "system" fn member_metrics(this: u64, target: *mut face::Metrics) {
    unsafe { target.write(face::metrics(member_font(this))) }
}

unsafe extern "system" fn member_more_metrics(this: u64, target: *mut face::MoreMetrics) {
    unsafe { face::more_metrics_of(member_font(this), target) }
}

unsafe extern "system" fn member_panose(this: u64, target: *mut [u8; 10]) {
    unsafe { *target = face::panose_of(member_font(this)) };
}

unsafe extern "system" fn member_ranges(
    this: u64,
    room: u32,
    target: *mut [u32; 2],
    count: *mut u32,
) -> i32 {
    unsafe { face::ranges_of(member_font(this), room, target, count) }
}

unsafe extern "system" fn member_is_monospaced(this: u64) -> i32 {
    unsafe { member_font(this) }.face.is_monospaced() as i32
}

unsafe extern "system" fn member_has(this: u64, c: u32, target: *mut i32) -> i32 {
    unsafe { *target = member_has_character(this, c) };
    S_OK
}

unsafe extern "system" fn member_has_character(this: u64, c: u32) -> i32 {
    (unsafe { member_font(this) }.glyph(c) != 0) as i32
}

unsafe extern "system" fn member_face(this: u64, target: *mut u64) -> i32 {
    unsafe { face::give(member_font(this).now(), target) }
}

unsafe extern "system" fn member_is_equal(this: u64, other: u64) -> i32 {
    unsafe { (other != 0 && face::is_like(member_font(this), member_font(other))) as i32 }
}

unsafe extern "system" fn member_reference(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = face::reference(member_font(this)) };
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
    find_reference as *const (),
    find_face as *const (),
    all_values as *const (),
    values_in as *const (),
    values_of as *const (),
    occurrences as *const (),
    set_matching as *const (),
    set_filtered as *const (),
]);

pub fn set(fonts: Fonts) -> u64 {
    Set::create(&FONT_SET, fonts)
}

pub unsafe fn set_fonts<'a>(set: u64) -> &'a [&'static Font] {
    unsafe { &Set::at(set).data }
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

unsafe fn found(this: u64, font: &Font, index: *mut u32, exists: *mut i32) -> i32 {
    unsafe {
        let mut fonts = Set::at(this).data.iter();
        let at = fonts.position(|own| face::is_like(own, font));
        *index = at.map_or(u32::MAX, |at| at as u32);
        *exists = at.is_some() as i32;
    }
    S_OK
}

unsafe extern "system" fn find_reference(
    this: u64,
    reference: u64,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    match reference {
        0 => E_INVALIDARG,
        _ => unsafe { found(this, face::referred(reference), index, exists) },
    }
}

unsafe extern "system" fn find_face(
    this: u64,
    face: u64,
    index: *mut u32,
    exists: *mut i32,
) -> i32 {
    match face {
        0 => E_INVALIDARG,
        _ => unsafe { found(this, face::font_of(face), index, exists) },
    }
}

/// `DWRITE_FONT_PROPERTY`.
#[repr(C)]
struct Property {
    id: u32,
    value: *const u16,
    locale: *const u16,
}

/// The last of `DWRITE_FONT_PROPERTY_ID`.
const LAST_PROPERTY: u32 = 14;

/// What can be known about a font in order to search for it.
fn values(font: &Font, id: u32) -> Vec<Named> {
    const FULL_NAME: u32 = 16;
    const POSTSCRIPT: u32 = 17;
    if let Some(given) = font.given {
        return fonts::given_values(given, id);
    }
    let number = |value: u32| alloc::vec![(String::new(), value.to_string())];
    match id {
        1 | 2 | 5 => face::family_names_of(font),
        3 | 13 => face::face_names_of(font),
        4 => font.told(FULL_NAME),
        6 => font.told(POSTSCRIPT),
        10 => number(font.weight),
        11 => number(font.width),
        12 => number(face::style_of(font)),
        _ => Vec::new(),
    }
}

/// All the distinct ones, in the order of the fonts.
unsafe fn distinct(this: u64, id: u32, is_wanted: impl Fn(&str) -> bool) -> Vec<Named> {
    let fonts = unsafe { &Set::at(this).data };
    let all = fonts.iter().flat_map(|font| values(font, id));
    let mut found = Vec::new();
    for named in all.filter(|(locale, _)| is_wanted(locale)) {
        if !found.contains(&named) {
            found.push(named);
        }
    }
    found
}

unsafe extern "system" fn all_values(this: u64, id: u32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        if id > LAST_PROPERTY {
            return E_INVALIDARG;
        }
        *target = strings::list(distinct(this, id, |_| true));
    }
    S_OK
}

/// Only in the requested languages, separated with `;`. If there are none, in English.
unsafe extern "system" fn values_in(
    this: u64,
    id: u32,
    locales: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if id > LAST_PROPERTY {
            return E_INVALIDARG;
        }
        let locales = text::read(locales);
        let is_asked = |own: &str| {
            own.is_empty()
                || locales
                    .split(';')
                    .any(|asked| text::same(asked.trim(), own))
        };
        let mut found = distinct(this, id, is_asked);
        if found.is_empty() {
            found = distinct(this, id, |own| text::same(own, strings::ENGLISH));
        }
        *target = strings::list(found);
    }
    S_OK
}

unsafe extern "system" fn values_of(
    this: u64,
    index: u32,
    id: u32,
    exists: *mut i32,
    target: *mut u64,
) -> i32 {
    unsafe {
        (*exists, *target) = (0, 0);
        let fonts = &Set::at(this).data;
        let Some(font) = fonts.get(index as usize).filter(|_| id <= LAST_PROPERTY) else {
            return E_INVALIDARG;
        };
        let values = values(font, id);
        if !values.is_empty() {
            (*exists, *target) = (1, strings::create(values));
        }
    }
    S_OK
}

/// Whether the font has that name, in any language. By weight, width or slant none is found, as in
/// Windows.
unsafe fn has(font: &Font, property: &Property) -> bool {
    let value = unsafe { text::read(property.value) };
    let is_name = !matches!(property.id, 10..=12);
    let values = values(font, property.id);
    is_name && values.iter().any(|(_, own)| text::same(own, &value))
}

unsafe extern "system" fn occurrences(
    this: u64,
    property: *const Property,
    target: *mut u32,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(property) = property.as_ref() else {
            return E_INVALIDARG;
        };
        let fonts = Set::at(this).data.iter();
        *target = fonts.filter(|font| has(font, property)).count() as u32;
    }
    S_OK
}

/// The ones that match everything.
unsafe extern "system" fn set_filtered(
    this: u64,
    properties: *const Property,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if properties.is_null() || count == 0 {
            return E_INVALIDARG;
        }
        let properties = core::slice::from_raw_parts(properties, count as usize);
        let fits = |font: &&&'static Font| properties.iter().all(|own| has(font, own));
        *target = set(Set::at(this).data.iter().filter(fits).copied().collect());
    }
    S_OK
}

unsafe extern "system" fn set_matching(
    this: u64,
    name: *const u16,
    weight: u32,
    stretch: u32,
    style: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let name = text::read(name);
        let look = [weight, stretch];
        *target = set(fonts::matching(set_fonts(this), &name, look, style != 0));
    }
    S_OK
}

// --- For making sets ---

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

/// With what the program says about it, and nothing of what its file carries.
unsafe extern "system" fn add_with_properties(
    this: u64,
    reference: u64,
    properties: *const Property,
    count: u32,
) -> i32 {
    unsafe {
        if reference == 0 || properties.is_null() && count != 0 {
            return E_INVALIDARG;
        }
        let font = face::referred(reference);
        let properties = match count {
            0 => &[],
            _ => core::slice::from_raw_parts(properties, count as usize),
        };
        let given = |one: &Property| {
            let locale = text::read(one.locale).to_ascii_lowercase();
            (one.id, (locale, text::read(one.value)))
        };
        let mut given: Vec<_> = properties.iter().map(given).collect();
        // Each piece of data, with its languages in order.
        given.sort_by(|(a, (locale_a, _)), (b, (locale_b, _))| (a, locale_a).cmp(&(b, locale_b)));
        let how = [font.is_bold_simulated, font.is_simulated];
        let made = Font::one(font.file, font.index, how, Alias::Given(&given));
        Builder::at(this).data.lock().push(made.unwrap_or(font));
    }
    S_OK
}

unsafe extern "system" fn add_reference(this: u64, reference: u64) -> i32 {
    if reference == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let font = face::referred(reference);
        Builder::at(this).data.lock().push(font);
    }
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
    // Of the ones that are not here, only what the program says is known.
    let told = |&font: &&'static Font| match font.given {
        Some(_) => Ok(font),
        None => font.arrived(),
    };
    let fonts: Result<Fonts, i32> = unsafe { Builder::at(this) }
        .data
        .lock()
        .iter()
        .map(told)
        .collect();
    unsafe { *target = 0 };
    match fonts {
        Ok(fonts) => unsafe { *target = set(fonts) },
        Err(status) => return status,
    }
    S_OK
}

unsafe extern "system" fn add_file(this: u64, file: u64) -> i32 {
    if file == 0 {
        return E_INVALIDARG;
    }
    let fonts = match unsafe { files::file_of(file) } {
        Ok(file) => Font::all(file),
        Err(status) => return status,
    };
    if fonts.is_empty() {
        return crate::BAD_FILE;
    }
    unsafe { Builder::at(this).data.lock().extend(fonts) };
    S_OK
}
