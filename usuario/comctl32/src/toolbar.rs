//! `ToolbarWindow32`: buttons with a picture, with text or with both.

mod custom;
mod messages;

use crate::base::{
    Control, Given, Header as Notice, Mouse, client, contains, dispatch, is_enabled, is_pressed,
    nm, parent_of, place, redraw, send, set_style, state, style_of, wants_wide, watch_leave,
};
use crate::draw::{
    Custom, DEFAULT_COLOR, Direction, answer, chevron, clipped, fill, format, frame, item_state,
    line_height, measure, measuring, parent_back, stage, text, theme, without_prefix,
};
use crate::images::{ImageList_Draw, draw_disabled, ild, size_of_images};
use crate::native::*;
use crate::tip;
use alloc::vec::Vec;

pub mod style {
    pub const TIPS: u32 = 0x100;
    pub const WRAPS: u32 = 0x200;
    pub const ALT_DRAG: u32 = 0x400;
    pub const LIST: u32 = 0x1000;
    pub const CUSTOM_ERASE: u32 = 0x2000;
    pub const TRANSPARENT: u32 = 0x8000;
    /// The placement ones, shared with the status bar.
    pub const TOP: u32 = 0x1;
    pub const BOTTOM: u32 = 0x3;
    pub const NO_RESIZE: u32 = 0x4;
    pub const NO_ALIGN: u32 = 0x8;
    pub const ADJUSTABLE: u32 = 0x20;
    pub const NO_DIVIDER: u32 = 0x40;
    pub const VERTICAL: u32 = 0x80;
}

mod extended {
    pub const ARROWS: u32 = 0x1;
    pub const MIXED: u32 = 0x8;
    pub const HIDE_CLIPPED: u32 = 0x10;
}

mod kind {
    pub const SEPARATOR: u8 = 0x1;
    pub const CHECK: u8 = 0x2;
    pub const GROUP: u8 = 0x4;
    pub const DROPDOWN: u8 = 0x8;
    pub const AUTO_SIZE: u8 = 0x10;
    pub const NO_PREFIX: u8 = 0x20;
    pub const SHOW_TEXT: u8 = 0x40;
    pub const WHOLE_DROPDOWN: u8 = 0x80;
}

mod is {
    pub const CHECKED: u8 = 0x1;
    pub const PRESSED: u8 = 0x2;
    pub const ENABLED: u8 = 0x4;
    pub const HIDDEN: u8 = 0x8;
    pub const HALF: u8 = 0x10;
    pub const WRAP: u8 = 0x20;
    pub const MARKED: u8 = 0x80;
}

mod tbn {
    pub const BEGIN_DRAG: i32 = -701;
    pub const END_DRAG: i32 = -702;
    pub const DROPDOWN: i32 = -710;
    pub const HOT_CHANGING: i32 = -713;
    pub const DELETING: i32 = -715;
    /// Where there are two, the form ending in `A` and the one ending in `W`.
    pub const GET_INFO: [i32; 2] = [-716, -717];
    pub const GET_TIP: [i32; 2] = [-718, -719];
}

/// The space taken by the arrow of the buttons that open a menu.
const ARROW: i32 = 15;
const WHOLE_ARROW: i32 = 9;
const SEPARATOR: i32 = 8;
/// Between the picture and the text beside it.
const LIST_GAP: i32 = 4;
/// Above and below the buttons.
const DIVIDER: i32 = 2;

/// `TBBUTTON`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Raw {
    image: i32,
    command: i32,
    state: u8,
    style: u8,
    reserved: [u8; 6],
    data: u64,
    text: i64,
}

/// `NMTOOLBAR`.
#[repr(C)]
#[derive(Default)]
struct Told {
    header: Notice,
    command: i32,
    button: Raw,
    count: i32,
    text: u64,
    area: Rect,
}

struct Button {
    image: i32,
    command: i32,
    state: u8,
    style: u8,
    data: u64,
    /// What the program gave: the number of a text of the bar or its own.
    given: i64,
    text: Option<Vec<u16>>,
    /// Width requested by the program.
    asked: i32,
    /// Width it gets, not counting those that match the others.
    own: i32,
    area: Rect,
}

