//! `ComboBox`: a field with the selection and a list that opens below it.
//!
//! The list is a window of the `ComboLBox` class, from `listbox.rs`, which keeps the items. While
//! it is open it has the mouse captured.

use crate::controls::{
    client, common, control_brush, is_enabled, measuring, notified, notify, paint, to_screen,
};
use crate::edit::{self, em, en};
use crate::graphics::{self, Direction, chevron, draw_text, fill, measure, theme};
use crate::input::watch_leave;
use crate::listbox::{self, lb};
use crate::message::send;
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture, SetFocus};
use crate::owner::{self, Drawn};
use crate::paint::invalidate;
use crate::text::units;
use crate::window::{
    self, CreateStruct, CreateWindowExW, DestroyWindow, EnableWindow, Position, SetWindowPos, swp,
    with,
};
use crate::{Bool, FALSE, TRUE, directory, scroll};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

/// Combo box messages that are not passed to the list as is.
mod cb {
    pub const GET_EDIT_SELECTION: u32 = 0x140;
    pub const LIMIT_TEXT: u32 = 0x141;
    pub const SET_EDIT_SELECTION: u32 = 0x142;
    pub const DIRECTORY: u32 = 0x145;
    pub const RESET: u32 = 0x14B;
    pub const SELECT_STRING: u32 = 0x14D;
    pub const SET_CURRENT: u32 = 0x14E;
    pub const SHOW: u32 = 0x14F;
    pub const GET_DROPPED_RECT: u32 = 0x152;
    pub const SET_HEIGHT: u32 = 0x153;
    pub const GET_HEIGHT: u32 = 0x154;
    pub const SET_EXTENDED: u32 = 0x155;
    pub const GET_EXTENDED: u32 = 0x156;
    pub const IS_DROPPED: u32 = 0x157;
    pub const GET_WIDTH: u32 = 0x15F;
    pub const SET_WIDTH: u32 = 0x160;
    pub const GET_INFO: u32 = 0x164;
}

/// Estilos.
mod cbs {
    /// The three types: with the list always visible, with text or for selecting only.
    pub const SIMPLE: u32 = 1;
    pub const KIND: u32 = 3;
    pub const LIST_ONLY: u32 = 3;
    pub const OWNER_FIXED: u32 = 0x10;
    pub const OWNER_VARIABLE: u32 = 0x20;
    pub const AUTO_HORIZONTAL: u32 = 0x40;
    pub const SORT: u32 = 0x100;
    pub const STRINGS: u32 = 0x200;
    pub const NO_INTEGRAL: u32 = 0x400;
    pub const ALWAYS_BARS: u32 = 0x800;
    pub const UPPER: u32 = 0x2000;
    pub const LOWER: u32 = 0x4000;
}

/// Avisos.
mod cbn {
    pub const CHANGED: u64 = 1;
    pub const FOCUS: u64 = 3;
    pub const NO_FOCUS: u64 = 4;
    pub const TEXT_CHANGED: u64 = 5;
    pub const TEXT_UPDATED: u64 = 6;
    pub const OPENED: u64 = 7;
    pub const CLOSED: u64 = 8;
    pub const ACCEPTED: u64 = 9;
    pub const CANCELLED: u64 = 10;
}

const ERROR: u64 = -1i64 as u64;
/// Between the window border and the field.
const MARGIN: i32 = 3;
/// Width of the button with the arrow.
const BUTTON: i32 = scroll::SIZE;
/// Border of the list, on both sides.
const LIST_BORDERS: i32 = 2;
/// Visible items if the program leaves no room for any.
const MOST_ROWS: usize = 30;

#[derive(Clone, Copy)]
struct Combo {
    style: u32,
    list: u64,
    /// Edit box of the field, or zero if it is only possible to select.
    edit: u64,
    /// The text is being changed by the control, and no notification is needed.
    quiet: bool,
    /// Height of the field.
    field: i32,
    /// Height of the open list and minimum width, according to the program.
    list_height: i32,
    list_width: i32,
    /// The down arrow opens the list instead of selecting the next one.
    extended: bool,
    dropped: bool,
    pressed: bool,
    hot: bool,
    /// The selection before the mouse moved over the list.
    before: i32,
    /// What the wheel has turned that does not amount to a step.
    wheel: i32,
}

static COMBOS: Lock<BTreeMap<u64, Combo>> = Lock::new(BTreeMap::new());

fn with_combo<T>(window: u64, action: impl FnOnce(&mut Combo) -> T) -> Option<T> {
    COMBOS.lock().get_mut(&window).map(action)
}

fn get(window: u64) -> Option<Combo> {
    with_combo(window, |combo| *combo)
}

impl Combo {
    fn is_drawn(&self) -> bool {
        self.style & (cbs::OWNER_FIXED | cbs::OWNER_VARIABLE) != 0
    }

