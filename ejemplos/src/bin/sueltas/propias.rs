//! What is only tested on windrost. If something is not as it should be, the program ends with an
//! error.

use crate::ventanas::{
    AppendMenuW, BarInfo, CreateBitmap, CreatePopupMenu, CreateWindowExW, DestroyMenu,
    GetMenuBarInfo, Handle, OVERLAPPED, Rect, SetMenuItemBitmaps, fonts, window,
};
use crate::wide;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader};
use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

#[repr(C)]
#[derive(Default)]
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
struct Point {
    x: i32,
    y: i32,
}

type Timer = unsafe extern "system" fn(Handle, u32, u64, u32);
type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> i64;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadCursorW(module: Handle, name: u64) -> Handle;
    fn DrawIconEx(
        context: Handle,
        x: i32,
        y: i32,
        icon: Handle,
        width: i32,
        height: i32,
        step: u32,
        brush: Handle,
        flags: u32,
    ) -> i32;
    fn SetWindowLongPtrW(window: Handle, index: i32, value: Procedure) -> usize;
    fn CallWindowProcW(old: usize, window: Handle, message: u32, w: u64, l: u64) -> i64;
    fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> i64;
    fn PeekMessageW(message: *mut Message, window: Handle, a: u32, b: u32, remove: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> i64;
    fn DestroyWindow(window: Handle) -> i32;
    fn ShowWindow(window: Handle, how: i32) -> i32;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn GetActiveWindow() -> Handle;
    fn GetFocus() -> Handle;
    fn GetWindow(window: Handle, relation: u32) -> Handle;
    fn GetForegroundWindow() -> Handle;
    fn ShowWindowAsync(window: Handle, how: i32) -> i32;
    fn SetWindowPos(w: Handle, after: Handle, x: i32, y: i32, w: i32, h: i32, f: u32) -> i32;
    fn IsIconic(window: Handle) -> i32;
    fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    fn WindowFromPoint(point: Point) -> Handle;
    fn SetWindowRgn(window: Handle, region: Handle, redraw: i32) -> i32;
    fn GetWindowRgnBox(window: Handle, area: *mut Rect) -> i32;
    fn GetLastActivePopup(window: Handle) -> Handle;
    fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    fn ClientToScreen(window: Handle, point: *mut [i32; 2]) -> i32;
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn mouse_event(flags: u32, x: i32, y: i32, data: i32, extra: usize);
    fn keybd_event(key: u8, scan: u8, flags: u32, extra: usize);
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetKeyState(key: i32) -> i16;
    fn SetClipboardViewer(window: Handle) -> Handle;
    fn ChangeClipboardChain(window: Handle, next: Handle) -> i32;
    fn OpenClipboard(window: Handle) -> i32;
    fn EmptyClipboard() -> i32;
    fn CloseClipboard() -> i32;
    fn SetClipboardData(format: u32, block: usize) -> usize;
    fn SetTimer(window: Handle, id: u64, time: u32, function: Timer) -> u64;
    fn KillTimer(window: Handle, id: u64) -> i32;
    fn FindWindowW(class: *const u16, name: *const u16) -> Handle;
    fn EndMenu() -> i32;
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, context: Handle) -> i32;
    fn TrackPopupMenu(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        window: Handle,
        area: *const Rect,
    ) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
    fn CreateRoundRectRgn(
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> Handle;
    fn SetPixel(context: Handle, x: i32, y: i32, color: u32) -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> usize;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> Option<extern "system" fn() -> u32>;
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHSetValueW(
        key: isize,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn SHGetValueW(
        key: isize,
        path: *const u16,
        name: *const u16,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn SHDeleteValueW(key: isize, path: *const u16, name: *const u16) -> u32;
    fn SHDeleteKeyW(key: isize, path: *const u16) -> u32;
}

#[link(name = "sensapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsNetworkAlive(kind: *mut u32) -> i32;
}

const DRAW_CLIPBOARD: u32 = 0x308;
const CHANGE_CHAIN: u32 = 0x30D;
const MOUSE: std::ops::RangeInclusive<u32> = 0x201..=0x20A;

thread_local! {
    /// The window, the message and its first parameter.
    static SEEN: RefCell<Vec<(Handle, u32, u64)>> = const { RefCell::new(Vec::new()) };
    static OLD: Cell<usize> = const { Cell::new(0) };
    /// The window that follows each one in the clipboard chain.
    static NEXT: RefCell<Vec<(Handle, Handle)>> = const { RefCell::new(Vec::new()) };
}

/// Does what a window in the chain has to do: pass the messages on to the next one.
unsafe extern "system" fn procedure(window: Handle, message: u32, w: u64, l: u64) -> i64 {
    if matches!(message, DRAW_CLIPBOARD | CHANGE_CHAIN) || MOUSE.contains(&message) {
        SEEN.with_borrow_mut(|seen| seen.push((window, message, w)));
    }
    let next = NEXT.with_borrow(|list| list.iter().find(|pair| pair.0 == window).map(|p| p.1));
    unsafe {
        match (message, next) {
            (CHANGE_CHAIN, Some(next)) if next == w => NEXT.with_borrow_mut(|list| {
                list.iter_mut()
                    .filter(|pair| pair.0 == window)
                    .for_each(|pair| pair.1 = l);
                0
            }),
            (DRAW_CLIPBOARD | CHANGE_CHAIN, Some(next)) if next != 0 => {
                SendMessageW(next, message, w, l)
            }
            _ => CallWindowProcW(OLD.get(), window, message, w, l),
        }
    }
}

fn dispatch() {
    let mut message = Message::default();
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
            DispatchMessageW(&message);
        }
    }
}

