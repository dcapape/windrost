//! `SysTabControl32`: tabs, in one or several rows, at the top, at the bottom or at the sides.
//!
//! The vertical ones are placed as if they were the top or bottom ones, with width and height
//! swapped, and are turned around when shown.

use crate::arrows;
use crate::base::{
    Control, Header as Notice, client, contains, create, dispatch, give_text, has_focus, id_of,
    is_enabled, nm, notify, notify_with, parent_of, place, read_text, redraw, send, set_style,
    shared, state, style_of, wants_wide, watch_leave,
};
use crate::draw::{
    clipped, fill, focus, format, frame, item_state, line_height, measure, measuring, paint,
    parent_back, prefix_of, text, theme, without_prefix,
};
use crate::images::{ImageList_Draw, ild, size_of_images};
use crate::native::*;
use crate::tip;
use alloc::vec::Vec;

mod style {
    pub const BOTTOM: u32 = 0x2;
    pub const FLAT: u32 = 0x8;
    pub const ICON_LEFT: u32 = 0x10;
    pub const LABEL_LEFT: u32 = 0x20;
    pub const TRACK: u32 = 0x40;
    pub const VERTICAL: u32 = 0x80;
    pub const BUTTONS: u32 = 0x100;
    pub const MANY_ROWS: u32 = 0x200;
    pub const FIXED: u32 = 0x400;
    pub const RAGGED: u32 = 0x800;
    pub const FOCUS_ON_CLICK: u32 = 0x1000;
    pub const OWNER_DRAWN: u32 = 0x2000;
    pub const TIPS: u32 = 0x4000;
    pub const FOCUS_NEVER: u32 = 0x8000;
}

mod tcm {
    pub const IMAGES: u32 = 0x1302;
    pub const SET_IMAGES: u32 = 0x1303;
    pub const COUNT: u32 = 0x1304;
    pub const ITEM_A: u32 = 0x1305;
    pub const SET_ITEM_A: u32 = 0x1306;
    pub const INSERT_A: u32 = 0x1307;
    pub const DELETE: u32 = 0x1308;
    pub const DELETE_ALL: u32 = 0x1309;
    pub const RECT: u32 = 0x130A;
    pub const CURRENT: u32 = 0x130B;
    pub const SET_CURRENT: u32 = 0x130C;
    pub const HIT_TEST: u32 = 0x130D;
    pub const SET_EXTRA: u32 = 0x130E;
    pub const ADJUST: u32 = 0x1328;
    pub const SET_SIZE: u32 = 0x1329;
    pub const REMOVE_IMAGE: u32 = 0x132A;
    pub const SET_PADDING: u32 = 0x132B;
    pub const ROWS: u32 = 0x132C;
    pub const TIPS: u32 = 0x132D;
    pub const SET_TIPS: u32 = 0x132E;
    pub const FOCUS: u32 = 0x132F;
    pub const SET_FOCUS: u32 = 0x1330;
    pub const SET_LEAST: u32 = 0x1331;
    pub const DESELECT: u32 = 0x1332;
    pub const HIGHLIGHT: u32 = 0x1333;
    pub const SET_EXTENDED: u32 = 0x1334;
    pub const EXTENDED: u32 = 0x1335;
    pub const ITEM_W: u32 = 0x133C;
    pub const SET_ITEM_W: u32 = 0x133D;
    pub const INSERT_W: u32 = 0x133E;
}

mod tcn {
    pub const KEY_DOWN: i32 = -550;
    pub const CHANGED: i32 = -551;
    pub const CHANGING: i32 = -552;
    pub const FOCUS_CHANGED: i32 = -554;
}

mod mask {
    pub const TEXT: u32 = 1;
    pub const IMAGE: u32 = 2;
    pub const DATA: u32 = 8;
    pub const STATE: u32 = 0x10;
}

/// `TCITEM`. The program's data goes after it, and may not measure eight bytes.
#[repr(C)]
struct Raw {
    mask: u32,
    state: u32,
    state_mask: u32,
    text: u64,
    room: i32,
    image: i32,
    data: u64,
}

struct Item {
    text: Vec<u16>,
    image: i32,
    state: u32,
    data: Vec<u8>,
    padding: i32,
    /// Position not counting the scroll.
    area: Rect,
    row: i32,
}

pub struct Tabs {
    items: Vec<Item>,
    current: i32,
    focus: i32,
    hot: i32,
    font: u64,
    images: u64,
    is_wide: bool,
    padding: i32,
    /// Height and width requested by the program.
    asked: Point,
    least: i32,
    rows: i32,
    /// In which place each row is, from the top.
    order: Vec<i32>,
    extra: usize,
    extended: u32,
    tips: u64,
    owns_tips: bool,
    is_vertical: bool,
    /// The arrows, and how many tabs are left out on the left.
    arrows: u64,
    first: i32,
}