    /// The list is always below.
    fn is_simple(&self) -> bool {
        self.style & cbs::KIND == cbs::SIMPLE
    }

    fn has_edit(&self) -> bool {
        self.style & cbs::KIND != cbs::LIST_ONLY
    }

    fn has_strings(&self) -> bool {
        !self.is_drawn() || self.style & cbs::STRINGS != 0
    }

    /// Height with the list closed.
    fn height(&self) -> i32 {
        self.field + 2 * MARGIN
    }

    /// Where the field and the button go, the latter absent in `CBS_SIMPLE`.
    fn places(&self, width: i32) -> (Rect, Rect) {
        let bottom = MARGIN + self.field;
        if self.is_simple() {
            let right = (width - MARGIN).max(MARGIN);
            return (Rect::new(MARGIN, MARGIN, right, bottom), Rect::default());
        }
        let left = (width - 2 - BUTTON).max(0);
        (
            Rect::new(MARGIN, MARGIN, (left - 1).max(MARGIN), bottom),
            Rect::new(left, 2, width - 2, self.height() - 2),
        )
    }

    fn chosen(&self) -> i32 {
        send(self.list, lb::GET_CURRENT, 0, 0) as i32
    }
}

/// The `ComboBox` that creates a list or an edit box, from the data it gives them.
pub fn owner(parameter: u64) -> u64 {
    get(parameter).map_or(0, |_| parameter)
}

/// Whoever draws the items.
pub fn drawn(window: u64) -> Drawn {
    Drawn {
        kind: owner::COMBO,
        parent: notified(window),
        id: with(window, |window| window.id as u32).unwrap_or(0),
        window,
    }
}

/// Another item has been selected with the keyboard.
pub fn changed(window: u64) {
    let Some(combo) = get(window) else {
        return;
    };
    let chosen = combo.chosen();
    with_combo(window, |combo| combo.before = chosen);
    invalidate(window, None, true);
    if !combo.dropped {
        notify(window, cbn::ACCEPTED);
    }
    notify(window, cbn::CHANGED);
    show_chosen(window, true);
}

// The edit box.

/// Changes the text without notifying the program.
fn set_text(window: u64, text: &[u16], select: bool) {
    let Some(combo) = get(window).filter(|combo| combo.edit != 0) else {
        return;
    };
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    with_combo(window, |combo| combo.quiet = true);
    send(combo.edit, wm::SET_TEXT, 0, text.as_ptr() as u64);
    with_combo(window, |combo| combo.quiet = false);
    if select {
        send(combo.edit, em::SET_SELECTION, 0, ERROR);
    }
}

/// Puts the selected item in the box.
fn show_chosen(window: u64, select: bool) {
    if let Some(combo) = get(window).filter(|combo| combo.edit != 0 && combo.has_strings()) {
        set_text(window, &chosen_text(&combo), select);
    }
}

fn edit_text(combo: &Combo) -> Vec<u16> {
    let length = send(combo.edit, wm::GET_TEXT_LENGTH, 0, 0) as usize;
    let mut text = alloc::vec![0u16; length + 1];
    let target = text.as_mut_ptr() as u64;
    send(combo.edit, wm::GET_TEXT, length as u64 + 1, target);
    text.truncate(length);
    text
}

/// Finds what starts like the text. With a null at the end.
fn find_text(combo: &Combo) -> i32 {
    let mut text = edit_text(combo);
    text.push(0);
    send(combo.list, lb::FIND, ERROR, text.as_ptr() as u64) as i32
}

/// Notification from the edit box.
pub fn edit_told(window: u64, code: u64) {
    let Some(combo) = get(window) else {
        return;
    };
    match code {
        en::FOCUS => {
            invalidate(window, None, true);
            notify(window, cbn::FOCUS);
        }
        en::NO_FOCUS => lose_focus(window),
        _ if combo.quiet => {}
        en::UPDATED => notify(window, cbn::TEXT_UPDATED),
        en::CHANGED => {
            // What is typed is no longer the selection; with the list open, highlights the closest
            // match.
            let found = if combo.dropped { find_text(&combo) } else { -1 };
            send(combo.list, lb::SET_CURRENT, found as u32 as u64, 0);
            if found < 0 {
                listbox::forget(combo.list);
            }
            with_combo(window, |combo| combo.before = found);
            notify(window, cbn::TEXT_CHANGED);
        }
        _ => {}
    }
}

/// Key from the edit box. Returns whether it is the list's business.
pub fn edit_key(window: u64, key: u64, with_alt: bool) -> bool {
    match key {
        key::UP | key::DOWN | key::PAGE_UP | key::PAGE_DOWN | F4 => {
            press_key(window, key, with_alt)
        }
        key::RETURN | key::ESCAPE => is_dropped(window) && press_key(window, key, with_alt),
        _ => false,
    }
}

pub fn is_dropped(window: u64) -> bool {
    get(window).is_some_and(|combo| combo.dropped)
}

