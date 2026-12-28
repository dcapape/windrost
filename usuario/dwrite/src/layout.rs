//! A text laid out in its box (`IDWriteTextLayout3`): what the program changes in it, and what it
//! measures. Arranging it is up to `shape` and `place`; painting it, to `draw`.

use crate::format::{self, FormatData};
use crate::object::{Object, Table, query};
use crate::place::{self, Axes, Placed};
use crate::shape::{self, DELIMITER, Look, Whole};
use crate::{
    E_INVALIDARG, NO_FONT, NO_ROOM, Reference, S_OK, SAME_AXIS, draw, hit, not_done, text,
};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;

const LAYOUTS: [u128; 4] = [
    0x53737037_6D14_410B_9BFE_0B182BB70961,
    0x9064D822_80A7_465C_A986_DF65F78B8FEB,
    0x1093C18F_8D5E_43F0_B064_0917311B525E,
    0x07DDCD52_020E_4DE8_AC33_6C953D83F92D,
];

/// `DWRITE_TEXT_RANGE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Range {
    start: u32,
    length: u32,
}

/// It starts with its format, to share the functions of `format`.
#[repr(C)]
pub struct LayoutData {
    pub format: Lock<FormatData>,
    pub text: Vec<u16>,
    /// Where each look starts, and how many times they have changed. The first one, at zero; the
    /// last one goes beyond the text.
    looks: Lock<(Vec<(u32, Look)>, u32)>,
    /// Available width and height.
    room: Lock<[f32; 2]>,
    /// If glyphs advance whole pixels, as in GDI, how many there are per unit.
    density: Whole,
    /// `DWRITE_MEASURING_MODE`.
    pub measuring: u32,
    /// The last thing laid out, with the changes there were at that moment.
    placed: Lock<Option<(Stamp, Arc<Laid>)>>,
}

type Stamp = (u32, u32, [f32; 2]);

/// A text already laid out, with what is needed to paint it.
pub struct Laid {
    pub placed: Placed,
    pub looks: Vec<(u32, Look)>,
    pub sign: Reference,
}

pub type Layout = Object<LayoutData>;

static TABLE: Table<84> = {
    let own = [
        set_room::<0> as *const (),
        set_room::<1> as *const (),
        set_collection as *const (),
        set_family as *const (),
        set_weight as *const (),
        set_style as *const (),
        set_stretch as *const (),
        set_size as *const (),
        set_underline as *const (),
        set_strike as *const (),
        set_effect as *const (),
        set_object as *const (),
        set_typography as *const (),
        set_locale as *const (),
        room::<0> as *const (),
        room::<1> as *const (),
        collection as *const (),
        family_length as *const (),
        family as *const (),
        weight as *const (),
        style as *const (),
        stretch as *const (),
        size as *const (),
        underline as *const (),
        strike as *const (),
        effect as *const (),
        object as *const (),
        typography as *const (),
        locale_length as *const (),
        locale as *const (),
        draw::draw as *const (),
        line_metrics::<false> as *const (),
        metrics::<false> as *const (),
        overhang as *const (),
        cluster_metrics as *const (),
        least as *const (),
        hit::point as *const (),
        hit::position as *const (),
        hit::range as *const (),
        // IDWriteTextLayout1
        set_kerning as *const (),
        kerning as *const (),
        set_spacing as *const (),
        spacing as *const (),
        // IDWriteTextLayout2
        metrics::<true> as *const (),
        format::MORE[0],
        format::MORE[1],
        format::MORE[2],
        format::MORE[3],
        format::MORE[4],
        format::MORE[5],
        format::MORE[6],
        format::MORE[7],
        // IDWriteTextLayout3
        invalidate as *const (),
        format::SPACING[0],
        format::SPACING[1],
        line_metrics::<true> as *const (),
    ];
    let mut table = [not_done as *const (); 84];
    table[0] = query_layout as *const ();
    table[1] = Layout::add_reference as *const ();
    table[2] = Layout::release as *const ();
    let mut at = 0;
    while at < format::COMMON.len() {
        table[3 + at] = format::COMMON[at];
        at += 1;
    }
    let mut at = 0;
    while at < own.len() {
        table[3 + format::COMMON.len() + at] = own[at];
        at += 1;
    }
    Table(table)
};

