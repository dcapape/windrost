//! Combo box with icons (`ComboBoxEx32`): an ordinary `ComboBox` whose items are drawn by this
//! control, with their image and their indentation.

use crate::base::{
    Control, Header, client, contains, create, dispatch, drags, give_text, id_of, lower,
    notify_with, parent_of, read_text, redraw, send, set_style, set_window_text, shared, state,
    style_of, wants_wide, window_text,
};
use crate::draw::{clipped, fill, focus, format, line_height, text, theme};
use crate::images::{ImageList_Draw, draw_disabled, size_of_images};
use crate::native::*;
use crate::subclass::{DefSubclassProc, SetWindowSubclass};
use alloc::vec::Vec;

mod cbem {
    pub const INSERT_NARROW: u32 = 0x401;
    pub const SET_IMAGES: u32 = 0x402;
    pub const GET_IMAGES: u32 = 0x403;
    pub const GET_NARROW: u32 = 0x404;
    pub const SET_NARROW: u32 = 0x405;
    pub const GET_COMBO: u32 = 0x406;
    pub const GET_EDIT: u32 = 0x407;
    /// The old one, which changes them all.
    pub const SET_ALL_EXTENDED: u32 = 0x408;
    pub const GET_EXTENDED: u32 = 0x409;
    pub const IS_CHANGED: u32 = 0x40A;
    pub const INSERT: u32 = 0x40B;
    pub const SET: u32 = 0x40C;
    pub const GET: u32 = 0x40D;
    pub const SET_EXTENDED: u32 = 0x40E;
}

/// Messages of the combo box inside.
mod cb {
    pub const FIRST: u32 = 0x140;
    pub const ADD: u32 = 0x143;
    pub const DELETE: u32 = 0x144;
    pub const DIRECTORY: u32 = 0x145;
    pub const GET_CURRENT: u32 = 0x147;
    pub const GET_TEXT: u32 = 0x148;
    pub const GET_TEXT_LENGTH: u32 = 0x149;
    pub const INSERT: u32 = 0x14A;
    pub const RESET: u32 = 0x14B;
    pub const SET_CURRENT: u32 = 0x14E;
    pub const GET_DATA: u32 = 0x150;
    pub const SET_DATA: u32 = 0x151;
    pub const SET_HEIGHT: u32 = 0x153;
    pub const IS_DROPPED: u32 = 0x157;
    pub const FIND_EXACT: u32 = 0x158;
    pub const GET_INFO: u32 = 0x164;
    pub const LAST: u32 = 0x164;
}

mod cbn {
    pub const CHANGED: u64 = 1;
    pub const TEXT_CHANGED: u64 = 5;
    pub const OPENED: u64 = 7;
}

mod mask {
    pub const TEXT: u32 = 1;
    pub const IMAGE: u32 = 2;
    pub const SELECTED: u32 = 4;
    pub const OVERLAY: u32 = 8;
    pub const INDENT: u32 = 0x10;
    pub const DATA: u32 = 0x20;
    /// The program wants what it answers to be stored.
    pub const KEEP: u32 = 0x1000_0000;
}

mod extended {
    pub const NO_IMAGE: u32 = 1;
    pub const NO_INDENT: u32 = 2;
    pub const NO_SIZE_LIMIT: u32 = 8;
    pub const CASE: u32 = 0x10;
    pub const ELLIPSIS: u32 = 0x20;
}

mod cben {
    pub const INSERTED: i32 = -801;
    pub const DELETED: i32 = -802;
    pub const STARTED: i32 = -804;
    /// Those that carry text, for a window that expects it in one form or the other.
    pub const ASK: (i32, i32) = (-807, -800);
    pub const ENDED: (i32, i32) = (-806, -805);
    pub const DRAGGED: (i32, i32) = (-809, -808);
}

/// Why typing ends.
mod why {
    pub const FOCUS: i32 = 1;
    pub const RETURN: i32 = 2;
    pub const ESCAPE: i32 = 3;
    pub const OPENED: i32 = 4;
}

