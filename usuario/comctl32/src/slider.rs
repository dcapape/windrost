//! Slider: a thumb that moves along a line.

use crate::base::{
    Control, client, dispatch, has_focus, is_enabled, nm, notify, parent_of, redraw, send, shared,
    state, style_of, wheel_lines,
};
use crate::draw::{fill, focus, frame, paint, parent_back, theme};
use crate::native::*;
use alloc::vec::Vec;

/// Measurements of the thumb: along and across the line.
const THUMB: i32 = 11;
const THUMB_DEPTH: i32 = 19;
/// From the line to the edges.
const MARGIN: i32 = 8;

mod style {
    pub const AUTO_TICKS: u32 = 0x1;
    pub const VERTICAL: u32 = 0x2;
    /// Marks at the top or on the left.
    pub const TOP: u32 = 0x4;
    pub const BOTH: u32 = 0x8;
    pub const NO_TICKS: u32 = 0x10;
    pub const SELECTION: u32 = 0x20;
    pub const NO_THUMB: u32 = 0x80;
}

mod tbm {
    pub const POSITION: u32 = 0x400;
    pub const MINIMUM: u32 = 0x401;
    pub const MAXIMUM: u32 = 0x402;
    pub const GET_TICK: u32 = 0x403;
    pub const SET_TICK: u32 = 0x404;
    pub const SET_POSITION: u32 = 0x405;
    pub const SET_RANGE: u32 = 0x406;
    pub const SET_MINIMUM: u32 = 0x407;
    pub const SET_MAXIMUM: u32 = 0x408;
    pub const CLEAR_TICKS: u32 = 0x409;
    pub const SET_SELECTION: u32 = 0x40A;
    pub const SET_SELECTION_START: u32 = 0x40B;
    pub const SET_SELECTION_END: u32 = 0x40C;
    pub const TICK_PLACE: u32 = 0x40F;
    pub const TICK_COUNT: u32 = 0x410;
    pub const SELECTION_START: u32 = 0x411;
    pub const SELECTION_END: u32 = 0x412;
    pub const CLEAR_SELECTION: u32 = 0x413;
    pub const SET_FREQUENCY: u32 = 0x414;
    pub const SET_PAGE: u32 = 0x415;
    pub const PAGE: u32 = 0x416;
    pub const SET_LINE: u32 = 0x417;
    pub const LINE: u32 = 0x418;
    pub const THUMB_RECT: u32 = 0x419;
    pub const CHANNEL_RECT: u32 = 0x41A;
    pub const SET_THUMB: u32 = 0x41B;
    pub const THUMB_LENGTH: u32 = 0x41C;
    pub const SET_BUDDY: u32 = 0x420;
    pub const BUDDY: u32 = 0x421;
}

/// What has happened, in the scroll notification.
mod what {
    pub const LINE_UP: i32 = 0;
    pub const LINE_DOWN: i32 = 1;
    pub const PAGE_UP: i32 = 2;
    pub const PAGE_DOWN: i32 = 3;
    pub const THUMB_POSITION: i32 = 4;
    pub const THUMB_TRACK: i32 = 5;
    pub const TOP: i32 = 6;
    pub const BOTTOM: i32 = 7;
    pub const END: i32 = 8;
}

struct Slider {
    minimum: i32,
    maximum: i32,
    position: i32,
    page: Option<i32>,
    line: i32,
    /// The interval at which marks are placed automatically.
    frequency: i32,
    ticks: Vec<i32>,
    selection: (i32, i32),
    thumb_length: i32,
    buddies: [u64; 2],
    /// Distance from the mouse to the center of the thumb when dragging it.
    dragging: Option<i32>,
    /// Which way it jumps while the line is being pressed.
    paging: Option<bool>,
    is_hot: bool,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Slider>(window, message, w, l) }
}

impl Slider {
    fn clamped(&self, position: i32) -> i32 {
        position.clamp(self.minimum, self.maximum.max(self.minimum))
    }

    fn page(&self) -> i32 {
        self.page
            .unwrap_or(((self.maximum - self.minimum) / 5).max(1))
    }

