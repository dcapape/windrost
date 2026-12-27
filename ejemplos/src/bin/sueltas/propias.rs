//! Lo que solo se prueba en mi-os. Si algo no es como debe, el programa termina con error.

use crate::ventanas::{
    AppendMenuW, BarInfo, CreateBitmap, CreatePopupMenu, DestroyMenu, GetMenuBarInfo, Handle,
    OVERLAPPED, Rect, SetMenuItemBitmaps, fonts, window,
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

type Timer = unsafe extern "system" fn(Handle, u32, u64, u32);
type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> i64;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetWindowLongPtrW(window: Handle, index: i32, value: Procedure) -> usize;
    fn CallWindowProcW(old: usize, window: Handle, message: u32, w: u64, l: u64) -> i64;
    fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> i64;
    fn PeekMessageW(message: *mut Message, window: Handle, a: u32, b: u32, remove: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> i64;
    fn DestroyWindow(window: Handle) -> i32;
    fn ShowWindow(window: Handle, how: i32) -> i32;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn GetForegroundWindow() -> Handle;
    fn ShowWindowAsync(window: Handle, how: i32) -> i32;
    fn SetWindowPos(w: Handle, after: Handle, x: i32, y: i32, w: i32, h: i32, f: u32) -> i32;
    fn IsIconic(window: Handle) -> i32;
    fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    fn GetLastActivePopup(window: Handle) -> Handle;
    fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    fn ClientToScreen(window: Handle, point: *mut [i32; 2]) -> i32;
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn mouse_event(flags: u32, x: i32, y: i32, data: i32, extra: usize);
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
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> usize;
}

#[link(name = "sensapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsNetworkAlive(kind: *mut u32) -> i32;
}

const DRAW_CLIPBOARD: u32 = 0x308;
const CHANGE_CHAIN: u32 = 0x30D;
const MOUSE: std::ops::RangeInclusive<u32> = 0x201..=0x20A;

thread_local! {
    /// La ventana, el mensaje y su primer dato.
    static SEEN: RefCell<Vec<(Handle, u32, u64)>> = const { RefCell::new(Vec::new()) };
    static OLD: Cell<usize> = const { Cell::new(0) };
    /// La ventana que sigue a cada una en la cadena del portapapeles.
    static NEXT: RefCell<Vec<(Handle, Handle)>> = const { RefCell::new(Vec::new()) };
}

/// Hace lo que tiene que hacer una ventana de la cadena: pasar los avisos a la siguiente.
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
    // Abrirlo sin cambiar nada no avisa.
    unsafe {
        OpenClipboard(0);
        CloseClipboard();
        assert_eq!(messages(), []);
        // La primera se entera de que la otra se va, y ya no le pasa los avisos.
        assert_eq!(ChangeClipboardChain(one, 0), 0);
        assert_eq!(messages(), [(two, CHANGE_CHAIN)]);
        copy();
        assert_eq!(messages(), [(two, DRAW_CLIPBOARD)]);
        assert_eq!(ChangeClipboardChain(two, 0), 1);
        copy();
        assert_eq!(messages(), []);
        // Una ventana que ya no está no puede seguir en la cadena.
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
    /// Sin `SS_NOTIFY`, un rótulo deja pasar el ratón.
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
        // Un poco más, para que al repartir la pantalla en 65536 no se quede en el anterior.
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

        // La última que ha estado activa, entre las que dependen de una.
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

/// El programa que lleva la ventana que manejará `another`.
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

/// Minimiza, recupera y mueve la ventana de otro programa, como hace una barra de tareas.
fn another() {
    const MINIMIZE: i32 = 6;
    const RESTORE: i32 = 9;
    const KEEP_ORDER: u32 = 4;
    const NO_ACTIVATE: u32 = 0x10;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("ventana")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let output = child.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut line).unwrap();
    let window: Handle = line.trim().parse().unwrap();
    // Las que no esperan tardan un poco.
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

/// Con el menú abierto, busca sus elementos y mira los colores de los dibujos.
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
        // En los mapas de bits, el rojo y el azul van al revés.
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

/// En Windows hacen falta permisos especiales para crearlos.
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
    let kinds: Vec<_> = found
        .map(|entry| (entry.file_name(), entry.file_type().unwrap().is_symlink()))
        .collect();
    assert_eq!(
        kinds,
        [("real.txt".into(), false), ("enlace.txt".into(), true)]
    );
    assert!(symlink_file(&real, &link).is_err());
    assert!(symlink_dir(folder, folder.join("carpeta")).is_err());

    // Al cambiarlo de nombre o borrarlo, el archivo sigue ahí.
    let other = folder.join("otro.txt");
    fs::rename(&link, &other).unwrap();
    fs::remove_file(&other).unwrap();
    assert!(real.exists() && !other.exists());

    // Relativo, y a un programa.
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
    fs::remove_file(&real).unwrap();
    assert!(!link.exists() && link.is_symlink());
    println!("enlaces: bien");
}

pub fn run(folder: &Path) {
    links(folder);
    clipboard();
    mouse();
    another();
    menu();
    let (result, found) = fonts("");
    let names: Vec<&str> = found.iter().map(|font| font.0.as_str()).collect();
    println!("letras: {result} {names:?}");
    println!("de Segoe UI: {:?}", fonts("Segoe UI").1);
    let mut kind = 9;
    let alive = unsafe { IsNetworkAlive(&mut kind) };
    println!("hay red: {alive} {kind}");
}
