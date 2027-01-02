//! Window messages: what goes in their last number depends on which one it is, and it is often the address
//! of a structure.

use crate::com::{self, Hold};
use crate::convert::{is_address, narrow, widen};
use crate::gateway::{Call, call_32, original, trampoline};
use crate::signatures::{Layout, layout};
use crate::{call, function, low, read, sheets, write};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ffi::CStr;

const LIBRARY: &str = "user32.dll";

const NOTIFY: u32 = 0x4E;
const INIT_DIALOG: u32 = 0x110;
/// `TDM_NAVIGATE_PAGE`.
const NAVIGATE: u32 = 0x465;
const CALCULATE_SIZE: u32 = 0x83;
/// `TVM_GETITEMRECT`: the rectangle comes with the element in its place.
const TREE_RECTANGLE: u32 = 0x1104;
/// `TB_ADDBUTTONS`: as many as the other number says.
const ADD_BUTTONS: [u32; 2] = [0x414, 0x444];
/// Size of `TASKDIALOGCONFIG`.
const TASK_CONFIG: u32 = 96;
/// `TB_BUTTONSTRUCTSIZE`.
const BUTTON_SIZE: u32 = 0x41E;
const BUTTON_32: u64 = 20;
const BUTTON_64: u64 = 32;

/// `TVM_SORTCHILDRENCB` has a structure; these, only the function.
const SORT: [u32; 2] = [0x1030, 0x1051];
/// `EM_SETWORDBREAKPROC`.
const SET_WORD_BREAK: u32 = 0xD0;
/// `EM_GETOLEINTERFACE` and `EM_SETOLECALLBACK`.
const GET_OLE: u32 = 0x43C;
const SET_OLE: u32 = 0x446;
/// `EM_GETTEXTEX`, which has its structure in the other number.
const GET_TEXT: u32 = 0x45E;

/// The controls whose messages or notifications have to be told apart by their class.
const CONTROLS: [&CStr; 12] = [
    c"toolbarwindow32",
    c"tooltips_class32",
    c"rebarwindow32",
    c"comboboxex32",
    c"syslistview32",
    c"systreeview32",
    c"msctls_statusbar32",
    c"syslink",
    c"richedit20w",
    c"richedit20a",
    c"richedit50w",
    c"richedit",
];