pub struct Bar {
    buttons: Vec<Button>,
    strings: Vec<Vec<u16>>,
    /// Image lists: the normal ones, those for under the mouse, those of the disabled ones and
    /// those of the pressed ones. Each with the number carried by the buttons that use it.
    images: [Vec<(u32, u64)>; 4],
    /// Those added with `TB_ADDBITMAP`.
    bitmaps: u64,
    /// The ones that have been added with `TB_ADDBITMAP`, even if some could not be read.
    bitmap_count: i32,
    bitmap_size: Point,
    is_wide: bool,
    font: u64,
    target: u64,
    padding: Point,
    /// Minimum size requested by the program.
    asked: Point,
    width_limits: [i32; 2],
    size: Point,
    rows: i32,
    indent: i32,
    text_rows: i32,
    text_options: u32,
    extended: u32,
    hot: i32,
    pressed: i32,
    /// With the keyboard on the bar, the highlighted button does not change when the mouse leaves.
    keeps_hot: bool,
    tips: u64,
    owns_tips: bool,
    /// Extra space for the arrows, from the last time it was measured.
    arrow_room: Point,
    insert_mark: (i32, u32),
    mark_color: u32,
    /// On releasing a menu button only the click is reported.
    was_dropdown: bool,
    /// It is changing size on its own.
    is_sizing: bool,
    /// The last thing given to a tooltip.
    tip_text: Vec<u16>,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Bar>(window, message, w, l) }
}

fn bar<'a>(window: u64) -> Option<&'a mut Bar> {
    state::<Bar>(window)
}

impl Button {
    fn has(&self, style: u8) -> bool {
        self.style & style != 0
    }

    fn is(&self, state: u8) -> bool {
        self.state & state != 0
    }

    fn raw(&self) -> Raw {
        Raw {
            image: self.image,
            command: self.command,
            state: self.state,
            style: self.style,
            reserved: [0; 6],
            data: self.data,
            text: self.given,
        }
    }
}

impl Bar {
    /// Separators also count, as they serve as a gap for other controls.
    fn index_of(&self, command: i32) -> Option<usize> {
        self.buttons
            .iter()
            .position(|button| button.command == command)
    }

    fn at(&self, index: i32) -> Option<&Button> {
        self.buttons.get(usize::try_from(index).ok()?)
    }

    fn image_size(&self) -> Point {
        match self.images[0].first() {
            Some(&(_, images)) => {
                let (x, y) = size_of_images(images).unwrap_or_default();
                Point { x, y }
            }
            None => self.bitmap_size,
        }
    }

    /// The text of a button, if it has one.
    fn text_of(&self, button: &Button) -> Vec<u16> {
        if let Some(text) = &button.text {
            return text.clone();
        }
        let own = usize::try_from(button.given).ok();
        let shared = own.and_then(|at| self.strings.get(at));
        shared.cloned().unwrap_or_default()
    }

    /// The one written on the button: it may be only for the tooltip.
    fn shown_text(&self, button: &Button, style: u32) -> Vec<u16> {
        let is_mixed = self.extended & extended::MIXED != 0 && style & style::LIST != 0;
        if self.text_rows == 0 || is_mixed && !button.has(kind::SHOW_TEXT) {
            return Vec::new();
        }
        self.text_of(button)
    }

    fn has_text(&self, style: u32) -> bool {
        self.buttons
            .iter()
            .any(|button| !self.shown_text(button, style).is_empty())
    }

    /// The size of a button on its own.
    fn measure(&self, button: &Button, style: u32) -> i32 {
        /// The extra space left in those that fit their text.
        const LOOSE: i32 = 4;
        if button.asked > 0 {
            return button.asked;
        }
        if button.has(kind::SEPARATOR) {
            return if button.image > 0 {
                button.image
            } else {
                SEPARATOR
            };
        }
        let caption = self.shown_text(button, style);
        let clean = match button.has(kind::NO_PREFIX) {
            true => caption,
            false => without_prefix(&caption),
        };
        let words = measuring(self.font, |context| measure(context, &clean).x);
        let has_words = !clean.is_empty();
        // With `I_IMAGENONE` no space is left.
        let image = match button.image {
            -2 => 0,
            _ => self.image_size().x,
        };
        let is_mixed = self.extended & extended::MIXED != 0;
        let is_auto = button.has(kind::AUTO_SIZE) || is_mixed;
        let is_list = style & style::LIST != 0;
        let loose = match (has_words, is_auto) {
            (true, true) => LOOSE,
            (false, true) if is_list => {
                if is_mixed {
                    1
                } else {
                    LOOSE
                }
            }
            (false, false) if is_list => 20,
            _ => 0,
        };
        let content = if style & style::LIST != 0 {
            let gap = if image > 0 && has_words { LIST_GAP } else { 0 };
            image + gap + words + loose
        } else {
            image.max(words + loose)
        };
        // Those that are made equal get it added when placed.
        let arrow = if button.has(kind::WHOLE_DROPDOWN) {
            WHOLE_ARROW
        } else if is_auto && button.has(kind::DROPDOWN) && self.arrow_room.x > 0 {
            ARROW + self.arrow_room.x
        } else {
            0
        };
        content + self.padding.x + arrow
    }