    /// Where the thumb starts, across the line.
    fn depth(style: u32) -> i32 {
        match style & (style::TOP | style::BOTH) {
            0 => 2,
            _ => 10,
        }
    }

    /// Center of the thumb for a position, along the line.
    fn place_of(&self, position: i32, length: i32) -> i32 {
        let room = (length - 2 * MARGIN - THUMB).max(0) as i64;
        let range = (self.maximum as i64 - self.minimum as i64).max(1);
        let done = position as i64 - self.minimum as i64;
        MARGIN + THUMB / 2 + ((2 * room * done + range) / (2 * range)) as i32
    }

    fn position_at(&self, place: i32, length: i32) -> i32 {
        let room = (length - 2 * MARGIN - THUMB).max(1) as i64;
        let range = self.maximum as i64 - self.minimum as i64;
        let done = (place - MARGIN - THUMB / 2) as i64;
        self.clamped(self.minimum + ((2 * range * done + room).div_euclid(2 * room)) as i32)
    }

    fn thumb(&self, area: &Rect, style: u32) -> Rect {
        let is_vertical = style & style::VERTICAL != 0;
        let length = if is_vertical {
            area.height()
        } else {
            area.width()
        };
        let start = self.place_of(self.position, length) - THUMB / 2;
        let depth = Self::depth(style);
        match is_vertical {
            true => Rect::sized(depth, start, THUMB_DEPTH, THUMB),
            false => Rect::sized(start, depth, THUMB, THUMB_DEPTH),
        }
    }

    /// The line, always as if it were horizontal: that is how Windows gives it.
    fn channel(&self, area: &Rect, style: u32) -> Rect {
        let length = match style & style::VERTICAL {
            0 => area.width(),
            _ => area.height(),
        };
        let top = Self::depth(style) + 6;
        Rect::new(MARGIN, top, length - MARGIN, top + 4)
    }

    fn has_auto_ticks(&self, style: u32) -> bool {
        style & style::AUTO_TICKS != 0 && self.frequency > 0
    }

    /// How many marks there are in between. With the automatic ones there can be a great many.
    fn tick_count(&self, style: u32) -> usize {
        if !self.has_auto_ticks(style) {
            return self.ticks.len();
        }
        let range = self.maximum as i64 - self.minimum as i64;
        ((range - 1).max(0) / self.frequency as i64) as usize
    }

    fn tick(&self, style: u32, at: usize) -> Option<i32> {
        if !self.has_auto_ticks(style) {
            return self.ticks.get(at).copied();
        }
        let is_there = at < self.tick_count(style);
        is_there.then(|| (self.minimum as i64 + (at as i64 + 1) * self.frequency as i64) as i32)
    }

    /// What is answered about a mark. For the automatic ones, Windows says where they would be if
    /// they went one by one.
    fn told_tick(&self, style: u32, at: usize) -> Option<i32> {
        let real = self.tick(style, at)?;
        match self.has_auto_ticks(style) {
            true => Some((self.minimum as i64 + at as i64 + 1) as i32),
            false => Some(real),
        }
    }
}

/// Notifies the window that contains it.
fn tell(window: u64, what: i32, position: i32) {
    let message = match style_of(window) & style::VERTICAL {
        0 => wm::HORIZONTAL_SCROLL,
        _ => wm::VERTICAL_SCROLL,
    };
    send(parent_of(window), message, pack(what, position), window);
}

fn go(window: u64, position: i32, what: i32) {
    let Some(slider) = state::<Slider>(window) else {
        return;
    };
    let old = slider.position;
    slider.position = slider.clamped(position);
    if slider.position != old {
        redraw(window);
    }
    let told = match what {
        what::THUMB_POSITION | what::THUMB_TRACK => slider.position,
        _ => 0,
    };
    tell(window, what, told);
}