/// The windows of classes that programs make out of those: what they are. It is known when their procedure
/// calls that of the original one, which it does with the first message of each window.
static MADE_FROM: Lock<BTreeMap<u64, (String, &'static str)>> = Lock::new(BTreeMap::new());

/// Takes note of which control the procedure of a window calls.
fn learn(window: u64, procedure: u64) {
    /// The procedures of the controls that are loaded.
    static PROCEDURES: Lock<BTreeMap<u64, &'static str>> = Lock::new(BTreeMap::new());
    let name = own_class_of(window);
    if CONTROLS.iter().any(|one| one.to_bytes() == name.as_bytes()) {
        return;
    }
    if MADE_FROM
        .lock()
        .get(&window)
        .is_some_and(|one| one.0 == name)
    {
        return;
    }
    let known = PROCEDURES.lock().get(&procedure).copied();
    let control = known.or_else(|| {
        let get = function(LIBRARY, "GetClassInfoExA");
        let mut found = None;
        for control in CONTROLS {
            // `WNDCLASSEX`, whose second place is the procedure.
            let mut class = [0u64; 10];
            class[0] = size_of_val(&class) as u64;
            let at = class.as_mut_ptr();
            // SAFETY: the structure is valid during the call.
            let own = unsafe {
                call(get, &[0, control.as_ptr() as u64, at as u64]);
                at.add(1).read_volatile()
            };
            if own == procedure {
                found = control.to_str().ok();
            }
        }
        // The rest are not looked for again.
        PROCEDURES.lock().insert(procedure, found.unwrap_or(""));
        found
    });
    if let Some(control) = control.filter(|control| !control.is_empty()) {
        MADE_FROM.lock().insert(window, (name, control));
    }
}

/// The class of a window, in lowercase, or the one of the control that it is made from.
fn class_of(window: u64) -> String {
    let name = own_class_of(window);
    match MADE_FROM.lock().get(&window) {
        Some((own, control)) if *own == name => (*control).into(),
        _ => name,
    }
}

fn own_class_of(window: u64) -> String {
    let mut name = [0u8; 64];
    let get = function(LIBRARY, "GetClassNameA");
    // SAFETY: the name fits in what is said.
    let length = unsafe { call(get, &[window, name.as_mut_ptr() as u64, 64]) } as u32;
    let name = name.iter().take(length as usize);
    name.map(|&byte| byte.to_ascii_lowercase() as char)
        .collect()
}

/// The structure of a message, if it is not the same in both.
fn structure(window: u64, message: u32) -> Option<&'static Layout> {
    let name = match message {
        // `WM_CREATE` and `WM_NCCREATE`.
        0x01 | 0x81 => "CREATESTRUCTW",
        0x2B => "DRAWITEMSTRUCT",
        0x2C => "MEASUREITEMSTRUCT",
        0x2D => "DELETEITEMSTRUCT",
        0x39 => "COMPAREITEMSTRUCT",
        0x46 | 0x47 => "WINDOWPOS",
        0x4A => "COPYDATASTRUCT",
        0x53 => "HELPINFO",
        // `WM_GETDLGCODE` asks about a message.
        0x87 => "MSG",
        0x164 => "COMBOBOXINFO",
        0x213 => "MDINEXTMENU",
        0x220 => "MDICREATESTRUCTW",
        0x400..0x500 => return of_control(&class_of(window), message).and_then(layout),
        0x1000..0x1100 => match message - 0x1000 {
            5 | 6 | 7 | 43 | 45 | 46 | 75 | 76 | 77 | 115 | 116 => "LVITEMW",
            13 | 83 => "LVFINDINFOW",
            18 | 57 => "LVHITTESTINFO",
            25 | 26 | 27 | 95 | 96 | 97 => "LVCOLUMNW",
            145 | 147 | 149 => "LVGROUP",
            164 | 165 => "LVTILEINFO",
            173 => "LVSETINFOTIP",
            _ => return None,
        },
        0x1100..0x1200 => match message - 0x1100 {
            0 | 50 => "TVINSERTSTRUCTW",
            12 | 13 | 62 | 63 => "TVITEMW",
            17 => "TVHITTESTINFO",
            21 => "TVSORTCB",
            _ => return None,
        },
        0x1200..0x1300 => match message - 0x1200 {
            1 | 3 | 4 | 10 | 11 | 12 => "HDITEMW",
            5 => "HDLAYOUT",
            _ => return None,
        },
        0x1300..0x1400 => match message - 0x1300 {
            5 | 6 | 7 | 60 | 61 | 62 => "TCITEMW",
            _ => return None,
        },
        0x1503 => "EDITBALLOONTIP",
        0x1602 | 0x1603 => "BUTTON_IMAGELIST",
        0x1607 | 0x1608 => "BUTTON_SPLITINFO",
        _ => return None,
    };
    layout(name)
}

/// The messages that each control numbers on its own, from `WM_USER`.
fn of_control(class: &str, message: u32) -> Option<&'static str> {
    Some(match (class, message - 0x400) {
        ("toolbarwindow32", 0x15 | 0x17 | 0x43) => "TBBUTTON",
        ("toolbarwindow32", 0x13) => "TBADDBITMAP",
        ("toolbarwindow32", 0x2E) => "TBREPLACEBITMAP",
        ("toolbarwindow32", 0x3F..=0x42) => "TBBUTTONINFOW",
        ("toolbarwindow32", 0x1B | 0x4C) => "TBSAVEPARAMSW",
        ("tooltips_class32", 4 | 5 | 6 | 8 | 9 | 11 | 12 | 14 | 15 | 0x11) => "TTTOOLINFOW",
        ("tooltips_class32", 0x32 | 0x33 | 0x34 | 0x35 | 0x36) => "TTTOOLINFOW",
        ("tooltips_class32", 0x38 | 0x39 | 0x3A | 0x3B) => "TTTOOLINFOW",
        ("tooltips_class32", 7) => "MSG",
        ("tooltips_class32", 10 | 0x37) => "TTHITTESTINFOW",
        ("rebarwindow32", 1 | 10 | 6 | 11 | 0x1C | 0x1D) => "REBARBANDINFOW",
        ("rebarwindow32", 3 | 4) => "REBARINFO",
        ("comboboxex32", 1 | 4 | 5 | 11 | 12 | 13) => "COMBOBOXEXITEMW",
        (_, number) if class.starts_with("richedit") => match number {
            0x38 | 0x7B => "FINDTEXTW",
            0x4F | 0x7C => "FINDTEXTEXW",
            0x39 => "FORMATRANGE",
            0x49 | 0x4A => "EDITSTREAM",
            0x4B => "TEXTRANGEW",
            _ => return None,
        },
        _ => return None,
    })
}