fn lose_focus(window: u64) {
    invalidate(window, None, true);
    match get(window) {
        Some(combo) if combo.dropped => close(window, false),
        Some(combo) if !combo.is_simple() => notify(window, cbn::CANCELLED),
        _ => {}
    }
    notify(window, cbn::NO_FOCUS);
}

// The list.

fn text_height(window: u64) -> i32 {
    /// Height of the system font, which Windows measures with if there is no other.
    const SYSTEM_FONT: i32 = 16;
    if with(window, |window| window.font) == Some(0) {
        return SYSTEM_FONT;
    }
    measuring(window, |context| measure(context, &['X' as u16]).y)
}

/// Height of the list with whole rows. When closed, that of the ones that fit.
fn list_height(combo: &Combo, only_used: bool) -> i32 {
    let count = send(combo.list, lb::GET_COUNT, 0, 0) as usize;
    let row = |at: usize| match at < count {
        true => (send(combo.list, lb::GET_HEIGHT, at as u64, 0) as i32).max(1),
        false => (send(combo.list, lb::GET_HEIGHT, 0, 0) as i32).max(1),
    };
    let room = combo.list_height - LIST_BORDERS;
    if room < row(0) {
        // Without room for any, as many as there are: that is what modern controls do.
        let rows = count.clamp(1, MOST_ROWS);
        return (0..rows).map(row).sum::<i32>() + LIST_BORDERS;
    }
    let mut used = 0;
    let mut at = 0;
    while (!only_used || at < count.max(1)) && used + row(at) <= room {
        used += row(at);
        at += 1;
    }
    let is_full = !only_used || at < count;
    if is_full && combo.style & cbs::NO_INTEGRAL != 0 {
        used = room;
    }
    used + LIST_BORDERS
}

/// Gives the list the size it has when closed.
fn arrange(window: u64) {
    const QUIET: u32 = swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
    let Some(combo) = get(window).filter(|combo| combo.list != 0 && !combo.dropped) else {
        return;
    };
    let width = client(window).width();
    if combo.edit != 0 {
        let (field, _) = combo.places(width);
        const FLAGS: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
        let (x, y) = (field.left, field.top);
        SetWindowPos(combo.edit, 0, x, y, field.width(), field.height(), FLAGS);
    }
    let height = list_height(&combo, false);
    if combo.is_simple() {
        const FLAGS: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
        SetWindowPos(combo.list, 0, 0, combo.height(), width, height, FLAGS);
        return;
    }
    SetWindowPos(
        combo.list,
        0,
        0,
        0,
        width.max(combo.list_width),
        height,
        QUIET,
    );
}

fn open(window: u64) {
    let Some(combo) = get(window).filter(|combo| !combo.dropped && !combo.is_simple()) else {
        return;
    };
    notify(window, cbn::OPENED);
    if combo.edit != 0 && combo.has_strings() {
        // It opens at what is typed.
        let found = find_text(&combo);
        if found >= 0 {
            send(combo.list, lb::SET_CURRENT, found as u64, 0);
            show_chosen(window, true);
        }
    }
    let Some(frame) = info(window).map(|info| info.frame) else {
        return;
    };
    let chosen = combo.chosen();
    with_combo(window, |combo| {
        (combo.dropped, combo.before) = (true, chosen);
    });
    let screen = window::screen();
    let (width, height) = (
        frame.width().max(combo.list_width),
        list_height(&combo, true),
    );
    let left = frame.left.min(screen.right - width).max(screen.left);
    let below = frame.bottom + height <= screen.bottom || frame.top - height < screen.top;
    let top = if below {
        frame.bottom
    } else {
        frame.top - height
    };
    const TOPMOST: u64 = -1i64 as u64;
    SetWindowPos(
        combo.list,
        TOPMOST,
        left,
        top,
        width,
        height,
        swp::NO_ACTIVATE,
    );
    if chosen < 0 {
        listbox::forget(combo.list);
    }
    send(combo.list, lb::SET_TOP, chosen.max(0) as u64, 0);
    let flags = swp::SHOW | swp::NO_MOVE | swp::NO_SIZE | swp::NO_ACTIVATE;
    SetWindowPos(combo.list, TOPMOST, 0, 0, 0, 0, flags);
    if state().capture != window {
        SetCapture(combo.list);
    }
    invalidate(window, None, true);
}

/// Closes the list, with what the mouse points at or with what was there.
fn close(window: u64, accept: bool) {
    let Some(combo) = get(window).filter(|combo| combo.dropped) else {
        return;
    };
    with_combo(window, |combo| {
        (combo.dropped, combo.pressed) = (false, false)
    });
    if [window, combo.list].contains(&state().capture) {
        ReleaseCapture();
    }
    if !accept && combo.chosen() != combo.before {
        send(combo.list, lb::SET_CURRENT, combo.before as u32 as u64, 0);
    }
    let flags = swp::HIDE | swp::NO_MOVE | swp::NO_SIZE | swp::NO_ORDER | swp::NO_ACTIVATE;
    SetWindowPos(combo.list, 0, 0, 0, 0, 0, flags);
    arrange(window);
    invalidate(window, None, true);
    let answer = if accept {
        cbn::ACCEPTED
    } else {
        cbn::CANCELLED
    };
    notify(window, answer);
    notify(window, cbn::CLOSED);
}

