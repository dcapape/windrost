//! `ReBarWindow32`: bands with one control each, in rows.
//!
//! The bands change width with the mouse, but are not moved from one row to another.

use crate::base::{
    Control, Header as Notice, client, contains, dispatch, give_text, nm, notify, notify_with,
    parent_of, place, place_in, read_text, redraw, send, set_style, shared, state, style_of,
    wants_wide,
};
use crate::draw::{
    DEFAULT_COLOR, Direction, chevron, fill, format, measure, measuring, paint, parent_back, text,
    theme,
};
use crate::images::{ImageList_Draw, size_of_images};
use crate::native::*;
use crate::toolbar::style as common;
use alloc::vec::Vec;

mod style {
    pub const VARIABLE: u32 = 0x200;
    pub const BORDERS: u32 = 0x400;
}

mod band {
    pub const BREAK: u32 = 0x1;
    pub const FIXED: u32 = 0x2;
    pub const HIDDEN: u32 = 0x8;
    pub const VARIABLE_HEIGHT: u32 = 0x40;
    pub const GRIP_ALWAYS: u32 = 0x80;
    pub const NO_GRIP: u32 = 0x100;
    pub const CHEVRON: u32 = 0x200;
    pub const HIDE_TITLE: u32 = 0x400;
}

mod mask {
    pub const STYLE: u32 = 0x1;
    pub const COLORS: u32 = 0x2;
    pub const TEXT: u32 = 0x4;
    pub const IMAGE: u32 = 0x8;
    pub const CHILD: u32 = 0x10;
    pub const CHILD_SIZE: u32 = 0x20;
    pub const SIZE: u32 = 0x40;
    pub const BACKGROUND: u32 = 0x80;
    pub const ID: u32 = 0x100;
    pub const IDEAL: u32 = 0x200;
    pub const DATA: u32 = 0x400;
    pub const HEADER: u32 = 0x800;
}

mod rb {
    pub const INSERT_A: u32 = 0x401;
    pub const DELETE: u32 = 0x402;
    pub const BAR: u32 = 0x403;
    pub const SET_BAR: u32 = 0x404;
    pub const SET_BAND_A: u32 = 0x406;
    pub const SET_PARENT: u32 = 0x407;
    pub const HIT_TEST: u32 = 0x408;
    pub const RECT: u32 = 0x409;
    pub const INSERT_W: u32 = 0x40A;
    pub const SET_BAND_W: u32 = 0x40B;
    pub const COUNT: u32 = 0x40C;
    pub const ROWS: u32 = 0x40D;
    pub const ROW_HEIGHT: u32 = 0x40E;
    pub const TO_INDEX: u32 = 0x410;
    pub const TIPS: u32 = 0x411;
    pub const SET_TIPS: u32 = 0x412;
    pub const SET_BACK_COLOR: u32 = 0x413;
    pub const BACK_COLOR: u32 = 0x414;
    pub const SET_TEXT_COLOR: u32 = 0x415;
    pub const TEXT_COLOR: u32 = 0x416;
    pub const SIZE_TO: u32 = 0x417;
    pub const HEIGHT: u32 = 0x41B;
    pub const BAND_W: u32 = 0x41C;
    pub const BAND_A: u32 = 0x41D;
    pub const MINIMIZE: u32 = 0x41E;
    pub const MAXIMIZE: u32 = 0x41F;
    pub const BORDERS: u32 = 0x422;
    pub const SHOW: u32 = 0x423;
    pub const MOVE: u32 = 0x427;
    pub const PUSH_CHEVRON: u32 = 0x42B;
    pub const SET_WIDTH: u32 = 0x42C;
}

mod rbn {
    pub const HEIGHT_CHANGED: i32 = -831;
    pub const LAYOUT_CHANGED: i32 = -833;
    pub const BEGIN_DRAG: i32 = -835;
    pub const END_DRAG: i32 = -836;
    pub const DELETING: i32 = -837;
    pub const DELETED: i32 = -838;
    pub const CHILD_SIZE: i32 = -839;
    pub const CHEVRON: i32 = -841;
}

/// `REBARBANDINFO`. The end part is not in all versions.
#[repr(C)]
struct Raw {
    size: u32,
    mask: u32,
    style: u32,
    fore: u32,
    back: u32,
    text: u64,
    room: u32,
    image: i32,
    child: u64,
    least: [u32; 2],
    width: u32,
    bitmap: u64,
    id: u32,
    height: u32,
    most: u32,
    step: u32,
    ideal: u32,
    data: u64,
    header: u32,
}