/// Places the texts at the ends.
fn place_buddies(window: u64) {
    let Some(slider) = state::<Slider>(window) else {
        return;
    };
    let is_vertical = style_of(window) & style::VERTICAL != 0;
    let around = crate::base::place_in(window, parent_of(window));
    for (at, buddy) in slider.buddies.into_iter().enumerate() {
        if buddy == 0 {
            continue;
        }
        let size = crate::base::place_in(buddy, parent_of(window));
        let (width, height) = (size.width(), size.height());
        let x = match (is_vertical, at) {
            (true, _) => (around.left + around.right - width) / 2,
            (false, 0) => around.left - width,
            (false, _) => around.right,
        };
        let y = match (is_vertical, at) {
            (false, _) => (around.top + around.bottom - height) / 2,
            (true, 0) => around.top - height,
            (true, _) => around.bottom,
        };
        crate::base::place(buddy, &Rect::sized(x, y, width, height));
    }
}

const REPEAT: u64 = 1;

impl Control for Slider {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            minimum: 0,
            maximum: 100,
            position: 0,
            page: None,
            line: 1,
            frequency: 1,
            ticks: Vec::new(),
            selection: (0, 0),
            thumb_length: THUMB_DEPTH,
            buddies: [0; 2],
            dragging: None,
            paging: None,
            is_hot: false,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(slider) = state::<Self>(window) else {
            return 0;
        };
        let style = style_of(window);
        let area = client(window);
        let is_vertical = style & style::VERTICAL != 0;
        // What counts of a point is its position along the line.
        let (along, length) = match is_vertical {
            true => (high(l), area.height()),
            false => (low(l), area.width()),
        };
        let mut result = 0;
        match message {
            tbm::POSITION => return slider.position as u64,
            tbm::MINIMUM => return slider.minimum as u64,
            tbm::MAXIMUM => return slider.maximum as u64,
            tbm::PAGE => return slider.page() as u64,
            tbm::LINE => return slider.line as u64,
            tbm::SELECTION_START => return slider.selection.0 as u64,
            tbm::SELECTION_END => return slider.selection.1 as u64,
            tbm::THUMB_LENGTH => return slider.thumb_length as u64,
            tbm::BUDDY => return slider.buddies[(w == 0) as usize],
            tbm::SET_POSITION => slider.position = slider.clamped(l as i32),
            tbm::SET_RANGE => {
                (slider.minimum, slider.maximum) = (low(l), high(l));
                slider.position = slider.clamped(slider.position);
                slider.ticks.clear();
            }
            tbm::SET_MINIMUM => {
                slider.minimum = l as i32;
                slider.position = slider.clamped(slider.position);
            }
            tbm::SET_MAXIMUM => {
                slider.maximum = l as i32;
                slider.position = slider.clamped(slider.position);
            }
            tbm::GET_TICK => {
                let tick = slider.told_tick(style, w as usize);
                return tick.map_or(u64::MAX, |tick| tick as u64);
            }
            tbm::SET_TICK => {
                let tick = l as i32;
                if tick < slider.minimum || tick > slider.maximum {
                    return 0;
                }
                if !slider.ticks.contains(&tick) && tick != slider.minimum && tick != slider.maximum
                {
                    slider.ticks.push(tick);
                    slider.ticks.sort_unstable();
                }
                result = 1;
            }
            tbm::CLEAR_TICKS => {
                slider.ticks.clear();
                slider.frequency = 0;
            }
            tbm::TICK_PLACE => {
                let tick = slider.told_tick(style, w as usize);
                let place = tick.map(|tick| slider.place_of(tick, length));
                return place.map_or(u64::MAX, |place| place as u64);
            }
            tbm::TICK_COUNT => {
                return match style & style::NO_TICKS {
                    0 => slider.tick_count(style) as u64 + 2,
                    _ => 0,
                };
            }
            tbm::SET_FREQUENCY => slider.frequency = w as i32,
            tbm::SET_PAGE => {
                result = slider.page() as u64;
                slider.page = Some(l as i32).filter(|&page| page >= 0);
                return result;
            }
            tbm::SET_LINE => {
                return core::mem::replace(&mut slider.line, (l as i32).max(1)) as u64;
            }
            tbm::SET_SELECTION => slider.selection = (low(l), high(l)),
            tbm::SET_SELECTION_START => slider.selection.0 = l as i32,
            tbm::SET_SELECTION_END => slider.selection.1 = l as i32,
            tbm::CLEAR_SELECTION => slider.selection = (0, 0),
            tbm::SET_THUMB => slider.thumb_length = w as i32,
            tbm::THUMB_RECT | tbm::CHANNEL_RECT => {
                let found = match message {
                    tbm::THUMB_RECT => slider.thumb(&area, style),
                    _ => slider.channel(&area, style),
                };
                // SAFETY: it is a `RECT`, according to the message.
                unsafe { *(l as *mut Rect) = found };
                return 0;
            }
            tbm::SET_BUDDY => {
                let old = core::mem::replace(&mut slider.buddies[(w == 0) as usize], l);
                place_buddies(window);
                return old;
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 1;
                return ARROWS;
            }
            wm::KEY_DOWN => {
                let (position, line, page) = (slider.position, slider.line, slider.page());
                let (to, what) = match w {
                    key::LEFT | key::UP => (position.saturating_sub(line), what::LINE_UP),
                    key::RIGHT | key::DOWN => (position.saturating_add(line), what::LINE_DOWN),
                    key::PAGE_UP => (position.saturating_sub(page), what::PAGE_UP),
                    key::PAGE_DOWN => (position.saturating_add(page), what::PAGE_DOWN),
                    key::HOME => (slider.minimum, what::TOP),
                    key::END => (slider.maximum, what::BOTTOM),
                    _ => return shared(window, message, w, l),
                };
                go(window, to, what);
                return 0;
            }
            wm::KEY_UP => {
                if (key::PAGE_UP..=key::DOWN).contains(&w) {
                    tell(window, what::END, 0);
                }
                return 0;
            }
            wm::WHEEL => {
                let to = slider.position.saturating_sub(wheel_lines(w) * slider.line);
                let to = slider.clamped(to);
                go(window, to, what::THUMB_POSITION);
                tell(window, what::END, 0);
                return 0;
            }
            wm::LEFT_DOWN => {
                const FIRST_MS: u32 = 400;
                let center = slider.place_of(slider.position, length);
                let thumb = slider.thumb(&area, style);
                let on_thumb = crate::base::contains(&thumb, low(l), high(l));
                match on_thumb {
                    true => slider.dragging = Some(along - center),
                    false => slider.paging = Some(along > center),
                }
                // SAFETY: no llevan punteros.
                unsafe {
                    SetFocus(window);
                    SetCapture(window);
                    if !on_thumb {
                        SetTimer(window, REPEAT, FIRST_MS, 0);
                    }
                }
                redraw(window);
                if !on_thumb {
                    turn_page(window);
                }
                return 0;
            }
            wm::TIMER => {
                const NEXT_MS: u32 = 60;
                // SAFETY: no lleva punteros.
                unsafe { SetTimer(window, REPEAT, NEXT_MS, 0) };
                turn_page(window);
                return 0;
            }
            wm::MOUSE_MOVE => {
                if let Some(offset) = slider.dragging {
                    let to = slider.position_at(along - offset, length);
                    if to != slider.position {
                        go(window, to, what::THUMB_TRACK);
                    }
                    return 0;
                }
                let is_hot = crate::base::contains(&slider.thumb(&area, style), low(l), high(l));
                if slider.is_hot != is_hot {
                    slider.is_hot = is_hot;
                    crate::base::watch_leave(window);
                    redraw(window);
                }
                return 0;
            }
            wm::MOUSE_LEAVE => slider.is_hot = false,
            wm::LEFT_UP => {
                let was_dragging = slider.dragging.take().is_some();
                let was_paging = slider.paging.take().is_some();
                if !was_dragging && !was_paging {
                    return 0;
                }
                let position = slider.position;
                // SAFETY: no llevan punteros.
                unsafe {
                    KillTimer(window, REPEAT);
                    ReleaseCapture();
                }
                notify(window, nm::RELEASED);
                if was_dragging {
                    tell(window, what::THUMB_POSITION, position);
                }
                tell(window, what::END, 0);
            }
            wm::CAPTURE_CHANGED => {
                (slider.dragging, slider.paging) = (None, None);
                // SAFETY: no lleva punteros.
                unsafe { KillTimer(window, REPEAT) };
            }
            wm::SET_FOCUS | wm::KILL_FOCUS | wm::ENABLE => {}
            wm::SIZE => place_buddies(window),
            wm::ERASE_BACKGROUND => return 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, 0, |context, area, _| draw(window, context, area));
                return 0;
            }
            _ => return shared(window, message, w, l),
        }
        redraw(window);
        result
    }
}

