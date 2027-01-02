//! What a window does with the messages that its program does not handle.

use crate::class::style as class_style;
use crate::frame::{self, command};
use crate::message::send;
use crate::native::*;
use crate::window::{self, Position, ShowWindow, swp, with};
use crate::{finger, icon, input, menu, notice, paint, scroll, text};
use core::sync::atomic::Ordering::Relaxed;

const VK_MENU: u64 = 0x12;
const VK_F4: u64 = 0x73;
const VK_F10: u64 = 0x79;
const VK_SPACE: u64 = 0x20;

fn system_command(window: u64, order: u64, at: u64) {
    let side = order & 0xF;
    match order & 0xFFF0 {
        command::CLOSE => {
            send(window, wm::CLOSE, 0, 0);
        }
        command::MINIMIZE => {
            ShowWindow(window, 6);
        }
        command::MAXIMIZE => {
            ShowWindow(window, 3);
        }
        command::RESTORE => {
            ShowWindow(window, 9);
        }
        // Without a side or with one, depending on whether it was requested with the menu or with
        // the mouse.
        command::MOVE => frame::move_size(window, 0, side != 0),
        command::SIZE if side == 0 => frame::move_size(window, 8, false),
        command::SIZE => frame::move_size(window, side, true),
        command::VERTICAL_SCROLL => scroll::track(window, scroll::VERTICAL, low(at), high(at)),
        command::HORIZONTAL_SCROLL => scroll::track(window, scroll::HORIZONTAL, low(at), high(at)),
        command::MOUSE_MENU => menu::track_bar(window, Some((low(at), high(at))), 0),
        command::KEY_MENU => menu::track_bar(window, None, at as u32),
        _ => {}
    }
}

fn set_cursor(window: u64, inner: u64, parameter: u64) -> u64 {
    let zone = low(parameter);
    // The one that contains another may control its pointer.
    if let Some(info) = info(window)
        && info.parent != 0
        && zone == hit::CLIENT
        && send(info.parent, wm::SET_CURSOR, inner, parameter) != 0
    {
        return 1;
    }
    let shape = match zone {
        hit::CLIENT => {
            let cursor = with(window, |window| window.class.cursor.load(Relaxed));
            if let Some(cursor) = cursor
                && cursor != 0
            {
                input::SetCursor(cursor);
            }
            return 0;
        }
        hit::LEFT | hit::RIGHT => cursor::SIZE_WE,
        hit::TOP | hit::BOTTOM => cursor::SIZE_NS,
        hit::TOP_LEFT | hit::BOTTOM_RIGHT => cursor::SIZE_NWSE,
        hit::TOP_RIGHT | hit::BOTTOM_LEFT => cursor::SIZE_NESW,
        _ => cursor::ARROW,
    };
    input::SetCursor(icon::cursor(shape));
    1
}

fn position_changed(window: u64, position: &Position) {
    let flags = position.flags;
    let Some(info) = info(window) else {
        return;
    };
    let state = info.style & (style::MINIMIZED | ws::MAXIMIZED);
    if flags & swp::NO_MOVE == 0 || flags & swp::FRAME_CHANGED != 0 {
        notice::moved(window);
    }
    if flags & swp::NO_SIZE == 0 || flags & (swp::FRAME_CHANGED | swp::STATE_CHANGED) != 0 {
        let kind = match state {
            0 => 0,
            ws::MAXIMIZED => 2,
            _ => 1,
        };
        notice::sized(window, kind);
    }
}

fn erase(window: u64, context: u64) -> u64 {
    let Some(brush) = with(window, |window| window.class.background.load(Relaxed)) else {
        return 0;
    };
    if brush == 0 {
        return 0;
    }
    let mut area = Rect::default();
    unsafe {
        GetClipBox(context, &mut area);
        crate::graphics::FillRect(context, &area, brush);
        MiosBackgroundDrawn(context);
    }
    1
}

