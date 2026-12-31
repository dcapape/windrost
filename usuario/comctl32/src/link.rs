//! `SysLink`: text with links, written as `<a href="...">así</a>`.

use crate::base::{
    Control, Header as Notice, client, contains, dispatch, has_focus, is_enabled, lower, nm,
    notify, notify_with, pointer_in, redraw, set_style, shared, state, style_of,
};
use crate::draw::{clipped, focus, font_or_default, format, measure, measuring, paint};
use crate::draw::{line_height, parent_back, text, theme};
use crate::native::*;
use alloc::vec::Vec;
use core::ops::Range;

mod lm {
    pub const HIT_TEST: u32 = 0x700;
    pub const IDEAL_SIZE: u32 = 0x701;
    pub const SET_ITEM: u32 = 0x702;
    pub const ITEM: u32 = 0x703;
}

mod mask {
    pub const STATE: u32 = 2;
    pub const ID: u32 = 4;
    pub const URL: u32 = 8;
}

const FOCUSED: u32 = 1;
const ENABLED: u32 = 2;
const TRANSPARENT: u32 = 1;

/// `LITEM`.
#[repr(C)]
struct Raw {
    mask: u32,
    link: i32,
    state: u32,
    state_mask: u32,
    id: [u16; 48],
    url: [u16; 2084],
}

/// `NMLINK`.
#[repr(C)]
struct Told {
    header: Notice,
    item: Raw,
}

struct Anchor {
    range: Range<usize>,
    id: Vec<u16>,
    url: Vec<u16>,
    state: u32,
}

/// A continuous piece of a line, from a link or from outside one.
struct Piece {
    range: Range<usize>,
    link: Option<usize>,
    area: Rect,
}

pub struct Links {
    text: Vec<u16>,
    links: Vec<Anchor>,
    font: u64,
    underlined: u64,
    focus: Option<usize>,
    pressed: Option<usize>,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Links>(window, message, w, l) }
}

fn links<'a>(window: u64) -> Option<&'a mut Links> {
    state::<Links>(window)
}

/// The value of an attribute of a tag, with or without quotes.
fn attribute(tag: &[u16], name: &str) -> Vec<u16> {
    let small = lower(tag);
    let wanted: Vec<u16> = name.encode_utf16().chain([b'=' as u16]).collect();
    let is_quote = |unit: u16| unit == b'"' as u16 || unit == b'\'' as u16;
    // After a space and outside quotes: inside the value of another it does not count.
    let mut open = None;
    let mut is_start = false;
    let mut place = None;
    for (at, &unit) in small.iter().enumerate() {
        match open {
            Some(quote) if unit == quote => open = None,
            Some(_) => {}
            None if is_quote(unit) => open = Some(unit),
            None if is_start && small[at..].starts_with(&wanted) => {
                place = Some(at);
                break;
            }
            None => {}
        }
        is_start = matches!(unit, 0x9 | 0xA | 0xD | 0x20);
    }
    let Some(at) = place else {
        return Vec::new();
    };
    // `lower` can change the length of some unusual text.
    let rest = tag.get(at + wanted.len()..).unwrap_or_default();
    match rest.first() {
        Some(&quote) if is_quote(quote) => {
            let inside = rest[1..].iter().take_while(|&&unit| unit != quote);
            inside.copied().collect()
        }
        _ => {
            let is_inside = |unit: &&u16| **unit != b' ' as u16;
            rest.iter().take_while(is_inside).copied().collect()
        }
    }
}

