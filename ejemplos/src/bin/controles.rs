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