fn print(window: u64, context: u64, options: u64) {
    const ERASE: u64 = 8;
    const CLIENT: u64 = 4;
    if options & ERASE != 0 {
        send(window, wm::ERASE_BACKGROUND, context, 0);
    }
    if options & CLIENT != 0 {
        send(window, 0x0318, context, options);
    }
}

fn default(window: u64, message: u32, wparam: u64, lparam: u64, narrow: bool) -> u64 {
    match message {
        wm::NC_CREATE => 1,
        finger::FIRST..=finger::LAST => {
            finger::not_wanted(window, message, wparam);
            0
        }
        finger::TOUCH => {
            finger::touch_not_wanted(lparam);
            0
        }
        wm::NC_CALC_SIZE => {
            // SAFETY: it always begins with the rectangle.
            let area = unsafe { &mut *(lparam as *mut Rect) };
            *area = frame::inside(window, area);
            0
        }
        wm::NC_HIT_TEST => frame::hit_test(window, low(lparam), high(lparam)) as i64 as u64,
        wm::NC_PAINT => {
            frame::draw(window);
            0
        }
        wm::NC_ACTIVATE => {
            with(window, |window| window.active = wparam != 0);
            if lparam as i64 != -1 {
                frame::refresh(window);
            }
            1
        }
        wm::NC_LEFT_DOWN => {
            frame::mouse_down(window, wparam as i32, lparam);
            0
        }
        wm::NC_LEFT_DOUBLE => {
            frame::double_click(window, wparam as i32, lparam);
            0
        }
        wm::NC_RIGHT_UP => {
            if wparam as i32 == hit::CAPTION {
                menu::track_system(window, low(lparam), high(lparam));
            }
            0
        }
        wm::RIGHT_UP => {
            let mut at = Point {
                x: low(lparam),
                y: high(lparam),
            };
            unsafe { window::ClientToScreen(window, &mut at) };
            send(window, wm::CONTEXT_MENU, window, pack(at.x, at.y));
            0
        }
        wm::CONTEXT_MENU | wm::WHEEL | 0x020E => {
            let parent = info(window).map_or(0, |info| info.parent);
            send(parent, message, wparam, lparam)
        }
        wm::SYSTEM_COMMAND => {
            system_command(window, wparam, lparam);
            0
        }
        wm::SYSTEM_KEY_DOWN => {
            let alt = lparam >> 29 & 1 != 0;
            let top = window::root(window);
            match wparam {
                VK_F4 if alt => {
                    let no_close = with(top, |w| w.class.style & class_style::NO_CLOSE != 0);
                    if no_close != Some(true) {
                        crate::message::post(top, wm::SYSTEM_COMMAND, command::CLOSE, 0);
                    }
                }
                VK_F10 => {
                    send(top, wm::SYSTEM_COMMAND, command::KEY_MENU, 0);
                }
                _ => menu::remember_alt(wparam == VK_MENU),
            }
            0
        }
        wm::SYSTEM_KEY_UP | wm::KEY_UP => {
            // Alt alone, with no other key in between, leads to the menu.
            if wparam == VK_MENU && menu::take_alt() {
                let top = window::root(window);
                send(top, wm::SYSTEM_COMMAND, command::KEY_MENU, 0);
            }
            0
        }
        wm::SYSTEM_CHAR => {
            let top = window::root(window);
            menu::remember_alt(false);
            if wparam == VK_SPACE {
                if let Some(info) = info(top) {
                    let (x, y) = (info.frame.left + frame::THICK, info.client.top);
                    menu::track_system(top, x, y);
                }
            } else if wparam >= 0x20 {
                send(top, wm::SYSTEM_COMMAND, command::KEY_MENU, wparam);
            }
            0
        }
        wm::SET_CURSOR => set_cursor(window, wparam, lparam),
        wm::MOUSE_ACTIVATE => {
            // The inner one first asks the one that contains it.
            match info(window) {
                Some(info) if info.parent != 0 => {
                    match send(info.parent, message, wparam, lparam) {
                        0 => 1,
                        answer => answer,
                    }
                }
                _ => 1,
            }
        }
        wm::ACTIVATE => {
            let minimized = wparam >> 16 & 0xFFFF != 0;
            if wparam & 0xFFFF != 0 && !minimized && !notice::has_focus(window) {
                notice::SetFocus(window);
            }
            0
        }
        wm::POS_CHANGING => {
            // SAFETY: it is a `WINDOWPOS`.
            let position = unsafe { &mut *(lparam as *mut Position) };
            let info = info(window);
            let resizable = info.is_some_and(|info| {
                window::is_sizable(info.style) && info.style & style::MINIMIZED == 0
            });
            if resizable && position.flags & swp::NO_SIZE == 0 {
                let limits = window::limits(window);
                let (minimum, maximum) = (limits.minimum, limits.maximum);
                position.width = position.width.min(maximum.x).max(minimum.x);
                position.height = position.height.min(maximum.y).max(minimum.y);
            }
            0
        }
        wm::POS_CHANGED => {
            // SAFETY: it is a `WINDOWPOS`.
            position_changed(window, unsafe { &*(lparam as *const Position) });
            0
        }
        wm::CLOSE => {
            window::DestroyWindow(window);
            0
        }
        wm::ERASE_BACKGROUND | 0x0027 => erase(window, wparam),
        wm::PAINT => {
            paint::default(window);
            0
        }
        0x0317 => {
            print(window, wparam, lparam);
            0
        }
        wm::QUERY_OPEN | wm::QUERY_END_SESSION => 1,
        wm::SET_TEXT => {
            let title = match (lparam, narrow) {
                (0, _) => alloc::vec::Vec::new(),
                (_, true) => {
                    let mut title = unsafe { text::wide(lparam as *const u8) };
                    title.pop();
                    title
                }
                (_, false) => unsafe { text::units(lparam as *const u16) }.to_vec(),
            };
            let done = window::set_title(window, &title);
            frame::refresh(window);
            done as u64
        }
        wm::GET_TEXT => {
            let title = window::kernel_text(window, false).unwrap_or_default();
            let count = match narrow {
                true => unsafe { text::give_narrow(&title, lparam as *mut u8, wparam as i32) },
                false => unsafe { text::give(&title, lparam as *mut u16, wparam as i32) },
            };
            count as u64
        }
        wm::GET_TEXT_LENGTH => {
            let length = window::kernel_text(window, false).map_or(0, |title| title.len());
            if narrow {
                length as u64 * 3
            } else {
                length as u64
            }
        }
        wm::SET_ICON => {
            let kind = (wparam != 0) as usize;
            let set =
                |window: &mut window::Window| core::mem::replace(&mut window.icons[kind], lparam);
            let old = with(window, set).unwrap_or(0);
            frame::refresh(window);
            old
        }
        wm::GET_ICON => {
            let kind = (wparam == 1) as usize;
            with(window, |window| window.icons[kind]).unwrap_or(0)
        }
        wm::CONTROL_COLOR_BUTTON | wm::CONTROL_COLOR_DIALOG | wm::CONTROL_COLOR_STATIC
            if window::is_page(window) =>
        {
            crate::graphics::control_color(wm::CONTROL_COLOR_LIST, wparam)
        }
        wm::CONTROL_COLOR_FIRST..=wm::CONTROL_COLOR_STATIC => {
            crate::graphics::control_color(message, wparam)
        }
        wm::INPUT_LANGUAGE_REQUEST | wm::INPUT_LANGUAGE_CHANGE => {
            crate::keyboard::asked(window, message, wparam, lparam);
            0
        }
        wm::DISPLAY_CHANGE => {
            window::fit(window);
            0
        }
        wm::SHOW_WINDOW if lparam != 0 => {
            ShowWindow(window, if wparam != 0 { 8 } else { 0 });
            0
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    default(window, message, wparam, lparam, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn DefWindowProcA(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    default(window, message, wparam, lparam, true)
}