fn seen() -> Vec<(Handle, u32, u64)> {
    dispatch();
    SEEN.take()
}

fn watched(style: u32, parent: Handle) -> Handle {
    let window = window(style, parent, 0);
    OLD.set(unsafe { SetWindowLongPtrW(window, -4, procedure) });
    window
}

fn clipboard() {
    let copy = || unsafe {
        assert_ne!(OpenClipboard(0), 0);
        EmptyClipboard();
        let block = GlobalAlloc(0x42, 16);
        assert_ne!(SetClipboardData(13, block), 0);
        CloseClipboard();
    };
    let [one, two] = [0; 2].map(|_| watched(OVERLAPPED, 0));
    let insert = |window: Handle| {
        let next = unsafe { SetClipboardViewer(window) };
        NEXT.with_borrow_mut(|list| list.push((window, next)));
        next
    };
    let messages = || {
        seen()
            .into_iter()
            .map(|seen| (seen.0, seen.1))
            .collect::<Vec<_>>()
    };
    assert_eq!(insert(one), 0);
    assert_eq!(messages(), [(one, DRAW_CLIPBOARD)]);
    assert_eq!(insert(two), one);
    messages();
    copy();
    assert_eq!(messages(), [(two, DRAW_CLIPBOARD), (one, DRAW_CLIPBOARD)]);
    // Opening it without changing anything does not notify.
    unsafe {
        OpenClipboard(0);
        CloseClipboard();
        assert_eq!(messages(), []);
        // The first one learns that the other is leaving, and no longer passes it the messages.
        assert_eq!(ChangeClipboardChain(one, 0), 0);
        assert_eq!(messages(), [(two, CHANGE_CHAIN)]);
        copy();
        assert_eq!(messages(), [(two, DRAW_CLIPBOARD)]);
        assert_eq!(ChangeClipboardChain(two, 0), 1);
        copy();
        assert_eq!(messages(), []);
        // A window that no longer exists cannot remain in the chain.
        insert(one);
        DestroyWindow(one);
        assert_eq!(SetClipboardViewer(two), 0);
        DestroyWindow(two);
    }
    println!("cadena del portapapeles: bien");
}