/// Swaps horizontal and vertical.
fn turned(area: Rect) -> Rect {
    Rect::new(area.top, area.left, area.bottom, area.right)
}

/// Between the image and the name.
const IMAGE_GAP: i32 = 6;
const EDGE: i32 = 2;
const BUTTON_GAP: i32 = 3;

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Tabs>(window, message, w, l) }
}

fn tabs<'a>(window: u64) -> Option<&'a mut Tabs> {
    state::<Tabs>(window)
}

impl Tabs {
    fn height(&self) -> i32 {
        const MARGIN: i32 = 5;
        const IMAGE_MARGIN: i32 = 4;
        if self.asked.y > 0 {
            return self.asked.y;
        }
        let image = size_of_images(self.images).map_or(0, |size| size.1);
        (line_height(self.font) + MARGIN).max(image + IMAGE_MARGIN)
    }

    fn natural_width(&self, item: &Item, style: u32) -> i32 {
        /// Characters that fit, at least.
        const LEAST: i32 = 6;
        const FIXED: i32 = 96;
        if style & style::FIXED != 0 {
            return if self.asked.x > 0 {
                self.asked.x
            } else {
                FIXED
            };
        }
        let text = without_prefix(&item.text);
        let mut width = measuring(self.font, |context| measure(context, &text).x);
        if item.image >= 0
            && let Some((image, _)) = size_of_images(self.images)
        {
            width += image + IMAGE_GAP;
        }
        let least = if self.least >= 0 {
            self.least
        } else {
            LEAST * crate::draw::average_width(self.font) + 12
        };
        (width + 2 * item.padding).max(least)
    }

    /// Places the tabs. With several rows, that of the selected one is the closest to the page.
    fn arrange(&mut self, window: u64) {
        let style = style_of(window);
        self.is_vertical = style & style::VERTICAL != 0;
        let area = match self.is_vertical {
            true => turned(client(window)),
            false => client(window),
        };
        let height = self.height();
        let gap = if style & style::BUTTONS != 0 {
            BUTTON_GAP
        } else {
            0
        };
        let widths: Vec<i32> = self
            .items
            .iter()
            .map(|item| self.natural_width(item, style))
            .collect();
        let limit = area.right - EDGE;
        let has_rows = style & style::MANY_ROWS != 0;
        let (mut x, mut row) = (EDGE, 0);
        let mut starts = Vec::new();
        for (at, (item, width)) in self.items.iter_mut().zip(widths).enumerate() {
            if has_rows && x > EDGE && x + width > limit {
                row += 1;
                x = EDGE;
            }
            if x == EDGE {
                starts.push(at);
            }
            item.row = row;
            item.area = Rect::new(x, 0, x + width, height);
            x += width + gap;
        }
        self.rows = if self.items.is_empty() { 0 } else { row + 1 };
        if has_rows {
            self.balance(&mut starts, gap);
        }
        let is_spread = self.rows > 1 && style & (style::RAGGED | style::FIXED) == 0;
        if is_spread {
            for (at, &start) in starts.iter().enumerate() {
                let end = starts.get(at + 1).copied().unwrap_or(self.items.len());
                let row = &mut self.items[start..end];
                let used = row.last().map_or(0, |item| item.area.right);
                let count = row.len() as i32;
                let extra = (limit - used).max(0);
                let mut shift = 0;
                for (at, item) in (0..).zip(row) {
                    let own = extra / count + (at < extra % count) as i32;
                    item.area.left += shift;
                    shift += own;
                    item.area.right += shift;
                }
            }
        }
        let rows = self.rows.max(1);
        let chosen = usize::try_from(self.current)
            .ok()
            .and_then(|at| self.items.get(at))
            .map_or(rows - 1, |item| item.row);
        let is_bottom = style & style::BOTTOM != 0;
        if self.order.len() != rows as usize {
            self.order = (0..rows).collect();
        }
        if style & style::BUTTONS == 0 {
            // The row of the selected one becomes the last, and those it had below move up.
            let old = self.order[chosen as usize];
            for place in &mut self.order {
                *place -= (*place > old) as i32;
            }
            self.order[chosen as usize] = rows - 1;
        }
        for item in &mut self.items {
            let position = self.order[item.row as usize];
            let top = match is_bottom {
                true => area.bottom - EDGE - (position + 1) * height,
                false => EDGE + position * height,
            };
            (item.area.top, item.area.bottom) = (top, top + height);
        }
        self.set_arrows(window, !has_rows && !self.is_vertical, limit);
        self.update_tips(window);
    }

