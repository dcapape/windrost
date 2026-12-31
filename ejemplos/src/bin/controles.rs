//! Controls and dialogs. With `compare`, it writes how they answer and what notifications they
//! send, to compare them with Windows without anything being seen on screen. With nothing, it opens
//! a dialog with all the controls and accounts for what the user does with it.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null;

type Handle = u64;
type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: Option<Procedure>,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

/// `SCROLLINFO`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct ScrollInfo {
    size: u32,
    mask: u32,
    minimum: i32,
    maximum: i32,
    page: u32,
    position: i32,
    tracked: i32,
}

/// `SCROLLBARINFO`.
#[repr(C)]
#[derive(Default)]
struct ScrollBarInfo {
    size: u32,
    area: Rect,
    line_button: i32,
    thumb_top: i32,
    thumb_bottom: i32,
    reserved: i32,
    states: [u32; 6],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Message {
    window: Handle,
    message: u32,
    wparam: u64,
    lparam: u64,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn PostQuitMessage(code: i32);
    fn ShowWindow(window: Handle, how: i32) -> i32;
    fn UpdateWindow(window: Handle) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn UnregisterClassW(name: *const u16, instance: Handle) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
    fn DefWindowProcW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    fn GetWindowLongPtrW(window: Handle, at: i32) -> i64;
    fn IsWindowEnabled(window: Handle) -> i32;
    fn SetScrollInfo(window: Handle, bar: i32, info: *const ScrollInfo, redraw: i32) -> i32;
    fn GetScrollInfo(window: Handle, bar: i32, info: *mut ScrollInfo) -> i32;
    fn SetScrollPos(window: Handle, bar: i32, position: i32, redraw: i32) -> i32;
    fn GetScrollPos(window: Handle, bar: i32) -> i32;
    fn SetScrollRange(window: Handle, bar: i32, first: i32, last: i32, redraw: i32) -> i32;
    fn GetScrollRange(window: Handle, bar: i32, first: *mut i32, last: *mut i32) -> i32;
    fn ShowScrollBar(window: Handle, bar: i32, show: i32) -> i32;
    fn EnableScrollBar(window: Handle, bar: u32, arrows: u32) -> i32;
    fn GetScrollBarInfo(window: Handle, object: i32, info: *mut ScrollBarInfo) -> i32;
    fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        first: u32,
        last: u32,
        flags: u32,
    ) -> i32;
    fn SetWindowLongPtrW(window: Handle, at: i32, value: i64) -> i64;
    fn GetWindowTextW(window: Handle, text: *mut u16, size: i32) -> i32;
    fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    fn MapWindowPoints(from: Handle, to: Handle, points: *mut Rect, count: u32) -> i32;
    fn GetParent(window: Handle) -> Handle;
    fn GetFocus() -> Handle;
    fn SetFocus(window: Handle) -> Handle;
    fn SendMessageA(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    fn GetListBoxInfo(list: Handle) -> u32;
    fn FillRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
    fn GetComboBoxInfo(combo: Handle, info: *mut ComboInfo) -> i32;
    fn MoveWindow(window: Handle, x: i32, y: i32, w: i32, h: i32, redraw: i32) -> i32;
    fn GetDialogBaseUnits() -> i32;
    fn MapDialogRect(dialog: Handle, area: *mut Rect) -> i32;
    fn CreateDialogIndirectParamW(
        instance: Handle,
        template: *const c_void,
        owner: Handle,
        procedure: Option<Procedure>,
        parameter: i64,
    ) -> Handle;
    fn DialogBoxIndirectParamW(
        instance: Handle,
        template: *const c_void,
        owner: Handle,
        procedure: Option<Procedure>,
        parameter: i64,
    ) -> i64;
    fn DialogBoxParamW(
        instance: Handle,
        name: *const u16,
        owner: Handle,
        procedure: Option<Procedure>,
        parameter: i64,
    ) -> i64;
    fn CreateDialogParamW(
        instance: Handle,
        name: *const u16,
        owner: Handle,
        procedure: Option<Procedure>,
        parameter: i64,
    ) -> Handle;
    fn EndDialog(dialog: Handle, result: i64) -> i32;
    fn IsDialogMessageW(dialog: Handle, message: *const Message) -> i32;
    fn GetNextDlgTabItem(dialog: Handle, control: Handle, previous: i32) -> Handle;
    fn GetNextDlgGroupItem(dialog: Handle, control: Handle, previous: i32) -> Handle;
    fn GetDlgItem(dialog: Handle, id: i32) -> Handle;
    fn GetDlgCtrlID(window: Handle) -> i32;
    fn CheckDlgButton(dialog: Handle, id: i32, checked: u32) -> i32;
    fn IsDlgButtonChecked(dialog: Handle, id: i32) -> u32;
    fn CheckRadioButton(dialog: Handle, first: i32, last: i32, chosen: i32) -> i32;
    fn SetDlgItemInt(dialog: Handle, id: i32, value: u32, signed: i32) -> i32;
    fn GetDlgItemInt(dialog: Handle, id: i32, valid: *mut i32, signed: i32) -> u32;
    fn SetDlgItemTextA(dialog: Handle, id: i32, text: *const u8) -> i32;
    fn GetDlgItemTextA(dialog: Handle, id: i32, text: *mut u8, size: i32) -> i32;
    fn GetDlgItemTextW(dialog: Handle, id: i32, text: *mut u16, size: i32) -> i32;
    fn SendDlgItemMessageA(dialog: Handle, id: i32, message: u32, w: u64, l: u64) -> u64;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn SetTextColor(context: Handle, color: u32) -> u32;
    fn SetBkMode(context: Handle, mode: i32) -> i32;
    fn TextOutW(context: Handle, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn LocalAlloc(flags: u32, size: usize) -> Handle;
    fn LocalFree(block: Handle) -> Handle;
    fn LocalLock(block: Handle) -> *mut u16;
    fn LocalUnlock(block: Handle) -> i32;
}

const POPUP: u32 = 0x8000_0000;
const CHILD: u32 = 0x4000_0000;
const VISIBLE: u32 = 0x1000_0000;
const BORDER: u32 = 0x0080_0000;
const VERTICAL_SCROLL: u32 = 0x0020_0000;
const HORIZONTAL_SCROLL: u32 = 0x0010_0000;

const COMMAND: u32 = 0x111;
const KEY_DOWN: u32 = 0x100;
const KEY_UP: u32 = 0x101;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn low(value: u64) -> i32 {
    value as i16 as i32
}

fn high(value: u64) -> i32 {
    (value >> 16) as i16 as i32
}

fn error() -> u32 {
    // SAFETY: it only reads a number.
    unsafe { GetLastError() }
}

thread_local! {
    static LOGGING: Cell<bool> = const { Cell::new(false) };
}

/// Writes the notifications of the controls it contains.
unsafe extern "system" fn listener(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    if LOGGING.get() {
        match message {
            0x114 | 0x115 => {
                println!(
                    "    desplazar {message:#x}: {} {} {}",
                    low(w),
                    high(w),
                    l != 0
                );
            }
            COMMAND => println!("    aviso {:#x} de {}", w >> 16 & 0xFFFF, w & 0xFFFF),
            // SAFETY: it is the data that Windows sends.
            _ => {
                if let Some(answer) = unsafe { owner_drawn(message, l) } {
                    return answer;
                }
            }
        }
    }
    // SAFETY: it is the data that Windows sends.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn register(name: &str, procedure: Procedure, background: Handle) {
    let name = wide(name);
    // SAFETY: the pointers are valid during the call.
    unsafe {
        RegisterClassW(&Class {
            style: 3,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: 0,
            background,
            menu: null(),
            name: name.as_ptr(),
        });
    }
}

fn create(class: &str, title: &str, style: u32, area: [i32; 4], parent: Handle, id: u64) -> Handle {
    create_with(0, class, title, style, area, parent, id)
}

fn create_with(
    ex_style: u32,
    class: &str,
    title: &str,
    style: u32,
    [x, y, w, h]: [i32; 4],
    parent: Handle,
    id: u64,
) -> Handle {
    let (class, title) = (wide(class), wide(title));
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let instance = GetModuleHandleW(null());
        let (class, title) = (class.as_ptr(), title.as_ptr());
        CreateWindowExW(
            ex_style,
            class,
            title,
            style,
            x,
            y,
            w,
            h,
            parent,
            id,
            instance,
            null(),
        )
    }
}

fn main() {
    register("madre", listener, 16);
    // SAFETY: the pointers are valid during each call.
    unsafe {
        if std::env::args().nth(1).as_deref() == Some("compare") {
            scroll_bars();
            scroll_control();
            dialogs();
            lists();
            combos();
            edits();
            edit_blocks();
            own_classes();
        } else {
            interactive();
        }
    }
}

// Scroll bars.

const RANGE: u32 = 1;
const PAGE: u32 = 2;
const POSITION: u32 = 4;
const DISABLE: u32 = 8;
const ALL: u32 = 0x17;

fn scroll_info(mask: u32, [minimum, maximum, page, position]: [i32; 4]) -> ScrollInfo {
    ScrollInfo {
        size: size_of::<ScrollInfo>() as u32,
        mask,
        minimum,
        maximum,
        page: page as u32,
        position,
        tracked: 0,
    }
}

unsafe fn show_bar(window: Handle, bar: i32) {
    unsafe {
        let mut info = scroll_info(ALL, [-1; 4]);
        SetLastError(0);
        let found = GetScrollInfo(window, bar, &mut info);
        println!(
            "  {found} {}: {}..{} de {} en {} {}",
            if found != 0 { 0 } else { error() },
            info.minimum,
            info.maximum,
            info.page,
            info.position,
            info.tracked
        );
    }
}

/// How each part of a bar is.
unsafe fn bar_states(window: Handle, object: i32) {
    let mut info = ScrollBarInfo {
        size: size_of::<ScrollBarInfo>() as u32,
        ..ScrollBarInfo::default()
    };
    unsafe { GetScrollBarInfo(window, object, &mut info) };
    println!("  {:x?}", info.states);
}

unsafe fn scroll_bars() {
    unsafe {
        println!("barras de una ventana");
        let style = POPUP | VERTICAL_SCROLL | HORIZONTAL_SCROLL;
        let window = create("madre", "", style, [-4000, -3000, 200, 100], 0, 0);
        let bars = |window: Handle| {
            let style = GetWindowLongPtrW(window, -16) as u32;
            let mut area = Rect::default();
            GetClientRect(window, &mut area);
            let shown = [VERTICAL_SCROLL, HORIZONTAL_SCROLL].map(|bar| style & bar != 0);
            println!("  {shown:?} {} {}", area.right, area.bottom);
        };
        bars(window);
        for bar in [0, 1] {
            show_bar(window, bar);
        }
        for (mask, numbers) in [
            (RANGE | PAGE | POSITION, [0, 99, 10, 95]),
            (POSITION, [0, 0, 0, 50]),
            (POSITION, [0, 0, 0, -7]),
            (PAGE, [0, 0, 30, 0]),
            (POSITION, [0, 0, 0, 80]),
            (PAGE, [0, 0, 500, 0]),
            (PAGE, [0, 0, 5, 0]),
            (RANGE, [5, 3, 0, 0]),
            (RANGE, [0, 3, 0, 0]),
            (RANGE | DISABLE, [0, 3, 0, 0]),
            (RANGE | PAGE | DISABLE, [0, 3, 9, 0]),
            (RANGE | PAGE | POSITION, [-50, 50, 0, 20]),
            (RANGE, [i32::MIN, i32::MAX, 0, 0]),
            (RANGE, [0, i32::MAX, 0, 0]),
        ] {
            let info = scroll_info(mask, numbers);
            println!(
                "{mask:#x} {numbers:?}: {}",
                SetScrollInfo(window, 1, &info, 1)
            );
            show_bar(window, 1);
            bars(window);
        }
        println!(
            "{} {}",
            SetScrollRange(window, 1, 0, 10, 0),
            SetScrollPos(window, 1, 4, 0)
        );
        println!(
            "{} {}",
            SetScrollPos(window, 1, 40, 0),
            GetScrollPos(window, 1)
        );
        let (mut first, mut last) = (-1, -1);
        println!(
            "{} {first} {last}",
            GetScrollRange(window, 1, &mut first, &mut last)
        );
        println!("{first} {last}");
        println!(
            "{} {}",
            ShowScrollBar(window, 3, 0),
            ShowScrollBar(window, 3, 0)
        );
        bars(window);
        show_bar(window, 1);
        ShowScrollBar(window, 3, 1);
        bars(window);

        println!("sin barras");
        let plain = create("madre", "", POPUP, [-4000, -3000, 200, 100], 0, 0);
        show_bar(plain, 1);
        println!("{} {}", GetScrollPos(plain, 1), error());
        println!("{}", SetScrollPos(plain, 1, 3, 0));
        show_bar(plain, 1);
        println!(
            "{}",
            SetScrollInfo(plain, 1, &scroll_info(PAGE, [0, 0, 20, 0]), 1)
        );
        bars(plain);
        println!(
            "{}",
            SetScrollInfo(plain, 1, &scroll_info(RANGE, [0, 40, 0, 0]), 1)
        );
        show_bar(plain, 1);
        bars(plain);

        println!("medidas");
        for numbers in [
            [0, 99, 10, 0],
            [0, 99, 10, 45],
            [0, 99, 0, 99],
            [0, 9999, 1, 5000],
        ] {
            SetScrollInfo(window, 1, &scroll_info(7, numbers), 1);
            SetScrollInfo(window, 0, &scroll_info(7, numbers), 1);
            for object in [-5, -6] {
                let mut info = ScrollBarInfo {
                    size: size_of::<ScrollBarInfo>() as u32,
                    ..ScrollBarInfo::default()
                };
                let found = GetScrollBarInfo(window, object, &mut info);
                println!(
                    "  {found} {:?} {} {} {}",
                    info.area, info.line_button, info.thumb_top, info.thumb_bottom
                );
            }
        }
        println!("flechas");
        let other = create("madre", "", style, [-4000, -3000, 200, 100], 0, 0);
        for arrows in [3, 3, 1, 0, 0, 1, 2, 1, 0] {
            println!("{}", EnableScrollBar(other, 1, arrows));
            bar_states(other, -5);
        }
        for (mask, last) in [
            (RANGE, 50),
            (RANGE | DISABLE, 0),
            (RANGE, 50),
            (RANGE | DISABLE, 40),
        ] {
            SetScrollInfo(other, 1, &scroll_info(mask, [0, last, 0, 0]), 1);
            bar_states(other, -5);
        }
        LOGGING.set(true);
        SendMessageW(other, 0x20A, 120 << 16, 0);
        LOGGING.set(false);
        DestroyWindow(other);
        DestroyWindow(plain);
        DestroyWindow(window);
    }
}

unsafe fn scroll_control() {
    unsafe {
        println!("control de desplazamiento");
        let parent = create("madre", "", POPUP, [-4000, -3000, 200, 100], 0, 0);
        let style = CHILD | VISIBLE;
        let bar = create("ScrollBar", "", style | 1, [10, 10, 17, 80], parent, 7);
        show_bar(bar, 2);
        println!(
            "{}",
            SetScrollInfo(bar, 2, &scroll_info(7, [0, 50, 5, 20]), 1)
        );
        show_bar(bar, 2);
        println!("{} {}", SetScrollPos(bar, 2, 90, 1), GetScrollPos(bar, 2));
        println!("{}", SetScrollRange(bar, 2, 0, 30, 1));
        show_bar(bar, 2);
        let send = |message, w, l| SendMessageW(bar, message, w, l) as i32;
        println!("{} {}", send(0xE0, 12, 0), send(0xE1, 0, 0));
        println!("{} {}", send(0xE2, 0, 5), send(0xE1, 0, 0));
        println!("{} {}", send(0xE2, 0, 5), send(0x87, 0, 0));
        LOGGING.set(true);
        for key in [0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x41] {
            println!("  tecla {key:#x}: {}", send(KEY_DOWN, key, 0));
            send(KEY_UP, key, 0);
        }
        LOGGING.set(false);
        for arrows in [3, 0, 1, 2, 0] {
            let changed = EnableScrollBar(bar, 2, arrows) != 0;
            println!("{changed} {}", IsWindowEnabled(bar));
            bar_states(bar, -4);
        }
        println!(
            "{}",
            SetScrollInfo(bar, 2, &scroll_info(3 | DISABLE, [0, 5, 9, 0]), 1)
        );
        println!("{}", IsWindowEnabled(bar));
        println!(
            "{} {}",
            ShowScrollBar(bar, 2, 0),
            GetWindowLongPtrW(bar, -16) as u32 & VISIBLE
        );
        let area = |style: u32| {
            let bar = create("ScrollBar", "", CHILD | style, [10, 10, 90, 80], parent, 7);
            let mut area = Rect::default();
            GetClientRect(bar, &mut area);
            println!("{style:#x} {area:?}");
        };
        for style in [0, 1, 2, 3, 4, 5, BORDER] {
            area(style);
        }
        DestroyWindow(parent);
    }
}

// Dialogs.

/// An in-memory template, normal or extended (`DLGTEMPLATEEX`).
struct Template {
    units: Vec<u16>,
    extended: bool,
}

/// Classes that go as a number in templates.
const BUTTON: u16 = 0x80;
const STATIC: u16 = 0x82;

impl Template {
    fn new(extended: bool, style: u32, place: [i16; 4], title: &str, count: u16) -> Self {
        let mut new = Self {
            units: Vec::new(),
            extended,
        };
        if extended {
            new.units.extend([1, 0xFFFF]);
            new.long(0);
            new.long(0);
            new.long(style | SET_FONT);
        } else {
            new.long(style | SET_FONT);
            new.long(0);
        }
        new.units.push(count);
        new.units.extend(place.map(|number| number as u16));
        new.units.extend([0, 0]); // neither menu nor class
        new.units.extend(wide(title));
        new.units.push(9);
        if extended {
            new.units.extend([400, 0x100]);
        }
        new.units.extend(wide("Segoe UI"));
        new
    }

