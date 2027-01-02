//! `user32.dll` of windrost: classes, windows, messages, frames and menus. The kernel knows where each
//! window is and keeps the queues; programs are called from here.

#![no_std]
#![allow(non_snake_case)]
// The exported functions follow Microsoft's documentation: the caller is responsible for the
// pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod appearance;
mod automation;
mod class;
mod clipboard;
mod combo;
mod controls;
mod conversation;
mod copy_data;
mod dde;
mod default;
mod desktop;
mod dialog;
mod directory;
mod display;
mod edit;
mod effects;
mod extract;
mod finger;
mod former;
mod frame;
mod glass;
mod graphics;
mod hooks;
mod icon;
mod input;
mod keyboard;
mod leftover;
mod listbox;
mod mdi;
mod menu;
mod menu_info;
mod message;
mod message_box;
mod mouse;
mod narrow;
mod narrow_calls;
mod narrow_text;
mod native;
mod notice;
mod other;
mod owner;
mod paint;
mod png;
mod pointers;
mod print;
mod raw;
mod rect;
mod scroll;
mod shared;
#[allow(dead_code)] // it also has what only `comctl32` uses
mod symbol;
mod system;
mod text;
mod theme;
mod touch;
mod watch;
mod watch_devices;
mod window;

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

/// Function of a window (`WNDPROC`).
type Procedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

/// What `theme` asks for.
use appearance::palette;

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_user32(_module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        controls::register();
    }
    TRUE
}