    /// How much they all grow when there are separate arrows and some text.
    fn room(&self, style: u32) -> Point {
        const ROOM: Point = Point { x: 6, y: 8 };
        match self.extended & extended::ARROWS != 0 && self.has_text(style) {
            true => ROOM,
            false => Point::default(),
        }
    }

    /// Measures the buttons again and places them.
    fn measure_all(&mut self, window: u64) {
        let style = style_of(window);
        self.arrow_room = self.room(style);
        for at in 0..self.buttons.len() {
            let own = self.measure(&self.buttons[at], style);
            self.buttons[at].own = own;
        }
        self.arrange(window);
    }

    fn arrange(&mut self, window: u64) {
        let style = style_of(window);
        let image = self.image_size();
        let has_text = self.has_text(style);
        let line = line_height(self.font);
        let words = match has_text {
            true => line * self.text_rows.max(1),
            false => 0,
        };
        let height = match (style & style::LIST, has_text) {
            (0, true) => image.y + words + self.padding.y + 1,
            _ => image.y.max(words) + self.padding.y,
        } + self.arrow_room.y;
        let common =
            |button: &&Button| !button.has(kind::SEPARATOR | kind::AUTO_SIZE) && button.asked == 0;
        let widest = self
            .buttons
            .iter()
            .filter(|button| common(button) && !button.has(kind::WHOLE_DROPDOWN))
            .map(|button| button.own + self.arrow_room.x);
        let normal = image.x + self.padding.x;
        let mut width = widest.max().unwrap_or(0).max(normal).max(self.asked.x);
        let [least, most] = self.width_limits;
        width = width.max(least);
        if most > 0 {
            width = width.min(most);
        }
        self.size = Point {
            x: width,
            y: height.max(self.asked.y),
        };
        let is_mixed = self.extended & extended::MIXED != 0;
        let is_vertical = style & style::VERTICAL != 0;
        let widths: Vec<i32> = self
            .buttons
            .iter()
            .map(|button| match common(&button) && !is_mixed {
                true => width + self.arrow_of(button),
                false => button.own,
            })
            .collect();
        let limit = client(window).right;
        let wraps = style & style::WRAPS != 0 && limit > 0 && !is_vertical;
        let (mut x, mut y) = (self.indent, 0);
        self.rows = 1;
        for (at, width) in widths.into_iter().enumerate() {
            let height = self.size.y;
            let button = &mut self.buttons[at];
            if button.is(is::HIDDEN) {
                button.area = Rect::default();
                continue;
            }
            let is_separator = button.has(kind::SEPARATOR);
            if wraps && x > self.indent && x + width > limit && !is_separator {
                (x, y) = (self.indent, y + height);
                self.rows += 1;
            }
            let own_height = if is_vertical && is_separator {
                width
            } else {
                height
            };
            button.area = Rect::sized(x, y, width, own_height);
            if button.is(is::WRAP) || is_vertical {
                (x, y) = (self.indent, y + own_height);
                self.rows += (at + 1 < self.buttons.len()) as i32;
            } else {
                x += width;
            }
        }
        for button in &self.buttons {
            if self.owns_tips && !button.has(kind::SEPARATOR) {
                tip::set_area(self.tips, window, button.command as u64, &button.area);
            }
        }
    }

    /// The space taken by all the buttons.
    fn whole(&self) -> Point {
        let mut whole = Point {
            x: 0,
            y: self.size.y,
        };
        for button in &self.buttons {
            whole.x = whole.x.max(button.area.right);
            whole.y = whole.y.max(button.area.bottom);
        }
        whole
    }

    /// Button at a point. Separators and what belongs to none come out negative.
    fn hit(&self, x: i32, y: i32) -> i32 {
        for (at, button) in (0..).zip(&self.buttons) {
            if !button.is(is::HIDDEN) && contains(&button.area, x, y) {
                return if button.has(kind::SEPARATOR) {
                    -at - 1
                } else {
                    at
                };
            }
        }
        -(self.buttons.len() as i32) - 1
    }

    fn arrow_of(&self, button: &Button) -> i32 {
        if button.has(kind::WHOLE_DROPDOWN) {
            WHOLE_ARROW
        } else if button.has(kind::DROPDOWN) && self.extended & extended::ARROWS != 0 {
            ARROW
        } else {
            0
        }
    }
}

// Avisos.

fn form(window: u64, codes: [i32; 2]) -> i32 {
    let is_wide = bar(window).is_none_or(|bar| bar.is_wide);
    codes[is_wide as usize]
}

/// The window that is notified, which may not be the one containing the bar.
fn target_of(window: u64) -> u64 {
    match bar(window).map(|bar| bar.target) {
        Some(target) if target != 0 => target,
        _ => parent_of(window),
    }
}