    fn long(&mut self, value: u32) {
        self.units.extend([value as u16, (value >> 16) as u16]);
    }

    fn control(&mut self, class: u16, title: &str, style: u32, place: [i16; 4], id: u16) {
        if self.units.len() % 2 != 0 {
            self.units.push(0);
        }
        let style = style | CHILD | VISIBLE;
        if self.extended {
            self.long(0);
            self.long(0);
            self.long(style);
        } else {
            self.long(style);
            self.long(0);
        }
        self.units.extend(place.map(|number| number as u16));
        self.units.push(id);
        if self.extended {
            self.units.push(0);
        }
        self.units.extend([0xFFFF, class]);
        self.units.extend(wide(title));
        self.units.push(0); // no data
    }

    /// Aligned to four bytes, as the functions require.
    fn data(&self) -> Vec<u32> {
        let pairs = self.units.chunks(2);
        pairs
            .map(|pair| pair[0] as u32 | (pair.get(1).copied().unwrap_or(0) as u32) << 16)
            .collect()
    }
}

const SET_FONT: u32 = 0x40;
const ABSOLUTE: u32 = 1;
const CAPTION: u32 = 0x00C8_0000;
const TAB: u32 = 0x0001_0000;
const GROUP: u32 = 0x0002_0000;

/// A dialog with two groups of radio buttons, check boxes and two buttons.
fn sample(extended: bool, style: u32) -> Template {
    let mut new = Template::new(extended, style, [-900, -900, 200, 120], "Diálogo", 10);
    new.control(STATIC, "&Nombre:", 0, [7, 9, 40, 8], 100);
    new.control(BUTTON, "&Casilla", 3 | TAB, [7, 21, 90, 10], 101);
    new.control(BUTTON, "Grupo", 7, [7, 35, 90, 50], 102);
    new.control(BUTTON, "&Uno", 9 | TAB | GROUP, [11, 45, 80, 10], 103);
    new.control(BUTTON, "&Dos", 9, [11, 57, 80, 10], 104);
    new.control(BUTTON, "&Tres", 9, [11, 69, 80, 10], 105);
    new.control(BUTTON, "Otro", 9 | TAB | GROUP, [111, 45, 80, 11], 106);
    new.control(
        BUTTON,
        "Apagado",
        TAB | GROUP | 0x0800_0000,
        [111, 57, 50, 14],
        107,
    );
    new.control(BUTTON, "Aceptar", 1 | TAB, [87, 99, 50, 14], 1);
    new.control(BUTTON, "Cancelar", TAB, [143, 99, 50, 14], 2);
    new
}

/// The program's resources: a dialog with a number and also with a name. They are usually made by a
/// separate compiler; here they are written by hand.
mod resources {
    std::arch::global_asm!(
        ".section .rsrc$01, \"dr\"",
        ".balign 4",
        "0:", // types: only RT_DIALOG
        ".long 0, 0, 0",
        ".short 0, 1",
        ".long 5, 0x80000000 + (1f - 0b)",
        "1:", // names: PRUEBA and 100, both for the same one
        ".long 0, 0, 0",
        ".short 1, 1",
        ".long 0x80000000 + (4f - 0b), 0x80000000 + (2f - 0b)",
        ".long 100, 0x80000000 + (2f - 0b)",
        "2:", // idiomas
        ".long 0, 0, 0",
        ".short 0, 1",
        ".long 0, 3f - 0b",
        "3:",
        ".rva dialogo_de_prueba",
        ".long 180, 0, 0",
        "4:",
        ".short 6, 80, 82, 85, 69, 66, 65",
        ".balign 4",
        "dialogo_de_prueba:",
        ".long 0x80C80041, 0",
        ".short 2, -900, -900, 120, 60, 0, 0",
        // Recurso
        ".short 82, 101, 99, 117, 114, 115, 111, 0",
        ".short 9",
        // Segoe UI
        ".short 83, 101, 103, 111, 101, 32, 85, 73, 0",
        ".balign 4",
        ".long 0x50010001, 0",
        ".short 10, 40, 50, 14, 1, 0xFFFF, 0x80",
        // Vale
        ".short 86, 97, 108, 101, 0",
        ".short 0",
        ".balign 4",
        ".long 0x50000000, 0",
        ".short 10, 10, 90, 10, 5",
        // static
        ".short 115, 116, 97, 116, 105, 99, 0",
        // Texto
        ".short 84, 101, 120, 116, 111, 0",
        ".short 0",
        ".text",
    );
}

thread_local! {
    /// What the dialog function replies to messages it does not know.
    static ANSWER: Cell<u64> = const { Cell::new(0) };
}

unsafe extern "system" fn dialog_procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    unsafe {
        match message {
            0x110 => {
                println!("  preparar: primero {}, dato {l}", GetDlgCtrlID(w));
                if l == 9 {
                    println!("  terminar: {}", EndDialog(window, 77));
                }
                return (l == 1) as u64;
            }
            COMMAND if LOGGING.get() => {
                println!(
                    "    orden {} aviso {} {}",
                    w & 0xFFFF,
                    w >> 16 & 0xFFFF,
                    l != 0
                );
            }
            0x136 | 0x138 | 0x2E | 0x37 | 0x39 if LOGGING.get() => return ANSWER.get(),
            0x0B00.. if LOGGING.get() => {
                SetWindowLongPtrW(window, 0, 1234);
                return ANSWER.get();
            }
            _ => {}
        }
        0
    }
}