fn mouse() {
    const MOVE: u32 = 1;
    const LEFT_DOWN: u32 = 2;
    const LEFT_UP: u32 = 4;
    const RIGHT_DOWN: u32 = 8;
    const RIGHT_UP: u32 = 0x10;
    const WHEEL: u32 = 0x800;
    const ABSOLUTE: u32 = 0x8000;
    const SHOW: i32 = 5;
    /// Without `SS_NOTIFY`, a label lets the mouse through.
    const NOTIFY: u32 = 0x100;
    let window = watched(OVERLAPPED | NOTIFY, 0);
    let place = || {
        let mut place = [0; 2];
        unsafe { GetCursorPos(&mut place) };
        place
    };
    unsafe {
        ShowWindow(window, SHOW);
        SetForegroundWindow(window);
        let (mut area, mut point) = (Rect::default(), [50, 60]);
        GetClientRect(window, &mut area);
        assert!(area.right > 100 && area.bottom > 100);
        ClientToScreen(window, &mut point);
        let size = [GetSystemMetrics(0), GetSystemMetrics(1)];
        // A little more, so that dividing the screen into 65536 does not leave it on the previous
        // one.
        let [x, y] = [0, 1].map(|i| (point[i] * 65536 + size[i] - 1) / size[i]);
        mouse_event(MOVE | ABSOLUTE, x, y, 0, 0);
        assert_eq!(place(), point);
        mouse_event(MOVE, 5, -7, 0, 0);
        assert_eq!(place(), [point[0] + 5, point[1] - 7]);
        seen();
        mouse_event(LEFT_DOWN | LEFT_UP, 0, 0, 0, 0);
        mouse_event(RIGHT_DOWN, 0, 0, 0, 0);
        mouse_event(RIGHT_UP, 0, 0, 0, 0);
        mouse_event(WHEEL, 0, 0, -120, 0);
        let expected = [
            (window, 0x201, 1),
            (window, 0x202, 0),
            (window, 0x204, 2),
            (window, 0x205, 0),
            (window, 0x20A, 0xFF88_0000),
        ];
        assert_eq!(seen(), expected);

        // The last one that has been active, among those that depend on one.
        const POPUP: u32 = 0x8000_0000;
        let popup = self::window(POPUP, window, 0);
        assert_eq!(GetLastActivePopup(window), window);
        ShowWindow(popup, SHOW);
        SetForegroundWindow(popup);
        dispatch();
        assert_eq!(GetLastActivePopup(window), popup);
        assert_eq!(GetLastActivePopup(popup), popup);
        DestroyWindow(window);
    }
    println!("ratón fingido y última ventana activa: bien");
}

/// A shaped window: it only receives the mouse where it is visible.
fn shape() {
    const NO_BORDER: u32 = 0x8000_0000;
    const SIMPLE: i32 = 2;
    const COMPLEX: i32 = 3;
    let window = window(NO_BORDER, 0, 0);
    unsafe {
        SetWindowPos(window, 0, 100, 100, 200, 100, 0x10);
        ShowWindow(window, 5);
        SetForegroundWindow(window);
        let at = |x: i32, y: i32| WindowFromPoint(Point { x, y }) == window;
        assert_eq!([at(100, 100), at(200, 150), at(299, 199)], [true; 3]);

        let mut area = Rect::default();
        assert_eq!(GetWindowRgnBox(window, &mut area), 0);
        assert_ne!(
            SetWindowRgn(window, CreateRoundRectRgn(0, 0, 201, 101, 40, 40), 1),
            0
        );
        assert_eq!(
            [at(100, 100), at(200, 150), at(299, 199)],
            [false, true, false]
        );
        assert_eq!(GetWindowRgnBox(window, &mut area), COMPLEX);
        assert_eq!(
            (area.left, area.top, area.right, area.bottom),
            (0, 0, 200, 100)
        );

        // Neither the window nor what it has inside is visible through the hole.
        assert_ne!(SetWindowRgn(window, CreateRectRgn(50, 0, 60, 100), 1), 0);
        assert_eq!(
            [at(149, 150), at(150, 150), at(160, 150)],
            [false, true, false]
        );
        assert_eq!(GetWindowRgnBox(window, &mut area), SIMPLE);

        assert_ne!(SetWindowRgn(window, 0, 1), 0);
        assert!(at(100, 100));
        DestroyWindow(window);
    }
    println!("ventana con forma: bien");
}

