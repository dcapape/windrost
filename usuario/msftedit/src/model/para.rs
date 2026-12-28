//! `ITextPara`: the formatting of the paragraphs a range touches.

mod second;

pub use second::{normal, set_normal};

use super::dispatch::{self, INTERFACE as DISPATCH};
use super::*;
use crate::format::{AskedParagraph, Paragraph, align, part};
use crate::object::*;

const PARAGRAPH: u128 = text_interface(4);
const PARAGRAPH_2: u128 = second_interface(4);

/// In a tab stop, after its position go how it is aligned and what it is filled with.
const PLACE: i32 = 0xFF_FFFF;
const MOST_TABS: usize = 63;

/// Effects of a paragraph, as in `PARAFORMAT`.
mod effect {
    pub const KEEP: u16 = 0x2;
    pub const KEEP_NEXT: u16 = 0x4;
    pub const PAGE_BREAK: u16 = 0x8;
    pub const NO_NUMBER: u16 = 0x10;
    pub const NO_HYPHEN: u16 = 0x40;
    pub const WIDOWS: u16 = 0x20;
}

/// A format that does not belong anywhere, with what is known about it.
#[derive(Clone)]
struct Own {
    mask: u32,
    format: Paragraph,
}

struct Para {
    model: Rc<Model>,
    span: Option<Span>,
    own: RefCell<Option<Own>>,
}

type Held = Object<Para>;

pub fn create(span: Span) -> u64 {
    let para = Para {
        model: span.model.clone(),
        span: Some(span),
        own: RefCell::new(None),
    };
    Held::create(&TABLE, para)
}

fn para<'a>(this: u64) -> &'a Para {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(this) }.data
}

unsafe fn other<'a>(object: u64) -> Option<&'a Para> {
    if object == 0 {
        return None;
    }
    let function = unsafe { method::<u64>(object, 0) };
    (function == query_interface as *const () as u64).then(|| para(object))
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DISPATCH, PARAGRAPH, PARAGRAPH_2]) }
}

impl Para {
    fn read(&self) -> Result<Own, i32> {
        if let Some(own) = &*self.own.borrow() {
            return Ok(own.clone());
        }
        let mut read = None;
        let result = self.model.with(|rich| {
            if let Some(span) = &self.span {
                let (from, to) = span.get(rich);
                let (first, end) = rich.paragraphs_between(from, to);
                let format = (**rich.document.paragraph(first)).clone();
                let others = (first..end).map(|index| &**rich.document.paragraph(index));
                let mask = others.fold(u32::MAX, |same, other| same & !format.difference(other));
                read = Some(Own { mask, format });
            }
            S_OK
        });
        read.ok_or(result)
    }

    fn write(&self, given: u32, change: impl Fn(&mut Paragraph)) -> i32 {
        if let Some(own) = &mut *self.own.borrow_mut() {
            change(&mut own.format);
            own.mask |= given;
            return S_OK;
        }
        match &self.span {
            Some(span) => put(span, change),
            None => S_OK,
        }
    }
}

fn put(span: &Span, change: impl Fn(&mut Paragraph)) -> i32 {
    span.change(|rich, (from, to)| {
        if rich.is_plain {
            return S_FALSE;
        }
        let (first, end) = rich.paragraphs_between(from, to);
        rich.format_paragraphs_in(first, end, change);
        S_OK
    })
}

pub unsafe fn apply(span: &Span, source: u64) -> i32 {
    let Some(source) = (unsafe { other(source) }) else {
        return E_INVALIDARG;
    };
    match source.read() {
        Ok(own) => {
            let asked = AskedParagraph::new(own.mask & !part::RELATIVE_START, own.format);
            put(span, |format| asked.apply(format))
        }
        Err(error) => error,
    }
}

unsafe extern "system" fn duplicate(this: u64, target: *mut u64) -> i32 {
    let para = para(this);
    match para.read() {
        Ok(own) => {
            let new = Para {
                model: para.model.clone(),
                span: None,
                own: RefCell::new(Some(own)),
            };
            unsafe { *target = Held::create(&TABLE, new) };
            S_OK
        }
        Err(error) => error,
    }
}

