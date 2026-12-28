//! What the dialog boxes share: how they are opened, where they keep their state and their texts.

use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::null;

pub const OK: u64 = 1;
pub const CANCEL: u64 = 2;
/// The help button, the same in all of them.
pub const HELP: u64 = 0x40E;

/// Position and size of a control.
pub const fn at(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

// Textos.

/// With its null.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Without a null.
pub fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn ended(text: &[u16]) -> Vec<u16> {
    text.iter().copied().chain([0]).collect()
}

/// What there is up to the null.
pub fn until_end(text: &[u16]) -> &[u16] {
    let end = text.iter().position(|&unit| unit == 0);
    &text[..end.unwrap_or(text.len())]
}

pub fn lower(text: &[u16]) -> Vec<u16> {
    let units = char::decode_utf16(text.iter().copied());
    let characters = units
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .flat_map(char::to_lowercase);
    let text: String = characters.collect();
    text.encode_utf16().collect()
}

/// Reads a text of the program, which may be missing. That of the functions ending in `A` is UTF-8.
pub unsafe fn read(text: u64, narrow: bool) -> Vec<u16> {
    if text == 0 {
        return Vec::new();
    }
    unsafe {
        if narrow {
            let text = core::ffi::CStr::from_ptr(text as *const _);
            let text = String::from_utf8_lossy(text.to_bytes());
            return text.encode_utf16().collect();
        }
        let text = text as *const u16;
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length).to_vec()
    }
}

/// How many units a text takes in the program's form, without a null.
pub fn length_in(text: &[u16], narrow: bool) -> usize {
    match narrow {
        true => String::from_utf16_lossy(text).len(),
        false => text.len(),
    }
}

/// Writes units in the program's form without adding a null. Returns where it ends.
pub unsafe fn write(target: u64, text: &[u16], narrow: bool) -> u64 {
    unsafe {
        if narrow {
            let text = String::from_utf16_lossy(text);
            (target as *mut u8).copy_from_nonoverlapping(text.as_ptr(), text.len());
            return target + text.len() as u64;
        }
        (target as *mut u16).copy_from_nonoverlapping(text.as_ptr(), text.len());
        target + text.len() as u64 * 2
    }
}

/// Copies a text with its null if it fits in `room` units, or as much of it as fits.
pub unsafe fn give(target: u64, room: usize, text: &[u16], narrow: bool) {
    if target == 0 || room == 0 {
        return;
    }
    let mut text = text;
    while length_in(text, narrow) >= room {
        text = &text[..text.len() - 1];
    }
    unsafe {
        let end = write(target, text, narrow);
        write(end, &[0], narrow);
    }
}

pub fn text_of(window: u64) -> Vec<u16> {
    // SAFETY: what is stated fits.
    unsafe {
        let mut text = alloc::vec![0; GetWindowTextLengthW(window) as usize + 1];
        let count = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        text.truncate(count.max(0) as usize);
        text
    }
}

pub fn set_text(window: u64, text: &[u16]) {
    let text = ended(text);
    // SAFETY: the text ends in a null.
    unsafe { SetWindowTextW(window, text.as_ptr()) };
}

// Ventanas.

pub fn send(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: the pointers it carries belong to the caller, and it is handled before returning.
    unsafe { SendMessageW(window, message, wparam, lparam) }
}

pub fn item(dialog: u64, id: u64) -> u64 {
    // SAFETY: it only reads a number.
    unsafe { GetDlgItem(dialog, id as i32) }
}

pub fn client(window: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointer is valid.
    unsafe { GetClientRect(window, &mut area) };
    area
}

pub fn place(window: u64, area: &Rect) {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    const KEEP: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
    // SAFETY: no lleva punteros.
    unsafe { SetWindowPos(window, 0, area.left, area.top, width, height, KEEP) };
}

/// Where a control is in the dialog.
pub fn place_of(dialog: u64, control: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: the pointers are valid; a `RECT` is two points.
    unsafe {
        GetWindowRect(control, &mut area);
        MapWindowPoints(0, dialog, (&raw mut area).cast(), 2);
    }
    area
}

pub fn redraw(window: u64) {
    // SAFETY: without a rectangle, it is the whole window.
    unsafe { InvalidateRect(window, null(), 0) };
}

pub fn show(window: u64, visible: bool) {
    const SHOW: i32 = 5;
    // SAFETY: no lleva punteros.
    unsafe { ShowWindow(window, if visible { SHOW } else { 0 }) };
}

pub fn enable(window: u64, enabled: bool) {
    // SAFETY: no lleva punteros.
    unsafe { EnableWindow(window, enabled as i32) };
}

pub fn is_checked(button: u64) -> bool {
    const GET_CHECK: u32 = 0xF0;
    send(button, GET_CHECK, 0, 0) == 1
}

pub fn check(button: u64, checked: bool) {
    const SET_CHECK: u32 = 0xF1;
    send(button, SET_CHECK, checked as u64, 0);
}