/// Mouse over the open list, which has it captured.
pub fn list_mouse(window: u64, list: u64, message: u32, lparam: u64) {
    let Some(combo) = get(window).filter(|combo| combo.dropped) else {
        return;
    };
    let (x, y) = (low(lparam), high(lparam));
    match message {
        wm::MOUSE_MOVE => listbox::point_to(list, x, y),
        wm::LEFT_DOWN | wm::LEFT_DOUBLE | wm::RIGHT_DOWN => {
            let at = to_screen(list, lparam);
            let Some(info) = info(list) else {
                return;
            };
            if !info.frame.contains(at.x, at.y) {
                close(window, false);
                return;
            }
            // The bar follows the mouse on its own; afterwards it belongs to the list again.
            let bar = match scroll::hit_test(&info, at.x, at.y) {
                Some(hit::VERTICAL_SCROLL) => scroll::VERTICAL,
                Some(hit::HORIZONTAL_SCROLL) => scroll::HORIZONTAL,
                _ => return,
            };
            scroll::track(list, bar, at.x, at.y);
            if get(window).is_some_and(|combo| combo.dropped) {
                SetCapture(list);
            }
        }
        wm::LEFT_UP if listbox::is_over_item(list, x, y) => {
            let chosen = combo.chosen();
            close(window, true);
            with_combo(window, |combo| combo.before = chosen);
            notify(window, cbn::CHANGED);
            show_chosen(window, true);
        }
        _ => {}
    }
}

// Dibujo.

/// Text of the selected item.
fn chosen_text(combo: &Combo) -> Vec<u16> {
    let chosen = combo.chosen();
    let length = send(combo.list, lb::GET_TEXT_LENGTH, chosen as u32 as u64, 0) as i32;
    if chosen < 0 || length < 0 || !combo.has_strings() {
        return Vec::new();
    }
    let mut text = alloc::vec![0u16; length as usize + 1];
    send(
        combo.list,
        lb::GET_TEXT,
        chosen as u64,
        text.as_mut_ptr() as u64,
    );
    text.truncate(length as usize);
    text
}

/// Around the edit box: the usual border and the arrow.
fn draw_edit_frame(context: u64, area: &Rect, combo: &Combo, button: &Rect, enabled: bool) {
    let whole = Rect::new(0, 0, area.right, combo.height());
    let focused = state().focus == combo.edit;
    let back = match enabled {
        true => graphics::GetSysColor(graphics::WINDOW),
        false => graphics::GetSysColor(graphics::BUTTON_FACE),
    };
    fill(context, area, graphics::GetSysColor(graphics::BUTTON_FACE));
    fill(context, &whole, back);
    let line = theme::border_of(enabled, focused || combo.dropped, combo.hot);
    graphics::frame(context, &whole, line);
    if button.is_empty() {
        return;
    }
    let pressed = combo.pressed || combo.dropped;
    if enabled && (combo.hot || pressed) {
        let around = Rect::new(button.left, 0, whole.right, whole.bottom);
        graphics::push_button(context, &around, pressed, true);
        if !pressed {
            let inside = Rect::new(around.left + 1, 1, around.right - 1, around.bottom - 1);
            fill(context, &inside, theme::hot());
        }
    }
    let arrow = match enabled {
        true => theme::arrow(),
        false => theme::arrow_disabled(),
    };
    chevron(context, button, Direction::Down, arrow);
}