/// Sends a key like those that the message loop picks up.
unsafe fn press(dialog: Handle, message: u32, key: u64) {
    unsafe {
        let focus = GetFocus();
        let message = Message {
            window: if focus == 0 { dialog } else { focus },
            message,
            wparam: key,
            lparam: 1,
            ..Message::default()
        };
        let used = IsDialogMessageW(dialog, &message);
        let now = GetFocus();
        println!(
            "  {:#x} {key:#x}: {used}, en {}",
            message.message,
            if now == 0 { -1 } else { GetDlgCtrlID(now) }
        );
    }
}

unsafe fn dialogs() {
    unsafe {
        println!("diálogos");
        println!("{:#x}", GetDialogBaseUnits());
        let instance = GetModuleHandleW(null());
        let make = |template: &Template, owner: Handle, parameter: i64| {
            let data = template.data();
            CreateDialogIndirectParamW(
                instance,
                data.as_ptr().cast(),
                owner,
                Some(dialog_procedure),
                parameter,
            )
        };
        let ids = [100, 101, 102, 103, 104, 105, 106, 107, 1, 2];
        for extended in [false, true] {
            println!("plantilla ampliada: {extended}");
            let dialog = make(&sample(extended, POPUP | CAPTION | ABSOLUTE), 0, 5);
            let mut area = Rect::default();
            GetClientRect(dialog, &mut area);
            let mut title = [0; 40];
            let count = GetWindowTextW(dialog, title.as_mut_ptr(), 40) as usize;
            println!(
                "{area:?} {} {:#x}",
                String::from_utf16_lossy(&title[..count]),
                GetWindowLongPtrW(dialog, -16) as u32
            );
            let font = SendMessageW(dialog, 0x31, 0, 0);
            for id in ids {
                let control = GetDlgItem(dialog, id);
                let mut area = Rect::default();
                GetWindowRect(control, &mut area);
                MapWindowPoints(0, dialog, &mut area, 2);
                println!(
                    "  {id}: {area:?} {:#x} {:#x} {} {:#x}",
                    GetWindowLongPtrW(control, -16) as u32,
                    GetWindowLongPtrW(control, -20) as u32,
                    font != 0 && SendMessageW(control, 0x31, 0, 0) == font,
                    SendMessageW(control, 0x87, 0, 0)
                );
            }
            println!("destruido: {}", DestroyWindow(dialog));
        }

        let dialog = make(&sample(true, POPUP | CAPTION | ABSOLUTE), 0, 5);
        for numbers in [
            [4, 8, 40, 80],
            [1, 1, 2, 3],
            [-1, -5, 7, 11],
            [0, 0, 1000, 500],
        ] {
            let [left, top, right, bottom] = numbers;
            let mut area = Rect {
                left,
                top,
                right,
                bottom,
            };
            println!("{} {area:?}", MapDialogRect(dialog, &mut area));
        }
        let mut area = Rect::default();
        println!("{}", MapDialogRect(GetDlgItem(dialog, 1), &mut area));
        println!("{}", GetNextDlgTabItem(dialog, 0, 1) != 0);

        println!("orden");
        for id in ids {
            let control = GetDlgItem(dialog, id);
            let next = [
                GetNextDlgTabItem(dialog, control, 0),
                GetNextDlgTabItem(dialog, control, 1),
                GetNextDlgGroupItem(dialog, control, 0),
                GetNextDlgGroupItem(dialog, control, 1),
            ];
            println!("  {id}: {:?}", next.map(|next| GetDlgCtrlID(next)));
        }
        let ends = [
            GetNextDlgTabItem(dialog, 0, 0),
            GetNextDlgTabItem(dialog, 0, 1),
            GetNextDlgGroupItem(dialog, 0, 0),
            GetNextDlgGroupItem(dialog, 0, 1),
        ];
        println!("  {:?}", ends.map(|next| GetDlgCtrlID(next)));

        println!("botón por defecto");
        let looks = || {
            let kinds = [1, 2].map(|id| GetWindowLongPtrW(GetDlgItem(dialog, id), -16) & 0xF);
            let default = SendMessageW(dialog, 0x400, 0, 0);
            println!("  {kinds:?} {default:#x}");
        };
        looks();
        for id in [2, 2, 101, 55, 1] {
            println!("{}", SendMessageW(dialog, 0x401, id, 0));
            looks();
        }

        println!("casillas");
        let states = || {
            let all = [101, 103, 104, 105, 106].map(|id| {
                let tab = GetWindowLongPtrW(GetDlgItem(dialog, id), -16) as u32 & TAB != 0;
                (IsDlgButtonChecked(dialog, id), tab)
            });
            println!("  {all:?}");
        };
        states();
        println!("{}", CheckRadioButton(dialog, 103, 105, 104));
        states();
        println!("{}", CheckRadioButton(dialog, 103, 105, 9));
        states();
        println!("{}", CheckRadioButton(dialog, 300, 301, 300));
        for checked in [1, 2, 0, 1] {
            println!("{}", CheckDlgButton(dialog, 101, checked));
            states();
        }
        println!("{}", CheckDlgButton(dialog, 55, 1));
        LOGGING.set(true);
        for id in [103, 105, 105, 106, 101, 1] {
            SendMessageW(GetDlgItem(dialog, id), 0xF5, 0, 0);
            states();
        }
        LOGGING.set(false);

        println!("números");
        for (value, signed) in [(5u32, 0), (u32::MAX, 0), (u32::MAX, 1), (0, 1), (12345, 1)] {
            let done = SetDlgItemInt(dialog, 100, value, signed);
            let mut text = [0; 40];
            let count = GetDlgItemTextA(dialog, 100, text.as_mut_ptr(), 40);
            let text = String::from_utf8_lossy(&text[..count as usize]).into_owned();
            println!("  {done} {count} {text}");
        }
        for text in [
            c"12",
            c"  7",
            c"-3",
            c"+3",
            c"4 ",
            c"4x",
            c"",
            c" ",
            c"-",
            c"4294967295",
            c"4294967296",
            c"2147483648",
            c"-2147483647",
            c"-2147483649",
            c"007",
        ] {
            SetDlgItemTextA(dialog, 100, text.as_ptr().cast());
            let read = |signed| {
                let mut valid = 9;
                (GetDlgItemInt(dialog, 100, &mut valid, signed), valid)
            };
            println!("  {text:?} {:?} {:?}", read(0), read(1));
        }
        let mut valid = 9;
        println!("{} {valid}", GetDlgItemInt(dialog, 55, &mut valid, 0));
        let text = c"Hola";
        println!(
            "{} {}",
            SendDlgItemMessageA(dialog, 100, 0x0C, 0, text.as_ptr() as u64),
            SendDlgItemMessageA(dialog, 100, 0x0E, 0, 0)
        );
        let mut small = [7u16; 4];
        println!(
            "{} {small:?}",
            GetDlgItemTextW(dialog, 100, small.as_mut_ptr(), 4)
        );

        println!("respuestas");
        LOGGING.set(true);
        for answer in [0, 1, 0x55] {
            ANSWER.set(answer);
            for message in [0x2E, 0x39, 0x37, 0x136, 0xB00] {
                let found = SendMessageW(dialog, message, 0, 0);
                let system = message == 0x136 && answer == 0;
                println!("  {message:#x}: {}", if system { 0 } else { found });
            }
        }
        LOGGING.set(false);

        println!("teclas");
        SetFocus(GetDlgItem(dialog, 101));
        LOGGING.set(true);
        for key in [
            0x09, 0x09, 0x28, 0x27, 0x28, 0x26, 0x09, 0x09, 0x0D, 0x09, 0x0D, 0x1B, 0x09, 0x0D,
        ] {
            press(dialog, KEY_DOWN, key);
            looks();
        }
        states();
        SetFocus(GetDlgItem(dialog, 105));
        for key in [0x28, 0x28, 0x27, 0x26, 0x25] {
            press(dialog, KEY_DOWN, key);
            states();
        }
        SetFocus(GetDlgItem(dialog, 105));
        for letter in "ncduxo".chars() {
            press(dialog, 0x106, letter as u64);
        }
        states();
        for (w, l) in [(0, 0), (1, 0), (0, 0)] {
            SendMessageW(dialog, 0x28, w, l);
            println!("  siguiente: {}", GetDlgCtrlID(GetFocus()));
        }
        SendMessageW(dialog, 0x28, GetDlgItem(dialog, 2), 1);
        println!("  siguiente: {}", GetDlgCtrlID(GetFocus()));
        looks();
        println!("cerrar");
        SendMessageW(dialog, 0x10, 0, 0);
        let mut message = Message::default();
        while PeekMessageW(&mut message, dialog, COMMAND, COMMAND, 1) != 0 {
            DispatchMessageW(&message);
        }
        LOGGING.set(false);
        println!("{} {}", EndDialog(dialog, 3), DestroyWindow(dialog));
        println!("{} {}", EndDialog(0, 3), DestroyWindow(dialog));

        println!("con espera");
        let owner = create("madre", "", POPUP, [-4000, -3000, 200, 100], 0, 0);
        let run = |template: &Template| {
            let data = template.data();
            let answer = DialogBoxIndirectParamW(
                instance,
                data.as_ptr().cast(),
                owner,
                Some(dialog_procedure),
                9,
            );
            println!("{answer} {}", IsWindowEnabled(owner));
        };
        run(&sample(false, POPUP | CAPTION | ABSOLUTE));
        run(&sample(true, POPUP | CAPTION | ABSOLUTE));
        let mut wrong = Template::new(true, POPUP, [-900, -900, 50, 50], "", 1);
        wrong.control(0x99, "", 0, [0, 0, 5, 5], 1);
        run(&wrong);
        SetLastError(0);
        let answer = DialogBoxParamW(instance, 999 as *const u16, owner, None, 0);
        println!("{answer} {}", error() != 0);
        let name = wide("Prueba");
        for name in [100 as *const u16, name.as_ptr()] {
            let answer = DialogBoxParamW(instance, name, owner, Some(dialog_procedure), 9);
            println!("{answer}");
            let dialog = CreateDialogParamW(instance, name, owner, Some(dialog_procedure), 5);
            let mut text = [0; 20];
            let count = GetDlgItemTextW(dialog, 5, text.as_mut_ptr(), 20) as usize;
            let mut area = Rect::default();
            GetClientRect(dialog, &mut area);
            println!("{} {area:?}", String::from_utf16_lossy(&text[..count]));
            DestroyWindow(dialog);
        }
        let child = make(&sample(true, CHILD | 0x400), owner, 5);
        println!(
            "{:#x} {:#x} {}",
            GetWindowLongPtrW(child, -16) as u32,
            GetWindowLongPtrW(child, -20) as u32,
            GetParent(child) == owner
        );
        println!("{}", GetDlgCtrlID(GetNextDlgTabItem(owner, 0, 0)));
        println!("{}", GetDlgCtrlID(GetNextDlgTabItem(child, 0, 0)));
        ShowWindow(child, 8);
        println!("{}", GetDlgCtrlID(GetNextDlgTabItem(child, 0, 0)));
        let last = GetDlgItem(child, 2);
        println!("{}", GetDlgCtrlID(GetNextDlgTabItem(child, last, 0)));
        println!(
            "{} {}",
            GetDlgCtrlID(GetNextDlgTabItem(owner, 0, 0)),
            GetDlgCtrlID(GetNextDlgTabItem(owner, 0, 1))
        );
        DestroyWindow(owner);
    }
}