unsafe extern "system" fn set_duplicate(this: u64, source: u64) -> i32 {
    let para = para(this);
    if let Some(span) = &para.span {
        return unsafe { apply(span, source) };
    }
    match unsafe { other(source) }.map(Para::read) {
        Some(Ok(own)) => {
            *para.own.borrow_mut() = Some(own);
            S_OK
        }
        Some(Err(error)) => error,
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn can_change(this: u64, target: *mut i32) -> i32 {
    let para = para(this);
    let mut can = true;
    if para.span.is_some() {
        let result = para.model.with(|rich| {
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
    let own = para(this).read();
    let others = unsafe { other(object) }.map(Para::read);
    let is = match (own, others) {
        (Ok(one), Some(Ok(two))) => {
            one.mask == two.mask && one.format.difference(&two.format) & one.mask == 0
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
    const WAYS: [i32; 7] = [0, 1, 2, 3, 4, 10, 11];
    let para = para(this);
    match value {
        DEFAULT if para.span.is_some() => para.write(u32::MAX, |format| {
            *format = Paragraph::default();
        }),
        DEFAULT => {
            *para.own.borrow_mut() = Some(Own {
                mask: u32::MAX,
                format: Paragraph::default(),
            });
            S_OK
        }
        UNDEFINED => match &mut *para.own.borrow_mut() {
            Some(own) => {
                own.mask = 0;
                S_OK
            }
            None => E_INVALIDARG,
        },
        _ if WAYS.contains(&value) => S_OK,
        _ => E_INVALIDARG,
    }
}

unsafe fn take<T>(
    this: u64,
    target: *mut T,
    given: u32,
    unknown: T,
    get: fn(&Paragraph) -> T,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match para(this).read() {
        Ok(own) => {
            let is_known = own.mask & given == given;
            let value = if is_known { get(&own.format) } else { unknown };
            unsafe { *target = value };
            S_OK
        }
        Err(error) => error,
    }
}

/// The ones that are a yes or a no. In the mask they go in the high half. `OFF` is that the effect
/// means no.
unsafe extern "system" fn effect<const BIT: u16, const OFF: bool>(
    this: u64,
    target: *mut i32,
) -> i32 {
    unsafe {
        take(this, target, (BIT as u32) << 16, UNDEFINED, |format| {
            as_bool((format.effects & BIT != 0) != OFF)
        })
    }
}

extern "system" fn set_effect<const BIT: u16, const OFF: bool>(this: u64, value: i32) -> i32 {
    let given = (BIT as u32) << 16;
    let is_on = match value {
        UNDEFINED => return S_OK,
        TRUE => true,
        FALSE => false,
        TOGGLE => match para(this).read() {
            Ok(own) => own.mask & given == 0 || (own.format.effects & BIT != 0) == OFF,
            Err(error) => return error,
        },
        _ => return E_INVALIDARG,
    };
    para(this).write(given, |format| match is_on != OFF {
        true => format.effects |= BIT,
        false => format.effects &= !BIT,
    })
}

/// The ones that are a number.
trait Number {
    const MASK: u32;
    fn is_valid(value: i32) -> bool;
    fn get(format: &Paragraph) -> i32;
    fn set(format: &mut Paragraph, value: i32);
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
    para(this).write(N::MASK, |format| N::set(format, value))
}

struct Style;
impl Number for Style {
    const MASK: u32 = part::STYLE;
    fn is_valid(value: i32) -> bool {
        i16::try_from(value).is_ok()
    }
    fn get(format: &Paragraph) -> i32 {
        format.style as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.style = value as i16;
    }
}

struct Alignment;
impl Alignment {
    /// In the messages, the order is different.
    const KINDS: [u16; 6] = [
        align::LEFT,
        align::CENTER,
        align::RIGHT,
        align::JUSTIFY,
        align::JUSTIFY + 1,
        align::JUSTIFY + 2,
    ];
}
impl Number for Alignment {
    const MASK: u32 = part::ALIGNMENT;
    fn is_valid(value: i32) -> bool {
        value == DEFAULT || (0..Self::KINDS.len() as i32).contains(&value)
    }
    fn get(format: &Paragraph) -> i32 {
        let kinds = Self::KINDS.iter();
        kinds.take_while(|&&kind| kind != format.alignment).count() as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.alignment = Self::KINDS[value.max(0) as usize];
    }
}

/// How the number of a list is aligned, in the low part of its style.
struct ListAlignment;
impl Number for ListAlignment {
    const MASK: u32 = part::NUMBER_STYLE;
    fn is_valid(value: i32) -> bool {
        (0..3).contains(&value)
    }
    fn get(format: &Paragraph) -> i32 {
        (format.number_style & 3) as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.number_style = format.number_style & !3 | value as u16;
    }
}

struct Level;
impl Level {
    const PLACE: u16 = 4;
    const MOST: u16 = 0xF << Self::PLACE;
}
impl Number for Level {
    const MASK: u32 = part::NUMBER_STYLE;
    fn is_valid(value: i32) -> bool {
        (0..=9).contains(&value)
    }
    fn get(format: &Paragraph) -> i32 {
        ((format.number_style & Self::MOST) >> Self::PLACE) as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        const DEEPEST: i32 = 8;
        if value <= DEEPEST {
            format.number_style = format.number_style & !Self::MOST | (value as u16) << Self::PLACE;
        }
    }
}

struct ListStart;
impl Number for ListStart {
    const MASK: u32 = part::NUMBER_START;
    fn is_valid(value: i32) -> bool {
        i16::try_from(value).is_ok_and(|value| value >= 0)
    }
    fn get(format: &Paragraph) -> i32 {
        format.number_start as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.number_start = value as u16;
    }
}

/// What it has in front: the type, and in the high half, with which signs.
struct ListKind;
impl ListKind {
    const SIGNS: u16 = 0xF00;
}
impl Number for ListKind {
    const MASK: u32 = part::NUMBERING | part::NUMBER_STYLE;
    fn is_valid(value: i32) -> bool {
        value >= 0
    }
    fn get(format: &Paragraph) -> i32 {
        format.numbering as i32 | ((format.number_style & Self::SIGNS) as i32) << 8
    }
    fn set(format: &mut Paragraph, value: i32) {
        if format.numbering > 1 && format.number_start == 0 {
            format.number_start = 1;
        }
        format.numbering = value as u16;
        format.number_style =
            format.number_style & !Self::SIGNS | (value >> 8) as u16 & Self::SIGNS;
    }
}

// The measurements.

unsafe extern "system" fn first_line(this: u64, target: *mut f32) -> i32 {
    unsafe {
        take(this, target, part::OFFSET, UNDEFINED as f32, |format| {
            -(format.offset as f32) / TWIPS
        })
    }
}

unsafe extern "system" fn left(this: u64, target: *mut f32) -> i32 {
    const BOTH: u32 = part::START | part::OFFSET;
    unsafe {
        take(this, target, BOTH, UNDEFINED as f32, |format| {
            (format.start + format.offset) as f32 / TWIPS
        })
    }
}

extern "system" fn set_indents(this: u64, first: f32, left: f32, right: f32) -> i32 {
    const ALL: u32 = part::START | part::OFFSET | part::RIGHT;
    let (first, left, right) = (as_twips(first), as_twips(left), as_twips(right));
    para(this).write(ALL, |format| {
        format.start = left + first;
        format.offset = -first;
        format.right = right;
    })
}

unsafe extern "system" fn line_spacing(this: u64, target: *mut f32) -> i32 {
    unsafe {
        take(this, target, part::LINE, UNDEFINED as f32, |format| {
            format.line as f32 / TWIPS
        })
    }
}

unsafe extern "system" fn line_rule(this: u64, target: *mut i32) -> i32 {
    unsafe {
        take(this, target, part::LINE, UNDEFINED, |format| {
            format.rule as i32
        })
    }
}

extern "system" fn set_line_spacing(this: u64, rule: i32, size: f32) -> i32 {
    const LAST: i32 = 5;
    if !(0..=LAST).contains(&rule) || size < 0.0 {
        return E_INVALIDARG;
    }
    let size = as_twips(size);
    para(this).write(part::LINE, |format| {
        (format.rule, format.line) = (rule as u8, size);
    })
}

trait Real {
    const MASK: u32;
    const LEAST: f32 = 0.0;
    const MOST: f32 = i32::MAX as f32 / TWIPS;
    fn get(format: &Paragraph) -> i32;
    fn set(format: &mut Paragraph, value: i32);
}

unsafe extern "system" fn real<N: Real>(this: u64, target: *mut f32) -> i32 {
    unsafe {
        take(this, target, N::MASK, UNDEFINED as f32, |format| {
            N::get(format) as f32 / TWIPS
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
    para(this).write(N::MASK, |format| N::set(format, twips))
}

struct ListTab;
impl Real for ListTab {
    const MASK: u32 = part::NUMBER_TAB;
    const MOST: f32 = i16::MAX as f32 / TWIPS;
    fn get(format: &Paragraph) -> i32 {
        format.number_tab as i32
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.number_tab = value as u16;
    }
}

struct Right;
impl Real for Right {
    const MASK: u32 = part::RIGHT;
    const LEAST: f32 = -Self::MOST;
    fn get(format: &Paragraph) -> i32 {
        format.right
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.right = value;
    }
}

struct After;
impl Real for After {
    const MASK: u32 = part::AFTER;
    fn get(format: &Paragraph) -> i32 {
        format.after
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.after = value;
    }
}

struct Before;
impl Real for Before {
    const MASK: u32 = part::BEFORE;
    fn get(format: &Paragraph) -> i32 {
        format.before
    }
    fn set(format: &mut Paragraph, value: i32) {
        format.before = value;
    }
}

// The tab stops.

unsafe extern "system" fn tab_count(this: u64, target: *mut i32) -> i32 {
    unsafe {
        take(this, target, part::TABS, UNDEFINED, |format| {
            format.tabs.len() as i32
        })
    }
}

extern "system" fn add_tab(this: u64, place: f32, alignment: i32, leader: i32) -> i32 {
    /// Left, center, right, by the decimal point and a bar.
    const ALIGNMENTS: i32 = 5;
    const LEADERS: i32 = 6;
    let at = as_twips(place);
    if !(1..=PLACE).contains(&at)
        || !(0..ALIGNMENTS).contains(&alignment)
        || !(0..LEADERS).contains(&leader)
    {
        return E_INVALIDARG;
    }
    let new = at | alignment << 24 | leader << 28;
    para(this).write(part::TABS, |format| {
        format.tabs.retain(|tab| tab & PLACE != at);
        let next = format.tabs.partition_point(|tab| tab & PLACE < at);
        if format.tabs.len() < MOST_TABS {
            format.tabs.insert(next, new);
        }
    })
}

extern "system" fn clear_tabs(this: u64) -> i32 {
    para(this).write(part::TABS, |format| format.tabs.clear())
}

extern "system" fn delete_tab(this: u64, place: f32) -> i32 {
    let at = as_twips(place);
    if at <= 0 {
        return E_INVALIDARG;
    }
    let has = match para(this).read() {
        Ok(own) => own.format.tabs.iter().any(|tab| tab & PLACE == at),
        Err(error) => return error,
    };
    if !has {
        return S_FALSE;
    }
    para(this).write(part::TABS, |format| {
        format.tabs.retain(|tab| tab & PLACE != at)
    })
}

unsafe extern "system" fn tab(
    this: u64,
    index: i32,
    place: *mut f32,
    alignment: *mut i32,
    leader: *mut i32,
) -> i32 {
    /// Instead of a number: the one at the given position, the next one or the previous one.
    const HERE: i32 = -1;
    const NEXT: i32 = -2;
    const BACK: i32 = -3;
    if place.is_null() || alignment.is_null() || leader.is_null() {
        return E_INVALIDARG;
    }
    let own = match para(this).read() {
        Ok(own) => own,
        Err(error) => return error,
    };
    let near = as_twips(unsafe { *place });
    let mut tabs = own.format.tabs.iter();
    let found = match index {
        HERE => tabs.find(|&tab| tab & PLACE == near),
        NEXT => tabs.find(|&tab| tab & PLACE > near),
        BACK => tabs.rfind(|&tab| tab & PLACE < near),
        0.. => tabs.nth(index as usize),
        _ => None,
    };
    let tab = found.copied().unwrap_or(0);
    unsafe {
        *place = (tab & PLACE) as f32 / TWIPS;
        *alignment = tab >> 24 & 0xF;
        *leader = tab >> 28 & 0xF;
    }
    match found {
        Some(_) => S_OK,
        None if index == HERE => S_FALSE,
        None => E_INVALIDARG,
    }
}

static TABLE: Table<71> = Table([
    query_interface as *const (),
    Held::add_reference as *const (),
    Held::release as *const (),
    dispatch::count as *const (),
    dispatch::information as *const (),
    dispatch::ids::<dispatch::ParagraphNames> as *const (),
    dispatch::invoke::<dispatch::ParagraphNames> as *const (),
    duplicate as *const (),
    set_duplicate as *const (),
    can_change as *const (),
    is_equal as *const (),
    reset as *const (),
    number::<Style> as *const (),
    set_number::<Style> as *const (),
    number::<Alignment> as *const (),
    set_number::<Alignment> as *const (),
    effect::<{ effect::NO_HYPHEN }, true> as *const (),
    set_effect::<{ effect::NO_HYPHEN }, true> as *const (),
    first_line as *const (),
    effect::<{ effect::KEEP }, false> as *const (),
    set_effect::<{ effect::KEEP }, false> as *const (),
    effect::<{ effect::KEEP_NEXT }, false> as *const (),
    set_effect::<{ effect::KEEP_NEXT }, false> as *const (),
    left as *const (),
    line_spacing as *const (),
    line_rule as *const (),
    number::<ListAlignment> as *const (),
    set_number::<ListAlignment> as *const (),
    number::<Level> as *const (),
    set_number::<Level> as *const (),
    number::<ListStart> as *const (),
    set_number::<ListStart> as *const (),
    real::<ListTab> as *const (),
    set_real::<ListTab> as *const (),
    number::<ListKind> as *const (),
    set_number::<ListKind> as *const (),
    effect::<{ effect::NO_NUMBER }, false> as *const (),
    set_effect::<{ effect::NO_NUMBER }, false> as *const (),
    effect::<{ effect::PAGE_BREAK }, false> as *const (),
    set_effect::<{ effect::PAGE_BREAK }, false> as *const (),
    real::<Right> as *const (),
    set_real::<Right> as *const (),
    set_indents as *const (),
    set_line_spacing as *const (),
    real::<After> as *const (),
    set_real::<After> as *const (),
    real::<Before> as *const (),
    set_real::<Before> as *const (),
    effect::<{ effect::WIDOWS }, false> as *const (),
    set_effect::<{ effect::WIDOWS }, false> as *const (),
    tab_count as *const (),
    add_tab as *const (),
    clear_tabs as *const (),
    delete_tab as *const (),
    tab as *const (),
    // `ITextPara2`.
    second::absent as *const (),
    duplicate as *const (),
    set_duplicate as *const (),
    number::<second::Upright> as *const (),
    set_number::<second::Upright> as *const (),
    second::hangs as *const (),
    second::ignore as *const (),
    number::<second::Grid> as *const (),
    set_number::<second::Grid> as *const (),
    second::off as *const (),
    second::ignore as *const (),
    second::effects as *const (),
    second::no_property as *const (),
    is_equal as *const (),
    second::set_effects as *const (),
    second::no_property as *const (),
]);