pub unsafe fn create(
    text: Vec<u16>,
    format: u64,
    room: [f32; 2],
    density: Whole,
    measuring: u32,
) -> u64 {
    let format = unsafe { format::data(format) }.lock().clone();
    let look = Look::new(format.style.clone(), format.locale.clone());
    let data = LayoutData {
        format: Lock::new(format),
        text,
        looks: Lock::new((alloc::vec![(0, look)], 0)),
        room: Lock::new(room),
        density,
        measuring,
        placed: Lock::new(None),
    };
    Layout::create(&TABLE, data)
}

unsafe extern "system" fn query_layout(this: u64, id: *const u8, target: *mut u64) -> i32 {
    let [first, second, third, fourth] = LAYOUTS;
    let own = [
        format::FORMAT,
        format::FORMAT_1,
        first,
        second,
        third,
        fourth,
    ];
    unsafe { query(this, id, target, &own) }
}

pub unsafe fn data<'a>(this: u64) -> &'a LayoutData {
    unsafe { &Layout::at(this).data }
}

impl LayoutData {
    /// The text laid out with what it has been told so far.
    ///
    /// While laying out no lock is left held: objects of the program are asked, and they can call
    /// this one again.
    pub unsafe fn placed(&self) -> Result<Arc<Laid>, i32> {
        let format = self.format.lock().clone();
        let (looks, changes) = self.looks.lock().clone();
        let room = *self.room.lock();
        let stamp = (format.changes, changes, room);
        if let Some((known, laid)) = &*self.placed.lock()
            && *known == stamp
        {
            return Ok(laid.clone());
        }
        let paragraph = &format.paragraph;
        let axes = Axes::of(paragraph).ok_or(SAME_AXIS)?;
        // From right to left, or from bottom to top.
        let base = paragraph.reading as u8 % 2;
        let (fallback, density) = (*format.fallback, self.density);
        let shaped =
            unsafe { shape::text(&self.text, &looks, fallback, base, density, axes.stacked) };
        let mut shaped = shaped.ok_or(NO_FONT)?;
        let delimiter = paragraph.trimming[1];
        for cluster in &mut shaped.clusters {
            let units = &self.text[cluster.start..cluster.start + cluster.length];
            let c = char::decode_utf16(units.iter().copied()).next();
            if delimiter != 0 && c.is_some_and(|c| c.is_ok_and(|c| c as u32 == delimiter)) {
                cluster.flags |= DELIMITER;
            }
        }
        // An empty line measures the same as the glyphs that would be written on it.
        let end = self.text.len();
        let last = looks.partition_point(|(start, _)| *start as usize <= end) - 1;
        let style = &looks[last].1.style;
        let font = unsafe { shape::chosen(style) }.ok_or(NO_FONT)?;
        let empty = shape::reach(font, style.size, self.density);
        let empty = shape::middle(empty, axes.is_vertical());
        let placed = unsafe { place::place(shaped, paragraph, axes, room, base, empty, end) };
        let laid = Arc::new(Laid {
            placed,
            looks,
            sign: paragraph.sign.clone(),
        });
        // The previous one is released once without the lock.
        let _old = self.placed.lock().replace((stamp, laid.clone()));
        Ok(laid)
    }
}

// --- Changes to a piece ---

