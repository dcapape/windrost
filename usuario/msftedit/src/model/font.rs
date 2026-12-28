//! `ITextFont`: the character formatting of a range. A copy (`GetDuplicate`) does not belong
//! anywhere, and may leave things unspecified.

mod second;

pub use second::{normal, set_normal};

use super::dispatch::{self, INTERFACE as DISPATCH};
use super::*;
use crate::format::{Asked, Face, Letter, effect, extra, face, mask};
use crate::object::*;

const FONT: u128 = text_interface(3);
const FONT_2: u128 = second_interface(3);

/// A format that does not belong anywhere. The name goes separately because font numbers are
/// specific to each control.
#[derive(Clone, Copy)]
struct Own {
    asked: Asked,
    name: Face,
}

struct Font {
    model: Rc<Model>,
    /// Where it is from, if it is not a copy.
    span: Option<Span>,
    own: Cell<Option<Own>>,
}

type Held = Object<Font>;

pub fn create(span: Span) -> u64 {
    let font = Font {
        model: span.model.clone(),
        span: Some(span),
        own: Cell::new(None),
    };
    Held::create(&TABLE, font)
}

fn font<'a>(this: u64) -> &'a Font {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(this) }.data
}

/// That of another object, if it is one of those from here.
unsafe fn other<'a>(object: u64) -> Option<&'a Font> {
    if object == 0 {
        return None;
    }
    let function = unsafe { method::<u64>(object, 0) };
    (function == query_interface as *const () as u64).then(|| font(object))
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DISPATCH, FONT, FONT_2]) }
}

/// What all the characters of a range have the same.
fn common(rich: &Rich, span: &Span) -> Asked {
    let (from, to) = span.get(rich);
    let mut letters = rich.document.letters(from, to).map(|run| run.2);
    let first = match from < to {
        true => letters.next(),
        false => None,
    };
    let letter = first.unwrap_or_else(|| span.letter(rich));
    let mut same = u32::MAX;
    if first.is_some() {
        letters.for_each(|other| same &= !letter.difference(&other));
    }
    Asked { mask: same, letter }
}

impl Font {
    fn read(&self) -> Result<Own, i32> {
        if let Some(own) = self.own.get() {
            return Ok(own);
        }
        let mut read = None;
        let result = self.model.with(|rich| {
            if let Some(span) = &self.span {
                let asked = common(rich, span);
                let name = *rich.faces.name(asked.letter.face);
                read = Some(Own { asked, name });
            }
            S_OK
        });
        read.ok_or(result)
    }

    /// Changes something in all the characters. The mask says what.
    fn write(&self, given: u32, change: impl Fn(&mut Letter)) -> i32 {
        if let Some(mut own) = self.own.get() {
            change(&mut own.asked.letter);
            own.asked.mask |= given;
            self.own.set(Some(own));
            return S_OK;
        }
        match &self.span {
            Some(span) => put(span, |_| change),
            None => S_OK,
        }
    }
}

/// Changes the characters of a range or, if it is empty, those written in it.
fn put<F: Fn(&mut Letter)>(span: &Span, make: impl FnOnce(&mut Rich) -> F) -> i32 {
    span.change(|rich, (from, to)| {
        if rich.is_plain {
            return S_FALSE;
        }
        let change = make(rich);
        if from < to {
            rich.format_letters(from, to, change);
            return S_OK;
        }
        let mut letter = span.letter(rich);
        change(&mut letter);
        match &span.place {
            Some(place) => place.letter.set(Some(letter)),
            None => {
                rich.typing = Some(letter);
                rich.todo.view = true;
            }
        }
        S_OK
    })
}

/// Applies to a range what another format says.
pub unsafe fn apply(span: &Span, source: u64) -> i32 {
    let Some(source) = (unsafe { other(source) }) else {
        return E_INVALIDARG;
    };
    let mut own = match source.read() {
        Ok(own) => own,
        Err(error) => return error,
    };
    if !own.asked.letter.has(effect::UNDERLINE) {
        own.asked.letter.underline = 0;
    }
    put(span, |rich| {
        own.asked.letter.face = rich.faces.number(&own.name);
        move |letter: &mut Letter| own.asked.apply(letter)
    })
}