/// Adds a control to the dialog, with its font.
pub fn add(dialog: u64, class: &str, text: &str, style: u32, area: Rect, id: u64) -> u64 {
    add_framed(dialog, class, text, (0, style), area, id)
}

pub fn add_framed(
    dialog: u64,
    class: &str,
    text: &str,
    (ex_style, style): (u32, u32),
    area: Rect,
    id: u64,
) -> u64 {
    if is_foreign(dialog) {
        // The controls are put by the program's template, with the usual numbers.
        const NONE: u64 = 0xFFFF;
        return if id == NONE { 0 } else { item(dialog, id) };
    }
    let (class, text) = (wide(class), wide(text));
    // SAFETY: the texts are valid during the call.
    unsafe {
        let window = CreateWindowExW(
            ex_style,
            class.as_ptr(),
            text.as_ptr(),
            ws::CHILD | ws::VISIBLE | ws::CLIP_SIBLINGS | style,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            dialog,
            id,
            crate::module(),
            0,
        );
        let font = SendMessageW(dialog, wm::GET_FONT, 0, 0);
        SendMessageW(window, wm::SET_FONT, font, 0);
        window
    }
}

pub fn label(dialog: u64, text: &str, area: Rect) -> u64 {
    const NONE: u64 = 0xFFFF;
    add(dialog, "Static", text, 0, area, NONE)
}

pub fn button(dialog: u64, text: &str, area: Rect, id: u64) -> u64 {
    add(
        dialog,
        "Button",
        text,
        ws::TAB_STOP | (id == OK) as u32,
        area,
        id,
    )
}

pub fn check_box(dialog: u64, text: &str, area: Rect, id: u64) -> u64 {
    const AUTO: u32 = 3;
    add(dialog, "Button", text, ws::TAB_STOP | AUTO, area, id)
}

pub fn edit(dialog: u64, area: Rect, id: u64, style: u32) -> u64 {
    const SCROLLS: u32 = 0x80;
    let style = (ws::EX_SUNKEN, ws::TAB_STOP | SCROLLS | style);
    add_framed(dialog, "Edit", "", style, area, id)
}

/// Asks or warns. The title is that of the dialog.
pub fn ask(dialog: u64, text: &str, kind: u32) -> i32 {
    let (text, title) = (wide(text), ended(&text_of(dialog)));
    // SAFETY: the texts end in a null.
    unsafe { MessageBoxW(dialog, text.as_ptr(), title.as_ptr(), kind) }
}

pub const WARNING: u32 = 0x30;
pub const YES_NO: u32 = 4;
pub const YES: i32 = 6;

// The state.

const STATE: &[u16; 7] = &[109, 105, 45, 111, 115, 49, 0];

/// The state of a dialog. As with the controls, it cannot be kept across calls to the program,
/// which can send messages to the same dialog.
pub fn state<'a, T>(dialog: u64) -> Option<&'a mut T> {
    // SAFETY: `keep` sets it with the type of that dialog, which belongs to a single thread.
    unsafe { (GetPropW(dialog, STATE.as_ptr()) as *mut T).as_mut() }
}

pub fn keep<T>(dialog: u64, state: *mut T) {
    // SAFETY: the name ends in a null.
    unsafe { SetPropW(dialog, STATE.as_ptr(), state as u64) };
}

pub fn forget(dialog: u64) {
    // SAFETY: the name ends in a null.
    unsafe {
        RemovePropW(dialog, STATE.as_ptr());
        RemovePropW(dialog, FOREIGN.as_ptr());
    }
}

/// Answers a message that gives something more than yes or no.
pub fn answer(dialog: u64, value: u64) -> u64 {
    const RESULT: i32 = 0;
    // SAFETY: it only stores a number.
    unsafe { SetWindowLongPtrW(dialog, RESULT, value as i64) };
    1
}

pub const PLAIN: u32 = ws::POPUP | ws::CAPTION | ws::SYSTEM_MENU | ws::CLIP_CHILDREN;

/// Template of a dialog with nothing inside: the controls are put when opening it, in pixels.
pub fn template(style: u32, ex_style: u32) -> Vec<u16> {
    const SET_FONT: u32 = 0x40;
    const POINTS: u16 = 9;
    let style = style | SET_FONT;
    let mut data = Vec::new();
    for value in [style, ex_style] {
        data.extend([value as u16, (value >> 16) as u16]);
    }
    // How many controls, position, size, menu, class and title.
    data.extend([0; 8]);
    data.push(POINTS);
    data.extend(wide("Segoe UI"));
    // The numbers have to start at a multiple of four, and so does the block.
    data
}

/// Where a dialog comes from.
pub enum Source {
    /// From here.
    Own,
    /// From the program's resources, by name or number.
    Named(u64, Vec<u16>, u64),
    /// A template that is already in memory.
    Loaded(u64),
}