/// Changes the look of that piece, splitting the ones it touches.
unsafe fn change(this: u64, Range { start, length }: Range, change: impl Fn(&mut Look)) -> i32 {
    let end = start.saturating_add(length);
    let mut old = Vec::new();
    {
        let mut looks = unsafe { data(this) }.looks.lock();
        let (looks, changes) = &mut *looks;
        *changes = changes.wrapping_add(1);
        for at in [start, end] {
            let next = looks.partition_point(|(start, _)| *start <= at);
            let (before, look) = &looks[next - 1];
            if *before < at && start < end {
                let look = look.clone();
                looks.insert(next, (at, look));
            }
        }
        let inside = looks.iter_mut().filter(|(at, _)| (start..end).contains(at));
        for (_, look) in inside {
            old.push(look.clone());
            change(look);
        }
        looks.dedup_by(|(_, next), (_, before)| next == before);
    }
    // What it had set is released here, without the lock.
    drop(old);
    S_OK
}

/// The look of a character, and how far it reaches if asked.
unsafe fn look(this: u64, at: u32, range: *mut Range) -> Look {
    let looks = unsafe { data(this) }.looks.lock();
    let next = looks.0.partition_point(|(start, _)| *start <= at);
    let (start, look) = &looks.0[next - 1];
    if !range.is_null() {
        let end = looks.0.get(next).map_or(u32::MAX, |(start, _)| *start);
        unsafe {
            range.write(Range {
                start: *start,
                length: end - start,
            })
        };
    }
    look.clone()
}

unsafe extern "system" fn set_collection(this: u64, collection: u64, range: Range) -> i32 {
    unsafe {
        let collection = Reference::new(collection);
        change(this, range, |look| {
            look.style.collection = collection.clone()
        })
    }
}

unsafe extern "system" fn set_family(this: u64, name: *const u16, range: Range) -> i32 {
    if name.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let name = text::read(name);
        change(this, range, |look| look.style.family = name.clone())
    }
}

unsafe extern "system" fn set_weight(this: u64, weight: u32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.style.weight = weight) }
}

unsafe extern "system" fn set_style(this: u64, value: u32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.style.style = value) }
}

unsafe extern "system" fn set_stretch(this: u64, stretch: u32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.style.stretch = stretch) }
}

unsafe extern "system" fn set_size(this: u64, size: f32, range: Range) -> i32 {
    if size <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe { change(this, range, |look| look.style.size = size) }
}

unsafe extern "system" fn set_underline(this: u64, is_on: i32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.is_underlined = is_on != 0) }
}

unsafe extern "system" fn set_strike(this: u64, is_on: i32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.is_struck = is_on != 0) }
}

unsafe extern "system" fn set_effect(this: u64, effect: u64, range: Range) -> i32 {
    unsafe {
        let effect = Reference::new(effect);
        change(this, range, |look| look.effect = effect.clone())
    }
}

unsafe extern "system" fn set_object(this: u64, object: u64, range: Range) -> i32 {
    unsafe {
        let object = Reference::new(object);
        change(this, range, |look| look.object = object.clone())
    }
}

unsafe extern "system" fn set_typography(this: u64, typography: u64, range: Range) -> i32 {
    unsafe {
        let typography = Reference::new(typography);
        change(this, range, |look| {
            look.style.typography = typography.clone()
        })
    }
}

unsafe extern "system" fn set_locale(this: u64, name: *const u16, range: Range) -> i32 {
    if name.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let name = text::read(name).to_ascii_lowercase();
        change(this, range, |look| look.locale = name.clone())
    }
}

unsafe extern "system" fn set_kerning(this: u64, is_on: i32, range: Range) -> i32 {
    unsafe { change(this, range, |look| look.is_kerned = is_on != 0) }
}

unsafe extern "system" fn set_spacing(
    this: u64,
    leading: f32,
    trailing: f32,
    least: f32,
    range: Range,
) -> i32 {
    if least < 0.0 {
        return E_INVALIDARG;
    }
    unsafe {
        change(this, range, |look| {
            look.spacing = [leading, trailing, least]
        })
    }
}

