//! The notification area. Only for windrost: it puts icons in the taskbar of whoever runs it.
//!
//! It puts six, says where each one is and what reaches it. A click on the first one shows a
//! notice, one on the second changes its colour and its tip, and one on the last one ends it,
//! without taking the icons away. With `alone`, there is no taskbar and everything has to fail.

use std::env;
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering};

const ICONS: u32 = 6;
const NOTIFIED: u32 = 0x8001;
const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SET_VERSION: u32 = 4;
/// What the structure carries: message, icon, tip and notice.
const MESSAGE: u32 = 1;
const ICON: u32 = 2;
const TIP: u32 = 4;
const NOTICE: u32 = 0x10;
const SHOW_TIP: u32 = 0x80;

type Procedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

/// `NOTIFYICONDATAW`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Data {
    size: u32,
    window: u64,
    id: u32,
    flags: u32,
    message: u32,
    icon: u64,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    text: [u16; 256],
    version: u32,
    title: [u16; 64],
    notice_flags: u32,
    guid: [u32; 4],
    notice_icon: u64,
}

/// `NOTIFYICONIDENTIFIER`.
#[repr(C)]
struct Identifier {
    size: u32,
    window: u64,
    id: u32,
    guid: [u32; 4],
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: Procedure,
    class_extra: i32,
    window_extra: i32,
    instance: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: *const u16,
    name: *const u16,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
struct Message {
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    time: u32,
    point: [i32; 2],
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *const Data) -> i32;
    fn Shell_NotifyIconGetRect(icon: *const Identifier, target: *mut [i32; 4]) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateIcon(
        instance: u64,
        width: i32,
        height: i32,
        planes: u8,
        depth: u8,
        mask: *const u8,
        color: *const u8,
    ) -> u64;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        parameter: u64,
    ) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn DestroyIcon(icon: u64) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn GetMessageW(message: *mut Message, window: u64, first: u32, last: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn SetTimer(window: u64, id: u64, ms: u32, procedure: u64) -> u64;
    fn KillTimer(window: u64, id: u64) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn put<const N: usize>(text: &str) -> [u16; N] {
    let mut target = [0; N];
    for (place, unit) in target.iter_mut().zip(text.encode_utf16()) {
        *place = unit;
    }
    target
}

/// An icon of a single colour.
fn icon(color: u32) -> u64 {
    let pixels = [0xFF00_0000 | color; 32 * 32];
    let mask = [0u8; 32 * 4];
    // SAFETY: the pixels and the mask are of 32 by 32.
    unsafe { CreateIcon(0, 32, 32, 1, 32, mask.as_ptr(), pixels.as_ptr().cast()) }
}

fn data(window: u64, id: u32, flags: u32) -> Data {
    Data {
        size: size_of::<Data>() as u32,
        window,
        id,
        flags,
        message: NOTIFIED,
        icon: 0,
        tip: [0; 128],
        state: 0,
        state_mask: 0,
        text: [0; 256],
        version: 0,
        title: [0; 64],
        notice_flags: 0,
        guid: [0; 4],
        notice_icon: 0,
    }
}

fn send(what: &str, message: u32, data: &Data) {
    // SAFETY: the structure is whole.
    let done = unsafe { Shell_NotifyIconW(message, data) };
    println!("{what} {}: {done}", data.id);
}

fn place(window: u64, id: u32) -> (i32, [i32; 4]) {
    let icon = Identifier {
        size: size_of::<Identifier>() as u32,
        window,
        id,
        guid: [0; 4],
    };
    let mut target = [0; 4];
    // SAFETY: both are valid.
    let status = unsafe { Shell_NotifyIconGetRect(&icon, &mut target) };
    (status, target)
}

fn add_all(window: u64) {
    const COLORS: [u32; ICONS as usize] =
        [0xE81123, 0x107C10, 0x0078D7, 0xFFB900, 0x881798, 0x00B7C3];
    for (id, color) in (1..).zip(COLORS) {
        let icon = icon(color);
        let mut data = data(window, id, MESSAGE | ICON | TIP | SHOW_TIP);
        data.icon = icon;
        data.tip = put(&format!("Icono número {id}"));
        send("poner", ADD, &data);
        // The taskbar has its own.
        unsafe { DestroyIcon(icon) };
        // The first one still uses the old messages.
        if id > 1 {
            data.version = 4;
            send("versión", SET_VERSION, &data);
        }
    }
    // SAFETY: it has no requirements.
    unsafe { SetTimer(window, 1, 2000, 0) };
}

fn clicked(window: u64, id: u32) {
    match id {
        1 => {
            let mut data = data(window, id, NOTICE);
            data.title = put("Copia terminada");
            data.text =
                put("Se han copiado 12 archivos en la carpeta Documentos. Pulsa para verlos.");
            data.notice_flags = 1;
            send("avisar", MODIFY, &data);
        }
        2 => {
            let mut data = data(window, id, ICON | TIP | SHOW_TIP);
            data.icon = icon(0x000000);
            data.tip = put("Ahora es negro");
            send("cambiar", MODIFY, &data);
        }
        3 => {
            let data = data(window, id, 0);
            send("quitar", DELETE, &data);
            send("quitar otra vez", DELETE, &data);
        }
        // SAFETY: it has no requirements.
        ICONS => unsafe { PostQuitMessage(0) },
        _ => (),
    }
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const TIMER: u32 = 0x113;
    const MOUSE_MOVE: u32 = 0x200;
    const LEFT_UP: u32 = 0x202;
    static CREATED: AtomicU32 = AtomicU32::new(0);
    if CREATED.load(Ordering::Relaxed) == 0 {
        let name = wide("TaskbarCreated");
        CREATED.store(
            unsafe { RegisterWindowMessageW(name.as_ptr()) },
            Ordering::Relaxed,
        );
    }
    match message {
        NOTIFIED => {
            let (id, event) = match wparam {
                1 => (1, lparam as u32),
                _ => (lparam as u32 >> 16, lparam as u32 & 0xFFFF),
            };
            if event != MOUSE_MOVE {
                println!("icono {id}: {event:#x}");
            }
            if event == LEFT_UP {
                clicked(window, id);
            }
            0
        }
        TIMER => {
            unsafe { KillTimer(window, 1) };
            for id in 1..=ICONS {
                let (status, [left, top, right, bottom]) = place(window, id);
                let (x, y) = ((left + right) / 2, (top + bottom) / 2);
                println!("sitio {id}: {status:#x}, centro {x},{y}");
            }
            println!("sitio de otro: {:#x}", place(window, 99).0);
            println!("iconos puestos");
            0
        }
        _ if message == CREATED.load(Ordering::Relaxed) => {
            println!("barra nueva");
            add_all(window);
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn main() {
    let name = wide("notification-area");
    let class = Class {
        style: 0,
        procedure,
        class_extra: 0,
        window_extra: 0,
        instance: 0,
        icon: 0,
        cursor: 0,
        background: 0,
        menu: null(),
        name: name.as_ptr(),
    };
    // SAFETY: the texts end in a null, and the class lives during the call.
    let window = unsafe {
        RegisterClassW(&class);
        CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 0, 0, 0, 0, 0, 0)
    };
    if env::args().nth(1).as_deref() == Some("alone") {
        send("poner", ADD, &data(window, 1, MESSAGE));
        println!("sitio: {:#x}", place(window, 1).0);
        return;
    }
    send("quitar sin poner", DELETE, &data(window, 1, 0));
    add_all(window);
    let mut message = Message::default();
    // SAFETY: the structure is valid.
    unsafe {
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    println!("fin");
}