impl Source {
    /// What the program requests with the two flags of its structure.
    pub unsafe fn read(
        flags: u32,
        (named, loaded): (u32, u32),
        instance: u64,
        template: u64,
        narrow: bool,
    ) -> Self {
        if flags & loaded != 0 {
            return Self::Loaded(instance);
        }
        if flags & named == 0 {
            return Self::Own;
        }
        // A number, or a text.
        match template >> 16 {
            0 => Self::Named(instance, Vec::new(), template),
            _ => Self::Named(instance, ended(&unsafe { read(template, narrow) }), 0),
        }
    }

    /// Opens the dialog: waits for it to finish, or only creates it.
    pub fn open(&self, owner: u64, style: u32, act: Procedure, given: u64, waits: bool) -> i64 {
        let module = crate::module();
        // SAFETY: the templates live until it finishes, and those of the program are valid.
        unsafe {
            match self {
                Self::Own => {
                    let template = template(style, ws::EX_DIALOG_FRAME);
                    let at = template.as_ptr();
                    match waits {
                        true => DialogBoxIndirectParamW(module, at, owner, Some(act), given),
                        false => {
                            CreateDialogIndirectParamW(module, at, owner, Some(act), given) as i64
                        }
                    }
                }
                Self::Named(instance, name, number) => {
                    let name = match name.is_empty() {
                        true => *number,
                        false => name.as_ptr() as u64,
                    };
                    match waits {
                        true => DialogBoxParamW(*instance, name, owner, Some(act), given),
                        false => {
                            CreateDialogParamW(*instance, name, owner, Some(act), given) as i64
                        }
                    }
                }
                Self::Loaded(block) => {
                    let locked = GlobalLock(*block);
                    let at = if locked == 0 { *block } else { locked } as *const u16;
                    let result = match waits {
                        true => DialogBoxIndirectParamW(module, at, owner, Some(act), given),
                        false => {
                            CreateDialogIndirectParamW(module, at, owner, Some(act), given) as i64
                        }
                    };
                    if locked != 0 {
                        GlobalUnlock(*block);
                    }
                    result
                }
            }
        }
    }

    pub fn is_foreign(&self) -> bool {
        !matches!(self, Self::Own)
    }
}

const FOREIGN: &[u16; 7] = &[109, 105, 45, 111, 115, 50, 0];

/// The dialog has the controls of a template of the program.
pub fn mark_foreign(dialog: u64) {
    // SAFETY: the name ends in a null.
    unsafe { SetPropW(dialog, FOREIGN.as_ptr(), 1) };
}

pub fn is_foreign(dialog: u64) -> bool {
    // SAFETY: the name ends in a null.
    unsafe { GetPropW(dialog, FOREIGN.as_ptr()) != 0 }
}

/// The title, if the program does not set it.
pub fn set_title(dialog: u64, title: &str) {
    if !is_foreign(dialog) {
        set_text(dialog, &units(title));
    }
}

/// Opens a dialog and waits for it to finish.
pub fn run(owner: u64, style: u32, procedure: Procedure, parameter: u64) -> i64 {
    Source::Own.open(owner, style, procedure, parameter, true)
}

/// Gives the dialog the size needed for its contents, in the middle of its owner. That of a
/// template of the program stays as it comes.
pub fn fit(dialog: u64, width: i32, height: i32) {
    if is_foreign(dialog) {
        return;
    }
    const OWNER: u32 = 4;
    const STYLE: i32 = -16;
    const EX_STYLE: i32 = -20;
    const NEAREST: u32 = 2;
    let mut frame = at(0, 0, width, height);
    // SAFETY: the pointers are valid.
    unsafe {
        let style = GetWindowLongPtrW(dialog, STYLE) as u32;
        let ex_style = GetWindowLongPtrW(dialog, EX_STYLE) as u32;
        AdjustWindowRectEx(&mut frame, style, 0, ex_style);
        let (width, height) = (frame.right - frame.left, frame.bottom - frame.top);
        let owner = GetWindow(dialog, OWNER);
        let mut around = Rect::default();
        if owner != 0 {
            GetWindowRect(owner, &mut around);
        }
        let middle = Point {
            x: (around.left + around.right) / 2,
            y: (around.top + around.bottom) / 2,
        };
        let mut monitor = Monitor {
            size: size_of::<Monitor>() as u32,
            ..Monitor::default()
        };
        GetMonitorInfoW(MonitorFromPoint(middle, NEAREST), &mut monitor);
        let work = monitor.work;
        if around.right - around.left <= 0 {
            around = work;
        }
        let x = (around.left + around.right - width) / 2;
        let y = (around.top + around.bottom - height) / 2;
        let x = x.min(work.right - width).max(work.left);
        let y = y.min(work.bottom - height).max(work.top);
        place(dialog, &at(x, y, width, height));
    }
}

/// Sends the owner window the message that help has been pressed.
pub fn ask_help(owner: u64, asked: u64) {
    let name = wide("commdlg_help");
    // SAFETY: the name ends in a null.
    let message = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    if owner != 0 {
        send(owner, message, 0, asked);
    }
}
