//! The attributes that are objects: what something is painted with, the dashes, the points and the
//! paths. When they are of an element, what is changed in them is changed there.

use super::values::{self, Length, Paint, PathData, paint};
use super::{Document, ELEMENT, Element, id_bytes, length_of, read_text, with, write_text};
use crate::object::{Object, Table, query};
use crate::owned::{Owned, ask};
use crate::types::{Color, Point, RESOURCE};
use crate::{E_INVALIDARG, S_OK, geometry, give, hand_over};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

const ATTRIBUTE: u128 = 0xC9CDB0DD_F8C9_4E70_B7C2_301C80292C5E;
const PAINT: u128 = 0xD59BAB0A_68A2_455B_A5DC_9EB2854E2490;
const PATH: u128 = 0xC095E4F4_BB98_43D6_9745_4D1B84EC9888;
const POINTS: u128 = 0x9DBE4C0D_3572_4DD9_9825_5530813BB712;
const DASHES: u128 = 0xF1C0CA52_92A3_4F00_B4CE_F35691EFD9D9;

#[derive(Clone)]
enum Value {
    Paint(Paint),
    Dashes(Vec<Length>),
    Points(Vec<Point>),
    Path(PathData),
}

impl Value {
    fn text(&self) -> String {
        match self {
            Self::Paint(paint) => paint.text(),
            Self::Dashes(all) => {
                let all: Vec<String> = all.iter().map(|length| length.text()).collect();
                all.join(" ")
            }
            Self::Points(all) => {
                let all: Vec<f32> = all.iter().flat_map(|point| [point.x, point.y]).collect();
                values::written(&all)
            }
            Self::Path(path) => path.text(|value| format!("{value}")),
        }
    }

    fn id(&self) -> u128 {
        match self {
            Self::Paint(_) => PAINT,
            Self::Dashes(_) => DASHES,
            Self::Points(_) => POINTS,
            Self::Path(_) => PATH,
        }
    }
}

pub struct Data {
    factory: Owned,
    value: Lock<Value>,
    /// The element it belongs to, and as which attribute.
    owner: Lock<Option<(Owned, String)>>,
}

type Attribute = Object<Data>;

static PAINT_TABLE: Table<13> = Table([
    query_attribute as *const (),
    Attribute::add_reference as *const (),
    Attribute::release as *const (),
    factory as *const (),
    element as *const (),
    clone as *const (),
    set_kind as *const (),
    kind as *const (),
    set_color as *const (),
    color as *const (),
    set_id as *const (),
    id as *const (),
    id_length as *const (),
]);

static DASHES_TABLE: Table<12> = Table([
    query_attribute as *const (),
    Attribute::add_reference as *const (),
    Attribute::release as *const (),
    factory as *const (),
    element as *const (),
    clone as *const (),
    remove_dashes as *const (),
    update_dashes as *const (),
    update_plain_dashes as *const (),
    dashes as *const (),
    plain_dashes as *const (),
    dash_count as *const (),
]);

static POINTS_TABLE: Table<10> = Table([
    query_attribute as *const (),
    Attribute::add_reference as *const (),
    Attribute::release as *const (),
    factory as *const (),
    element as *const (),
    clone as *const (),
    remove_points as *const (),
    update_points as *const (),
    points as *const (),
    point_count as *const (),
]);

static PATH_TABLE: Table<15> = Table([
    query_attribute as *const (),
    Attribute::add_reference as *const (),
    Attribute::release as *const (),
    factory as *const (),
    element as *const (),
    clone as *const (),
    remove_numbers as *const (),
    update_numbers as *const (),
    numbers as *const (),
    number_count as *const (),
    remove_commands as *const (),
    update_commands as *const (),
    commands as *const (),
    command_count as *const (),
    create_geometry as *const (),
]);

fn new(factory: &Owned, value: Value, owner: Option<(Owned, String)>) -> u64 {
    let id = value.id();
    let data = Data {
        factory: factory.clone(),
        value: Lock::new(value),
        owner: Lock::new(owner),
    };
    match id {
        PAINT => Attribute::create(&PAINT_TABLE, data),
        DASHES => Attribute::create(&DASHES_TABLE, data),
        POINTS => Attribute::create(&POINTS_TABLE, data),
        _ => Attribute::create(&PATH_TABLE, data),
    }
}

/// Two objects can speak about the same element.
unsafe fn node_of(element: u64) -> (u64, usize) {
    // SAFETY: the caller guarantees it.
    let own = &unsafe { Element::at(element) }.data;
    (own.document.0, own.node)
}

