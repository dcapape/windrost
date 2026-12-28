//! `ChooseFont`: font, style and size, with a sample.

use crate::dialog::*;
use crate::error::{DIALOG_FAILURE, NO_FONTS, STRUCT_SIZE, fail, set};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;

/// `CHOOSEFONTW`; it is the same with single-byte texts, except for the `LOGFONT` it points to.
#[repr(C)]
pub struct Asked {
    size: u32,
    owner: u64,
    context: u64,
    font: u64,
    points: i32,
    flags: u32,
    color: u32,
    data: u64,
    hook: Option<Procedure>,
    template: u64,
    instance: u64,
    style: u64,
    kind: u16,
    reserved: u16,
    least: i32,
    most: i32,
}

mod flag {
    pub const SHOW_HELP: u32 = 0x4;
    pub const HOOK: u32 = 0x8;
    pub const TEMPLATE: u32 = 0x10;
    pub const TEMPLATE_HANDLE: u32 = 0x20;
    pub const FROM_FONT: u32 = 0x40;
    pub const USE_STYLE: u32 = 0x80;
    pub const EFFECTS: u32 = 0x100;
    pub const APPLY: u32 = 0x200;
    pub const LIMITED: u32 = 0x2000;
    pub const FIXED: u32 = 0x4000;
    pub const MUST_EXIST: u32 = 0x1_0000;
    pub const NO_FACE: u32 = 0x8_0000;
    pub const NO_STYLE: u32 = 0x10_0000;
    pub const NO_SIZE: u32 = 0x20_0000;
}

mod id {
    pub const FACE: u64 = 0x470;
    pub const STYLE: u64 = 0x471;
    pub const SIZE: u64 = 0x472;
    pub const COLOR: u64 = 0x473;
    pub const SCRIPT: u64 = 0x474;
    pub const STRIKE_OUT: u64 = 0x410;
    pub const UNDERLINE: u64 = 0x411;
    pub const SAMPLE: u64 = 0x444;
    pub const APPLY: u64 = 0x402;
}

/// What the program can request from the dialog box (`WM_CHOOSEFONT_*`).
mod asks {
    pub const FONT: u32 = 0x401;
    pub const SET_FONT: u32 = 0x465;
    pub const SET_FLAGS: u32 = 0x466;
}

struct State {
    asked: *mut Asked,
    narrow: bool,
    is_foreign: bool,
    font: LogFont,
    color: u32,
    /// The font of the sample.
    shown: u64,
}

const STYLES: [(&str, i32, bool); 4] = [
    ("Normal", 400, false),
    ("Cursiva", 400, true),
    ("Negrita", 700, false),
    ("Negrita cursiva", 700, true),
];
const SIZES: [i32; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
const COLORS: [(&str, u32); 16] = [
    ("Negro", 0x00_0000),
    ("Granate", 0x00_0080),
    ("Verde", 0x00_8000),
    ("Verde oliva", 0x00_8080),
    ("Azul marino", 0x80_0000),
    ("Púrpura", 0x80_0080),
    ("Aguamarina", 0x80_8000),
    ("Gris", 0x80_8080),
    ("Plata", 0xC0_C0C0),
    ("Rojo", 0x00_00FF),
    ("Lima", 0x00_FF00),
    ("Amarillo", 0x00_FFFF),
    ("Azul", 0xFF_0000),
    ("Fucsia", 0xFF_00FF),
    ("Agua", 0xFF_FF00),
    ("Blanco", 0xFF_FFFF),
];

/// Dots per inch of the screen.
const DENSITY: i32 = 96;

mod combo {
    pub const ADD: u32 = 0x143;
    pub const FIND_EXACT: u32 = 0x158;
    pub const SELECTED: u32 = 0x147;
    pub const SELECT: u32 = 0x14E;
    pub const GET_TEXT: u32 = 0x148;
    pub const TEXT_LENGTH: u32 = 0x149;
    pub const COUNT: u32 = 0x146;
}

unsafe fn read_font(at: u64, narrow: bool) -> LogFont {
    /// What goes before the name, the same in both forms.
    const HEAD: usize = 28;
    let mut font = LogFont::default();
    unsafe {
        let target = (&raw mut font).cast::<u8>();
        target.copy_from_nonoverlapping(at as *const u8, HEAD);
        let name = read(at + HEAD as u64, narrow);
        for (target, unit) in font.face.iter_mut().take(31).zip(name) {
            *target = unit;
        }
    }
    font
}

unsafe fn write_font(at: u64, font: &LogFont, narrow: bool) {
    const HEAD: usize = 28;
    unsafe {
        let source = (&raw const *font).cast::<u8>();
        (at as *mut u8).copy_from_nonoverlapping(source, HEAD);
        give(at + HEAD as u64, 32, until_end(&font.face), narrow);
    }
}

unsafe fn choose(asked: *mut Asked, narrow: bool) -> i32 {
    let Some(given) = (unsafe { asked.as_mut() }) else {
        return fail(STRUCT_SIZE);
    };
    if given.size as usize != size_of::<Asked>() || given.font == 0 {
        return fail(STRUCT_SIZE);
    }
    set(0);
    if families(given.flags & flag::FIXED != 0).is_empty() {
        return fail(NO_FONTS);
    }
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
        narrow,
        font: match given.flags & flag::FROM_FONT {
            0 => LogFont::default(),
            _ => unsafe { read_font(given.font, narrow) },
        },
        color: given.color,
        shown: 0,
    };
    let parameter = &raw mut state as u64;
    let result = source.open(given.owner, PLAIN, procedure, parameter, true);
    if state.shown != 0 {
        unsafe { DeleteObject(state.shown) };
    }
    match result {
        1 => 1,
        -1 => fail(DIALOG_FAILURE),
        _ => 0,
    }
}

