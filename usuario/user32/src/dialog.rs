//! Dialogs: those described in the resources of a program, the order of their controls and the keys
//! that operate them. `MessageBox` is one too.

use crate::controls::{self, CLICK, GET_CHECK, SET_CHECK, SET_STYLE, is_button};
use crate::default::DefWindowProcW;
use crate::graphics::{self, measure};
use crate::input::GetKeyState;
use crate::message::{
    self, DispatchMessageW, GetMessageW, PeekMessageW, PostQuitMessage, SendMessageA,
    TranslateMessage, post, send,
};
use crate::native::*;
use crate::notice::{self, SetFocus, activate, has_focus};
use crate::paint::{GetDC, ReleaseDC, UpdateWindow};
use crate::text::{is_number, lower, wide};
use crate::window::{
    self, CreateWindowExW, DestroyWindow, EnableWindow, GetDlgItem, GetWindowLongPtrW, IsChild,
    IsWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, swp, with,
};
use crate::{Bool, FALSE, Procedure, TRUE, icon, menu};
use alloc::vec::Vec;

/// What is stored for a dialog besides what any window has.
pub struct Dialog {
    /// The size of four units horizontally and eight vertically.
    base: (i32, i32),
    /// The font that was created for it.
    font: u64,
    /// Identifier of the button that is pressed with Enter, or zero.
    default: u32,
    /// What it has ended with, if it has ended.
    result: Option<i64>,
    /// Which one had the keyboard when it stopped being active.
    focus: u64,
    /// The owner, if it was disabled when opening it.
    blocked: u64,
}

/// The system font in Windows, used for measuring if the dialog does not name another.
const SYSTEM_BASE: (i32, i32) = (8, 16);

impl Dialog {
    const fn new() -> Self {
        Self {
            base: SYSTEM_BASE,
            font: 0,
            default: 0,
            result: None,
            focus: 0,
            blocked: 0,
        }
    }
}

/// Bytes that the class reserves, and what is in them.
pub const EXTRA: i32 = 30;
const RESULT: i32 = 0;
const PROCEDURE: i32 = 8;
/// For the program.
pub const USER: i32 = 16;

pub const OK: u64 = 1;
pub const CANCEL: u64 = 2;

/// `DM_SETDEFID`.
pub const SET_DEFAULT: u32 = 0x0401;
/// `DS_NOIDLEMSG`: the owner is not notified when there is nothing left to do.
pub const NO_IDLE: u32 = 0x100;

/// Dialog messages.
mod dm {
    pub const INIT_DIALOG: u32 = 0x0110;
    pub const NEXT_CONTROL: u32 = 0x0028;
    pub const GET_DEFAULT: u32 = 0x0400;
    pub const REPOSITION: u32 = 0x0402;
    pub const HAS_DEFAULT: u64 = 0x534B;
}

/// What a control answers to `WM_GETDLGCODE`.
mod code {
    pub const WANT_ARROWS: u64 = 0x1;
    pub const WANT_TAB: u64 = 0x2;
    pub const WANT_ALL: u64 = 0x4;
    pub const HAS_SELECTION: u64 = 0x8;
    pub const DEFAULT_BUTTON: u64 = 0x10;
    pub const PUSH_BUTTON: u64 = 0x20;
    pub const RADIO: u64 = 0x40;
    pub const WANT_CHARACTERS: u64 = 0x80;
    pub const STATIC: u64 = 0x100;
    pub const BUTTON: u64 = 0x2000;
}

fn with_dialog<T>(window: u64, action: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    with(window, |window| window.dialog.as_mut().map(action)).flatten()
}

/// Programs also make dialogs with classes of their own.
fn make_dialog(window: u64) {
    with(window, |window| {
        window.dialog.get_or_insert_with(Dialog::new);
    });
}

pub fn set_procedure(dialog: u64, procedure: Procedure) {
    SetWindowLongPtrW(dialog, PROCEDURE, procedure as usize as i64);
}

fn is_dialog(window: u64) -> bool {
    with(window, |window| window.dialog.is_some()) == Some(true)
}

fn dialog_code(control: u64) -> u64 {
    send(control, wm::GET_DIALOG_CODE, 0, 0)
}

// Order of the controls.

fn is_usable(info: &WindowInfo) -> bool {
    info.style & (style::VISIBLE | style::DISABLED) == style::VISIBLE
}

fn is_container(info: &WindowInfo) -> bool {
    info.ex_style & ws::EX_CONTROL_PARENT != 0
}

/// The controls of a dialog, and those of the panels that allow it.
fn flat(window: u64) -> Vec<(u64, WindowInfo)> {
    let mut all = Vec::new();
    for child in children(window) {
        let Some(info) = info(child) else {
            continue;
        };
        if !is_container(&info) {
            all.push((child, info));
        } else if is_usable(&info) {
            all.extend(flat(child));
        }
    }
    all
}

/// The control that is in the list and is `window` or contains it.
fn place_of(all: &[(u64, WindowInfo)], dialog: u64, window: u64) -> Option<usize> {
    let mut window = window;
    while window != 0 && window != dialog {
        if let Some(at) = all.iter().position(|&(other, _)| other == window) {
            return Some(at);
        }
        window = info(window)?.parent;
    }
    None
}