    /// Moves tabs from the second-to-last row to the last as long as it evens them out.
    fn balance(&mut self, starts: &mut [usize], gap: i32) {
        let [.., before, last] = starts else {
            return;
        };
        while *last > *before + 1 {
            let moved = self.items[*last - 1].area;
            let width = moved.width() + gap;
            let old = moved.right - EDGE;
            let end = self.items.last().map_or(0, |item| item.area.right);
            if end - EDGE + width >= old {
                return;
            }
            *last -= 1;
            let row = self.items[*last + 1].row;
            for item in &mut self.items[*last + 1..] {
                item.area.left += width;
                item.area.right += width;
            }
            let item = &mut self.items[*last];
            item.row = row;
            item.area = Rect::new(EDGE, 0, EDGE + moved.width(), moved.bottom);
        }
    }

    /// Arrows to reach those that do not fit in one row.
    fn set_arrows(&mut self, window: u64, can_need: bool, limit: i32) {
        const SIZE: Point = Point { x: 32, y: 17 };
        const HORIZONTAL: u32 = 0x40;
        let used = self.items.last().map_or(0, |item| item.area.right);
        if !can_need || used <= limit {
            self.first = 0;
            if self.arrows != 0 {
                // SAFETY: it is a window from here.
                unsafe { ShowWindow(self.arrows, 0) };
            }
            return;
        }
        let area = client(window);
        // The most that needs to be scrolled.
        let free = area.right - 43;
        let hidden = |first: &Item| used - (first.area.left - EDGE) > free;
        let most = self.items.iter().take_while(|item| hidden(item)).count() as i32;
        self.first = self.first.min(most);
        if self.arrows == 0 {
            let style = ws::CHILD | HORIZONTAL;
            self.arrows = create(
                "msctls_updown32",
                &[],
                (0, style),
                Rect::default(),
                window,
                1,
            );
        }
        let first_row = self.items.first().map_or(0, |item| item.area.bottom);
        let target = Rect::sized(area.right - SIZE.x, first_row - SIZE.y, SIZE.x, SIZE.y);
        place(self.arrows, &target);
        send(self.arrows, arrows::udm::SET_RANGE_32, 0, most as u64);
        send(
            self.arrows,
            arrows::udm::SET_POSITION_32,
            0,
            self.first as u64,
        );
        // SAFETY: it is a window from here.
        unsafe { ShowWindow(self.arrows, 8) };
    }

    fn shift(&self) -> i32 {
        let first = self.items.get(self.first as usize);
        match self.first {
            0 => 0,
            _ => first.map_or(0, |item| item.area.left - EDGE),
        }
    }

    fn area_of(&self, at: i32) -> Option<Rect> {
        let item = self.items.get(usize::try_from(at).ok()?)?;
        if self.is_vertical {
            return Some(turned(item.area));
        }
        let shift = self.shift();
        Some(Rect {
            left: item.area.left - shift,
            right: item.area.right - shift,
            ..item.area
        })
    }

    fn at(&self, x: i32, y: i32) -> i32 {
        (0..self.items.len() as i32)
            .find(|&at| self.area_of(at).is_some_and(|area| contains(&area, x, y)))
            .unwrap_or(-1)
    }

    /// Height of all the rows.
    fn band(&self) -> i32 {
        self.rows * self.height()
    }

    fn update_tips(&self, window: u64) {
        if self.tips == 0 || !self.owns_tips {
            return;
        }
        for at in 0..self.items.len() as i32 {
            if let Some(area) = self.area_of(at) {
                tip::set_area(self.tips, window, at as u64, &area);
            }
        }
    }

    unsafe fn read(&mut self, item: &mut Item, raw: *const Raw, is_narrow: bool) {
        unsafe {
            let given = &*raw;
            if given.mask & mask::TEXT != 0 {
                item.text = read_text(given.text, is_narrow);
            }
            if given.mask & mask::IMAGE != 0 {
                item.image = given.image;
            }
            if given.mask & mask::STATE != 0 {
                item.state = item.state & !given.state_mask | given.state & given.state_mask;
            }
            if given.mask & mask::DATA != 0 {
                let data = (&raw const (*raw).data).cast::<u8>();
                item.data = core::slice::from_raw_parts(data, self.extra).to_vec();
            }
        }
    }
}

/// Changes the selected one without notifying. Returns the previous one.
fn set_current(window: u64, at: i32) -> i32 {
    let Some(found) = tabs(window) else {
        return -1;
    };
    let old = found.current;
    if at >= found.items.len() as i32 || at < -1 {
        return -1;
    }
    found.current = at;
    found.focus = at;
    if old != at {
        found.arrange(window);
        show(window, at);
        redraw(window);
    }
    old
}

