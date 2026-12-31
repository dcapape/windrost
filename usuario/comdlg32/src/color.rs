//! `ChooseColor`: the usual colors, those the program keeps and any other one, by its hue or by its
//! components.

use crate::dialog::*;
use crate::error::{DIALOG_FAILURE, STRUCT_SIZE, fail, set};
use crate::native::*;
use alloc::vec::Vec;
use core::ptr::null;

/// `CHOOSECOLORW`, which is the same with single-byte texts.
#[repr(C)]
pub struct Asked {
    size: u32,
    owner: u64,
    instance: u64,
    result: u32,
    custom: *mut [u32; 16],
    flags: u32,
    data: u64,
    hook: Option<Procedure>,
    template: u64,
}

mod flag {
    pub const START: u32 = 0x1;
    pub const OPEN: u32 = 0x2;
    pub const NEVER_OPEN: u32 = 0x4;
    pub const SHOW_HELP: u32 = 0x8;
    pub const HOOK: u32 = 0x10;
    pub const TEMPLATE: u32 = 0x20;
    pub const TEMPLATE_HANDLE: u32 = 0x40;
}

mod id {
    pub const SPECTRUM: u64 = 710;
    pub const LIGHTS: u64 = 702;
    pub const HUE: u64 = 703;
    pub const SATURATION: u64 = 704;
    pub const LIGHT: u64 = 705;
    pub const RED: u64 = 706;
    pub const GREEN: u64 = 707;
    pub const BLUE: u64 = 708;
    pub const PREVIEW: u64 = 709;
    pub const ADD: u64 = 712;
    pub const MORE: u64 = 719;
    pub const BASIC: u64 = 720;
    pub const CUSTOM: u64 = 721;
}

/// The usual ones, as `0xRRGGBB`.
const BASIC: [u32; 48] = [
    0xFF8080, 0xFFFF80, 0x80FF80, 0x00FF80, 0x80FFFF, 0x0080FF, 0xFF80C0, 0xFF80FF, //
    0xFF0000, 0xFFFF00, 0x80FF00, 0x00FF40, 0x00FFFF, 0x0080C0, 0x8080C0, 0xFF00FF, //
    0x804040, 0xFF8040, 0x00FF00, 0x008080, 0x004080, 0x8080FF, 0x800040, 0xFF0080, //
    0x800000, 0xFF8000, 0x008000, 0x008040, 0x0000FF, 0x0000A0, 0x800080, 0x8000FF, //
    0x400000, 0x804000, 0x004000, 0x004040, 0x000080, 0x000040, 0x400040, 0x400080, //
    0x000000, 0x808000, 0x808040, 0x808080, 0x408080, 0xC0C0C0, 0x400040, 0xFFFFFF,
];
const COLUMNS: i32 = 8;
const CELL: Point = Point { x: 27, y: 23 };
/// The spectrum, and the luminance strip to its right.
const SPECTRUM: Point = Point { x: 200, y: 180 };
const LIGHTS: Point = Point { x: 26, y: 180 };
const BAR: i32 = 14;
/// Hue, saturation and luminance go from 0 to this number.
const FULL: i32 = 240;

struct State {
    asked: *mut Asked,
    color: u32,
    /// Hue, saturation and luminance, which are kept even if the color does not distinguish them.
    tone: [i32; 3],
    custom: [u32; 16],
    /// Where the next one is stored.
    slot: usize,
    is_quiet: bool,
    is_open: bool,
    is_foreign: bool,
    /// The marked square of each grid.
    marks: [i32; 2],
    /// The spectrum, drawn once.
    spectrum: Vec<u32>,
}

const fn swapped(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF
}

fn parts(color: u32) -> [i32; 3] {
    [0, 8, 16].map(|at| (color >> at & 0xFF) as i32)
}

const fn joined([red, green, blue]: [i32; 3]) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

/// Hue, saturation and luminance of a color, with the rounding documented by Windows.
fn tone_of(color: u32) -> [i32; 3] {
    /// The hue of a gray, which has none.
    const NO_HUE: i32 = FULL * 2 / 3;
    let [red, green, blue] = parts(color);
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (sum, range) = (most + least, most - least);
    let light = (sum * FULL + 255) / 510;
    if range == 0 {
        return [NO_HUE, 0, light];
    }
    let around = if light <= FULL / 2 { sum } else { 510 - sum };
    let saturation = (range * FULL + around / 2) / around;
    let away = |part: i32| ((most - part) * (FULL / 6) + range / 2) / range;
    let hue = if most == red {
        away(blue) - away(green)
    } else if most == green {
        FULL / 3 + away(red) - away(blue)
    } else {
        FULL * 2 / 3 + away(green) - away(red)
    };
    [hue.rem_euclid(FULL), saturation, light]
}