pub unsafe extern "system" fn ChooseFontW(asked: *mut Asked) -> i32 {
    unsafe { choose(asked, false) }
}

pub unsafe extern "system" fn ChooseFontA(asked: *mut Asked) -> i32 {
    unsafe { choose(asked, true) }
}

struct Families {
    only_fixed: bool,
    names: Vec<Vec<u16>>,
}

/// The names of the fonts there are, in order.
fn families(only_fixed: bool) -> Vec<Vec<u16>> {
    unsafe extern "system" fn told(font: *const LogFont, _: u64, _: u32, data: u64) -> i32 {
        const FIXED: u8 = 1;
        // SAFETY: it is what it was given below, and the font being enumerated.
        let (families, font) = unsafe { (&mut *(data as *mut Families), &*font) };
        let name = until_end(&font.face).to_vec();
        let is_wanted = !families.only_fixed || font.pitch & 3 == FIXED;
        // Those starting with `@` are for writing from top to bottom.
        if is_wanted && name.first() != Some(&0x40) && !families.names.contains(&name) {
            families.names.push(name);
        }
        1
    }
    const ANY_SCRIPT: u8 = 1;
    let mut found = Families {
        only_fixed,
        names: Vec::new(),
    };
    let wanted = LogFont {
        charset: ANY_SCRIPT,
        ..LogFont::default()
    };
    // SAFETY: what is pointed to lives until it returns.
    unsafe { EnumFontFamiliesExW(0, &wanted, told, &raw mut found as u64, 0) };
    found.names.sort_by_key(|name| lower(name));
    found.names
}

fn add_line(list: u64, text: &[u16]) {
    let text = ended(text);
    send(list, combo::ADD, 0, text.as_ptr() as u64);
}

/// Selects a line of a list, if it is there, and leaves the text written.
fn choose_line(list: u64, text: &[u16]) {
    let ended = ended(text);
    let found = send(list, combo::FIND_EXACT, u64::MAX, ended.as_ptr() as u64) as i32;
    send(list, combo::SELECT, found as i64 as u64, 0);
    if found < 0 {
        set_text(list, text);
    }
}