unsafe fn is_one(object: u64) -> bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        Attribute::is(object, &PAINT_TABLE)
            || Attribute::is(object, &DASHES_TABLE)
            || Attribute::is(object, &POINTS_TABLE)
            || Attribute::is(object, &PATH_TABLE)
    }
}

/// What one says, if it can be given to an element: it is only of one at a time.
pub unsafe fn text_of(object: u64, element: u64, name: &str) -> Option<String> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let own = is_one(object).then(|| &Attribute::at(object).data)?;
        let is_fine = match &*own.owner.lock() {
            Some((owner, own)) => own == name && node_of(owner.0) == node_of(element),
            None => true,
        };
        is_fine.then(|| own.value.lock().text())
    }
}

pub unsafe fn attach(object: u64, element: u64, name: String) {
    // SAFETY: the caller guarantees it.
    unsafe { *Attribute::at(object).data.owner.lock() = Some((Owned::new(element), name)) };
}

/// The object of an attribute of an element, which is the type the program asks for.
pub unsafe fn of(element: u64, name: String, text: &str, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let wanted = match crate::object::guid(id) {
            ATTRIBUTE => match name.as_str() {
                "fill" | "stroke" => PAINT,
                "stroke-dasharray" => DASHES,
                "points" => POINTS,
                "d" => PATH,
                _ => return E_INVALIDARG,
            },
            other => other,
        };
        let value = match wanted {
            PAINT => match Paint::parse(text) {
                Some(paint) => Value::Paint(paint),
                None => return E_INVALIDARG,
            },
            DASHES => Value::Dashes(values::dashes(text).unwrap_or_default()),
            POINTS => Value::Points(values::points(text).unwrap_or_default()),
            PATH => Value::Path(PathData::parse(text)),
            _ => return E_INVALIDARG,
        };
        let document = Element::at(element).data.document.0;
        let factory = &Document::at(document).data.factory;
        let made = new(factory, value, Some((Owned::new(element), name)));
        hand_over(made, id, target)
    }
}

/// Changes one, and tells its element.
unsafe fn change(this: u64, action: impl FnOnce(&mut Value) -> Option<()>) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let own = &Attribute::at(this).data;
        let text = {
            let mut value = own.value.lock();
            if action(&mut value).is_none() {
                return E_INVALIDARG;
            }
            value.text()
        };
        if let Some((element, name)) = &*own.owner.lock() {
            with(element.0, |tree, node| tree.set(node, name, text));
        }
    }
    S_OK
}

unsafe fn look<T>(this: u64, action: impl FnOnce(&Value) -> T) -> T {
    // SAFETY: the caller guarantees it.
    action(&unsafe { Attribute::at(this) }.data.value.lock())
}

// --- What they all have ---

unsafe extern "system" fn query_attribute(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let own = look(this, Value::id);
        query(this, id, target, &[RESOURCE, ATTRIBUTE, own])
    }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Attribute::at(this).data.factory, target) }
}

unsafe extern "system" fn element(this: u64, target: *mut u64) {
    unsafe {
        *target = 0;
        if let Some((element, _)) = &*Attribute::at(this).data.owner.lock()
            && let Some(own) = ask(element.0, ELEMENT)
        {
            give(&own, target);
        }
    }
}

/// The copy belongs to no element.
unsafe extern "system" fn clone(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let value = look(this, Value::clone);
        *target = new(&Attribute::at(this).data.factory, value, None);
    }
    S_OK
}

// --- Paint ---

unsafe fn document_factory<'a>(document: u64) -> &'a Owned {
    // SAFETY: the caller guarantees it.
    unsafe { &Document::at(document).data.factory }
}

pub unsafe extern "system" fn new_paint(
    document: u64,
    kind: u32,
    color: *const Color,
    id: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if kind > paint::URI_CURRENT || (kind >= paint::URI && id.is_null()) {
            return E_INVALIDARG;
        }
        let made = Paint {
            kind,
            color: color.as_ref().copied().unwrap_or(values::BLACK),
            id: read_text(id),
        };
        *target = new(document_factory(document), Value::Paint(made), None);
    }
    S_OK
}

unsafe fn change_paint(this: u64, action: impl FnOnce(&mut Paint)) -> i32 {
    unsafe {
        change(this, |value| {
            let Value::Paint(paint) = value else {
                return None;
            };
            action(paint);
            Some(())
        })
    }
}

unsafe fn look_paint<T>(this: u64, action: impl FnOnce(&Paint) -> T) -> T {
    unsafe {
        look(this, |value| match value {
            Value::Paint(paint) => action(paint),
            _ => action(&Paint::NONE),
        })
    }
}

unsafe extern "system" fn set_kind(this: u64, kind: u32) -> i32 {
    if kind > paint::URI_CURRENT {
        return E_INVALIDARG;
    }
    unsafe { change_paint(this, |paint| paint.kind = kind) }
}

