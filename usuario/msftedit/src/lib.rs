//! `msftedit.dll` de mi-os: el cuadro de texto con formato, `RICHEDIT50W`. Se porta como el
//! de Windows 10, que es contra lo que se compara con `enriquecido.exe comparar`, y se
//! dibuja plano.
//!
//! El texto y su formato están en `document.rs`, las líneas en `layout.rs`, y el estado de
//! cada ventana en `rich.rs`. No entiende de imágenes, de objetos ni de tablas, y no tiene el
//! modelo de objetos de texto (`ITextDocument`).

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

// Lo común con los controles de `comctl32` y con los objetos de `combase`.
#[allow(dead_code)]
#[path = "../../comctl32/src/base.rs"]
mod base;
#[allow(dead_code, clippy::too_many_arguments)]
#[path = "../../comctl32/src/draw.rs"]
mod draw;
#[allow(dead_code)]
#[path = "../../comctl32/src/native.rs"]
mod native;
#[allow(dead_code)]
#[path = "../../combase/src/object.rs"]
mod object;

mod clipboard;
mod document;
mod format;
mod input;
mod layout;
mod links;
mod messages;
mod ole;
mod pages;
mod print;
mod rich;
mod rtf;
mod stream;
mod system;
mod view;
mod words;

use native::*;

comun::runtime!();
comun::numbers_above!(1000);

type Bool = i32;
const TRUE: Bool = 1;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_msftedit(module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        register(module);
    }
    TRUE
}

/// La clase existe en cuanto se carga la DLL.
fn register(module: u64) {
    const TEXT_CURSOR: u64 = 32513;
    /// La ventana dibuja siempre en el mismo contexto de su madre.
    const PARENT_CONTEXT: u32 = 0x80;
    let name = base::wide("RICHEDIT50W");
    // SAFETY: el nombre es válido durante la llamada, y la función es de esta DLL.
    unsafe {
        RegisterClassW(&Class {
            style: class_style::GLOBAL | class_style::DOUBLE_CLICKS | PARENT_CONTEXT,
            procedure: RichEditWndProc,
            class_extra: 0,
            window_extra: size_of::<u64>() as i32,
            instance: module,
            icon: 0,
            cursor: LoadCursorW(0, TEXT_CURSOR),
            background: 0,
            menu: 0,
            name: name.as_ptr(),
        });
    }
}

pub unsafe extern "system" fn RichEditWndProc(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { base::dispatch::<rich::Rich>(window, message, w, l) }
}

pub unsafe extern "system" fn RichEditANSIWndProc(
    window: u64,
    message: u32,
    w: u64,
    l: u64,
) -> u64 {
    unsafe { base::dispatch::<rich::Rich>(window, message, w, l) }
}

/// `DLLVERSIONINFO`.
#[repr(C)]
pub struct Version {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
}

pub unsafe extern "system" fn DllGetVersion(version: *mut Version) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    const WINDOWS_NT: u32 = 2;
    let version = unsafe { &mut *version };
    if (version.size as usize) < size_of::<Version>() {
        return E_INVALIDARG;
    }
    (version.major, version.minor) = (5, 50);
    (version.build, version.platform) = (19041, WINDOWS_NT);
    0
}

/// El control sin ventana no está hecho.
pub unsafe extern "system" fn CreateTextServices(_: u64, _: u64, target: *mut u64) -> i32 {
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

pub extern "system" fn ShutdownTextServices(_: u64) -> i32 {
    0
}

/// `GUID`, tal como está en memoria.
#[repr(C)]
pub struct Id(u32, u16, u16, [u8; 8]);

const OLE: [u8; 8] = [0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const TEXT: [u8; 8] = [0xA8, 0x9D, 0x00, 0xAA, 0x00, 0x6C, 0xAD, 0xC5];
const HOST: [u8; 8] = [0xA8, 0x9E, 0x00, 0xAA, 0x00, 0x6C, 0xAD, 0xC5];
const HOST_2: [u8; 8] = [0xAB, 0xEB, 0x00, 0xAA, 0x00, 0xB6, 0x5E, 0xA1];

#[unsafe(no_mangle)]
pub static IID_IRichEditOle: Id = Id(0x0002_0D00, 0, 0, OLE);
#[unsafe(no_mangle)]
pub static IID_IRichEditOleCallback: Id = Id(0x0002_0D03, 0, 0, OLE);
#[unsafe(no_mangle)]
pub static IID_ITextServices: Id = Id(0x8D33_F740, 0xCF58, 0x11CE, TEXT);
#[unsafe(no_mangle)]
pub static IID_ITextHost: Id = Id(0xC5BD_D8D0, 0xD26E, 0x11CE, HOST);
#[unsafe(no_mangle)]
pub static IID_ITextHost2: Id = Id(0x13E6_70F5, 0x1A5A, 0x11CF, HOST_2);

// Los números que tienen en Windows.
comun::numbered! {
    CreateTextServices: CreateTextServices = 4;
    RichEditANSIWndProc: RichEditANSIWndProc = 9;
    DllGetVersion: DllGetVersion = 12;
    RichEditWndProc: RichEditWndProc = 13;
    ShutdownTextServices: ShutdownTextServices = 35;
}
