//! `user32.dll` de mi-os: clases, ventanas, mensajes, marcos y menús. El núcleo
//! sabe dónde está cada ventana y guarda las colas; aquí se llama a los programas.

#![no_std]
#![allow(non_snake_case)]
// Las funciones exportadas siguen la documentación de Microsoft: quien llama
// responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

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
mod edit;
mod effects;
mod extract;
mod former;
mod frame;
mod graphics;
mod hooks;
mod icon;
mod input;
mod leftover;
mod listbox;
mod mdi;
mod menu;
mod menu_info;
mod message;
mod message_box;
mod narrow;
mod narrow_calls;
mod narrow_text;
mod native;
mod notice;
mod other;
mod owner;
mod paint;
mod png;
mod print;
mod raw;
mod rect;
mod scroll;
#[allow(dead_code)] // tiene también lo que solo usa `comctl32`
mod symbol;
mod system;
mod text;
mod touch;
mod watch;
mod window;

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

/// Función de una ventana (`WNDPROC`).
type Procedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

comun::runtime!();

#[unsafe(no_mangle)]
pub extern "system" fn inicio_user32(_module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        controls::register();
    }
    TRUE
}
