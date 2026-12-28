//! `ITextServices`: the windowless control, for the program that draws its own. The object holds
//! the same state a window has, and what a window would ask the system for is asked of the program
//! (`host.rs`).

use crate::base::Control;
use crate::document::END;
use crate::draw;
use crate::drop::Target;
use crate::format::AskedParagraph;
use crate::host::{Host, PER_INCH, client, normal_letter};
use crate::layout::*;
use crate::lazy::lazy;
use crate::native::*;
use crate::object::*;
use crate::ole;
use crate::rich::{Rich, es, rich, screen_dpi, settle};
use crate::system::GetDeviceCaps;
use crate::view;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::mem::offset_of;

lazy! { c"oleaut32.dll":
    fn SysAllocStringLen(text: *const u16, length: u32) -> u64;
}

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

const SERVICES: u128 = 0x8D33_F740_CF58_11CE_A89D_00AA_006C_ADC5;

/// What the program says it wants (`TXTBIT_…`).
mod bit {
    pub const RICH: u32 = 0x1;
    pub const MULTILINE: u32 = 0x2;
    pub const READ_ONLY: u32 = 0x4;
    pub const PASSWORD: u32 = 0x10;
    pub const HIDES_SELECTION: u32 = 0x20;
    pub const SELECTION_BAR: u32 = 0x200;
    pub const WRAPS: u32 = 0x400;
    pub const INSET: u32 = 0x2000;
    pub const BACK: u32 = 0x4000;
    pub const MOST: u32 = 0x8000;
    pub const BARS: u32 = 0x1_0000;
    pub const LETTER: u32 = 0x2_0000;
    pub const PARAGRAPH: u32 = 0x4_0000;
    pub const EXTENT: u32 = 0x8_0000;
    pub const CLIENT: u32 = 0x10_0000;

    /// The ones that are a yes or a no, and not the notification that something has changed.
    pub const KEPT: u32 = RICH | MULTILINE | READ_ONLY | PASSWORD | HIDES_SELECTION | WRAPS;
}

/// Functions of `ITextHost` that are only needed here.
mod at {
    pub const INSET: usize = 25;
    pub const PARAGRAPH: usize = 27;
    pub const BACK: usize = 29;
    pub const MOST: usize = 30;
    pub const BARS: usize = 31;
    pub const PASSWORD: usize = 32;
    pub const BITS: usize = 37;
    pub const BAR_WIDTH: usize = 41;
}

pub struct Services {
    /// The table of `ITextServices`: its pointer leads here.
    face: *const (),
    /// Whoever keeps the reference count, if it is another object that contains this one.
    outer: u64,
    host: Host,
}

type Held = Object<Services>;

const FACE: usize = offset_of!(Held, data) + offset_of!(Services, face);

impl Drop for Services {
    fn drop(&mut self) {
        // The program may already be gone.
        self.host.object.set(0);
        *self.host.control.get_mut() = None;
    }
}

/// The whole object, from the `ITextServices` face.
fn whole(this: u64) -> u64 {
    this - FACE as u64
}

fn services<'a>(this: u64) -> &'a Services {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(whole(this)) }.data
}

/// Whoever keeps the reference count.
fn owner(this: u64) -> u64 {
    match services(this).outer {
        0 => whole(this),
        outer => outer,
    }
}

pub unsafe extern "system" fn CreateTextServices(outer: u64, host: u64, target: *mut u64) -> i32 {
    if target.is_null() || host == 0 {
        return E_INVALIDARG;
    }
    let services = Services {
        face: (&raw const TABLE).cast(),
        outer,
        host: Host::new(host),
    };
    let new = Held::create(&INNER_TABLE, services);
    // SAFETY: it has just been created, and does not move until it is released.
    unsafe {
        let this = new + FACE as u64;
        let host = &self::services(this).host;
        host.measure();
        let rich = create(host);
        *host.control.get() = Some(rich);
        if let Some(rich) = self::rich(host.window()) {
            rich.owner = owner(this);
        }
        refresh(host, u32::MAX);
        settle(host.window());
        *target = new;
    }
    S_OK
}

