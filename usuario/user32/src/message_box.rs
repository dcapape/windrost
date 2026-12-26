//! `MessageBox`: un diálogo que se hace a la medida de su texto.

use crate::FALSE;
use crate::controls;
use crate::dialog::{self, CANCEL, OK};
use crate::graphics::{draw_text, fill};
use crate::message::send;
use crate::native::*;
use crate::notice::SetFocus;
use crate::paint::{GetDC, ReleaseDC};
use crate::text::{units, wide};
use crate::window::{
    self, CreateWindowExW, GetDlgItem, GetWindowLongPtrW, SetWindowLongPtrW, ShowWindow,
};
use alloc::vec::Vec;

/// Lo que se dibuja, y dónde.
struct Content<'a> {
    text: &'a [u16],
    symbol: u32,
    /// Zona blanca de arriba.
    width: i32,
    body: i32,
    /// Dónde empieza el texto, a qué ancho se parte y lo que ocupa.
    left: i32,
    limit: i32,
    size: Point,
}

const MARGIN: i32 = 12;
/// Partido en líneas y con los `&` tal cual.
const WRAPPED: u32 = 0x10 | 0x800;

impl Content<'_> {
    fn draw(&self, context: u64) {
        fill(context, &Rect::new(0, 0, self.width, self.body), 0xFF_FFFF);
        let middle = |height: i32| (self.body - height) / 2;
        if self.symbol != 0 {
            let at = Point {
                x: MARGIN,
                y: middle(32),
            };
            draw_symbol(context, at, self.symbol);
        }
        let area = Rect::sized(self.left, middle(self.size.y), self.limit, self.size.y);
        draw_text(context, self.text, &area, WRAPPED);
    }
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, _: u64) -> u64 {
    match message {
        wm::PAINT => {
            // SAFETY: lo pone `MessageBoxW`, que espera a que termine el diálogo.
            let content =
                unsafe { (GetWindowLongPtrW(window, dialog::USER) as *const Content).as_ref() };
            controls::paint(window, 0, |context, _| {
                if let Some(content) = content {
                    content.draw(context);
                }
            });
            1
        }
        wm::COMMAND => {
            let id = wparam & 0xFFFF;
            // Escape solo vale si se puede cancelar, o si no hay otra cosa.
            let offered = GetDlgItem(window, id as i32) != 0;
            let only_ok = GetDlgItem(window, OK as i32) != 0 && children(window).len() == 1;
            if offered || only_ok {
                dialog::EndDialog(window, if offered { id } else { OK } as i64);
            }
            1
        }
        _ => 0,
    }
}