// Listas.

/// The messages of the controls drawn by the program.
unsafe fn owner_drawn(message: u32, l: u64) -> Option<u64> {
    #[repr(C)]
    struct Measure {
        kind: u32,
        control: u32,
        item: u32,
        width: u32,
        height: u32,
        data: u64,
    }
    #[repr(C)]
    struct Delete {
        kind: u32,
        control: u32,
        item: u32,
        window: Handle,
        data: u64,
    }
    #[repr(C)]
    struct Compare {
        kind: u32,
        control: u32,
        window: Handle,
        first: u32,
        first_data: u64,
        second: u32,
        second_data: u64,
        locale: u32,
    }
    unsafe {
        match message {
            0x2C => {
                let measure = &mut *(l as *mut Measure);
                let Measure {
                    kind,
                    control,
                    item,
                    data,
                    ..
                } = *measure;
                // With texts, Windows gives the address of the text here.
                let data = if data < 1000 { data } else { 0 };
                println!("    medir {kind} {control} {} {data}", item as i32);
                measure.height = 20 + item % 3 * 5;
                Some(1)
            }
            0x2D => {
                let delete = &*(l as *const Delete);
                println!(
                    "    borrar {} {} {} {}",
                    delete.kind, delete.control, delete.item, delete.data
                );
                Some(1)
            }
            0x39 => {
                let compare = &*(l as *const Compare);
                let order = compare.first_data.cmp(&compare.second_data);
                Some(order as i64 as u64)
            }
            _ => None,
        }
    }
}

/// Creates a control with the dialog font.
unsafe fn create_in(parent: Handle, class: &str, style: u32, area: [i32; 4], id: u64) -> Handle {
    unsafe {
        let window = create(class, "", style | CHILD | VISIBLE, area, parent, id);
        SendMessageW(window, 0x30, font(), 0);
        window
    }
}

/// 9-point Segoe UI, which measures the same on Windows and on windrost.
fn font() -> Handle {
    thread_local! {
        static FONT: Cell<Handle> = const { Cell::new(0) };
    }
    if FONT.get() == 0 {
        let name = wide("Segoe UI");
        // SAFETY: the name is valid during the call.
        FONT.set(unsafe { CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, name.as_ptr()) });
    }
    FONT.get()
}

unsafe fn send(window: Handle, message: u32, w: i64, l: i64) -> i32 {
    unsafe { SendMessageW(window, message, w as u64, l as u64) as i32 }
}

unsafe fn send_text(window: Handle, message: u32, w: i64, text: &str) -> i32 {
    let text = wide(text);
    unsafe { SendMessageW(window, message, w as u64, text.as_ptr() as u64) as i32 }
}

/// Text of a list item: `get` gives it and `length` says how long it is.
unsafe fn item_text(window: Handle, get: u32, length: u32, at: i64) -> String {
    unsafe {
        let size = send(window, length, at, 0);
        if size < 0 {
            return format!("({size})");
        }
        let mut text = vec![0u16; size as usize + 1];
        send(window, get, at, text.as_mut_ptr() as i64);
        String::from_utf16_lossy(&text[..size as usize])
    }
}

/// Everything that can be asked of a list.
unsafe fn list_state(list: Handle) {
    unsafe {
        let count = send(list, 0x18B, 0, 0);
        let texts: Vec<_> = (0..count as i64)
            .map(|at| item_text(list, 0x189, 0x18A, at))
            .collect();
        let mut chosen = [0i32; 20];
        let chosen_count = send(list, 0x191, 20, chosen.as_mut_ptr() as i64);
        let ask = |message| send(list, message, 0, 0);
        println!(
            "  {texts:?} elegido {} cuántos {} {:?} foco {} ancla {} primero {}",
            ask(0x188),
            ask(0x190),
            &chosen[..chosen_count.max(0) as usize],
            ask(0x19F),
            ask(0x19D),
            ask(0x18E)
        );
    }
}

/// Only what changes when moving through it.
unsafe fn list_place(list: Handle, what: &str) {
    unsafe {
        let mut chosen = [0i32; 20];
        let count = send(list, 0x191, 20, chosen.as_mut_ptr() as i64);
        let ask = |message| send(list, message, 0, 0);
        println!(
            "  {what}: {} {:?} foco {} ancla {} primero {}",
            ask(0x188),
            &chosen[..count.max(0) as usize],
            ask(0x19F),
            ask(0x19D),
            ask(0x18E)
        );
    }
}

fn point(x: i32, y: i32) -> i64 {
    ((y as u16 as i64) << 16) | x as u16 as i64
}

const NOTIFY: u32 = 1;
const SORT: u32 = 2;
const MULTIPLE: u32 = 8;
const FIXED: u32 = 0x10;
const VARIABLE: u32 = 0x20;
const STRINGS: u32 = 0x40;
const NO_INTEGRAL: u32 = 0x100;
const COLUMNS: u32 = 0x200;
const EXTENDED: u32 = 0x800;
const NO_SELECTION: u32 = 0x4000;

unsafe fn lists() {
    unsafe {
        println!("listas");
        let parent = create("madre", "", POPUP, [-4000, -3000, 400, 300], 0, 0);
        let area = [10, 10, 120, 100];
        let bars = VERTICAL_SCROLL | HORIZONTAL_SCROLL;
        LOGGING.set(true);

        let list = create_in(parent, "ListBox", NOTIFY | SORT | BORDER | bars, area, 5);
        let mut place = Rect::default();
        GetWindowRect(list, &mut place);
        println!(
            "{} {} {:#x}",
            place.right - place.left,
            place.bottom - place.top,
            GetWindowLongPtrW(list, -16) as u32
        );
        println!(
            "{} {} {} {}",
            send(list, 0x1A1, 0, 0),
            send(list, 0x87, 0, 0),
            send(list, 0x193, 0, 0),
            GetListBoxInfo(list)
        );
        list_state(list);
        for text in [
            "pera", "Manzana", "uva", "manzana", "Ciruela", "", "10", "9",
        ] {
            println!("  {text:?}: {}", send_text(list, 0x180, 0, text));
        }
        list_state(list);
        println!("{:#x}", GetWindowLongPtrW(list, -16) as u32);
        println!("{}", send_text(list, 0x181, 2, "sin ordenar"));
        println!("{}", send_text(list, 0x181, -1, "al final"));
        println!("{}", send_text(list, 0x181, 50, "lejos"));
        println!("{:#x}", GetWindowLongPtrW(list, -16) as u32);
        list_state(list);
        println!("buscar");
        for (start, text) in [
            (-1, "ma"),
            (3, "MA"),
            (5, "MA"),
            (4, "manzana"),
            (-1, "zz"),
            (-1, ""),
            (50, "p"),
        ] {
            println!(
                "  {start} {text:?}: {} {} {}",
                send_text(list, 0x18F, start, text),
                send_text(list, 0x1A2, start, text),
                send_text(list, 0x18C, start, text)
            );
            list_place(list, "elegido");
        }
        println!("elegir");
        for at in [3, 9, -1, 10, 0, -2] {
            println!("  {at}: {}", send(list, 0x186, at, 0));
            list_place(list, "está");
        }
        for (message, w, l) in [
            (0x185, 1, 2),
            (0x187, 0, 0),
            (0x187, 1, 0),
            (0x187, 50, 0),
            (0x19B, 1, 3),
            (0x183, 1, 3),
            (0x190, 0, 0),
            (0x191, 5, 0),
            (0x19E, 4, 0),
            (0x19E, 90, 0),
            (0x19F, 0, 0),
            (0x197, 3, 0),
            (0x18E, 0, 0),
            (0x197, 90, 0),
            (0x18E, 0, 0),
            (0x197, -1, 0),
            (0x19A, 2, 77),
            (0x199, 2, 0),
            (0x199, 90, 0),
            (0x19A, 90, 1),
            (0x1A7, 3, 0),
            (0x1A8, 100, 1000),
            (0x194, 300, 0),
            (0x193, 0, 0),
            (0x1A0, 0, 18),
            (0x1A1, 0, 0),
            (0x1A1, 3, 0),
            (0x1A0, 0, 0),
            (0x1A0, 0, 300),
            (0x1A0, 0, 15),
            (0x18A, 90, 0),
            (0x189, 90, 0),
            (0x182, 90, 0),
            (0x182, 2, 0),
            (0x182, -1, 0),
        ] {
            let answer = send(list, message, w, l);
            println!(
                "  {message:#x} {w} {l}: {answer} {}",
                send(list, 0x18E, 0, 0)
            );
        }
        list_state(list);
        println!("sitios");
        send(list, 0x194, 0, 0);
        for top in [0, 2] {
            send(list, 0x197, top, 0);
            for at in [0, 1, 5, 9, 50] {
                let mut area = Rect::default();
                let found = send(list, 0x198, at, &raw mut area as i64);
                println!("  {at}: {found} {area:?}");
            }
            for (x, y) in [
                (5, 5),
                (5, 20),
                (5, 95),
                (-5, 20),
                (500, 20),
                (5, -9),
                (5, 900),
            ] {
                println!("  {x} {y}: {:#x}", send(list, 0x1A9, 0, point(x, y)));
            }
        }

        println!("teclas de una lista");
        send(list, 0x186, -1, 0);
        SetFocus(list);
        for key in [
            0x28, 0x28, 0x26, 0x26, 0x26, 0x23, 0x28, 0x24, 0x22, 0x22, 0x22, 0x21, 0x21, 0x25,
            0x27, 0x20, 0x0D, 0x41,
        ] {
            send(list, KEY_DOWN, key, 0);
            list_place(list, &format!("{key:#x}"));
        }
        for letter in "mmpx9".chars() {
            send(list, 0x102, letter as i64, 0);
            list_place(list, &format!("{letter}"));
        }
        println!("ratón");
        for (message, x, y) in [
            (0x201, 5, 20),
            (0x202, 5, 20),
            (0x201, 5, 20),
            (0x202, 5, 20),
            (0x201, 5, 50),
            (0x202, 5, 70),
            (0x203, 5, 50),
            (0x202, 5, 50),
        ] {
            send(list, message, 1, point(x, y));
            list_place(list, &format!("{message:#x} {x} {y}"));
        }
        println!("{}", send(list, 0x184, 0, 0));
        list_state(list);
        send(list, 0x201, 1, point(5, 20));
        send(list, 0x202, 1, point(5, 20));
        send(list, KEY_DOWN, 0x28, 0);
        println!("destruir");
        SetFocus(0);
        DestroyWindow(list);

        for (name, style) in [("varios", MULTIPLE), ("ampliada", EXTENDED)] {
            println!("{name}");
            let style = NOTIFY | BORDER | bars | style;
            let list = create_in(parent, "ListBox", style, area, 6);
            for at in 0..12 {
                send_text(list, 0x180, 0, &format!("elemento {at}"));
            }
            list_state(list);
            for (message, w, l) in [
                (0x185, 1, 2),
                (0x185, 1, 4),
                (0x187, 2, 0),
                (0x187, 3, 0),
                (0x186, 3, 0),
                (0x188, 0, 0),
                (0x19B, 1, point(6, 8)),
                (0x19B, 0, point(7, 7)),
                (0x183, 9, 11),
                (0x183, 11, 10),
                (0x185, 0, 50),
                (0x185, 0, 4),
                (0x19C, 5, 0),
                (0x19E, 6, 0),
                (0x185, 1, -1),
                (0x185, 0, -1),
            ] {
                println!("  {message:#x} {w} {l:#x}: {}", send(list, message, w, l));
                list_place(list, "está");
            }
            println!("{}", send_text(list, 0x18C, -1, "elemento 5"));
            SetFocus(list);
            for key in [0x24, 0x28, 0x20, 0x28, 0x20, 0x20, 0x23, 0x26, 0x21, 0x22] {
                send(list, KEY_DOWN, key, 0);
                list_place(list, &format!("{key:#x}"));
            }
            send(list, 0x102, 'e' as i64, 0);
            list_place(list, "e");
            send(list, 0x197, 0, 0);
            for (message, keys, y) in [
                (0x201, 1, 20),
                (0x202, 0, 20),
                (0x201, 1, 50),
                (0x202, 0, 50),
                (0x201, 1, 50),
                (0x202, 0, 50),
                (0x201, 9, 5),
                (0x202, 8, 5),
                (0x201, 5, 65),
                (0x202, 4, 65),
                (0x201, 9, 35),
                (0x202, 8, 35),
                (0x201, 9, 35),
                (0x202, 8, 35),
                (0x201, 13, 80),
                (0x202, 12, 80),
                (0x203, 1, 20),
                (0x202, 0, 20),
            ] {
                send(list, message, keys, point(5, y));
                list_place(list, &format!("{message:#x} {keys} {y}"));
            }
            println!("{}", send(list, 0x182, 0, 0));
            list_place(list, "sin el primero");
            send_text(list, 0x181, 0, "nuevo");
            list_place(list, "con otro");
            SetFocus(0);
            DestroyWindow(list);
        }

        println!("en columnas");
        let style = NOTIFY | COLUMNS | HORIZONTAL_SCROLL;
        let list = create_in(parent, "ListBox", style, [10, 10, 200, 70], 7);
        println!("{}", send(list, 0x195, 60, 0));
        for at in 0..23 {
            send_text(list, 0x180, 0, &format!("{at}"));
        }
        println!("{}", GetListBoxInfo(list));
        for at in [0, 1, 4, 13] {
            let mut area = Rect::default();
            send(list, 0x198, at, &raw mut area as i64);
            println!("  {at}: {area:?}");
        }
        for (x, y) in [(5, 5), (65, 5), (125, 20), (190, 5)] {
            println!("  {x} {y}: {:#x}", send(list, 0x1A9, 0, point(x, y)));
        }
        SetFocus(list);
        for key in [0x28, 0x27, 0x27, 0x27, 0x27, 0x25, 0x23, 0x22, 0x21, 0x24] {
            send(list, KEY_DOWN, key, 0);
            list_place(list, &format!("{key:#x}"));
        }
        DestroyWindow(list);

        println!("dibujada por el programa");
        for style in [
            FIXED,
            VARIABLE,
            FIXED | STRINGS,
            FIXED | SORT,
            VARIABLE | STRINGS | SORT,
        ] {
            println!("{style:#x}");
            let style = style | NOTIFY | NO_INTEGRAL | bars;
            let list = create_in(parent, "ListBox", style, area, 8);
            let strings = style & STRINGS != 0;
            if !strings {
                for data in [30, 10, 20, 40] {
                    println!("  {}", send(list, 0x180, 0, data));
                }
                println!("  {}", send(list, 0x181, 1, 25));
                println!("  {}", send(list, 0x18F, -1, 20));
                println!("  {}", send(list, 0x1A2, -1, 20));
            } else {
                for text in ["b", "a", "c"] {
                    println!("  {}", send_text(list, 0x180, 0, text));
                }
            }
            for at in 0..send(list, 0x18B, 0, 0) as i64 {
                let mut area = Rect::default();
                send(list, 0x198, at, &raw mut area as i64);
                println!(
                    "  {at}: {} {area:?} {}",
                    if style & STRINGS == 0 {
                        send(list, 0x199, at, 0)
                    } else {
                        0
                    },
                    send(list, 0x1A1, at, 0)
                );
            }
            println!("  {}", send(list, 0x182, 1, 0));
            println!("  {}", send(list, 0x184, 0, 0));
            if strings {
                send_text(list, 0x180, 0, "último");
            }
            DestroyWindow(list);
        }

        println!("sin elegir");
        let list = create_in(parent, "ListBox", NOTIFY | NO_SELECTION, area, 9);
        send_text(list, 0x180, 0, "uno");
        println!("{}", send(list, 0x186, 0, 0));
        send(list, 0x201, 1, point(5, 5));
        send(list, 0x202, 1, point(5, 5));
        list_state(list);
        let text = c"desde A";
        println!(
            "{}",
            SendMessageA(list, 0x180, 0, text.as_ptr() as u64) as i32
        );
        let mut narrow = [9u8; 20];
        println!(
            "{} {} {narrow:?}",
            SendMessageA(list, 0x18A, 1, 0) as i32,
            SendMessageA(list, 0x189, 1, narrow.as_mut_ptr() as u64) as i32
        );
        println!("{narrow:?}");
        LOGGING.set(false);
        DestroyWindow(parent);
    }
}