/// The program no longer wants to be called.
pub unsafe extern "system" fn ShutdownTextServices(object: u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const crate::Id, *mut u64) -> i32;
    if object == 0 {
        return E_INVALIDARG;
    }
    let mut this = 0;
    unsafe {
        let result = method::<Query>(object, 0)(object, &crate::IID_ITextServices, &mut this);
        if result != S_OK {
            return result;
        }
        services(this).host.object.set(0);
        crate::object::release(this);
    }
    S_OK
}

fn create(host: &Host) -> Rich {
    let creation = Creation {
        parameter: 0,
        instance: 0,
        menu: 0,
        parent: 0,
        height: 0,
        width: 0,
        y: 0,
        x: 0,
        style: es::MULTILINE,
        title: core::ptr::null(),
        class: core::ptr::null(),
        ex_style: 0,
    };
    Rich::create(host.window(), &creation)
}

/// Asks the program again for what it says has changed.
fn refresh(host: &Host, mask: u32) {
    let window = host.window();
    let mut bits = 0u32;
    host.call(at::BITS, [bit::KEPT as u64, &raw mut bits as u64, 0, 0]);
    let inset = host.get::<Rect>(at::INSET);
    let back = host.get::<i32>(at::BACK);
    let most = host.get::<u32>(at::MOST);
    let bars = host.get::<u32>(at::BARS);
    let secret = host.get::<u16>(at::PASSWORD);
    let bar_width = host.get::<i32>(at::BAR_WIDTH);
    let paragraph = host.get::<u64>(at::PARAGRAPH).filter(|&place| place != 0);
    let Some(rich) = rich(window) else { return };
    let pixels = |units: i32| (units as i64 * screen_dpi() as i64 / PER_INCH as i64) as i32;
    let has = |bit: u32| bits & bit != 0;
    if mask & bit::RICH != 0 {
        rich.is_plain = !has(bit::RICH);
    }
    if mask & bit::MULTILINE != 0 {
        rich.is_multiline = has(bit::MULTILINE);
    }
    if mask & (bit::WRAPS | bit::MULTILINE) != 0 {
        rich.wraps = rich.is_multiline && has(bit::WRAPS);
    }
    let mut option = |bit: u32, option: u32, is_on: bool| {
        if mask & bit != 0 {
            rich.options = rich.options & !option | if is_on { option } else { 0 };
        }
    };
    option(bit::READ_ONLY, es::READ_ONLY, has(bit::READ_ONLY));
    let keeps = !has(bit::HIDES_SELECTION);
    option(bit::HIDES_SELECTION, es::KEEP_SELECTION, keeps);
    if mask & bit::PASSWORD != 0 {
        const BULLET: u16 = 0x25CF;
        rich.password = match has(bit::PASSWORD) {
            true => secret.filter(|&secret| secret != 0).unwrap_or(BULLET),
            false => 0,
        };
    }
    if mask & bit::SELECTION_BAR != 0 {
        let width = bar_width.map_or(0, pixels);
        rich.bar_width = width;
        rich.options =
            rich.options & !es::SELECTION_BAR | if width > 0 { es::SELECTION_BAR } else { 0 };
    }
    if let Some(inset) = inset.filter(|_| mask & bit::INSET != 0) {
        rich.insets = Rect::new(
            pixels(inset.left),
            pixels(inset.top),
            pixels(inset.right),
            pixels(inset.bottom),
        );
    }
    if let Some(back) = back.filter(|_| mask & bit::BACK != 0) {
        host.is_clear.set(back == 0);
    }
    if let Some(most) = most.filter(|_| mask & bit::MOST != 0) {
        rich.limit = most.min(0x7FFF_FFFE) as usize;
    }
    if let Some(bars) = bars.filter(|_| mask & bit::BARS != 0) {
        rich.bars = (
            bars & ws::HORIZONTAL_SCROLL != 0,
            bars & ws::VERTICAL_SCROLL != 0,
        );
        host.keeps_bars.set(bars & es::KEEP_BARS != 0);
        host.forget_bars();
    }
    if mask & bit::LETTER != 0
        && let Some(new) = normal_letter(host, rich)
    {
        rich.renew_letters(new);
    }
    // SAFETY: it is a `PARAFORMAT` of the program's.
    if mask & bit::PARAGRAPH != 0
        && let Some(asked) = paragraph.and_then(|place| unsafe { AskedParagraph::read(place) })
    {
        let mut new = (*rich.normal_paragraph).clone();
        asked.apply(&mut new);
        let old = core::mem::replace(&mut rich.normal_paragraph, Rc::new(new));
        rich.renew_paragraphs(&old);
    }
    rich.arrange();
}