unsafe extern "system" fn set_room<const WHICH: usize>(this: u64, room: f32) -> i32 {
    if room.is_nan() || room < 0.0 {
        return E_INVALIDARG;
    }
    unsafe { data(this) }.room.lock()[WHICH] = room;
    S_OK
}

/// One of the inline objects has changed size.
unsafe extern "system" fn invalidate(this: u64) -> i32 {
    let _old = unsafe { data(this) }.placed.lock().take();
    S_OK
}

// --- What each piece has ---

unsafe extern "system" fn room<const WHICH: usize>(this: u64) -> f32 {
    unsafe { data(this) }.room.lock()[WHICH]
}

/// The ones that give a value of a character's look.
macro_rules! getters {
    ($($name:ident: $kind:ty = |$look:ident| $value:expr;)*) => {$(
        unsafe extern "system" fn $name(
            this: u64,
            at: u32,
            target: *mut $kind,
            range: *mut Range,
        ) -> i32 {
            unsafe {
                let $look = look(this, at, range);
                *target = $value;
            }
            S_OK
        }
    )*};
}

getters! {
    weight: u32 = |look| look.style.weight;
    style: u32 = |look| look.style.style;
    stretch: u32 = |look| look.style.stretch;
    size: f32 = |look| look.style.size;
    underline: i32 = |look| look.is_underlined as i32;
    strike: i32 = |look| look.is_struck as i32;
    kerning: i32 = |look| look.is_kerned as i32;
    family_length: u32 = |look| text::length(&look.style.family);
    locale_length: u32 = |look| text::length(&look.locale);
}

/// And the ones that give an object, with a reference for the caller.
macro_rules! objects {
    ($($name:ident = |$look:ident| $value:expr;)*) => {$(
        unsafe extern "system" fn $name(
            this: u64,
            at: u32,
            target: *mut u64,
            range: *mut Range,
        ) -> i32 {
            unsafe {
                let $look = look(this, at, range);
                $value.give(target);
            }
            S_OK
        }
    )*};
}

objects! {
    collection = |look| look.style.collection;
    effect = |look| look.effect;
    object = |look| look.object;
    typography = |look| look.style.typography;
}

unsafe fn name(
    this: u64,
    at: u32,
    target: *mut u16,
    size: u32,
    range: *mut Range,
    which: fn(&Look) -> &String,
) -> i32 {
    unsafe { text::give(which(&look(this, at, range)), target, size) }
}

unsafe extern "system" fn family(
    this: u64,
    at: u32,
    target: *mut u16,
    size: u32,
    range: *mut Range,
) -> i32 {
    unsafe { name(this, at, target, size, range, |look| &look.style.family) }
}

unsafe extern "system" fn locale(
    this: u64,
    at: u32,
    target: *mut u16,
    size: u32,
    range: *mut Range,
) -> i32 {
    unsafe { name(this, at, target, size, range, |look| &look.locale) }
}

unsafe extern "system" fn spacing(
    this: u64,
    at: u32,
    leading: *mut f32,
    trailing: *mut f32,
    least: *mut f32,
    range: *mut Range,
) -> i32 {
    unsafe { [*leading, *trailing, *least] = look(this, at, range).spacing };
    S_OK
}

// --- Medidas ---

/// `DWRITE_LINE_METRICS`.
#[repr(C)]
struct LineMetrics {
    length: u32,
    trailing: u32,
    newline: u32,
    height: f32,
    baseline: f32,
    is_trimmed: i32,
}