const ERROR: u64 = -1i64 as u64;
/// The program will say the image, and there is none.
const ASK_IMAGE: i32 = -1;
const NO_IMAGE: i32 = -2;
/// How far each indentation step shifts, and the gap after the image.
const INDENT: i32 = 10;
const GAP: i32 = 4;

/// `COMBOBOXEXITEM`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawItem {
    mask: u32,
    at: i64,
    text: u64,
    room: i32,
    image: i32,
    selected: i32,
    overlay: i32,
    indent: i32,
    data: u64,
}

/// `NMCOMBOBOXEX`.
#[repr(C)]
#[derive(Default)]
struct Told {
    header: Header,
    item: RawItem,
}

/// `NMCBEENDEDIT`, in its two forms.
#[repr(C)]
struct Ended<T> {
    header: Header,
    is_changed: i32,
    found: i32,
    text: [T; 260],
    why: i32,
}

/// `NMCBEDRAGBEGIN`.
#[repr(C)]
struct Dragged<T> {
    header: Header,
    item: i32,
    text: [T; 260],
}

/// `DRAWITEMSTRUCT`.
#[repr(C)]
struct Drawn {
    kind: u32,
    id: u32,
    item: i32,
    action: u32,
    state: u32,
    window: u64,
    context: u64,
    area: Rect,
    data: u64,
}

#[derive(Clone)]
struct Item {
    /// Without text, the program says it each time.
    text: Option<Vec<u16>>,
    image: i32,
    selected: i32,
    overlay: i32,
    indent: i32,
    data: u64,
}

impl Default for Item {
    fn default() -> Self {
        Self {
            text: Some(Vec::new()),
            image: NO_IMAGE,
            selected: NO_IMAGE,
            overlay: 0,
            indent: 0,
            data: 0,
        }
    }
}

struct ComboEx {
    combo: u64,
    edit: u64,
    items: Vec<Item>,
    /// What is shown in the text box.
    shown: Item,
    images: u64,
    extended: u32,
    font: u64,
    is_changed: bool,
    is_editing: bool,
    /// It is changing the size of the two windows.
    is_sizing: bool,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<ComboEx>(window, message, w, l) }
}

fn is_narrow(window: u64) -> bool {
    !wants_wide(window, parent_of(window))
}

fn either(codes: (i32, i32), narrow: bool) -> i32 {
    if narrow { codes.1 } else { codes.0 }
}

impl Item {
    /// Changes whatever the mask says.
    unsafe fn set(&mut self, raw: &RawItem, narrow: bool) {
        if raw.mask & mask::TEXT != 0 {
            // SAFETY: it is a text of the caller's, or the mark that it will say it later.
            self.text = (raw.text != ERROR).then(|| unsafe { read_text(raw.text, narrow) });
        }
        for (flag, value, own) in [
            (mask::IMAGE, raw.image, &mut self.image),
            (mask::SELECTED, raw.selected, &mut self.selected),
            (mask::OVERLAY, raw.overlay, &mut self.overlay),
            (mask::INDENT, raw.indent, &mut self.indent),
        ] {
            if raw.mask & flag != 0 {
                *own = value;
            }
        }
        if raw.mask & mask::DATA != 0 {
            self.data = raw.data;
        }
    }
}