fn tell<T>(window: u64, code: i32, data: &mut T) -> u64 {
    crate::base::notify_to(target_of(window), window, code, data)
}

/// Notifies something about a button.
fn tell_button(window: u64, code: i32, at: usize) -> u64 {
    let Some((bar, button)) = bar(window).and_then(|bar| {
        let button = bar.buttons.get(at)?;
        Some((&*bar, button))
    }) else {
        return 0;
    };
    let caption = Given::new(&bar.text_of(button), !bar.is_wide);
    let mut told = Told {
        command: button.command,
        button: button.raw(),
        text: caption.address(),
        area: button.area,
        ..Told::default()
    };
    tell(window, code, &mut told)
}

fn tell_mouse(window: u64, code: i32, at: i32, place: Point) -> u64 {
    let button = bar(window).and_then(|bar| bar.at(at));
    let mut mouse = Mouse {
        item: button.map_or(u64::MAX, |button| button.command as i64 as u64),
        data: button.map_or(0, |button| button.data),
        at: place,
        ..Mouse::default()
    };
    tell(window, code, &mut mouse)
}

fn set_hot(window: u64, at: i32, reason: u32) {
    /// Entering and leaving the bar.
    const ENTERING: u32 = 0x10;
    const LEAVING: u32 = 0x20;
    let Some(found) = bar(window) else {
        return;
    };
    let can_be = |at: i32| {
        found
            .at(at)
            .is_some_and(|button| button.is(is::ENABLED) && !button.has(kind::SEPARATOR))
    };
    let at = if can_be(at) { at } else { -1 };
    if found.hot == at {
        return;
    }
    let command = |at: i32| found.at(at).map_or(0, |button| button.command);
    // `NMTBHOTITEM`.
    #[repr(C)]
    struct Hot {
        header: Notice,
        old: i32,
        new: i32,
        flags: u32,
    }
    let mut flags = reason;
    if found.hot < 0 {
        flags |= ENTERING;
    }
    if at < 0 {
        flags |= LEAVING;
    }
    let mut hot = Hot {
        header: Notice::default(),
        old: command(found.hot),
        new: command(at),
        flags,
    };
    if tell(window, tbn::HOT_CHANGING, &mut hot) != 0 {
        return;
    }
    if let Some(found) = bar(window) {
        found.hot = at;
        redraw(window);
    }
}

// Botones.

/// Checks a button, and unchecks those of its group.
fn check(window: u64, at: usize, checked: bool) {
    let Some(found) = bar(window) else {
        return;
    };
    let Some(button) = found.buttons.get_mut(at) else {
        return;
    };
    match checked {
        true => button.state |= is::CHECKED,
        false => button.state &= !is::CHECKED,
    }
    let is_group = button.has(kind::GROUP);
    if checked && is_group {
        let in_group = |button: &&mut Button| button.has(kind::GROUP);
        let (before, after) = found.buttons.split_at_mut(at);
        let before = before.iter_mut().rev().take_while(in_group);
        let after = after.iter_mut().skip(1).take_while(in_group);
        for other in before.chain(after) {
            other.state &= !is::CHECKED;
        }
    }
    redraw(window);
}

fn delete(window: u64, at: usize) -> bool {
    if bar(window).is_none_or(|bar| at >= bar.buttons.len()) {
        return false;
    }
    tell_button(window, tbn::DELETING, at);
    let Some(found) = bar(window) else {
        return false;
    };
    // The program may have removed buttons on being notified.
    if at >= found.buttons.len() {
        return false;
    }
    let button = found.buttons.remove(at);
    if found.owns_tips && !button.has(kind::SEPARATOR) {
        tip::remove(found.tips, window, button.command as u64);
    }
    (found.hot, found.pressed) = (-1, -1);
    found.arrange(window);
    redraw(window);
    true
}

/// Does what a click on a button would do.
fn act(window: u64, at: usize) {
    let Some(button) = bar(window).and_then(|bar| bar.buttons.get(at)) else {
        return;
    };
    let command = button.command;
    if button.has(kind::CHECK) {
        let is_checked = button.is(is::CHECKED);
        // In a group there is always one left checked.
        if !button.has(kind::GROUP) || !is_checked {
            check(window, at, !is_checked);
        }
    }
    let id = command as u16 as u64;
    send(target_of(window), wm::COMMAND, id, window);
}