/// Scrolls until a tab is visible.
fn show(window: u64, at: i32) {
    /// Space left for the arrows.
    const ARROWS: i32 = 42;
    let Some(found) = tabs(window) else {
        return;
    };
    if at < 0 || found.arrows == 0 || style_of(found.arrows) & ws::VISIBLE == 0 {
        return;
    }
    let limit = client(window).right - ARROWS;
    found.first = found.first.min(at);
    while found.first < at && found.area_of(at).is_some_and(|area| area.right > limit) {
        found.first += 1;
    }
    found.arrange(window);
}

/// Changes the selected one as if the user requested it: the program can refuse.
fn choose(window: u64, at: i32) -> bool {
    if notify(window, tcn::CHANGING) != 0 {
        return false;
    }
    set_current(window, at);
    notify(window, tcn::CHANGED);
    true
}

fn take_focus(window: u64) {
    if style_of(window) & style::FOCUS_NEVER == 0 {
        // SAFETY: it is a window that exists.
        unsafe { SetFocus(window) };
    }
}

fn key_down(window: u64, w: u64) {
    // `NMTCKEYDOWN`, which has no padding.
    #[repr(C)]
    struct Pressed {
        header: Notice,
        key: [u16; 3],
    }
    let mut pressed = Pressed {
        header: Notice::default(),
        key: [w as u16, 0, 0],
    };
    notify_with(window, tcn::KEY_DOWN, &mut pressed);
    let Some(found) = tabs(window) else {
        return;
    };
    let last = found.items.len() as i32 - 1;
    let now = match style_of(window) & style::BUTTONS {
        0 => found.current,
        _ => found.focus,
    };
    let (previous, next, before, after) = match found.is_vertical {
        true => (key::UP, key::DOWN, key::LEFT, key::RIGHT),
        false => (key::LEFT, key::RIGHT, key::UP, key::DOWN),
    };
    let to = match w {
        _ if w == previous => now - 1,
        _ if w == next => now + 1,
        key::HOME => 0,
        key::END => last,
        _ if (w == before || w == after) && found.rows > 1 => {
            // The one that falls in the adjacent row.
            let Some(area) = found.area_of(now) else {
                return;
            };
            let sign = if w == before { -1 } else { 1 };
            let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
            match found.is_vertical {
                true => found.at(x + sign * area.width(), y),
                false => found.at(x, y + sign * area.height()),
            }
        }
        key::SPACE | key::RETURN if now != found.current => {
            choose(window, now);
            return;
        }
        _ => return,
    };
    if to < 0 || to > last || to == now {
        return;
    }
    if style_of(window) & style::BUTTONS != 0 {
        found.focus = to;
        redraw(window);
        notify(window, tcn::FOCUS_CHANGED);
    } else {
        choose(window, to);
    }
}

fn left_down(window: u64, x: i32, y: i32) {
    let Some(found) = tabs(window) else {
        return;
    };
    let at = found.at(x, y);
    let is_current = at == found.current;
    let style = style_of(window);
    if at >= 0 {
        if is_current || style & style::FOCUS_ON_CLICK != 0 {
            take_focus(window);
        }
        if !is_current {
            choose(window, at);
        }
    }
    notify(window, nm::CLICK);
}

fn move_hot(window: u64, at: i32) {
    if let Some(found) = tabs(window)
        && found.hot != at
    {
        found.hot = at;
        redraw(window);
        if at >= 0 {
            watch_leave(window);
        }
    }
}

// Dibujo.

fn draw(window: u64, context: u64, whole: &Rect) {
    let Some(found) = tabs(window) else {
        return;
    };
    let style = style_of(window);
    parent_back(window, context, whole);
    let has_buttons = style & style::BUTTONS != 0;
    let band = found.band() + if found.rows > 0 { EDGE } else { 0 };
    if !has_buttons {
        let page = match (found.is_vertical, style & style::BOTTOM) {
            (false, 0) => Rect::new(0, band, whole.right, whole.bottom),
            (false, _) => Rect::new(0, 0, whole.right, whole.bottom - band),
            (true, 0) => Rect::new(band, 0, whole.right, whole.bottom),
            (true, _) => Rect::new(0, 0, whole.right - band, whole.bottom),
        };
        fill(context, &page, theme::window());
        frame(context, &page, theme::edge());
    }
    // The selected one, last: it covers those at its sides.
    let count = found.items.len() as i32;
    let mut order: Vec<i32> = (0..count).filter(|&at| at != found.current).collect();
    if (0..count).contains(&found.current) {
        order.push(found.current);
    }
    for at in order {
        draw_tab(window, context, at, style, whole);
    }
}