fn draw(window: u64, context: u64, area: &Rect) {
    const COLOR_EDIT: u32 = 0x0133;
    let Some(combo) = get(window) else {
        return;
    };
    let enabled = is_enabled(window);
    let focused = state().focus == window;
    let pressed = combo.pressed || combo.dropped;
    let (field, button) = combo.places(area.width());
    if combo.has_edit() {
        draw_edit_frame(context, area, &combo, &button, enabled);
        return;
    }
    if enabled {
        let inside = Rect::new(1, 1, area.right - 1, area.bottom - 1);
        graphics::push_button(context, area, pressed, combo.hot);
        if combo.hot && !pressed {
            fill(context, &inside, theme::hot());
        }
    } else {
        fill(context, area, theme::button_disabled());
        graphics::frame(context, area, theme::arrow_disabled());
    }
    // If the program sets its colors, the field uses them.
    let brush = control_brush(window, context, COLOR_EDIT);
    if let Some(brush) = brush {
        unsafe { graphics::FillRect(context, &field, brush) };
    }
    let arrow = match enabled {
        true => theme::arrow(),
        false => theme::arrow_disabled(),
    };
    chevron(context, &button, Direction::Down, arrow);

    let chosen = combo.chosen();
    if combo.is_drawn() {
        let mut state = owner::state::COMBO_EDIT;
        if focused && !combo.dropped {
            state |= owner::state::FOCUS | owner::state::SELECTED;
            unsafe {
                SetBkColor(context, theme::accent());
                SetTextColor(context, theme::accent_text());
            }
        }
        if !enabled {
            state |= owner::state::DISABLED;
        }
        let data = match chosen {
            0.. => send(combo.list, lb::GET_DATA, chosen as u64, 0),
            _ => 0,
        };
        drawn(window).draw(context, chosen, data, &field, state);
        return;
    }
    if !enabled {
        unsafe { SetTextColor(context, graphics::GetSysColor(graphics::GRAY_TEXT)) };
    }
    let line = Rect {
        left: field.left + 1,
        ..field
    };
    const ONE_LINE: u32 = 0x20 | 0x4 | 0x800;
    draw_text(context, &chosen_text(&combo), &line, ONE_LINE);
    if focused && !combo.dropped {
        unsafe { graphics::DrawFocusRect(context, &field) };
    }
}

// The class function.

fn create(window: u64) -> bool {
    let Some(combo) = get(window) else {
        return false;
    };
    let height = text_height(window);
    let field = match combo.is_drawn() {
        true => drawn(window).measure(-1, 0, 0, height + 2),
        false => height + 2,
    };
    let total = info(window).map_or(0, |info| info.frame.height());
    let list_height = with_combo(window, |combo| {
        combo.field = field;
        combo.list_height = (total - combo.height()).max(0);
        combo.list_height
    });

    // The list styles that correspond to those of the combo box.
    let simple = combo.is_simple();
    let mut style = ws::BORDER | 0x1; // LBS_NOTIFY
    style |= match simple {
        true => style::CHILD | style::VISIBLE,
        false => ws::POPUP,
    };
    style |= combo.style & (ws::VERTICAL_SCROLL | ws::HORIZONTAL_SCROLL);
    style |= combo.style & (cbs::OWNER_FIXED | cbs::OWNER_VARIABLE);
    style |= 0x100; // LBS_NOINTEGRALHEIGHT: the height is set by the combo box
    for (own, other) in [
        (cbs::SORT, 0x2),
        (cbs::STRINGS, 0x40),
        (cbs::ALWAYS_BARS, 0x1000),
    ] {
        if combo.style & own != 0 {
            style |= other;
        }
    }
    let class: Vec<u16> = "ComboLBox".encode_utf16().chain([0]).collect();
    let width = client(window).width();
    const LIST_ID: u64 = 1000;
    const EDIT_ID: u64 = 1001;
    let ex_style = style::EX_TOPMOST | style::EX_TOOL | style::EX_NO_ACTIVATE;
    let (ex_style, parent, id) = match simple {
        true => (0, window, LIST_ID),
        false => (ex_style, 0, 0),
    };
    let make =
        |class: &[u16], style: u32, ex_style: u32, size: (i32, i32), parent: u64, id: u64| {
            // SAFETY: the class name is valid during the call.
            unsafe {
                CreateWindowExW(
                    ex_style,
                    class.as_ptr() as u64,
                    core::ptr::null(),
                    style,
                    0,
                    0,
                    size.0,
                    size.1,
                    parent,
                    id,
                    0,
                    window,
                )
            }
        };
    let size = (width, list_height.unwrap_or(0));
    let list = make(&class, style, ex_style, size, parent, id);
    with_combo(window, |combo| combo.list = list);
    if combo.has_edit() {
        let class: Vec<u16> = "Edit".encode_utf16().chain([0]).collect();
        let mut style = style::CHILD | style::VISIBLE | 0x100; // ES_NOHIDESEL
        for (own, other) in [
            (cbs::AUTO_HORIZONTAL, 0x80),
            (cbs::UPPER, 0x8),
            (cbs::LOWER, 0x10),
        ] {
            if combo.style & own != 0 {
                style |= other;
            }
        }
        if !is_enabled(window) {
            style |= style::DISABLED;
        }
        let edit = make(&class, style, 0, (width, field), window, EDIT_ID);
        with_combo(window, |combo| combo.edit = edit);
    }
    resize(window);
    list != 0
}

/// Gives the window the height of the field.
fn resize(window: u64) {
    const QUIET: u32 = swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
    let (Some(combo), Some(info)) = (get(window), info(window)) else {
        return;
    };
    if !combo.is_simple() && info.frame.height() != combo.height() {
        // With the exact height, that of the list does not change.
        SetWindowPos(window, 0, 0, 0, info.frame.width(), combo.height(), QUIET);
    }
    arrange(window);
    invalidate(window, None, true);
}