/// Shows the tooltips the first time they are needed.
fn ensure_tips(window: u64) {
    let Some(found) = bar(window) else {
        return;
    };
    if found.tips != 0 || style_of(window) & style::TIPS == 0 {
        return;
    }
    found.tips = tip::create_for(window);
    found.owns_tips = true;
    for button in &found.buttons {
        if !button.has(kind::SEPARATOR) {
            tip::add(found.tips, window, button.command as u64);
            tip::set_area(found.tips, window, button.command as u64, &button.area);
        }
    }
    // `NMTOOLTIPSCREATED`.
    #[repr(C)]
    struct Created {
        header: Notice,
        tips: u64,
    }
    const TIPS_CREATED: i32 = -19;
    let mut created = Created {
        header: Notice::default(),
        tips: found.tips,
    };
    tell(window, TIPS_CREATED, &mut created);
}

// Mouse and keyboard.

fn left_down(window: u64, w: u64, l: u64) {
    ensure_tips(window);
    let at = Point {
        x: low(l),
        y: high(l),
    };
    let Some(found) = bar(window) else {
        return;
    };
    tip::relay(found.tips, window, wm::LEFT_DOWN, w, l);
    let hit = found.hit(at.x, at.y);
    let Some(button) = found.at(hit) else {
        tell_mouse(window, nm::LEFT_DOWN, -1, at);
        return;
    };
    let index = hit as usize;
    // With Shift, or with Alt if the style asks for it, they are moved around.
    if style_of(window) & style::ADJUSTABLE != 0 {
        const ALT: i32 = 0x12;
        let own = match style_of(window) & style::ALT_DRAG {
            0 => key::SHIFT,
            _ => ALT,
        };
        if is_pressed(own) {
            return custom::drag(window, index);
        }
    }
    let is_whole = button.has(kind::WHOLE_DROPDOWN);
    let arrow = found.arrow_of(button);
    let on_arrow = button.has(kind::DROPDOWN | kind::WHOLE_DROPDOWN)
        && (is_whole || arrow == 0 || at.x >= button.area.right - arrow);
    if on_arrow && button.is(is::ENABLED) {
        const AS_BUTTON: u64 = 2;
        found.was_dropdown = true;
        let Some(button) = found.buttons.get_mut(index) else {
            return;
        };
        button.state |= is::PRESSED;
        redraw(window);
        // SAFETY: it is a window from here.
        unsafe { UpdateWindow(window) };
        let result = tell_button(window, tbn::DROPDOWN, index);
        if let Some(found) = bar(window)
            && let Some(button) = found.buttons.get_mut(index)
        {
            button.state &= !is::PRESSED;
            redraw(window);
        }
        if result != AS_BUTTON {
            tell_mouse(window, nm::LEFT_DOWN, hit, at);
            return;
        }
    }
    let Some(found) = bar(window) else {
        return;
    };
    found.was_dropdown = false;
    found.pressed = hit;
    if let Some(button) = found.buttons.get_mut(index)
        && button.is(is::ENABLED)
    {
        button.state |= is::PRESSED;
    }
    // SAFETY: it is a window from here.
    unsafe { SetCapture(window) };
    redraw(window);
    tell_button(window, tbn::BEGIN_DRAG, index);
    tell_mouse(window, nm::LEFT_DOWN, hit, at);
}

fn left_up(window: u64, w: u64, l: u64) {
    let at = Point {
        x: low(l),
        y: high(l),
    };
    let Some(found) = bar(window) else {
        return;
    };
    tip::relay(found.tips, window, wm::LEFT_UP, w, l);
    let hit = found.hit(at.x, at.y);
    if core::mem::take(&mut found.was_dropdown) {
        tell_mouse(window, nm::CLICK, hit, at);
        return;
    }
    let pressed = core::mem::replace(&mut found.pressed, -1);
    let Ok(index) = usize::try_from(pressed) else {
        if pressed == -1 {
            tell_mouse(window, nm::CLICK, hit, at);
        }
        return;
    };
    if let Some(button) = found.buttons.get_mut(index) {
        button.state &= !is::PRESSED;
    }
    redraw(window);
    // SAFETY: it releases what was captured on pressing.
    unsafe { ReleaseCapture() };
    notify_target(window, nm::RELEASED);
    tell_button(window, tbn::END_DRAG, index);
    let is_done = hit == pressed
        && bar(window)
            .and_then(|bar| bar.buttons.get(index))
            .is_some_and(|button| button.is(is::ENABLED));
    if is_done {
        act(window, index);
        // SAFETY: it only checks whether it still exists.
        if unsafe { IsWindow(window) } != 0 {
            tell_mouse(window, nm::CLICK, hit, at);
        }
    }
}

fn notify_target(window: u64, code: i32) -> u64 {
    tell(window, code, &mut Notice::default())
}