/// The item with everything the program has to say. -1 is that of the text box.
fn resolved(window: u64, at: i32) -> Item {
    const ROOM: usize = 260;
    let own = |control: &mut ComboEx| match usize::try_from(at) {
        Ok(at) => control.items.get(at).cloned(),
        Err(_) => Some(control.shown.clone()),
    };
    let Some(mut item) = state::<ComboEx>(window).and_then(own) else {
        return Item::default();
    };
    let mut wanted = 0;
    for (flag, is_missing) in [
        (mask::TEXT, item.text.is_none()),
        (mask::IMAGE, item.image == ASK_IMAGE),
        (mask::SELECTED, item.selected == ASK_IMAGE),
        (mask::OVERLAY, item.overlay == ASK_IMAGE),
        (mask::INDENT, item.indent == ASK_IMAGE),
    ] {
        if is_missing {
            wanted |= flag;
        }
    }
    if wanted == 0 {
        return item;
    }
    let narrow = is_narrow(window);
    let mut room = [0u16; ROOM];
    let mut told = Told {
        header: Header::default(),
        item: RawItem {
            mask: wanted,
            at: at.into(),
            text: room.as_mut_ptr() as u64,
            room: ROOM as i32,
            data: item.data,
            ..RawItem::default()
        },
    };
    notify_with(window, either(cben::ASK, narrow), &mut told);
    let keeps = told.item.mask & mask::KEEP != 0;
    told.item.mask = wanted;
    // SAFETY: it is what the program gives, or the space from here.
    unsafe { item.set(&told.item, narrow) };
    if keeps
        && let Some(control) = state::<ComboEx>(window)
        && let Some(own) = usize::try_from(at)
            .ok()
            .and_then(|at| control.items.get_mut(at))
    {
        *own = item.clone();
    }
    item
}

fn text_of(window: u64, at: i32) -> Vec<u16> {
    resolved(window, at).text.unwrap_or_default()
}

fn count(window: u64) -> usize {
    state::<ComboEx>(window).map_or(0, |control| control.items.len())
}

/// Leaves the window as tall as the closed combo box.
fn fit(window: u64) {
    let Some(control) = state::<ComboEx>(window).filter(|control| !control.is_sizing) else {
        return;
    };
    let combo = control.combo;
    if combo == 0 {
        return;
    }
    control.is_sizing = true;
    let area = client(window);
    crate::base::place(combo, &area);
    let height = crate::base::place_in(combo, window).height();
    if height != area.height() {
        const QUIET: u32 = swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
        let own = crate::base::place_in(window, 0);
        let height = own.height() - area.height() + height;
        // SAFETY: no lleva punteros.
        unsafe { SetWindowPos(window, 0, 0, 0, own.width(), height, QUIET) };
    }
    if let Some(control) = state::<ComboEx>(window) {
        control.is_sizing = false;
    }
}

/// The height of the items, according to the font and the images.
fn set_heights(window: u64) {
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    let image = match control.extended & extended::NO_SIZE_LIMIT {
        0 => size_of_images(control.images).map_or(0, |(_, height)| height),
        _ => 0,
    };
    let combo = control.combo;
    let height = (line_height(control.font) + 2).max(image) as u64;
    send(combo, cb::SET_HEIGHT, ERROR, height);
    send(combo, cb::SET_HEIGHT, 0, height);
    fit(window);
    set_margin(window);
}

/// The gap for the image in the text box.
fn image_room(window: u64) -> i32 {
    let Some(control) = state::<ComboEx>(window) else {
        return 0;
    };
    match size_of_images(control.images) {
        Some((width, _)) if control.extended & extended::NO_INDENT == 0 => width + GAP,
        _ => 0,
    }
}

fn set_margin(window: u64) {
    const SET_MARGINS: u32 = 0xD3;
    const LEFT: u64 = 1;
    let room = image_room(window);
    if let Some(edit) = state::<ComboEx>(window).map(|control| control.edit)
        && edit != 0
    {
        send(edit, SET_MARGINS, LEFT, room as u64);
        redraw(edit);
    }
}

/// The selection goes to the text box.
fn show_chosen(window: u64) {
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    let chosen = send(control.combo, cb::GET_CURRENT, 0, 0) as i32;
    let edit = control.edit;
    if chosen < 0 {
        control.shown = Item::default();
    } else {
        let item = resolved(window, chosen);
        let written = item.text.clone().unwrap_or_default();
        let Some(control) = state::<ComboEx>(window) else {
            return;
        };
        control.shown = item;
        if edit != 0 && window_text(edit) != written {
            set_window_text(edit, &written);
        }
    }
    if edit != 0 {
        redraw(edit);
    }
    if let Some(control) = state::<ComboEx>(window) {
        redraw(control.combo);
    }
}