fn color_of([hue, saturation, light]: [i32; 3]) -> u32 {
    if saturation == 0 {
        let gray = light * 255 / FULL;
        return joined([gray; 3]);
    }
    let high = match light <= FULL / 2 {
        true => (light * (FULL + saturation) + FULL / 2) / FULL,
        false => light + saturation - (light * saturation + FULL / 2) / FULL,
    };
    let low = 2 * light - high;
    let part = |hue: i32| {
        const SIXTH: i32 = FULL / 6;
        let hue = hue.rem_euclid(FULL);
        let climb = |hue: i32| low + ((high - low) * hue + SIXTH / 2) / SIXTH;
        let value = if hue < SIXTH {
            climb(hue)
        } else if hue < FULL / 2 {
            high
        } else if hue < FULL * 2 / 3 {
            climb(FULL * 2 / 3 - hue)
        } else {
            low
        };
        (value * 255 + FULL / 2) / FULL
    };
    joined([hue + FULL / 3, hue, hue - FULL / 3].map(part))
}

const AREA: &str = "windrost colores";

/// The class of the color areas: grids, spectrum, strip and sample.
pub fn register() {
    const DOUBLE_CLICKS: u32 = 8;
    const ARROW: u64 = 32512;
    let name = wide(AREA);
    // SAFETY: the name is valid during the call, and the function is from this DLL.
    unsafe {
        RegisterClassW(&Class {
            style: DOUBLE_CLICKS,
            procedure: area,
            class_extra: 0,
            window_extra: 0,
            instance: crate::module(),
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: 0,
            name: name.as_ptr(),
        });
    }
}

pub unsafe extern "system" fn ChooseColorW(asked: *mut Asked) -> i32 {
    unsafe { choose(asked, false) }
}

unsafe fn choose(asked: *mut Asked, narrow: bool) -> i32 {
    let Some(given) = (unsafe { asked.as_mut() }) else {
        return fail(STRUCT_SIZE);
    };
    if given.size as usize != size_of::<Asked>() {
        return fail(STRUCT_SIZE);
    }
    set(0);
    let color = match given.flags & flag::START {
        0 => 0,
        _ => given.result & 0xFF_FFFF,
    };
    let basic = BASIC.iter().position(|&basic| swapped(basic) == color);
    let templates = (flag::TEMPLATE, flag::TEMPLATE_HANDLE);
    let source = unsafe {
        Source::read(
            given.flags,
            templates,
            given.instance,
            given.template,
            narrow,
        )
    };
    let mut state = State {
        asked,
        is_foreign: source.is_foreign(),
        color,
        tone: tone_of(color),
        custom: match given.custom.is_null() {
            true => [0xFF_FFFF; 16],
            false => unsafe { *given.custom },
        },
        slot: 0,
        is_quiet: false,
        is_open: given.flags & flag::OPEN != 0,
        marks: [basic.map_or(-1, |at| at as i32), -1],
        spectrum: Vec::new(),
    };
    let parameter = &raw mut state as u64;
    let result = source.open(given.owner, PLAIN, procedure, parameter, true);
    if !given.custom.is_null() {
        unsafe { *given.custom = state.custom };
    }
    match result {
        1 => {
            given.result = state.color;
            1
        }
        -1 => fail(DIALOG_FAILURE),
        _ => 0,
    }
}

pub unsafe extern "system" fn ChooseColorA(asked: *mut Asked) -> i32 {
    unsafe { choose(asked, true) }
}

const CLOSED: i32 = 12 * 2 + CELL.x * COLUMNS;
const OPENED: i32 = CLOSED + SPECTRUM.x + LIGHTS.x + 24;
const HEIGHT: i32 = 346;