#[derive(Clone, Default)]
struct Band {
    style: u32,
    colors: [u32; 2],
    text: Vec<u16>,
    image: i32,
    child: u64,
    least: Point,
    width: i32,
    bitmap: u64,
    id: u32,
    height: i32,
    most: i32,
    step: i32,
    ideal: i32,
    data: u64,
    header: Option<i32>,
    area: Rect,
    row: i32,
    /// The space taken by what goes in front of the control.
    before: i32,
    has_grip: bool,
    has_chevron: bool,
}

pub struct Bands {
    bands: Vec<Band>,
    rows: Vec<i32>,
    font: u64,
    images: u64,
    is_wide: bool,
    back: u32,
    text_color: u32,
    tips: u64,
    target: u64,
    is_placing: bool,
    /// The band being dragged, and the distance from the mouse to its edge.
    drag: Option<(usize, i32)>,
    height: i32,
}

/// Lines between two bands and between two rows.
const GAP: i32 = 4;
const ROW_GAP: i32 = 2;
const GRIP: i32 = 9;
const CHEVRON: i32 = 10;

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Bands>(window, message, w, l) }
}

fn bar<'a>(window: u64) -> Option<&'a mut Bands> {
    state::<Bands>(window)
}

/// Notifies something about a band. `NMREBAR`.
fn tell(window: u64, code: i32, at: usize) -> u64 {
    #[repr(C)]
    struct Told {
        header: Notice,
        mask: u32,
        band: u32,
        style: u32,
        id: u32,
        data: u64,
    }
    const EVERYTHING: u32 = 7;
    let Some(found) = bar(window) else {
        return 0;
    };
    let mut told = Told {
        header: Notice::default(),
        mask: 0,
        band: at as u32,
        style: 0,
        id: 0,
        data: 0,
    };
    if let Some(band) = found.bands.get(at) {
        told.mask = EVERYTHING;
        (told.style, told.id, told.data) = (band.style, band.id, band.data);
    }
    notify_with(window, code, &mut told)
}

impl Bands {
    /// Measures what goes in front of each control and distributes the bands in rows.
    fn arrange(&mut self, window: u64) {
        let style = style_of(window);
        let has_borders = style & style::BORDERS != 0;
        let (edge, gap) = if has_borders { (2, GAP) } else { (0, 0) };
        let width = client(window).right;
        let shown = |band: &Band| band.style & band::HIDDEN == 0;
        let count = self.bands.iter().filter(|band| shown(band)).count();
        let image = size_of_images(self.images).map_or(0, |size| size.0);
        for band in &mut self.bands {
            band.has_grip = band.style & band::NO_GRIP == 0
                && band.style & band::FIXED == 0
                && (count > 1 || band.style & band::GRIP_ALWAYS != 0);
            let mut before = if band.has_grip { GRIP } else { 0 };
            if band.style & band::HIDE_TITLE == 0 {
                if band.image >= 0 && image > 0 {
                    before += image + 4;
                }
                if !band.text.is_empty() {
                    before += measuring(self.font, |context| measure(context, &band.text).x) + 6;
                }
            }
            band.before = band.header.unwrap_or(before);
        }
        self.rows.clear();
        let mut start = 0;
        let mut y = 0;
        while start < self.bands.len() {
            // Those that fit with their minimum width.
            let mut end = start;
            let mut used = edge;
            let mut has_any = false;
            while let Some(band) = self.bands.get(end) {
                if shown(band) {
                    let least = band.least.x + band.before;
                    let breaks = band.style & band::BREAK != 0;
                    if has_any && (breaks || used + least > width) {
                        break;
                    }
                    used += least + gap;
                    has_any = true;
                }
                end += 1;
            }
            if has_any {
                let row = self.rows.len() as i32;
                let height = self.arrange_row(start..end, (edge, gap), width, (row, y));
                self.rows.push(height);
                y += height + if has_borders { ROW_GAP } else { 0 };
            }
            start = end;
        }
        let gaps = if has_borders { ROW_GAP } else { 0 };
        self.height = (y - gaps).max(0);
        if style & style::VARIABLE == 0 {
            // Without that option, all rows are as high as the highest.
            let tallest = self.rows.iter().copied().max().unwrap_or(0);
            for band in &mut self.bands {
                let top = band.row * (tallest + gaps);
                (band.area.top, band.area.bottom) = (top, top + tallest);
            }
            self.rows.fill(tallest);
            let count = self.rows.len() as i32;
            self.height = (count * (tallest + gaps) - gaps).max(0);
        }
    }