/// The program that owns the window `another` will drive.
pub fn wait_with_window() -> ! {
    let window = window(OVERLAPPED, 0, 0);
    unsafe {
        ShowWindow(window, 5);
        SetForegroundWindow(window);
    }
    println!("{window}");
    loop {
        dispatch();
        sleep(Duration::from_millis(5));
    }
}

/// Minimizes, restores and moves another program's window, as a taskbar does.
fn another() {
    const MINIMIZE: i32 = 6;
    const RESTORE: i32 = 9;
    const KEEP_ORDER: u32 = 4;
    const NO_ACTIVATE: u32 = 0x10;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("window")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let output = child.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut line).unwrap();
    let window: Handle = line.trim().parse().unwrap();
    // Those that do not wait take a little while.
    let soon = |done: &dyn Fn() -> bool| {
        (0..400).any(|_| {
            sleep(Duration::from_millis(5));
            done()
        })
    };
    unsafe {
        let was_visible = ShowWindow(window, MINIMIZE);
        assert_eq!((was_visible, IsIconic(window)), (1, 1));
        assert_ne!(GetForegroundWindow(), window);
        assert_ne!(ShowWindowAsync(window, RESTORE), 0);
        assert!(soon(&|| IsIconic(window) == 0));
        assert!(soon(&|| GetForegroundWindow() == window));
        ShowWindowAsync(window, MINIMIZE);
        assert!(soon(&|| IsIconic(window) != 0));
        ShowWindow(window, RESTORE);
        let flags = KEEP_ORDER | NO_ACTIVATE;
        assert_ne!(SetWindowPos(window, 0, -20, 30, 300, 200, flags), 0);
        let mut area = Rect::default();
        GetWindowRect(window, &mut area);
        let expected = Rect {
            left: -20,
            top: 30,
            right: 280,
            bottom: 230,
        };
        assert_eq!(area, expected);
    }
    child.kill().unwrap();
    child.wait().unwrap();
    println!("ventana de otro programa: bien");
}

thread_local! {
    static MENU: Cell<Handle> = const { Cell::new(0) };
    static LOOKED: Cell<bool> = const { Cell::new(false) };
}

const GREEN: u32 = 0x00_C000;
const BLUE: u32 = 0xC0_0000;

/// With the menu open, finds its items and looks at the colors of the images.
unsafe extern "system" fn look(window: Handle, _message: u32, id: u64, _time: u32) {
    unsafe {
        KillTimer(window, id);
        let popup = FindWindowW(wide("#32768").as_ptr(), std::ptr::null());
        let context = GetDC(popup);
        let mut origin = [0; 2];
        ClientToScreen(popup, &mut origin);
        let mut last = 0;
        for (item, expected) in [(1, Some(GREEN)), (2, Some(BLUE)), (3, None), (4, None)] {
            let mut info = BarInfo {
                size: size_of::<BarInfo>() as u32,
                ..Default::default()
            };
            assert_eq!(GetMenuBarInfo(popup, -4, item, &mut info), 1);
            assert_eq!(info.menu, MENU.get());
            let area = info.area;
            assert!(area.top >= last && area.bottom > area.top, "{area:?}");
            last = area.bottom;
            let found = |color: u32| {
                let row = (area.top + area.bottom) / 2 - origin[1];
                let mut columns = area.left - origin[0]..area.right - origin[0];
                columns.any(|x| GetPixel(context, x, row) == color)
            };
            for color in [GREEN, BLUE] {
                assert_eq!(found(color), expected == Some(color), "{item} {color:x}");
            }
        }
        ReleaseDC(popup, context);
        LOOKED.set(true);
        EndMenu();
    }
}

