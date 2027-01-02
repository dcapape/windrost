//! `comctl32.dll` of windrost: the common controls of version 6. They behave like those of Windows 10,
//! which is what they are compared against with `cargo xtask test compare`, and are drawn flat.
//!
//! Each control is an ordinary window class. It keeps its state in its own memory, pointed to by
//! what the class reserves in the window (see `base.rs`).

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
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
mod resources;
mod sheet;
mod shortcut;
mod slider;
mod status;
mod subclass;
#[allow(dead_code)] // also has what only `user32` uses
#[path = "../../user32/src/symbol.rs"]
mod symbol;
mod tab;
mod task;
mod template;
#[path = "../../user32/src/theme.rs"]
mod theme;
mod tip;
mod toolbar;
mod tree;

use native::*;

use native::palette;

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

/// The classes exist from the start, whether requested or not.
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
        // SAFETY: the name is valid during the call, and the function is from this DLL.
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

/// That of the Windows 10 controls.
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