/// Jumps towards where the mouse is, without going past it.
fn turn_page(window: u64) {
    let Some(slider) = state::<Slider>(window) else {
        return;
    };
    let Some(forward) = slider.paging else {
        return;
    };
    let area = client(window);
    let at = crate::base::pointer_in(window);
    let (along, length) = match style_of(window) & style::VERTICAL {
        0 => (at.x, area.width()),
        _ => (at.y, area.height()),
    };
    let target = slider.position_at(along, length);
    let (to, what) = match forward {
        true => (slider.position + slider.page(), what::PAGE_DOWN),
        false => (slider.position - slider.page(), what::PAGE_UP),
    };
    let is_done = match forward {
        true => slider.position >= target,
        false => slider.position <= target,
    };
    if !is_done || slider.clamped(to) == slider.position {
        go(window, to, what);
    }
}

fn draw(window: u64, context: u64, area: &Rect) {
    const RAIL: u32 = 0xEA_E7E7;
    const RAIL_BORDER: u32 = 0xD6_D6D6;
    const TICK: u32 = 0xC4_C4C4;
    const PRESSED: u32 = 0xCC_CCCC;
    let Some(slider) = state::<Slider>(window) else {
        return;
    };
    parent_back(window, context, area);
    let style = style_of(window);
    let is_vertical = style & style::VERTICAL != 0;
    // Rotates what is drawn if it goes from top to bottom.
    let turned = |area: Rect| match is_vertical {
        true => Rect::new(area.top, area.left, area.bottom, area.right),
        false => area,
    };
    let channel = turned(slider.channel(area, style));
    fill(context, &channel, RAIL);
    frame(context, &channel, RAIL_BORDER);
    let length = if is_vertical {
        area.height()
    } else {
        area.width()
    };
    if style & style::SELECTION != 0 && slider.selection.1 > slider.selection.0 {
        let along = [slider.selection.0, slider.selection.1].map(|at| slider.place_of(at, length));
        let flat = slider.channel(area, style);
        let part = Rect::new(along[0], flat.top + 1, along[1], flat.bottom - 1);
        fill(context, &turned(part), theme::ACCENT);
    }
    if style & style::NO_TICKS == 0 {
        let depth = Slider::depth(style);
        let ends = [(slider.minimum, 4), (slider.maximum, 4)];
        // If there is more than one per pixel, there is no need to draw them all.
        let count = slider.tick_count(style);
        let step = (count / length.max(1) as usize).max(1);
        let inner = (0..count).step_by(step);
        let inner = inner.filter_map(|at| Some((slider.tick(style, at)?, 3)));
        for (tick, size) in ends.into_iter().chain(inner) {
            let along = slider.place_of(tick, length);
            if style & style::TOP == 0 || style & style::BOTH != 0 {
                let line = Rect::sized(along, depth + THUMB_DEPTH + 2, 1, size);
                fill(context, &turned(line), TICK);
            }
            if style & (style::TOP | style::BOTH) != 0 {
                let line = Rect::sized(along, depth - 2 - size, 1, size);
                fill(context, &turned(line), TICK);
            }
        }
    }
    if style & style::NO_THUMB == 0 {
        let color = if !is_enabled(window) || slider.dragging.is_some() {
            PRESSED
        } else if slider.is_hot {
            0x17_1717
        } else {
            theme::ACCENT
        };
        fill(context, &slider.thumb(area, style), color);
    }
    if has_focus(window) {
        focus(context, area);
    }
}