unsafe fn insert(window: u64, raw: &RawItem, narrow: bool) -> i32 {
    let mut item = Item::default();
    // SAFETY: the caller guarantees it.
    unsafe { item.set(raw, narrow) };
    let count = count(window);
    let at = match raw.at {
        -1 => count,
        at => at as usize,
    };
    let Some(control) = state::<ComboEx>(window).filter(|_| at <= count) else {
        return -1;
    };
    let combo = control.combo;
    let text: Vec<u16> = item.text.iter().flatten().copied().chain([0]).collect();
    control.items.insert(at, item);
    send(combo, cb::INSERT, at as u64, text.as_ptr() as u64);
    let mut told = Told {
        header: Header::default(),
        item: RawItem {
            at: at as i64,
            ..*raw
        },
    };
    notify_with(window, cben::INSERTED, &mut told);
    at as i32
}

unsafe fn change(window: u64, raw: &RawItem, narrow: bool) -> bool {
    let Some(control) = state::<ComboEx>(window) else {
        return false;
    };
    let (combo, edit) = (control.combo, control.edit);
    if raw.at == -1 {
        // That of the text box. SAFETY: the caller guarantees it.
        unsafe { control.shown.set(raw, narrow) };
        if edit != 0 {
            if raw.mask & mask::TEXT != 0 {
                let text = text_of(window, -1);
                set_window_text(edit, &text);
            }
            redraw(edit);
        }
        return true;
    }
    let found = usize::try_from(raw.at)
        .ok()
        .and_then(|at| control.items.get_mut(at));
    let Some(item) = found else {
        return false;
    };
    // SAFETY: as above.
    unsafe { item.set(raw, narrow) };
    if send(combo, cb::GET_CURRENT, 0, 0) as i64 as i32 == raw.at as i32 {
        show_chosen(window);
    }
    redraw(combo);
    true
}

unsafe fn get(window: u64, raw: &mut RawItem, narrow: bool) -> bool {
    if raw.at < -1 || raw.at >= count(window) as i64 {
        return false;
    }
    let mut item = resolved(window, raw.at as i32);
    let edit = state::<ComboEx>(window).map_or(0, |control| control.edit);
    if raw.at == -1 && edit != 0 {
        item.text = Some(window_text(edit));
    }
    if raw.mask & mask::TEXT != 0 {
        let text = item.text.unwrap_or_default();
        // SAFETY: what the caller says fits.
        unsafe { give_text(&text, raw.text, raw.room, narrow) };
    }
    for (flag, own, target) in [
        (mask::IMAGE, item.image, &mut raw.image),
        (mask::SELECTED, item.selected, &mut raw.selected),
        (mask::OVERLAY, item.overlay, &mut raw.overlay),
        (mask::INDENT, item.indent, &mut raw.indent),
    ] {
        if raw.mask & flag != 0 {
            *target = own;
        }
    }
    if raw.mask & mask::DATA != 0 {
        raw.data = item.data;
    }
    true
}

fn delete(window: u64, at: usize) -> u64 {
    let Some(control) = state::<ComboEx>(window) else {
        return ERROR;
    };
    if at >= control.items.len() {
        return ERROR;
    }
    let combo = control.combo;
    let item = control.items.remove(at);
    let left = send(combo, cb::DELETE, at as u64, 0);
    let mut told = Told::default();
    told.item.mask = mask::DATA;
    told.item.at = at as i64;
    told.item.data = item.data;
    notify_with(window, cben::DELETED, &mut told);
    left
}

fn find(window: u64, after: i32, wanted: &[u16]) -> i32 {
    let is_exact =
        state::<ComboEx>(window).is_some_and(|control| control.extended & extended::CASE != 0);
    let count = count(window) as i32;
    let start = if (0..count).contains(&after) {
        after + 1
    } else {
        0
    };
    let same = |at: &i32| {
        let text = text_of(window, *at);
        match is_exact {
            true => text == wanted,
            false => lower(&text) == lower(wanted),
        }
    };
    (start..count).chain(0..start).find(same).unwrap_or(-1)
}