fn start(dialog: u64, given: u64) {
    keep(dialog, given as *mut State);
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let flags = unsafe { (*state.asked).flags };
    if state.is_foreign {
        mark_foreign(dialog);
    }
    set_title(dialog, "Color");
    let grid = |id: u64, y: i32, rows: i32| {
        let area = at(12, y, CELL.x * COLUMNS, CELL.y * rows);
        add_area(dialog, ws::TAB_STOP, area, id)
    };
    label(dialog, "Colores básicos:", at(12, 10, 200, 18));
    let basic = grid(id::BASIC, 30, 6);
    label(dialog, "Colores personalizados:", at(12, 178, 200, 18));
    grid(id::CUSTOM, 198, 2);
    let width = CLOSED - 24;
    let more = button(
        dialog,
        "&Definir colores personalizados >>",
        at(12, 254, width, 26),
        id::MORE,
    );
    if state.is_open || flags & flag::NEVER_OPEN != 0 {
        enable(more, false);
    }
    button(dialog, "Aceptar", at(12, HEIGHT - 40, 88, 26), OK);
    button(dialog, "Cancelar", at(108, HEIGHT - 40, 88, 26), CANCEL);

    let x = CLOSED;
    if flags & flag::SHOW_HELP != 0 {
        button(dialog, "Ay&uda", at(12, HEIGHT - 72, 88, 26), HELP);
    }
    let area = at(x, 30, SPECTRUM.x, SPECTRUM.y);
    add_area(dialog, 0, area, id::SPECTRUM);
    let area = at(x + SPECTRUM.x + 10, 30, LIGHTS.x, LIGHTS.y);
    add_area(dialog, 0, area, id::LIGHTS);
    add_area(dialog, 0, at(x, 222, 56, 40), id::PREVIEW);
    label(dialog, "Color", at(x, 264, 56, 18));
    const NUMBERS: u32 = 0x2000;
    let fields = [
        ("&Matiz:", id::HUE, "&Rojo:", id::RED),
        ("&Sat.:", id::SATURATION, "&Verde:", id::GREEN),
        ("&Lum.:", id::LIGHT, "&Azul:", id::BLUE),
    ];
    for (row, (tone, tone_id, part, part_id)) in fields.into_iter().enumerate() {
        let y = 220 + row as i32 * 26;
        label(dialog, tone, at(x + 66, y + 3, 40, 18));
        edit(dialog, at(x + 106, y, 36, 22), tone_id, NUMBERS);
        label(dialog, part, at(x + 152, y + 3, 42, 18));
        edit(dialog, at(x + 194, y, 36, 22), part_id, NUMBERS);
    }
    let area = at(x, HEIGHT - 40, OPENED - 12 - x, 26);
    button(
        dialog,
        "A&gregar a los colores personalizados",
        area,
        id::ADD,
    );
    show_values(dialog, true, true);
    resize(dialog);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(basic) };
}

/// Puts a color area. A template of the program only says where each one goes.
fn add_area(dialog: u64, style: u32, area: Rect, id: u64) -> u64 {
    if !is_foreign(dialog) {
        return add(dialog, AREA, "", style, area, id);
    }
    let mark = item(dialog, id);
    if mark == 0 {
        return 0;
    }
    let area = place_of(dialog, mark);
    let name = wide(AREA);
    // SAFETY: the name is valid during the call, and the mark is a control of the dialog.
    unsafe {
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            null(),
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
        // Where it was, so that Tab follows the same order.
        const ONLY_ORDER: u32 = swp::NO_ACTIVATE | 1 | 2;
        SetWindowPos(window, mark, 0, 0, 0, 0, ONLY_ORDER);
        DestroyWindow(mark);
        window
    }
}

/// The right-hand part can only be used when it is visible.
fn resize(dialog: u64) {
    const FIRST_CHILD: u32 = 5;
    const NEXT: u32 = 2;
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    if state.is_foreign {
        return;
    }
    fit(dialog, if state.is_open { OPENED } else { CLOSED }, HEIGHT);
    // SAFETY: it only reads numbers.
    let mut control = unsafe { GetWindow(dialog, FIRST_CHILD) };
    while control != 0 {
        if place_of(dialog, control).left >= CLOSED {
            show(control, state.is_open);
        }
        control = unsafe { GetWindow(control, NEXT) };
    }
}

fn set_number(dialog: u64, id: u64, value: i32) {
    set_text(item(dialog, id), &units(&alloc::format!("{value}")));
}