/// That of a notification, by its code and the window that sends it.
fn notification(from: u64, code: i32) -> Option<&'static Layout> {
    let name = match code {
        -12 => match class_of(from).as_str() {
            "syslistview32" => "NMLVCUSTOMDRAW",
            "systreeview32" => "NMTVCUSTOMDRAW",
            "toolbarwindow32" => "NMTBCUSTOMDRAW",
            _ => "NMCUSTOMDRAW",
        },
        -6..=-2 => match class_of(from).as_str() {
            "syslistview32" => "NMITEMACTIVATE",
            "toolbarwindow32" | "msctls_statusbar32" => "NMMOUSE",
            "syslink" => "NMLINK",
            _ => "NMHDR",
        },
        -150 | -151 | -177 | -178 | -105 | -106 | -175 | -176 => "NMLVDISPINFOW",
        -155 => "NMLVKEYDOWN",
        -113 => "NMLVCACHEHINT",
        -114 => "NMITEMACTIVATE",
        -115 => "NMLVODSTATECHANGE",
        -152 | -179 => "NMLVFINDITEMW",
        -157 | -158 => "NMLVGETINFOTIPW",
        -199..=-100 => "NMLISTVIEW",
        -399..=-300 => "NMHEADERW",
        -403 | -404 | -452 | -453 | -410 | -411 | -459 | -460 => "NMTVDISPINFOW",
        -412 => "NMTVKEYDOWN",
        -413 | -414 => "NMTVGETINFOTIPW",
        -499..=-400 => "NMTREEVIEWW",
        -520 | -530 => "NMTTDISPINFOW",
        -550 => "NMTCKEYDOWN",
        -718 | -719 => "NMTBGETINFOTIPW",
        -721 if class_of(from) == "toolbarwindow32" => "NMTBRESTORE",
        -722 if class_of(from) == "toolbarwindow32" => "NMTBSAVE",
        -722 => "NMUPDOWN",
        -720..=-700 => "NMTOOLBARW",
        -749..=-746 => "NMSELCHANGE",
        -759 => "NMDATETIMECHANGE",
        -839 => "NMREBARCHILDSIZE",
        -860 => "NMIPADDRESS",
        0x700 => "MSGFILTER",
        0x701 => "REQRESIZE",
        0x702 => "SELCHANGE",
        0x704 => "ENPROTECTED",
        0x70B => "ENLINK",
        _ => "NMHDR",
    };
    layout(name)
}