fn menu() {
    const CHECKED: u32 = 8;
    const SEPARATOR: u32 = 0x800;
    let window = window(OVERLAPPED, 0, 0);
    let bitmap = |color: u32| {
        // In bitmaps, red and blue are swapped.
        let bits = [color.swap_bytes() >> 8; 100];
        unsafe { CreateBitmap(10, 10, 1, 32, bits.as_ptr().cast()) }
    };
    let (green, blue) = (bitmap(GREEN), bitmap(BLUE));
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, 0, 1, wide("Sin marcar").as_ptr());
        AppendMenuW(menu, CHECKED, 2, wide("Marcado").as_ptr());
        AppendMenuW(menu, SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, 0, 3, wide("Sin dibujo").as_ptr());
        for item in [1, 2] {
            assert_eq!(SetMenuItemBitmaps(menu, item, 0, green, blue), 1);
        }
        MENU.set(menu);
        SetTimer(window, 1, 300, look);
        TrackPopupMenu(menu, 0, 200, 200, 0, window, std::ptr::null());
        assert!(LOOKED.get());
        DestroyMenu(menu);
        DestroyWindow(window);
    }
    println!("dibujos de los menús: bien");
}

/// The `shlwapi` shortcuts for the registry, which are never tested on a real Windows.
fn registry() {
    // A file that Windows does not have.
    if !std::fs::exists(r"C:\Windows\System32\zonas.txt").unwrap_or(false) {
        println!("atajos del registro: solo en mi-os");
        return;
    }
    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const TEXT: u32 = 1;
    const NUMBER: u32 = 4;
    const NOT_FOUND: u32 = 2;
    const MORE_DATA: u32 = 234;
    let (key, inner) = (
        wide(r"Software\prueba-mi-os"),
        wide(r"Software\prueba-mi-os\hija"),
    );
    let set = |key: &[u16], name: &str, kind, data: &[u8]| unsafe {
        let (name, size) = (wide(name), data.len() as u32);
        SHSetValueW(
            CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            kind,
            data.as_ptr(),
            size,
        )
    };
    let get = |name: &str, room: u32| {
        let (mut kind, mut size, mut data) = (9, room, [0; 64]);
        let name = wide(name);
        let error = unsafe {
            let data = data.as_mut_ptr();
            SHGetValueW(
                CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                &mut kind,
                data,
                &mut size,
            )
        };
        (error, kind, size, data[0])
    };
    // The first one creates both keys.
    assert_eq!(set(&inner, "n", TEXT, b"h\0\0\0"), 0);
    assert_eq!(set(&key, "d", NUMBER, &7u32.to_le_bytes()), 0);
    assert_eq!(get("d", 8), (0, NUMBER, 4, 7));
    assert_eq!(get("d", 2), (MORE_DATA, NUMBER, 4, 0));
    assert_eq!(get("nada", 8), (NOT_FOUND, 0, 8, 0));
    unsafe {
        let name = wide("d");
        let delete = || SHDeleteValueW(CURRENT_USER, key.as_ptr(), name.as_ptr());
        assert_eq!((delete(), delete()), (0, NOT_FOUND));
        let delete = || SHDeleteKeyW(CURRENT_USER, key.as_ptr());
        assert_eq!((delete(), delete()), (0, NOT_FOUND));
    }
    println!("atajos del registro: bien");
}

/// `DRAWITEMSTRUCT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct DrawItem {
    kind: u32,
    id: u32,
    item: u32,
    action: u32,
    state: u32,
    window: Handle,
    context: Handle,
    area: [i32; 4],
    data: u64,
}

/// `NMCUSTOMDRAW`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CustomDraw {
    window: Handle,
    id: u64,
    code: i32,
    gap: u32,
    stage: u32,
    context: Handle,
    area: [i32; 4],
    item: u64,
    state: u32,
    data: u64,
}

/// What is requested to be drawn: three numbers and the position.
type Drawn = (u32, u32, u32, [i32; 4]);