// `IUnknown`: the inner one, and that of `ITextServices`, which belongs to whoever contains it.

unsafe extern "system" fn query_inner(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() {
            return E_INVALIDARG;
        }
        let face = this + FACE as u64;
        let wanted = guid(id);
        if wanted == UNKNOWN {
            return query(this, id, target, &[]);
        }
        let found = match wanted {
            SERVICES => face,
            _ if ole::has(wanted) => {
                let window = services(face).host.window();
                match rich(window) {
                    Some(rich) => rich.face(wanted),
                    None => 0,
                }
            }
            _ => 0,
        };
        if found == 0 {
            return query(this, id, target, &[]);
        }
        add_reference(owner(face));
        *target = found;
    }
    S_OK
}

unsafe extern "system" fn query_face(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    let owner = owner(this);
    unsafe { method::<Query>(owner, 0)(owner, id, target) }
}

unsafe extern "system" fn add_reference_face(this: u64) -> u32 {
    type Count = unsafe extern "system" fn(u64) -> u32;
    let owner = owner(this);
    unsafe { method::<Count>(owner, 1)(owner) }
}

unsafe extern "system" fn release_face(this: u64) -> u32 {
    type Count = unsafe extern "system" fn(u64) -> u32;
    let owner = owner(this);
    unsafe { method::<Count>(owner, 2)(owner) }
}

static INNER_TABLE: Table<3> = Table([
    query_inner as *const (),
    Held::add_reference as *const (),
    Held::release as *const (),
]);

// The rest.