impl Links {
    fn set_text(&mut self, source: &[u16]) {
        const OPEN: u16 = b'<' as u16;
        const CLOSE: u16 = b'>' as u16;
        self.text.clear();
        self.links.clear();
        (self.focus, self.pressed) = (None, None);
        let mut at = 0;
        let mut open: Option<Anchor> = None;
        while at < source.len() {
            let rest = &source[at..];
            let end = rest.iter().position(|&unit| unit == CLOSE);
            if let (OPEN, Some(end)) = (rest[0], end) {
                let tag = &rest[1..end];
                let small = lower(tag);
                let is_open = small.first() == Some(&(b'a' as u16))
                    && small.get(1).is_none_or(|&unit| unit == b' ' as u16);
                let is_close = small == [b'/' as u16, b'a' as u16];
                if is_open && open.is_none() {
                    open = Some(Anchor {
                        range: self.text.len()..0,
                        id: attribute(tag, "id"),
                        url: attribute(tag, "href"),
                        state: ENABLED,
                    });
                    at += end + 1;
                    continue;
                }
                if is_close && let Some(mut link) = open.take() {
                    link.range.end = self.text.len();
                    self.links.push(link);
                    at += end + 1;
                    continue;
                }
            }
            self.text.push(source[at]);
            at += 1;
        }
    }

    fn link_at(&self, unit: usize) -> Option<usize> {
        self.links
            .iter()
            .position(|link| link.range.contains(&unit))
    }

    /// Splits the text into lines. Returns the pieces and the size they take up.
    fn arrange(&self, width: i32) -> (Vec<Piece>, Point) {
        const NEW_LINE: u16 = b'\n' as u16;
        const RETURN: u16 = b'\r' as u16;
        const SPACE: u16 = b' ' as u16;
        let height = line_height(self.font);
        let mut pieces: Vec<Piece> = Vec::new();
        let mut size = Point { x: 0, y: height };
        let (mut x, mut y) = (0, 0);
        measuring(self.font, |context| {
            let mut at = 0;
            while at < self.text.len() {
                let unit = self.text[at];
                if unit == NEW_LINE || unit == RETURN {
                    at += 1;
                    if unit == NEW_LINE {
                        (x, y) = (0, y + height);
                    }
                    continue;
                }
                // A word with the spaces that follow it, without leaving its link.
                let link = self.link_at(at);
                let mut end = at;
                let mut has_space = false;
                while let Some(&unit) = self.text.get(end) {
                    let is_break = unit == NEW_LINE || unit == RETURN;
                    if is_break || self.link_at(end) != link || has_space && unit != SPACE {
                        break;
                    }
                    has_space |= unit == SPACE;
                    end += 1;
                }
                let word = &self.text[at..end];
                let ink = word.iter().rposition(|&unit| unit != SPACE);
                let ink = measure(context, &word[..ink.map_or(0, |last| last + 1)]).x;
                if x > 0 && x + ink > width {
                    (x, y) = (0, y + height);
                }
                let own = measure(context, word).x;
                let area = Rect::sized(x, y, own, height);
                match pieces.last_mut() {
                    Some(last)
                        if last.link == link
                            && last.area.top == y
                            && last.range.end == at
                            && last.area.right == x =>
                    {
                        last.range.end = end;
                        last.area.right += own;
                    }
                    _ => pieces.push(Piece {
                        range: at..end,
                        link,
                        area,
                    }),
                }
                x += own;
                size = Point {
                    x: size.x.max(x),
                    y: y + height,
                };
                at = end;
            }
        });
        (pieces, size)
    }

    fn hit(&self, window: u64, x: i32, y: i32) -> Option<usize> {
        let (pieces, _) = self.arrange(client(window).right);
        let found = pieces.iter().find(|piece| contains(&piece.area, x, y));
        let link = found?.link?;
        (self.links[link].state & ENABLED != 0).then_some(link)
    }
}

/// A link has been chosen, with the mouse or with the keyboard.
fn activate(window: u64, at: usize, code: i32) {
    let Some(link) = links(window).and_then(|found| found.links.get(at)) else {
        return;
    };
    let mut told = alloc::boxed::Box::new(Told {
        header: Notice::default(),
        item: Raw {
            mask: 0,
            link: at as i32,
            state: 0,
            state_mask: 0,
            id: [0; 48],
            url: [0; 2084],
        },
    });
    copy(&link.id, &mut told.item.id);
    copy(&link.url, &mut told.item.url);
    notify_with(window, code, &mut *told);
}

fn copy(text: &[u16], target: &mut [u16]) {
    let count = text.len().min(target.len() - 1);
    target[..count].copy_from_slice(&text[..count]);
    target[count] = 0;
}