/// The usual ones or, with `MORE`, `DWRITE_LINE_METRICS1`, which adds how far the line is spaced
/// above and below: here, nothing.
unsafe extern "system" fn line_metrics<const MORE: bool>(
    this: u64,
    target: *mut u8,
    room: u32,
    count: *mut u32,
) -> i32 {
    unsafe {
        let laid = match data(this).placed() {
            Ok(laid) => laid,
            Err(status) => {
                *count = 0;
                return status;
            }
        };
        let lines = &laid.placed.lines;
        *count = lines.len() as u32;
        if lines.len() > room as usize {
            return NO_ROOM;
        }
        let size = size_of::<LineMetrics>() + if MORE { size_of::<[f32; 2]>() } else { 0 };
        for (at, line) in lines.iter().enumerate() {
            let target = target.add(at * size);
            target.cast::<LineMetrics>().write(LineMetrics {
                length: line.length as u32,
                trailing: line.trailing as u32,
                newline: line.newline as u32,
                height: line.height,
                baseline: line.baseline,
                is_trimmed: line.is_trimmed as i32,
            });
            if MORE {
                let spaces = target.add(size_of::<LineMetrics>()).cast::<[f32; 2]>();
                spaces.write([0.0; 2]);
            }
        }
    }
    S_OK
}

/// `DWRITE_TEXT_METRICS`.
#[repr(C)]
struct TextMetrics {
    left: f32,
    top: f32,
    width: f32,
    whole: f32,
    height: f32,
    room: [f32; 2],
    levels: u32,
    lines: u32,
}

/// With `MORE`, `DWRITE_TEXT_METRICS1`, which adds the height with the trailing spaces.
unsafe extern "system" fn metrics<const MORE: bool>(this: u64, target: *mut TextMetrics) -> i32 {
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => {
                target.write_bytes(0, 1);
                if MORE {
                    target.add(1).cast::<f32>().write(0.0);
                }
                return status;
            }
        };
        let [left, top, width, whole, height] = laid.placed.area;
        // In columns, trailing spaces lengthen downwards.
        let ([left, top, width, whole, height], tall) = match laid.placed.axes.is_vertical() {
            true => ([top, left, height, height, width], whole),
            false => (laid.placed.area, height),
        };
        target.write(TextMetrics {
            left,
            top,
            width,
            whole,
            height,
            room: *data.room.lock(),
            levels: laid.placed.levels as u32,
            lines: laid.placed.lines.len() as u32,
        });
        if MORE {
            target.add(1).cast::<f32>().write(tall);
        }
    }
    S_OK
}

/// `DWRITE_OVERHANG_METRICS`: how far the ink goes outside each side of the box.
unsafe extern "system" fn overhang(this: u64, target: *mut [f32; 4]) -> i32 {
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => {
                target.write([0.0; 4]);
                return status;
            }
        };
        let objects = |look: usize| *laid.looks[look].1.object;
        let [left, top, right, bottom] = laid.placed.ink(&objects, *laid.sign, data.density);
        let [width, height] = *data.room.lock();
        target.write([-left, -top, right - width, bottom - height]);
    }
    S_OK
}

/// `DWRITE_CLUSTER_METRICS`.
#[repr(C)]
struct ClusterMetrics {
    width: f32,
    length: u16,
    flags: u16,
}

unsafe extern "system" fn cluster_metrics(
    this: u64,
    target: *mut ClusterMetrics,
    room: u32,
    count: *mut u32,
) -> i32 {
    unsafe {
        let laid = match data(this).placed() {
            Ok(laid) => laid,
            Err(status) => {
                *count = 0;
                return status;
            }
        };
        let placed = &laid.placed;
        *count = placed.clusters.len() as u32;
        if placed.clusters.len() > room as usize {
            return NO_ROOM;
        }
        for (at, (width, length, flags)) in placed.told().enumerate() {
            target.add(at).write(ClusterMetrics {
                width,
                length,
                flags,
            });
        }
    }
    S_OK
}

unsafe extern "system" fn least(this: u64, target: *mut f32) -> i32 {
    unsafe {
        let laid = match data(this).placed() {
            Ok(laid) => laid,
            Err(status) => {
                *target = 0.0;
                return status;
            }
        };
        *target = laid.placed.least();
    }
    S_OK
}
