//! The `msftedit.dll` of windrost: the rich text box, `RICHEDIT50W`. It is ported like the Windows 10
//! one, which is what it is compared against with `enriquecido.exe compare`, and it is drawn flat.
//!
//! The text and its format are in `document.rs`, the lines in `layout.rs`, and the state of each
//! window in `rich.rs`. The text object model (`ITextDocument`) is in `model`. It understands no
//! images, objects or tables.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

// What is shared with the controls of `comctl32` and with the objects of `combase`.
#[allow(dead_code)]
#[path = "../../comctl32/src/base.rs"]
mod base;
#[allow(dead_code, clippy::too_many_arguments)]
#[path = "../../comctl32/src/draw.rs"]
mod draw;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
#[allow(dead_code)]
#[path = "../../comctl32/src/native.rs"]
mod native;
#[allow(dead_code)]
#[path = "../../combase/src/object.rs"]
mod object;
#[allow(dead_code)]
#[path = "../../user32/src/theme.rs"]
mod theme;

mod clipboard;
mod document;
mod drag;
mod drop;
mod format;
mod host;
mod input;
mod layout;
mod links;
mod messages;
mod model;
mod narrow;
mod ole;
mod pages;
mod print;
mod rich;
mod rtf;
mod services;
mod stream;
mod system;
mod view;
mod words;

use native::*;
use services::{CreateTextServices, ShutdownTextServices};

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

/// The classes exist as soon as the DLL is loaded: that of this one and those of `riched20.dll` and
/// `riched32.dll`, whose programs also load it.
fn register(module: u64) {
    const TEXT_CURSOR: u64 = 32513;
    /// The window always draws in the same context of its parent.
    const PARENT_CONTEXT: u32 = 0x80;
    let classes: [(&str, WindowProcedure); 5] = [
        ("RICHEDIT50W", RichEditWndProc),
        ("RichEdit20W", RichEditWndProc),
        ("RichEdit20WPT", RichEditWndProc),
        ("RichEdit20A", RichEditANSIWndProc),
        ("RICHEDIT", RichEditANSIWndProc),
    ];
    for (name, procedure) in classes {
        let name = base::wide(name);
        // SAFETY: the name is valid during the call, and the function is from this DLL.
        unsafe {
            RegisterClassW(&Class {
                style: class_style::GLOBAL | class_style::DOUBLE_CLICKS | PARENT_CONTEXT,
                procedure,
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
}

type WindowProcedure = unsafe extern "system" fn(u64, u32, u64, u64) -> u64;

pub unsafe extern "system" fn RichEditWndProc(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { base::dispatch::<rich::Rich>(window, message, w, l) }
}

pub unsafe extern "system" fn RichEditANSIWndProc(
    window: u64,
    message: u32,
    w: u64,
    l: u64,
) -> u64 {
    unsafe { narrow::message(window, message, w, l) }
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

/// `GUID`, as it is in memory.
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

// The numbers they have in Windows.
comun::numbered! {
    CreateTextServices: CreateTextServices = 4;
    RichEditANSIWndProc: RichEditANSIWndProc = 9;
    DllGetVersion: DllGetVersion = 12;
    RichEditWndProc: RichEditWndProc = 13;
    ShutdownTextServices: ShutdownTextServices = 35;
}
