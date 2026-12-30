//! Windows. With `compare`, it writes what the functions do and the messages that arrive, to
//! compare them with Windows without anything being seen on screen. With nothing, it opens an
//! ordinary window and accounts for what the user does with it.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::thread::JoinHandle;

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
#[derive(Clone, Copy, Default, Debug)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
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

#[repr(C)]
#[derive(Default)]
struct Paint {
    context: Handle,
    erase: i32,
    area: Rect,
    restore: i32,
    update: i32,
    reserved: [u8; 32],
}

/// `WINDOWPOS`.
#[repr(C)]
struct Position {
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
}

#[repr(C)]
#[derive(Default, Debug)]
struct Placement {
    size: u32,
    flags: u32,
    show: u32,
    minimized: Point,
    maximized: Point,
    normal: Rect,
}

#[repr(C)]
struct Accelerator {
    flags: u8,
    key: u16,
    command: u16,
}

#[link(name = "user32")]
unsafe extern "system" {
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
    fn ShowWindow(window: Handle, how: i32) -> i32;
    fn UpdateWindow(window: Handle) -> i32;
    fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    fn PeekMessageW(m: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> u64;
    fn PostMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> i32;
    fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    fn PostQuitMessage(code: i32);
    fn SetTimer(window: Handle, id: u64, milliseconds: u32, procedure: u64) -> u64;
    fn KillTimer(window: Handle, id: u64) -> i32;
    fn BeginPaint(window: Handle, paint: *mut Paint) -> Handle;
    fn EndPaint(window: Handle, paint: *const Paint) -> i32;
    fn InvalidateRect(window: Handle, area: *const Rect, erase: i32) -> i32;
    fn ValidateRect(window: Handle, area: *const Rect) -> i32;
    fn RedrawWindow(window: Handle, area: *const Rect, region: Handle, flags: u32) -> i32;
    fn GetUpdateRect(window: Handle, area: *mut Rect, erase: i32) -> i32;
    fn SetWindowPos(w: Handle, after: Handle, x: i32, y: i32, w: i32, h: i32, f: u32) -> i32;
    fn MoveWindow(window: Handle, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    fn SetLayeredWindowAttributes(window: Handle, key: u32, alpha: u8, flags: u32) -> i32;
    fn GetLayeredWindowAttributes(w: Handle, key: *mut u32, alpha: *mut u8, f: *mut u32) -> i32;
    fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    fn ClientToScreen(window: Handle, point: *mut Point) -> i32;
    fn MapWindowPoints(from: Handle, to: Handle, points: *mut Point, count: u32) -> i32;
    fn AdjustWindowRectEx(area: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    fn GetWindowLongPtrW(window: Handle, at: i32) -> i64;
    fn SetWindowLongPtrW(window: Handle, at: i32, value: i64) -> i64;
    fn SetWindowTextW(window: Handle, text: *const u16) -> i32;
    fn GetWindowTextW(window: Handle, text: *mut u16, capacity: i32) -> i32;
    fn GetClassNameW(window: Handle, text: *mut u16, capacity: i32) -> i32;
    fn GetWindowPlacement(window: Handle, placement: *mut Placement) -> i32;
    fn GetParent(window: Handle) -> Handle;
    fn SetParent(window: Handle, parent: Handle) -> Handle;
    fn GetWindow(window: Handle, which: u32) -> Handle;
    fn GetDlgItem(window: Handle, id: i32) -> Handle;
    fn IsChild(window: Handle, child: Handle) -> i32;
    fn IsWindow(window: Handle) -> i32;
    fn IsWindowVisible(window: Handle) -> i32;
    fn EnableWindow(window: Handle, enabled: i32) -> i32;
    fn FindWindowExW(parent: Handle, after: Handle, class: *const u16, t: *const u16) -> Handle;
    fn ChildWindowFromPoint(window: Handle, point: Point) -> Handle;
    fn SetPropW(window: Handle, name: *const u16, value: Handle) -> i32;
    fn GetPropW(window: Handle, name: *const u16) -> Handle;
    fn RemovePropW(window: Handle, name: *const u16) -> Handle;
    fn IntersectRect(target: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    fn UnionRect(target: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    fn SubtractRect(target: *mut Rect, a: *const Rect, b: *const Rect) -> i32;
    fn CreateMenu() -> Handle;
    fn CreatePopupMenu() -> Handle;
    fn DestroyMenu(menu: Handle) -> i32;
    fn AppendMenuW(menu: Handle, flags: u32, id: u64, text: *const u16) -> i32;
    fn InsertMenuW(menu: Handle, at: u32, flags: u32, id: u64, text: *const u16) -> i32;
    fn RemoveMenu(menu: Handle, item: u32, flags: u32) -> i32;
    fn CheckMenuItem(menu: Handle, item: u32, flags: u32) -> i32;
    fn EnableMenuItem(menu: Handle, item: u32, flags: u32) -> i32;
    fn GetMenuState(menu: Handle, item: u32, flags: u32) -> u32;
    fn GetMenuItemCount(menu: Handle) -> i32;
    fn GetMenuItemID(menu: Handle, at: i32) -> u32;
    fn GetSubMenu(menu: Handle, at: i32) -> Handle;
    fn GetMenuStringW(menu: Handle, item: u32, t: *mut u16, capacity: i32, flags: u32) -> i32;
    fn GetMenuItemInfoW(menu: Handle, item: u32, by_position: i32, info: *mut ItemInfo) -> i32;
    fn ModifyMenuW(menu: Handle, item: u32, flags: u32, id: u64, text: *const u16) -> i32;
    fn SetMenuItemInfoW(menu: Handle, item: u32, by_position: i32, info: *const ItemInfo) -> i32;
    fn SetMenu(window: Handle, menu: Handle) -> i32;
    fn TrackPopupMenu(m: Handle, f: u32, x: i32, y: i32, r: i32, w: Handle, a: u64) -> i32;
    fn CreateAcceleratorTableW(table: *const Accelerator, count: i32) -> Handle;
    fn DestroyAcceleratorTable(table: Handle) -> i32;
    fn TranslateAcceleratorW(window: Handle, table: Handle, message: *const Message) -> i32;
    fn MessageBoxW(owner: Handle, text: *const u16, title: *const u16, kind: u32) -> i32;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn GetSystemMetrics(which: i32) -> i32;
    fn FillRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
    fn SetCapture(window: Handle) -> Handle;
    fn ReleaseCapture() -> i32;
    fn GetFocus() -> Handle;
    fn IsDialogMessageW(window: Handle, message: *const Message) -> i32;
    fn CharUpperW(text: usize) -> usize;
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, context: Handle) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
    fn GetClipBox(context: Handle, area: *mut Rect) -> i32;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn TextOutW(context: Handle, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn Ellipse(context: Handle, l: i32, t: i32, r: i32, b: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(error: u32);
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

const OVERLAPPED_WINDOW: u32 = 0x00CF_0000;
const POPUP: u32 = 0x8000_0000;
const CHILD: u32 = 0x4000_0000;
const VISIBLE: u32 = 0x1000_0000;
const CLIP_CHILDREN: u32 = 0x0200_0000;
const TAB_STOP: u32 = 0x0001_0000;

const CREATE: u32 = 0x01;
const DESTROY: u32 = 0x02;
const PAINT: u32 = 0x0F;
const CLOSE: u32 = 0x10;
const KEY_DOWN: u32 = 0x100;
const CHAR: u32 = 0x102;
const COMMAND: u32 = 0x111;
const TIMER: u32 = 0x113;
const INIT_MENU_POPUP: u32 = 0x117;
const ENTER_MENU_LOOP: u32 = 0x211;
const EXIT_MENU_LOOP: u32 = 0x212;
const USER: u32 = 0x400;

/// The messages that are compared. Windows also sends some undocumented ones.
const NAMES: [(u32, &str); 30] = [
    (CREATE, "CREATE"),
    (DESTROY, "DESTROY"),
    (0x03, "MOVE"),
    (0x05, "SIZE"),
    (0x06, "ACTIVATE"),
    (0x07, "SETFOCUS"),
    (0x08, "KILLFOCUS"),
    (0x0A, "ENABLE"),
    (0x0C, "SETTEXT"),
    (0x0D, "GETTEXT"),
    (PAINT, "PAINT"),
    (CLOSE, "CLOSE"),
    (0x14, "ERASEBKGND"),
    (0x18, "SHOWWINDOW"),
    (0x1C, "ACTIVATEAPP"),
    (0x24, "GETMINMAXINFO"),
    (0x46, "WINDOWPOSCHANGING"),
    (0x47, "WINDOWPOSCHANGED"),
    (0x7C, "STYLECHANGING"),
    (0x7D, "STYLECHANGED"),
    (0x81, "NCCREATE"),
    (0x82, "NCDESTROY"),
    (0x83, "NCCALCSIZE"),
    (0x85, "NCPAINT"),
    (0x86, "NCACTIVATE"),
    (COMMAND, "COMMAND"),
    (TIMER, "TIMER"),
    (0x210, "PARENTNOTIFY"),
    (USER, "USER"),
    (USER + 1, "USER+1"),
];

static LOGGING: AtomicBool = AtomicBool::new(false);

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(1) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

fn low(value: u64) -> i32 {
    value as i16 as i32
}

fn high(value: u64) -> i32 {
    (value >> 16) as i16 as i32
}

/// Writes each message, with its data if they are not addresses.
unsafe extern "system" fn logger(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    let name = NAMES.iter().find(|name| name.0 == message);
    let depth = DEPTH.get();
    unsafe {
        if let (Some((_, name)), true) = (name, LOGGING.load(Relaxed)) {
            let data = match message {
                0x03 | 0x05 => format!("{w} {} {}", low(l), high(l)),
                0x46 | 0x47 => {
                    let p = &*(l as *const Position);
                    // Only the documented options.
                    format!(
                        "{} {} {} {} {:#x}",
                        p.x,
                        p.y,
                        p.width,
                        p.height,
                        p.flags & 0x7FF
                    )
                }
                0x83 => format!("{w} {:?}", *(l as *const Rect)),
                0x0C => format!("{w}"),
                0x07 | 0x08 | 0x14 | 0x24 | 0x85 | 0x81 | CREATE => String::new(),
                0x06 | 0x86 | 0x1C => format!("{w:#x}"),
                COMMAND | 0x210 => format!("{w:#x}"),
                0x7C | 0x7D => format!("{}", w as i32),
                0x0D => format!("{w}"),
                _ => format!("{w} {l}"),
            };
            println!("{:1$}{name} {data}", "", depth * 2);
        }
        DEPTH.set(depth + 1);
        let result = match message {
            PAINT if LOGGING.load(Relaxed) => {
                let mut paint = Paint::default();
                BeginPaint(window, &mut paint);
                println!(
                    "{:1$}pintar {2:?} {3}",
                    "",
                    depth * 2 + 2,
                    paint.area,
                    paint.erase
                );
                EndPaint(window, &paint);
                0
            }
            USER => w * 2 + l,
            _ => DefWindowProcW(window, message, w, l),
        };
        DEPTH.set(depth);
        result
    }
}

fn register(name: &str, procedure: Procedure, background: Handle) -> u16 {
    let name = wide(name);
    // SAFETY: the pointers are valid during the call.
    unsafe {
        RegisterClassW(&Class {
            style: 3,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 16,
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: LoadCursorW(0, 32512),
            background,
            menu: null(),
            name: name.as_ptr(),
        })
    }
}

fn create(class: &str, title: &str, style: u32, area: [i32; 4], parent: Handle, id: u64) -> Handle {
    let (class, title) = (wide(class), wide(title));
    let [x, y, w, h] = area;
    // SAFETY: the pointers are valid during the call.
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id,
            GetModuleHandleW(null()),
            null(),
        )
    }
}

fn error() -> u32 {
    // SAFETY: it only reads a number.
    unsafe { GetLastError() }
}

/// Handles whatever messages there are.
fn pump() -> u32 {
    let mut count = 0;
    let mut message = Message::default();
    // SAFETY: the pointers are valid.
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            if message.message == 0x12 {
                println!("  QUIT {}", message.wparam);
                continue;
            }
            count += NAMES.iter().any(|name| name.0 == message.message) as u32;
            DispatchMessageW(&message);
        }
    }
    count
}

fn areas(window: Handle) -> (Rect, Rect) {
    let (mut frame, mut client) = (Rect::default(), Rect::default());
    // SAFETY: the pointers are valid.
    unsafe {
        GetWindowRect(window, &mut frame);
        GetClientRect(window, &mut client);
    }
    (frame, client)
}

fn main() {
    // SAFETY: the pointers are valid during each call.
    unsafe {
        if std::env::args().nth(1).as_deref() == Some("compare") {
            rectangles();
            classes();
            messages();
            children();
            own_title();
            threads();
            children_of_threads();
            menus();
            repeated_items();
            changed_items();
        } else {
            interactive();
        }
    }
}

unsafe fn rectangles() {
    unsafe {
        for (style, menu, ex_style) in [
            (OVERLAPPED_WINDOW, 0, 0),
            (OVERLAPPED_WINDOW, 1, 0x100),
            (0x00C8_0000, 0, 0),
            (0x00C0_0000, 1, 0),
            (POPUP, 0, 0),
            (POPUP | 0x0080_0000, 0, 0),
            (POPUP | 0x0040_0000, 0, 0),
            (POPUP | 0x00C0_0000, 0, 1),
            (CHILD | 0x0080_0000, 0, 0x200),
            (OVERLAPPED_WINDOW, 0, 0x80),
        ] {
            let mut area = rect(0, 0, 100, 100);
            AdjustWindowRectEx(&mut area, style, menu, ex_style);
            println!("marco {style:#x} {menu} {ex_style:#x}: {area:?}");
        }
        let sizes = [59, 60, 61].map(|which| GetSystemMetrics(which));
        let screen = [0, 1, 0].map(|which| GetSystemMetrics(which));
        println!("de más: {:?}", [0, 1, 2].map(|at| sizes[at] - screen[at]));
        let (a, b) = (rect(0, 0, 10, 10), rect(5, 0, 20, 10));
        let mut area = Rect::default();
        println!("{} {area:?}", IntersectRect(&mut area, &a, &b));
        println!("{} {area:?}", UnionRect(&mut area, &a, &b));
        println!("{} {area:?}", SubtractRect(&mut area, &a, &b));
        println!(
            "{} {area:?}",
            IntersectRect(&mut area, &a, &rect(10, 0, 20, 5))
        );
        let metrics = [
            4, 5, 6, 7, 8, 11, 12, 13, 14, 15, 30, 31, 32, 33, 45, 46, 49, 50, 92,
        ];
        println!(
            "medidas: {:?}",
            metrics.map(|which| GetSystemMetrics(which))
        );
        println!(
            "{:x} {:x}",
            CharUpperW('ñ' as usize),
            CharUpperW('1' as usize)
        );
    }
}

unsafe fn classes() {
    unsafe {
        println!("clase: {}", register("prueba", logger, 6) != 0);
        println!("repetida: {} {}", register("PRUEBA", logger, 6), error());
        let window = create("no existe", "", 0, [0; 4], 0, 0);
        println!("sin clase: {window} {}", error());
        SetLastError(0);
        println!("falsa: {} {}", IsWindow(0x1234_5678), error());
        println!("falsa: {} {}", ShowWindow(0x1234_5678, 5), error());
        println!(
            "falsa: {} {}",
            SendMessageW(0x1234_5678, USER, 0, 0),
            error()
        );
    }
}

unsafe fn messages() {
    unsafe {
        LOGGING.store(true, Relaxed);
        println!("crear");
        // Off the screen, so that it is not seen on Windows.
        let area = [-4000, -3000, 300, 200];
        let window = create("prueba", "título", OVERLAPPED_WINDOW, area, 0, 0);
        println!("{:?}", areas(window));
        println!("enviar: {}", SendMessageW(window, USER, 5, 7));
        PostMessageW(window, USER, 1, 0);
        PostMessageW(window, USER + 1, 2, 0);
        PostMessageW(window, USER, 3, 0);
        let mut message = Message::default();
        println!(
            "mirar: {}",
            PeekMessageW(&mut message, window, USER + 1, USER + 1, 1)
        );
        println!("{:#x} {}", message.message, message.wparam);
        println!("atendidos: {}", pump());

        println!("textos");
        SetWindowTextW(window, wide("otro título").as_ptr());
        let mut text = [0; 32];
        let count = GetWindowTextW(window, text.as_mut_ptr(), 6);
        println!(
            "{count} {:?}",
            String::from_utf16_lossy(&text[..count as usize])
        );
        let count = GetClassNameW(window, text.as_mut_ptr(), 32);
        println!(
            "{count} {:?}",
            String::from_utf16_lossy(&text[..count as usize])
        );

        println!("datos");
        println!(
            "{} {}",
            SetWindowLongPtrW(window, -21, 77),
            GetWindowLongPtrW(window, -21)
        );
        println!(
            "{} {}",
            SetWindowLongPtrW(window, 8, 99),
            GetWindowLongPtrW(window, 8)
        );
        SetLastError(0);
        println!("{} {}", GetWindowLongPtrW(window, 12), error());
        println!(
            "{:#x} {:#x}",
            GetWindowLongPtrW(window, -16),
            GetWindowLongPtrW(window, -20)
        );
        let name = wide("propiedad");
        SetPropW(window, name.as_ptr(), 5);
        println!(
            "{} {}",
            GetPropW(window, name.as_ptr()),
            RemovePropW(window, name.as_ptr())
        );
        println!("{}", GetPropW(window, name.as_ptr()));

        println!("mover escondida");
        MoveWindow(window, -3900, -2900, 320, 200, 1);
        println!("solo mover");
        SetWindowPos(window, 0, 40, 50, 0, 0, 0x15);
        println!("nada");
        SetWindowPos(window, 0, 40, 50, 320, 200, 0x14);
        println!("cambiar el estilo");
        SetWindowLongPtrW(window, -16, 0x00C8_0000);
        SetWindowPos(window, 0, 0, 0, 0, 0, 0x37);
        println!("{:?}", areas(window));

        // Fully transparent: it is drawn, but is neither seen nor receives the mouse.
        println!("mostrar");
        SetWindowLongPtrW(window, -20, 0x0808_0120);
        SetLayeredWindowAttributes(window, 0, 0, 2);
        println!("{}", ShowWindow(window, 8));
        println!(
            "pendientes: {}",
            GetUpdateRect(window, &mut Rect::default(), 0)
        );
        println!("actualizar");
        UpdateWindow(window);
        println!("{}", pump());
        println!("invalidar");
        InvalidateRect(window, &rect(10, 10, 50, 40), 1);
        InvalidateRect(window, &rect(20, 5, 30, 45), 0);
        let mut area = Rect::default();
        println!("{} {area:?}", GetUpdateRect(window, &mut area, 0));
        pump();
        // Requesting it when nothing is missing: it arrives once, with the area empty.
        println!("{}", RedrawWindow(window, null(), 0, 2));
        println!("atendidos: {}", pump());
        println!("atendidos: {}", pump());
        println!("{}", RedrawWindow(window, null(), 0, 0x102));
        InvalidateRect(window, null(), 0);
        ValidateRect(window, null());
        println!("validado: {} {area:?}", GetUpdateRect(window, &mut area, 0));
        pump();
        println!("cambiar de tamaño");
        SetWindowPos(window, 0, 0, 0, 200, 150, 0x16);
        pump();
        println!("ocultar");
        println!("{}", ShowWindow(window, 0) != 0);
        pump();

        println!("temporizador");
        println!("{}", SetTimer(window, 7, 20, 0));
        GetMessageW(&mut message, 0, 0, 0);
        println!(
            "{:#x} {} {}",
            message.message, message.wparam, message.lparam
        );
        println!("{} {}", KillTimer(window, 7), KillTimer(window, 7));
        let mut placement = Placement {
            size: size_of::<Placement>() as u32,
            ..Placement::default()
        };
        GetWindowPlacement(window, &mut placement);
        println!("{} {:?}", placement.show, placement.normal);

        println!("deshabilitar");
        println!("{} {}", EnableWindow(window, 0), EnableWindow(window, 1));
        println!("destruir");
        println!("{}", DestroyWindow(window));
        println!("{} {}", IsWindow(window), DestroyWindow(window));
        PostQuitMessage(3);
        pump();
    }
}

unsafe fn children() {
    unsafe {
        println!("con hijas");
        let style = POPUP | CLIP_CHILDREN;
        let parent = create("prueba", "madre", style, [-4000, -3000, 200, 100], 0, 0);
        println!("primera");
        let first = create(
            "prueba",
            "uno",
            CHILD | VISIBLE,
            [10, 10, 50, 20],
            parent,
            11,
        );
        println!("segunda");
        let second = create(
            "button",
            "&dos",
            CHILD | VISIBLE | 3,
            [30, 15, 50, 20],
            parent,
            12,
        );
        LOGGING.store(false, Relaxed);
        let name = |window: Handle| match window {
            0 => "ninguna",
            _ if window == parent => "madre",
            _ if window == first => "primera",
            _ if window == second => "segunda",
            _ => "otra",
        };
        println!("{} {}", name(GetParent(first)), name(GetParent(parent)));
        println!(
            "{} {}",
            name(GetDlgItem(parent, 12)),
            name(GetDlgItem(parent, 13))
        );
        println!("{} {}", IsChild(parent, second), IsChild(first, second));
        println!("{} {}", IsWindowVisible(first), IsWindowVisible(parent));
        let around = [0, 1, 2, 3, 4, 5];
        println!("{:?}", around.map(|which| name(GetWindow(second, which))));
        println!("{:?}", name(GetWindow(parent, 5)));
        let class = wide("Button");
        println!("{}", name(FindWindowExW(parent, 0, class.as_ptr(), null())));
        println!("{}", name(FindWindowExW(parent, second, null(), null())));
        println!(
            "{}",
            name(FindWindowExW(parent, 0, null(), wide("uno").as_ptr()))
        );
        for (x, y) in [(35, 18), (70, 30), (5, 5), (500, 5)] {
            println!("{}", name(ChildWindowFromPoint(parent, Point { x, y })));
        }
        SetWindowPos(second, 0, 0, 0, 0, 0, 0x13); // delante
        println!("{}", name(GetWindow(parent, 5)));
        println!(
            "{}",
            name(ChildWindowFromPoint(parent, Point { x: 35, y: 18 }))
        );
        println!("{:?}", areas(second));
        let mut point = Point::default();
        ClientToScreen(second, &mut point);
        println!(
            "{point:?} {:#x}",
            MapWindowPoints(second, first, &mut point, 1)
        );
        println!("{point:?}");

        println!("botón");
        LOGGING.store(true, Relaxed);
        let check = |message, w| SendMessageW(second, message, w, 0);
        println!("{}", check(0xF0, 0));
        check(0xF1, 1);
        println!("{}", check(0xF0, 0));
        check(0xF1, 0);
        println!("{} {:#x}", check(0xF0, 0), check(0x87, 0));
        LOGGING.store(false, Relaxed);

        println!("{}", name(SetParent(second, first)));
        println!("{} {:?}", name(GetParent(second)), areas(second));
        println!("destruir la madre");
        LOGGING.store(true, Relaxed);
        DestroyWindow(parent);
        LOGGING.store(false, Relaxed);
        println!("{} {}", IsWindow(first), IsWindow(second));
    }
}

/// Leaves the title's space to the window, like programs that draw their own.
unsafe extern "system" fn without_title(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    if message == 0x83 {
        // SAFETY: it always begins with the rectangle.
        let area = unsafe { &mut *(l as *mut Rect) };
        area.left += 8;
        area.right -= 8;
        area.bottom -= 8;
        return 0;
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// On activation and deactivation, the frame is not painted over what the program draws.
unsafe fn own_title() {
    const COLOR: u32 = 0x33_9966;
    const NO_ACTIVATE_AND_SHOW: u32 = 0x57;
    unsafe {
        register("sin título", without_title, 0);
        let area = [-4000, -3000, 300, 200];
        let window = create("sin título", "Título", OVERLAPPED_WINDOW, area, 0, 0);
        SetWindowPos(window, 0, 0, 0, 0, 0, NO_ACTIVATE_AND_SHOW);
        let context = GetDC(window);
        let brush = CreateSolidBrush(COLOR);
        FillRect(context, &rect(0, 0, 284, 192), brush);
        for active in [0, 1] {
            SendMessageW(window, 0x86, active, 0);
            let changed = (0..284 * 40)
                .filter(|at| GetPixel(context, at % 284, at / 284) != COLOR)
                .count();
            println!("título propio, activa {active}: {changed} puntos cambiados");
        }
        DeleteObject(brush);
        ReleaseDC(window, context);
        DestroyWindow(window);
    }
}

unsafe fn threads() {
    unsafe {
        println!("entre hilos");
        let window = create("prueba", "", POPUP, [-4000, -3000, 20, 20], 0, 0);
        let thread = std::thread::spawn(move || {
            let sum: u64 = (0..100).map(|at| SendMessageW(window, USER, at, 1)).sum();
            PostMessageW(window, USER + 1, sum, 0);
            // It cannot be destroyed from another thread.
            (DestroyWindow(window), error())
        });
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 && message.message != USER + 1 {
            DispatchMessageW(&message);
        }
        println!("{} {:?}", message.wparam, thread.join().unwrap_or_default());
        println!("{}", DestroyWindow(window));
        println!(
            "{}",
            UnregisterClassW(wide("prueba").as_ptr(), GetModuleHandleW(null()))
        );
    }
}

/// The thread that the parent waits for when it is destroyed, and the window of that thread.
static CHILD_THREAD: Mutex<Option<(JoinHandle<()>, Handle)>> = Mutex::new(None);

/// As video players do: when it is destroyed, it asks another thread to destroy its own window, and
/// waits for it to end.
unsafe extern "system" fn waiting_parent(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    if message == DESTROY {
        println!("madre: WM_DESTROY");
        let child = CHILD_THREAD.lock().unwrap().take();
        if let Some((thread, child)) = child {
            unsafe { PostMessageW(child, USER, 0, 0) };
            println!("madre: el hilo termina, {}", thread.join().is_ok());
        }
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

unsafe extern "system" fn child_of_thread(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    unsafe {
        match message {
            USER => println!("hija: DestroyWindow {}", DestroyWindow(window)),
            DESTROY => {
                println!("hija: WM_DESTROY");
                PostQuitMessage(0);
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// Windows inside others that belong to another thread, when the outer one is destroyed.
unsafe fn children_of_threads() {
    /// Its creation does not wait for the thread of the parent.
    const NO_PARENT_NOTIFY: u32 = 4;
    println!("hijas de otro hilo");
    register("madre que espera", waiting_parent, 0);
    register("hija de otro hilo", child_of_thread, 0);
    for waits in [false, true] {
        println!("la madre espera: {waits}");
        let area = [-4000, -3000, 100, 100];
        let parent = create("madre que espera", "", POPUP, area, 0, 0);
        let (tell, told) = channel();
        let thread = std::thread::spawn(move || {
            let class = wide("hija de otro hilo");
            // SAFETY: the pointers are valid during each call.
            unsafe {
                let window = CreateWindowExW(
                    NO_PARENT_NOTIFY,
                    class.as_ptr(),
                    null(),
                    CHILD,
                    0,
                    0,
                    50,
                    50,
                    parent,
                    0,
                    GetModuleHandleW(null()),
                    null(),
                );
                let _ = tell.send(window);
                let mut message = Message::default();
                while GetMessageW(&mut message, 0, 0, 0) > 0 {
                    DispatchMessageW(&message);
                }
            }
        });
        let child = told.recv().unwrap();
        let mut thread = Some(thread);
        if waits {
            *CHILD_THREAD.lock().unwrap() = thread.take().map(|thread| (thread, child));
        }
        // SAFETY: they are windows of this program.
        unsafe {
            println!("{}", DestroyWindow(parent));
            let ended = thread.is_none_or(|thread| thread.join().is_ok());
            println!("{ended} {} {}", IsWindow(parent), IsWindow(child));
        }
    }
}

unsafe fn menus() {
    unsafe {
        println!("menús");
        let (menu, popup) = (CreateMenu(), CreatePopupMenu());
        AppendMenuW(popup, 0, 10, wide("&Abrir\tCtrl+A").as_ptr());
        AppendMenuW(popup, 0x800, 0, null());
        AppendMenuW(popup, 1, 11, wide("Salir").as_ptr());
        AppendMenuW(menu, 0x10, popup, wide("&Archivo").as_ptr());
        AppendMenuW(menu, 0, 20, wide("Ayuda").as_ptr());
        InsertMenuW(menu, 11, 0, 12, wide("Antes").as_ptr());
        let mut text = [0; 32];
        let count = GetMenuStringW(menu, 10, text.as_mut_ptr(), 32, 0);
        println!(
            "{count} {:?}",
            String::from_utf16_lossy(&text[..count as usize])
        );
        println!("{} {}", GetMenuItemCount(menu), GetMenuItemCount(popup));
        println!("{:x} {}", GetMenuItemID(menu, 0), GetMenuItemID(menu, 1));
        println!("{} {}", GetSubMenu(menu, 0) == popup, GetSubMenu(menu, 1));
        println!(
            "{} {}",
            CheckMenuItem(menu, 10, 8),
            CheckMenuItem(menu, 10, 0)
        );
        println!(
            "{} {}",
            EnableMenuItem(menu, 11, 0),
            EnableMenuItem(menu, 99, 0)
        );
        println!(
            "{} {}",
            CheckMenuItem(menu, 20, 8),
            EnableMenuItem(menu, 20, 1)
        );
        println!(
            "{:#x} {:#x}",
            GetMenuState(menu, 20, 0),
            GetMenuState(menu, 0, 0x400)
        );
        println!(
            "{:#x} {:x}",
            GetMenuState(popup, 1, 0x400),
            GetMenuState(popup, 9, 0x400)
        );
        println!("{} {}", RemoveMenu(menu, 20, 0), RemoveMenu(menu, 20, 0));
        println!("{} {}", DestroyMenu(menu), DestroyMenu(popup));

        let table = [(1, 0x74, 100), (9, 0x41, 101), (0, 0x62, 102)];
        let table = table.map(|(flags, key, command)| Accelerator {
            flags,
            key,
            command,
        });
        let table = CreateAcceleratorTableW(table.as_ptr(), 3);
        register("atajos", logger, 0);
        let window = create("atajos", "", POPUP, [-4000, -3000, 20, 20], 0, 0);
        LOGGING.store(true, Relaxed);
        for (message, wparam) in [
            (KEY_DOWN, 0x74),
            (KEY_DOWN, 0x41),
            (CHAR, 0x62),
            (CHAR, 0x42),
        ] {
            let message = Message {
                window,
                message,
                wparam,
                ..Message::default()
            };
            println!("{}", TranslateAcceleratorW(window, table, &message));
        }
        LOGGING.store(false, Relaxed);
        println!("{}", DestroyAcceleratorTable(table));
        DestroyWindow(window);
    }
}

/// `MENUITEMINFOW`.
#[repr(C)]
#[derive(Default)]
struct ItemInfo {
    size: u32,
    mask: u32,
    kind: u32,
    state: u32,
    id: u32,
    submenu: Handle,
    checked: Handle,
    unchecked: Handle,
    data: u64,
    text: u64,
    count: u32,
    bitmap: Handle,
}

/// A menu item: its number, its text and what hangs from it. Without text it is a line.
struct Entry(u32, &'static str, &'static [Entry]);

unsafe fn build(entries: &[Entry]) -> Handle {
    const POPUP: u32 = 0x10;
    const SEPARATOR: u32 = 0x800;
    unsafe {
        let menu = CreatePopupMenu();
        for (at, Entry(id, text, inner)) in entries.iter().enumerate() {
            let (flags, value) = match (text.is_empty(), inner.is_empty()) {
                (true, _) => (SEPARATOR, *id as u64),
                (_, true) => (0, *id as u64),
                _ => (POPUP, build(inner)),
            };
            AppendMenuW(menu, flags, value, wide(text).as_ptr());
            if *id != 0 && !inner.is_empty() {
                const ID: u32 = 2;
                let info = ItemInfo {
                    size: size_of::<ItemInfo>() as u32,
                    mask: ID,
                    id: *id,
                    ..ItemInfo::default()
                };
                SetMenuItemInfoW(menu, at as u32, 1, &info);
            }
        }
        menu
    }
}

/// The whole menu on one line, with `*` on the checked ones.
unsafe fn describe(menu: Handle) -> String {
    const BY_POSITION: u32 = 0x400;
    const CHECKED: u32 = 8;
    let mut parts = Vec::new();
    unsafe {
        for at in 0..GetMenuItemCount(menu) {
            let mut text = [0; 32];
            let count = GetMenuStringW(menu, at as u32, text.as_mut_ptr(), 32, BY_POSITION);
            let mut part = String::from_utf16_lossy(&text[..count as usize]);
            if part.is_empty() {
                part.push('-');
            }
            if GetMenuState(menu, at as u32, BY_POSITION) & CHECKED != 0 {
                part.push('*');
            }
            let inner = GetSubMenu(menu, at);
            if inner != 0 {
                part = format!("{part}({})", describe(inner));
            }
            parts.push(part);
        }
    }
    parts.join(" ")
}

/// With the same number on several items, which one each function refers to.
unsafe fn repeated_items() {
    const LEAF: &[Entry] = &[];
    const CASES: [(&str, &[Entry]); 12] = [
        (
            "dentro y después",
            &[
                Entry(0, "A", &[Entry(30, "dentro", LEAF)]),
                Entry(30, "arriba", LEAF),
            ],
        ),
        (
            "antes y dentro",
            &[
                Entry(30, "arriba", LEAF),
                Entry(0, "A", &[Entry(30, "dentro", LEAF)]),
            ],
        ),
        (
            "el de un submenú y dentro",
            &[Entry(30, "A", &[Entry(30, "dentro", LEAF)])],
        ),
        (
            "solo el de un submenú",
            &[Entry(30, "A", &[Entry(1, "dentro", LEAF)])],
        ),
        (
            "el de un submenú y después",
            &[
                Entry(30, "A", &[Entry(1, "dentro", LEAF)]),
                Entry(30, "arriba", LEAF),
            ],
        ),
        (
            "el de un submenú y en otro",
            &[
                Entry(30, "A", &[Entry(1, "dentro", LEAF)]),
                Entry(0, "B", &[Entry(30, "otro", LEAF)]),
            ],
        ),
        (
            "el de dos submenús",
            &[
                Entry(30, "A", &[Entry(1, "dentro", LEAF)]),
                Entry(30, "B", &[Entry(2, "otro", LEAF)]),
            ],
        ),
        (
            "raya y después",
            &[Entry(30, "", LEAF), Entry(30, "arriba", LEAF)],
        ),
        ("solo raya", &[Entry(1, "uno", LEAF), Entry(30, "", LEAF)]),
        (
            "más hondo",
            &[
                Entry(
                    0,
                    "A",
                    &[
                        Entry(30, "B", &[Entry(30, "hondo", LEAF)]),
                        Entry(30, "medio", LEAF),
                    ],
                ),
                Entry(30, "arriba", LEAF),
            ],
        ),
        (
            "el de un submenú hondo y después",
            &[
                Entry(0, "A", &[Entry(30, "B", &[Entry(1, "dentro", LEAF)])]),
                Entry(30, "arriba", LEAF),
            ],
        ),
        (
            "el de un submenú y el de uno hondo",
            &[
                Entry(0, "A", &[Entry(30, "B", &[Entry(1, "dentro", LEAF)])]),
                Entry(30, "C", &[Entry(2, "otro", LEAF)]),
                Entry(0, "D", &[Entry(30, "E", &[Entry(3, "más", LEAF)])]),
            ],
        ),
    ];
    println!("números repetidos");
    unsafe {
        for (name, entries) in CASES {
            println!(" {name}");
            let menu = build(entries);
            let mut text = [0; 32];
            let count = GetMenuStringW(menu, 30, text.as_mut_ptr(), 32, 0);
            println!("  {:?}", String::from_utf16_lossy(&text[..count as usize]));
            println!("  marcar {} {}", CheckMenuItem(menu, 30, 8), describe(menu));
            let done = InsertMenuW(menu, 30, 0, 40, wide("nuevo").as_ptr());
            println!("  poner {done} {}", describe(menu));
            println!("  quitar {} {}", RemoveMenu(menu, 30, 0), describe(menu));
            println!("  cerrar {}", DestroyMenu(menu));
        }
    }
}

/// What is left of an item when it is changed with `ModifyMenu`.
unsafe fn changed_items() {
    const BY_POSITION: u32 = 0x400;
    const POPUP: u32 = 0x10;
    const SEPARATOR: u32 = 0x800;
    const LEAF: &[Entry] = &[];
    const MENU: &[Entry] = &[
        Entry(0, "A", &[Entry(1, "dentro", LEAF)]),
        Entry(2, "B", LEAF),
    ];
    println!("elementos cambiados");
    unsafe {
        let state = |menu, name| {
            println!(
                "  {name}: {} | {:#x} {} | {:#x} {}",
                describe(menu),
                GetMenuState(menu, 0, BY_POSITION),
                GetMenuItemID(menu, 0) as i32,
                GetMenuState(menu, 1, BY_POSITION),
                GetMenuItemID(menu, 1) as i32,
            );
        };
        for (name, item, flags, id, text) in [
            ("el texto de un submenú", 0, 0, 0, "nuevo"),
            ("el texto y el número de un submenú", 0, 0, 7, "nuevo"),
            ("un submenú marcado", 0, 8, 7, "nuevo"),
            ("un submenú por una raya", 0, SEPARATOR, 0, ""),
            ("el texto de un elemento", 1, 0, 9, "nuevo"),
            ("un elemento apagado", 1, 1, 2, "nuevo"),
            ("un elemento por una raya", 1, SEPARATOR, 0, ""),
            ("un elemento a la derecha", 1, 0x4000, 9, "nuevo"),
        ] {
            let menu = build(MENU);
            let inner = GetSubMenu(menu, 0);
            CheckMenuItem(menu, 0, BY_POSITION | 8);
            CheckMenuItem(menu, 1, BY_POSITION | 8);
            println!(" {name}");
            let done = ModifyMenuW(menu, item, BY_POSITION | flags, id, wide(text).as_ptr());
            state(menu, format!("hecho {done}"));
            println!("  sigue {}", GetMenuItemCount(inner));
            DestroyMenu(menu);
            println!("  y después {}", GetMenuItemCount(inner));
        }
        println!(" otro submenú");
        let (menu, other) = (build(MENU), build(&[Entry(5, "otro", LEAF)]));
        let inner = GetSubMenu(menu, 0);
        let done = ModifyMenuW(menu, 0, BY_POSITION | POPUP, other, wide("nuevo").as_ptr());
        state(menu, format!("hecho {done}"));
        println!("  el de antes {}", GetMenuItemCount(inner));
        let third = build(&[Entry(6, "tercero", LEAF)]);
        let done = ModifyMenuW(menu, 1, BY_POSITION | POPUP, third, wide("más").as_ptr());
        state(menu, format!("hecho {done}"));
        println!(" el dato del programa");
        const DATA: u32 = 0x20;
        let mut info = ItemInfo {
            size: size_of::<ItemInfo>() as u32,
            mask: DATA,
            data: 55,
            ..ItemInfo::default()
        };
        SetMenuItemInfoW(menu, 1, 1, &info);
        ModifyMenuW(menu, 1, BY_POSITION, 8, wide("con dato").as_ptr());
        info.data = 0;
        GetMenuItemInfoW(menu, 1, 1, &mut info);
        println!("  {} {}", info.data, describe(menu));
        DestroyMenu(menu);
    }
}

// What is seen.

const GREET: u64 = 100;
const QUIT: u64 = 101;
const BUTTON: u64 = 1;
const CHECK: u64 = 2;

unsafe extern "system" fn visible(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    const LEFT_DOWN: u32 = 0x201;
    const LEFT_UP: u32 = 0x202;
    const RIGHT_UP: u32 = 0x205;
    const LEFT_DOUBLE: u32 = 0x203;
    const WHEEL: u32 = 0x20A;
    unsafe {
        match message {
            0x06 => println!("activación: {}", w & 0xFFFF),
            0x07 => println!("foco: sí"),
            0x08 => println!("foco: no"),
            0x232 => {
                let (frame, client) = areas(window);
                println!("colocada: {frame:?} {} {}", client.right, client.bottom);
            }
            0x05 if w != 0 => {
                let screen = [0, 1].map(|which| GetSystemMetrics(which));
                println!("tamaño: {w} {} de {screen:?}", low(l));
            }
            PAINT => {
                let mut paint = Paint::default();
                let context = BeginPaint(window, &mut paint);
                let text = wide("Ventana de mi-os: áéíóú ñ ¿?");
                TextOutW(context, 20, 100, text.as_ptr(), text.len() as i32 - 1);
                let brush = CreateSolidBrush(0x00_80FF);
                FillRect(context, &rect(20, 130, 80, 180), brush);
                DeleteObject(brush);
                Ellipse(context, 100, 130, 180, 180);
                EndPaint(window, &paint);
                return 0;
            }
            COMMAND => {
                println!("orden: {:#x}", w);
                match w & 0xFFFF {
                    BUTTON => {
                        let answer = MessageBoxW(
                            window,
                            wide("¿Seguimos?\nEsto es una segunda línea.").as_ptr(),
                            wide("Pregunta").as_ptr(),
                            0x24,
                        );
                        println!("respuesta: {answer}");
                    }
                    CHECK => {
                        println!("casilla: {}", SendMessageW(l, 0xF0, 0, 0));
                    }
                    GREET => {
                        let label = GetDlgItem(window, 3);
                        let context = GetDC(label);
                        println!("fondo del texto: {:x}", GetPixel(context, 199, 0));
                        ReleaseDC(label, context);
                    }
                    QUIT => {
                        SendMessageW(window, CLOSE, 0, 0);
                    }
                    _ => {}
                }
                return 0;
            }
            LEFT_DOWN => {
                println!("botón izquierdo: {} {}", low(l), high(l));
                SetCapture(window);
            }
            LEFT_UP => {
                println!("suelto: {} {}", low(l), high(l));
                ReleaseCapture();
            }
            LEFT_DOUBLE => println!("doble clic"),
            RIGHT_UP => {
                let menu = CreatePopupMenu();
                AppendMenuW(menu, 0, 31, wide("Uno").as_ptr());
                AppendMenuW(menu, 0, 32, wide("Dos").as_ptr());
                let mut point = Point {
                    x: low(l),
                    y: high(l),
                };
                ClientToScreen(window, &mut point);
                println!("menú suelto");
                let chosen = TrackPopupMenu(menu, 0x100, point.x, point.y, 0, window, 0);
                println!("elegido: {chosen}");
                DestroyMenu(menu);
            }
            ENTER_MENU_LOOP => println!("menú: entra"),
            INIT_MENU_POPUP => println!("menú: se abre"),
            EXIT_MENU_LOOP => println!("menú: sale"),
            WHEEL => println!("rueda: {}", high(w)),
            CHAR => println!("carácter: {:?}", char::from_u32(w as u32)),
            KEY_DOWN => println!("tecla: {w:#x}"),
            DESTROY => {
                println!("destruida");
                PostQuitMessage(0);
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// Another window, from another thread, that peeks out from behind the main one.
fn behind() {
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let window = create(
            "detrás",
            "De otro hilo",
            OVERLAPPED_WINDOW,
            [300, 200, 420, 300],
            0,
            0,
        );
        ShowWindow(window, 8);
        loop {
            let mut message = Message::default();
            if GetMessageW(&mut message, 0, 0, 0) <= 0 {
                break;
            }
            DispatchMessageW(&message);
        }
    }
}

/// A window that is no longer layered forgets how translucent it was.
unsafe fn no_longer_layered() {
    const LAYERED: i64 = 0x8_0000;
    unsafe {
        register("translúcida", DefWindowProcW, 17);
        let window = create("translúcida", "", POPUP, [600, 500, 60, 40], 0, 0);
        SetWindowLongPtrW(window, -20, LAYERED);
        SetLayeredWindowAttributes(window, 0, 128, 2);
        let (mut key, mut alpha, mut flags) = (0, 0, 0);
        let mut attributes = || {
            let known = GetLayeredWindowAttributes(window, &mut key, &mut alpha, &mut flags);
            (known, alpha)
        };
        print!("translúcida: {:?}, ", attributes());
        SetWindowLongPtrW(window, -20, 0);
        println!("{}", attributes().0);
        DestroyWindow(window);
    }
}

unsafe fn interactive() {
    unsafe {
        no_longer_layered();
        register("visible", visible, 6);
        register("detrás", logger, 17);
        let (menu, popup) = (CreateMenu(), CreatePopupMenu());
        AppendMenuW(popup, 0, GREET, wide("&Saludar\tF5").as_ptr());
        AppendMenuW(popup, 0x800, 0, null());
        AppendMenuW(popup, 0, QUIT, wide("Sa&lir").as_ptr());
        AppendMenuW(menu, 0x10, popup, wide("&Archivo").as_ptr());
        AppendMenuW(menu, 0, 102, wide("A&yuda").as_ptr());
        let style = OVERLAPPED_WINDOW | CLIP_CHILDREN;
        let window = create(
            "visible",
            "Prueba de ventanas",
            style,
            [50, 50, 400, 300],
            0,
            0,
        );
        SetMenu(window, menu);
        let control = CHILD | VISIBLE | TAB_STOP;
        create(
            "Button",
            "&Preguntar",
            control,
            [20, 20, 100, 30],
            window,
            BUTTON,
        );
        create(
            "Button",
            "Ca&silla",
            control | 3,
            [20, 60, 120, 20],
            window,
            CHECK,
        );
        create(
            "Static",
            "Texto fijo",
            CHILD | VISIBLE,
            [160, 25, 200, 20],
            window,
            3,
        );
        std::thread::spawn(behind);
        ShowWindow(window, 5);
        UpdateWindow(window);

        let context = GetDC(window);
        let mut clip = Rect::default();
        GetClipBox(context, &mut clip);
        println!("naranja: {:x} {clip:?}", GetPixel(context, 30, 140));
        ReleaseDC(window, context);
        println!("con el foco: {}", GetFocus() == window);
        println!("ventana lista");

        let keys = [Accelerator {
            flags: 1,
            key: 0x74,
            command: GREET as u16,
        }];
        let table = CreateAcceleratorTableW(keys.as_ptr(), 1);
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            let to_child = message.window != window && IsChild(window, message.window) != 0;
            if TranslateAcceleratorW(window, table, &message) == 0
                && !(to_child && IsDialogMessageW(window, &message) != 0)
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        println!("fin: {}", message.wparam);
    }
}