/// What was made for a message, until it is answered.
enum Made {
    Nothing,
    Structure(&'static Layout, Vec<u64>),
    /// `NCCALCSIZE_PARAMS`: three rectangles and the address of a `WINDOWPOS`.
    Sizes(Vec<u64>, Vec<u64>),
    Rectangle(Vec<u64>),
}

const RECTANGLES: usize = 48;

unsafe fn copy(from: u64, to: u64, size: usize) {
    unsafe { (to as *mut u8).copy_from_nonoverlapping(from as *const u8, size) };
}

/// Sends a message of the program to 64-bit code.
unsafe fn with_64(
    window: u64,
    message: u32,
    wparam: u32,
    lparam: u32,
    run: impl FnOnce(u64, u64) -> u64,
) -> u64 {
    let (mut first, signed) = (wparam as i32 as u64, lparam as i32 as u64);
    unsafe {
        if message == BUTTON_SIZE && first == BUTTON_32 && class_of(window) == "toolbarwindow32" {
            first = BUTTON_64;
        }
        if !is_address(lparam) {
            return run(first, signed);
        }
        // `LVM_SETIMAGELIST` and those like it, with the object of a list.
        if (0x400..0x2000).contains(&message)
            && let Some(real) = com::behind(lparam)
        {
            return run(first, real);
        }
        if message == SET_WORD_BREAK {
            return run(first, trampoline(lparam, "EDITWORDBREAKPROCW"));
        }
        if matches!(message, GET_OLE | SET_OLE) && class_of(window).starts_with("richedit") {
            let mut lent = Vec::new();
            if message == SET_OLE {
                let name = "IRichEditOleCallback";
                return run(first, com::to_64(lparam, name, Hold::Lent, &mut lent));
            }
            let mut object = 0u64;
            let result = run(first, &raw mut object as u64);
            let object = (&raw const object).read_volatile();
            let own = com::to_32(object, "IRichEditOle", Hold::Given, &mut lent);
            write(lparam, own);
            return result;
        }
        if message == GET_TEXT && is_address(wparam) && class_of(window).starts_with("richedit") {
            // `GETTEXTEX`: the size, two options and the addresses of a character and of an answer.
            let own: [u32; 5] = read(wparam);
            let all = [
                own[0] as u64 | (own[1] as u64) << 32,
                own[2] as u64,
                own[3] as u64,
                own[4] as u64,
            ];
            return run(all.as_ptr() as u64, signed);
        }
        if message == NAVIGATE
            && class_of(window) == "#32770"
            && read::<u32>(lparam) == TASK_CONFIG
            && let Some(own) = sheets::task_config(lparam)
        {
            return run(first, own.at());
        }
        let of_buttons = ADD_BUTTONS.contains(&message) && class_of(window) == "toolbarwindow32";
        if let (true, Some(button)) = (of_buttons, layout("TBBUTTON")) {
            let mut all = alloc::vec![0u64; wparam as usize * 4 + 1];
            let start = all.as_mut_ptr() as u64;
            for index in 0..wparam {
                let to = start + index as u64 * BUTTON_64;
                widen(button, lparam + index * BUTTON_32 as u32, to);
            }
            return run(first, start);
        }
        // Those that have a function instead of a structure: `LVM_SORTITEMS`.
        if SORT.contains(&message) {
            return run(first, trampoline(lparam, "PFNLVCOMPARE"));
        }
        let mut made = Made::Nothing;
        let value = match message {
            CALCULATE_SIZE if wparam != 0 => match layout("WINDOWPOS") {
                Some(position) => {
                    let (mut all, mut inner) = (alloc::vec![0u64; 7], alloc::vec![0u64; 5]);
                    let inner_at = inner.as_mut_ptr() as u64;
                    copy(signed, all.as_mut_ptr() as u64, RECTANGLES);
                    widen(position, read(lparam + RECTANGLES as u32), inner_at);
                    all[6] = inner_at;
                    let at = all.as_ptr() as u64;
                    made = Made::Sizes(all, inner);
                    at
                }
                None => signed,
            },
            TREE_RECTANGLE => {
                let all = alloc::vec![read::<i32>(lparam) as u64, 0];
                let at = all.as_ptr() as u64;
                made = Made::Rectangle(all);
                at
            }
            _ => {
                let found = match message {
                    NOTIFY => {
                        let code = read::<i32>(lparam + 8);
                        notification(read::<i32>(lparam) as u64, code)
                    }
                    _ => structure(window, message),
                };
                match found {
                    Some(layout) => {
                        let mut all = alloc::vec![0u64; layout.size_64.div_ceil(8)];
                        let at = all.as_mut_ptr() as u64;
                        widen(layout, lparam, at);
                        made = Made::Structure(layout, all);
                        at
                    }
                    None => signed,
                }
            }
        };
        let result = run(first, value);
        match made {
            Made::Nothing => {}
            Made::Structure(layout, all) => narrow(layout, all.as_ptr() as u64, lparam),
            Made::Sizes(all, inner) => {
                copy(all.as_ptr() as u64, signed, RECTANGLES);
                if let Some(position) = layout("WINDOWPOS") {
                    let to = read(lparam + RECTANGLES as u32);
                    narrow(position, inner.as_ptr() as u64, to);
                }
            }
            Made::Rectangle(all) => copy(all.as_ptr() as u64, signed, 16),
        }
        result
    }
}

/// Sends a message of Windows to a window procedure, or to that of a dialog, of the program.
pub unsafe fn to_program(
    procedure: u32,
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    let run = |lparam: u32| {
        let arguments = [window as u32, message, wparam as u32, lparam];
        // SAFETY: the program gave the function for this.
        unsafe { call_32(procedure, &arguments) as i32 as u64 }
    };
    unsafe {
        if message == BUTTON_SIZE && wparam == BUTTON_64 && class_of(window) == "toolbarwindow32" {
            let arguments = [window as u32, message, BUTTON_32 as u32, lparam as u32];
            return call_32(procedure, &arguments) as i32 as u64;
        }
        if !is_address(lparam as u32) || lparam >> 31 != 0 {
            return run(lparam as u32);
        }
        if message == INIT_DIALOG
            && let Some(page) = sheets::as_page(procedure, lparam)
        {
            return run(page);
        }
        if SORT.contains(&message) {
            return run(original(lparam, "PFNLVCOMPARE"));
        }
        if message == SET_WORD_BREAK {
            return run(original(lparam, "EDITWORDBREAKPROCW"));
        }
        if matches!(message, GET_OLE | SET_OLE) && class_of(window).starts_with("richedit") {
            let mut lent = Vec::new();
            if message == SET_OLE {
                let name = "IRichEditOleCallback";
                return run(com::to_32(lparam, name, Hold::Lent, &mut lent));
            }
            let mut object = 0u32;
            let result = run(low(&raw mut object as u64));
            let object = (&raw const object).read_volatile();
            let own = com::to_64(object, "IRichEditOle", Hold::Given, &mut lent);
            (lparam as *mut u64).write_unaligned(own);
            return result;
        }
        if message == GET_TEXT
            && is_address(wparam as u32)
            && class_of(window).starts_with("richedit")
        {
            let own: [u64; 4] = *(wparam as *const [u64; 4]);
            let all = [
                own[0] as u32,
                (own[0] >> 32) as u32,
                low(own[1]),
                low(own[2]),
                low(own[3]),
            ];
            let arguments = [
                window as u32,
                message,
                low(all.as_ptr() as u64),
                lparam as u32,
            ];
            return call_32(procedure, &arguments) as i32 as u64;
        }
        let of_buttons = ADD_BUTTONS.contains(&message) && class_of(window) == "toolbarwindow32";
        if let (true, Some(button)) = (of_buttons, layout("TBBUTTON")) {
            let mut all = alloc::vec![0u32; wparam as usize * 5 + 1];
            let start = low(all.as_mut_ptr() as u64);
            for index in 0..wparam {
                let to = start + index as u32 * BUTTON_32 as u32;
                narrow(button, lparam + index * BUTTON_64, to);
            }
            return run(start);
        }
        if message == TREE_RECTANGLE {
            // The element takes the place of the start of the rectangle that is answered.
            let mut all = [0u32; 4];
            all[0] = *(lparam as *const u64) as u32;
            let at = low(all.as_mut_ptr() as u64);
            let result = run(at);
            copy(at as u64, lparam, 16);
            return result;
        }
        if message == CALCULATE_SIZE && wparam != 0 {
            let Some(position) = layout("WINDOWPOS") else {
                return run(lparam as u32);
            };
            let (mut all, mut inner) = ([0u32; 13], [0u32; 7]);
            let (at, inner_at) = (all.as_mut_ptr() as u64, inner.as_mut_ptr() as u64);
            let own = *((lparam + RECTANGLES as u64) as *const u64);
            copy(lparam, at, RECTANGLES);
            narrow(position, own, low(inner_at));
            write(low(at) + RECTANGLES as u32, low(inner_at));
            let result = run(low(at));
            copy(at, lparam, RECTANGLES);
            widen(position, low(inner_at), own);
            return result;
        }
        let found = match message {
            NOTIFY => {
                let code = ((lparam + 16) as *const i32).read_unaligned();
                notification(*(lparam as *const u64), code)
            }
            _ => structure(window, message),
        };
        let Some(layout) = found else {
            return run(lparam as u32);
        };
        let mut all = alloc::vec![0u32; layout.size_32.div_ceil(4)];
        let at = low(all.as_mut_ptr() as u64);
        write(at, layout.size_32 as u32);
        narrow(layout, lparam, at);
        let result = run(at);
        widen(layout, at, lparam);
        result
    }
}

/// The ones that take a window, a message and its two numbers.
pub unsafe fn send(call_: &mut Call) -> u64 {
    let (window, message) = (call_.signed(0), call_.argument(1));
    let run = |w, l| unsafe { call(call_.target, &[window, message as u64, w, l]) };
    unsafe { with_64(window, message, call_.argument(2), call_.argument(3), run) }
}

/// `SendDlgItemMessage(dialog, control, message, ...)`.
pub unsafe fn send_to_item(call_: &mut Call) -> u64 {
    unsafe {
        let get = function(LIBRARY, "GetDlgItem");
        let control = call(get, &[call_.signed(0), call_.signed(1)]);
        let message = call_.argument(2);
        let send = match call_.name.ends_with('A') {
            true => function(LIBRARY, "SendMessageA"),
            false => function(LIBRARY, "SendMessageW"),
        };
        if control == 0 {
            return 0;
        }
        let run = |w, l| call(send, &[control, message as u64, w, l]);
        with_64(control, message, call_.argument(3), call_.argument(4), run)
    }
}

/// `SendMessageTimeout(window, message, wparam, lparam, flags, ms, result)`.
pub unsafe fn send_with_timeout(call_: &mut Call) -> u64 {
    unsafe {
        let (window, message) = (call_.signed(0), call_.argument(1));
        let (flags, ms) = (call_.argument(4) as u64, call_.argument(5) as u64);
        let mut answer = 0u64;
        let at = &raw mut answer as u64;
        let run = |w, l| call(call_.target, &[window, message as u64, w, l, flags, ms, at]);
        let result = with_64(window, message, call_.argument(2), call_.argument(3), run);
        let answer = (&raw const answer).read_volatile() as u32;
        crate::gateway::give(call_.argument(6), answer);
        result
    }
}

/// `DefFrameProc(frame, client, message, ...)`.
pub unsafe fn default_frame(call_: &mut Call) -> u64 {
    unsafe {
        let (window, client, message) = (call_.signed(0), call_.signed(1), call_.argument(2));
        let run = |w, l| call(call_.target, &[window, client, message as u64, w, l]);
        with_64(window, message, call_.argument(3), call_.argument(4), run)
    }
}

/// `CallWindowProc(procedure, window, message, ...)`.
pub unsafe fn call_procedure(call_: &mut Call) -> u64 {
    unsafe {
        let procedure = trampoline(call_.argument(0), "WNDPROC");
        let (window, message) = (call_.signed(1), call_.argument(2));
        learn(window, procedure);
        let run = |w, l| call(call_.target, &[procedure, window, message as u64, w, l]);
        with_64(window, message, call_.argument(3), call_.argument(4), run)
    }
}

/// How each one is called when what it gives is an address.
const LONG: [(&str, &str); 8] = [
    ("GetWindowLongA", "GetWindowLongPtrA"),
    ("GetWindowLongW", "GetWindowLongPtrW"),
    ("SetWindowLongA", "SetWindowLongPtrA"),
    ("SetWindowLongW", "SetWindowLongPtrW"),
    ("GetClassLongA", "GetClassLongPtrA"),
    ("GetClassLongW", "GetClassLongPtrW"),
    ("SetClassLongA", "SetClassLongPtrA"),
    ("SetClassLongW", "SetClassLongPtrW"),
];

/// The function to call, the index in 64 bits and what function it is, if it is one.
fn long(call_: &Call) -> (u64, u64, Option<&'static str>) {
    const WINDOW_PROCEDURE: i32 = -4;
    const CLASS_PROCEDURE: i32 = -24;
    /// What a dialog keeps after its own: in 32 bits, 30 bytes.
    const DIALOG: (u32, u32) = (30, 48);
    let index = call_.argument(1);
    let other = LONG.iter().find(|one| one.0 == call_.name);
    let whole = other.map_or(0, |one| function(LIBRARY, one.1));
    let is_class = call_.name.contains("Class");
    let procedure = match index as i32 {
        WINDOW_PROCEDURE if !is_class => Some("WNDPROC"),
        CLASS_PROCEDURE if is_class => Some("WNDPROC"),
        _ => None,
    };
    if (index as i32) < 0 {
        return (whole, index as i32 as u64, procedure);
    }
    if !is_class && class_of(call_.signed(0)) == "#32770" {
        // `DWL_MSGRESULT`, `DWL_DLGPROC` and `DWL_USER`.
        return match index {
            0 => (whole, 0, None),
            4 => (whole, 8, Some("DLGPROC")),
            8 => (whole, 16, None),
            _ => (call_.target, (index - DIALOG.0 + DIALOG.1) as u64, None),
        };
    }
    (call_.target, index as u64, None)
}

pub unsafe fn get_long(call_: &mut Call) -> u64 {
    let (get, index, procedure) = long(call_);
    let result = unsafe { call(get, &[call_.signed(0), index]) };
    match procedure {
        Some(name) => original(result, name) as u64,
        None => result,
    }
}

pub unsafe fn set_long(call_: &mut Call) -> u64 {
    let (set, index, procedure) = long(call_);
    let new = match procedure {
        Some(name) => trampoline(call_.argument(2), name),
        None => call_.signed(2),
    };
    let result = unsafe { call(set, &[call_.signed(0), index, new]) };
    match procedure {
        Some(name) => original(result, name) as u64,
        None => result,
    }
}

/// `SetWindowsHookEx(kind, function, module, thread)`: what the function receives depends on the kind.
pub unsafe fn set_hook(call_: &mut Call) -> u64 {
    let name = match call_.argument(0) as i32 {
        -1 | 3 | 6 => "HOOKPROC:message",
        4 => "HOOKPROC:call",
        12 => "HOOKPROC:return",
        5 => "HOOKPROC:window",
        7 => "HOOKPROC:mouse",
        _ => "HOOKPROC",
    };
    let hook = trampoline(call_.argument(1), name);
    let (module, thread) = (call_.signed(2), call_.argument(3) as u64);
    unsafe { call(call_.target, &[call_.signed(0), hook, module, thread]) }
}

/// Calls one of them.
pub unsafe fn hook(name: &str, procedure: u32, code: u32, wparam: u64, lparam: u64) -> u64 {
    const CREATES_WINDOW: u32 = 3;
    let run = |lparam: u32| {
        // SAFETY: the program gave the function for this.
        unsafe { call_32(procedure, &[code, wparam as u32, lparam]) as i32 as u64 }
    };
    let found = match name {
        "HOOKPROC:message" => "MSG",
        "HOOKPROC:call" => "CWPSTRUCT",
        "HOOKPROC:return" => "CWPRETSTRUCT",
        "HOOKPROC:mouse" => "MOUSEHOOKSTRUCT",
        "HOOKPROC:window" if code == CREATES_WINDOW => "CREATESTRUCTW",
        _ => return run(lparam as u32),
    };
    let Some(layout) = layout(found) else {
        return run(lparam as u32);
    };
    let mut all = alloc::vec![0u32; layout.size_32.div_ceil(4)];
    let at = low(all.as_mut_ptr() as u64);
    unsafe {
        if found != "CREATESTRUCTW" {
            narrow(layout, lparam, at);
            let result = run(at);
            // `WH_GETMESSAGE` can change it.
            if found == "MSG" {
                widen(layout, at, lparam);
            }
            return result;
        }
        // `CBT_CREATEWND`: the address of the other one, and the window that will be below.
        let [inner, after] = *(lparam as *const [u64; 2]);
        narrow(layout, inner, at);
        let both = [at, after as u32];
        let result = run(low(both.as_ptr() as u64));
        widen(layout, at, inner);
        result
    }
}