/// Does something with the control alive the whole time, and then whatever it has left pending.
fn with(this: u64, action: impl FnOnce(&'static Host) -> i32) -> i32 {
    let object = whole(this);
    let host = &services(this).host;
    // SAFETY: it is an own reference, which is returned here. The object lasts until then.
    unsafe {
        Held::add_reference(object);
        let host = &*core::ptr::from_ref(host);
        host.measure();
        if let Some(rich) = rich(host.window()) {
            rich.fit();
        }
        let result = action(host);
        settle(host.window());
        Held::release(object);
        result
    }
}

unsafe extern "system" fn send(
    this: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    target: *mut u64,
) -> i32 {
    /// These are answered with what the program says through `ITextHost`.
    const NOT_MINE: [u32; 4] = [wm::PAINT, wm::PRINT_CLIENT, 0xD2, 0x44E];
    const S_FALSE: i32 = 1;
    let mut answer = 0;
    let mut result = with(this, |host| {
        if NOT_MINE.contains(&message) {
            return S_FALSE;
        }
        // Another one may arrive inside this one.
        let old = host.outcome.replace(S_OK);
        answer = Rich::message(host.window(), message, wparam, lparam);
        host.outcome.replace(old)
    });
    if message == wm::PAINT {
        // The program has to call `TxDraw`.
        result = S_FALSE;
    }
    if !target.is_null() {
        unsafe { *target = answer };
    }
    result
}

/// Draws what is visible, with the background if it is not transparent.
fn paint(rich: &mut Rich, context: u64, update: &Rect) {
    const TRANSPARENT: i32 = 1;
    // SAFETY: what is changed in the context is restored.
    unsafe {
        let saved = SaveDC(context);
        SelectObject(context, draw::font_or_default(0));
        SetBkMode(context, TRANSPARENT);
        draw::clipped(context, &client(rich.window), || {
            view::paint_part(rich, context, update);
        });
        RestoreDC(context, saved);
    }
}

unsafe extern "system" fn tx_draw(
    this: u64,
    _aspect: u32,
    _index: i32,
    _more: u64,
    _device: u64,
    context: u64,
    target: u64,
    bounds: *const Rect,
    _file_bounds: *const Rect,
    update: *const Rect,
    _goes_on: u64,
    _data: u32,
    _view: i32,
) -> i32 {
    const VERTICAL_DPI: i32 = 90;
    if context == 0 {
        return E_INVALIDARG;
    }
    with(this, |host| {
        let Some(rich) = rich(host.window()) else {
            return E_FAIL;
        };
        let bounds = unsafe { bounds.as_ref() }.copied();
        // SAFETY: it only reads a number from a context of the program's.
        let dpi = unsafe { GetDeviceCaps(context, VERTICAL_DPI) };
        let like = if target != 0 { target } else { context };
        let old = bounds.map(|bounds| host.drawn.replace(Some(bounds)));
        // What the program says it occupies is what has to fill that place.
        let natural = bounds.and_then(|bounds| {
            let height = host.extent(dpi)?.y;
            let is_far = height > 0 && (bounds.height() - height).abs() > 1;
            is_far.then_some((bounds.height(), height))
        });
        let is_other = dpi > 0 && dpi != rich.fonts.dpi || natural.is_some();
        // For a printer it is laid out with its measurements.
        let kept = is_other.then(|| {
            let mut fonts = Fonts::new(like, dpi);
            let zoom = natural.unwrap_or((1, 1));
            fonts.zoom = (rich.fonts.zoom.0 * zoom.0, rich.fonts.zoom.1 * zoom.1);
            fonts.tab = rich.fonts.tab;
            let insets = rich.insets;
            let (up, down) = (dpi * zoom.0, rich.fonts.dpi.max(1) * zoom.1);
            rich.insets = Rect::new(
                insets.left * up / down,
                insets.top * up / down,
                insets.right * up / down,
                insets.bottom * up / down,
            );
            (core::mem::replace(&mut rich.fonts, fonts), insets)
        });
        // Drawing somewhere else does not change anything of what is visible.
        let (todo, is_quiet, scroll) = (rich.todo, rich.is_quiet, rich.scroll);
        rich.is_quiet = true;
        match is_other {
            true => rich.arrange(),
            false => _ = rich.fit(),
        }
        let area = client(rich.window);
        let update = unsafe { update.as_ref() }.copied().unwrap_or(area);
        paint(rich, context, &update);
        if let Some(old) = old {
            host.drawn.set(old);
        }
        match kept {
            Some((fonts, insets)) => {
                (rich.fonts, rich.insets) = (fonts, insets);
                rich.arrange();
            }
            None => _ = rich.fit(),
        }
        rich.scroll_to(scroll.x, scroll.y);
        (rich.todo, rich.is_quiet) = (todo, is_quiet);
        S_OK
    })
}

/// `TxGetHScroll` and `TxGetVScroll`: the limits, the position, the page and whether it is needed.
unsafe fn give_bar(this: u64, is_vertical: bool, targets: [*mut i32; 5]) -> i32 {
    with(this, |host| {
        let Some(rich) = rich(host.window()) else {
            return E_FAIL;
        };
        let area = rich.area();
        let (size, page, at, has) = match is_vertical {
            true => (
                rich.layout.height(),
                area.height(),
                rich.scroll.y,
                rich.bars.1,
            ),
            false => {
                let width = if rich.wraps { 0 } else { rich.layout.width + 1 };
                (width, area.width() - rich.bar(), rich.scroll.x, rich.bars.0)
            }
        };
        let is_needed = has && size > page;
        let values = [0, size, at, page, is_needed as i32];
        for (target, value) in targets.into_iter().zip(values) {
            if !target.is_null() {
                unsafe { *target = value };
            }
        }
        S_OK
    })
}

unsafe extern "system" fn sideways(
    this: u64,
    least: *mut i32,
    most: *mut i32,
    at: *mut i32,
    page: *mut i32,
    is_on: *mut i32,
) -> i32 {
    unsafe { give_bar(this, false, [least, most, at, page, is_on]) }
}

unsafe extern "system" fn down(
    this: u64,
    least: *mut i32,
    most: *mut i32,
    at: *mut i32,
    page: *mut i32,
    is_on: *mut i32,
) -> i32 {
    unsafe { give_bar(this, true, [least, most, at, page, is_on]) }
}

extern "system" fn set_cursor(
    this: u64,
    _aspect: u32,
    _index: i32,
    _more: u64,
    _device: u64,
    _context: u64,
    _target: u64,
    _client: u64,
    x: i32,
    y: i32,
) -> i32 {
    with(this, |host| {
        let window = host.window();
        let message = (wm::SET_CURSOR, 0, 0);
        if !crate::input::notify_link(window, message, x, y) {
            crate::input::set_cursor_at(window, Point { x, y });
        }
        S_OK
    })
}

/// All of it counts as its own, also where there are no characters.
unsafe extern "system" fn hit(
    _this: u64,
    _aspect: u32,
    _index: i32,
    _more: u64,
    _device: u64,
    _context: u64,
    _target: u64,
    _client: u64,
    _x: i32,
    _y: i32,
    answer: *mut u32,
) -> i32 {
    const HIT: u32 = 3;
    if answer.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *answer = HIT };
    S_OK
}