// Desplegables.

/// `COMBOBOXINFO`.
#[repr(C)]
#[derive(Default)]
struct ComboInfo {
    size: u32,
    item: Rect,
    button: Rect,
    state: u32,
    combo: Handle,
    text: Handle,
    list: Handle,
}

unsafe fn combo_state(combo: Handle) {
    unsafe {
        let mut text = [0u16; 40];
        let count = GetWindowTextW(combo, text.as_mut_ptr(), 40);
        println!(
            "  {} {:?} abierto {} primero {}",
            send(combo, 0x147, 0, 0),
            String::from_utf16_lossy(&text[..count as usize]),
            send(combo, 0x157, 0, 0),
            send(combo, 0x15B, 0, 0)
        );
    }
}

/// Rectangle of a window as seen from another.
unsafe fn place_in(window: Handle, base: Handle) -> Rect {
    let mut area = Rect::default();
    unsafe {
        GetWindowRect(window, &mut area);
        MapWindowPoints(0, base, &mut area, 2);
    }
    area
}

const DROP_LIST: u32 = 3;

unsafe fn combos() {
    unsafe {
        println!("desplegables");
        let parent = create("madre", "", POPUP, [-4000, -3000, 400, 300], 0, 0);
        LOGGING.set(true);
        let style = DROP_LIST | VERTICAL_SCROLL;
        let combo = create_in(parent, "ComboBox", style, [10, 10, 120, 100], 5);
        let mut area = Rect::default();
        GetClientRect(combo, &mut area);
        println!("{:?} {area:?}", place_in(combo, parent));
        let info = |combo: Handle| {
            let mut info = ComboInfo {
                size: size_of::<ComboInfo>() as u32,
                ..ComboInfo::default()
            };
            let found = GetComboBoxInfo(combo, &mut info);
            println!(
                "{found} {:?} {:?} {:#x} {} {} {}",
                info.item,
                info.button,
                info.state,
                info.combo == combo,
                info.text != 0 && info.text != combo,
                info.list != 0
            );
            info.list
        };
        info(combo);
        println!(
            "{:#x} {:#x}",
            send(combo, 0x87, 0, 0),
            send(combo, 0x154, 0, 0)
        );
        println!("{}", send(combo, 0x154, -1, 0));
        combo_state(combo);
        for text in ["pera", "manzana", "uva", "melón", "mango"] {
            println!("  {text:?}: {}", send_text(combo, 0x143, 0, text));
        }
        println!("{}", send_text(combo, 0x14A, 1, "kiwi"));
        println!("{}", send_text(combo, 0x14A, 90, "lejos"));
        combo_state(combo);
        for (message, w, l) in [
            (0x146, 0, 0),
            (0x14E, 2, 0),
            (0x147, 0, 0),
            (0x14E, 90, 0),
            (0x147, 0, 0),
            (0x14E, -1, 0),
            (0x14E, 3, 0),
            (0x151, 1, 55),
            (0x150, 1, 0),
            (0x150, 90, 0),
            (0x149, 1, 0),
            (0x149, 90, 0),
            (0x148, 90, 0),
            (0x144, 90, 0),
            (0x144, 1, 0),
            (0x147, 0, 0),
            (0x140, 0, 0),
            (0x142, 0, 0),
            (0x141, 5, 0),
            (0x15C, 2, 0),
            (0x15B, 0, 0),
            (0x155, 0, 0),
            (0x156, 0, 0),
            (0x155, 1, 0),
            (0x156, 0, 0),
            (0x15D, 0, 0),
            (0x15E, 200, 0),
            (0x15D, 0, 0),
            (0x15F, 0, 0),
            (0x160, 200, 0),
            (0x15F, 0, 0),
            (0x160, 20, 0),
            (0x15F, 0, 0),
            (0x153, 0, 18),
            (0x154, 0, 0),
            (0x153, -1, 20),
            (0x154, -1, 0),
            (0x153, 0, 15),
            (0x153, -1, 15),
            (0x161, 50, 100),
            (0x154, 90, 0),
        ] {
            println!("  {message:#x} {w} {l}: {}", send(combo, message, w, l));
        }
        for (start, text) in [(-1, "m"), (1, "m"), (-1, "mango"), (-1, "zz"), (-1, "")] {
            println!(
                "  {start} {text:?}: {} {} {}",
                send_text(combo, 0x14C, start, text),
                send_text(combo, 0x158, start, text),
                send_text(combo, 0x14D, start, text)
            );
            combo_state(combo);
        }
        println!("{}", send_text(combo, 0x0C, 0, "texto"));
        combo_state(combo);
        println!("teclas de un desplegable");
        send(combo, 0x14E, -1, 0);
        SetFocus(combo);
        for key in [
            0x28, 0x28, 0x26, 0x26, 0x23, 0x28, 0x24, 0x22, 0x21, 0x27, 0x25, 0x0D, 0x1B,
        ] {
            send(combo, KEY_DOWN, key, 0);
            println!("  {key:#x}");
            combo_state(combo);
        }
        for letter in "mmu".chars() {
            send(combo, 0x102, letter as i64, 0);
            println!("  {letter}");
            combo_state(combo);
        }
        SetFocus(0);
        println!("{}", send(combo, 0x14B, 0, 0));
        combo_state(combo);
        DestroyWindow(combo);

        println!("ordenado");
        let combo = create_in(parent, "ComboBox", DROP_LIST | 0x100, [10, 10, 120, 100], 6);
        for text in ["b", "a", "c"] {
            println!("  {}", send_text(combo, 0x143, 0, text));
        }
        info(combo);
        MoveWindow(combo, 20, 20, 90, 300, 1);
        println!("{:?}", place_in(combo, parent));
        info(combo);
        DestroyWindow(combo);

        println!("dibujado por el programa");
        for style in [FIXED, VARIABLE, FIXED | 0x200] {
            println!("{style:#x}");
            let style = style | DROP_LIST;
            let combo = create_in(parent, "ComboBox", style, [10, 10, 120, 100], 7);
            println!("{:?}", place_in(combo, parent));
            for data in [30, 10, 20] {
                if style & 0x200 == 0 {
                    println!("  {}", send(combo, 0x143, 0, data));
                } else {
                    println!("  {}", send_text(combo, 0x143, 0, "texto"));
                }
            }
            for at in [-1, 0, 1, 2] {
                println!("  {at}: {}", send(combo, 0x154, at, 0));
            }
            println!("  {}", send(combo, 0x144, 1, 0));
            DestroyWindow(combo);
        }
        LOGGING.set(false);
        DestroyWindow(parent);
    }
}

