//! Controles y diálogos. Con `comparar`, escribe cómo contestan y qué avisos mandan,
//! para compararlo con Windows sin que se vea nada en la pantalla. Sin nada, abre un
//! diálogo con todos los controles y cuenta lo que hace el usuario con él.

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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn GetModuleHandleW(name: *const u16) -> Handle;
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
    // SAFETY: solo lee un número.
    unsafe { GetLastError() }
}

thread_local! {
    static LOGGING: Cell<bool> = const { Cell::new(false) };
}

/// Escribe los avisos de los controles que contiene.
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
            _ => {}
        }
    }
    // SAFETY: son los datos que manda Windows.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn register(name: &str, procedure: Procedure, background: Handle) {
    let name = wide(name);
    // SAFETY: los punteros son válidos durante la llamada.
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
    // SAFETY: los punteros son válidos durante la llamada.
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
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        if std::env::args().nth(1).as_deref() == Some("comparar") {
            scroll_bars();
            scroll_control();
            dialogs();
        } else {
            interactive();
        }
    }
}

// Barras de desplazamiento.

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

/// Cómo está cada parte de una barra.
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

// Diálogos.

/// Una plantilla en memoria, normal o ampliada (`DLGTEMPLATEEX`).
struct Template {
    units: Vec<u16>,
    extended: bool,
}

/// Clases que en las plantillas van con un número.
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
        new.units.extend([0, 0]); // ni menú ni clase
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
        self.units.push(0); // sin datos
    }

    /// Alineada a cuatro bytes, como piden las funciones.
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

/// Un diálogo con dos grupos de botones redondos, casillas y dos botones.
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

/// Los recursos del programa: un diálogo con número y también con nombre. Suele
/// hacerlos un compilador aparte; aquí van a mano.
mod resources {
    std::arch::global_asm!(
        ".section .rsrc$01, \"dr\"",
        ".balign 4",
        "0:", // tipos: solo RT_DIALOG
        ".long 0, 0, 0",
        ".short 0, 1",
        ".long 5, 0x80000000 + (1f - 0b)",
        "1:", // nombres: PRUEBA y el 100, los dos para el mismo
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
    /// Lo que contesta la función del diálogo a los mensajes que no conoce.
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

/// Manda una tecla como las que recoge el bucle de mensajes.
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

// Lo que se ve.

/// Mueve una barra según lo que pide y cuenta dónde queda.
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
        ShowWindow(window, 5);
        UpdateWindow(window);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        println!("fin: {}", message.wparam);
    }
}
