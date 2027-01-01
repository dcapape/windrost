//! The dialog box where the user chooses the buttons of the bar, saving them in the registry and
//! the standard pictures (cut, copy, paste...), which come from the icon font.

use super::messages::insert;
use super::*;
use crate::base::{read_text, wide};
use crate::task::{Child, create, resize, template};
use core::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn DialogBoxIndirectParamW(
        instance: u64,
        template: *const u16,
        owner: u64,
        procedure: Procedure,
        parameter: u64,
    ) -> i64;
    fn EndDialog(dialog: u64, result: i64) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const u8,
        target: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, found: *mut u64)
    -> u32;
    fn RegQueryValueExW(
        key: u64,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetValueExW(
        key: u64,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegCloseKey(key: u64) -> u32;
}

/// The notifications for all this. Where there are two, the form ending in `A` and the one ending
/// in `W`.
mod notice {
    pub const BUTTON: [i32; 2] = [-700, -720];
    pub const BEGIN: i32 = -703;
    pub const END: i32 = -704;
    pub const RESET: i32 = -705;
    pub const CAN_INSERT: i32 = -706;
    pub const CAN_DELETE: i32 = -707;
    pub const CHANGED: i32 = -708;
    pub const HELP: i32 = -709;
    pub const SAVE: i32 = -721;
    pub const RESTORE: i32 = -722;
    pub const START: i32 = -723;
}

const SEPARATOR_NAME: &str = "Separador";

/// A button that can be added, with its name.
#[derive(Clone)]
struct Offer {
    raw: Raw,
    name: Vec<u16>,
}

impl Offer {
    fn separator() -> Self {
        Self {
            raw: Raw {
                style: kind::SEPARATOR,
                ..Raw::default()
            },
            name: SEPARATOR_NAME.encode_utf16().collect(),
        }
    }

    fn is_separator(&self) -> bool {
        self.raw.style & kind::SEPARATOR != 0
    }
}

/// Asks the program for one of the buttons it knows.
fn offered(window: u64, at: i32) -> Option<Offer> {
    const ROOM: usize = 256;
    let is_wide = bar(window)?.is_wide;
    let mut room = [0u16; ROOM];
    let mut told = Told {
        command: at,
        count: ROOM as i32,
        text: room.as_mut_ptr() as u64,
        ..Told::default()
    };
    if tell(window, notice::BUTTON[is_wide as usize], &mut told) == 0 {
        return None;
    }
    // SAFETY: it is what the program gives, or the space from here.
    let mut name = unsafe { read_text(told.text, !is_wide) };
    let raw = told.button;
    if name.is_empty() && raw.style & kind::SEPARATOR != 0 {
        name = SEPARATOR_NAME.encode_utf16().collect();
    }
    if name.is_empty() {
        name = text_of_raw(window, &raw);
    }
    Some(Offer { raw, name })
}

/// All the ones it knows.
fn all_offered(window: u64) -> Vec<Offer> {
    /// In case it always answers yes.
    const MOST: i32 = 1000;
    (0..MOST).map_while(|at| offered(window, at)).collect()
}

fn text_of_raw(window: u64, raw: &Raw) -> Vec<u16> {
    const NUMBERS: i64 = 0x1_0000;
    let Some(found) = bar(window) else {
        return Vec::new();
    };
    match raw.text {
        0..NUMBERS => {
            let own = found.strings.get(raw.text as usize);
            own.cloned().unwrap_or_default()
        }
        -1 => Vec::new(),
        // SAFETY: it is a text of the program.
        text => unsafe { read_text(text as u64, !found.is_wide) },
    }
}

/// A button of the bar just as it is, to put it back.
fn current(window: u64, at: usize) -> Option<Offer> {
    let found = bar(window)?;
    let button = found.buttons.get(at)?;
    let name = match button.has(kind::SEPARATOR) {
        true => SEPARATOR_NAME.encode_utf16().collect(),
        false => found.text_of(button),
    };
    Some(Offer {
        raw: button.raw(),
        name,
    })
}

fn put(window: u64, at: usize, offer: &Offer) {
    // A button's own text is copied; the numbers belong to the bar.
    let text: Vec<u16> = offer.name.iter().copied().chain([0]).collect();
    let mut raw = offer.raw;
    let is_number = (-1..0x1_0000).contains(&raw.text);
    if !is_number {
        raw.text = text.as_ptr() as i64;
    }
    // SAFETY: the text is valid during the call.
    unsafe { insert(window, at, &raw, false) };
    changed(window);
}

fn changed(window: u64) {
    if let Some(found) = bar(window) {
        found.arrange(window);
        redraw(window);
    }
}

/// Asks whether something can be put in front of a button, or whether it can be removed.
fn allows(window: u64, code: i32, at: usize) -> bool {
    let Some(found) = bar(window) else {
        return false;
    };
    let mut told = Told {
        command: at as i32,
        ..Told::default()
    };
    if let Some(button) = found.buttons.get(at) {
        told.button = button.raw();
    }
    tell(window, code, &mut told) != 0
}

/// Removes a button and says which one it was.
fn take(window: u64, at: usize) -> Option<Offer> {
    let offer = current(window, at)?;
    delete(window, at).then_some(offer)
}

/// Moves or removes a button the user drags with Shift.
pub fn drag(window: u64, at: usize) {
    const REMOVE: u32 = 1;
    if !allows(window, notice::CAN_DELETE, at) {
        return;
    }
    let mut message = Message::default();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        SetCapture(window);
        while GetCapture() == window {
            if PeekMessageW(&mut message, 0, 0, 0, REMOVE) == 0 {
                WaitMessage();
                continue;
            }
            match message.message {
                wm::LEFT_UP => {
                    ReleaseCapture();
                    let (x, y) = (low(message.lparam), high(message.lparam));
                    drop_at(window, at, x, y);
                    return;
                }
                wm::KEY_DOWN if message.wparam == key::ESCAPE => {
                    ReleaseCapture();
                }
                wm::QUIT => {
                    PostQuitMessage(message.wparam as i32);
                    ReleaseCapture();
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

fn drop_at(window: u64, from: usize, x: i32, y: i32) {
    let Some(found) = bar(window) else {
        return;
    };
    let count = found.buttons.len();
    let is_inside = contains(&client(window), x, y);
    // In front of the button that is there, or after it if dropped on its second half.
    let hit = found.hit(x, y);
    let at = if hit < 0 { -hit - 1 } else { hit } as usize;
    let is_after = found
        .buttons
        .get(at)
        .is_some_and(|button| x > (button.area.left + button.area.right) / 2);
    let to = (at + is_after as usize).min(count);
    if is_inside {
        if to == from || to == from + 1 || !allows(window, notice::CAN_INSERT, to) {
            return;
        }
        if let Some(offer) = take(window, from) {
            put(window, if to > from { to - 1 } else { to }, &offer);
        }
    } else {
        take(window, from);
    }
    notify_target(window, notice::CHANGED);
}

// The dialog box.

struct Dialog {
    window: u64,
    /// Those that are not in the bar, with the separator first.
    available: Vec<Offer>,
    lists: [u64; 2],
    buttons: [u64; 7],
    is_help_hidden: bool,
}

const AVAILABLE: usize = 0;
const OWN: usize = 1;

mod id {
    pub const ADD: usize = 0;
    pub const REMOVE: usize = 1;
    pub const UP: usize = 2;
    pub const DOWN: usize = 3;
    pub const CLOSE: usize = 4;
    pub const RESET: usize = 5;
    pub const HELP: usize = 6;
}

const NAMES: [&str; 7] = [
    "&Agregar ->",
    "<- &Quitar",
    "&Subir",
    "&Bajar",
    "&Cerrar",
    "&Restablecer",
    "Ay&uda",
];

mod lb {
    pub const ADD: u32 = 0x180;
    pub const RESET: u32 = 0x184;
    pub const SET_CURRENT: u32 = 0x186;
    pub const GET_CURRENT: u32 = 0x188;
    pub const SET_HEIGHT: u32 = 0x1A0;
}

const USER: i32 = 16;
const FIRST_LIST: u64 = 100;
const FIRST_BUTTON: u64 = 200;
const LAST_BUTTON: u64 = FIRST_BUTTON + 6;
const ROW: i32 = 24;

fn dialog<'a>(window: u64) -> Option<&'a mut Dialog> {
    // SAFETY: `procedure` sets it, and it lasts as long as the box. A window belongs to a single
    // thread.
    unsafe { (GetWindowLongPtrW(window, USER) as *mut Dialog).as_mut() }
}

/// `TB_CUSTOMIZE`.
pub fn customize(window: u64) {
    let count = bar(window).map_or(0, |bar| bar.buttons.len());
    notify_target(window, notice::BEGIN);
    // If nothing can be put anywhere, there is nothing to choose.
    let can_be = (0..=count).any(|at| allows(window, notice::CAN_INSERT, at));
    if can_be {
        let mut dialog = Dialog {
            window,
            available: Vec::new(),
            lists: [0; 2],
            buttons: [0; 7],
            is_help_hidden: false,
        };
        let title: Vec<u16> = "Personalizar barra de herramientas"
            .encode_utf16()
            .collect();
        let template = template(&title);
        // SAFETY: everything lasts as long as the box, which is closed before returning.
        unsafe {
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                template.as_ptr().cast(),
                parent_of(window),
                procedure,
                &raw mut dialog as u64,
            );
        }
    }
    notify_target(window, notice::END);
}

fn build(window: u64, dialog: &mut Dialog) {
    /// `LBS_NOTIFY`, `LBS_OWNERDRAWFIXED` and `LBS_HASSTRINGS`.
    const LIST: u32 = 0x1 | 0x10 | 0x40;
    const TAB_STOP: u32 = 0x1_0000;
    const MARGIN: i32 = 12;
    const WIDTH: i32 = 200;
    const HEIGHT: i32 = 10 * ROW + 2;
    const BUTTON: Point = Point { x: 100, y: 26 };
    let label = line_height(0) + 6;
    let top = MARGIN + label;
    let second = MARGIN + WIDTH + MARGIN + BUTTON.x + MARGIN;
    for (at, (name, left)) in [
        ("Botones &disponibles:", MARGIN),
        ("Botones de la &barra:", second),
    ]
    .into_iter()
    .enumerate()
    {
        let text: Vec<u16> = name.encode_utf16().collect();
        let area = Rect::sized(left, MARGIN, WIDTH, label);
        let child = |class, style, id, area| Child {
            class,
            style,
            id,
            area,
        };
        create(window, &text, child("Static", 0, 0xFFFF, area));
        let style = LIST | TAB_STOP | ws::VERTICAL_SCROLL | ws::BORDER;
        let area = Rect::sized(left, top, WIDTH, HEIGHT);
        let list = create(
            window,
            &[],
            child("ListBox", style, FIRST_LIST + at as u64, area),
        );
        send(list, lb::SET_HEIGHT, 0, ROW as u64);
        dialog.lists[at] = list;
    }
    let middle = MARGIN + WIDTH + MARGIN;
    let right = second + WIDTH + MARGIN;
    let step = BUTTON.y + 6;
    let places = [
        (middle, top + HEIGHT / 2 - step),
        (middle, top + HEIGHT / 2),
        (right, top + HEIGHT / 2 - step),
        (right, top + HEIGHT / 2),
        (right, top),
        (right, top + HEIGHT - step - BUTTON.y),
        (right, top + HEIGHT - BUTTON.y),
    ];
    for (at, (left, top)) in places.into_iter().enumerate() {
        if at == id::HELP && dialog.is_help_hidden {
            continue;
        }
        let text: Vec<u16> = NAMES[at].encode_utf16().collect();
        let child = Child {
            class: "Button",
            style: TAB_STOP,
            id: FIRST_BUTTON + at as u64,
            area: Rect::sized(left, top, BUTTON.x, BUTTON.y),
        };
        dialog.buttons[at] = create(window, &text, child);
    }
    let owner = parent_of(dialog.window);
    resize(
        window,
        owner,
        right + BUTTON.x + MARGIN,
        top + HEIGHT + MARGIN,
    );
}

/// Fills the two lists again.
fn refill(window: u64, chosen: [i32; 2]) {
    let Some(dialog) = dialog(window) else {
        return;
    };
    let bar_window = dialog.window;
    let known = all_offered(bar_window);
    let is_used = |offer: &Offer| {
        bar(bar_window).is_some_and(|bar| bar.index_of(offer.raw.command).is_some())
    };
    dialog.available = core::iter::once(Offer::separator())
        .chain(
            known
                .into_iter()
                .filter(|offer| !offer.is_separator() && !is_used(offer)),
        )
        .collect();
    let count = bar(bar_window).map_or(0, |bar| bar.buttons.len());
    let own = (0..count).filter_map(|at| current(bar_window, at));
    // Those that only have a picture say their name when asked about.
    let names = all_offered(bar_window);
    let own: Vec<Vec<u16>> = own
        .map(|offer| match offer.name.is_empty() {
            true => names
                .iter()
                .find(|other| other.raw.command == offer.raw.command)
                .map_or(Vec::new(), |other| other.name.clone()),
            false => offer.name,
        })
        .collect();
    let free: Vec<Vec<u16>> = dialog.available.iter().map(|o| o.name.clone()).collect();
    for (at, names) in [free, own].into_iter().enumerate() {
        let list = dialog.lists[at];
        send(list, lb::RESET, 0, 0);
        for name in &names {
            let name: Vec<u16> = without_prefix(name).into_iter().chain([0]).collect();
            send(list, lb::ADD, 0, name.as_ptr() as u64);
        }
        let last = names.len() as i32 - 1;
        send(list, lb::SET_CURRENT, chosen[at].min(last) as u64, 0);
    }
    enable(window);
}

fn chosen(dialog: &Dialog, list: usize) -> i32 {
    send(dialog.lists[list], lb::GET_CURRENT, 0, 0) as i32
}

/// Disables the buttons that would do nothing.
fn enable(window: u64) {
    let Some(dialog) = dialog(window) else {
        return;
    };
    let own = chosen(dialog, OWN);
    let count = bar(dialog.window).map_or(0, |bar| bar.buttons.len()) as i32;
    let has_own = (0..count).contains(&own);
    let is_movable = has_own && allows(dialog.window, notice::CAN_DELETE, own as usize);
    let can_go = |to: i32| allows(dialog.window, notice::CAN_INSERT, to as usize);
    let place = if has_own { own } else { count };
    for (at, is_on) in [
        (id::ADD, chosen(dialog, AVAILABLE) >= 0 && can_go(place)),
        (id::REMOVE, is_movable),
        (id::UP, is_movable && own > 0 && can_go(own - 1)),
        (id::DOWN, is_movable && own + 1 < count && can_go(own + 1)),
    ] {
        // SAFETY: it is a control of the box.
        unsafe { EnableWindow(dialog.buttons[at], is_on as i32) };
    }
}

fn press(window: u64, button: usize) {
    /// `TBNRF_ENDCUSTOMIZE`.
    const FINISH: u64 = 2;
    let Some(dialog) = dialog(window) else {
        return;
    };
    let bar_window = dialog.window;
    let (free, own) = (chosen(dialog, AVAILABLE), chosen(dialog, OWN));
    let count = bar(bar_window).map_or(0, |bar| bar.buttons.len());
    let mut next = [free, own];
    match button {
        id::ADD => {
            let Some(offer) = dialog.available.get(free as usize).cloned() else {
                return;
            };
            let at = if own < 0 { count } else { own as usize };
            put(bar_window, at, &offer);
            next[OWN] = at as i32 + 1;
        }
        id::REMOVE if own >= 0 => {
            take(bar_window, own as usize);
        }
        id::UP | id::DOWN if own >= 0 => {
            let to = if button == id::UP { own - 1 } else { own + 1 };
            if to < 0 || to as usize >= count {
                return;
            }
            if let Some(offer) = take(bar_window, own as usize) {
                put(bar_window, to as usize, &offer);
            }
            next[OWN] = to;
        }
        id::CLOSE => {
            // SAFETY: it is this box.
            unsafe { EndDialog(window, 1) };
            return;
        }
        id::RESET => {
            if notify_target(bar_window, notice::RESET) == FINISH {
                // SAFETY: it is this box.
                unsafe { EndDialog(window, 1) };
                return;
            }
        }
        id::HELP => {
            notify_target(bar_window, notice::HELP);
            return;
        }
        _ => return,
    }
    refill(window, next);
    notify_target(bar_window, notice::CHANGED);
}

/// An item of the lists: the button's picture and its name.
fn draw_row(window: u64, drawn: &crate::status::DrawItem) {
    const SELECTED: u32 = 1;
    const GAP: i32 = 4;
    let Some(dialog) = dialog(window) else {
        return;
    };
    let is_chosen = drawn.state & SELECTED != 0;
    let (back, color) = match is_chosen {
        true => (theme::accent(), theme::accent_text()),
        false => (theme::window(), theme::text()),
    };
    fill(drawn.context, &drawn.area, back);
    let at = drawn.item as usize;
    let raw = match dialog.lists[AVAILABLE] == drawn.window {
        true => dialog.available.get(at).map(|offer| offer.raw),
        false => current(dialog.window, at).map(|offer| offer.raw),
    };
    let (Some(raw), Some(found)) = (raw, bar(dialog.window)) else {
        return;
    };
    let size = found.image_size();
    let mut left = drawn.area.left + GAP;
    if raw.style & kind::SEPARATOR == 0 && raw.image >= 0 {
        let y = (drawn.area.top + drawn.area.bottom - size.y) / 2;
        clipped(drawn.context, &drawn.area, || {
            let place = Point { x: left, y };
            draw_image(found, drawn.context, raw.image, place, true, false, false);
        });
    }
    left += size.x.min(ROW) + GAP;
    const GET_TEXT: u32 = 0x189;
    const GET_LENGTH: u32 = 0x18A;
    let length = send(drawn.window, GET_LENGTH, at as u64, 0) as i32;
    let mut name = alloc::vec![0u16; length.max(0) as usize + 1];
    send(drawn.window, GET_TEXT, at as u64, name.as_mut_ptr() as u64);
    name.pop();
    let area = Rect { left, ..drawn.area };
    // SAFETY: the background is not erased behind the characters.
    unsafe { SetBkMode(drawn.context, 1) };
    text(drawn.context, &name, &area, format::LINE, color);
}

unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    const INIT_DIALOG: u32 = 0x110;
    const CANCEL: u64 = 2;
    const CHANGED: u64 = 1;
    const DOUBLE: u64 = 2;
    match message {
        INIT_DIALOG => {
            // `NMTBINITCUSTOMIZE`.
            #[repr(C)]
            struct Starting {
                header: Notice,
                dialog: u64,
            }
            const HIDE_HELP: u64 = 1;
            // SAFETY: it is the one passed when creating it, which outlives it.
            let dialog = unsafe {
                SetWindowLongPtrW(window, USER, l as i64);
                &mut *(l as *mut Dialog)
            };
            let mut starting = Starting {
                header: Notice::default(),
                dialog: window,
            };
            let answer = tell(dialog.window, notice::START, &mut starting);
            dialog.is_help_hidden = answer == HIDE_HELP;
            build(window, dialog);
            refill(window, [0, 0]);
            1
        }
        wm::COMMAND => {
            let (control, code) = (w & 0xFFFF, w >> 16 & 0xFFFF);
            match control {
                CANCEL => press(window, id::CLOSE),
                FIRST_BUTTON..=LAST_BUTTON if code == 0 => {
                    press(window, (control - FIRST_BUTTON) as usize);
                }
                FIRST_LIST | 101 if code == CHANGED => enable(window),
                // With two clicks it moves to the other one.
                FIRST_LIST if code == DOUBLE => press(window, id::ADD),
                101 if code == DOUBLE => press(window, id::REMOVE),
                _ => {}
            }
            1
        }
        wm::DRAW_ITEM => {
            // SAFETY: it is what the lists send.
            draw_row(window, unsafe { &*(l as *const crate::status::DrawItem) });
            1
        }
        _ => 0,
    }
}

// Saving and restoring.

/// `TBSAVEPARAMS`.
#[repr(C)]
pub struct Place {
    key: u64,
    path: u64,
    name: u64,
}

/// `NMTBSAVE`.
#[repr(C)]
struct Saving {
    header: Notice,
    data: *mut u32,
    current: *mut u32,
    size: u32,
    at: i32,
    count: i32,
    button: Raw,
}

/// `NMTBRESTORE`.
#[repr(C)]
struct Restoring {
    header: Notice,
    data: *mut u32,
    current: *mut u32,
    size: u32,
    at: i32,
    count: i32,
    record: i32,
    button: Raw,
}

/// What a separator is recorded with.
const SEPARATOR_MARK: u32 = u32::MAX;
const BINARY: u32 = 3;

pub unsafe fn save(window: u64, place: &Place, narrow: bool) -> bool {
    const WRITE: u32 = 2;
    let Some(found) = bar(window) else {
        return false;
    };
    let raws: Vec<Raw> = found.buttons.iter().map(Button::raw).collect();
    let mut own = alloc::vec![0u32; raws.len()];
    let size = |count: usize| (count * size_of::<u32>()) as u32;
    let mut saving = Saving {
        header: Notice::default(),
        data: own.as_mut_ptr(),
        current: own.as_mut_ptr(),
        size: size(own.len()),
        at: -1,
        count: raws.len() as i32,
        button: Raw::default(),
    };
    // The program can give a larger space, to record its own things too.
    tell(window, notice::SAVE, &mut saving);
    for (at, raw) in raws.iter().enumerate() {
        let is_separator = raw.style & kind::SEPARATOR != 0;
        // SAFETY: there is space for all of them: ours or the one the program has given.
        unsafe {
            *saving.current = match is_separator {
                true => SEPARATOR_MARK,
                false => raw.command as u32,
            };
            saving.current = saving.current.add(1);
        }
        saving.at = at as i32;
        saving.button = *raw;
        tell(window, notice::SAVE, &mut saving);
    }
    // SAFETY: the texts end in a null, and what the program says there is gets written.
    unsafe {
        let path = with_null(read_text(place.path, narrow));
        let name = with_null(read_text(place.name, narrow));
        let mut key = 0;
        let error = RegCreateKeyExW(
            place.key,
            path.as_ptr(),
            0,
            null(),
            0,
            WRITE,
            null(),
            &mut key,
            null_mut(),
        );
        if error != 0 {
            return false;
        }
        let data = saving.data.cast();
        let error = RegSetValueExW(key, name.as_ptr(), 0, BINARY, data, saving.size);
        RegCloseKey(key);
        error == 0
    }
}

fn with_null(text: Vec<u16>) -> Vec<u16> {
    text.into_iter().chain([0]).collect()
}

unsafe fn saved(place: &Place, narrow: bool) -> Option<Vec<u32>> {
    const READ: u32 = 1;
    // SAFETY: the texts end in a null, and what fits is read.
    unsafe {
        let path = with_null(read_text(place.path, narrow));
        let name = with_null(read_text(place.name, narrow));
        let (mut key, mut size) = (0, 0);
        if RegOpenKeyExW(place.key, path.as_ptr(), 0, READ, &mut key) != 0 {
            return None;
        }
        let name = name.as_ptr();
        let none = null_mut();
        let mut error = RegQueryValueExW(key, name, none, none, null_mut(), &mut size);
        let mut data = alloc::vec![0u32; (size as usize).div_ceil(4)];
        if error == 0 {
            let target = data.as_mut_ptr().cast();
            error = RegQueryValueExW(key, name, none, none, target, &mut size);
        }
        RegCloseKey(key);
        data.truncate(size as usize / 4);
        (error == 0).then_some(data)
    }
}

pub unsafe fn restore(window: u64, place: &Place, narrow: bool) -> bool {
    // SAFETY: the caller guarantees it.
    let Some(mut data) = (unsafe { saved(place, narrow) }) else {
        return false;
    };
    let mut restoring = Restoring {
        header: Notice::default(),
        data: data.as_mut_ptr(),
        current: data.as_mut_ptr(),
        size: (data.len() * size_of::<u32>()) as u32,
        at: -1,
        count: data.len() as i32,
        record: size_of::<u32>() as i32,
        button: Raw::default(),
    };
    // With anything other than zero, the program does not want it.
    if tell(window, notice::RESTORE, &mut restoring) != 0 {
        return false;
    }
    let count = bar(window).map_or(0, |bar| bar.buttons.len());
    let mut known: Vec<Offer> = (0..count).filter_map(|at| current(window, at)).collect();
    known.extend(all_offered(window));
    for at in (0..count).rev() {
        delete(window, at);
    }
    for at in 0..restoring.count {
        let end = restoring.data.wrapping_byte_add(restoring.size as usize);
        if restoring.current >= end {
            break;
        }
        // SAFETY: it is inside the data.
        let command = unsafe {
            let command = *restoring.current;
            restoring.current = restoring.current.add(1);
            command
        };
        let mut offer = match command {
            SEPARATOR_MARK => Offer::separator(),
            command => {
                let same =
                    |offer: &&Offer| !offer.is_separator() && offer.raw.command as u32 == command;
                known.iter().find(same).cloned().unwrap_or(Offer {
                    raw: Raw {
                        command: command as i32,
                        ..Raw::default()
                    },
                    name: Vec::new(),
                })
            }
        };
        restoring.at = at;
        restoring.button = offer.raw;
        tell(window, notice::RESTORE, &mut restoring);
        offer.raw = restoring.button;
        // Those that nobody knows any more do not come back.
        let is_known = offer.is_separator() || offer.raw.state != 0 || !offer.name.is_empty();
        if is_known {
            let last = bar(window).map_or(0, |bar| bar.buttons.len());
            put(window, last, &offer);
        }
    }
    true
}

// The standard pictures.

/// Those for editing, those of the views and those for navigating, in the icon font.
const EDIT: [u16; 15] = [
    0xE8C6, 0xE8C8, 0xE77F, 0xE7A7, 0xE7A6, 0xE74D, 0xE7C3, 0xE8E5, 0xE74E, 0xE7B3, 0xE90F, 0xE897,
    0xE721, 0xE70F, 0xE749,
];
const VIEWS: [u16; 12] = [
    0xE8A9, 0xE71D, 0xE8FD, 0xE700, 0xE8CB, 0xE8CB, 0xE787, 0xE8EC, 0xE74A, 0xE703, 0xE711, 0xE8F4,
];
const HISTORY: [u16; 5] = [0xE72B, 0xE72A, 0xE734, 0xE710, 0xE8F1];

/// Those of an `IDB_*` number, and their side.
fn glyphs(number: u64) -> Option<(&'static [u16], i32)> {
    const SMALL: i32 = 16;
    const LARGE: i32 = 24;
    Some(match number {
        0 => (&EDIT, SMALL),
        1 => (&EDIT, LARGE),
        4 => (&VIEWS, SMALL),
        5 => (&VIEWS, LARGE),
        8 | 12..=15 => (&HISTORY, SMALL),
        9 => (&HISTORY, LARGE),
        _ => return None,
    })
}

/// Adds some standard pictures to a list of whatever size. Says how many.
pub fn add_common(list: u64, number: u64) -> Option<usize> {
    const FONT: &str = "Segoe Fluent Icons";
    let (glyphs, _) = glyphs(number)?;
    let (width, height) = size_of_images(list)?;
    let side = width.min(height);
    // SAFETY: the structure only has numbers.
    let mut description = unsafe { core::mem::zeroed::<LogFont>() };
    description.height = -side;
    description.weight = 400;
    let name = wide(FONT);
    description.name[..name.len()].copy_from_slice(&name);
    // SAFETY: the font is created and deleted here.
    unsafe {
        let font = CreateFontIndirectW(&description);
        for &glyph in glyphs {
            let area = Rect::sized(0, 0, width, height);
            let mut pixels = crate::images::rendered(&area, font, |context| {
                fill(context, &area, theme::text());
                let options = format::CENTER | format::MIDDLE | format::ONE_LINE;
                text(context, &[glyph], &area, options, theme::window());
            });
            // White on black: how light each pixel ends up is its opacity.
            for pixel in &mut pixels {
                let alpha = *pixel >> 8 & 0xFF;
                let part = (theme::mark() & 0xFF) * alpha / 255;
                *pixel = alpha << 24 | part << 16 | part << 8 | part;
            }
            crate::images::append(list, pixels);
        }
        DeleteObject(font);
    }
    Some(glyphs.len())
}

/// `TB_LOADIMAGES`: the first of those added.
pub fn load_common(window: u64, number: u64) -> u64 {
    const COLOR_32: u32 = 0x20;
    let (Some(found), Some((_, side))) = (bar(window), glyphs(number)) else {
        return 0;
    };
    let list = match found.images[0].first() {
        Some(&(_, images)) => images,
        None => {
            if found.bitmaps == 0 {
                found.bitmap_size = Point { x: side, y: side };
                found.bitmaps = crate::images::ImageList_Create(side, side, COLOR_32, 0, 8);
            }
            found.bitmaps
        }
    };
    let first = crate::images::ImageList_GetImageCount(list);
    add_common(list, number);
    if let Some(found) = bar(window) {
        found.bitmap_count = crate::images::ImageList_GetImageCount(list);
        found.measure_all(window);
        redraw(window);
    }
    first as u64
}