fn until_null(text: &[u16]) -> Vec<u16> {
    text.iter().copied().take_while(|&unit| unit != 0).collect()
}

fn underlined(font: u64) -> u64 {
    let mut description = core::mem::MaybeUninit::<LogFont>::zeroed();
    // SAFETY: the whole description fits, and it is also valid with zeros.
    unsafe {
        GetObjectW(
            font_or_default(font),
            size_of::<LogFont>() as i32,
            description.as_mut_ptr().cast(),
        );
        let mut description = description.assume_init();
        description.underline = 1;
        CreateFontIndirectW(&description)
    }
}

fn draw(window: u64, context: u64, whole: &Rect) {
    parent_back(window, context, whole);
    let Some(found) = links(window) else {
        return;
    };
    let (pieces, _) = found.arrange(whole.right);
    clipped(context, whole, || {
        for piece in &pieces {
            let words = &found.text[piece.range.clone()];
            let link = piece.link.map(|at| &found.links[at]);
            let is_live = link.is_some_and(|link| link.state & ENABLED != 0);
            let color = match (is_enabled(window), is_live) {
                (false, _) => theme::text_disabled(),
                (true, true) => theme::link_hot(),
                (true, false) => theme::text(),
            };
            let mut area = piece.area;
            area.right += 1;
            let options = format::NO_PREFIX | format::ONE_LINE;
            // SAFETY: the fonts are ours.
            let old = unsafe {
                match is_live {
                    true => SelectObject(context, found.underlined),
                    false => 0,
                }
            };
            text(context, words, &area, options, color);
            if old != 0 {
                // SAFETY: it is the font that was there.
                unsafe { SelectObject(context, old) };
            }
            if piece.link.is_some() && piece.link == found.focus && has_focus(window) {
                focus(context, &piece.area);
            }
        }
    });
}

fn move_focus(window: u64, step: i32) -> bool {
    let Some(found) = links(window) else {
        return false;
    };
    let count = found.links.len() as i32;
    let start = match found.focus {
        Some(at) => at as i32 + step,
        None if step > 0 => 0,
        None => count - 1,
    };
    let mut at = start;
    while (0..count).contains(&at) {
        if found.links[at as usize].state & ENABLED != 0 {
            found.focus = Some(at as usize);
            redraw(window);
            return true;
        }
        at += step;
    }
    false
}

impl Control for Links {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            text: Vec::new(),
            links: Vec::new(),
            font: 0,
            underlined: underlined(0),
            focus: None,
            pressed: None,
        }
    }

    fn created(window: u64) {
        set_style(window, style_of(window) | TRANSPARENT);
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { handle(window, message, w, l) }
    }
}

unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = links(window) else {
        return 0;
    };
    unsafe {
        match message {
            wm::CREATE => {
                found.set_text(&crate::base::read_text(
                    (*(l as *const Creation)).title as u64,
                    false,
                ));
                0
            }
            wm::DESTROY => {
                DeleteObject(found.underlined);
                0
            }
            wm::SET_TEXT => {
                found.set_text(&crate::base::read_text(l, false));
                redraw(window);
                DefWindowProcW(window, message, w, l)
            }
            wm::SET_FONT => {
                found.font = w;
                DeleteObject(found.underlined);
                found.underlined = underlined(w);
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::ENABLE | wm::SIZE => {
                redraw(window);
                0
            }
            wm::SET_FOCUS => {
                if found.focus.is_none() {
                    let step = if crate::base::is_pressed(key::SHIFT) {
                        -1
                    } else {
                        1
                    };
                    move_focus(window, step);
                }
                redraw(window);
                notify(window, nm::FOCUS);
                0
            }
            wm::KILL_FOCUS => {
                found.focus = None;
                redraw(window);
                notify(window, nm::NO_FOCUS);
                0
            }
            wm::GET_DIALOG_CODE => {
                const EVERY_KEY: u64 = 4;
                if l == 0 {
                    return 0;
                }
                // Tab goes from link to link, and leaves the control at the end.
                let message = &*(l as *const Message);
                let step = if crate::base::is_pressed(key::SHIFT) {
                    -1
                } else {
                    1
                };
                let is_mine = match message.wparam {
                    key::RETURN | key::SPACE => found.focus.is_some(),
                    key::TAB => {
                        let next = found.focus.map(|at| at as i32 + step);
                        next.is_some_and(|at| (0..found.links.len() as i32).contains(&at))
                    }
                    _ => false,
                };
                if is_mine { EVERY_KEY } else { 0 }
            }
            wm::KEY_DOWN => {
                match (w, found.focus) {
                    (key::TAB, _) => {
                        let step = if crate::base::is_pressed(key::SHIFT) {
                            -1
                        } else {
                            1
                        };
                        move_focus(window, step);
                    }
                    (key::RETURN | key::SPACE, Some(at)) => activate(window, at, nm::RETURN),
                    _ => return DefWindowProcW(window, message, w, l),
                }
                0
            }
            wm::NC_HIT_TEST => {
                const CLIENT: u64 = 1;
                const TRANSPARENT: u64 = -1i64 as u64;
                let at = crate::base::from_screen(window, low(l), high(l));
                match found.hit(window, at.x, at.y) {
                    Some(_) => CLIENT,
                    None => TRANSPARENT,
                }
            }
            wm::SET_CURSOR => {
                const HAND: u64 = 32649;
                let at = pointer_in(window);
                if found.hit(window, at.x, at.y).is_some() {
                    SetCursor(LoadCursorW(0, HAND));
                    return 1;
                }
                DefWindowProcW(window, message, w, l)
            }
            wm::LEFT_DOWN => {
                let hit = found.hit(window, low(l), high(l));
                found.pressed = hit;
                if hit.is_some() {
                    found.focus = hit;
                    SetFocus(window);
                    SetCapture(window);
                }
                0
            }
            wm::LEFT_UP => {
                let pressed = found.pressed.take();
                if pressed.is_some() {
                    ReleaseCapture();
                    if found.hit(window, low(l), high(l)) == pressed
                        && let Some(at) = pressed
                    {
                        activate(window, at, nm::CLICK);
                    }
                }
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, found.font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }
            lm::HIT_TEST => {
                // `LHITTESTINFO`.
                #[repr(C)]
                struct HitTest {
                    at: Point,
                    item: Raw,
                }
                let test = &mut *(l as *mut HitTest);
                let Some(at) = found.hit(window, test.at.x, test.at.y) else {
                    return 0;
                };
                test.item.link = at as i32;
                copy(&found.links[at].id, &mut test.item.id);
                1
            }
            lm::IDEAL_SIZE => {
                let width = if w == 0 {
                    client(window).right
                } else {
                    w as i32
                };
                let (_, size) = found.arrange(width);
                if l != 0 {
                    *(l as *mut Point) = size;
                }
                size.y as u64
            }
            lm::ITEM | lm::SET_ITEM => {
                let raw = &mut *(l as *mut Raw);
                let at = raw.link as usize;
                let focus = found.focus;
                let Some(link) = found.links.get_mut(at) else {
                    return 0;
                };
                if message == lm::ITEM {
                    let own = link.state | if focus == Some(at) { FOCUSED } else { 0 };
                    if raw.mask & mask::STATE != 0 {
                        raw.state = own & raw.state_mask;
                    }
                    if raw.mask & mask::ID != 0 {
                        copy(&link.id, &mut raw.id);
                    }
                    if raw.mask & mask::URL != 0 {
                        copy(&link.url, &mut raw.url);
                    }
                    return 1;
                }
                if raw.mask & mask::STATE != 0 {
                    link.state = link.state & !raw.state_mask | raw.state & raw.state_mask;
                    if raw.state & raw.state_mask & FOCUSED != 0 {
                        found.focus = Some(at);
                    }
                }
                let link = &mut found.links[at];
                if raw.mask & mask::ID != 0 {
                    link.id = until_null(&raw.id);
                }
                if raw.mask & mask::URL != 0 {
                    link.url = until_null(&raw.url);
                }
                redraw(window);
                1
            }
            _ => shared(window, message, w, l),
        }
    }
}