// Typing in the text box.

fn start_editing(window: u64) {
    if let Some(control) = state::<ComboEx>(window)
        && !control.is_editing
    {
        control.is_editing = true;
        control.is_changed = false;
        notify_with(window, cben::STARTED, &mut Header::default());
    }
}

/// Notifies that typing has ended. Says whether the program does not prevent it.
fn end_editing(window: u64, why: i32) -> bool {
    let Some(control) = state::<ComboEx>(window).filter(|control| control.is_editing) else {
        return true;
    };
    let (edit, is_changed) = (control.edit, control.is_changed as i32);
    control.is_editing = false;
    let text = window_text(edit);
    let found = match why {
        why::ESCAPE => send(control.combo, cb::GET_CURRENT, 0, 0) as i32,
        _ => find(window, -1, &text),
    };
    let narrow = is_narrow(window);
    let code = either(cben::ENDED, narrow);
    let is_refused = match narrow {
        true => {
            let mut ended = Ended {
                header: Header::default(),
                is_changed,
                found,
                text: [0u8; 260],
                why,
            };
            // SAFETY: what is stated fits.
            unsafe { give_text(&text, ended.text.as_mut_ptr() as u64, 260, true) };
            notify_with(window, code, &mut ended)
        }
        false => {
            let mut ended = Ended {
                header: Header::default(),
                is_changed,
                found,
                text: [0u16; 260],
                why,
            };
            // SAFETY: what is stated fits.
            unsafe { give_text(&text, ended.text.as_mut_ptr() as u64, 260, false) };
            notify_with(window, code, &mut ended)
        }
    } != 0;
    if let Some(control) = state::<ComboEx>(window) {
        control.is_changed = false;
        // With Enter it is possible to go on typing.
        control.is_editing |= why != why::FOCUS;
    }
    !is_refused
}

/// The place of the image in the text box.
fn edit_image(window: u64, edit: u64) -> Rect {
    let area = client(edit);
    let images = state::<ComboEx>(window).map_or(0, |control| control.images);
    match size_of_images(images) {
        Some((width, height)) if image_room(window) > 0 => {
            Rect::sized(0, (area.height() - height) / 2, width, height)
        }
        _ => Rect::default(),
    }
}

/// With the text box at hand, its image is also dragged.
fn drag(window: u64) {
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    let item = send(control.combo, cb::GET_CURRENT, 0, 0) as i32;
    let text = window_text(control.edit);
    let narrow = is_narrow(window);
    let code = either(cben::DRAGGED, narrow);
    if narrow {
        let mut dragged = Dragged {
            header: Header::default(),
            item,
            text: [0u8; 260],
        };
        // SAFETY: what is stated fits.
        unsafe { give_text(&text, dragged.text.as_mut_ptr() as u64, 260, true) };
        notify_with(window, code, &mut dragged);
        return;
    }
    let mut dragged = Dragged {
        header: Header::default(),
        item,
        text: [0u16; 260],
    };
    // SAFETY: what is stated fits.
    unsafe { give_text(&text, dragged.text.as_mut_ptr() as u64, 260, false) };
    notify_with(window, code, &mut dragged);
}

