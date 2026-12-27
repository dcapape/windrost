//! Teclas y ratón fingidos, ventanas que no responden e iconos en PNG.

use crate::{GetLastError, Handle, check, sleep, wide};
use std::ptr::null_mut;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// `INPUT`, con lo del ratón y lo del teclado en los mismos sitios.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Input {
    kind: u32,
    reserved: u32,
    first: i32,
    second: i32,
    third: i32,
    flags: u32,
    time: u32,
    extra: u64,
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: Handle,
    message: u32,
    rest: [u64; 5],
}

#[repr(C)]
#[derive(Default)]
struct BitmapHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    rest: [u32; 6],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateIconFromResourceEx(
        data: *const u8,
        size: u32,
        is_icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        module: Handle,
        parameter: usize,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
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
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn GetWindowTextW(window: Handle, text: *mut u16, size: i32) -> i32;
    fn IsHungAppWindow(window: Handle) -> i32;
    fn PrivateExtractIconsW(
        name: *const u16,
        index: i32,
        width: i32,
        height: i32,
        icons: *mut Handle,
        ids: *mut u32,
        count: u32,
        flags: u32,
    ) -> u32;
    fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        first: u32,
        last: u32,
        remove: u32,
    ) -> i32;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn SendMessageTimeoutW(
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        ms: u32,
        result: *mut usize,
    ) -> isize;
    fn SetFocus(window: Handle) -> Handle;
    fn SetForegroundWindow(window: Handle) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn CreateDIBSection(
        context: Handle,
        info: *const BitmapHeader,
        usage: u32,
        bits: *mut *mut u32,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn SelectObject(context: Handle, object: Handle) -> Handle;
}

/// `SHFILEINFOW`.
#[repr(C)]
struct FileInfo {
    icon: Handle,
    index: i32,
    attributes: u32,
    names: [u16; 340],
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHGetFileInfoW(
        path: *const u16,
        attributes: u32,
        target: *mut FileInfo,
        size: u32,
        flags: u32,
    ) -> usize;
}

const VISIBLE: u32 = 0x1000_0000;

fn window(class: &str) -> Handle {
    let (class, title) = (wide(class), wide(""));
    let style = VISIBLE | 0x00CF_0000;
    // SAFETY: los textos duran toda la llamada.
    unsafe {
        let (class, title) = (class.as_ptr(), title.as_ptr());
        CreateWindowExW(0, class, title, style, 100, 100, 300, 80, 0, 0, 0, 0)
    }
}

/// Atiende los mensajes de este hilo durante un rato.
fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let mut message = Message::default();
    while Instant::now() < end {
        // SAFETY: el mensaje es válido durante las llamadas.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        sleep(10);
    }
}

fn pretend() {
    const EXTENDED: i32 = 1;
    const UP: i32 = 2;
    const UNICODE: i32 = 4;
    const SCAN: i32 = 8;
    const SHIFT: u16 = 0x10;
    const LEFT: u16 = 0x25;
    let key = |key: u16, scan: u16, flags: i32| Input {
        kind: 1,
        first: (key as u32 | (scan as u32) << 16) as i32,
        second: flags,
        ..Input::default()
    };
    let press = |code: u16| [key(code, 0, 0), key(code, 0, UP)];
    let edit = window("EDIT");
    // SAFETY: los punteros son válidos durante las llamadas.
    unsafe {
        SetForegroundWindow(edit);
        SetFocus(edit);
        pump(200);
        let mut keys = vec![key(SHIFT, 0, 0)];
        keys.extend(press(b'H' as u16));
        keys.push(key(SHIFT, 0, UP));
        keys.extend(press(b'O' as u16));
        keys.extend(press(b'A' as u16));
        keys.extend(press(LEFT));
        // La «l» por su sitio en el teclado, y dos caracteres que no están en él.
        keys.extend([key(0, 0x26, SCAN), key(0, 0x26, SCAN | UP)]);
        for unit in "→ж".encode_utf16() {
            keys.extend([key(0, unit, UNICODE), key(0, unit, UNICODE | UP)]);
        }
        // El fin de línea de las ampliadas, y detrás una más.
        keys.extend([
            key(0, 0x4F, SCAN | EXTENDED),
            key(0, 0x4F, SCAN | EXTENDED | UP),
        ]);
        keys.extend(press(b'9' as u16));
        let sent = SendInput(keys.len() as u32, keys.as_ptr(), size_of::<Input>() as i32);
        check("teclas aceptadas", sent as usize == keys.len());
        pump(500);
        let mut text = [0; 64];
        let length = GetWindowTextW(edit, text.as_mut_ptr(), 64);
        println!(
            "escrito: {:?}",
            String::from_utf16_lossy(&text[..length as usize])
        );

        const MOVE: u32 = 1;
        const ABSOLUTE: u32 = 0x8000;
        let half = Input {
            first: 32768,
            second: 32768,
            flags: MOVE | ABSOLUTE,
            ..Input::default()
        };
        let step = Input {
            first: 5,
            second: -7,
            flags: MOVE,
            ..Input::default()
        };
        let mut places = [[0; 2]; 2];
        for (input, place) in [half, step].iter().zip(&mut places) {
            SendInput(1, input, size_of::<Input>() as i32);
            GetCursorPos(place);
        }
        let [before, after] = places;
        // Tiene efecto antes de que la función vuelva.
        println!("ratón: {:?}", [after[0] - before[0], after[1] - before[1]]);
        println!("tamaño malo: {} {}", SendInput(1, &half, 8), GetLastError());
        DestroyWindow(edit);
    }
}