unsafe extern "system" fn kind(this: u64) -> u32 {
    unsafe { look_paint(this, |paint| paint.kind) }
}

unsafe extern "system" fn set_color(this: u64, color: *const Color) -> i32 {
    unsafe { change_paint(this, |paint| paint.color = *color) }
}

unsafe extern "system" fn color(this: u64, target: *mut Color) {
    unsafe { *target = look_paint(this, |paint| paint.color) };
}

unsafe extern "system" fn set_id(this: u64, id: *const u16) -> i32 {
    unsafe {
        let id = read_text(id);
        change_paint(this, |paint| paint.id = id)
    }
}

unsafe extern "system" fn id(this: u64, target: *mut u16, size: u32) -> i32 {
    unsafe { look_paint(this, |paint| write_text(&paint.id, target, size)) }
}

unsafe extern "system" fn id_length(this: u64) -> u32 {
    unsafe { look_paint(this, |paint| length_of(&paint.id)) }
}

// --- Lists ---

/// Removes so many from the end.
fn shorten<T>(all: &mut Vec<T>, count: u32) -> Option<()> {
    let left = all.len().checked_sub(count as usize)?;
    all.truncate(left);
    Some(())
}

/// Writes some from one place on, which can go past the end.
unsafe fn update<T: Copy + Default>(
    all: &mut Vec<T>,
    given: *const T,
    count: u32,
    start: u32,
) -> Option<()> {
    let (start, count) = (start as usize, count as usize);
    if start > all.len() || (given.is_null() && count != 0) {
        return None;
    }
    if all.len() < start + count {
        all.resize(start + count, T::default());
    }
    for (at, place) in all[start..start + count].iter_mut().enumerate() {
        // SAFETY: the caller guarantees it.
        *place = unsafe { *given.add(at) };
    }
    Some(())
}

unsafe fn copy<T: Copy>(all: &[T], target: *mut T, count: u32, start: u32) -> i32 {
    let (start, count) = (start as usize, count as usize);
    let Some(wanted) = all.get(start..start.saturating_add(count)) else {
        return E_INVALIDARG;
    };
    // SAFETY: the caller guarantees that they fit.
    unsafe { core::ptr::copy_nonoverlapping(wanted.as_ptr(), target, count) };
    S_OK
}

unsafe fn list<T: Copy>(given: *const T, count: u32) -> Option<Vec<T>> {
    match count {
        0 => Some(Vec::new()),
        _ if given.is_null() => None,
        // SAFETY: the caller guarantees it.
        _ => Some(unsafe { core::slice::from_raw_parts(given, count as usize) }.to_vec()),
    }
}

impl Default for Length {
    fn default() -> Self {
        Self::new(0.0)
    }
}

pub unsafe extern "system" fn new_dashes(
    document: u64,
    given: *const Length,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(all) = list(given, count) else {
            return E_INVALIDARG;
        };
        *target = new(document_factory(document), Value::Dashes(all), None);
    }
    S_OK
}

unsafe fn change_dashes(this: u64, action: impl FnOnce(&mut Vec<Length>) -> Option<()>) -> i32 {
    unsafe {
        change(this, |value| match value {
            Value::Dashes(all) => action(all),
            _ => None,
        })
    }
}

unsafe fn look_dashes<T>(this: u64, action: impl FnOnce(&[Length]) -> T) -> T {
    unsafe {
        look(this, |value| match value {
            Value::Dashes(all) => action(all),
            _ => action(&[]),
        })
    }
}

unsafe extern "system" fn remove_dashes(this: u64, count: u32) -> i32 {
    unsafe { change_dashes(this, |all| shorten(all, count)) }
}

unsafe extern "system" fn update_dashes(
    this: u64,
    given: *const Length,
    count: u32,
    start: u32,
) -> i32 {
    unsafe { change_dashes(this, |all| update(all, given, count, start)) }
}

unsafe extern "system" fn update_plain_dashes(
    this: u64,
    given: *const f32,
    count: u32,
    start: u32,
) -> i32 {
    unsafe {
        let Some(given) = list(given, count) else {
            return E_INVALIDARG;
        };
        let given: Vec<Length> = given.into_iter().map(Length::new).collect();
        change_dashes(this, |all| update(all, given.as_ptr(), count, start))
    }
}

unsafe extern "system" fn dashes(this: u64, target: *mut Length, count: u32, start: u32) -> i32 {
    unsafe { look_dashes(this, |all| copy(all, target, count, start)) }
}