fn draw_tab(window: u64, context: u64, at: i32, style: u32, whole: &Rect) {
    let Some(found) = tabs(window) else {
        return;
    };
    let Some(mut area) = found.area_of(at) else {
        return;
    };
    if area.right <= 0 || area.left >= whole.right {
        return;
    }
    let is_current = at == found.current;
    let is_vertical = found.is_vertical;
    if is_vertical {
        area = turned(area);
    }
    let has_buttons = style & style::BUTTONS != 0;
    let is_bottom = style & style::BOTTOM != 0;
    if is_current && !has_buttons {
        // It sticks out and joins the page.
        (area.left, area.right) = (area.left - EDGE, area.right + EDGE);
        match is_bottom {
            true => (area.top, area.bottom) = (area.top - 1, area.bottom + EDGE),
            false => (area.top, area.bottom) = (area.top - EDGE, area.bottom + 1),
        }
    }
    let seen = if is_vertical { turned(area) } else { area };
    if style & style::OWNER_DRAWN != 0 {
        owner_draw(window, context, at, is_current, seen);
        return;
    }
    if !is_vertical {
        paint_tab(window, context, at, style, area);
        return;
    }
    // It is drawn as if it were one of the top ones and rotated: on the left it reads upwards and
    // on the right, downwards.
    let flat = Rect::sized(0, 0, area.width(), area.height());
    let upright = style & !(style::BOTTOM | style::VERTICAL);
    let pixels = crate::images::rendered(&flat, found.font, |context| {
        paint_tab(window, context, at, upright, flat);
    });
    let (length, thickness) = (flat.right, flat.bottom);
    let mut out = Vec::with_capacity(pixels.len());
    for y in 0..length {
        for x in 0..thickness {
            let (along, across) = match is_bottom {
                false => (length - 1 - y, x),
                true => (y, thickness - 1 - x),
            };
            out.push(pixels[(across * length + along) as usize]);
        }
    }
    crate::images::blit(context, &seen, &out, thickness, length, 255);
    // The images are not rotated.
    let Some(found) = tabs(window) else {
        return;
    };
    let item = &found.items[at as usize];
    if item.image >= 0
        && let Some((width, height)) = size_of_images(found.images)
    {
        let start = image_start(window, at, &flat, style);
        let y = match is_bottom {
            false => seen.bottom - start - width,
            true => seen.top + start,
        } + (width - height) / 2;
        let x = (seen.left + seen.right - width) / 2;
        ImageList_Draw(found.images, item.image, context, x, y, ild::TRANSPARENT);
    }
}

/// The space taken by the image and the name.
fn used_width(found: &Tabs, item: &Item, context: u64) -> i32 {
    let image = match item.image {
        at if at >= 0 => size_of_images(found.images),
        _ => None,
    };
    let width = measure(context, &without_prefix(&item.text)).x;
    width + image.map_or(0, |(width, _)| width + IMAGE_GAP)
}

/// Where the contents of a tab start, along it.
fn image_start(window: u64, at: i32, area: &Rect, style: u32) -> i32 {
    let Some(found) = tabs(window) else {
        return 0;
    };
    let item = &found.items[at as usize];
    let is_left = style & style::FIXED != 0 && style & (style::LABEL_LEFT | style::ICON_LEFT) != 0;
    match is_left {
        true => area.left + item.padding,
        false => {
            let used = measuring(found.font, |context| used_width(found, item, context));
            (area.left + area.right - used) / 2
        }
    }
}