fn show_values(dialog: u64, tones: bool, components: bool) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let was_quiet = core::mem::replace(&mut state.is_quiet, true);
    if tones {
        for (id, value) in [id::HUE, id::SATURATION, id::LIGHT]
            .into_iter()
            .zip(state.tone)
        {
            set_number(dialog, id, value);
        }
    }
    if components {
        let values = parts(state.color);
        for (id, value) in [id::RED, id::GREEN, id::BLUE].into_iter().zip(values) {
            set_number(dialog, id, value);
        }
    }
    state.is_quiet = was_quiet;
    for id in [id::SPECTRUM, id::LIGHTS, id::PREVIEW] {
        redraw(item(dialog, id));
    }
}

fn pick(dialog: u64, color: u32) {
    if let Some(state) = state::<State>(dialog) {
        state.color = color;
        state.tone = tone_of(color);
        show_values(dialog, true, true);
    }
}

fn pick_tone(dialog: u64, tone: [i32; 3]) {
    if let Some(state) = state::<State>(dialog) {
        state.tone = tone;
        state.color = color_of(tone);
        show_values(dialog, true, true);
    }
}

/// Something has been typed in a field.
fn typed(dialog: u64, id: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    if state.is_quiet {
        return;
    }
    let control = item(dialog, id);
    let text = text_of(control);
    let digits = text
        .iter()
        .filter_map(|&unit| (unit as u8 as char).to_digit(10));
    let value = digits.fold(0, |value, digit| (value * 10 + digit as i32).min(9999));
    let most = match id {
        id::HUE => FULL - 1,
        id::SATURATION | id::LIGHT => FULL,
        _ => 255,
    };
    if value > most {
        // It stays at the maximum, and writing it notifies again.
        set_number(dialog, id, most);
        return;
    }
    let is_tone = matches!(id, id::HUE | id::SATURATION | id::LIGHT);
    if is_tone {
        state.tone[(id - id::HUE) as usize] = value;
        state.color = color_of(state.tone);
    } else {
        let mut parts = parts(state.color);
        parts[(id - id::RED) as usize] = value;
        state.color = joined(parts);
        state.tone = tone_of(state.color);
    }
    show_values(dialog, !is_tone, is_tone);
}

fn accept(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: it is the structure of the program, which waits for it to finish.
    let given = unsafe { &mut *state.asked };
    if let (Some(hook), true) = (given.hook, given.flags & flag::HOOK != 0) {
        let name = wide("commdlg_ColorOK");
        let before = core::mem::replace(&mut given.result, state.color);
        // SAFETY: it is the function of the program, which may not accept the color.
        unsafe {
            let message = RegisterWindowMessageW(name.as_ptr());
            if hook(dialog, message, 0, state.asked as u64) != 0 {
                given.result = before;
                return;
            }
        }
    }
    // SAFETY: no lleva punteros.
    unsafe { EndDialog(dialog, 1) };
}

fn command(dialog: u64, id: u64, code: u64) -> u64 {
    const CHANGED: u64 = 0x300;
    match (id, code) {
        (OK, 0) => accept(dialog),
        // SAFETY: no lleva punteros.
        (CANCEL, 0) => _ = unsafe { EndDialog(dialog, 0) },
        (HELP, 0) => {
            if let Some(state) = state::<State>(dialog) {
                ask_help(unsafe { (*state.asked).owner }, state.asked as u64);
            }
        }
        (id::MORE, 0) => {
            if let Some(state) = state::<State>(dialog) {
                state.is_open = true;
                resize(dialog);
                // SAFETY: no lleva punteros.
                unsafe { SetFocus(item(dialog, id::HUE)) };
                enable(item(dialog, id::MORE), false);
            }
        }
        (id::ADD, 0) => {
            if let Some(state) = state::<State>(dialog) {
                state.custom[state.slot] = state.color;
                state.slot = (state.slot + 1) % state.custom.len();
                redraw(item(dialog, id::CUSTOM));
            }
        }
        (id::HUE..=id::BLUE, CHANGED) => typed(dialog, id),
        _ => return 0,
    }
    1
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start(dialog, l);
    }
    let hooked = state::<State>(dialog).and_then(|state| {
        // SAFETY: it is the structure of the program, which waits for it to finish.
        let given = unsafe { &*state.asked };
        let hook = given.hook.filter(|_| given.flags & flag::HOOK != 0)?;
        let l = if message == wm::INIT_DIALOG {
            state.asked as u64
        } else {
            l
        };
        Some(unsafe { hook(dialog, message, w, l) })
    });
    if let Some(done) = hooked
        && done != 0
        && message != wm::INIT_DIALOG
    {
        return done;
    }
    match message {
        wm::COMMAND => command(dialog, w & 0xFFFF, w >> 16 & 0xFFFF),
        wm::DESTROY => {
            forget(dialog);
            0
        }
        _ => 0,
    }
}