fn start(dialog: u64, given: u64) {
    keep(dialog, given as *mut State);
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: it is the structure of the program, which waits for it to finish.
    let given = unsafe { &*state.asked };
    if state.is_foreign {
        mark_foreign(dialog);
    }
    set_title(dialog, "Fuente");
    const SIMPLE: u32 = 0x1 | 0x40 | 0x400 | ws::VERTICAL_SCROLL | ws::TAB_STOP;
    const DROP_LIST: u32 = 0x3 | ws::VERTICAL_SCROLL | ws::TAB_STOP;
    let simple = |text: &str, x: i32, width: i32, id: u64| {
        label(dialog, text, at(x, 10, width, 18));
        add(dialog, "ComboBox", "", SIMPLE, at(x, 30, width, 150), id)
    };
    let faces = simple("&Fuente:", 12, 190, id::FACE);
    let styles = simple("&Estilo de fuente:", 214, 140, id::STYLE);
    let sizes = simple("&Tamaño:", 366, 70, id::SIZE);
    for name in families(given.flags & flag::FIXED != 0) {
        add_line(faces, &name);
    }
    for (name, ..) in STYLES {
        add_line(styles, &units(name));
    }
    let limits = given.flags & flag::LIMITED != 0;
    for size in SIZES {
        if !limits || (given.least..=given.most).contains(&size) {
            add_line(sizes, &units(&alloc::format!("{size}")));
        }
    }
    add(
        dialog,
        "Button",
        "Ejemplo",
        7,
        at(214, 190, 222, 84),
        0xFFFF,
    );
    const MIDDLE: u32 = 0x201 | 0x80;
    add(
        dialog,
        "Static",
        "AaBbYyZz",
        MIDDLE,
        at(224, 208, 202, 56),
        id::SAMPLE,
    );
    label(dialog, "Alfa&beto:", at(214, 282, 100, 18));
    let scripts = add(
        dialog,
        "ComboBox",
        "",
        DROP_LIST,
        at(214, 302, 222, 160),
        id::SCRIPT,
    );
    add_line(scripts, &units("Occidental"));
    send(scripts, combo::SELECT, 0, 0);
    if given.flags & flag::EFFECTS != 0 {
        add(
            dialog,
            "Button",
            "Efectos",
            7,
            at(12, 190, 190, 136),
            0xFFFF,
        );
        check_box(dialog, "Tac&hado", at(24, 212, 160, 20), id::STRIKE_OUT);
        check_box(dialog, "S&ubrayado", at(24, 236, 160, 20), id::UNDERLINE);
        label(dialog, "&Color:", at(24, 264, 100, 18));
        let area = at(24, 284, 166, 200);
        let colors = add(dialog, "ComboBox", "", DROP_LIST, area, id::COLOR);
        for (name, _) in COLORS {
            add_line(colors, &units(name));
        }
    }
    button(dialog, "Aceptar", at(448, 30, 88, 26), OK);
    button(dialog, "Cancelar", at(448, 62, 88, 26), CANCEL);
    let mut y = 94;
    for (flag, text, id) in [
        (flag::APPLY, "A&plicar", id::APPLY),
        (flag::SHOW_HELP, "&Ayuda", HELP),
    ] {
        if given.flags & flag != 0 {
            button(dialog, text, at(448, y, 88, 26), id);
            y += 32;
        }
    }
    fit(dialog, 548, 340);
    show_font(dialog);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(faces) };
}

/// Puts the font of the state in the lists.
fn show_font(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: it is the structure of the program, which waits for it to finish.
    let given = unsafe { &*state.asked };
    let font = state.font;
    let has_font = given.flags & flag::FROM_FONT != 0;
    if has_font && given.flags & flag::NO_FACE == 0 {
        choose_line(item(dialog, id::FACE), until_end(&font.face));
    }
    if given.flags & flag::NO_STYLE == 0 {
        let named = match given.flags & flag::USE_STYLE {
            0 => Vec::new(),
            _ => unsafe { read(given.style, state.narrow) },
        };
        let style = STYLES
            .iter()
            .find(|(_, weight, italic)| {
                (font.weight >= 600) == (*weight >= 600) && (font.italic != 0) == *italic
            })
            .map_or("Normal", |(name, ..)| name);
        let named = if named.is_empty() {
            units(style)
        } else {
            named
        };
        choose_line(item(dialog, id::STYLE), &named);
    }
    if has_font && given.flags & flag::NO_SIZE == 0 && font.height != 0 {
        let points = (font.height.abs() * 72 + DENSITY / 2) / DENSITY;
        choose_line(item(dialog, id::SIZE), &units(&alloc::format!("{points}")));
    }
    if given.flags & flag::EFFECTS != 0 {
        check(item(dialog, id::STRIKE_OUT), font.strike_out != 0);
        check(item(dialog, id::UNDERLINE), font.underline != 0);
        let color = COLORS.iter().position(|&(_, color)| color == state.color);
        if let Some(at) = color {
            send(item(dialog, id::COLOR), combo::SELECT, at as u64, 0);
        }
    }
    show_sample(dialog);
}