/// Positions in a list after a given one, wrapping around, and finally itself.
fn around(count: usize, from: Option<usize>, backwards: bool) -> impl Iterator<Item = usize> {
    let start = from.unwrap_or(if backwards { 0 } else { count.max(1) - 1 });
    (1..=count).map(move |step| match backwards {
        false => (start + step) % count,
        true => (start + count - step) % count,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextDlgTabItem(dialog: u64, control: u64, previous: Bool) -> u64 {
    if info(dialog).is_none() {
        return 0;
    }
    if control != 0 && control != dialog && IsChild(dialog, control) == 0 {
        return 0;
    }
    if control == 0 && previous != 0 {
        return 0; // like Windows: going backwards requires saying from where
    }
    let all = flat(dialog);
    let from = place_of(&all, dialog, control);
    around(all.len(), from, previous != 0)
        .find(|&at| all[at].1.style & ws::TAB_STOP != 0 && is_usable(&all[at].1))
        .map_or(control, |at| all[at].0)
}

/// Those of the same group: from the one with `WS_GROUP` to the next one that has it.
pub fn group(control: u64) -> Vec<(u64, WindowInfo)> {
    let parent = info(control).map_or(0, |info| info.parent);
    let siblings = children(parent).into_iter();
    let siblings: Vec<_> = siblings.filter_map(|s| Some((s, info(s)?))).collect();
    let Some(at) = siblings.iter().position(|&(other, _)| other == control) else {
        return Vec::new();
    };
    // Those before the first group follow the last one.
    let starts = |at: &usize| siblings[*at].1.style & ws::GROUP != 0;
    let count = siblings.len();
    let first = (0..count).map(|back| (at + count - back) % count);
    let first = first.into_iter().find(starts).unwrap_or(0);
    let rest = (1..count).map(|step| (first + step) % count);
    let rest = rest.take_while(|at| !starts(at));
    let group = core::iter::once(first).chain(rest);
    group.map(|at| siblings[at]).collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextDlgGroupItem(dialog: u64, control: u64, previous: Bool) -> u64 {
    if info(dialog).is_none() {
        return 0;
    }
    if control != 0 && IsChild(dialog, control) == 0 {
        return 0;
    }
    if control == 0 && previous != 0 {
        return 0;
    }
    let first = children(dialog).first().copied().unwrap_or(0);
    if control == 0 && info(first).is_some_and(|info| is_usable(&info)) {
        return first;
    }
    let control = if control == 0 { first } else { control };
    let all = group(control);
    let at = all.iter().position(|&(other, _)| other == control);
    around(all.len(), at, previous != 0)
        .find(|&at| is_usable(&all[at].1))
        .map_or(control, |at| all[at].0)
}

// Button that is pressed with Enter.

fn set_default_look(button: u64, default: bool) {
    let wanted = match default {
        true => code::PUSH_BUTTON,
        false => code::DEFAULT_BUTTON,
    };
    if button != 0 && dialog_code(button) & wanted != 0 {
        send(button, SET_STYLE, default as u64, 1);
    }
}

fn default_button(dialog: u64) -> u64 {
    flat(dialog)
        .into_iter()
        .map(|(control, _)| control)
        .find(|&control| dialog_code(control) & code::DEFAULT_BUTTON != 0)
        .unwrap_or(0)
}

/// The button with the keyboard is the one pressed with Enter; if it is not a button, it is the
/// dialog's again.
fn mark_default(dialog: u64, focused: u64) {
    const PUSH: u64 = code::DEFAULT_BUTTON | code::PUSH_BUTTON;
    let next = match dialog_code(focused) & PUSH {
        0 if is_dialog(dialog) => {
            let id = with_dialog(dialog, |dialog| dialog.default).unwrap_or(0);
            GetDlgItem(dialog, id as i32)
        }
        0 => return,
        _ => focused,
    };
    let old = default_button(dialog);
    if old != next {
        set_default_look(old, false);
        set_default_look(next, true);
    }
}

fn set_default(dialog: u64, id: u32) {
    const PUSH: u64 = code::DEFAULT_BUTTON | code::PUSH_BUTTON;
    let button = GetDlgItem(dialog, id as i32);
    if button != 0 && dialog_code(button) & PUSH != 0 {
        let old = default_button(dialog);
        if old != button {
            set_default_look(old, false);
        }
        set_default_look(button, true);
    }
    with_dialog(dialog, |dialog| dialog.default = id);
}

/// Takes the keyboard to a control. Text ones end up selected.
fn focus_on(dialog: u64, control: u64) {
    const SELECT: u32 = 0xB1;
    if control == 0 {
        return;
    }
    if dialog_code(control) & code::HAS_SELECTION != 0 {
        send(control, SELECT, 0, u64::MAX);
    }
    SetFocus(control);
    mark_default(dialog, control);
}

// The class function.

/// The program's function.
fn ask(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    match GetWindowLongPtrW(window, PROCEDURE) as u64 {
        0 => 0,
        procedure => {
            // SAFETY: it is the one the program has given for this.
            let procedure = unsafe { core::mem::transmute::<u64, Procedure>(procedure) };
            message::call(procedure, window, message, wparam, lparam)
        }
    }
}

fn save_focus(window: u64) {
    if has_focus(window) && state().focus != window {
        let focus = state().focus;
        with_dialog(window, |dialog| dialog.focus = focus);
    }
}

fn restore_focus(window: u64) {
    let saved = with_dialog(window, |dialog| core::mem::take(&mut dialog.focus)).unwrap_or(0);
    let valid = saved != 0 && IsChild(window, saved) != 0;
    if valid {
        SetFocus(saved);
        return;
    }
    let first = GetNextDlgTabItem(window, 0, FALSE);
    if first != 0 {
        focus_on(window, first);
    } else {
        SetFocus(window);
    }
}

fn default(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    match message {
        wm::ERASE_BACKGROUND => {
            let brush = send(window, wm::CONTROL_COLOR_DIALOG, wparam, window);
            let brush = match brush {
                0 => graphics::control_color(wm::CONTROL_COLOR_DIALOG, wparam),
                brush => brush,
            };
            let mut area = Rect::default();
            unsafe {
                GetClipBox(wparam, &mut area);
                graphics::FillRect(wparam, &area, brush);
            }
            1
        }
        wm::NC_DESTROY => {
            let font = with_dialog(window, |dialog| core::mem::take(&mut dialog.font));
            let result = DefWindowProcW(window, message, wparam, lparam);
            if let Some(font @ 1..) = font {
                unsafe { DeleteObject(font) };
            }
            result
        }
        wm::SHOW_WINDOW => {
            if wparam == 0 {
                save_focus(window);
            }
            DefWindowProcW(window, message, wparam, lparam)
        }
        wm::ACTIVATE => {
            if wparam & 0xFFFF == 0 {
                save_focus(window);
            } else if !has_focus(window) || state().focus == window {
                restore_focus(window);
            }
            0
        }
        wm::SET_FOCUS => {
            restore_focus(window);
            0
        }
        wm::SET_FONT => {
            with(window, |window| window.font = wparam);
            0
        }
        wm::GET_FONT => with(window, |window| window.font).unwrap_or(0),
        SET_DEFAULT => {
            set_default(window, wparam as u32);
            1
        }
        dm::GET_DEFAULT => {
            let (id, ended) =
                with_dialog(window, |d| (d.default, d.result.is_some())).unwrap_or_default();
            let button = default_button(window);
            match id {
                _ if ended => 0,
                0 if button == 0 => 0,
                0 => {
                    let id = with(button, |button| button.id).unwrap_or(0);
                    dm::HAS_DEFAULT << 16 | id & 0xFFFF
                }
                id => dm::HAS_DEFAULT << 16 | id as u64 & 0xFFFF,
            }
        }
        dm::REPOSITION => 0,
        dm::NEXT_CONTROL => {
            let next = match lparam & 0xFFFF {
                0 => GetNextDlgTabItem(window, state().focus, wparam as Bool),
                _ => wparam,
            };
            focus_on(window, next);
            0
        }
        wm::CLOSE => {
            let button = GetDlgItem(window, CANCEL as i32);
            if button == 0 || controls::is_enabled(button) {
                post(window, wm::COMMAND, CANCEL, button);
            }
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DefDlgProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    make_dialog(window);
    SetWindowLongPtrW(window, RESULT, 0);
    let answer = ask(window, message, wparam, lparam);
    if with(window, |_| ()).is_none() {
        return answer;
    }
    match message {
        // What the program's function returns is the answer as is.
        wm::CONTROL_COLOR_FIRST..=wm::CONTROL_COLOR_STATIC
        | wm::COMPARE_ITEM
        | wm::KEY_TO_ITEM
        | wm::CHAR_TO_ITEM
        | wm::QUERY_DRAG_ICON
        | dm::INIT_DIALOG => match answer {
            0 => default(window, message, wparam, lparam),
            answer => answer,
        },
        _ if answer as Bool != 0 => GetWindowLongPtrW(window, RESULT) as u64,
        _ => default(window, message, wparam, lparam),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DefDlgProcA(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    DefDlgProcW(window, message, wparam, lparam)
}

pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    DefDlgProcW(window, message, wparam, lparam)
}

// Teclas.

/// The controls with that letter underlined, starting from the one with the keyboard.
fn with_letter(dialog: u64, unit: u16) -> Option<(usize, Vec<(u64, WindowInfo)>)> {
    let all = flat(dialog);
    let from = place_of(&all, dialog, state().focus);
    let wanted = lower(&[unit]);
    let found = around(all.len(), from, false).find(|&at| {
        let (control, info) = &all[at];
        const NO_PREFIX: u32 = 0x80;
        let code = dialog_code(*control);
        let labelled = code & code::BUTTON != 0
            || code & code::STATIC != 0 && (is_button(*control) || info.style & NO_PREFIX == 0);
        if !labelled || !is_usable(info) {
            return false;
        }
        let text = window::kernel_text(*control, false).unwrap_or_default();
        let (text, underlined) = graphics::without_prefix(&text);
        underlined.is_some_and(|at| text.get(at..=at).is_some_and(|c| lower(c) == wanted))
    })?;
    Some((found, all))
}

/// Alt plus the letter of a control presses it, or goes to the one that a text names.
fn letter(dialog: u64, unit: u16) -> bool {
    let Some((at, all)) = with_letter(dialog, unit) else {
        return false;
    };
    let control = all[at].0;
    let code = dialog_code(control);
    if code & code::BUTTON != 0 {
        focus_on(dialog, control);
        send(control, CLICK, 0, 0);
        return true;
    }
    let next = all[at + 1..]
        .iter()
        .find(|(control, info)| is_usable(info) && dialog_code(*control) & code::STATIC == 0);
    if let Some(&(next, _)) = next {
        focus_on(dialog, next);
    }
    true
}

/// Tab, arrows, Enter, Escape and letters. Returns whether there is nothing more to do.
fn dialog_key(dialog: u64, message: &Message) -> bool {
    let wanted = match message.message {
        wm::KEY_DOWN | wm::CHAR | wm::SYSTEM_CHAR => {
            let pointer = &raw const *message as u64;
            send(message.window, wm::GET_DIALOG_CODE, message.wparam, pointer)
        }
        _ => return false,
    };
    let wants = |what: u64| wanted & (what | code::WANT_ALL) != 0;
    match message.message {
        wm::CHAR if !wants(code::WANT_CHARACTERS) => {
            // Those of the keys that the dialog handles do not reach the control.
            let handled = matches!(message.wparam, key::TAB | key::RETURN | key::ESCAPE);
            return letter(dialog, message.wparam as u16) || handled;
        }
        wm::SYSTEM_CHAR => return letter(dialog, message.wparam as u16),
        wm::KEY_DOWN => {}
        _ => return false,
    }
    let focus = state().focus;
    let command = |id: u64, control: u64| {
        if control == 0 || controls::is_enabled(control) {
            send(dialog, wm::COMMAND, id & 0xFFFF, control);
        }
    };
    match message.wparam {
        key::TAB if !wants(code::WANT_TAB) => {
            if GetKeyState(key::CONTROL as i32) < 0 {
                return false;
            }
            let previous = GetKeyState(key::SHIFT as i32) < 0;
            let next = GetNextDlgTabItem(dialog, focus, previous as Bool);
            focus_on(dialog, next);
        }
        arrow @ (key::LEFT | key::UP | key::RIGHT | key::DOWN) if !wants(code::WANT_ARROWS) => {
            let previous = matches!(arrow, key::LEFT | key::UP);
            let next = GetNextDlgGroupItem(dialog, focus, previous as Bool);
            let checked = send(next, GET_CHECK, 0, 0) != 0;
            focus_on(dialog, next);
            const AUTO_RADIO: u32 = 9;
            let is_radio = dialog_code(next) & code::RADIO != 0
                && info(next).is_some_and(|info| info.style & 0xF == AUTO_RADIO);
            // It was already checked when it received the keyboard, and Windows notifies again.
            if is_radio && !checked {
                send(next, CLICK, 0, 0);
            }
        }
        key::RETURN if !wants(0) => {
            const PUSH: u64 = code::DEFAULT_BUTTON | code::PUSH_BUTTON;
            if is_button(focus) && dialog_code(focus) & PUSH != 0 {
                let id = with(focus, |button| button.id).unwrap_or(OK);
                command(id, focus);
                return true;
            }
            let default = send(dialog, dm::GET_DEFAULT, 0, 0);
            let id = match default >> 16 {
                dm::HAS_DEFAULT => default & 0xFFFF,
                _ => OK,
            };
            command(id, GetDlgItem(dialog, id as i32));
        }
        key::ESCAPE if !wants(0) => command(CANCEL, GetDlgItem(dialog, CANCEL as i32)),
        _ => return false,
    }
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessageW(dialog: u64, message: *const Message) -> Bool {
    let message = unsafe { &*message };
    if message.window != dialog && IsChild(dialog, message.window) == 0 {
        return FALSE;
    }
    // `MSGF_DIALOGBOX`. It receives a copy: the caller's is not changed.
    let mut shown = *message;
    // SAFETY: it is a local message.
    if unsafe { crate::hooks::filter(&mut shown, 0) } {
        return TRUE;
    }
    if !dialog_key(dialog, message) {
        unsafe {
            TranslateMessage(message);
            DispatchMessageW(message);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessageA(dialog: u64, message: *const Message) -> Bool {
    unsafe { IsDialogMessageW(dialog, message) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDialogMessage(dialog: u64, message: *const Message) -> Bool {
    unsafe { IsDialogMessageW(dialog, message) }
}

// Plantillas.

/// Goes through a template: two-byte numbers, texts and jumps to the alignment.
struct Reader(*const u16);

/// Class, title or menu of a template.
enum Name {
    None,
    Number(u16),
    Text(*const u16),
}

impl Name {
    /// The way Windows functions expect it.
    fn argument(&self) -> u64 {
        match *self {
            Self::None => 0,
            Self::Number(number) => number as u64,
            Self::Text(text) => text as u64,
        }
    }
}

impl Reader {
    fn unit(&mut self) -> u16 {
        // SAFETY: whoever gives the template is responsible for it being complete.
        unsafe {
            let unit = self.0.read_unaligned();
            self.0 = self.0.add(1);
            unit
        }
    }

    fn long(&mut self) -> u32 {
        let low = self.unit() as u32;
        (self.unit() as u32) << 16 | low
    }

    fn numbers(&mut self) -> [i32; 4] {
        core::array::from_fn(|_| self.unit() as i16 as i32)
    }

    fn name(&mut self) -> Name {
        let start = self.0;
        match self.unit() {
            0 => Name::None,
            0xFFFF => Name::Number(self.unit()),
            _ => {
                while self.unit() != 0 {}
                Name::Text(start)
            }
        }
    }

    fn align(&mut self) {
        self.0 = (self.0 as usize).next_multiple_of(4) as *const u16;
    }
}

/// `DLGTEMPLATE` or `DLGTEMPLATEEX`, without the controls.
struct Template {
    extended: bool,
    style: u32,
    ex_style: u32,
    count: u16,
    place: [i32; 4],
    menu: Name,
    class: Name,
    title: Name,
    /// Size in points, weight, italic and name.
    font: Option<(u16, u16, bool, *const u16)>,
}

/// Styles specific to dialogs.
mod ds {
    pub const ABSOLUTE: u32 = 0x01;
    pub const SET_FONT: u32 = 0x40;
    pub const MODAL_FRAME: u32 = 0x80;
    pub const SET_FOREGROUND: u32 = 0x200;
    pub const CONTROL: u32 = 0x400;
    pub const CENTER: u32 = 0x800;
    pub const CENTER_MOUSE: u32 = 0x1000;
}

/// A control of a template.
struct Item {
    style: u32,
    ex_style: u32,
    place: [i32; 4],
    id: u32,
    class: Name,
    title: Name,
    /// Data passed to it when creating it.
    data: u64,
}

fn read_template(reader: &mut Reader) -> Template {
    const SIGNATURE: u16 = 0xFFFF;
    let start = reader.0;
    let extended = (reader.unit(), reader.unit()) == (1, SIGNATURE);
    let (style, ex_style);
    if extended {
        reader.long(); // help number
        ex_style = reader.long();
        style = reader.long();
    } else {
        reader.0 = start;
        style = reader.long();
        ex_style = reader.long();
    }
    Template {
        extended,
        style,
        ex_style,
        count: reader.unit(),
        place: reader.numbers(),
        menu: reader.name(),
        class: reader.name(),
        title: reader.name(),
        font: (style & ds::SET_FONT != 0).then(|| {
            const MESSAGE_FONT: u16 = 0x7FFF;
            let points = reader.unit();
            if points == MESSAGE_FONT {
                return (9, 400, false, core::ptr::null());
            }
            let (weight, italic) = match extended {
                true => (reader.unit(), reader.unit() & 0xFF != 0),
                false => (400, false),
            };
            let face = match reader.name() {
                Name::Text(face) => face,
                _ => core::ptr::null(),
            };
            (points, weight, italic, face)
        }),
    }
}

fn read_item(reader: &mut Reader, extended: bool) -> Item {
    reader.align();
    let (style, ex_style, place, id);
    if extended {
        reader.long();
        ex_style = reader.long();
        style = reader.long();
        place = reader.numbers();
        id = reader.long();
    } else {
        style = reader.long();
        ex_style = reader.long();
        place = reader.numbers();
        id = reader.unit() as u32;
    }
    let (class, title) = (reader.name(), reader.name());
    let data = reader.0;
    let size = reader.unit() as usize;
    if extended {
        reader.0 = reader.0.wrapping_add(size.div_ceil(2));
    } else if size != 0 {
        // Here the size includes itself.
        reader.0 = data.wrapping_add(size.div_ceil(2));
    }
    Item {
        style,
        ex_style,
        place,
        id,
        class,
        title,
        data: if size != 0 { data as u64 } else { 0 },
    }
}

fn scale(value: i32, base: i32, units: i32) -> i32 {
    (value * base + units / 2) / units
}

/// Font of a dialog and the size of its unit.
fn create_font((points, weight, italic, face): (u16, u16, bool, *const u16)) -> (u64, (i32, i32)) {
    const DPI: i32 = 96;
    const ANY_CHARSET: u32 = 1;
    let height = -scale(points as i16 as i32, DPI, 72);
    let letters: Vec<u16> = ('A'..='Z').chain('a'..='z').map(|c| c as u16).collect();
    unsafe {
        let (weight, italic) = (weight as i32, italic as u32);
        let font = CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            italic,
            0,
            0,
            ANY_CHARSET,
            0,
            0,
            0,
            0,
            face,
        );
        let context = GetDC(0);
        let old = SelectObject(context, font);
        let size = measure(context, &letters);
        SelectObject(context, old);
        ReleaseDC(0, context);
        // The average, rounded.
        (font, ((size.x / 26 + 1) / 2, size.y))
    }
}

/// Where a dialog of that size, including the frame, is placed.
fn position(template: &Template, base: (i32, i32), owner: u64, frame: &Rect) -> (i32, i32) {
    const DEFAULT: i32 = i16::MIN as i32;
    let [x, y, ..] = template.place;
    let (width, height) = (frame.width(), frame.height());
    let screen = window::screen();
    let inside = |(x, y): (i32, i32)| {
        (
            x.min(screen.right - width).max(screen.left),
            y.min(screen.bottom - height).max(screen.top),
        )
    };
    let style = template.style;
    if style & ds::CENTER != 0 {
        return ((screen.right - width) / 2, (screen.bottom - height) / 2);
    }
    if style & ds::CENTER_MOUSE != 0 {
        let state = state();
        return inside((state.x - width / 2, state.y - height / 2));
    }
    if x == DEFAULT && style & (style::CHILD | ws::POPUP) == 0 {
        return (i32::MIN, 0);
    }
    let mut corner = Point {
        x: scale(x, base.0, 4) + frame.left,
        y: scale(y, base.1, 8) + frame.top,
    };
    if style & style::CHILD != 0 {
        return (corner.x, corner.y);
    }
    if style & ds::ABSOLUTE == 0 && owner != 0 {
        unsafe { window::ClientToScreen(owner, &mut corner) };
    }
    inside((corner.x, corner.y))
}

fn create_controls(dialog: u64, reader: &mut Reader, template: &Template, instance: u64) -> bool {
    const IGNORE_ERRORS: u32 = 0x10;
    let (base, font) =
        with(dialog, |w| (w.dialog.as_ref().map(|d| d.base), w.font)).unwrap_or_default();
    let base = base.unwrap_or(SYSTEM_BASE);
    for _ in 0..template.count {
        let item = read_item(reader, template.extended);
        let class = match item.class {
            Name::Number(number) => {
                const CLASSES: [&str; 6] = [
                    "Button",
                    "Edit",
                    "Static",
                    "ListBox",
                    "ScrollBar",
                    "ComboBox",
                ];
                let name = CLASSES.get((number as usize).wrapping_sub(0x80));
                name.map(|name| name.encode_utf16().chain([0]).collect::<Vec<u16>>())
            }
            _ => None,
        };
        let class = class
            .as_ref()
            .map_or(item.class.argument(), |class| class.as_ptr() as u64);
        let numbered = match item.title {
            Name::Number(number) => [0xFFFF, number, 0],
            _ => [0; 3],
        };
        let title = match item.title {
            Name::Text(text) => text,
            _ => numbered.as_ptr(),
        };
        let [x, y, width, height] = item.place;
        // Among the controls there are two places for the same thing, and the style takes
        // precedence.
        let mut style = item.style | style::CHILD;
        style &= !ws::POPUP;
        let control = unsafe {
            CreateWindowExW(
                item.ex_style | ws::EX_NO_PARENT_NOTIFY,
                class,
                title,
                style,
                scale(x, base.0, 4),
                scale(y, base.1, 8),
                scale(width, base.0, 4),
                scale(height, base.1, 8),
                dialog,
                item.id as i32 as i64 as u64,
                instance,
                item.data,
            )
        };
        if control == 0 {
            if template.style & IGNORE_ERRORS != 0 {
                continue;
            }
            return false;
        }
        if font != 0 {
            send(control, wm::SET_FONT, font, 0);
        }
        if dialog_code(control) & code::DEFAULT_BUTTON != 0 {
            // If there are several, the last one is used.
            set_default(dialog, item.id);
        }
    }
    true
}

/// Creates a dialog. If it is going to be waited for, disables the owner first.
unsafe fn create(
    instance: u64,
    template: *const u16,
    owner: u64,
    procedure: u64,
    parameter: u64,
    modal: bool,
) -> u64 {
    if template.is_null() {
        return 0;
    }
    let instance = match instance {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        instance => instance,
    };
    let mut reader = Reader(template);
    let template = read_template(&mut reader);
    // Windows always sets it (`DS_3DLOOK`).
    const COLORS: u32 = 4;
    let (mut style, mut ex_style) = (template.style | COLORS, template.ex_style);
    if style & ds::MODAL_FRAME != 0 {
        ex_style |= ws::EX_DIALOG_FRAME;
    }
    if style & ds::CONTROL != 0 {
        style &= !(ws::CAPTION | ws::SYSTEM_MENU);
    }
    // There are programs that look at it before moving the focus with the keyboard.
    if style & ds::CONTROL != 0 || style & style::CHILD == 0 {
        ex_style |= ws::EX_CONTROL_PARENT;
    }
    let (font, base) = template.font.map_or((0, SYSTEM_BASE), create_font);
    let menu = match template.menu {
        Name::None => 0,
        ref name => unsafe { menu::LoadMenuW(instance, name.argument()) },
    };
    let [_, _, width, height] = template.place;
    let mut frame = Rect::new(0, 0, scale(width, base.0, 4), scale(height, base.1, 8));
    let has_menu = (menu != 0) as Bool;
    unsafe { crate::frame::AdjustWindowRectEx(&mut frame, style, has_menu, ex_style) };
    let (x, y) = position(&template, base, owner, &frame);
    let default_class: Vec<u16> = "#32770\0".encode_utf16().collect();
    let class = match template.class {
        Name::None => default_class.as_ptr() as u64,
        ref name => name.argument(),
    };
    let title = match template.title {
        Name::Text(title) => title,
        _ => core::ptr::null(),
    };
    let owner_window = if owner == window::DESKTOP { 0 } else { owner };
    let dialog = unsafe {
        CreateWindowExW(
            ex_style,
            class,
            title,
            style & !style::VISIBLE,
            x,
            y,
            frame.width(),
            frame.height(),
            owner_window,
            menu,
            instance,
            0,
        )
    };
    if dialog == 0 {
        unsafe { DeleteObject(font) };
        return 0;
    }
    make_dialog(dialog);
    with_dialog(dialog, |dialog| {
        dialog.base = base;
        dialog.font = font;
    });
    if modal {
        block(dialog, owner_window);
    }
    SetWindowLongPtrW(dialog, PROCEDURE, procedure as i64);
    if font != 0 {
        send(dialog, wm::SET_FONT, font, 0);
    }
    if !create_controls(dialog, &mut reader, &template, instance) {
        unblock(dialog);
        DestroyWindow(dialog);
        return 0;
    }
    let first = match style & ds::CONTROL {
        0 => GetNextDlgTabItem(dialog, 0, FALSE),
        _ => 0,
    };
    let wants_focus = send(dialog, dm::INIT_DIALOG, first, parameter) != 0;
    if with(dialog, |_| ()).is_none() {
        return 0;
    }
    let ended = with_dialog(dialog, |dialog| dialog.result.is_some()) == Some(true);
    if ended {
        return dialog;
    }
    if template.style & ds::SET_FOREGROUND != 0 {
        activate(window::root(dialog), false);
    }
    if wants_focus && (style & ds::CONTROL == 0 || style & style::VISIBLE != 0) {
        // It may have changed while initializing.
        match GetNextDlgTabItem(dialog, 0, FALSE) {
            0 => {
                SetFocus(dialog);
            }
            first => focus_on(dialog, first),
        }
    }
    if style & style::VISIBLE != 0 && window::IsWindowVisible(dialog) == 0 {
        ShowWindow(dialog, 1);
    }
    dialog
}

// Dialogs that are waited for.

/// Prevents the owner from being used in the meantime.
pub fn block(dialog: u64, owner: u64) {
    // Whoever had the mouse drops what it was doing: otherwise, the dialog would not receive it.
    let holder = notice::GetCapture();
    if holder != 0 {
        send(holder, wm::CANCEL_MODE, 0, 0);
        notice::ReleaseCapture();
    }
    let owner = window::root(owner);
    // When disabled it loses the keyboard: if it is another dialog, it later returns to where it
    // was.
    save_focus(owner);
    if owner != 0 && EnableWindow(owner, FALSE) == 0 {
        with_dialog(dialog, |dialog| dialog.blocked = owner);
    }
}

/// Lets the owner be used, and gives it back the keyboard if the dialog had it.
fn unblock(dialog: u64) {
    let owner = with_dialog(dialog, |dialog| core::mem::take(&mut dialog.blocked)).unwrap_or(0);
    if owner != 0 {
        EnableWindow(owner, TRUE);
        if state().active == dialog {
            activate(owner, false);
        }
    }
}

/// Runs a dialog until it ends, and destroys it. If the program closes in the meantime, there is no
/// answer.
pub fn run(dialog: u64) -> Option<i64> {
    const DIALOG_IDLE: u64 = 0;
    let owner = info(dialog).map_or(0, |info| info.owner);
    let quiet = info(dialog).is_some_and(|info| info.style & NO_IDLE != 0);
    let mut shown = false;
    let mut result = None;
    loop {
        match with_dialog(dialog, |dialog| dialog.result) {
            None => break, // it has been destroyed
            Some(Some(answer)) => {
                result = Some(answer);
                break;
            }
            Some(None) => {}
        }
        let mut message = Message::default();
        if unsafe { PeekMessageW(&mut message, 0, 0, 0, 0) } == 0 {
            // It is shown when there is nothing left to do.
            if !core::mem::replace(&mut shown, true) && window::IsWindowVisible(dialog) == 0 {
                ShowWindow(dialog, 1);
                UpdateWindow(dialog);
                continue;
            }
            if !quiet {
                send(owner, wm::ENTER_IDLE, DIALOG_IDLE, dialog);
            }
        }
        if unsafe { GetMessageW(&mut message, 0, 0, 0) } <= 0 {
            PostQuitMessage(message.wparam as i32);
            break;
        }
        unsafe {
            // It may also be for another window of the program.
            if IsDialogMessageW(dialog, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    if IsWindow(dialog) != 0 {
        unblock(dialog);
        DestroyWindow(dialog);
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn EndDialog(dialog: u64, result: i64) -> Bool {
    if with_dialog(dialog, |dialog| dialog.result = Some(result)).is_none() {
        return FALSE;
    }
    unblock(dialog);
    const HIDE: u32 = swp::HIDE | swp::NO_SIZE | swp::NO_MOVE | swp::NO_ORDER | swp::NO_ACTIVATE;
    SetWindowPos(dialog, 0, 0, 0, 0, 0, HIDE);
    // Wakes up whoever is waiting for it.
    post(dialog, 0, 0, 0);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogIndirectParamW(
    instance: u64,
    template: *const u16,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> u64 {
    unsafe { create(instance, template, owner, procedure, parameter, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxIndirectParamW(
    instance: u64,
    template: *const u16,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> i64 {
    const FAILED: i64 = -1;
    if owner != 0 && IsWindow(owner) == 0 {
        set_error(error::INVALID_WINDOW);
        return 0;
    }
    match unsafe { create(instance, template, owner, procedure, parameter, true) } {
        0 => FAILED,
        dialog => run(dialog).unwrap_or(0),
    }
}

/// Template from the resources of a program.
unsafe fn find(instance: u64, name: u64) -> *const u16 {
    const DIALOG: u64 = 5;
    unsafe { icon::resource(instance, DIALOG, name) }
        .map_or(core::ptr::null(), |data| data.as_ptr().cast())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogParamW(
    instance: u64,
    name: u64,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> u64 {
    unsafe {
        let template = find(instance, name);
        CreateDialogIndirectParamW(instance, template, owner, procedure, parameter)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxParamW(
    instance: u64,
    name: u64,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> i64 {
    unsafe {
        let template = find(instance, name);
        DialogBoxIndirectParamW(instance, template, owner, procedure, parameter)
    }
}

/// The same ones, with the resource name in UTF-8.
macro_rules! narrow {
    ($($narrow:ident, $wide:ident, $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow(
            instance: u64,
            name: u64,
            owner: u64,
            procedure: u64,
            parameter: u64,
        ) -> $result {
            if is_number(name) {
                return unsafe { $wide(instance, name, owner, procedure, parameter) };
            }
            let name = unsafe { wide(name as *const u8) };
            unsafe { $wide(instance, name.as_ptr() as u64, owner, procedure, parameter) }
        }
    )* };
}

narrow! {
    CreateDialogParamA, CreateDialogParamW, u64;
    DialogBoxParamA, DialogBoxParamW, i64;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDialogIndirectParamA(
    instance: u64,
    template: *const u16,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> u64 {
    unsafe { CreateDialogIndirectParamW(instance, template, owner, procedure, parameter) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DialogBoxIndirectParamA(
    instance: u64,
    template: *const u16,
    owner: u64,
    procedure: u64,
    parameter: u64,
) -> i64 {
    unsafe { DialogBoxIndirectParamW(instance, template, owner, procedure, parameter) }
}

// Medidas.

#[unsafe(no_mangle)]
pub extern "system" fn GetDialogBaseUnits() -> i32 {
    pack(SYSTEM_BASE.0, SYSTEM_BASE.1) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapDialogRect(dialog: u64, area: *mut Rect) -> Bool {
    if !is_dialog(dialog) {
        return FALSE;
    }
    let base = with_dialog(dialog, |dialog| dialog.base).unwrap_or(SYSTEM_BASE);
    let area = unsafe { &mut *area };
    *area = Rect::new(
        scale(area.left, base.0, 4),
        scale(area.top, base.1, 8),
        scale(area.right, base.0, 4),
        scale(area.bottom, base.1, 8),
    );
    TRUE
}

// Controls of a dialog, by their identifier.

#[unsafe(no_mangle)]
pub extern "system" fn CheckDlgButton(dialog: u64, id: i32, checked: u32) -> Bool {
    let button = GetDlgItem(dialog, id);
    send(button, SET_CHECK, checked as u64, 0);
    (button != 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDlgButtonChecked(dialog: u64, id: i32) -> u32 {
    send(GetDlgItem(dialog, id), GET_CHECK, 0, 0) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckRadioButton(dialog: u64, first: i32, last: i32, chosen: i32) -> Bool {
    let range = first.min(last)..=first.max(last);
    for child in children(dialog) {
        let id = with(child, |child| child.id as i32);
        if let Some(id) = id
            && range.contains(&id)
        {
            send(child, SET_CHECK, (id == chosen) as u64, 0);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDlgItemInt(dialog: u64, id: i32, value: u32, signed: Bool) -> Bool {
    let text = match signed {
        0 => alloc::format!("{value}\0"),
        _ => alloc::format!("{}\0", value as i32),
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    unsafe { window::SetDlgItemTextW(dialog, id, text.as_ptr()) }
}

/// Number at the beginning of a text, and whether there is nothing else besides it.
fn parse(text: &[u16], signed: bool) -> (u32, bool) {
    let mut digits = text.iter().skip_while(|&&unit| unit == ' ' as u16);
    let negative = signed && digits.clone().next() == Some(&('-' as u16));
    if negative {
        digits.next();
    }
    let (mut value, mut valid) = (0i64, digits.clone().next().is_some());
    for &unit in digits {
        let Some(digit) = char::from_u32(unit as u32).and_then(|c| c.to_digit(10)) else {
            valid = false;
            break;
        };
        value = value * 10 + digit as i64;
        if value > u32::MAX as i64 {
            return (0, false);
        }
    }
    let value = if negative { -value } else { value };
    if signed && i32::try_from(value).is_err() {
        return (0, false);
    }
    (value as u32, valid)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemInt(
    dialog: u64,
    id: i32,
    valid: *mut Bool,
    signed: Bool,
) -> u32 {
    let mut text = [0u16; 30];
    let count = unsafe { window::GetDlgItemTextW(dialog, id, text.as_mut_ptr(), 30) };
    let (value, whole) = parse(&text[..count.max(0) as usize], signed != 0);
    if let Some(valid) = unsafe { valid.as_mut() } {
        *valid = whole as Bool;
    }
    value
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDlgItemTextA(dialog: u64, id: i32, text: *const u8) -> Bool {
    unsafe { window::SetWindowTextA(GetDlgItem(dialog, id), text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemTextA(
    dialog: u64,
    id: i32,
    target: *mut u8,
    size: i32,
) -> i32 {
    unsafe { window::GetWindowTextA(GetDlgItem(dialog, id), target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SendDlgItemMessageA(
    dialog: u64,
    id: i32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    SendMessageA(GetDlgItem(dialog, id), message, wparam, lparam)
}