    /// Distributes the width of a row. Returns its height.
    fn arrange_row(
        &mut self,
        range: core::ops::Range<usize>,
        (edge, gap): (i32, i32),
        width: i32,
        (row, y): (i32, i32),
    ) -> i32 {
        let bands: Vec<&mut Band> = self.bands[range]
            .iter_mut()
            .filter(|band| band.style & band::HIDDEN == 0)
            .collect();
        let least = |band: &Band| band.least.x + band.before;
        let mut widths: Vec<i32> = bands
            .iter()
            .map(|band| band.width.max(least(band)))
            .collect();
        let gaps = gap * (bands.len() as i32 - 1);
        let mut free = width - edge - gaps - widths.iter().sum::<i32>();
        if free > 0 {
            // What is left over is for the last one that can grow. If none can, for the last one,
            // which always reaches the end.
            let grows = bands.iter().rposition(|band| band.style & band::FIXED == 0);
            if let Some(at) = grows.or(bands.len().checked_sub(1)) {
                widths[at] += free;
            }
        }
        for (own, band) in widths.iter_mut().zip(&bands).rev() {
            if free >= 0 {
                break;
            }
            let less = (-free).min(*own - least(band));
            *own -= less;
            free += less;
        }
        let height = bands
            .iter()
            .map(|band| match band.style & band::VARIABLE_HEIGHT {
                0 => band.least.y,
                _ => band.height.max(band.least.y),
            })
            .max()
            .unwrap_or(0);
        let mut x = edge;
        for (band, width) in bands.into_iter().zip(widths) {
            band.area = Rect::sized(x, y, width, height);
            band.row = row;
            let free = width - band.before;
            band.has_chevron =
                band.style & band::CHEVRON != 0 && band.ideal > 0 && free < band.ideal;
            x += width + gap;
        }
        height
    }

    fn chevron_of(&self, band: &Band) -> Rect {
        Rect {
            left: band.area.right - CHEVRON,
            ..band.area
        }
    }
}

/// Recalculates the bands, places their controls and adjusts the height of the bar.
fn update(window: u64) {
    let Some(found) = bar(window) else {
        return;
    };
    if found.is_placing {
        return;
    }
    found.is_placing = true;
    let old = found.height;
    let style = style_of(window);
    if style & common::NO_RESIZE == 0 {
        fit(window);
    }
    let Some(found) = bar(window) else {
        return;
    };
    found.arrange(window);
    let height = found.height;
    if style & common::NO_RESIZE == 0 && client(window).bottom != height {
        fit(window);
    }
    let count = bar(window).map_or(0, |bar| bar.bands.len());
    for at in 0..count {
        place_child(window, at);
    }
    let Some(found) = bar(window) else {
        return;
    };
    found.is_placing = false;
    redraw(window);
    if old != height {
        notify(window, rbn::HEIGHT_CHANGED);
    }
}

/// It is placed on its side of the window that contains it.
fn fit(window: u64) {
    let style = style_of(window);
    let parent = parent_of(window);
    let outside = client(parent);
    let now = place_in(window, parent);
    let height = bar(window).map_or(0, |bar| bar.height);
    // The size of its own borders.
    let borders = now.height() - client(window).bottom;
    let mut area = Rect {
        bottom: now.top + height + borders,
        ..now
    };
    if style & common::NO_ALIGN == 0 {
        (area.left, area.right) = (0, outside.right);
        let top = match style & common::BOTTOM {
            common::TOP => 0,
            common::BOTTOM => outside.bottom - area.height(),
            _ => area.top,
        };
        area = Rect::sized(0, top, area.width(), area.height());
    }
    if area != now {
        place(window, &area);
    }
}