/// What is in a list: the selected line or what is typed. When selecting, the list notifies before
/// changing what is typed.
fn line(list: u64) -> Vec<u16> {
    let typed = text_of(list);
    let chosen = send(list, combo::SELECTED, 0, 0) as i32;
    if chosen < 0 || chosen >= send(list, combo::COUNT, 0, 0) as i32 {
        return typed;
    }
    let length = send(list, combo::TEXT_LENGTH, chosen as u64, 0) as usize;
    let mut text = alloc::vec![0u16; length + 1];
    send(
        list,
        combo::GET_TEXT,
        chosen as u64,
        text.as_mut_ptr() as u64,
    );
    text.truncate(length);
    text
}

/// Tenths of a point of a typed size, which can have decimals.
fn tenths(text: &[u16]) -> Option<i32> {
    let text = String::from_utf16_lossy(text).replace(',', ".");
    let text = text.trim();
    let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
    let whole: i32 = whole.parse().ok()?;
    let part = part.chars().next().map_or(Some(0), |c| c.to_digit(10))?;
    (0..=3000)
        .contains(&whole)
        .then_some(whole * 10 + part as i32)
}

/// The font the lists ask for. `from_list` takes the selected line instead of what is typed.
fn chosen(dialog: u64, state: &State, from_list: bool) -> (LogFont, Option<i32>) {
    let text = |id: u64| match from_list {
        true => line(item(dialog, id)),
        false => text_of(item(dialog, id)),
    };
    let mut font = state.font;
    let face = text(id::FACE);
    font.face = [0; 32];
    for (target, unit) in font.face.iter_mut().take(31).zip(face) {
        *target = unit;
    }
    let style = lower(&text(id::STYLE));
    let named = STYLES
        .iter()
        .find(|(name, ..)| lower(&units(name)) == style);
    if let Some(&(_, weight, italic)) = named {
        // If it was already of that style, it keeps its exact weight.
        if (font.weight >= 600) != (weight >= 600) || font.weight == 0 {
            font.weight = weight;
        }
        font.italic = if italic { 255 } else { 0 };
    }
    let size = tenths(&text(id::SIZE));
    if let Some(size) = size {
        font.height = -((size * DENSITY + 360) / 720);
        font.width = 0;
    }
    // SAFETY: it is the structure of the program, which waits for it to finish.
    if unsafe { (*state.asked).flags } & flag::EFFECTS != 0 {
        font.strike_out = is_checked(item(dialog, id::STRIKE_OUT)) as u8;
        font.underline = is_checked(item(dialog, id::UNDERLINE)) as u8;
    }
    (font, size)
}

fn show_sample_of(dialog: u64, from_list: bool) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    let (mut font, _) = chosen(dialog, state, from_list);
    if font.height == 0 {
        font.height = -16;
    }
    let sample = item(dialog, id::SAMPLE);
    // SAFETY: the previous one is deleted when it is no longer used.
    unsafe {
        let new = CreateFontIndirectW(&font);
        send(sample, wm::SET_FONT, new, 1);
        let old = core::mem::replace(&mut state.shown, new);
        if old != 0 {
            DeleteObject(old);
        }
    }
    redraw(sample);
}

fn show_sample(dialog: u64) {
    show_sample_of(dialog, false);
}