fn hung() {
    const ABORT_IF_HUNG: u32 = 2;
    let (tell, told) = mpsc::channel();
    let owner = thread::spawn(move || {
        let window = window("STATIC");
        pump(200);
        tell.send(window).unwrap();
        sleep(7000);
        pump(1500);
    });
    let other = told.recv().unwrap();
    // SAFETY: si la ventana no es válida, las llamadas fallan.
    unsafe {
        println!("al principio: {}", IsHungAppWindow(other));
        sleep(6000);
        println!("sin atenderla: {}", IsHungAppWindow(other));
        let start = Instant::now();
        let answer = SendMessageTimeoutW(other, 0, 0, 0, ABORT_IF_HUNG, 10_000, null_mut());
        println!("mensaje: {answer} {}", GetLastError());
        check("sin esperar", start.elapsed().as_millis() < 500);
        sleep(1500);
        println!("otra vez atenta: {}", IsHungAppWindow(other));
    }
    owner.join().unwrap();
}

const SIDE: usize = 16;

/// Los colores con los que se ve un icono, en 16x16 y sobre negro.
fn seen(icon: Handle) -> Vec<u32> {
    let header = BitmapHeader {
        size: 40,
        width: SIDE as i32,
        height: -(SIDE as i32),
        planes: 1,
        depth: 32,
        ..BitmapHeader::default()
    };
    let side = SIDE as i32;
    let mut bits = null_mut();
    // SAFETY: la imagen mide lo que se ha pedido.
    unsafe {
        let context = CreateCompatibleDC(0);
        let bitmap = CreateDIBSection(0, &header, 0, &mut bits, 0, 0);
        SelectObject(context, bitmap);
        DrawIconEx(context, 0, 0, icon, side, side, 0, 0, 3);
        let pixels = std::slice::from_raw_parts(bits, SIDE * SIDE);
        pixels.iter().map(|color| color & 0xFF_FFFF).collect()
    }
}

/// El icono que lleva cada programa.
fn programs() {
    const ICON: u32 = 0x100;
    const SMALL: u32 = 1;
    let shown = |path: &str, size: u32| {
        let path = wide(path);
        let mut info = FileInfo {
            icon: 0,
            index: 0,
            attributes: 0,
            names: [0; 340],
        };
        let length = size_of::<FileInfo>() as u32;
        // SAFETY: los punteros son válidos durante la llamada.
        unsafe { SHGetFileInfoW(path.as_ptr(), 0, &mut info, length, ICON | size) };
        seen(info.icon)
    };
    let is_drawn = |icon: &[u32]| icon.iter().any(|&color| color != 0);
    for (name, path) in [
        ("taskman", r"C:\Windows\Taskman\taskman.exe"),
        ("notepad0", r"C:\Windows\Notepad0\notepad0.exe"),
        // Este solo abre el anterior, pero se ve igual.
        ("su lanzador", r"C:\Windows\Unix\notepad0.exe"),
    ] {
        let text = wide(path);
        // SAFETY: el texto dura toda la llamada, y no se pide ninguno.
        let count =
            unsafe { PrivateExtractIconsW(text.as_ptr(), 0, 0, 0, null_mut(), null_mut(), 0, 0) };
        println!("iconos de {name}: {count}");
        for size in [0, SMALL] {
            let plain = shown(r"C:\Pruebas\vigilancia.exe", size);
            let own = shown(path, size);
            check("icono corriente", is_drawn(&plain));
            check("icono propio", is_drawn(&own) && own != plain);
        }
    }
}

/// El mismo dibujo guardado de tres maneras.
fn pictures() {
    const VERSION: u32 = 0x3_0000;
    let palette = |index: u32| {
        let [r, g, b] = [index * 16 + 8, 255 - index * 13, index * index * 3 % 256];
        0xFF00_0000 | r << 16 | g << 8 | b
    };
    let expected = |x: u32, y: u32| match (x * 3 + y * 5 + (x & y)) % 16 {
        0 => 0, // transparente
        index => palette(index),
    };
    let files: [(&str, &[u8]); 3] = [
        ("PNG en color", include_bytes!("color.png")),
        ("PNG con paleta", include_bytes!("paleta.png")),
        ("PNG entrelazado", include_bytes!("entrelazado.png")),
    ];
    for (name, data) in files {
        let (start, size, side) = (data.as_ptr(), data.len() as u32, SIDE as i32);
        // SAFETY: los datos duran toda la llamada.
        let icon = unsafe { CreateIconFromResourceEx(start, size, 1, VERSION, side, side, 0) };
        let right = (0..SIDE * SIDE).map(|at| {
            let color = expected((at % SIDE) as u32, (at / SIDE) as u32);
            color & 0xFF_FFFF
        });
        check(name, icon != 0 && right.eq(seen(icon)));
    }
    let broken = [&include_bytes!("color.png")[..60], &[0; 40]].concat();
    // SAFETY: igual que arriba.
    let icon = unsafe {
        CreateIconFromResourceEx(broken.as_ptr(), broken.len() as u32, 1, VERSION, 0, 0, 0)
    };
    println!("PNG roto: {icon}");
}

pub fn run() {
    pretend();
    hung();
    pictures();
    programs();
}