fn place_child(window: u64, at: usize) {
    // `NMREBARCHILDSIZE`.
    #[repr(C)]
    struct ChildSize {
        header: Notice,
        band: u32,
        id: u32,
        child: Rect,
        band_area: Rect,
    }
    let Some(band) = bar(window).and_then(|bar| bar.bands.get(at)) else {
        return;
    };
    let child = band.child;
    if child == 0 {
        return;
    }
    if band.style & band::HIDDEN != 0 {
        // SAFETY: it is the band's window.
        unsafe { ShowWindow(child, 0) };
        return;
    }
    let area = band.area;
    let wanted = match band.style & band::VARIABLE_HEIGHT {
        0 => band.least.y,
        _ => area.height(),
    };
    let height = wanted.min(area.height());
    let right = area.right - if band.has_chevron { CHEVRON } else { 0 };
    let left = (area.left + band.before).min(right);
    let top = area.top + (area.height() - height) / 2;
    let mut told = ChildSize {
        header: Notice::default(),
        band: at as u32,
        id: band.id,
        child: Rect::new(left, top, right, top + height),
        band_area: area,
    };
    notify_with(window, rbn::CHILD_SIZE, &mut told);
    if place_in(child, window) != told.child {
        place(child, &told.child);
    }
    // SAFETY: it is the band's window.
    unsafe { ShowWindow(child, 8) };
}

/// The size of the structure if it has the heights, which are not in the oldest one.
const WITH_HEIGHTS: u32 = core::mem::offset_of!(Raw, step) as u32 + 4;

unsafe fn read(band: &mut Band, raw: &Raw, is_narrow: bool) {
    const WITH_HEADER: u32 = core::mem::offset_of!(Raw, header) as u32 + 4;
    let given = raw.mask;
    if given & mask::STYLE != 0 {
        band.style = raw.style;
    }
    if given & mask::COLORS != 0 {
        band.colors = [raw.fore, raw.back];
    }
    if given & mask::TEXT != 0 {
        band.text = unsafe { read_text(raw.text, is_narrow) };
    }
    if given & mask::IMAGE != 0 {
        band.image = raw.image;
    }
    if given & mask::CHILD != 0 {
        band.child = raw.child;
    }
    if given & mask::CHILD_SIZE != 0 {
        band.least = Point {
            x: raw.least[0] as i32,
            y: raw.least[1] as i32,
        };
        let is_variable = (raw.style | band.style) & band::VARIABLE_HEIGHT != 0;
        if is_variable && raw.size >= WITH_HEIGHTS {
            (band.height, band.most) = (raw.height as i32, raw.most as i32);
            band.step = raw.step as i32;
        }
    }
    if given & mask::SIZE != 0 {
        band.width = raw.width as i32;
    }
    if given & mask::BACKGROUND != 0 {
        band.bitmap = raw.bitmap;
    }
    if given & mask::ID != 0 {
        band.id = raw.id;
    }
    if given & mask::IDEAL != 0 {
        band.ideal = raw.ideal as i32;
    }
    if given & mask::DATA != 0 {
        band.data = raw.data;
    }
    if given & mask::HEADER != 0 && raw.size >= WITH_HEADER {
        band.header = Some(raw.header as i32);
    }
}

unsafe fn give(band: &Band, raw: &mut Raw, is_narrow: bool) {
    let wanted = raw.mask;
    if wanted & mask::STYLE != 0 {
        raw.style = band.style;
    }
    if wanted & mask::COLORS != 0 {
        [raw.fore, raw.back] = band.colors;
    }
    if wanted & mask::TEXT != 0 {
        unsafe { give_text(&band.text, raw.text, raw.room as i32, is_narrow) };
    }
    if wanted & mask::IMAGE != 0 {
        raw.image = band.image;
    }
    if wanted & mask::CHILD != 0 {
        raw.child = band.child;
    }
    if wanted & mask::CHILD_SIZE != 0 {
        raw.least = [band.least.x as u32, band.least.y as u32];
        if raw.size >= WITH_HEIGHTS {
            (raw.height, raw.most) = (band.height as u32, band.most as u32);
            raw.step = band.step as u32;
        }
    }
    if wanted & mask::SIZE != 0 {
        raw.width = band.width as u32;
    }
    if wanted & mask::BACKGROUND != 0 {
        raw.bitmap = band.bitmap;
    }
    if wanted & mask::ID != 0 {
        raw.id = band.id;
    }
    if wanted & mask::IDEAL != 0 {
        raw.ideal = band.ideal as u32;
    }
    if wanted & mask::DATA != 0 {
        raw.data = band.data;
    }
    if wanted & mask::HEADER != 0 {
        raw.header = band.before as u32;
    }
}