unsafe extern "system" fn duplicate(this: u64, target: *mut u64) -> i32 {
    let font = font(this);
    match font.read() {
        Ok(own) => {
            let new = Font {
                model: font.model.clone(),
                span: None,
                own: Cell::new(Some(own)),
            };
            unsafe { *target = Held::create(&TABLE, new) };
            S_OK
        }
        Err(error) => error,
    }
}

unsafe extern "system" fn set_duplicate(this: u64, source: u64) -> i32 {
    let font = font(this);
    if let Some(span) = &font.span {
        return unsafe { apply(span, source) };
    }
    match unsafe { other(source) }.map(Font::read) {
        Some(Ok(own)) => {
            font.own.set(Some(own));
            S_OK
        }
        Some(Err(error)) => error,
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn can_change(this: u64, target: *mut i32) -> i32 {
    let font = font(this);
    let mut can = true;
    if font.span.is_some() {
        let result = font.model.with(|rich| {
            can = !rich.is_read_only();
            S_OK
        });
        if result != S_OK {
            return result;
        }
    }
    unsafe { *target = as_bool(can) };
    done(can)
}

unsafe extern "system" fn is_equal(this: u64, object: u64, target: *mut i32) -> i32 {
    let own = font(this).read();
    let others = unsafe { other(object) }.map(Font::read);
    let is = match (own, others) {
        (Ok(one), Some(Ok(two))) => {
            // What only changes in the number is already said by the name.
            let mut letter = two.asked.letter;
            letter.face = one.asked.letter.face;
            let different = one.asked.letter.difference(&letter);
            one.asked.mask == two.asked.mask
                && different & one.asked.mask == 0
                && one.name == two.name
        }
        (Err(error), _) | (_, Some(Err(error))) => return error,
        _ => false,
    };
    if !target.is_null() {
        unsafe { *target = as_bool(is) };
    }
    done(is)
}

extern "system" fn reset(this: u64, value: i32) -> i32 {
    /// How changes are applied, and in what they are measured. It does not matter here: always
    /// right away, and in points.
    const WAYS: [i32; 9] = [0, 1, 2, 3, 4, 8, 9, 10, 11];
    let font = font(this);
    match value {
        DEFAULT => {
            if let Some(span) = &font.span {
                return put(span, |rich| {
                    let normal = rich.normal;
                    move |letter: &mut Letter| *letter = normal
                });
            }
            font.model.with(|rich| {
                font.own.set(Some(Own {
                    asked: Asked {
                        mask: u32::MAX,
                        letter: rich.normal,
                    },
                    name: *rich.faces.name(rich.normal.face),
                }));
                S_OK
            })
        }
        UNDEFINED => {
            let Some(mut own) = font.own.get() else {
                return E_INVALIDARG;
            };
            own.asked.mask = 0;
            font.own.set(Some(own));
            S_OK
        }
        _ if WAYS.contains(&value) => S_OK,
        _ => E_INVALIDARG,
    }
}

/// Reads something, if it is the same in all the characters.
unsafe fn take<T>(this: u64, target: *mut T, given: u32, unknown: T, get: fn(&Letter) -> T) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match font(this).read() {
        Ok(own) => {
            let is_known = own.asked.mask & given == given;
            let value = if is_known {
                get(&own.asked.letter)
            } else {
                unknown
            };
            unsafe { *target = value };
            S_OK
        }
        Err(error) => error,
    }
}

/// The ones that are a yes or a no.
unsafe extern "system" fn effect<const BIT: u32>(this: u64, target: *mut i32) -> i32 {
    unsafe {
        take(this, target, BIT, UNDEFINED, |letter| {
            as_bool(letter.has(BIT))
        })
    }
}

extern "system" fn set_effect<const BIT: u32>(this: u64, value: i32) -> i32 {
    let is_on = match value {
        UNDEFINED => return S_OK,
        TRUE => true,
        FALSE => false,
        TOGGLE => match font(this).read() {
            Ok(own) => own.asked.mask & BIT == 0 || !own.asked.letter.has(BIT),
            Err(error) => return error,
        },
        _ => return E_INVALIDARG,
    };
    font(this).write(BIT, |letter| match BIT {
        effect::BOLD => letter.set_weight(if is_on {
            crate::format::BOLD
        } else {
            crate::format::NORMAL
        }),
        _ => {
            if is_on && BIT & effect::RAISED != 0 {
                // It cannot go up and down.
                letter.set(effect::RAISED, false);
            }
            letter.set(BIT, is_on);
        }
    })
}

/// The ones that are a number: what is requested, between which values, and how it is read and set.
trait Number {
    const MASK: u32;
    fn is_valid(value: i32) -> bool;
    fn get(letter: &Letter) -> i32;
    fn set(letter: &mut Letter, value: i32);
}

unsafe extern "system" fn number<N: Number>(this: u64, target: *mut i32) -> i32 {
    unsafe { take(this, target, N::MASK, UNDEFINED, N::get) }
}

extern "system" fn set_number<N: Number>(this: u64, value: i32) -> i32 {
    if !N::is_valid(value) {
        return if value == UNDEFINED {
            S_OK
        } else {
            E_INVALIDARG
        };
    }
    font(this).write(N::MASK, |letter| N::set(letter, value))
}

struct Style;
impl Number for Style {
    const MASK: u32 = mask::STYLE;
    fn is_valid(value: i32) -> bool {
        i16::try_from(value).is_ok()
    }
    fn get(letter: &Letter) -> i32 {
        letter.style as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.style = value as i16;
    }
}

struct Animation;
impl Number for Animation {
    const MASK: u32 = mask::ANIMATION;
    fn is_valid(value: i32) -> bool {
        u8::try_from(value).is_ok()
    }
    fn get(letter: &Letter) -> i32 {
        letter.animation as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.animation = value as u8;
    }
}

fn is_color(value: i32) -> bool {
    value == AUTO_COLOR || value >= 0
}

struct Color;
impl Number for Color {
    const MASK: u32 = mask::COLOR;
    fn is_valid(value: i32) -> bool {
        is_color(value)
    }
    fn get(letter: &Letter) -> i32 {
        match letter.has(effect::AUTO_COLOR) {
            true => AUTO_COLOR,
            false => letter.color as i32,
        }
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.set_color((value != AUTO_COLOR).then_some(value as u32));
    }
}

struct Back;
impl Number for Back {
    const MASK: u32 = mask::BACK;
    fn is_valid(value: i32) -> bool {
        is_color(value)
    }
    fn get(letter: &Letter) -> i32 {
        match letter.has(effect::AUTO_BACK) {
            true => AUTO_COLOR,
            false => letter.back as i32,
        }
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.set_back((value != AUTO_COLOR).then_some(value as u32));
    }
}

struct Language;
impl Number for Language {
    const MASK: u32 = mask::LANGUAGE;
    fn is_valid(value: i32) -> bool {
        value >= 0
    }
    fn get(letter: &Letter) -> i32 {
        letter.language as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.language = value as u32;
    }
}

extern "system" fn set_language(this: u64, value: i32) -> i32 {
    if value == UNDEFINED {
        return E_INVALIDARG;
    }
    set_number::<Language>(this, value)
}

struct Weight;
impl Number for Weight {
    const MASK: u32 = mask::WEIGHT;
    fn is_valid(value: i32) -> bool {
        i16::try_from(value).is_ok_and(|value| value >= 0)
    }
    fn get(letter: &Letter) -> i32 {
        letter.weight as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.set_weight(value as u16);
    }
}

struct Underline;
impl Number for Underline {
    const MASK: u32 = effect::UNDERLINE;
    fn is_valid(value: i32) -> bool {
        value >= TRUE
    }
    fn get(letter: &Letter) -> i32 {
        match letter.has(effect::UNDERLINE) {
            true => letter.underline as i32,
            false => 0,
        }
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.set_underline(if value == TRUE { 1 } else { value as u8 });
        if value == 0 {
            letter.underline = 0;
        }
    }
}

unsafe extern "system" fn underline(this: u64, target: *mut i32) -> i32 {
    match font(this).read() {
        // All underlined, but not in the same way.
        Ok(own)
            if own.asked.letter.has(effect::UNDERLINE)
                && own.asked.mask & mask::UNDERLINE_KIND == 0 =>
        {
            unsafe { *target = UNDEFINED };
            S_OK
        }
        _ => unsafe { number::<Underline>(this, target) },
    }
}

extern "system" fn set_underline(this: u64, value: i32) -> i32 {
    let value = match value {
        TOGGLE => match font(this).read() {
            Ok(own) => !own.asked.letter.has(effect::UNDERLINE) as i32,
            Err(error) => return error,
        },
        _ => value,
    };
    set_number::<Underline>(this, value)
}

/// Measurements, in twentieths of a point.
trait Real {
    const MASK: u32;
    const LEAST: f32 = 0.0;
    /// In points, what fits.
    const MOST: f32 = u16::MAX as f32 / TWIPS;
    fn get(letter: &Letter) -> i32;
    fn set(letter: &mut Letter, value: i32);
}

unsafe extern "system" fn real<N: Real>(this: u64, target: *mut f32) -> i32 {
    unsafe {
        take(this, target, N::MASK, UNDEFINED as f32, |letter| {
            N::get(letter) as f32 / TWIPS
        })
    }
}

extern "system" fn set_real<N: Real>(this: u64, value: f32) -> i32 {
    if value == UNDEFINED as f32 {
        return S_OK;
    }
    if !(N::LEAST..=N::MOST).contains(&value) {
        return E_INVALIDARG;
    }
    let twips = as_twips(value);
    font(this).write(N::MASK, |letter| N::set(letter, twips))
}

struct Kerning;
impl Real for Kerning {
    const MASK: u32 = mask::KERNING;
    fn get(letter: &Letter) -> i32 {
        letter.kerning as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.kerning = value as u16;
    }
}

struct Offset;
impl Real for Offset {
    const MASK: u32 = mask::OFFSET;
    fn get(letter: &Letter) -> i32 {
        letter.offset
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.offset = value;
    }
}

struct Size;
impl Real for Size {
    const MASK: u32 = mask::SIZE;
    const MOST: f32 = 1638.0;
    fn get(letter: &Letter) -> i32 {
        letter.height
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.height = value.max(TWIPS as i32);
    }
}

struct Spacing;
impl Real for Spacing {
    const MASK: u32 = mask::SPACING;
    const LEAST: f32 = -Self::MOST;
    const MOST: f32 = 1638.0;
    fn get(letter: &Letter) -> i32 {
        letter.spacing as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.spacing = value as i16;
    }
}

unsafe extern "system" fn name(this: u64, target: *mut u64) -> i32 {
    match font(this).read() {
        Ok(own) => {
            let end = own.name.iter().position(|&unit| unit == 0);
            unsafe { *target = dispatch::text(&own.name[..end.unwrap_or(own.name.len())]) };
            S_OK
        }
        Err(error) => error,
    }
}

unsafe extern "system" fn set_name(this: u64, text: u64) -> i32 {
    let units = unsafe { dispatch::units(text) };
    let mut new = face("");
    if units.len() >= new.len() {
        return E_INVALIDARG;
    }
    if units.is_empty() {
        return S_OK;
    }
    new[..units.len()].copy_from_slice(&units);
    let font = font(this);
    if let Some(mut own) = font.own.get() {
        own.name = new;
        own.asked.mask |= mask::FACE;
        font.own.set(Some(own));
        return S_OK;
    }
    let Some(span) = &font.span else {
        return S_OK;
    };
    put(span, |rich| {
        let face = rich.faces.number(&new);
        move |letter: &mut Letter| letter.face = face
    })
}

static TABLE: Table<108> = Table([
    query_interface as *const (),
    Held::add_reference as *const (),
    Held::release as *const (),
    dispatch::count as *const (),
    dispatch::information as *const (),
    dispatch::ids::<dispatch::FontNames> as *const (),
    dispatch::invoke::<dispatch::FontNames> as *const (),
    duplicate as *const (),
    set_duplicate as *const (),
    can_change as *const (),
    is_equal as *const (),
    reset as *const (),
    number::<Style> as *const (),
    set_number::<Style> as *const (),
    effect::<{ effect::CAPITALS }> as *const (),
    set_effect::<{ effect::CAPITALS }> as *const (),
    number::<Animation> as *const (),
    set_number::<Animation> as *const (),
    number::<Back> as *const (),
    set_number::<Back> as *const (),
    effect::<{ effect::BOLD }> as *const (),
    set_effect::<{ effect::BOLD }> as *const (),
    effect::<{ effect::EMBOSS }> as *const (),
    set_effect::<{ effect::EMBOSS }> as *const (),
    number::<Color> as *const (),
    set_number::<Color> as *const (),
    effect::<{ effect::HIDDEN }> as *const (),
    set_effect::<{ effect::HIDDEN }> as *const (),
    effect::<{ effect::IMPRINT }> as *const (),
    set_effect::<{ effect::IMPRINT }> as *const (),
    effect::<{ effect::ITALIC }> as *const (),
    set_effect::<{ effect::ITALIC }> as *const (),
    real::<Kerning> as *const (),
    set_real::<Kerning> as *const (),
    number::<Language> as *const (),
    set_language as *const (),
    name as *const (),
    set_name as *const (),
    effect::<{ effect::OUTLINE }> as *const (),
    set_effect::<{ effect::OUTLINE }> as *const (),
    real::<Offset> as *const (),
    set_real::<Offset> as *const (),
    effect::<{ effect::PROTECTED }> as *const (),
    set_effect::<{ effect::PROTECTED }> as *const (),
    effect::<{ effect::SHADOW }> as *const (),
    set_effect::<{ effect::SHADOW }> as *const (),
    real::<Size> as *const (),
    set_real::<Size> as *const (),
    effect::<{ effect::SMALL_CAPITALS }> as *const (),
    set_effect::<{ effect::SMALL_CAPITALS }> as *const (),
    real::<Spacing> as *const (),
    set_real::<Spacing> as *const (),
    effect::<{ effect::STRIKE_OUT }> as *const (),
    set_effect::<{ effect::STRIKE_OUT }> as *const (),
    effect::<{ effect::SUBSCRIPT }> as *const (),
    set_effect::<{ effect::SUBSCRIPT }> as *const (),
    effect::<{ effect::SUPERSCRIPT }> as *const (),
    set_effect::<{ effect::SUPERSCRIPT }> as *const (),
    underline as *const (),
    set_underline as *const (),
    number::<Weight> as *const (),
    set_number::<Weight> as *const (),
    // `ITextFont2`.
    second::count as *const (),
    second::absent as *const (),
    second::absent as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::off as *const (),
    second::ignore as *const (),
    number::<second::Repertoire> as *const (),
    set_number::<second::Repertoire> as *const (),
    second::unsaid as *const (),
    second::ignore_up_to::<2> as *const (),
    number::<second::Cookie> as *const (),
    set_number::<second::Cookie> as *const (),
    second::more::<{ extra::DOUBLE_STRIKE }> as *const (),
    second::set_more::<{ extra::DOUBLE_STRIKE }> as *const (),
    duplicate as *const (),
    set_duplicate as *const (),
    second::link_kind as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::absent as *const (),
    second::absent as *const (),
    second::more::<{ extra::OVERLAPPING }> as *const (),
    second::set_more::<{ extra::OVERLAPPING }> as *const (),
    number::<second::Raise> as *const (),
    set_number::<second::Raise> as *const (),
    second::unsaid as *const (),
    second::ignore_up_to::<600> as *const (),
    second::unsaid_real as *const (),
    second::ignore_real as *const (),
    second::unsaid as *const (),
    second::ignore_up_to::<2> as *const (),
    second::effects as *const (),
    second::more_effects as *const (),
    second::property as *const (),
    second::absent as *const (),
    is_equal as *const (),
    second::set_effects as *const (),
    second::set_more_effects as *const (),
    second::set_property as *const (),
]);