const F4: u64 = 0x73;

fn press_key(window: u64, key: u64, with_alt: bool) -> bool {
    let Some(combo) = get(window) else {
        return false;
    };
    let toggles = match key {
        _ if combo.is_simple() => false,
        key::UP | key::DOWN if with_alt => true,
        F4 => !with_alt && !combo.extended,
        key::DOWN if combo.extended && !combo.dropped => true,
        _ => false,
    };
    if toggles {
        match combo.dropped {
            true => close(window, true),
            false => open(window),
        }
        return true;
    }
    if with_alt {
        return false;
    }
    match key {
        key::RETURN | key::ESCAPE => close(window, key == key::RETURN),
        _ => {
            send(combo.list, wm::KEY_DOWN, key, 0);
        }
    }
    true
}

/// Message that is passed to the list, if it is only its business.
fn list_message(message: u32) -> Option<u32> {
    Some(match message {
        0x143 => lb::ADD,
        0x144 => lb::DELETE,
        0x146 => lb::GET_COUNT,
        0x147 => lb::GET_CURRENT,
        0x148 => lb::GET_TEXT,
        0x149 => lb::GET_TEXT_LENGTH,
        0x14A => lb::INSERT,
        cb::RESET => lb::RESET,
        0x14C => lb::FIND,
        cb::SELECT_STRING => lb::SELECT_STRING,
        cb::SET_CURRENT => lb::SET_CURRENT,
        0x150 => lb::GET_DATA,
        0x151 => lb::SET_DATA,
        0x158 => lb::FIND_EXACT,
        0x159 => lb::SET_LOCALE,
        0x15A => lb::GET_LOCALE,
        0x15B => lb::GET_TOP,
        0x15C => lb::SET_TOP,
        0x15D => lb::GET_EXTENT,
        0x15E => lb::SET_EXTENT,
        0x161 => lb::RESERVE,
        _ => return None,
    })
}

fn message(window: u64, combo: &Combo, message: u32, wparam: u64, lparam: u64) -> u64 {
    if let Some(inner) = list_message(message) {
        let deletes_chosen = combo.chosen() == wparam as i32;
        let answer = send(combo.list, inner, wparam, lparam);
        const DELETE: u32 = 0x144;
        if let cb::SET_CURRENT | cb::SELECT_STRING | cb::RESET | DELETE = message {
            let chosen = combo.chosen();
            with_combo(window, |combo| combo.before = chosen);
            invalidate(window, None, true);
            let changes_text = match message {
                DELETE => deletes_chosen,
                cb::SELECT_STRING => answer as i32 >= 0,
                _ => chosen >= 0 || wparam as i32 == -1 || message == cb::RESET,
            };
            if changes_text {
                show_chosen(window, message == cb::SELECT_STRING);
            }
            if message == cb::SET_CURRENT && chosen >= 0 {
                send(combo.list, lb::SET_TOP, chosen as u64, 0);
            }
        }
        return if message == cb::RESET { 1 } else { answer };
    }
    match message {
        cb::GET_EDIT_SELECTION | cb::LIMIT_TEXT | cb::SET_EDIT_SELECTION if combo.edit == 0 => {
            ERROR
        }
        cb::GET_EDIT_SELECTION => send(combo.edit, em::GET_SELECTION, wparam, lparam),
        cb::SET_EDIT_SELECTION => {
            let (first, last) = (low(lparam) as i64 as u64, high(lparam) as i64 as u64);
            send(combo.edit, em::SET_SELECTION, first, last);
            1
        }
        cb::LIMIT_TEXT => {
            send(combo.edit, em::SET_LIMIT, wparam, 0);
            1
        }
        // SAFETY: it is a text of the program.
        cb::DIRECTORY => unsafe { directory::list(window, true, wparam, lparam) },
        cb::SHOW => {
            match wparam {
                0 => close(window, false),
                _ => open(window),
            }
            1
        }
        cb::IS_DROPPED => (combo.dropped || combo.is_simple()) as u64,
        cb::GET_DROPPED_RECT => {
            let Some(info) = info(window) else {
                return 0;
            };
            let width = info.frame.width().max(combo.list_width);
            let height = combo.height() + combo.list_height;
            let area = Rect::sized(info.frame.left, info.frame.top, width, height);
            // SAFETY: the sender of the message is responsible for the rectangle.
            unsafe { *(lparam as *mut Rect) = area };
            1
        }
        cb::GET_HEIGHT => match wparam as i32 {
            -1 => combo.field as u64,
            at if combo.style & cbs::OWNER_VARIABLE != 0 => {
                send(combo.list, lb::GET_HEIGHT, at as u64, 0)
            }
            _ => send(combo.list, lb::GET_HEIGHT, 0, 0),
        },
        cb::SET_HEIGHT => {
            let height = lparam as i32;
            if wparam as i32 != -1 {
                let answer = send(combo.list, lb::SET_HEIGHT, wparam, lparam);
                arrange(window);
                return answer;
            }
            if !(1..=0xFF).contains(&height) {
                return ERROR;
            }
            with_combo(window, |combo| combo.field = height);
            resize(window);
            0
        }
        cb::SET_EXTENDED => {
            with_combo(window, |combo| combo.extended = wparam != 0);
            0
        }
        cb::GET_EXTENDED => combo.extended as u64,
        cb::GET_WIDTH | cb::SET_WIDTH => {
            if message == cb::SET_WIDTH {
                with_combo(window, |combo| combo.list_width = wparam as i32);
                arrange(window);
            }
            let set = get(window).map_or(0, |combo| combo.list_width);
            client(window).width().max(set) as u64
        }
        cb::GET_INFO => fill_info(window, lparam) as u64,
        _ => 0,
    }
}

pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    const SET_REDRAW: u32 = 0x0B;
    const ALL_KEYS: u64 = 0x4;
    if message == wm::NC_CREATE {
        // SAFETY: it is the `CREATESTRUCT` of `WM_NCCREATE`.
        let style = unsafe { &*(lparam as *const CreateStruct) }.style;
        let combo = Combo {
            style,
            list: 0,
            edit: 0,
            quiet: false,
            field: 0,
            list_height: 0,
            list_width: 0,
            extended: false,
            dropped: false,
            pressed: false,
            hot: false,
            before: -1,
            wheel: 0,
        };
        COMBOS.lock().insert(window, combo);
        // The scroll bars are for the list, and the border is drawn by the control.
        let bars = ws::VERTICAL_SCROLL | ws::HORIZONTAL_SCROLL | ws::BORDER;
        if let Some(info) = info(window) {
            const CLIENT_EDGE: u32 = 0x200;
            window::set_styles(window, info.style & !bars, info.ex_style & !CLIENT_EDGE);
        }
        return common(window, message, wparam, lparam);
    }
    let Some(combo) = get(window) else {
        return common(window, message, wparam, lparam);
    };
    if (cb::GET_EDIT_SELECTION..=cb::GET_INFO).contains(&message) {
        return self::message(window, &combo, message, wparam, lparam);
    }
    match message {
        wm::CREATE => match create(window) {
            true => 0,
            false => ERROR,
        },
        wm::DESTROY => {
            if combo.list != 0 {
                DestroyWindow(combo.list);
            }
            0
        }
        wm::NC_DESTROY => {
            COMBOS.lock().remove(&window);
            common(window, message, wparam, lparam)
        }
        wm::PAINT | wm::PRINT_CLIENT => {
            paint(window, wparam, |context, area| draw(window, context, area));
            0
        }
        wm::POS_CHANGING => {
            // SAFETY: it is the `WINDOWPOS` of `SetWindowPos`.
            let position = unsafe { &mut *(lparam as *mut Position) };
            if position.flags & swp::NO_SIZE != 0 || combo.field == 0 || position.height == 0 {
                // The size does not change.
            } else if combo.is_simple() {
                let height = (position.height - combo.height()).max(0);
                with_combo(window, |combo| combo.list_height = height);
            } else {
                if position.height > combo.height() {
                    let height = position.height - combo.height();
                    with_combo(window, |combo| combo.list_height = height);
                }
                position.height = combo.height();
            }
            common(window, message, wparam, lparam)
        }
        wm::SIZE => {
            arrange(window);
            invalidate(window, None, true);
            0
        }
        wm::SET_FONT => {
            common(window, message, wparam, 0);
            send(combo.list, wm::SET_FONT, wparam, 0);
            if combo.edit != 0 {
                send(combo.edit, wm::SET_FONT, wparam, 0);
            }
            if !combo.is_drawn() {
                let field = text_height(window) + 2;
                with_combo(window, |combo| combo.field = field);
            }
            resize(window);
            0
        }
        SET_REDRAW => {
            send(combo.list, message, wparam, lparam);
            invalidate(window, None, true);
            0
        }
        wm::GET_TEXT | wm::GET_TEXT_LENGTH | edit::CUT..=edit::UNDO if combo.edit != 0 => {
            send(combo.edit, message, wparam, lparam)
        }
        wm::SET_TEXT if combo.edit != 0 => {
            // SAFETY: the sender of the message is responsible for the text.
            let text = unsafe { units(lparam as *const u16) }.to_vec();
            set_text(window, &text, false);
            1
        }
        // Those of the box and those of the list are for the program.
        wm::CONTROL_COLOR_FIRST..=wm::CONTROL_COLOR_STATIC => {
            send(notified(window), message, wparam, lparam)
        }
        wm::GET_TEXT => {
            let text = chosen_text(&combo);
            // SAFETY: the sender of the message says how much fits.
            unsafe { crate::text::give(&text, lparam as *mut u16, wparam as i32) as u64 }
        }
        wm::GET_TEXT_LENGTH => chosen_text(&combo).len() as u64,
        wm::SET_TEXT => ERROR,
        wm::GET_DIALOG_CODE => {
            // With the list open, Enter and Escape close it.
            let closes = [key::RETURN, key::ESCAPE].contains(&wparam) && lparam != 0;
            0x81 | if combo.dropped && closes { ALL_KEYS } else { 0 }
        }
        wm::SET_FOCUS if combo.edit != 0 => {
            SetFocus(combo.edit);
            send(combo.edit, em::SET_SELECTION, 0, ERROR);
            0
        }
        wm::KILL_FOCUS if combo.edit != 0 => 0,
        wm::SET_FOCUS => {
            invalidate(window, None, true);
            notify(window, cbn::FOCUS);
            0
        }
        wm::KILL_FOCUS => {
            lose_focus(window);
            0
        }
        wm::ENABLE => {
            close(window, false);
            if combo.edit != 0 {
                EnableWindow(combo.edit, wparam as Bool);
            }
            invalidate(window, None, true);
            0
        }
        wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
            if combo.edit == 0 || state().focus != combo.edit {
                SetFocus(window);
            }
            if combo.is_simple() {
                return 0;
            }
            if combo.dropped {
                close(window, false);
                return 0;
            }
            with_combo(window, |combo| combo.pressed = true);
            SetCapture(window);
            open(window);
            0
        }
        wm::MOUSE_MOVE => {
            if !combo.hot && watch_leave(window, true) {
                with_combo(window, |combo| combo.hot = true);
                invalidate(window, None, true);
            }
            if state().capture == window && combo.dropped {
                // It is possible to select without releasing the button.
                let at = to_screen(window, lparam);
                if let Some(list) = info(combo.list)
                    && list.client.contains(at.x, at.y)
                {
                    with_combo(window, |combo| combo.pressed = false);
                    SetCapture(combo.list);
                    listbox::point_to(combo.list, at.x - list.client.left, at.y - list.client.top);
                }
            }
            0
        }
        message::MOUSE_LEAVE => {
            with_combo(window, |combo| combo.hot = false);
            invalidate(window, None, true);
            0
        }
        wm::LEFT_UP => {
            if state().capture == window {
                with_combo(window, |combo| combo.pressed = false);
                match combo.dropped {
                    true => {
                        SetCapture(combo.list);
                    }
                    false => {
                        ReleaseCapture();
                    }
                }
                invalidate(window, None, true);
            }
            0
        }
        wm::WHEEL => {
            const NOTCH: i32 = 120;
            if combo.dropped {
                return send(combo.list, message, wparam, lparam);
            }
            let steps = with_combo(window, |combo| {
                combo.wheel += high(wparam);
                let steps = combo.wheel / NOTCH;
                combo.wheel %= NOTCH;
                steps
            })
            .unwrap_or(0);
            let key = if steps > 0 { key::UP } else { key::DOWN };
            for _ in 0..steps.abs() {
                send(combo.list, wm::KEY_DOWN, key, 0);
            }
            0
        }
        wm::KEY_DOWN => {
            press_key(window, wparam, false);
            0
        }
        wm::SYSTEM_KEY_DOWN => match press_key(window, wparam, true) {
            true => 0,
            false => common(window, message, wparam, lparam),
        },
        wm::CHAR => {
            if wparam != key::RETURN && wparam != key::ESCAPE {
                send(combo.list, message, wparam, lparam);
            }
            0
        }
        _ => common(window, message, wparam, lparam),
    }
}