// The color areas.

fn fill(context: u64, area: &Rect, color: u32) {
    // SAFETY: the brush is deleted after using it.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(context, area, brush);
        DeleteObject(brush);
    }
}

const DARK: u32 = 0x7A_7A7A;

/// The one of the system.
fn accent() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { MiosPalette() as u32 }
}

/// The size of each square of a grid, with its gap.
fn cell_of(size: &Rect, count: usize) -> Point {
    Point {
        x: (size.right / COLUMNS).max(1),
        y: (size.bottom / (count as i32 / COLUMNS)).max(1),
    }
}

fn draw_grid(context: u64, size: &Rect, colors: &[u32], mark: i32, has_focus: bool) {
    let side = cell_of(size, colors.len());
    for (at_, color) in colors.iter().enumerate() {
        let (column, row) = (at_ as i32 % COLUMNS, at_ as i32 / COLUMNS);
        let cell = at(column * side.x, row * side.y, side.x - 5, side.y - 5);
        let grown = |by: i32| Rect {
            left: cell.left + by,
            top: cell.top + by,
            right: cell.right - by,
            bottom: cell.bottom - by,
        };
        if at_ as i32 == mark {
            fill(context, &cell, if has_focus { accent() } else { DARK });
            fill(context, &grown(2), 0xFF_FFFF);
            fill(context, &grown(3), *color);
        } else {
            fill(context, &cell, DARK);
            fill(context, &grown(1), *color);
        }
    }
}

/// Hue to the right and saturation upwards, at half luminance.
fn draw_spectrum(context: u64, state: &mut State, size: &Rect) {
    let (width, height) = (size.right.max(2), size.bottom.max(2));
    if state.spectrum.is_empty() {
        let hue = |x: i32| x * (FULL - 1) / (width - 1);
        for y in 0..height {
            let saturation = FULL - y * FULL / (height - 1);
            let row = (0..width).map(|x| swapped(color_of([hue(x), saturation, FULL / 2])));
            state.spectrum.extend(row);
        }
    }
    let header = BitmapHeader {
        size: size_of::<BitmapHeader>() as u32,
        width,
        // Negative: the first row is the top one.
        height: -height,
        planes: 1,
        depth: 32,
        rest: [0; 6],
    };
    let (across, down) = (width as u32, height as u32);
    let bits = state.spectrum.as_ptr();
    // SAFETY: there are as many pixels as the header says.
    unsafe {
        SetDIBitsToDevice(context, 0, 0, across, down, 0, 0, 0, down, bits, &header, 0);
    }
    let [hue, saturation, _] = state.tone;
    let x = hue * (width - 1) / (FULL - 1);
    let y = (FULL - saturation) * (height - 1) / FULL;
    for (x, y, width, height) in [
        (x - 8, y, 5, 2),
        (x + 4, y, 5, 2),
        (x, y - 8, 2, 5),
        (x, y + 4, 2, 5),
    ] {
        fill(context, &at(x, y, width, height), 0);
    }
}

fn draw_lights(context: u64, state: &State, back: &Rect) {
    // SAFETY: it is a system brush.
    unsafe {
        const FACE: i32 = 15;
        FillRect(context, back, GetSysColorBrush(FACE));
    }
    let [hue, saturation, light] = state.tone;
    const STEP: i32 = 2;
    let height = back.bottom.max(STEP + 1);
    for y in (0..height).step_by(STEP as usize) {
        let light = FULL - y * FULL / (height - STEP);
        fill(
            context,
            &at(0, y, BAR, STEP),
            color_of([hue, saturation, light.max(0)]),
        );
    }
    // An arrow at the height of its luminance.
    let y = (FULL - light) * (height - 1) / FULL;
    for step in 0..6 {
        fill(context, &at(BAR + 2 + step, y - step, 1, 2 * step + 1), 0);
    }
}

