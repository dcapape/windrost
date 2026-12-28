//! `comctl32.dll` de mi-os: los controles comunes de la versión 6. Se portan como los de
//! Windows 10, que es contra lo que se comparan con `cargo xtask test comparar`, y se
//! dibujan planos.
//!
//! Cada control es una clase de ventana corriente. Guarda su estado en memoria propia, a la
//! que apunta lo que la clase reserva en la ventana (ver `base.rs`).

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod address;
mod animate;
mod arrows;
mod base;
mod calendar;
mod combo_ex;
mod dates;
mod drag;
mod draw;
mod flat;
mod header;
mod image_list;
mod images;
mod label;
mod leftover;
mod link;
mod list;
mod native;
#[allow(dead_code)]
#[path = "../../combase/src/object.rs"]
mod object;
mod pager;
mod picker;
mod pointers;
mod progress;
mod rebar;
mod sheet;
mod shortcut;
mod slider;
mod status;
mod subclass;
#[allow(dead_code)] // tiene también lo que solo usa `user32`
#[path = "../../user32/src/symbol.rs"]
mod symbol;
mod tab;
mod task;
mod template;
mod tip;
mod toolbar;
mod tree;

use native::*;

comun::runtime!();
comun::numbers_above!(1000);

type Bool = i32;
const TRUE: Bool = 1;
const FALSE: Bool = 0;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_comctl32(module: u64, reason: u32, _reserved: u64) -> Bool {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        register(module);
    }
    TRUE
}

/// Las clases existen desde el principio, se pidan o no.
fn register(module: u64) {
    const ARROW: u64 = 32512;
    const DOUBLE: u32 = class_style::DOUBLE_CLICKS;
    const REDRAW: u32 = class_style::HORIZONTAL_REDRAW | class_style::VERTICAL_REDRAW;
    for (name, procedure, style) in [
        ("SysListView32", list::procedure as Procedure, DOUBLE),
        ("SysHeader32", header::procedure, DOUBLE),
        ("SysTreeView32", tree::procedure, DOUBLE),
        ("SysTabControl32", tab::procedure, DOUBLE | REDRAW),
        ("ToolbarWindow32", toolbar::procedure, DOUBLE),
        ("ReBarWindow32", rebar::procedure, DOUBLE),
        ("msctls_statusbar32", status::procedure, DOUBLE | REDRAW),
        ("msctls_progress32", progress::procedure, REDRAW),
        ("msctls_updown32", arrows::procedure, REDRAW),
        ("msctls_trackbar32", slider::procedure, REDRAW),
        ("tooltips_class32", tip::procedure, REDRAW),
        ("SysLink", link::procedure, REDRAW),
        ("SysIPAddress32", address::procedure, REDRAW),
        ("msctls_hotkey32", shortcut::procedure, REDRAW),
        ("SysPager", pager::procedure, REDRAW),
        ("SysMonthCal32", calendar::procedure, DOUBLE | REDRAW),
        ("SysDateTimePick32", picker::procedure, REDRAW),
        ("ComboBoxEx32", combo_ex::procedure, 0),
        ("SysAnimate32", animate::procedure, REDRAW),
    ] {
        let name = base::wide(name);
        // SAFETY: el nombre es válido durante la llamada, y la función es de esta DLL.
        unsafe {
            RegisterClassW(&Class {
                style: style | class_style::GLOBAL,
                procedure,
                class_extra: 0,
                window_extra: size_of::<u64>() as i32,
                instance: module,
                icon: 0,
                cursor: LoadCursorW(0, ARROW),
                background: 0,
                menu: 0,
                name: name.as_ptr(),
            });
        }
    }
}

pub extern "system" fn InitCommonControls() {}

comun::numbered! {
    InitCommonControls: InitCommonControls = 17;
}

/// `INITCOMMONCONTROLSEX`.
#[repr(C)]
pub struct Asked {
    size: u32,
    classes: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitCommonControlsEx(asked: *const Asked) -> Bool {
    const KNOWN: u32 = 0xFFFF;
    let asked = unsafe { &*asked };
    (asked.size == size_of::<Asked>() as u32 && asked.classes & !KNOWN == 0) as Bool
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

/// La de los controles de Windows 10.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetVersion(version: *mut Version) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    const WINDOWS_NT: u32 = 2;
    let version = unsafe { &mut *version };
    if (version.size as usize) < size_of::<Version>() {
        return E_INVALIDARG;
    }
    (version.major, version.minor) = (6, 10);
    (version.build, version.platform) = (19041, WINDOWS_NT);
    0
}