fn mouse_move(window: u64, w: u64, l: u64) {
    const MOUSE: u32 = 1;
    ensure_tips(window);
    let Some(found) = bar(window) else {
        return;
    };
    tip::relay(found.tips, window, wm::MOUSE_MOVE, w, l);
    let hit = found.hit(low(l), high(l));
    watch_leave(window);
    if let Ok(index) = usize::try_from(found.pressed) {
        // On moving out with the button pressed, the picture goes back to its place.
        let is_over = hit == found.pressed;
        if let Some(button) = found.buttons.get_mut(index)
            && button.is(is::ENABLED)
            && button.is(is::PRESSED) != is_over
        {
            button.state ^= is::PRESSED;
            redraw(window);
        }
        return;
    }
    if hit >= 0 || !found.keeps_hot {
        found.keeps_hot = false;
        set_hot(window, hit, MOUSE);
    }
}

fn key_down(window: u64, w: u64) -> bool {
    const ARROWS: u32 = 2;
    let Some(found) = bar(window) else {
        return false;
    };
    let count = found.buttons.len() as i32;
    let step = match w {
        key::LEFT | key::UP => -1,
        key::RIGHT | key::DOWN => 1,
        key::SPACE | key::RETURN => {
            if let Ok(at) = usize::try_from(found.hot) {
                act(window, at);
            }
            return true;
        }
        _ => return false,
    };
    if count == 0 {
        return true;
    }
    let start = match (found.hot, step) {
        (-1, 1) => -1,
        (-1, _) => 0,
        (hot, _) => hot,
    };
    let next = (1..=count)
        .map(|far| (start + far * step).rem_euclid(count))
        .find(|&at| {
            found.at(at).is_some_and(|button| {
                button.is(is::ENABLED) && !button.is(is::HIDDEN) && !button.has(kind::SEPARATOR)
            })
        });
    if let Some(next) = next {
        found.keeps_hot = true;
        set_hot(window, next, ARROWS);
    }
    true
}

// Placement.

/// It is placed on its side of the window that contains it, with the height of its buttons.
fn auto_size(window: u64) {
    let style = style_of(window);
    if style & style::NO_RESIZE != 0 {
        if let Some(found) = bar(window) {
            found.arrange(window);
            redraw(window);
        }
        return;
    }
    const AROUND: i32 = 4;
    let outside = client(parent_of(window));
    let now = crate::base::place_in(window, parent_of(window));
    let mut area = match style & style::NO_ALIGN {
        0 => Rect::new(0, now.top, outside.right, now.bottom),
        _ => now,
    };
    if area.width() != now.width() {
        place(window, &area);
    }
    let Some(found) = bar(window) else {
        return;
    };
    found.arrange(window);
    let divider = if style & style::NO_DIVIDER != 0 {
        0
    } else {
        DIVIDER
    };
    let border = if style & ws::BORDER != 0 { 2 } else { 0 };
    let height = found.whole().y + AROUND + divider + border;
    match style & style::BOTTOM {
        style::TOP if style & style::NO_ALIGN == 0 => area.top = 0,
        style::BOTTOM if style & style::NO_ALIGN == 0 => area.top = outside.bottom - height,
        _ => {}
    }
    area.bottom = area.top + height;
    if area != now {
        place(window, &area);
    }
    redraw(window);
}

// Dibujo.

/// `NMTBCUSTOMDRAW`.
#[repr(C)]
#[derive(Default)]
struct CustomButton {
    base: Custom,
    brushes: [u64; 3],
    text: u32,
    mark: u32,
    selected_text: u32,
    face: u32,
    highlight: u32,
    hot: u32,
    space: Rect,
    modes: [i32; 2],
    gap: i32,
}

fn draw(window: u64, context: u64, whole: &Rect) {
    let style = style_of(window);
    if style & style::CUSTOM_ERASE == 0 || bar(window).is_none() {
        parent_back(window, context, whole);
    }
    let mut custom = CustomButton {
        base: Custom {
            stage: stage::BEFORE,
            context,
            area: *whole,
            ..Custom::default()
        },
        ..CustomButton::default()
    };
    let asked = tell(window, nm::CUSTOM_DRAW, &mut custom);
    if asked & answer::SKIP != 0 {
        return;
    }
    let count = bar(window).map_or(0, |bar| bar.buttons.len());
    for at in 0..count {
        draw_button(window, context, at, style, asked, whole);
    }
    if let Some(found) = bar(window)
        && let (at @ 0.., flags) = found.insert_mark
        && let Some(button) = found.at(at)
    {
        let x = match flags & 1 {
            0 => button.area.left,
            _ => button.area.right,
        };
        let color = match found.mark_color {
            DEFAULT_COLOR => theme::accent(),
            color => color,
        };
        let line = Rect::new(x - 1, button.area.top, x + 1, button.area.bottom);
        fill(context, &line, color);
    }
    if asked & answer::AFTER != 0 {
        custom.base.stage = stage::AFTER;
        tell(window, nm::CUSTOM_DRAW, &mut custom);
    }
}