// Text boxes.

const MULTILINE: u32 = 0x4;
const AUTO_VERTICAL: u32 = 0x40;
const AUTO_HORIZONTAL: u32 = 0x80;

/// Text and selection of a box.
unsafe fn edit_state(edit: Handle) {
    unsafe {
        let mut text = [0u16; 200];
        let count = GetWindowTextW(edit, text.as_mut_ptr(), 200);
        let (mut start, mut end) = (0u32, 0u32);
        send(edit, 0xB0, &raw mut start as i64, &raw mut end as i64);
        println!(
            "  {:?} {start}..{end} cambiado {} deshacer {}",
            String::from_utf16_lossy(&text[..count as usize]),
            send(edit, 0xB8, 0, 0),
            send(edit, 0xC6, 0, 0)
        );
    }
}

/// Does something with a box and says how it ends up.
unsafe fn edit_do(edit: Handle, what: &str, message: u32, w: i64, l: i64) {
    unsafe {
        println!("{what}: {}", send(edit, message, w, l));
        edit_state(edit);
    }
}

unsafe fn type_text(edit: Handle, text: &str) {
    for unit in text.encode_utf16() {
        unsafe { send(edit, 0x102, unit as i64, 0) };
    }
    println!("escribir {text:?}");
    unsafe { edit_state(edit) };
}

unsafe fn combos_with_text(parent: Handle) {
    unsafe {
        for kind in [2, 1] {
            println!("desplegable con texto {kind}");
            let style = kind | VERTICAL_SCROLL | 0x40;
            let combo = create_in(parent, "ComboBox", style, [10, 10, 120, 100], 14);
            for at in 0..9 {
                send_text(combo, 0x143, 0, &format!("elemento {at}"));
            }
            let mut info = ComboInfo {
                size: size_of::<ComboInfo>() as u32,
                ..ComboInfo::default()
            };
            GetComboBoxInfo(combo, &mut info);
            let edit = info.text;
            println!("{:?} {:?} {:#x}", info.item, info.button, info.state);
            println!("{:?} {:?}", place_in(combo, parent), place_in(edit, combo));
            println!(
                "{:#x} {}",
                send(combo, 0x87, 0, 0),
                GetWindowLongPtrW(edit, -12)
            );
            // The chosen item, the text, whether it is open and the text selection.
            let show = |what: &str| {
                let mut text = [0u16; 40];
                let count = GetWindowTextW(combo, text.as_mut_ptr(), 40);
                println!(
                    "{what}: {} {:?} {} {:#x}",
                    send(combo, 0x147, 0, 0),
                    String::from_utf16_lossy(&text[..count as usize]),
                    send(combo, 0x157, 0, 0),
                    send(combo, 0x140, 0, 0)
                );
            };
            for (message, w, l) in [
                (0x14E, 2, 0),
                (0x142, 0, point(1, 3)),
                (0x142, 0, point(0, -1)),
                (0x141, 20, 0),
                (0x14E, -1, 0),
            ] {
                println!("{message:#x} {w}: {}", send(combo, message, w, l));
                show("queda");
            }
            SetFocus(combo);
            println!("{}", GetFocus() == edit);
            for letter in "el".chars() {
                send(edit, 0x102, letter as i64, 0);
            }
            show("escrito");
            for key in [0x28, 0x28, 0x26, 0x23] {
                send(edit, KEY_DOWN, key, 0);
                show(&format!("{key:#x}"));
            }
            println!("{}", send_text(combo, 0x0C, 0, "elemento 5"));
            show("texto");
            println!("{}", send_text(combo, 0x14D, -1, "elemento 7"));
            show("buscado");
            println!("{}", send(combo, 0x144, 7, 0));
            show("borrado");
            println!("{}", send(combo, 0x14B, 0, 0));
            show("vacío");
            SetFocus(0);
            DestroyWindow(combo);
        }
    }
}

unsafe fn edits() {
    unsafe {
        println!("cuadros de texto");
        let parent = create("madre", "", POPUP, [-4000, -3000, 400, 300], 0, 0);
        LOGGING.set(true);
        let edit = create_in(
            parent,
            "Edit",
            BORDER | AUTO_HORIZONTAL,
            [10, 10, 120, 23],
            8,
        );
        println!(
            "{:#x} {:#x}",
            send(edit, 0x87, 0, 0),
            send(edit, 0xD5, 0, 0)
        );
        edit_state(edit);
        SetFocus(edit);
        type_text(edit, "hola qué tal");
        for (what, message, w, l) in [
            ("deshacer", 0xC7, 0, 0),
            ("deshacer", 0xC7, 0, 0),
            ("elegir", 0xB1, 5, 8),
            ("todo", 0xB1, 0, -1),
            ("nada", 0xB1, -1, 0),
            ("al revés", 0xB1, 8, 5),
            ("de más", 0xB1, 9, 500),
            ("sin cambios", 0xB9, 0, 0),
            ("olvidar", 0xCD, 0, 0),
            ("deshacer", 0xC7, 0, 0),
            ("límite", 0xD5, 0, 0),
            ("elegir", 0xB1, 5, 8),
            ("borrar", 0x303, 0, 0),
            ("deshacer", 0x304, 0, 0),
        ] {
            edit_do(edit, what, message, w, l);
        }
        for (undo, text) in [(1, "nuevo"), (0, ""), (0, "x\r\ny"), (1, "z")] {
            println!("cambiar {}", send_text(edit, 0xC2, undo, text));
            edit_state(edit);
        }
        println!(
            "texto {}",
            send_text(edit, 0x0C, 0, "uno dos  tres, cuatro")
        );
        edit_state(edit);
        println!("teclas de un cuadro");
        send(edit, 0xB1, 6, 6);
        for key in [
            0x25, 0x27, 0x26, 0x28, 0x24, 0x23, 0x25, 0x2E, 0x2E, 0x24, 0x2E, 0x21, 0x22,
        ] {
            edit_do(edit, &format!("{key:#x}"), KEY_DOWN, key, 0);
        }
        send(edit, 0xB1, 4, 7);
        edit_do(edit, "izquierda", KEY_DOWN, 0x25, 0);
        send(edit, 0xB1, 4, 7);
        edit_do(edit, "derecha", KEY_DOWN, 0x27, 0);
        send(edit, 0xB1, 4, 7);
        type_text(edit, "D");
        type_text(edit, "\u{8}\u{8}");
        type_text(edit, "\r\t\u{1b}");
        println!("límites");
        edit_do(edit, "límite", 0xC5, 6, 0);
        println!("{}", send(edit, 0xD5, 0, 0));
        send_text(edit, 0x0C, 0, "12345");
        send(edit, 0xB1, 5, 5);
        type_text(edit, "678");
        println!("{}", send_text(edit, 0xC2, 1, "abc"));
        send_text(edit, 0x0C, 0, "1234");
        send(edit, 0xB1, 4, 4);
        println!("{}", send_text(edit, 0xC2, 1, "abc"));
        edit_state(edit);
        edit_do(edit, "sin límite", 0xC5, 0, 0);
        println!("{}", send(edit, 0xD5, 0, 0));
        println!("de una línea");
        for (message, w, l) in [
            (0xBA, 0, 0),
            (0xBB, 0, 0),
            (0xBB, 1, 0),
            (0xBB, -1, 0),
            (0xC1, 0, 0),
            (0xC1, -1, 0),
            (0xC9, 2, 0),
            (0xCE, 0, 0),
            (0xB6, 0, 1),
            (0xB5, 0, 0),
            (0xB7, 0, 0),
            (0xD2, 0, 0),
            (0xC8, 1, 0),
        ] {
            println!("  {message:#x} {w} {l}: {:#x}", send(edit, message, w, l));
        }
        edit_do(edit, "solo leer", 0xCF, 1, 0);
        println!("{:#x}", GetWindowLongPtrW(edit, -16) as u32 & 0xFFFF);
        type_text(edit, "no");
        println!("{}", send_text(edit, 0xC2, 1, "sí"));
        edit_state(edit);
        edit_do(edit, "suprimir", KEY_DOWN, 0x2E, 0);
        SetFocus(0);
        DestroyWindow(edit);

        println!("tipos de cuadro");
        for (style, text) in [
            (0x2000, "a1-2,3"),
            (0x8, "MaYúñ"),
            (0x10, "MaYúñ"),
            (0x20, "clave"),
            (0x800, "leer"),
        ] {
            let edit = create_in(
                parent,
                "Edit",
                style | AUTO_HORIZONTAL,
                [10, 10, 120, 20],
                9,
            );
            println!("{style:#x} con marcas {}", send(edit, 0xD2, 0, 0) != 0);
            println!("{}", send_text(edit, 0x0C, 0, text));
            edit_state(edit);
            send(edit, 0xB1, 0, 0);
            type_text(edit, text);
            println!("{}", send_text(edit, 0xC2, 0, text));
            edit_state(edit);
            DestroyWindow(edit);
        }

        println!("varias líneas");
        let style = MULTILINE | AUTO_VERTICAL | VERTICAL_SCROLL | BORDER;
        let edit = create_in(
            parent,
            "Edit",
            style | AUTO_HORIZONTAL,
            [10, 10, 120, 80],
            10,
        );
        println!(
            "{:#x} {:#x}",
            send(edit, 0x87, 0, 0),
            send(edit, 0xD5, 0, 0)
        );
        send_text(
            edit,
            0x0C,
            0,
            "primera\r\nsegunda línea\r\n\r\ncuarta\r\n5\r\n6\r\n7\r\n8",
        );
        edit_state(edit);
        let lines = |edit: Handle| {
            let count = send(edit, 0xBA, 0, 0) as i64;
            println!("  {count} primera {}", send(edit, 0xCE, 0, 0));
            for line in 0..count {
                let start = send(edit, 0xBB, line, 0) as i64;
                let mut text = [0u16; 60];
                text[0] = 60;
                let read = send(edit, 0xC4, line, text.as_mut_ptr() as i64);
                println!(
                    "  {line}: {start} {} {read} {:?}",
                    send(edit, 0xC1, start, 0),
                    String::from_utf16_lossy(&text[..read as usize])
                );
            }
        };
        lines(edit);
        for (message, w, l) in [
            (0xBB, 90, 0),
            (0xBB, -1, 0),
            (0xC1, 900, 0),
            (0xC1, -1, 0),
            (0xC9, 0, 0),
            (0xC9, 8, 0),
            (0xC9, 9, 0),
            (0xC9, 900, 0),
            (0xC9, -1, 0),
        ] {
            println!("  {message:#x} {w}: {}", send(edit, message, w, l));
        }
        SetFocus(edit);
        send(edit, 0xB1, 12, 12);
        for key in [
            0x26, 0x28, 0x28, 0x28, 0x23, 0x26, 0x24, 0x27, 0x25, 0x25, 0x22, 0x21,
        ] {
            edit_do(edit, &format!("{key:#x}"), KEY_DOWN, key, 0);
        }
        for (message, w, l) in [
            (0xB6, 0, 2),
            (0xCE, 0, 0),
            (0xB6, 0, -9),
            (0xCE, 0, 0),
            (0xB6, 0, 90),
            (0xCE, 0, 0),
            (0xB5, 0, 0),
            (0xB5, 1, 0),
            (0xB5, 2, 0),
            (0xB5, 3, 0),
            (0xCE, 0, 0),
            (0xB6, 0, -9),
        ] {
            println!("  {message:#x} {w} {l}: {:#x}", send(edit, message, w, l));
        }
        send(edit, 0xB1, 9, 9);
        type_text(edit, "\r");
        type_text(edit, "\u{8}");
        type_text(edit, "\n");
        send(edit, 0xB1, 8, 8);
        edit_do(edit, "suprimir", KEY_DOWN, 0x2E, 0);
        edit_do(edit, "suprimir", KEY_DOWN, 0x2E, 0);
        edit_do(edit, "deshacer", 0xC7, 0, 0);
        println!("{}", send_text(edit, 0xC2, 1, "a\r\nb"));
        lines(edit);
        send(edit, 0xB1, 3, 12);
        println!("{}", send(edit, 0xC1, -1, 0));
        println!("{}", send(edit, 0xBB, -1, 0));
        SetFocus(0);
        DestroyWindow(edit);

        println!("con ajuste");
        let edit = create_in(parent, "Edit", style, [10, 10, 120, 80], 11);
        send_text(edit, 0x0C, 0, "aaaa bbbb cccc dddd eeee ffff gggg\r\nxx");
        println!("{}", send(edit, 0xBA, 0, 0) > 2);
        println!("{}", send(edit, 0xC1, 36, 0) == send(edit, 0xBA, 0, 0) - 1);
        println!("{}", send(edit, 0xC8, 1, 0));
        let count = send(edit, 0x0E, 0, 0);
        println!("{}", count > 38);
        println!("{}", send(edit, 0xC8, 0, 0));
        println!("{}", send(edit, 0x0E, 0, 0));
        DestroyWindow(edit);

        println!("márgenes");
        for (style, height) in [(0, 23), (0, 18), (MULTILINE, 80)] {
            let class = wide("Edit");
            let text = wide("a");
            let style = 0x5000_0000 | style;
            let (edge, none) = (0x200, null());
            let edit = CreateWindowExW(
                edge,
                class.as_ptr(),
                text.as_ptr(),
                style,
                0,
                0,
                120,
                height,
                parent,
                12,
                0,
                none,
            );
            send(edit, 0x30, font() as i64, 0);
            let area = || {
                let mut area = Rect::default();
                send(edit, 0xB2, 0, &raw mut area as i64);
                println!("  {area:?} {:#x}", send(edit, 0xD4, 0, 0));
            };
            area();
            send(edit, 0xD3, 3, 5 | 7 << 16);
            area();
            let new = Rect {
                left: 10,
                top: 5,
                right: 90,
                bottom: 60,
            };
            send(edit, 0xB3, 0, &raw const new as i64);
            area();
            send(edit, 0xB3, 0, 0);
            area();
            DestroyWindow(edit);
        }

        println!("deshacer por partes");
        let edit = create_in(parent, "Edit", AUTO_HORIZONTAL, [10, 10, 200, 23], 13);
        LOGGING.set(false);
        for (first, last, text) in [
            // In the middle, Windows goes back to the beginning and here it stays in place.
            (0, 0, "123"),
            (3, 3, "12\u{8}"),
            (3, 3, "12\u{8}\u{8}\u{8}"),
            (2, 4, "1"),
            (0, 6, "\u{8}"),
        ] {
            send_text(edit, 0x0C, 0, "abcdef");
            send(edit, 0xB1, first, last);
            type_text(edit, text);
            edit_do(edit, "deshacer", 0xC7, 0, 0);
            edit_do(edit, "deshacer", 0xC7, 0, 0);
        }
        println!("ratón");
        send_text(edit, 0x0C, 0, "uno dos  tres, cuatro");
        SetFocus(edit);
        let x = send(edit, 0xD6, 5, 0) & 0xFFFF;
        for (message, x) in [
            (0x201, x),
            (0x200, 2),
            (0x202, 2),
            (0x203, x),
            (0x202, x),
            (0x201, x),
            (0x202, x),
        ] {
            edit_do(edit, "ratón", message, 1, point(x, 8));
        }
        println!("{:#x}", send(edit, 0xD7, 0, point(500, 8)));
        println!("{:#x}", send(edit, 0xD6, 500, 0));
        SetFocus(0);
        DestroyWindow(edit);
        LOGGING.set(true);
        combos_with_text(parent);
        LOGGING.set(false);
        DestroyWindow(parent);
    }
}