extern "system" fn activate(this: u64, _place: u64) -> i32 {
    services(this).host.is_active.set(true);
    with(this, |host| {
        host.forget_bars();
        if let Some(rich) = rich(host.window()) {
            rich.arrange();
        }
        S_OK
    })
}

extern "system" fn deactivate(this: u64) -> i32 {
    with(this, |host| {
        if let Some(rich) = rich(host.window()) {
            rich.has_focus = false;
            rich.drop_caret();
        }
        host.is_active.set(false);
        S_OK
    })
}

/// `OnTxUIActivate` and `OnTxUIDeactivate`: the keyboard is signaled with `WM_SETFOCUS`.
extern "system" fn accept(_: u64) -> i32 {
    S_OK
}

/// The text as it stores it: with formatting, also its last paragraph end.
unsafe extern "system" fn get_text(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let mut text: Vec<u16> = Vec::new();
    with(this, |host| {
        if let Some(rich) = rich(host.window()) {
            text.extend_from_slice(&rich.document.text()[..rich.document.length()]);
            if !rich.is_plain {
                text.push(END);
            }
        }
        S_OK
    });
    unsafe {
        *target = match text.len() {
            0 => 0,
            length => SysAllocStringLen(text.as_ptr(), length as u32),
        };
        if !text.is_empty() && *target == 0 {
            return E_OUTOFMEMORY;
        }
    }
    S_OK
}

unsafe extern "system" fn set_text(this: u64, text: *const u16) -> i32 {
    let text = unsafe { crate::base::read_text(text as u64, false) };
    with(this, |host| {
        if let Some(rich) = rich(host.window()) {
            rich.set_text(&text);
            // Of this, only that the text has changed is notified.
            rich.todo.selection = false;
        }
        S_OK
    })
}

/// At what distance from the edge the caret moves up and down.
unsafe extern "system" fn column(this: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    with(this, |host| {
        let Some(rich) = rich(host.window()) else {
            return E_FAIL;
        };
        let x = match rich.goal {
            Some(x) => x,
            None => rich.x_of(rich.caret, rich.at_end),
        };
        unsafe { *target = x + rich.origin().x };
        S_OK
    })
}

extern "system" fn base_line(_: u64, _: u64) -> i32 {
    E_NOTIMPL
}

