//! Lo que comparten los cuadros: cómo se abren, dónde guardan su estado y sus textos.

use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::null;

pub const OK: u64 = 1;
pub const CANCEL: u64 = 2;
/// El botón de ayuda, el mismo en todos.
pub const HELP: u64 = 0x40E;

/// Sitio y tamaño de un control.
pub const fn at(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

// Textos.

/// Con su nulo.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Sin nulo.
pub fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn ended(text: &[u16]) -> Vec<u16> {
    text.iter().copied().chain([0]).collect()
}

/// Lo que hay hasta el nulo.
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

/// Lee un texto del programa, que puede faltar. El de las funciones acabadas en `A` es UTF-8.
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

/// En cuántas unidades se guarda un texto en la forma del programa, sin nulo.
pub fn length_in(text: &[u16], narrow: bool) -> usize {
    match narrow {
        true => String::from_utf16_lossy(text).len(),
        false => text.len(),
    }
}

/// Escribe unidades en la forma del programa sin añadir nulo. Devuelve dónde acaba.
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

/// Copia un texto con su nulo si cabe en `room` unidades, o lo que quepa de él.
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
    // SAFETY: cabe lo que se dice.
    unsafe {
        let mut text = alloc::vec![0; GetWindowTextLengthW(window) as usize + 1];
        let count = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        text.truncate(count.max(0) as usize);
        text
    }
}

pub fn set_text(window: u64, text: &[u16]) {
    let text = ended(text);
    // SAFETY: el texto acaba en nulo.
    unsafe { SetWindowTextW(window, text.as_ptr()) };
}

// Ventanas.

pub fn send(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: los punteros que lleva son de quien llama, y se atiende antes de volver.
    unsafe { SendMessageW(window, message, wparam, lparam) }
}

pub fn item(dialog: u64, id: u64) -> u64 {
    // SAFETY: solo lee un número.
    unsafe { GetDlgItem(dialog, id as i32) }
}

pub fn client(window: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: el puntero es válido.
    unsafe { GetClientRect(window, &mut area) };
    area
}

pub fn place(window: u64, area: &Rect) {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    const KEEP: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
    // SAFETY: no lleva punteros.
    unsafe { SetWindowPos(window, 0, area.left, area.top, width, height, KEEP) };
}

/// Dónde está un control en el diálogo.
pub fn place_of(dialog: u64, control: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: los punteros son válidos; un `RECT` son dos puntos.
    unsafe {
        GetWindowRect(control, &mut area);
        MapWindowPoints(0, dialog, (&raw mut area).cast(), 2);
    }
    area
}

pub fn redraw(window: u64) {
    // SAFETY: sin rectángulo, es la ventana entera.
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

/// Añade un control al diálogo, con su letra.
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
        // Los controles los pone la plantilla del programa, con los números de siempre.
        const NONE: u64 = 0xFFFF;
        return if id == NONE { 0 } else { item(dialog, id) };
    }
    let (class, text) = (wide(class), wide(text));
    // SAFETY: los textos son válidos durante la llamada.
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

/// Pregunta o avisa. El título es el del diálogo.
pub fn ask(dialog: u64, text: &str, kind: u32) -> i32 {
    let (text, title) = (wide(text), ended(&text_of(dialog)));
    // SAFETY: los textos acaban en nulo.
    unsafe { MessageBoxW(dialog, text.as_ptr(), title.as_ptr(), kind) }
}

pub const WARNING: u32 = 0x30;
pub const YES_NO: u32 = 4;
pub const YES: i32 = 6;

// El estado.

const STATE: &[u16; 7] = &[109, 105, 45, 111, 115, 49, 0];

/// El estado de un diálogo. Igual que en los controles, no se puede conservar al llamar al
/// programa, que puede mandar mensajes al mismo diálogo.
pub fn state<'a, T>(dialog: u64) -> Option<&'a mut T> {
    // SAFETY: lo pone `keep` con el tipo de ese diálogo, que es de un solo hilo.
    unsafe { (GetPropW(dialog, STATE.as_ptr()) as *mut T).as_mut() }
}