fn accept(dialog: u64) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: it is the structure of the program, which waits for it to finish.
    let given = unsafe { &mut *state.asked };
    let (font, size) = chosen(dialog, state, false);
    let Some(size) = size.filter(|&size| size > 0) else {
        ask(dialog, "El tamaño tiene que ser un número.", WARNING);
        return;
    };
    let limits = given.least * 10..=given.most * 10;
    if given.flags & flag::LIMITED != 0 && !limits.contains(&size) {
        let (least, most) = (given.least, given.most);
        let text = alloc::format!("El tamaño tiene que estar entre {least} y {most} puntos.");
        ask(dialog, &text, WARNING);
        return;
    }
    if given.flags & flag::MUST_EXIST != 0 {
        let name = lower(until_end(&font.face));
        let all = families(given.flags & flag::FIXED != 0);
        if !all.iter().any(|family| lower(family) == name) {
            ask(dialog, "No hay ninguna fuente con ese nombre.", WARNING);
            return;
        }
    }
    given.points = size;
    if given.flags & flag::EFFECTS != 0 {
        given.color = state.color;
    }
    const SCREEN: u16 = 0x2000;
    given.kind = SCREEN
        | if font.weight >= 600 { 0x100 } else { 0 }
        | if font.italic != 0 { 0x200 } else { 0 }
        | if font.weight < 600 && font.italic == 0 {
            0x400
        } else {
            0
        };
    // SAFETY: they are the places the program has given.
    unsafe {
        write_font(given.font, &font, state.narrow);
        if given.flags & flag::USE_STYLE != 0 {
            const ROOM: usize = 32;
            give(
                given.style,
                ROOM,
                &text_of(item(dialog, id::STYLE)),
                state.narrow,
            );
        }
        EndDialog(dialog, 1);
    }
}

fn command(dialog: u64, id: u64, code: u64) -> u64 {
    const SELECTED: u64 = 1;
    const EDITED: u64 = 5;
    match (id, code) {
        (OK, 0) => accept(dialog),
        // SAFETY: no lleva punteros.
        (CANCEL, 0) => _ = unsafe { EndDialog(dialog, 0) },
        (HELP, 0) => {
            if let Some(state) = state::<State>(dialog) {
                ask_help(unsafe { (*state.asked).owner }, state.asked as u64);
            }
        }
        (id::COLOR, SELECTED) => {
            let at = send(item(dialog, id::COLOR), combo::SELECTED, 0, 0);
            let color = COLORS.get(at as usize).map(|&(_, color)| color);
            if let (Some(state), Some(color)) = (state::<State>(dialog), color) {
                state.color = color;
                redraw(item(dialog, id::SAMPLE));
            }
        }
        (id::FACE | id::STYLE | id::SIZE, SELECTED) => show_sample_of(dialog, true),
        (id::FACE | id::STYLE | id::SIZE, EDITED) => show_sample(dialog),
        (id::STRIKE_OUT | id::UNDERLINE, 0) => show_sample(dialog),
        _ => return 0,
    }
    1
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start(dialog, l);
    }
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    // SAFETY: it is the structure of the program, which waits for it to finish.
    let given = unsafe { &mut *state.asked };
    if let (Some(hook), true) = (given.hook, given.flags & flag::HOOK != 0) {
        let is_first = message == wm::INIT_DIALOG;
        let l = if is_first { state.asked as u64 } else { l };
        // SAFETY: it is the function the program has given.
        let done = unsafe { hook(dialog, message, w, l) };
        if done != 0 && !is_first {
            return done;
        }
    }
    match message {
        wm::COMMAND => command(dialog, w & 0xFFFF, w >> 16 & 0xFFFF),
        wm::CONTROL_COLOR_STATIC if l == item(dialog, id::SAMPLE) => {
            const FACE: i32 = 15;
            const TRANSPARENT: i32 = 1;
            // SAFETY: the context is that of the control.
            unsafe {
                if given.flags & flag::EFFECTS != 0 {
                    SetTextColor(w, state.color);
                }
                SetBkMode(w, TRANSPARENT);
                GetSysColorBrush(FACE)
            }
        }
        asks::FONT => {
            // SAFETY: the program gives where to leave it.
            unsafe { write_font(l, &chosen(dialog, state, false).0, state.narrow) };
            1
        }
        asks::SET_FONT => {
            // SAFETY: it is the font given by the program.
            state.font = unsafe { read_font(l, state.narrow) };
            show_font(dialog);
            1
        }
        asks::SET_FLAGS => {
            given.flags = l as u32;
            1
        }
        wm::DESTROY => {
            forget(dialog);
            0
        }
        _ => 0,
    }
}