fn draw_button(window: u64, context: u64, at: usize, style: u32, asked: u64, whole: &Rect) {
    const NO_EDGES: u64 = 0x1_0000;
    const NO_BACK: u64 = 0x40_0000;
    const OWN_COLORS: u64 = 0x80_0000;
    let Some(found) = bar(window) else {
        return;
    };
    let Some(button) = found.buttons.get(at) else {
        return;
    };
    let area = button.area;
    if area.is_empty() || area.left >= whole.right || area.top >= whole.bottom {
        return;
    }
    if found.extended & extended::HIDE_CLIPPED != 0 && area.right > whole.right {
        return;
    }
    if button.has(kind::SEPARATOR) {
        let line = match style & style::VERTICAL {
            0 => {
                let x = (area.left + area.right) / 2;
                Rect::new(x, area.top + 2, x + 1, area.bottom - 2)
            }
            _ => {
                let y = (area.top + area.bottom) / 2;
                Rect::new(area.left + 2, y, whole.right - 2, y + 1)
            }
        };
        fill(context, &line, theme::border());
        return;
    }
    let is_usable = button.is(is::ENABLED) && is_enabled(window);
    let is_hot = found.hot == at as i32 && is_usable;
    let is_pressed = button.is(is::PRESSED);
    let is_checked = button.is(is::CHECKED);
    let is_marked = button.is(is::MARKED);
    let mut flags = 0;
    for (is_on, flag) in [
        (is_pressed, item_state::SELECTED),
        (is_checked, item_state::CHECKED),
        (!is_usable, item_state::DISABLED),
        (is_hot, item_state::HOT),
    ] {
        if is_on {
            flags |= flag;
        }
    }
    let mut custom = CustomButton {
        base: Custom {
            stage: stage::ITEM | stage::BEFORE,
            context,
            area,
            item: button.command as u64,
            state: flags,
            data: button.data,
            ..Custom::default()
        },
        text: theme::text(),
        face: theme::face(),
        gap: LIST_GAP,
        ..CustomButton::default()
    };
    let reply = match asked & answer::EACH_ITEM {
        0 => 0,
        _ => tell(window, nm::CUSTOM_DRAW, &mut custom),
    };
    if reply & answer::SKIP != 0 {
        return;
    }
    let image_at = asked_image(window, at);
    let Some(found) = bar(window) else {
        return;
    };
    let Some(button) = found.buttons.get(at) else {
        return;
    };
    let arrow = found.arrow_of(button);
    let back = if is_pressed {
        Some((theme::pressed(), theme::accent()))
    } else if is_checked && is_usable {
        Some((
            theme::pressed(),
            if is_hot {
                theme::accent()
            } else {
                theme::checked_border()
            },
        ))
    } else if is_checked {
        Some((theme::line(), theme::border()))
    } else if is_hot || is_marked {
        Some((theme::hot(), theme::checked_border()))
    } else {
        None
    };
    if let Some((back, edge)) = back
        && reply & NO_BACK == 0
    {
        fill(context, &area, back);
        if reply & NO_EDGES == 0 {
            frame(context, &area, edge);
            if arrow == ARROW {
                let x = area.right - ARROW;
                fill(context, &Rect::new(x, area.top, x + 1, area.bottom), edge);
            }
        }
    }
    let caption = found.shown_text(button, style);
    let inside = Rect {
        right: area.right - arrow,
        ..area
    };
    let size = match button.image {
        -2 => Point::default(),
        _ => found.image_size(),
    };
    let is_list = style & style::LIST != 0;
    let clean = match button.has(kind::NO_PREFIX) {
        true => caption.clone(),
        false => without_prefix(&caption),
    };
    let words = measure(context, &clean);
    let gap = if size.x > 0 && !clean.is_empty() {
        LIST_GAP
    } else {
        0
    };
    let (image, space) = if is_list && !clean.is_empty() {
        let used = size.x + gap + words.x;
        // Those that autosize are centered; the others, on the left.
        let x = match button.has(kind::AUTO_SIZE) {
            true => inside.left + (inside.width() - used) / 2,
            false => inside.left + found.padding.x / 2,
        };
        let y = (area.top + area.bottom - size.y) / 2;
        let left = x + size.x + gap;
        let space = Rect::new(left, area.top, inside.right - 1, area.bottom);
        (Point { x, y }, space)
    } else {
        let x = inside.left + (inside.width() - size.x) / 2;
        let y = match clean.is_empty() {
            true => (area.top + area.bottom - size.y) / 2,
            false => area.top + found.padding.y / 2,
        };
        let top = area.bottom - found.padding.y / 2 - words.y.max(1) * found.text_rows.max(1);
        let space = Rect::new(inside.left + 1, top, inside.right - 1, area.bottom);
        (Point { x, y }, space)
    };
    if image_at >= 0 && size.x > 0 {
        draw_image(
            found, context, image_at, image, is_usable, is_hot, is_pressed,
        );
    }
    let color = if !is_usable {
        theme::text_faint()
    } else if reply & OWN_COLORS != 0 {
        custom.text
    } else {
        theme::text()
    };
    if !caption.is_empty() {
        let prefix = match button.has(kind::NO_PREFIX) {
            true => format::NO_PREFIX,
            false => format::HIDE_PREFIX,
        };
        let options = match is_list {
            true => format::ONE_LINE | format::MIDDLE | format::END_ELLIPSIS,
            false if found.text_rows > 1 => format::CENTER | format::WRAP,
            false => format::CENTER | format::ONE_LINE | format::END_ELLIPSIS,
        };
        clipped(context, &area, || {
            text(
                context,
                &caption,
                &space,
                options | prefix | found.text_options,
                color,
            )
        });
    }
    if arrow > 0 {
        let place = Rect::new(inside.right, area.top, area.right, area.bottom);
        let color = if is_usable {
            theme::text()
        } else {
            theme::text_faint()
        };
        chevron(context, &place, Direction::Down, 2, color);
    }
    if reply & answer::AFTER != 0 {
        custom.base.stage = stage::ITEM | stage::AFTER;
        tell(window, nm::CUSTOM_DRAW, &mut custom);
    }
}