pub fn keep<T>(dialog: u64, state: *mut T) {
    // SAFETY: el nombre acaba en nulo.
    unsafe { SetPropW(dialog, STATE.as_ptr(), state as u64) };
}

pub fn forget(dialog: u64) {
    // SAFETY: el nombre acaba en nulo.
    unsafe {
        RemovePropW(dialog, STATE.as_ptr());
        RemovePropW(dialog, FOREIGN.as_ptr());
    }
}

/// Contesta a un mensaje que da algo más que sí o no.
pub fn answer(dialog: u64, value: u64) -> u64 {
    const RESULT: i32 = 0;
    // SAFETY: solo guarda un número.
    unsafe { SetWindowLongPtrW(dialog, RESULT, value as i64) };
    1
}

pub const PLAIN: u32 = ws::POPUP | ws::CAPTION | ws::SYSTEM_MENU | ws::CLIP_CHILDREN;

/// Plantilla de un diálogo sin nada dentro: los controles se ponen al abrirlo, en píxeles.
pub fn template(style: u32, ex_style: u32) -> Vec<u16> {
    const SET_FONT: u32 = 0x40;
    const POINTS: u16 = 9;
    let style = style | SET_FONT;
    let mut data = Vec::new();
    for value in [style, ex_style] {
        data.extend([value as u16, (value >> 16) as u16]);
    }
    // Cuántos controles, sitio, tamaño, menú, clase y título.
    data.extend([0; 8]);
    data.push(POINTS);
    data.extend(wide("Segoe UI"));
    // Los números tienen que empezar en un múltiplo de cuatro, y así empieza el bloque.
    data
}

/// De dónde sale un diálogo.
pub enum Source {
    /// De aquí.
    Own,
    /// De los recursos del programa, por su nombre o su número.
    Named(u64, Vec<u16>, u64),
    /// Una plantilla que ya está en la memoria.
    Loaded(u64),
}

impl Source {
    /// Lo que pide el programa con las dos señales de su estructura.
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
        // Un número, o un texto.
        match template >> 16 {
            0 => Self::Named(instance, Vec::new(), template),
            _ => Self::Named(instance, ended(&unsafe { read(template, narrow) }), 0),
        }
    }

    /// Abre el diálogo: espera a que termine, o solo lo crea.
    pub fn open(&self, owner: u64, style: u32, act: Procedure, given: u64, waits: bool) -> i64 {
        let module = crate::module();
        // SAFETY: las plantillas viven hasta que termina, y las del programa son válidas.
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

/// El diálogo tiene los controles de una plantilla del programa.
pub fn mark_foreign(dialog: u64) {
    // SAFETY: el nombre acaba en nulo.
    unsafe { SetPropW(dialog, FOREIGN.as_ptr(), 1) };
}

pub fn is_foreign(dialog: u64) -> bool {
    // SAFETY: el nombre acaba en nulo.
    unsafe { GetPropW(dialog, FOREIGN.as_ptr()) != 0 }
}

/// El título, si no lo pone el programa.
pub fn set_title(dialog: u64, title: &str) {
    if !is_foreign(dialog) {
        set_text(dialog, &units(title));
    }
}

/// Abre un diálogo y espera a que termine.
pub fn run(owner: u64, style: u32, procedure: Procedure, parameter: u64) -> i64 {
    Source::Own.open(owner, style, procedure, parameter, true)
}

/// Da al diálogo el tamaño que haga falta para su contenido, en medio de su dueño. El de una
/// plantilla del programa se queda como viene.
pub fn fit(dialog: u64, width: i32, height: i32) {
    if is_foreign(dialog) {
        return;
    }
    const OWNER: u32 = 4;
    const STYLE: i32 = -16;
    const EX_STYLE: i32 = -20;
    const NEAREST: u32 = 2;
    let mut frame = at(0, 0, width, height);
    // SAFETY: los punteros son válidos.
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

/// Manda a la ventana dueña el mensaje de que se ha pulsado la ayuda.
pub fn ask_help(owner: u64, asked: u64) {
    let name = wide("commdlg_help");
    // SAFETY: el nombre acaba en nulo.
    let message = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    if owner != 0 {
        send(owner, message, 0, asked);
    }
}