unsafe extern "system" fn watch_edit(
    edit: u64,
    message: u32,
    w: u64,
    l: u64,
    _: u64,
    window: u64,
) -> u64 {
    let combo = state::<ComboEx>(window).map_or(0, |control| control.combo);
    let is_dropped = || send(combo, cb::IS_DROPPED, 0, 0) != 0;
    match message {
        wm::PAINT => {
            let result = unsafe { DefSubclassProc(edit, message, w, l) };
            let place = edit_image(window, edit);
            if !place.is_empty() {
                let item = resolved(window, -1);
                // SAFETY: the context is given back here.
                unsafe {
                    let context = GetDC(edit);
                    fill(context, &place, theme::window());
                    draw_image(window, context, &item, false, (place.left, place.top));
                    ReleaseDC(edit, context);
                }
            }
            return result;
        }
        wm::SET_FOCUS => {
            let result = unsafe { DefSubclassProc(edit, message, w, l) };
            start_editing(window);
            return result;
        }
        wm::KILL_FOCUS => {
            end_editing(window, why::FOCUS);
        }
        wm::KEY_DOWN if w == key::RETURN && !is_dropped() => {
            if end_editing(window, why::RETURN) {
                let found = find(window, -1, &window_text(edit));
                if found >= 0 && send(combo, cb::GET_CURRENT, 0, 0) as i32 != found {
                    send(window, cb::SET_CURRENT, found as u64, 0);
                }
            }
            return 0;
        }
        wm::KEY_DOWN if w == key::ESCAPE && !is_dropped() => {
            if end_editing(window, why::ESCAPE) {
                // What was there comes back.
                let text = text_of(window, -1);
                set_window_text(edit, &text);
            }
            return 0;
        }
        wm::CHAR if w == key::RETURN || w == key::ESCAPE => return 0,
        wm::LEFT_DOWN if contains(&edit_image(window, edit), low(l), high(l)) => {
            // SAFETY: no lleva punteros.
            unsafe { SetFocus(edit) };
            if drags(edit, low(l), high(l)) {
                drag(window);
            }
            return 0;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(edit, message, w, l) }
}

fn draw_image(window: u64, context: u64, item: &Item, selected: bool, (x, y): (i32, i32)) {
    const TRANSPARENT: u32 = 1;
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    if control.extended & extended::NO_IMAGE != 0 {
        return;
    }
    let image = match selected && item.selected >= 0 {
        true => item.selected,
        false => item.image,
    };
    if image < 0 {
        return;
    }
    if !crate::base::is_enabled(window) {
        return draw_disabled(control.images, image, context, x, y);
    }
    let overlay = (item.overlay.max(0) as u32 & 0xF) << 8;
    ImageList_Draw(control.images, image, context, x, y, TRANSPARENT | overlay);
}

fn draw(window: u64, drawn: &Drawn) {
    const SELECTED: u32 = 0x1;
    const DISABLED: u32 = 0x4;
    const FIELD: u32 = 0x1000;
    let is_field = drawn.state & FIELD != 0;
    // The field already has its background.
    let is_marked = drawn.state & SELECTED != 0 && !is_field;
    let area = drawn.area;
    if !is_field {
        let back = if is_marked {
            theme::accent()
        } else {
            theme::window()
        };
        fill(drawn.context, &area, back);
    }
    if drawn.item < 0 {
        return;
    }
    let item = resolved(window, drawn.item);
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    let is_cut = control.extended & extended::ELLIPSIS != 0;
    let mut left = area.left + 2;
    if !is_field {
        left += item.indent.max(0) * INDENT;
    }
    let room = image_room(window);
    clipped(drawn.context, &area, || {
        if let Some((_, height)) = size_of_images(control.images) {
            let top = area.top + (area.height() - height) / 2;
            draw_image(window, drawn.context, &item, is_marked, (left, top));
        }
        let place = Rect {
            left: left + room,
            ..area
        };
        let color = match (is_marked, drawn.state & DISABLED != 0) {
            (_, true) => theme::text_disabled(),
            (true, _) => theme::accent_text(),
            _ => theme::text(),
        };
        let options = match is_cut {
            true => format::LINE,
            false => format::LINE & !format::END_ELLIPSIS,
        };
        let name = item.text.unwrap_or_default();
        text(drawn.context, &name, &place, options, color);
    });
    if is_field && drawn.state & SELECTED != 0 {
        focus(drawn.context, &area);
    }
}

fn set_extended(window: u64, which: u32, value: u32) -> u64 {
    let Some(control) = state::<ComboEx>(window) else {
        return 0;
    };
    let old = control.extended;
    control.extended = old & !which | value & which;
    if control.extended != old {
        set_heights(window);
        if let Some(control) = state::<ComboEx>(window) {
            redraw(control.combo);
        }
    }
    old as u64
}

/// A message of ordinary combo boxes.
unsafe fn combo_message(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(control) = state::<ComboEx>(window) else {
        return 0;
    };
    let combo = control.combo;
    match message {
        // Items are only set with its own messages.
        cb::ADD | cb::INSERT | cb::DIRECTORY => ERROR,
        cb::DELETE => delete(window, w as u32 as usize),
        cb::RESET => {
            while count(window) > 0 {
                delete(window, count(window) - 1);
            }
            send(combo, message, w, l);
            show_chosen(window);
            0
        }
        cb::SET_CURRENT => {
            let result = send(combo, message, w, l);
            show_chosen(window);
            result
        }
        cb::GET_DATA | cb::SET_DATA => {
            let Some(item) = control.items.get_mut(w as u32 as usize) else {
                return ERROR;
            };
            match message {
                cb::GET_DATA => item.data,
                _ => {
                    item.data = l;
                    0
                }
            }
        }
        cb::GET_TEXT | cb::GET_TEXT_LENGTH => {
            let at = w as i32;
            if at < 0 || at as usize >= control.items.len() {
                return ERROR;
            }
            let text = text_of(window, at);
            if message == cb::GET_TEXT {
                // SAFETY: the caller has asked beforehand how much it takes.
                unsafe { give_text(&text, l, i32::MAX, false) };
            }
            text.len() as u64
        }
        cb::FIND_EXACT => {
            // SAFETY: it is a text of the caller's.
            let wanted = unsafe { read_text(l, false) };
            find(window, w as i32, &wanted) as i64 as u64
        }
        cb::SET_HEIGHT => {
            let result = send(combo, message, w, l);
            fit(window);
            result
        }
        _ => send(combo, message, w, l),
    }
}

/// `COMBOBOXINFO`.
#[repr(C)]
#[derive(Default)]
struct Info {
    size: u32,
    item: Rect,
    button: Rect,
    state: u32,
    combo: u64,
    edit: u64,
    list: u64,
}

/// Creates the combo box that goes inside.
fn build(window: u64, style: u32) {
    /// The type, uppercase and lowercase and so on: what does not affect who draws or the order.
    const KEPT: u32 = 0x3 | 0x40 | 0x80 | 0x400 | 0x800 | 0x2000 | 0x4000;
    const OWN: u32 = 0x10 | 0x200;
    const KIND: u32 = 3;
    const LIST_ONLY: u32 = 3;
    let bars = style & (ws::VERTICAL_SCROLL | ws::HORIZONTAL_SCROLL);
    let own = ws::CHILD | ws::VISIBLE | ws::CLIP_SIBLINGS | OWN | bars | style & KEPT;
    let area = client(window);
    let combo = create("ComboBox", &[], (0, own), area, window, id_of(window));
    let mut info = Info {
        size: size_of::<Info>() as u32,
        ..Info::default()
    };
    send(combo, cb::GET_INFO, 0, &raw mut info as u64);
    let Some(control) = state::<ComboEx>(window) else {
        return;
    };
    control.combo = combo;
    if style & KIND != LIST_ONLY && info.edit != combo {
        control.edit = info.edit;
        // SAFETY: the function is from here, and this control outlives its box.
        unsafe { SetWindowSubclass(info.edit, Some(watch_edit), 0, window) };
    }
    set_heights(window);
}

impl Control for ComboEx {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            combo: 0,
            edit: 0,
            items: Vec::new(),
            shown: Item::default(),
            images: 0,
            extended: 0,
            font: 0,
            is_changed: false,
            is_editing: false,
            is_sizing: false,
        }
    }

    /// The bars are for the list, and the combo box draws the border.
    fn created(window: u64) {
        let bars = ws::VERTICAL_SCROLL | ws::HORIZONTAL_SCROLL | ws::BORDER;
        set_style(window, style_of(window) & !bars);
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const GET_TEXT: u32 = 0xD;
        const GET_TEXT_LENGTH: u32 = 0xE;
        const SET_REDRAW: u32 = 0xB;
        let Some(control) = state::<Self>(window) else {
            return 0;
        };
        match message {
            wm::CREATE => {
                // SAFETY: it is a `CREATESTRUCTW`.
                let style = unsafe { (*(l as *const Creation)).style };
                build(window, style);
                0
            }
            wm::SIZE => {
                fit(window);
                0
            }
            cbem::INSERT | cbem::INSERT_NARROW => {
                let narrow = message == cbem::INSERT_NARROW;
                // SAFETY: it is a `COMBOBOXEXITEM`, or nothing.
                match unsafe { (l as *const RawItem).as_ref() } {
                    // SAFETY: as above.
                    Some(raw) => unsafe { insert(window, raw, narrow) as i64 as u64 },
                    None => ERROR,
                }
            }
            cbem::SET | cbem::SET_NARROW => {
                // SAFETY: it is a `COMBOBOXEXITEM`, or nothing.
                unsafe { (l as *const RawItem).as_ref() }
                    .is_some_and(|raw| unsafe { change(window, raw, message == cbem::SET_NARROW) })
                    as u64
            }
            cbem::GET | cbem::GET_NARROW => {
                // SAFETY: it is a `COMBOBOXEXITEM`, or nothing.
                unsafe { (l as *mut RawItem).as_mut() }
                    .is_some_and(|raw| unsafe { get(window, raw, message == cbem::GET_NARROW) })
                    as u64
            }
            cbem::SET_IMAGES => {
                let old = core::mem::replace(&mut control.images, l);
                set_heights(window);
                if let Some(control) = state::<Self>(window) {
                    redraw(control.combo);
                }
                old
            }
            cbem::GET_IMAGES => control.images,
            cbem::GET_COMBO => control.combo,
            cbem::GET_EDIT => control.edit,
            cbem::SET_ALL_EXTENDED => set_extended(window, !0, w as u32),
            cbem::SET_EXTENDED => match w as u32 {
                0 => set_extended(window, !0, l as u32),
                which => set_extended(window, which, l as u32),
            },
            cbem::GET_EXTENDED => control.extended as u64,
            cbem::IS_CHANGED => control.is_changed as u64,
            // SAFETY: the pointers belong to whoever sends the message.
            cb::FIRST..=cb::LAST => unsafe { combo_message(window, message, w, l) },
            wm::DRAW_ITEM => {
                // SAFETY: it is a `DRAWITEMSTRUCT` of the combo box.
                draw(window, unsafe { &*(l as *const Drawn) });
                1
            }
            wm::MEASURE_ITEM => 1,
            wm::COMMAND => {
                let code = w >> 16 & 0xFFFF;
                match code {
                    cbn::CHANGED => {
                        show_chosen(window);
                    }
                    cbn::TEXT_CHANGED => control.is_changed = true,
                    cbn::OPENED if control.edit != 0 => {
                        end_editing(window, why::OPENED);
                    }
                    _ => {}
                }
                let id = id_of(window) as u16 as u64;
                send(parent_of(window), message, code << 16 | id, window)
            }
            wm::SET_FOCUS => {
                // SAFETY: no lleva punteros.
                unsafe { SetFocus(control.combo) };
                0
            }
            wm::SET_FONT => {
                control.font = w;
                send(control.combo, message, w, l);
                set_heights(window);
                0
            }
            wm::GET_FONT => control.font,
            wm::ENABLE => {
                // SAFETY: it is from here.
                unsafe { EnableWindow(control.combo, w as i32) };
                0
            }
            wm::SET_TEXT | GET_TEXT | GET_TEXT_LENGTH | SET_REDRAW if control.combo != 0 => {
                send(control.combo, message, w, l)
            }
            wm::CONTROL_COLOR_FIRST..=wm::CONTROL_COLOR_STATIC => {
                send(parent_of(window), message, w, l)
            }
            wm::GET_DIALOG_CODE => 0x81,
            wm::ERASE_BACKGROUND => 1,
            _ => shared(window, message, w, l),
        }
    }
}