fn paint(window: u64, dialog: u64, id: u64) {
    let mut paint = Paint::default();
    let size = client(window);
    // SAFETY: the pointer is valid, and what is begun is ended.
    unsafe {
        let context = BeginPaint(window, &mut paint);
        if let Some(state) = state::<State>(dialog) {
            let has_focus = GetFocus() == window;
            const FACE: i32 = 15;
            match id {
                id::BASIC => {
                    FillRect(context, &size, GetSysColorBrush(FACE));
                    draw_grid(
                        context,
                        &size,
                        &BASIC.map(swapped),
                        state.marks[0],
                        has_focus,
                    );
                }
                id::CUSTOM => {
                    FillRect(context, &size, GetSysColorBrush(FACE));
                    draw_grid(context, &size, &state.custom, state.marks[1], has_focus);
                }
                id::SPECTRUM => draw_spectrum(context, state, &size),
                id::LIGHTS => draw_lights(context, state, &size),
                _ => {
                    fill(context, &size, DARK);
                    let inner = at(1, 1, size.right - 2, size.bottom - 2);
                    fill(context, &inner, state.color);
                }
            }
        }
        EndPaint(window, &paint);
    }
}

/// Marks a square of a grid and takes its color.
fn mark(dialog: u64, id: u64, cell: i32) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let is_custom = id == id::CUSTOM;
    let count = if is_custom {
        state.custom.len()
    } else {
        BASIC.len()
    } as i32;
    if !(0..count).contains(&cell) {
        return;
    }
    state.marks = if is_custom { [-1, cell] } else { [cell, -1] };
    let color = match is_custom {
        true => {
            state.slot = cell as usize;
            state.custom[cell as usize]
        }
        false => swapped(BASIC[cell as usize]),
    };
    pick(dialog, color);
    redraw(item(dialog, id::BASIC));
    redraw(item(dialog, id::CUSTOM));
}

/// The mouse presses or drags on an area.
fn pointed(dialog: u64, id: u64, size: Rect, x: i32, y: i32) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let across = |at: i32, size: i32, most: i32| {
        let size = size.max(2);
        at.clamp(0, size - 1) * most / (size - 1)
    };
    match id {
        id::BASIC | id::CUSTOM => {
            let count = match id {
                id::BASIC => BASIC.len(),
                _ => state.custom.len(),
            };
            let cell = cell_of(&size, count);
            if (0..COLUMNS * cell.x).contains(&x) && y >= 0 {
                mark(dialog, id, y / cell.y * COLUMNS + x / cell.x);
            }
        }
        id::SPECTRUM => {
            let hue = across(x, size.right, FULL - 1);
            let saturation = FULL - across(y, size.bottom, FULL);
            // With the luminance at one end everything would be white or black.
            let light = match state.tone[2] {
                0 | FULL => FULL / 2,
                light => light,
            };
            pick_tone(dialog, [hue, saturation, light]);
        }
        id::LIGHTS => {
            let [hue, saturation, _] = state.tone;
            pick_tone(
                dialog,
                [hue, saturation, FULL - across(y, size.bottom, FULL)],
            );
        }
        _ => {}
    }
}

unsafe extern "system" fn area(window: u64, message: u32, w: u64, l: u64) -> u64 {
    // SAFETY: it is the data that has arrived.
    unsafe {
        let (dialog, id) = (GetParent(window), GetDlgCtrlID(window) as u64);
        let is_grid = matches!(id, id::BASIC | id::CUSTOM);
        match message {
            wm::PAINT => paint(window, dialog, id),
            wm::GET_DIALOG_CODE if is_grid => return 1,
            wm::SET_FOCUS | wm::KILL_FOCUS => {
                InvalidateRect(window, null(), 0);
            }
            wm::LEFT_DOWN => {
                if is_grid {
                    SetFocus(window);
                }
                SetCapture(window);
                pointed(dialog, id, client(window), low(l), high(l));
            }
            wm::MOUSE_MOVE if GetCapture() == window => {
                pointed(dialog, id, client(window), low(l), high(l));
            }
            wm::LEFT_UP => _ = ReleaseCapture(),
            wm::LEFT_DOUBLE if is_grid => _ = PostMessageW(dialog, wm::COMMAND, OK, 0),
            wm::KEY_DOWN if is_grid => {
                let marks = state::<State>(dialog).map_or([-1; 2], |state| state.marks);
                let at = marks[(id == id::CUSTOM) as usize];
                let step = match w {
                    key::LEFT => -1,
                    key::RIGHT => 1,
                    key::UP => -COLUMNS,
                    key::DOWN => COLUMNS,
                    key::SPACE => 0,
                    _ => return DefWindowProcW(window, message, w, l),
                };
                mark(dialog, id, if at < 0 { 0 } else { at + step });
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    0
}