/// The size the text takes up. The ratio between `extent` and the given height is the zoom.
unsafe extern "system" fn natural_size(
    this: u64,
    _aspect: u32,
    context: u64,
    target: u64,
    _device: u64,
    mode: u32,
    extent: *const Point,
    width: *mut i32,
    height: *mut i32,
) -> i32 {
    const VERTICAL_DPI: i32 = 90;
    const ROUND_TO_LINE: u32 = 2;
    if width.is_null() || height.is_null() {
        return E_INVALIDARG;
    }
    with(this, |host| {
        let Some(rich) = rich(host.window()) else {
            return E_FAIL;
        };
        let like = if target != 0 { target } else { context };
        // SAFETY: it only reads a number from a context of the program's.
        let dpi = match like {
            0 => rich.fonts.dpi,
            like => unsafe { GetDeviceCaps(like, VERTICAL_DPI) }.max(1),
        };
        let (room, most) = unsafe { (*width, *height) };
        let mut fonts = Fonts::new(like, dpi);
        (fonts.zoom, fonts.tab) = (rich.fonts.zoom, rich.fonts.tab);
        let units = unsafe { extent.as_ref() }.map_or(0, |extent| extent.y);
        if units > 0 && most > 0 {
            let natural = (units as i64 * dpi as i64 / PER_INCH as i64).max(1) as i32;
            // What is lost in rounding is not a zoom.
            if (most - natural).abs() > 1 {
                fonts.zoom = (fonts.zoom.0 * most, fonts.zoom.1 * natural);
            }
        }
        let insets = &rich.insets;
        let sides = insets.left + insets.right + rich.bar();
        let ends = insets.top + insets.bottom;
        let mut measure = Measure {
            document: &rich.document,
            faces: &rich.faces,
            fonts: &mut fonts,
            password: rich.password,
        };
        let mut layout = Layout::new();
        let room = Room {
            width: (room - sides).max(1),
            wraps: rich.wraps,
        };
        layout.arrange(&mut measure, room);
        unsafe {
            if mode & 0xF == ROUND_TO_LINE {
                // The lines needed to fill the given height.
                let line = layout.lines[0].height.max(1);
                let lines = ((most - ends).max(1) + line - 1) / line;
                *height = lines * line + ends;
                return S_OK;
            }
            *width = layout.width + sides + 1;
            *height = layout.height() + ends;
        }
        S_OK
    })
}

unsafe extern "system" fn drop_target(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let host = &services(this).host;
    let Some(rich) = rich(host.window()) else {
        return E_FAIL;
    };
    unsafe { *target = Target::create(rich.model.clone()) };
    S_OK
}

extern "system" fn change_bits(this: u64, mask: u32, _bits: u32) -> i32 {
    with(this, |host| {
        const WHERE: u32 = bit::EXTENT | bit::CLIENT;
        if mask & !WHERE != 0 {
            refresh(host, mask);
        }
        if let Some(rich) = rich(host.window())
            && mask & bit::MULTILINE != 0
            && !rich.is_multiline
        {
            // It keeps the first paragraph.
            let end = rich.document.paragraph_end(0) - 1;
            let length = rich.document.length();
            if end < length {
                let kind = crate::document::Kind::Other;
                rich.replace_range(kind, end, length, Vec::new(), false);
                rich.todo.selection = false;
            }
        }
        S_OK
    })
}

unsafe extern "system" fn cached_size(this: u64, width: *mut u32, height: *mut u32) -> i32 {
    if width.is_null() || height.is_null() {
        return E_INVALIDARG;
    }
    with(this, |host| {
        let area = client(host.window());
        unsafe { (*width, *height) = (area.width() as u32, area.height() as u32) };
        S_OK
    })
}

static TABLE: Table<21> = Table([
    query_face as *const (),
    add_reference_face as *const (),
    release_face as *const (),
    send as *const (),
    tx_draw as *const (),
    sideways as *const (),
    down as *const (),
    set_cursor as *const (),
    hit as *const (),
    activate as *const (),
    deactivate as *const (),
    accept as *const (),
    accept as *const (),
    get_text as *const (),
    set_text as *const (),
    column as *const (),
    base_line as *const (),
    natural_size as *const (),
    drop_target as *const (),
    change_bits as *const (),
    cached_size as *const (),
]);