/// Leaves a band with a given width, at the expense of those in its row.
fn set_width(window: u64, at: usize, width: i32) {
    let Some(found) = bar(window) else {
        return;
    };
    // The current widths become the requested ones.
    for band in &mut found.bands {
        if band.style & band::HIDDEN == 0 {
            band.width = band.area.width();
        }
    }
    if let Some(band) = found.bands.get_mut(at) {
        band.width = width;
    }
    update(window);
    notify(window, rbn::LAYOUT_CHANGED);
}

/// Part of a band at a point.
fn hit(window: u64, x: i32, y: i32) -> (Option<usize>, u32) {
    const NOWHERE: u32 = 1;
    const CAPTION: u32 = 2;
    const CLIENT: u32 = 3;
    const GRABBER: u32 = 4;
    const ON_CHEVRON: u32 = 8;
    let Some(found) = bar(window) else {
        return (None, NOWHERE);
    };
    let is_shown = |band: &Band| band.style & band::HIDDEN == 0;
    let Some(at) = found
        .bands
        .iter()
        .position(|band| is_shown(band) && contains(&band.area, x, y))
    else {
        return (None, NOWHERE);
    };
    let band = &found.bands[at];
    let part = if band.has_grip && x < band.area.left + GRIP {
        GRABBER
    } else if x < band.area.left + band.before {
        CAPTION
    } else if band.has_chevron && x >= band.area.right - CHEVRON {
        ON_CHEVRON
    } else {
        CLIENT
    };
    (Some(at), part)
}

fn push_chevron(window: u64, at: usize, data: u64) {
    // `NMREBARCHEVRON`.
    #[repr(C)]
    struct Pushed {
        header: Notice,
        band: u32,
        id: u32,
        band_data: u64,
        area: Rect,
        data: u64,
    }
    let Some(found) = bar(window) else {
        return;
    };
    let Some(band) = found.bands.get(at) else {
        return;
    };
    let mut pushed = Pushed {
        header: Notice::default(),
        band: at as u32,
        id: band.id,
        band_data: band.data,
        area: found.chevron_of(band),
        data,
    };
    notify_with(window, rbn::CHEVRON, &mut pushed);
}

fn draw(window: u64, context: u64, whole: &Rect) {
    let Some(found) = bar(window) else {
        return;
    };
    match found.back {
        DEFAULT_COLOR => parent_back(window, context, whole),
        color => fill(context, whole, color),
    }
    let has_borders = style_of(window) & style::BORDERS != 0;
    for band in &found.bands {
        if band.style & band::HIDDEN != 0 {
            continue;
        }
        let area = band.area;
        if has_borders && area.left > GAP {
            let x = area.left - GAP / 2;
            let line = Rect::new(x, area.top + 2, x + 1, area.bottom - 2);
            fill(context, &line, theme::edge());
        }
        let mut x = area.left;
        if band.has_grip {
            // Dots, every other one.
            for y in (area.top + 4..area.bottom - 4).step_by(4) {
                fill(context, &Rect::sized(x + 2, y, 2, 2), theme::border());
            }
            x += GRIP;
        }
        if band.style & band::HIDE_TITLE == 0 {
            if band.image >= 0
                && let Some((width, height)) = size_of_images(found.images)
            {
                let y = (area.top + area.bottom - height) / 2;
                ImageList_Draw(found.images, band.image, context, x, y, 1);
                x += width + 4;
            }
            let color = match (band.colors[0], found.text_color) {
                (0 | DEFAULT_COLOR, DEFAULT_COLOR) => theme::text(),
                (0 | DEFAULT_COLOR, color) => color,
                (color, _) => color,
            };
            let space = Rect::new(x, area.top, area.left + band.before, area.bottom);
            text(context, &band.text, &space, format::LINE, color);
        }
        if band.has_chevron {
            let place = found.chevron_of(band);
            chevron(context, &place, Direction::Right, 2, theme::text());
        }
    }
}

impl Control for Bands {
    fn new(window: u64, creation: &Creation) -> Self {
        Self {
            bands: Vec::new(),
            rows: Vec::new(),
            font: 0,
            images: 0,
            is_wide: wants_wide(window, creation.parent),
            back: DEFAULT_COLOR,
            text_color: DEFAULT_COLOR,
            tips: 0,
            target: 0,
            is_placing: false,
            drag: None,
            height: 0,
        }
    }

    fn created(window: u64) {
        let mut style = style_of(window);
        if style & common::BOTTOM == 0 {
            style |= common::TOP;
        }
        set_style(window, style);
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { handle(window, message, w, l) }
    }
}

unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = bar(window) else {
        return 0;
    };
    let at = w as usize;
    unsafe {
        match message {
            wm::CREATE => 0,
            wm::NOTIFY_FORMAT => {
                const NARROW: u64 = 1;
                const WIDE: u64 = 2;
                if found.is_wide { WIDE } else { NARROW }
            }
            wm::SET_UNICODE => core::mem::replace(&mut found.is_wide, w != 0) as u64,
            wm::GET_UNICODE => found.is_wide as u64,
            // What the controls say is for the program.
            wm::NOTIFY | wm::COMMAND | wm::DRAW_ITEM | wm::MEASURE_ITEM => {
                let target = if found.target != 0 {
                    found.target
                } else {
                    parent_of(window)
                };
                send(target, message, w, l)
            }
            wm::SIZE | wm::STYLE_CHANGED => {
                update(window);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                update(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, found.font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }
            wm::SET_CURSOR => {
                const GRABBER: u32 = 4;
                const SIDEWAYS: u64 = 32644;
                let pointer = crate::base::pointer_in(window);
                if hit(window, pointer.x, pointer.y).1 == GRABBER {
                    SetCursor(LoadCursorW(0, SIDEWAYS));
                    return 1;
                }
                DefWindowProcW(window, message, w, l)
            }
            wm::LEFT_DOWN => {
                const GRABBER: u32 = 4;
                const ON_CHEVRON: u32 = 8;
                let (x, y) = (low(l), high(l));
                match hit(window, x, y) {
                    (Some(at), GRABBER) if tell(window, rbn::BEGIN_DRAG, at) == 0 => {
                        if let Some(band) = found.bands.get(at) {
                            found.drag = Some((at, x - band.area.left));
                            SetCapture(window);
                        }
                    }
                    (Some(at), ON_CHEVRON) => push_chevron(window, at, 0),
                    _ => {}
                }
                0
            }
            wm::MOUSE_MOVE => {
                let Some((at, from)) = found.drag else {
                    return 0;
                };
                // The edge with the one on its left moves.
                let row = found.bands[at].row;
                let before = found.bands[..at]
                    .iter()
                    .rposition(|band| band.row == row && band.style & band::HIDDEN == 0);
                if let Some(before) = before {
                    let change = low(l) - from - found.bands[at].area.left;
                    if change != 0 {
                        let least = found.bands[before].least.x + found.bands[before].before;
                        let old = found.bands[before].area.width();
                        let new = (old + change).max(least);
                        for band in &mut found.bands {
                            if band.row == row {
                                band.width = band.area.width();
                            }
                        }
                        found.bands[before].width = new;
                        found.bands[at].width -= new - old;
                        update(window);
                    }
                }
                0
            }
            wm::LEFT_UP => {
                if let Some((at, _)) = found.drag.take() {
                    ReleaseCapture();
                    notify(window, rbn::LAYOUT_CHANGED);
                    tell(window, rbn::END_DRAG, at);
                }
                notify(window, nm::RELEASED);
                0
            }

            wm::CAPTURE_CHANGED => {
                found.drag = None;
                0
            }

            rb::INSERT_A | rb::INSERT_W => {
                found.drag = None;
                let mut band = Band {
                    image: -1,
                    colors: [DEFAULT_COLOR; 2],
                    ..Band::default()
                };
                read(&mut band, &*(l as *const Raw), message == rb::INSERT_A);
                let child = band.child;
                let at = at.min(found.bands.len());
                found.bands.insert(at, band);
                if child != 0 && parent_of(child) != window {
                    SetParent(child, window);
                }
                update(window);
                1
            }
            rb::DELETE => {
                if at >= found.bands.len() {
                    return 0;
                }
                tell(window, rbn::DELETING, at);
                // The program may have removed bands on being notified.
                let Some(found) = bar(window).filter(|bar| at < bar.bands.len()) else {
                    return 0;
                };
                found.drag = None;
                let band = found.bands.remove(at);
                if band.child != 0 {
                    ShowWindow(band.child, 0);
                }
                #[repr(C)]
                struct Told {
                    header: Notice,
                    mask: u32,
                    band: u32,
                    style: u32,
                    id: u32,
                    data: u64,
                }
                let mut told = Told {
                    header: Notice::default(),
                    mask: 7,
                    band: u32::MAX,
                    style: band.style,
                    id: band.id,
                    data: band.data,
                };
                notify_with(window, rbn::DELETED, &mut told);
                update(window);
                1
            }
            rb::SET_BAND_A | rb::SET_BAND_W => {
                let Some(band) = found.bands.get_mut(at) else {
                    return 0;
                };
                let old = band.child;
                read(band, &*(l as *const Raw), message == rb::SET_BAND_A);
                let new = band.child;
                if new != old && new != 0 && parent_of(new) != window {
                    SetParent(new, window);
                }
                update(window);
                1
            }
            rb::BAND_A | rb::BAND_W => match found.bands.get(at) {
                Some(band) => {
                    give(band, &mut *(l as *mut Raw), message == rb::BAND_A);
                    1
                }
                None => 0,
            },
            rb::COUNT => found.bands.len() as u64,
            rb::ROWS => found.rows.len() as u64,
            rb::ROW_HEIGHT => {
                let row = found.bands.get(at).map_or(0, |band| band.row);
                found.rows.get(row as usize).copied().unwrap_or(0) as u64
            }
            rb::HEIGHT => found.height as u64,
            rb::TO_INDEX => {
                let at = found.bands.iter().position(|band| band.id == w as u32);
                at.map_or(u64::MAX, |at| at as u64)
            }
            rb::RECT => match found.bands.get(at) {
                Some(band) => {
                    *(l as *mut Rect) = band.area;
                    1
                }
                None => 0,
            },
            rb::HIT_TEST => {
                // `RBHITTESTINFO`.
                #[repr(C)]
                struct HitTest {
                    at: Point,
                    flags: u32,
                    band: i32,
                }
                let test = &mut *(l as *mut HitTest);
                let (at, part) = hit(window, test.at.x, test.at.y);
                (test.band, test.flags) = (at.map_or(-1, |at| at as i32), part);
                test.band as i64 as u64
            }
            rb::BAR | rb::SET_BAR => {
                // `REBARINFO`.
                #[repr(C)]
                struct Info {
                    size: u32,
                    mask: u32,
                    images: u64,
                }
                const IMAGES: u32 = 1;
                let info = &mut *(l as *mut Info);
                if message == rb::BAR {
                    (info.mask, info.images) = (IMAGES, found.images);
                } else if info.mask & IMAGES != 0 {
                    found.images = info.images;
                    update(window);
                }
                1
            }
            rb::SHOW => {
                let Some(band) = found.bands.get_mut(at) else {
                    return 0;
                };
                match l {
                    0 => band.style |= band::HIDDEN,
                    _ => band.style &= !band::HIDDEN,
                }
                update(window);
                1
            }
            rb::MOVE => {
                let to = l as usize;
                if at >= found.bands.len() || to >= found.bands.len() {
                    return 0;
                }
                found.drag = None;
                let band = found.bands.remove(at);
                found.bands.insert(to, band);
                update(window);
                1
            }
            rb::MINIMIZE => {
                set_width(window, at, 0);
                0
            }
            rb::MAXIMIZE => {
                let Some(band) = found.bands.get(at) else {
                    return 0;
                };
                let ideal = match l {
                    0 => 0,
                    _ => band.ideal + band.before,
                };
                let width = if ideal > 0 {
                    ideal
                } else {
                    client(window).right
                };
                set_width(window, at, width);
                0
            }
            rb::SET_WIDTH => {
                set_width(window, at, l as i32);
                1
            }
            rb::BORDERS => {
                let before = found.bands.get(at).map_or(0, |band| band.before);
                *(l as *mut Rect) = Rect::new(before, 0, 0, 0);
                0
            }
            rb::SIZE_TO => {
                place(window, &*(l as *const Rect));
                1
            }
            rb::PUSH_CHEVRON => {
                push_chevron(window, at, l);
                0
            }
            rb::SET_PARENT => core::mem::replace(&mut found.target, w),
            rb::TIPS => found.tips,
            rb::SET_TIPS => {
                found.tips = w;
                0
            }
            rb::BACK_COLOR => found.back as u64,
            rb::TEXT_COLOR => found.text_color as u64,
            rb::SET_BACK_COLOR => {
                redraw(window);
                core::mem::replace(&mut found.back, l as u32) as u64
            }
            rb::SET_TEXT_COLOR => {
                redraw(window);
                core::mem::replace(&mut found.text_color, l as u32) as u64
            }
            _ => shared(window, message, w, l),
        }
    }
}
