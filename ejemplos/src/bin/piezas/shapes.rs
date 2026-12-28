//! Shaped windows, custom pointers and system-wide hotkeys.

use crate::*;

const ID: i32 = 9;
const CONTROL_ALT: u32 = 3;
const NO_REPEAT: u32 = 0x4000;
const K: u32 = 0x4B;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

/// `ICONINFO`.
#[repr(C)]
struct Icon {
    is_icon: i32,
    hot: [u32; 2],
    mask: Handle,
    color: Handle,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowRgn(window: Handle, region: Handle, redraw: i32) -> i32;
    fn GetWindowRgn(window: Handle, region: Handle) -> i32;
    fn GetWindowRgnBox(window: Handle, area: *mut Rect) -> i32;
    fn WindowFromPoint(point: Point) -> Handle;
    fn RegisterHotKey(window: Handle, id: i32, with: u32, key: u32) -> i32;
    fn UnregisterHotKey(window: Handle, id: i32) -> i32;
    fn CreateIconIndirect(icon: *const Icon) -> Handle;
    fn SetCursor(cursor: Handle) -> Handle;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn BeginPaint(window: Handle, paint: *mut [u64; 9]) -> Handle;
    fn EndPaint(window: Handle, paint: *const [u64; 9]) -> i32;
    fn SetForegroundWindow(window: Handle) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateEllipticRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
    fn PtInRegion(region: Handle, x: i32, y: i32) -> i32;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn CreateBitmap(w: i32, h: i32, planes: u32, depth: u32, bits: *const u32) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FillRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

thread_local! {
    static CURSOR: Cell<Handle> = const { Cell::new(0) };
    static TIMES: Cell<u32> = const { Cell::new(0) };
}

unsafe extern "system" fn act(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    const DESTROY: u32 = 2;
    const PAINT: u32 = 0xF;
    const SET_CURSOR: u32 = 0x20;
    const HOT_KEY: u32 = 0x312;
    // SAFETY: it is the data that has arrived, and what is begun is ended.
    unsafe {
        match message {
            DESTROY => PostQuitMessage(0),
            PAINT => {
                let mut paint = [0; 9];
                let context = BeginPaint(window, &mut paint);
                let bands = [0x30_30E0, 0x30_C0F0, 0x40_A040];
                for (at, color) in bands.into_iter().enumerate() {
                    let brush = CreateSolidBrush(color);
                    let top = at as i32 * 70;
                    let area = Rect {
                        left: 0,
                        top,
                        right: 300,
                        bottom: top + 70,
                    };
                    FillRect(context, &area, brush);
                    DeleteObject(brush);
                }
                EndPaint(window, &paint);
            }
            SET_CURSOR => {
                SetCursor(CURSOR.get());
                return 1;
            }
            HOT_KEY => {
                println!("atajo {w}: {l:#x}");
                TIMES.set(TIMES.get() + 1);
                if TIMES.get() == 1 {
                    check("se quita", UnregisterHotKey(window, ID), 1);
                    check("ya no está", UnregisterHotKey(window, ID), 0);
                    check("lo dice", GetLastError(), 1419);
                    check("vuelve a su forma", SetWindowRgn(window, 0, 1), 1);
                    check(
                        "sin región",
                        GetWindowRgnBox(window, &mut Rect::default()),
                        0,
                    );
                    let corner = Point { x: 304, y: 154 };
                    check("la esquina es suya", WindowFromPoint(corner), window);
                    println!("forma quitada");
                    // It moves even if the program does not respond: the second step lasts a long
                    // time.
                    let steps = [[0, 6], [1, 60 * 60]];
                    CURSOR.set(system::make_animated(&[0xE0_2020, 0x20_20E0], &steps));
                    SetCursor(CURSOR.get());
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    println!("puntero en marcha");
                }
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    0
}

/// A half-transparent red ring, with the hot spot in the middle.
fn ring() -> Handle {
    const SIDE: i32 = 32;
    let pixel = |at: i32| {
        let (x, y) = (at % SIDE - 16, at / SIDE - 16);
        match x * x + y * y {
            90..=220 => 0xC0E0_2020,
            0..=6 => 0xFF00_0000,
            _ => 0,
        }
    };
    let pixels: Vec<u32> = (0..SIDE * SIDE).map(pixel).collect();
    // SAFETY: there are as many pixels as stated.
    unsafe {
        let color = CreateBitmap(SIDE, SIDE, 1, 32, pixels.as_ptr());
        let mask = CreateBitmap(SIDE, SIDE, 1, 1, vec![0; 32].as_ptr());
        let cursor = CreateIconIndirect(&Icon {
            is_icon: 0,
            hot: [16; 2],
            mask,
            color,
        });
        DeleteObject(color);
        DeleteObject(mask);
        cursor
    }
}

pub fn run() {
    const POPUP: u32 = 0x9000_0000;
    let name = wide("formas");
    CURSOR.set(ring());
    check("hay puntero", CURSOR.get() != 0, true);
    // SAFETY: the pointers are valid during each call.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure: act,
            extra: [0; 2],
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: 0,
            background: 0,
            menu: null(),
            name: name.as_ptr(),
        });
        let window = create("formas", "Formas", POPUP, [300, 150, 300, 210], 0, 0);
        let mut area = Rect::default();
        check("sin forma", GetWindowRgnBox(window, &mut area), 0);
        let region = CreateEllipticRgn(0, 0, 300, 210);
        check("se le da forma", SetWindowRgn(window, region, 1), 1);
        let copy = CreateRectRgn(0, 0, 1, 1);
        const COMPLEX: i32 = 3;
        check("se copia", GetWindowRgn(window, copy), COMPLEX);
        check("por dentro", PtInRegion(copy, 150, 100), 1);
        check("por fuera", PtInRegion(copy, 4, 4), 0);
        DeleteObject(copy);
        let middle = WindowFromPoint(Point { x: 450, y: 250 });
        check("en medio está ella", middle, window);
        let corner = WindowFromPoint(Point { x: 304, y: 154 });
        check("en la esquina no", corner != window, true);

        let with = CONTROL_ALT | NO_REPEAT;
        check("se pone el atajo", RegisterHotKey(window, ID, with, K), 1);
        check("otro igual no", RegisterHotKey(0, ID, CONTROL_ALT, K), 0);
        check("lo dice", GetLastError(), 1409);
        check("con otras teclas sí", RegisterHotKey(0, ID, 1, K), 1);
        check("y se quita", UnregisterHotKey(0, ID), 1);
        SetForegroundWindow(window);
        SetCursorPos(450, 250);
        println!("formas listas");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    finish("formas");
}