fn draw_image(
    found: &Bar,
    context: u64,
    image: i32,
    at: Point,
    is_usable: bool,
    is_hot: bool,
    is_pressed: bool,
) {
    const HOT: usize = 1;
    const DISABLED: usize = 2;
    const PRESSED: usize = 3;
    let (group, index) = ((image as u32) >> 16, image & 0xFFFF);
    let list = |which: usize| {
        found.images[which]
            .iter()
            .find(|(id, images)| *id == group && *images != 0)
            .map(|&(_, images)| images)
    };
    let normal = list(0).unwrap_or(found.bitmaps);
    if !is_usable {
        match list(DISABLED) {
            Some(images) => {
                ImageList_Draw(images, index, context, at.x, at.y, ild::TRANSPARENT);
            }
            None => {
                draw_disabled(normal, index, context, at.x, at.y);
            }
        }
        return;
    }
    let images = match (is_pressed, is_hot) {
        (true, _) => list(PRESSED).or_else(|| list(HOT)),
        (_, true) => list(HOT),
        _ => None,
    };
    let images = images.unwrap_or(normal);
    ImageList_Draw(images, index, context, at.x, at.y, ild::TRANSPARENT);
}

/// The image of a button, which the program can say each time.
fn asked_image(window: u64, at: usize) -> i32 {
    const ASK: i32 = -1;
    const IMAGE: u32 = 1;
    let Some(button) = bar(window).and_then(|bar| bar.buttons.get(at)) else {
        return -1;
    };
    if button.image != ASK {
        return button.image;
    }
    // `NMTBDISPINFO`.
    #[repr(C)]
    struct Info {
        header: Notice,
        mask: u32,
        command: i32,
        data: u64,
        image: i32,
        text: u64,
        room: i32,
    }
    let mut info = Info {
        header: Notice::default(),
        mask: IMAGE,
        command: button.command,
        data: button.data,
        image: -1,
        text: 0,
        room: 0,
    };
    tell(window, form(window, tbn::GET_INFO), &mut info);
    info.image
}

impl Control for Bar {
    fn new(window: u64, creation: &Creation) -> Self {
        Self {
            buttons: Vec::new(),
            strings: Vec::new(),
            images: Default::default(),
            bitmaps: 0,
            bitmap_count: 0,
            bitmap_size: Point { x: 16, y: 16 },
            is_wide: wants_wide(window, creation.parent),
            font: 0,
            target: 0,
            padding: Point { x: 7, y: 6 },
            asked: Point::default(),
            width_limits: [0, 0],
            size: Point { x: 23, y: 22 },
            rows: 1,
            indent: 0,
            text_rows: 1,
            text_options: 0,
            extended: 0,
            hot: -1,
            pressed: -1,
            keeps_hot: false,
            tips: 0,
            owns_tips: false,
            arrow_room: Point::default(),
            insert_mark: (-1, 0),
            mark_color: DEFAULT_COLOR,
            was_dropdown: false,
            is_sizing: false,
            tip_text: Vec::new(),
        }
    }

    fn created(window: u64) {
        let mut style = style_of(window) | style::TRANSPARENT;
        if style & style::BOTTOM == 0 {
            style |= style::TOP;
        }
        set_style(window, style);
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { messages::handle(window, message, w, l) }
    }
}