thread_local! {
    /// Control class, number, state and position of what has been requested to be drawn.
    static DRAWN: RefCell<Vec<Drawn>> = const { RefCell::new(Vec::new()) };
    static CLICKS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn painter(window: Handle, message: u32, w: u64, l: u64) -> i64 {
    const DRAW_ITEM: u32 = 0x2B;
    const NOTIFY: u32 = 0x4E;
    const COMMAND: u32 = 0x111;
    match message {
        NOTIFY => {
            // `NMCUSTOMDRAW`: the button is drawn here, over whatever it paints.
            const CUSTOM_DRAW: i32 = -12;
            const SKIP: i64 = 4;
            let draw = unsafe { *(l as *const CustomDraw) };
            assert_eq!((w, draw.code, draw.stage), (draw.id, CUSTOM_DRAW, 1));
            DRAWN.with_borrow_mut(|all| all.push((0, draw.id as u32, draw.state, draw.area)));
            unsafe { SetPixel(draw.context, 2, 2, 0x65_4321) };
            SKIP
        }
        DRAW_ITEM => {
            let draw = unsafe { *(l as *const DrawItem) };
            assert_eq!(w, draw.id as u64);
            DRAWN.with_borrow_mut(|all| all.push((draw.kind, draw.id, draw.state, draw.area)));
            unsafe { SetPixel(draw.context, 2, 2, 0x12_3456) };
            1
        }
        COMMAND => {
            CLICKS.with_borrow_mut(|all| all.push(w));
            0
        }
        _ => unsafe { CallWindowProcW(OLD.get(), window, message, w, l) },
    }
}

/// Keeps the activation messages, without anyone else learning of them.
unsafe extern "system" fn deaf(window: Handle, message: u32, w: u64, l: u64) -> i64 {
    const ACTIVATE: u32 = 6;
    match message {
        ACTIVATE => 0,
        _ => unsafe { CallWindowProcW(OLD.get(), window, message, w, l) },
    }
}

/// The keyboard goes to the active window, not to the one that asks not to be activated.
fn keyboard() {
    const POPUP: u32 = 0x8000_0000;
    const NO_ACTIVATE: u32 = 0x0800_0000;
    const SHOW: i32 = 5;
    unsafe {
        let (first, second) = (window(OVERLAPPED, 0, 0), window(OVERLAPPED, 0, 0));
        OLD.set(SetWindowLongPtrW(second, -4, deaf));
        ShowWindow(first, SHOW);
        assert_eq!((GetActiveWindow(), GetFocus()), (first, first));
        ShowWindow(second, SHOW);
        assert_eq!((GetActiveWindow(), GetFocus()), (second, second));
        let (class, name) = (wide("STATIC"), wide(""));
        let (class, name) = (class.as_ptr(), name.as_ptr());
        let quiet = CreateWindowExW(NO_ACTIVATE, class, name, POPUP, 0, 0, 9, 9, 0, 0, 0, 0);
        ShowWindow(quiet, SHOW);
        assert_eq!((GetActiveWindow(), GetFocus()), (second, second));

        // AltGr is also Control, until it is released.
        const EXTENDED: u32 = 1;
        const UP: u32 = 2;
        for (flags, is_held) in [(EXTENDED, true), (EXTENDED | UP, false)] {
            keybd_event(0xA5, 0x38, flags, 0);
            assert_eq!(
                [0x11, 0xA2, 0xA5].map(|key| GetAsyncKeyState(key) < 0),
                [is_held; 3]
            );
            sleep(Duration::from_millis(50));
            dispatch();
            assert_eq!([0x11, 0x12].map(|key| GetKeyState(key) < 0), [is_held; 2]);
        }
        for window in [quiet, second, first] {
            DestroyWindow(window);
        }
    }
    println!("teclado en la ventana activa: bien");
}

/// A button drawn by the program, and a text with another control behind it.
fn drawn_by_the_program() {
    const CHILD: u32 = 0x5000_0000;
    const OWNER_DRAWN: u32 = 0xB;
    const SET_TEXT: u32 = 0xC;
    let child = |class: &str, style: u32, x: i32, size: i32, parent: Handle, id: Handle| {
        let class = wide(class);
        let (class, name) = (class.as_ptr(), wide(""));
        let (name, style) = (name.as_ptr(), CHILD | style);
        unsafe { CreateWindowExW(0, class, name, style, x, x, size, size, parent, id, 0, 0) }
    };
    unsafe {
        let parent = window(OVERLAPPED, 0, 0);
        OLD.set(SetWindowLongPtrW(parent, -4, painter));
        let button = child("BUTTON", OWNER_DRAWN, 0, 40, parent, 77);
        ShowWindow(parent, 4);
        dispatch();
        let area = [0, 0, 40, 40];
        assert!(DRAWN.take().contains(&(4, 77, 0, area)));
        let context = GetDC(button);
        assert_eq!(GetPixel(context, 2, 2), 0x12_3456);
        ReleaseDC(button, context);
        SendMessageW(button, 0x201, 1, 0);
        dispatch();
        let pressed = DRAWN.take();
        assert!(pressed.iter().any(|drawn| drawn.2 & 1 != 0), "{pressed:?}");
        SendMessageW(button, 0x202, 0, 0);
        assert!(CLICKS.take().contains(&77));

        // A check box that the program draws is still one.
        const AUTO_CHECK: u32 = 3;
        let check = child("BUTTON", AUTO_CHECK, 200, 20, parent, 78);
        dispatch();
        assert!(DRAWN.take().contains(&(0, 78, 0, [0, 0, 20, 20])));
        let context = GetDC(check);
        assert_eq!(GetPixel(context, 2, 2), 0x65_4321);
        ReleaseDC(check, context);
        // The pointers of the system are drawn like any icon: the arrow has its line on the left and
        // nothing at the top right.
        const ARROW: u64 = 32512;
        let context = GetDC(button);
        let behind = GetPixel(context, 38, 1);
        assert_ne!(
            DrawIconEx(context, 8, 0, LoadCursorW(0, ARROW), 32, 32, 0, 0, 3),
            0
        );
        let (line, fill) = (GetPixel(context, 8, 8), GetPixel(context, 13, 13));
        assert_eq!((line, fill), (0, 0xFF_FFFF));
        assert_eq!(GetPixel(context, 38, 1), behind);
        ReleaseDC(button, context);
        SendMessageW(check, 0xF5, 0, 0);
        assert_eq!(SendMessageW(check, 0xF0, 0, 0), 1);
        assert!(CLICKS.take().contains(&78));
        DestroyWindow(check);

        // The frame is on top and paints white; the box inside has to be visible.
        let frame = child("STATIC", 0, 100, 60, parent, 0);
        let edit = child("EDIT", 0, 110, 20, parent, 0);
        // The new ones go below.
        assert_eq!((GetWindow(button, 2), GetWindow(frame, 2)), (frame, edit));
        dispatch();
        let context = GetDC(frame);
        let (inside, outside) = (GetPixel(context, 15, 15), GetPixel(context, 5, 5));
        ReleaseDC(frame, context);
        assert_ne!(inside, outside, "el marco tapa lo que tiene detrás");
        DestroyWindow(edit);
        // Changing the text repaints it.
        SendMessageW(frame, SET_TEXT, 0, wide("").as_ptr() as u64);
        dispatch();
        let context = GetDC(frame);
        assert_eq!(GetPixel(context, 15, 15), outside);
        ReleaseDC(frame, context);
        DestroyWindow(parent);
    }
    println!("dibujos del programa: bien");
}

/// On Windows, special permissions are needed to create them.
fn links(folder: &Path) {
    use std::fs;
    let (real, link) = (folder.join("real.txt"), folder.join("enlace.txt"));
    fs::write(&real, "contenido").unwrap();
    symlink_file(&real, &link).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), real);
    assert_eq!(fs::read_to_string(&link).unwrap(), "contenido");
    let own = fs::symlink_metadata(&link).unwrap();
    assert!(own.file_type().is_symlink_file() && own.len() == 0);
    let followed = fs::metadata(&link).unwrap();
    assert!(followed.is_file() && followed.len() == 9);
    let found = fs::read_dir(folder).unwrap().map(Result::unwrap);
    let mut kinds: Vec<_> = found
        .map(|entry| (entry.file_name(), entry.file_type().unwrap().is_symlink()))
        .collect();
    kinds.sort();
    assert_eq!(
        kinds,
        [("enlace.txt".into(), true), ("real.txt".into(), false)]
    );
    assert!(symlink_file(&real, &link).is_err());
    let inside = folder.join("carpeta");
    symlink_dir(folder, &inside).unwrap();
    assert_eq!(
        fs::read_to_string(inside.join("real.txt")).unwrap(),
        "contenido"
    );
    fs::remove_dir(&inside).unwrap();

    // Renaming or deleting it leaves the file there.
    let other = folder.join("otro.txt");
    fs::rename(&link, &other).unwrap();
    fs::remove_file(&other).unwrap();
    assert!(real.exists() && !other.exists());

    // Relative, and to a program.
    symlink_file("real.txt", &link).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("real.txt"));
    assert_eq!(
        fs::canonicalize(&link).unwrap(),
        fs::canonicalize(&real).unwrap()
    );
    let program = folder.join("orden.exe");
    symlink_file(r"C:\Windows\System32\ver.exe", &program).unwrap();
    let output = Command::new(&program).output().unwrap();
    assert!(output.status.success() && !output.stdout.is_empty());
    // Another name for the same file, which stays when the first one goes.
    let hard = folder.join("duro.txt");
    fs::hard_link(&real, &hard).unwrap();
    fs::write(&hard, "cambiado").unwrap();
    assert_eq!(fs::read_to_string(&real).unwrap(), "cambiado");
    assert!(fs::hard_link(&real, &hard).is_err());
    fs::remove_file(&real).unwrap();
    assert!(!link.exists() && link.is_symlink());
    assert_eq!(fs::read_to_string(&hard).unwrap(), "cambiado");
    println!("enlaces: bien");
}

