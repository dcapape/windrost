//! What is done from the window of VirtualBox: the pointer that goes over it, its size, the clipboard,
//! the power button and saving the state. Whoever runs the test does it when this says so: only for windrost, in a
//! virtual machine.

#![allow(non_snake_case)]

mod saved;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

const DISPLAY_CHANGE: u32 = 0x7E;
const DRAW_CLIPBOARD: u32 = 0x308;
const QUERY_END: u32 = 0x11;
const END: u32 = 0x16;
const LEFT_DOWN: u32 = 0x201;

const REBOOT: u32 = 2;
const POWER_OFF: u32 = 8;
const TEXT: u32 = 13;
const BITMAP: u32 = 2;
const IMAGE: u32 = 8;

#[repr(C)]
struct Class {
    style: u32,
    procedure: extern "system" fn(usize, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    brush: usize,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
struct Message {
    window: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: [i32; 2],
}

/// `DEVMODEW`, of which these are the numbers of the screens.
#[repr(C, align(4))]
struct Mode([u8; 220]);

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, wparam: usize, lparam: isize) -> isize;
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn ChangeDisplaySettingsW(mode: *const Mode, flags: u32) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, index: u32, mode: *mut Mode) -> i32;
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
    fn SetClipboardViewer(window: usize) -> usize;
    fn OpenClipboard(window: usize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> *mut u8;
    fn SetClipboardData(format: u32, data: *mut u8) -> *mut u8;
    fn GetClipboardSequenceNumber() -> u32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetDC(window: usize) -> usize;
    fn ReleaseDC(window: usize, context: usize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBitmap(
        context: usize,
        header: *const u32,
        flags: u32,
        bits: *const u8,
        info: *const u32,
        usage: u32,
    ) -> *mut u8;
    fn GetDIBits(
        context: usize,
        bitmap: *mut u8,
        start: u32,
        count: u32,
        bits: *mut u8,
        info: *mut u32,
        usage: u32,
    ) -> i32;
    fn GetObjectW(object: *mut u8, size: i32, target: *mut u8) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
    fn GlobalAlloc(flags: u32, size: usize) -> *mut u8;
    fn GlobalLock(memory: *mut u8) -> *mut u8;
    fn GlobalUnlock(memory: *mut u8) -> i32;
    fn GlobalSize(memory: *mut u8) -> usize;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(40) {
        if condition() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

/// Opens a window that covers the screen, in a thread of its own.
fn open_window(procedure: extern "system" fn(usize, u32, usize, isize) -> isize) -> usize {
    const VISIBLE_POPUP: u32 = 0x9000_0000;
    let (sender, receiver) = std::sync::mpsc::channel();
    spawn(move || {
        let name = wide("mi-os-virtualbox");
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: 0,
            brush: 6,
            menu: null(),
            name: name.as_ptr(),
        };
        // SAFETY: the class and the name last during the calls, and the messages are its own.
        unsafe {
            RegisterClassW(&class);
            let (name, style) = (name.as_ptr(), VISIBLE_POPUP);
            let window = CreateWindowExW(0, name, name, style, 0, 0, 640, 480, 0, 0, 0, 0);
            sender.send(window).unwrap();
            let mut message = std::mem::zeroed();
            while GetMessageW(&mut message, 0, 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    });
    receiver.recv().unwrap()
}

// --- The pointer and the size ---

/// The messages that have arrived, with their numbers.
static CLICK: AtomicU32 = AtomicU32::new(0);
static CHANGED: AtomicU32 = AtomicU32::new(0);

extern "system" fn watch(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        LEFT_DOWN => CLICK.store(lparam as u32, SeqCst),
        DISPLAY_CHANGE => CHANGED.store(lparam as u32, SeqCst),
        _ => {}
    }
    // SAFETY: they are those of the message.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn pointer() -> [i32; 2] {
    let mut point = [0; 2];
    // SAFETY: the pointer is valid during the call.
    unsafe { GetCursorPos(&mut point) };
    point
}

fn size() -> [i32; 2] {
    // SAFETY: it has no requirements.
    [0, 1].map(|index| unsafe { GetSystemMetrics(index) })
}

/// Waits for the pointer to be close to a place: a pixel may be lost on the way.
fn wait_pointer(what: &str, [x, y]: [i32; 2]) {
    println!("{what}");
    let near = |at: i32, wanted: i32| (at - wanted).abs() <= 1;
    let arrived = wait(|| {
        let [at_x, at_y] = pointer();
        near(at_x, x) && near(at_y, y)
    });
    match arrived {
        true => println!("{what}: bien"),
        false => println!("{what}: mal, {:?} en {:?}", pointer(), size()),
    }
}

fn wait_size(what: &str, wanted: [i32; 2]) {
    println!("{what}");
    let changed = (wanted[0] | wanted[1] << 16) as u32;
    let arrived = wait(|| size() == wanted && CHANGED.load(SeqCst) == changed);
    match arrived {
        true => println!("{what}: bien"),
        false => println!("{what}: mal, {:?} {:#x}", size(), CHANGED.load(SeqCst)),
    }
}

/// Changes the mode only for this program: the size and how many quarters it is turned.
fn change(width: u32, height: u32, turn: u32) -> i32 {
    const CURRENT: u32 = u32::MAX;
    const FULL_SCREEN: u32 = 4;
    let mut mode = Mode([0; 220]);
    mode.0[68] = 220;
    // SAFETY: the structure is as large as it says and lasts during the calls.
    unsafe {
        EnumDisplaySettingsW(null(), CURRENT, &mut mode);
        for (at, value) in [(84, turn), (172, width), (176, height)] {
            mode.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        // Orientation, width and height.
        mode.0[72..76].copy_from_slice(&0x18_0080_u32.to_le_bytes());
        ChangeDisplaySettingsW(&mode, FULL_SCREEN)
    }
}

fn window() {
    open_window(watch);
    println!("al empezar: {:?}", size());
    wait_pointer("poner el puntero", [300, 200]);
    wait_pointer("pulsar un sitio", [500, 400]);
    let click = wait(|| CLICK.load(SeqCst) != 0);
    println!("pulsado: {click}");

    // Where a program puts it, it stays: also when a button is pressed in the same place.
    CLICK.store(0, SeqCst);
    // SAFETY: it has no requirements.
    unsafe { SetCursorPos(50, 60) };
    println!("pulsar otra vez");
    let click = wait(|| CLICK.load(SeqCst) != 0);
    println!("sin moverlo: {click}, {:?}", pointer());

    wait_pointer("mover el ratón", [100, 120]);
    wait_pointer("poner en la esquina", [1023, 767]);

    wait_size("agrandar la ventana", [1200, 850]);
    wait_pointer("poner en la grande", [1100, 800]);
    // The card goes in steps of eight.
    wait_size("una medida rara", [1000, 701]);
    println!("demasiado grande");
    sleep(Duration::from_secs(3));
    println!("no cabe: {:?}", size());

    println!("un juego: {}, {:?}", change(800, 600, 0), size());
    println!("agrandar durante el juego");
    sleep(Duration::from_secs(3));
    println!("no se nota: {:?}", size());
    // SAFETY: without a mode, it goes back to the usual one.
    let code = unsafe { ChangeDisplaySettingsW(null(), 0) };
    println!("al acabar: {code}, {:?}", size());

    // The host does not know that it is turned: the left of its window is the top of this one.
    println!("girada: {}, {:?}", change(768, 1024, 1), size());
    wait_pointer("poner en la girada", [767 - 200, 300]);
    // SAFETY: as before.
    unsafe { ChangeDisplaySettingsW(null(), 0) };
    println!("derecha: {:?}", size());
}

// --- The clipboard ---

static DRAWN: AtomicU32 = AtomicU32::new(0);

extern "system" fn view(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        DRAW_CLIPBOARD => {
            DRAWN.fetch_add(1, SeqCst);
            0
        }
        // SAFETY: they are those of the message.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn pasted() -> Option<String> {
    // SAFETY: the memory is only read up to its size, with the clipboard open.
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let memory = GetClipboardData(TEXT);
        let mut units = Vec::new();
        if !memory.is_null() {
            let place = GlobalLock(memory).cast::<u16>();
            units = std::slice::from_raw_parts(place, GlobalSize(memory) / 2).to_vec();
            GlobalUnlock(memory);
        }
        CloseClipboard();
        let end = units.iter().position(|&unit| unit == 0)?;
        String::from_utf16(&units[..end]).ok()
    }
}

fn copy(window: usize, text: &str) {
    const MOVABLE: u32 = 2;
    let units = wide(text);
    // SAFETY: the memory has room for the units, with the clipboard open.
    let is_set = unsafe {
        OpenClipboard(window);
        EmptyClipboard();
        let memory = GlobalAlloc(MOVABLE, units.len() * 2);
        let place = GlobalLock(memory);
        std::ptr::copy_nonoverlapping(units.as_ptr().cast(), place, units.len() * 2);
        GlobalUnlock(memory);
        let is_set = SetClipboardData(TEXT, memory) != null_mut();
        CloseClipboard();
        is_set
    };
    assert!(is_set, "no se puede copiar");
}

/// The same one as that of whoever runs the test.
fn lines(count: u32) -> String {
    (0..count).map(|line| format!("línea {line}\r\n")).collect()
}

fn wait_text(what: &str, text: &str) {
    println!("{what}");
    let arrived = wait(|| pasted().as_deref() == Some(text));
    println!("{what}: {arrived}");
    if !arrived {
        // Without showing it: if the test were wrong, it could be from the computer of the user.
        println!("hay {} bytes", pasted().unwrap_or_default().len());
    }
}

fn clipboard() {
    let window = open_window(view);
    // SAFETY: the window is of this program.
    unsafe { SetClipboardViewer(window) };
    let drawn = DRAWN.load(SeqCst);
    wait_text("copiar fuera", "Año 2027: 3 € 😀\r\nsegunda línea");
    println!("se avisa: {}", DRAWN.load(SeqCst) > drawn);
    wait_text("copiar mucho fuera", &lines(40_000));

    copy(window, "De dentro: ñ, 5 € 😀\r\notra línea");
    println!("copiado dentro");
    // It does not come back as if it were new.
    // SAFETY: it has no requirements.
    let changes = || unsafe { GetClipboardSequenceNumber() };
    let before = changes();
    sleep(Duration::from_secs(3));
    println!("no vuelve: {}", changes() == before);
    wait_text("copiar otra vez fuera", "otra vez");
    copy(window, &lines(30_000));
    println!("copiado mucho dentro");
    wait_image("copiar una imagen", 61, 40);
    wait_image("copiar una imagen grande", 1601, 1000);
    // As the programs that only know the pixels do, and as those that only know bitmaps do.
    copy_image(window, 75, 30, false);
    println!("imagen copiada dentro");
    sleep(Duration::from_secs(2));
    copy_image(window, 90, 21, true);
    println!("mapa de bits copiado dentro");
    wait_text("lo último", "fin");
}

/// Blue, green and red of a pixel of the test images. Whoever runs the test has the same ones.
fn pixel(x: usize, y: usize) -> [u8; 3] {
    [(x * 7 + y) as u8, (y * 5) as u8, (x ^ y) as u8]
}

fn header(width: usize, height: usize) -> [u32; 10] {
    let size = width * height * 4;
    let numbers = [40, width, height, 1 | 32 << 16, 0, size, 0, 0, 0, 0];
    numbers.map(|number| number as u32)
}

/// The pixels of the image there is, from bottom to top and with 32 bits, if it is of that size.
fn pasted_image(width: usize, height: usize) -> Option<Vec<[u8; 4]>> {
    let mut pixels = vec![[0; 4]; width * height];
    // SAFETY: the pixels have the size that the header says, with the clipboard open.
    unsafe {
        if IsClipboardFormatAvailable(BITMAP) == 0 || OpenClipboard(0) == 0 {
            return None;
        }
        let bitmap = GetClipboardData(BITMAP);
        let mut size = [0_i32; 8];
        GetObjectW(bitmap, 32, size.as_mut_ptr().cast());
        let is_right = size[1..3] == [width as i32, height as i32];
        if is_right {
            let mut header = header(width, height);
            let (rows, target) = (height as u32, pixels.as_mut_ptr().cast());
            GetDIBits(0, bitmap, 0, rows, target, header.as_mut_ptr(), 0);
        }
        CloseClipboard();
        is_right.then_some(pixels)
    }
}

fn wait_image(what: &str, width: usize, height: usize) {
    println!("{what}");
    let is_right = |pixels: Vec<[u8; 4]>| {
        let place = |at: usize| (at % width, height - 1 - at / width);
        let mut all = pixels.iter().enumerate();
        all.all(|(at, found)| found[..3] == pixel(place(at).0, place(at).1))
    };
    let arrived = wait(|| pasted_image(width, height).is_some_and(is_right));
    println!("{what}: {arrived}");
}

fn copy_image(window: usize, width: usize, height: usize, as_bitmap: bool) {
    const MOVABLE: u32 = 2;
    const INITIALIZE: u32 = 4;
    let header = header(width, height);
    let mut data: Vec<u8> = header.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    for y in (0..height).rev() {
        for x in 0..width {
            data.extend(pixel(x, y));
            data.push(0);
        }
    }
    // SAFETY: the memory has room for the data, with the clipboard open, and the bitmap is given up.
    let is_set = unsafe {
        OpenClipboard(window);
        EmptyClipboard();
        let is_set = if as_bitmap {
            let (screen, info) = (GetDC(0), header.as_ptr());
            let bits = data[40..].as_ptr();
            let bitmap = CreateDIBitmap(screen, info, INITIALIZE, bits, info, 0);
            ReleaseDC(0, screen);
            !SetClipboardData(BITMAP, bitmap).is_null()
        } else {
            let memory = GlobalAlloc(MOVABLE, data.len());
            std::ptr::copy_nonoverlapping(data.as_ptr(), GlobalLock(memory), data.len());
            GlobalUnlock(memory);
            !SetClipboardData(IMAGE, memory).is_null()
        };
        CloseClipboard();
        is_set
    };
    assert!(is_set, "no se puede copiar la imagen");
}

// --- Turning off ---

const SAVED: &str = r"C:\Temp\virtualbox-saved.txt";
/// How many times the window still says no.
static REFUSALS: AtomicU32 = AtomicU32::new(0);

extern "system" fn decide(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        QUERY_END => {
            let refuses = REFUSALS.load(SeqCst) > 0;
            if refuses {
                REFUSALS.fetch_sub(1, SeqCst);
            }
            println!("pregunta: {}", if refuses { "no" } else { "sí" });
            !refuses as isize
        }
        END => {
            if wparam != 0 {
                fs::write(SAVED, "guardado al apagar").unwrap();
            }
            println!("decidido: {}", wparam != 0);
            0
        }
        // SAFETY: they are those of the message.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// A window whose program does nothing for it.
extern "system" fn hang(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    if message == QUERY_END {
        println!("se cuelga");
        sleep(Duration::from_secs(300));
    }
    // SAFETY: they are those of the message.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

extern "system" fn told(event: u32) -> i32 {
    println!("aviso a la consola: {event}");
    1
}

fn power() {
    let is_first = !Path::new(SAVED).exists();
    let this = std::env::current_exe().unwrap();
    REFUSALS.store(1, SeqCst);
    open_window(decide);
    if is_first {
        // Both the console and the window that hangs are of other programs.
        for mode in ["console", "hung"] {
            Command::new(&this).arg(mode).spawn().unwrap();
        }
        sleep(Duration::from_secs(2));
        println!("pulsar el botón");
        wait(|| REFUSALS.load(SeqCst) == 0);
        sleep(Duration::from_secs(3));
        // SAFETY: it takes no pointers.
        println!("pedido: {}", unsafe { ExitWindowsEx(REBOOT, 0) });
    } else {
        println!("tras reiniciar: {}", fs::read_to_string(SAVED).unwrap());
        REFUSALS.store(5, SeqCst);
        // SAFETY: it takes no pointers.
        println!("pedido otra vez: {}", unsafe {
            ExitWindowsEx(POWER_OFF, 0)
        });
        wait(|| REFUSALS.load(SeqCst) == 4);
        sleep(Duration::from_secs(1));
        println!("pulsar una vez");
        wait(|| REFUSALS.load(SeqCst) == 3);
        // Later than several presses in a row.
        sleep(Duration::from_secs(7));
        println!("insistir");
    }
    sleep(Duration::from_secs(120));
    println!("no se ha apagado");
}

fn main() {
    // Only the kernel of windrost starts programs from there.
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    match std::env::args().nth(1).as_deref() {
        Some("window") => window(),
        Some("clipboard") => clipboard(),
        Some("power") => power(),
        Some(mode @ ("saved" | "saved-all")) => {
            let server = std::env::args().nth(2).expect("falta el servidor");
            saved::saved(&server, mode == "saved-all");
        }
        Some("console") => {
            // SAFETY: the function lasts as long as the program.
            unsafe { SetConsoleCtrlHandler(told, 1) };
            sleep(Duration::from_secs(300));
        }
        Some("hung") => {
            open_window(hang);
            sleep(Duration::from_secs(300));
        }
        _ => println!("falta qué probar"),
    }
}