/// `COMBOBOXINFO`.
#[repr(C)]
pub struct ComboInfo {
    size: u32,
    item: Rect,
    button: Rect,
    state: u32,
    combo: u64,
    text: u64,
    list: u64,
}

fn fill_info(window: u64, target: u64) -> Bool {
    const PRESSED: u32 = 0x8;
    const NO_BUTTON: u32 = 0x8000;
    let target = target as *mut ComboInfo;
    let Some(combo) = get(window) else {
        return FALSE;
    };
    // SAFETY: the program gives a `COMBOBOXINFO`, and its size is checked.
    if target.is_null() || unsafe { (*target).size } as usize != size_of::<ComboInfo>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let (item, button) = combo.places(client(window).width());
    // SAFETY: as above.
    unsafe {
        *target = ComboInfo {
            size: size_of::<ComboInfo>() as u32,
            item,
            button,
            state: match combo.pressed {
                _ if combo.is_simple() => NO_BUTTON,
                true => PRESSED,
                false => 0,
            },
            combo: window,
            text: if combo.edit != 0 { combo.edit } else { window },
            list: combo.list,
        }
    };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetComboBoxInfo(window: u64, target: *mut ComboInfo) -> Bool {
    send(window, cb::GET_INFO, 0, target as u64) as Bool
}