/// Símbolo de un mensaje: un círculo o un triángulo con un signo.
fn draw_symbol(context: u64, at: Point, kind: u32) {
    let (color, sign) = match kind {
        0x10 => (0x23_11E8, 'x'),
        0x20 => (0xD7_7800, '?'),
        0x30 => (0x00_B9FF, '!'),
        _ => (0xD7_7800, 'i'),
    };
    for row in 0..32 {
        let half = match kind {
            0x30 => row / 2,
            // Del círculo, la mitad de la cuerda de esa fila.
            _ => ((16 * 16 * 4 - (2 * row - 31) * (2 * row - 31)).max(0) as u32).isqrt() as i32 / 2,
        };
        fill(
            context,
            &Rect::sized(at.x + 16 - half, at.y + row, 2 * half, 1),
            color,
        );
    }
    unsafe {
        SetTextColor(context, if kind == 0x30 { 0 } else { 0xFF_FFFF });
        let area = Rect::sized(at.x, at.y + if kind == 0x30 { 5 } else { 0 }, 32, 32);
        draw_text(context, &[sign as u16], &area, 0x25);
        SetTextColor(context, 0);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxW(
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
) -> i32 {
    const BUTTON_WIDTH: i32 = 88;
    const BUTTON_HEIGHT: i32 = 26;
    const FOOTER: i32 = BUTTON_HEIGHT + 2 * MARGIN;
    let buttons: &[(u64, &str)] = match kind & 0xF {
        1 => &[(OK, "Aceptar"), (CANCEL, "Cancelar")],
        2 => &[(3, "&Anular"), (4, "&Reintentar"), (5, "&Omitir")],
        3 => &[(6, "&Sí"), (7, "&No"), (CANCEL, "Cancelar")],
        4 => &[(6, "&Sí"), (7, "&No")],
        5 => &[(4, "&Reintentar"), (CANCEL, "Cancelar")],
        6 => &[
            (CANCEL, "Cancelar"),
            (10, "&Reintentar"),
            (11, "Con&tinuar"),
        ],
        _ => &[(OK, "Aceptar")],
    };
    let text = unsafe { units(text) };
    let title: Vec<u16> = match unsafe { units(title) } {
        [] if title.is_null() => "Error".encode_utf16().chain([0]).collect(),
        title => title.iter().copied().chain([0]).collect(),
    };
    let symbol = kind & 0xF0;
    let screen = window::screen();
    // El texto manda en el tamaño.
    let limit = (screen.right * 5 / 8).max(320);
    let context = GetDC(0);
    let size = unsafe {
        let old = SelectObject(context, GetStockObject(DEFAULT_GUI_FONT));
        let size = draw_text(context, text, &Rect::new(0, 0, limit, 0), WRAPPED | 0x400);
        SelectObject(context, old);
        size
    };
    ReleaseDC(0, context);
    let left = MARGIN + if symbol != 0 { 32 + MARGIN } else { 0 };
    let footer = buttons.len() as i32 * (BUTTON_WIDTH + 8) - 8 + 2 * MARGIN;
    let width = (left + size.x + 2 * MARGIN).max(footer).max(160);
    let body = size.y.max(if symbol != 0 { 32 } else { 0 }) + 4 * MARGIN;
    let content = Content {
        text,
        symbol,
        width,
        body,
        left,
        limit,
        size,
    };
    let style = ws::POPUP | ws::CAPTION | ws::SYSTEM_MENU | dialog::NO_IDLE;
    let mut frame = Rect::new(0, 0, width, body + FOOTER);
    unsafe { crate::frame::AdjustWindowRectEx(&mut frame, style, FALSE, ws::EX_DIALOG_FRAME) };
    let (outer_width, outer_height) = (frame.width(), frame.height());
    let owner = if owner == window::DESKTOP { 0 } else { owner };
    let class: Vec<u16> = "#32770\0".encode_utf16().collect();
    let button_class: Vec<u16> = "Button\0".encode_utf16().collect();
    let dialog = unsafe {
        CreateWindowExW(
            ws::EX_DIALOG_FRAME,
            class.as_ptr() as u64,
            title.as_ptr(),
            style,
            (screen.right - outer_width) / 2,
            (screen.bottom - outer_height) / 2,
            outer_width,
            outer_height,
            owner,
            0,
            0,
            0,
        )
    };
    if dialog == 0 {
        return 0;
    }
    SetWindowLongPtrW(dialog, dialog::USER, &raw const content as i64);
    let default = (kind >> 8 & 0xF) as usize;
    let mut focused = 0;
    for (at, (id, label)) in buttons.iter().enumerate() {
        let label: Vec<u16> = label.encode_utf16().chain([0]).collect();
        let from_right = (buttons.len() - at) as i32 * (BUTTON_WIDTH + 8) - 8;
        let button = unsafe {
            CreateWindowExW(
                0,
                button_class.as_ptr() as u64,
                label.as_ptr(),
                style::CHILD | style::VISIBLE | ws::TAB_STOP | (at == default) as u32,
                width - MARGIN - from_right,
                body + MARGIN,
                BUTTON_WIDTH,
                BUTTON_HEIGHT,
                dialog,
                *id,
                0,
                0,
            )
        };
        if at == default || focused == 0 {
            focused = button;
        }
    }
    let first = buttons.get(default).unwrap_or(&buttons[0]).0;
    send(dialog, dialog::SET_DEFAULT, first, 0);
    dialog::set_procedure(dialog, procedure);
    dialog::block(dialog, owner);
    ShowWindow(dialog, 5);
    SetFocus(focused);
    dialog::run(dialog).unwrap_or(CANCEL as i64) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxA(
    owner: u64,
    text: *const u8,
    title: *const u8,
    kind: u32,
) -> i32 {
    let (text, wide_title) = unsafe { (wide(text), wide(title)) };
    let title = match title.is_null() {
        true => core::ptr::null(),
        false => wide_title.as_ptr(),
    };
    let text = if text.is_empty() {
        core::ptr::null()
    } else {
        text.as_ptr()
    };
    unsafe { MessageBoxW(owner, text, title, kind) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MessageBoxExW(
    owner: u64,
    text: *const u16,
    title: *const u16,
    kind: u32,
    _: u16,
) -> i32 {
    unsafe { MessageBoxW(owner, text, title, kind) }
}