/// There while a copy of this program is loaded inside this one.
pub const LOADING: &str = "SUELTAS_CARGANDO";

/// `vkd3d-proton` loads the program that opened its own, to read it. Its entry point must not run,
/// nor that of a DLL loaded as data, which can still be loaded for real afterwards.
fn loaded_to_be_read(folder: &Path) {
    const AS_DATA: u32 = 2;
    // SAFETY: there are no other threads looking at the environment.
    unsafe { std::env::set_var(LOADING, "1") };
    for (name, flags) in [("entero.exe", None), ("datos.exe", Some(AS_DATA))] {
        let copy = folder.join(name);
        std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
        let path = wide(copy.to_str().unwrap());
        // SAFETY: the text ends in a null, and the image starts with its headers.
        unsafe {
            let module = match flags {
                Some(flags) => LoadLibraryExW(path.as_ptr(), 0, flags),
                None => LoadLibraryW(path.as_ptr()),
            };
            assert_ne!(module, 0, "{name}: {}", crate::error());
            // The handles of data have the lowest bits set on Windows.
            let start = (module & !3) as *const [u8; 2];
            assert_eq!(&*start, b"MZ");
        }
        std::fs::remove_file(copy).unwrap();
    }
    // SAFETY: as before.
    unsafe { std::env::remove_var(LOADING) };

    let library = wide("winmm.dll");
    // SAFETY: the texts end in a null, and the function takes nothing.
    unsafe {
        assert_ne!(LoadLibraryExW(library.as_ptr(), 0, AS_DATA), 0);
        let module = LoadLibraryW(library.as_ptr());
        let time = GetProcAddress(module, c"timeGetTime".as_ptr().cast()).unwrap();
        assert_ne!(time(), 0);
    }
    println!("programas cargados para leerlos: bien");
}

pub fn run(folder: &Path) {
    loaded_to_be_read(folder);
    links(folder);
    clipboard();
    mouse();
    another();
    shape();
    menu();
    registry();
    keyboard();
    drawn_by_the_program();
    let (result, found) = fonts("");
    let names: Vec<&str> = found.iter().map(|font| font.0.as_str()).collect();
    println!("letras: {result} {names:?}");
    println!("de Segoe UI: {:?}", fonts("Segoe UI").1);
    let mut kind = 9;
    let alive = unsafe { IsNetworkAlive(&mut kind) };
    println!("hay red: {alive} {kind}");
}