// Classes of the program with the name of a control.

unsafe extern "system" fn own_procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    match message {
        0x87 => 1234, // WM_GETDLGCODE
        // SAFETY: it is the data that Windows sends.
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

/// The text of a box seen as the memory block it is in, which is how editors change it to avoid
/// copying it.
unsafe fn edit_blocks() {
    const GET_BLOCK: u32 = 0xBD;
    const SET_BLOCK: u32 = 0xBC;
    const MOVABLE: u32 = 2;
    unsafe fn read(block: Handle) -> String {
        unsafe {
            let start = LocalLock(block);
            if start.is_null() {
                return "nada".into();
            }
            let length = (0..).take_while(|&at| *start.add(at) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
            LocalUnlock(block);
            text
        }
    }
    unsafe fn block(text: &str) -> Handle {
        unsafe {
            let text = wide(text);
            let block = LocalAlloc(MOVABLE, text.len() * 2);
            LocalLock(block).copy_from_nonoverlapping(text.as_ptr(), text.len());
            LocalUnlock(block);
            block
        }
    }
    unsafe {
        println!("el texto como bloque");
        let parent = create("madre", "", POPUP, [-4000, -3000, 400, 300], 0, 0);
        LOGGING.set(true);
        let style = MULTILINE | AUTO_VERTICAL | VERTICAL_SCROLL | BORDER | AUTO_HORIZONTAL;
        let edit = create_in(parent, "Edit", style, [10, 10, 120, 80], 13);
        println!("vacío {:?}", read(SendMessageW(edit, GET_BLOCK, 0, 0)));
        send_text(edit, 0x0C, 0, "uno\r\ndos");
        send(edit, 0xC5, 12, 0);
        send(edit, 0xB1, 3, 3);
        send_text(edit, 0xC2, 1, "!");
        edit_state(edit);
        let old = SendMessageW(edit, GET_BLOCK, 0, 0);
        println!("leído {:?}", read(old));

        println!("cambiado");
        let new = block("un texto\r\nmás largo\r\nque el límite");
        println!("{}", SendMessageW(edit, SET_BLOCK, new, 0));
        println!("{}", LocalFree(old));
        edit_state(edit);
        println!("{} líneas", send(edit, 0xBA, 0, 0));
        println!("límite {}", send(edit, 0xD5, 0, 0));
        println!(
            "es el mismo: {}",
            SendMessageW(edit, GET_BLOCK, 0, 0) == new
        );
        send(edit, 0xC5, 0, 0);
        send(edit, 0xB1, 2, 2);
        type_text(edit, "a");
        println!("escrito {:?}", read(SendMessageW(edit, GET_BLOCK, 0, 0)));

        println!("cambiado por dentro");
        let same = SendMessageW(edit, GET_BLOCK, 0, 0);
        *LocalLock(same) = u16::from(b'U');
        LocalUnlock(same);
        SendMessageW(edit, SET_BLOCK, same, 0);
        edit_state(edit);
        SetFocus(0);
        DestroyWindow(edit);

        println!("de una línea");
        let edit = create_in(parent, "Edit", AUTO_HORIZONTAL, [10, 10, 120, 23], 14);
        send_text(edit, 0x0C, 0, "corto");
        println!("{}", SendMessageW(edit, GET_BLOCK, 0, 0));
        let new = block("otro");
        println!("{}", SendMessageW(edit, SET_BLOCK, new, 0));
        edit_state(edit);
        LocalFree(new);
        DestroyWindow(edit);
    }
}

unsafe fn own_classes() {
    println!("clases propias");
    unsafe {
        let parent = create("madre", "", POPUP, [-4000, -3000, 400, 300], 0, 0);
        let instance = GetModuleHandleW(null());
        let name = wide("edit");
        let class = Class {
            style: 0,
            procedure: Some(own_procedure),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: 0,
            cursor: 0,
            background: 0,
            menu: null(),
            name: name.as_ptr(),
        };
        let code = |step: &str| {
            let edit = create("Edit", "", CHILD, [0, 0, 50, 20], parent, 1);
            println!("  {step}: {}", send(edit, 0x87, 0, 0));
            DestroyWindow(edit);
        };
        code("antes");
        let inside = |step: &str| {
            let style = CHILD | 2 | 0x40;
            let combo = create("ComboBox", "", style, [0, 0, 90, 90], parent, 2);
            send_text(combo, 0x0C, 0, "hola");
            send(combo, 0x142, 0, 2 << 16 | 1);
            let chosen = send(combo, 0x140, 0, 0);
            println!("  desplegable {step}: {chosen:#x}");
            DestroyWindow(combo);
        };
        inside("antes");
        println!("  registrar: {}", RegisterClassW(&class) != 0);
        SetLastError(0);
        println!("  otra vez: {} {}", RegisterClassW(&class), error());
        code("después");
        inside("después");
        println!("  quitar: {}", UnregisterClassW(name.as_ptr(), instance));
        code("al final");
        DestroyWindow(parent);
    }
}

// A dialog with all the controls, to see them together.

const EDIT: u16 = 0x81;
const LIST: u16 = 0x83;
const BAR: u16 = 0x84;
const COMBO: u16 = 0x85;

const COLORS: [(&str, u32); 6] = [
    ("Rojo", 0x23_11E8),
    ("Verde", 0x10_7C10),
    ("Azul", 0xD7_7800),
    ("Amarillo", 0x00_B9FF),
    ("Morado", 0x98_1774),
    ("Gris", 0x76_7676),
];

fn full_dialog() -> Template {
    const OWN: u32 = BORDER | TAB;
    // With a dialog frame, a system menu and in the middle of the screen.
    let style = 0x8000_0000 | CAPTION | 0x8_0000 | 0x880;
    let place = [0, 0, 300, 196];
    let mut new = Template::new(true, style, place, "Todos los controles", 26);
    let mut add =
        |class, title: &str, style, place, id| new.control(class, title, style, place, id);
    add(STATIC, "&Nombre:", 0, [7, 9, 38, 8], 100);
    add(EDIT, "", OWN | AUTO_HORIZONTAL, [48, 7, 94, 14], 200);
    add(STATIC, "Clav&e:", 0, [7, 27, 38, 8], 101);
    add(
        EDIT,
        "",
        OWN | AUTO_HORIZONTAL | 0x20,
        [48, 25, 94, 14],
        201,
    );
    add(STATIC, "&Ciudad:", 0, [7, 45, 38, 8], 102);
    let list = VERTICAL_SCROLL | TAB;
    add(COMBO, "", list | DROP_LIST, [48, 43, 94, 80], 202);
    add(STATIC, "&Letra:", 0, [7, 63, 38, 8], 103);
    add(COMBO, "", list | 2 | 0x40, [48, 61, 94, 80], 203);
    add(STATIC, "&Frutas:", 0, [154, 7, 60, 8], 104);
    let fruits = OWN | VERTICAL_SCROLL | NOTIFY | EXTENDED;
    add(LIST, "", fruits, [154, 17, 65, 58], 204);
    add(STATIC, "C&olor:", 0, [228, 7, 60, 8], 105);
    let colors = OWN | VERTICAL_SCROLL | NOTIFY | FIXED | STRINGS;
    add(LIST, "", colors, [228, 17, 65, 58], 205);
    add(STATIC, "No&tas:", 0, [7, 82, 60, 8], 106);
    let notes = OWN | MULTILINE | AUTO_VERTICAL | VERTICAL_SCROLL | 0x1000;
    add(EDIT, "", notes, [7, 92, 135, 44], 206);
    add(STATIC, "&Hora:", 0, [154, 82, 60, 8], 107);
    add(COMBO, "", list | 1 | 0x40, [154, 92, 65, 44], 207);
    add(BUTTON, "Opciones", 7, [228, 80, 65, 56], 108);
    add(BUTTON, "&Uno", 9 | TAB | GROUP, [234, 91, 54, 10], 209);
    add(BUTTON, "&Dos", 9, [234, 104, 54, 10], 210);
    add(BUTTON, "Ca&silla", 3 | TAB | GROUP, [234, 119, 54, 10], 211);
    add(BAR, "", 0, [7, 145, 286, 10], 208);
    add(BUTTON, "&Apagado", TAB | 0x0800_0000, [7, 175, 50, 14], 212);
    add(BUTTON, "Aceptar", 1 | TAB, [187, 175, 50, 14], 1);
    add(BUTTON, "Cancelar", TAB, [243, 175, 50, 14], 2);
    add(
        EDIT,
        "Desactivado",
        BORDER | 0x0800_0000,
        [64, 175, 60, 14],
        213,
    );
    add(EDIT, "Solo leer", OWN | 0x800, [7, 159, 135, 12], 214);
    new
}

/// `DRAWITEMSTRUCT`.
#[repr(C)]
struct DrawItem {
    kind: u32,
    control: u32,
    item: u32,
    action: u32,
    state: u32,
    window: Handle,
    context: Handle,
    area: Rect,
    data: u64,
}

/// A color and its name.
unsafe fn draw_color(draw: &DrawItem) {
    let Some(&(name, color)) = COLORS.get(draw.item as usize) else {
        return;
    };
    let selected = draw.state & 1 != 0;
    let (back, front) = match selected {
        true => (0xD7_7800, 0xFF_FFFF),
        false => (0xFF_FFFF, 0),
    };
    let area = draw.area;
    let mark = Rect {
        left: area.left + 3,
        top: area.top + 3,
        right: area.left + 17,
        bottom: area.bottom - 3,
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    unsafe {
        for (area, color) in [(area, back), (mark, color)] {
            let brush = CreateSolidBrush(color);
            FillRect(draw.context, &area, brush);
            DeleteObject(brush);
        }
        SetTextColor(draw.context, front);
        SetBkMode(draw.context, 1);
        let (x, y) = (area.left + 22, area.top + 2);
        TextOutW(draw.context, x, y, name.as_ptr(), name.len() as i32);
    }
}

unsafe extern "system" fn full_procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    unsafe {
        let item = |id: i32| GetDlgItem(window, id);
        match message {
            0x110 => {
                let letters = ["Arial", "Consolas", "Selawik", "Segoe UI"];
                let cities = ["Madrid", "Málaga", "Murcia", "Vigo"];
                let fruits = [
                    "Manzana", "Pera", "Naranja", "Limón", "Uva", "Melón", "Kiwi", "Higo",
                ];
                let hours = ["9:00", "10:00", "11:00", "12:00"];
                let combos = [(202, cities), (203, letters), (207, hours)];
                for (id, texts) in combos {
                    for text in texts {
                        send_text(item(id), 0x143, 0, text);
                    }
                }
                for text in fruits {
                    send_text(item(204), 0x180, 0, text);
                }
                for (name, _) in COLORS {
                    send_text(item(205), 0x180, 0, name);
                }
                send(item(202), 0x14E, 0, 0);
                send(item(203), 0x14E, 3, 0);
                send(item(205), 0x186, 2, 0);
                send(item(207), 0x14E, 1, 0);
                send(item(209), 0xF1, 1, 0);
                send(item(211), 0xF1, 1, 0);
                SetScrollInfo(item(208), 2, &scroll_info(7, [0, 100, 25, 30]), 1);
                // Windows gives `WS_EX_CONTROLPARENT` to the ones that are not children.
                println!("estilo {:#x}", GetWindowLongPtrW(window, -20));
                println!("diálogo listo");
                return 1;
            }
            0x2C => {
                #[repr(C)]
                struct Measure {
                    ids: [u32; 4],
                    height: u32,
                }
                (*(l as *mut Measure)).height = 19;
                return 1;
            }
            0x2B => {
                draw_color(&*(l as *const DrawItem));
                return 1;
            }
            COMMAND if w >> 16 & 0xFFFF == 1 && w & 0xFFFF >= 200 => {
                println!("cambia {}", w & 0xFFFF);
            }
            COMMAND if w & 0xFFFF == 1 || w & 0xFFFF == 2 => {
                for id in [200, 201, 202, 203, 206, 207] {
                    let mut text = [0u16; 100];
                    let count = GetDlgItemTextW(window, id, text.as_mut_ptr(), 100);
                    let text = String::from_utf16_lossy(&text[..count as usize]);
                    println!("  {id}: {text:?}");
                }
                println!("  frutas {}", send(item(204), 0x190, 0, 0));
                println!("  color {}", send(item(205), 0x188, 0, 0));
                println!("  dos {}", send(item(210), 0xF0, 0, 0));
                EndDialog(window, (w & 0xFFFF) as i64);
            }
            _ => {}
        }
        0
    }
}

unsafe fn everything() -> i64 {
    let template = full_dialog().data();
    let template = template.as_ptr().cast();
    unsafe { DialogBoxIndirectParamW(0, template, 0, Some(full_procedure), 0) }
}

// What is seen.

/// Moves a bar according to what it asks and tells where it ends up.
unsafe fn scroll(window: Handle, bar: i32, w: u64) {
    unsafe {
        let mut info = scroll_info(ALL, [0; 4]);
        GetScrollInfo(window, bar, &mut info);
        let page = info.page as i32;
        let position = match w & 0xFFFF {
            0 => info.position - 1,
            1 => info.position + 1,
            2 => info.position - page,
            3 => info.position + page,
            4 | 5 => info.tracked,
            6 => info.minimum,
            7 => info.maximum,
            _ => {
                println!("barra {bar}: {}", info.position);
                return;
            }
        };
        info.mask = POSITION;
        info.position = position;
        SetScrollInfo(window, bar, &info, 1);
    }
}

unsafe extern "system" fn visible(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    unsafe {
        match message {
            0x114 | 0x115 if l != 0 => scroll(l, 2, w),
            0x114 | 0x115 => scroll(window, message as i32 & 1, w),
            COMMAND if [5, 0x300].contains(&(w >> 16 & 0xFFFF)) && w & 0xFFFF >= 10 => {
                let mut text = [0u16; 200];
                let count = GetWindowTextW(l as Handle, text.as_mut_ptr(), 200) as usize;
                let text = String::from_utf16_lossy(&text[..count]);
                println!("texto {}: {text:?}", w & 0xFFFF);
            }
            COMMAND if [5, 0x300].contains(&(w >> 16 & 0xFFFF)) && w & 0xFFFF >= 10 => {
                let mut text = [0u16; 200];
                let count = GetWindowTextW(l as Handle, text.as_mut_ptr(), 200) as usize;
                let text = String::from_utf16_lossy(&text[..count]);
                println!("texto {}: {text:?}", w & 0xFFFF);
            }
            COMMAND if w >> 16 & 0xFFFF == 1 && w & 0xFFFF >= 6 => {
                println!("desplegable {}: {}", w & 0xFFFF, send(l, 0x147, 0, 0));
            }
            COMMAND if w >> 16 & 0xFFFF == 1 => {
                println!("lista {}: {}", w & 0xFFFF, send(l, 0x188, 0, 0));
            }
            0x02 => {
                println!("destruida");
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

unsafe fn interactive() {
    unsafe {
        register("visible", visible, 16);
        let style = 0x00CF_0000 | VERTICAL_SCROLL | HORIZONTAL_SCROLL;
        let window = create("visible", "Controles", style, [50, 50, 600, 480], 0, 0);
        for bar in [0, 1] {
            SetScrollInfo(window, bar, &scroll_info(7, [0, 99, 20, 30]), 1);
        }
        let shown = CHILD | VISIBLE;
        let bar = create("ScrollBar", "", shown, [20, 20, 200, 17], window, 1);
        SetScrollInfo(bar, 2, &scroll_info(7, [0, 50, 10, 0]), 1);
        let bar = create(
            "ScrollBar",
            "",
            shown | 0x0800_0000,
            [20, 50, 200, 17],
            window,
            2,
        );
        SetScrollInfo(bar, 2, &scroll_info(7, [0, 50, 10, 0]), 1);
        let bars = VERTICAL_SCROLL | HORIZONTAL_SCROLL | BORDER;
        let simple = create_in(window, "ListBox", NOTIFY | bars, [20, 90, 150, 110], 3);
        let several = create_in(
            window,
            "ListBox",
            NOTIFY | EXTENDED | bars,
            [190, 90, 150, 110],
            4,
        );
        let off = create_in(
            window,
            "ListBox",
            0x0800_0000 | bars,
            [360, 90, 150, 110],
            5,
        );
        for at in 1..=20 {
            for list in [simple, several, off] {
                send_text(list, 0x180, 0, &format!("Elemento {at}"));
            }
        }
        send(simple, 0x186, 2, 0);
        send(off, 0x186, 1, 0);
        for at in [1, 3, 4] {
            send(several, 0x185, 1, at);
        }
        for (at, x) in [20, 190, 360].into_iter().enumerate() {
            let style = DROP_LIST | VERTICAL_SCROLL | if at == 2 { 0x0800_0000 } else { 0 };
            let combo = create_in(window, "ComboBox", style, [x, 215, 150, 130], 6 + at as u64);
            for number in 1..=9 {
                send_text(combo, 0x143, 0, &format!("Opción {number}"));
            }
            send(combo, 0x14E, at as i64, 0);
        }
        let edits = [
            ("Una línea", AUTO_HORIZONTAL, [20, 265, 150, 23]),
            ("secreto", AUTO_HORIZONTAL | 0x20, [190, 265, 150, 23]),
            ("Solo leer", AUTO_HORIZONTAL | 0x800, [360, 265, 150, 23]),
            (
                "Varias líneas\r\nque se ajustan solas al ancho del cuadro\r\n\tcon tabulador\r\n4\r\n5\r\n6",
                0x1000 | MULTILINE | VERTICAL_SCROLL,
                [20, 300, 230, 80],
            ),
            (
                "Desactivado",
                AUTO_HORIZONTAL | 0x0800_0000,
                [360, 300, 150, 23],
            ),
        ];
        for (at, (text, style, area)) in edits.into_iter().enumerate() {
            let edit = create_in(window, "Edit", style | BORDER, area, 10 + at as u64);
            send_text(edit, 0x0C, 0, text);
        }
        for (at, y) in [335, 365].into_iter().enumerate() {
            let style = 2 | VERTICAL_SCROLL | 0x40 | if at == 1 { 0x0800_0000 } else { 0 };
            let combo = create_in(
                window,
                "ComboBox",
                style,
                [360, y, 150, 130],
                20 + at as u64,
            );
            for text in ["Madrid", "Málaga", "Murcia", "Vigo"] {
                send_text(combo, 0x143, 0, text);
            }
            send_text(combo, 0x0C, 0, "Escribible");
        }
        ShowWindow(window, 5);
        UpdateWindow(window);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        println!("fin: {}", everything());
    }
}
