//! Hot keys (`msctls_hotkey32`): a box that shows the combination being pressed, such as "Ctrl +
//! Alt + K".

use crate::base::{
    Control, dispatch, has_focus, id_of, is_enabled, is_pressed, parent_of, redraw, send, shared,
    state,
};
use crate::draw::{fill, format, frame, paint, text, theme};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;

mod hkm {
    pub const SET: u32 = 0x401;
    pub const GET: u32 = 0x402;
    pub const SET_RULES: u32 = 0x403;
}

/// Those that accompany the key.
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
/// It is one of those in the arrow block, and not one of the numeric keypad.
const EXTENDED: u8 = 8;

const VK_ALT: i32 = 0x12;

struct Shortcut {
    key: u8,
    with: u8,
    /// The combinations that are not valid, one per bit, and what is added to those that are not.
    invalid: u32,
    instead: u8,
    font: u64,
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Shortcut>(window, message, w, l) }
}

/// Those that are pressed now.
fn held() -> u8 {
    [(key::SHIFT, SHIFT), (key::CONTROL, CONTROL), (VK_ALT, ALT)]
        .into_iter()
        .filter(|(key, _)| is_pressed(*key))
        .fold(0, |all, (_, flag)| all | flag)
}

/// The `HKM_SETRULES` bit of a combination.
fn rule(with: u8) -> u32 {
    match with & (SHIFT | CONTROL | ALT) {
        0 => 0x1,
        SHIFT => 0x2,
        CONTROL => 0x4,
        ALT => 0x8,
        3 => 0x10,
        5 => 0x20,
        6 => 0x40,
        _ => 0x80,
    }
}

fn name_of(key: u8, with: u8) -> String {
    const TO_SCAN: u32 = 0;
    let mut name = [0u16; 40];
    // SAFETY: what is stated fits.
    let count = unsafe {
        let scan = MapVirtualKeyW(key.into(), TO_SCAN) & 0xFF;
        let extended = (with & EXTENDED != 0) as u32;
        GetKeyNameTextW((scan << 16 | extended << 24) as i32, name.as_mut_ptr(), 40)
    };
    String::from_utf16_lossy(&name[..count.max(0) as usize])
}

fn label(shortcut: &Shortcut) -> Vec<u16> {
    let Shortcut { key, with, .. } = *shortcut;
    if key == 0 && with == 0 {
        return "Ninguno".encode_utf16().collect();
    }
    let mut label = String::new();
    for (flag, name) in [(CONTROL, "Ctrl"), (SHIFT, "Mayús"), (ALT, "Alt")] {
        if with & flag != 0 {
            label += name;
            label += " + ";
        }
    }
    if key != 0 {
        label += &name_of(key, with);
    }
    label.encode_utf16().collect()
}

fn change(window: u64, key: u8, with: u8) {
    const CHANGED: u64 = 0x300;
    let Some(shortcut) = state::<Shortcut>(window) else {
        return;
    };
    if (shortcut.key, shortcut.with) == (key, with) {
        return;
    }
    (shortcut.key, shortcut.with) = (key, with);
    redraw(window);
    let id = id_of(window) as u16 as u64;
    send(parent_of(window), wm::COMMAND, CHANGED << 16 | id, window);
}

impl Control for Shortcut {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            key: 0,
            with: 0,
            invalid: 0,
            instead: 0,
            font: 0,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        const SYSTEM_KEY_DOWN: u32 = 0x104;
        const SYSTEM_KEY_UP: u32 = 0x105;
        const SYSTEM_CHAR: u32 = 0x106;
        /// Shift, control and Alt.
        const HELD_KEYS: core::ops::RangeInclusive<u64> = 0x10..=0x12;
        let Some(shortcut) = state::<Self>(window) else {
            return 0;
        };
        match message {
            hkm::SET => {
                let [key, with] = (w as u16).to_le_bytes();
                (shortcut.key, shortcut.with) = (key, if key == 0 { 0 } else { with });
                redraw(window);
                0
            }
            hkm::GET => match shortcut.key {
                0 => 0,
                key => u16::from_le_bytes([key, shortcut.with]) as u64,
            },
            hkm::SET_RULES => {
                (shortcut.invalid, shortcut.instead) = (w as u32, l as u8);
                0
            }
            wm::KEY_DOWN | SYSTEM_KEY_DOWN => {
                const DELETE: u64 = 0x2E;
                let mut with = held();
                match w {
                    _ if HELD_KEYS.contains(&w) => {
                        change(window, 0, with);
                        return 0;
                    }
                    key::BACK | DELETE | key::ESCAPE if with == 0 => {
                        change(window, 0, 0);
                        return 0;
                    }
                    // Those that move through dialogs cannot be chosen.
                    key::TAB | key::RETURN | key::SPACE | key::ESCAPE | key::BACK | DELETE => {
                        // SAFETY: it is the data that has arrived.
                        return unsafe { DefWindowProcW(window, message, w, l) };
                    }
                    _ => {}
                }
                if shortcut.invalid & rule(with) != 0 {
                    with = shortcut.instead & (SHIFT | CONTROL | ALT);
                }
                if l >> 24 & 1 != 0 {
                    with |= EXTENDED;
                }
                change(window, w as u8, with);
                0
            }
            wm::KEY_UP | SYSTEM_KEY_UP => {
                // If no other is pressed, nothing remains.
                if shortcut.key == 0 {
                    change(window, 0, held());
                }
                0
            }
            wm::CHAR | SYSTEM_CHAR => 0,
            wm::LEFT_DOWN => {
                // SAFETY: no lleva punteros.
                unsafe { SetFocus(window) };
                0
            }
            wm::SET_FOCUS | wm::KILL_FOCUS | wm::ENABLE => {
                if message == wm::KILL_FOCUS && shortcut.key == 0 {
                    change(window, 0, 0);
                }
                redraw(window);
                0
            }
            wm::SET_FONT => {
                shortcut.font = w;
                redraw(window);
                0
            }
            wm::GET_FONT => shortcut.font,
            // The arrows and the letters.
            wm::GET_DIALOG_CODE => 0x81,
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let (label, font) = (label(shortcut), shortcut.font);
                paint(window, w, font, |context, area, _| {
                    let (back, border, color) = match is_enabled(window) {
                        true if has_focus(window) => {
                            (theme::window(), theme::accent(), theme::text())
                        }
                        true => (theme::window(), theme::tip_border(), theme::text()),
                        false => (theme::face(), theme::edge(), theme::text_disabled()),
                    };
                    fill(context, area, back);
                    frame(context, area, border);
                    let inside = Rect::new(4, 1, area.right - 4, area.bottom - 1);
                    text(context, &label, &inside, format::LINE, color);
                });
                0
            }
            _ => shared(window, message, w, l),
        }
    }
}