/// Draws a tab horizontally.
fn paint_tab(window: u64, context: u64, at: i32, style: u32, area: Rect) {
    let Some(found) = tabs(window) else {
        return;
    };
    let item = &found.items[at as usize];
    let is_current = at == found.current;
    let has_buttons = style & style::BUTTONS != 0;
    let is_bottom = style & style::BOTTOM != 0;
    let is_hot = found.hot == at && !is_current;
    let is_lit = item.state & 3 != 0;
    let (back, edge) = match (is_current, is_hot || is_lit) {
        (true, _) if has_buttons => (theme::pressed(), theme::accent()),
        (true, _) => (theme::window(), theme::edge()),
        (_, true) => (theme::hot(), theme::hot_border()),
        _ if has_buttons && style & style::FLAT != 0 => (theme::face(), theme::face()),
        _ if has_buttons => (theme::button(), theme::button_border()),
        _ => (theme::face(), theme::edge()),
    };
    let mut shape = area;
    if !is_current && !has_buttons && !found.is_vertical {
        // The lines of two neighbors go one on top of the other.
        shape.right += (at + 1 < found.items.len() as i32) as i32;
    }
    fill(context, &shape, back);
    frame(context, &shape, edge);
    if is_current && !has_buttons {
        let joint = match is_bottom {
            true => Rect::new(area.left + 1, area.top, area.right - 1, area.top + 1),
            false => Rect::new(area.left + 1, area.bottom - 1, area.right - 1, area.bottom),
        };
        fill(context, &joint, theme::window());
    }
    let mut x = image_start(window, at, &area, style);
    if item.image >= 0
        && let Some((image_width, height)) = size_of_images(found.images)
    {
        if !found.is_vertical {
            let y = (area.top + area.bottom - height) / 2;
            ImageList_Draw(found.images, item.image, context, x, y, ild::TRANSPARENT);
        }
        x += image_width + IMAGE_GAP;
    }
    let space = Rect::new(x, area.top, area.right - 2, area.bottom);
    let color = match is_enabled(window) {
        true => theme::text(),
        false => theme::text_disabled(),
    };
    let options = format::ONE_LINE | format::MIDDLE;
    let hidden = if prefix_of(&item.text).is_some() {
        format::HIDE_PREFIX
    } else {
        0
    };
    clipped(context, &area, || {
        text(context, &item.text, &space, options | hidden, color)
    });
    let has_mark = if has_buttons {
        at == found.focus
    } else {
        is_current
    };
    if has_mark && has_focus(window) {
        let mark = Rect::new(area.left + 3, area.top + 3, area.right - 3, area.bottom - 3);
        focus(context, &mark);
    }
}

fn owner_draw(window: u64, context: u64, at: i32, is_current: bool, area: Rect) {
    const TAB: u32 = 101;
    let Some(item) = tabs(window).and_then(|tabs| tabs.items.get(at as usize)) else {
        return;
    };
    let mut data = [0u8; 8];
    let known = item.data.len().min(data.len());
    data[..known].copy_from_slice(&item.data[..known]);
    let id = id_of(window);
    let mut drawing = crate::status::DrawItem {
        kind: TAB,
        id: id as u32,
        item: at as u32,
        action: 1,
        state: if is_current { item_state::SELECTED } else { 0 },
        window,
        context,
        area,
        data: u64::from_le_bytes(data),
    };
    // SAFETY: what is saved is restored right here.
    unsafe {
        let saved = SaveDC(context);
        send(
            parent_of(window),
            wm::DRAW_ITEM,
            id,
            &raw mut drawing as u64,
        );
        RestoreDC(context, saved);
    }
}

impl Control for Tabs {
    fn new(window: u64, creation: &Creation) -> Self {
        const PADDING: i32 = 6;
        const DATA: usize = 8;
        Self {
            items: Vec::new(),
            current: -1,
            focus: -1,
            hot: -1,
            font: 0,
            images: 0,
            is_wide: wants_wide(window, creation.parent),
            padding: PADDING,
            asked: Point::default(),
            least: -1,
            rows: 0,
            order: Vec::new(),
            extra: DATA,
            extended: 0,
            tips: 0,
            owns_tips: false,
            is_vertical: false,
            arrows: 0,
            first: 0,
        }
    }

    fn created(window: u64) {
        let mut style = style_of(window) | ws::CLIP_SIBLINGS | style::TRACK;
        if style & style::VERTICAL != 0 {
            style |= style::MANY_ROWS;
        }
        set_style(window, style);
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { handle(window, message, w, l) }
    }
}

unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = tabs(window) else {
        return 0;
    };
    let index = w as i32;
    unsafe {
        match message {
            wm::CREATE => {
                if style_of(window) & style::TIPS != 0 {
                    found.tips = tip::create_for(window);
                    found.owns_tips = true;
                }
                0
            }
            wm::DESTROY => {
                if found.owns_tips {
                    DestroyWindow(found.tips);
                }
                0
            }
            wm::NOTIFY_FORMAT => {
                const NARROW: u64 = 1;
                const WIDE: u64 = 2;
                const AGAIN: u64 = 4;
                if l == AGAIN {
                    found.is_wide = wants_wide(window, parent_of(window));
                }
                if found.is_wide { WIDE } else { NARROW }
            }
            wm::SET_UNICODE => core::mem::replace(&mut found.is_wide, w != 0) as u64,
            wm::GET_UNICODE => found.is_wide as u64,
            // Tooltips ask for the text through here.
            wm::NOTIFY | wm::COMMAND => send(parent_of(window), message, w, l),
            wm::HORIZONTAL_SCROLL if l == found.arrows => {
                found.first = send(found.arrows, arrows::udm::GET_POSITION_32, 0, 0) as i32;
                redraw(window);
                0
            }
            wm::SIZE | wm::STYLE_CHANGED => {
                found.arrange(window);
                redraw(window);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                found.arrange(window);
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::SET_FOCUS | wm::KILL_FOCUS => {
                redraw(window);
                0
            }
            wm::ENABLE => {
                redraw(window);
                0
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 1;
                const CHARACTERS: u64 = 0x80;
                ARROWS | CHARACTERS
            }
            wm::NC_HIT_TEST => {
                // Where there are no tabs, clicks are for whatever is underneath.
                const TRANSPARENT: u64 = -1i64 as u64;
                let at = crate::base::from_screen(window, low(l), high(l));
                let has_buttons = style_of(window) & style::BUTTONS != 0;
                match has_buttons && found.at(at.x, at.y) < 0 {
                    true => TRANSPARENT,
                    false => DefWindowProcW(window, message, w, l),
                }
            }
            wm::KEY_DOWN => {
                key_down(window, w);
                0
            }
            wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
                tip::relay(found.tips, window, message, w, l);
                left_down(window, low(l), high(l));
                0
            }
            wm::RIGHT_DOWN => {
                notify(window, nm::RIGHT_CLICK);
                DefWindowProcW(window, message, w, l)
            }
            wm::MOUSE_MOVE => {
                tip::relay(found.tips, window, message, w, l);
                let at = found.at(low(l), high(l));
                move_hot(window, at);
                0
            }
            wm::MOUSE_LEAVE => {
                move_hot(window, -1);
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, found.font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }

            tcm::COUNT => found.items.len() as u64,
            tcm::INSERT_A | tcm::INSERT_W => {
                let mut item = Item {
                    text: Vec::new(),
                    image: -1,
                    state: 0,
                    data: alloc::vec![0; found.extra],
                    padding: found.padding,
                    area: Rect::default(),
                    row: 0,
                };
                found.read(&mut item, l as *const Raw, message == tcm::INSERT_A);
                let at = (w as usize).min(found.items.len());
                found.items.insert(at, item);
                if found.items.len() == 1 {
                    (found.current, found.focus) = (0, 0);
                } else if at as i32 <= found.current {
                    found.current += 1;
                    found.focus = found.current;
                }
                if found.owns_tips {
                    tip::add(found.tips, window, found.items.len() as u64 - 1);
                }
                found.arrange(window);
                redraw(window);
                at as u64
            }
            tcm::SET_ITEM_A | tcm::SET_ITEM_W => {
                let Some(place) = found.items.get_mut(w as usize) else {
                    return 0;
                };
                let nothing = Item {
                    text: Vec::new(),
                    image: -1,
                    state: 0,
                    data: Vec::new(),
                    padding: 0,
                    area: Rect::default(),
                    row: 0,
                };
                let mut item = core::mem::replace(place, nothing);
                found.read(&mut item, l as *const Raw, message == tcm::SET_ITEM_A);
                found.items[w as usize] = item;
                found.arrange(window);
                redraw(window);
                1
            }
            tcm::ITEM_A | tcm::ITEM_W => {
                let Some(item) = found.items.get(w as usize) else {
                    return 0;
                };
                let raw = &mut *(l as *mut Raw);
                if raw.mask & mask::TEXT != 0 {
                    give_text(&item.text, raw.text, raw.room, message == tcm::ITEM_A);
                }
                if raw.mask & mask::IMAGE != 0 {
                    raw.image = item.image;
                }
                if raw.mask & mask::STATE != 0 {
                    raw.state = item.state & raw.state_mask;
                }
                if raw.mask & mask::DATA != 0 {
                    let target = (&raw mut raw.data).cast::<u8>();
                    target.copy_from_nonoverlapping(item.data.as_ptr(), item.data.len());
                }
                1
            }
            tcm::DELETE => {
                if w as usize >= found.items.len() {
                    return 0;
                }
                found.items.remove(w as usize);
                if index == found.current {
                    found.current = -1;
                } else if index < found.current {
                    found.current -= 1;
                }
                found.focus = found.current;
                found.hot = -1;
                if found.owns_tips {
                    tip::remove(found.tips, window, found.items.len() as u64);
                }
                found.arrange(window);
                redraw(window);
                1
            }
            tcm::DELETE_ALL => {
                if found.owns_tips {
                    for at in 0..found.items.len() as u64 {
                        tip::remove(found.tips, window, at);
                    }
                }
                found.items.clear();
                (found.current, found.focus, found.hot) = (-1, -1, -1);
                found.arrange(window);
                redraw(window);
                1
            }
            tcm::RECT => match found.area_of(index) {
                Some(area) => {
                    *(l as *mut Rect) = area;
                    1
                }
                None => 0,
            },
            tcm::CURRENT => found.current as i64 as u64,
            tcm::SET_CURRENT => set_current(window, index) as i64 as u64,
            tcm::FOCUS => found.focus as i64 as u64,
            tcm::SET_FOCUS => {
                if style_of(window) & style::BUTTONS != 0 {
                    found.focus = index;
                    redraw(window);
                } else if index != found.current {
                    choose(window, index);
                }
                0
            }
            tcm::HIT_TEST => {
                const NOWHERE: i32 = 1;
                const LABEL: i32 = 4;
                const ANYWHERE: i32 = 6;
                let test = &mut *(l as *mut [i32; 3]);
                let at = found.at(test[0], test[1]);
                test[2] = NOWHERE;
                if let Some(area) = found.area_of(at) {
                    let edge = found.items[at as usize].padding;
                    let (start, end, along) = match found.is_vertical {
                        true => (area.top, area.bottom, test[1]),
                        false => (area.left, area.right, test[0]),
                    };
                    let is_text = (start + edge..end - edge).contains(&along);
                    test[2] = if is_text { LABEL } else { ANYWHERE };
                }
                at as i64 as u64
            }
            tcm::ADJUST => {
                const MARGIN: i32 = 4;
                let area = &mut *(l as *mut Rect);
                let sign = if w != 0 { -1 } else { 1 };
                area.left += MARGIN * sign;
                area.right -= MARGIN * sign;
                area.top += MARGIN * sign;
                area.bottom -= MARGIN * sign;
                let band = found.band() * sign;
                match (found.is_vertical, style_of(window) & style::BOTTOM) {
                    (false, 0) => area.top += band,
                    (false, _) => area.bottom -= band,
                    (true, 0) => area.left += band,
                    (true, _) => area.right -= band,
                }
                0
            }
            tcm::SET_SIZE => {
                const FIXED: i32 = 96;
                let width = if found.asked.x > 0 {
                    found.asked.x
                } else {
                    FIXED
                };
                // The height it returns the first time is zero.
                let old = pack(width, found.asked.y);
                found.asked = Point {
                    x: low(l),
                    y: high(l),
                };
                found.arrange(window);
                redraw(window);
                old
            }
            tcm::SET_PADDING => {
                found.padding = low(l);
                0
            }
            tcm::SET_LEAST => {
                const LEAST: i32 = 48;
                let old = core::mem::replace(&mut found.least, l as i32);
                found.arrange(window);
                redraw(window);
                (if old < 0 { LEAST } else { old }) as u64
            }
            tcm::ROWS => found.rows as u64,
            tcm::IMAGES => found.images,
            tcm::SET_IMAGES => {
                let old = core::mem::replace(&mut found.images, l);
                found.arrange(window);
                redraw(window);
                old
            }
            tcm::REMOVE_IMAGE => {
                crate::images::ImageList_Remove(found.images, index);
                for item in &mut found.items {
                    match item.image.cmp(&index) {
                        core::cmp::Ordering::Equal => item.image = -1,
                        core::cmp::Ordering::Greater => item.image -= 1,
                        core::cmp::Ordering::Less => {}
                    }
                }
                redraw(window);
                0
            }
            tcm::SET_EXTRA => {
                if !found.items.is_empty() {
                    return 0;
                }
                found.extra = w as usize;
                1
            }
            tcm::TIPS => found.tips,
            tcm::SET_TIPS => {
                (found.tips, found.owns_tips) = (w, false);
                0
            }
            tcm::DESELECT => {
                for (at, item) in (0..).zip(&mut found.items) {
                    if w == 0 || at != found.current {
                        item.state &= !1;
                    }
                }
                if w == 0 {
                    found.current = -1;
                }
                redraw(window);
                0
            }
            tcm::HIGHLIGHT => {
                const LIT: u32 = 2;
                let Some(item) = found.items.get_mut(w as usize) else {
                    return 0;
                };
                match l as u16 {
                    0 => item.state &= !LIT,
                    _ => item.state |= LIT,
                }
                redraw(window);
                1
            }
            tcm::EXTENDED => found.extended as u64,
            tcm::SET_EXTENDED => {
                let mask = if w == 0 { u32::MAX } else { w as u32 };
                let old = found.extended;
                found.extended = old & !mask | l as u32 & mask;
                old as u64
            }
            _ => shared(window, message, w, l),
        }
    }
}