unsafe extern "system" fn plain_dashes(this: u64, target: *mut f32, count: u32, start: u32) -> i32 {
    unsafe {
        look_dashes(this, |all| {
            let all: Vec<f32> = all.iter().map(|length| length.of(1.0)).collect();
            copy(&all, target, count, start)
        })
    }
}

unsafe extern "system" fn dash_count(this: u64) -> u32 {
    unsafe { look_dashes(this, |all| all.len() as u32) }
}

pub unsafe extern "system" fn new_points(
    document: u64,
    given: *const Point,
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(all) = list(given, count) else {
            return E_INVALIDARG;
        };
        *target = new(document_factory(document), Value::Points(all), None);
    }
    S_OK
}

unsafe fn change_points(this: u64, action: impl FnOnce(&mut Vec<Point>) -> Option<()>) -> i32 {
    unsafe {
        change(this, |value| match value {
            Value::Points(all) => action(all),
            _ => None,
        })
    }
}

unsafe fn look_points<T>(this: u64, action: impl FnOnce(&[Point]) -> T) -> T {
    unsafe {
        look(this, |value| match value {
            Value::Points(all) => action(all),
            _ => action(&[]),
        })
    }
}

unsafe extern "system" fn remove_points(this: u64, count: u32) -> i32 {
    unsafe { change_points(this, |all| shorten(all, count)) }
}

unsafe extern "system" fn update_points(
    this: u64,
    given: *const Point,
    count: u32,
    start: u32,
) -> i32 {
    unsafe { change_points(this, |all| update(all, given, count, start)) }
}

unsafe extern "system" fn points(this: u64, target: *mut Point, count: u32, start: u32) -> i32 {
    unsafe { look_points(this, |all| copy(all, target, count, start)) }
}

unsafe extern "system" fn point_count(this: u64) -> u32 {
    unsafe { look_points(this, |all| all.len() as u32) }
}

// --- Paths ---

pub unsafe extern "system" fn new_path(
    document: u64,
    given: *const f32,
    count: u32,
    commands: *const u32,
    command_count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let (Some(numbers), Some(commands)) = (list(given, count), list(commands, command_count))
        else {
            return E_INVALIDARG;
        };
        let path = PathData { commands, numbers };
        *target = new(document_factory(document), Value::Path(path), None);
    }
    S_OK
}

unsafe fn change_path(this: u64, action: impl FnOnce(&mut PathData) -> Option<()>) -> i32 {
    unsafe {
        change(this, |value| match value {
            Value::Path(path) => action(path),
            _ => None,
        })
    }
}

unsafe fn look_path<T>(this: u64, action: impl FnOnce(&PathData) -> T) -> T {
    unsafe {
        look(this, |value| match value {
            Value::Path(path) => action(path),
            _ => action(&PathData::default()),
        })
    }
}

unsafe extern "system" fn remove_numbers(this: u64, count: u32) -> i32 {
    unsafe { change_path(this, |path| shorten(&mut path.numbers, count)) }
}

unsafe extern "system" fn update_numbers(
    this: u64,
    given: *const f32,
    count: u32,
    start: u32,
) -> i32 {
    unsafe { change_path(this, |path| update(&mut path.numbers, given, count, start)) }
}

unsafe extern "system" fn numbers(this: u64, target: *mut f32, count: u32, start: u32) -> i32 {
    unsafe { look_path(this, |path| copy(&path.numbers, target, count, start)) }
}

unsafe extern "system" fn number_count(this: u64) -> u32 {
    unsafe { look_path(this, |path| path.numbers.len() as u32) }
}

unsafe extern "system" fn remove_commands(this: u64, count: u32) -> i32 {
    unsafe { change_path(this, |path| shorten(&mut path.commands, count)) }
}

unsafe extern "system" fn update_commands(
    this: u64,
    given: *const u32,
    count: u32,
    start: u32,
) -> i32 {
    unsafe { change_path(this, |path| update(&mut path.commands, given, count, start)) }
}

unsafe extern "system" fn commands(this: u64, target: *mut u32, count: u32, start: u32) -> i32 {
    unsafe { look_path(this, |path| copy(&path.commands, target, count, start)) }
}

unsafe extern "system" fn command_count(this: u64) -> u32 {
    unsafe { look_path(this, |path| path.commands.len() as u32) }
}

/// The figure, as an `ID2D1PathGeometry1`.
unsafe extern "system" fn create_geometry(this: u64, winding: u32, target: *mut u64) -> i32 {
    unsafe {
        let shape = look_path(this, |path| path.shape(winding != 0));
        let made = geometry::from_shape(&Attribute::at(this).data.factory, shape);
        hand_over(made, id_bytes(crate::types::PATH_1).as_ptr(), target)
    }
}
