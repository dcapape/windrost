//! The keyboards: what each layout types, as programs ask for it, and changing them from the
//! settings window, with the keys and by restarting. Who presses the keys is
//! `cargo xtask test settings-keyboard`.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::ffi::c_void;
use std::io::{Write, stdin, stdout};
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use window::{Result, after, choose, controls, drag, open, power, press, row_of, rows, wait, wide};

/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-keyboard";

const SHIFT: usize = 0x10;
const CONTROL: usize = 0x11;
const ALT: usize = 0x12;
const CAPITALS: usize = 0x14;

#[link(name = "user32")]
unsafe extern "system" {
    fn ActivateKeyboardLayout(layout: usize, flags: u32) -> usize;
    fn GetKeyNameTextW(key: i32, target: *mut u16, size: i32) -> i32;
    fn GetKeyboardLayout(thread: u32) -> usize;
    fn GetKeyboardLayoutList(count: i32, target: *mut usize) -> i32;
    fn GetKeyboardLayoutNameW(target: *mut u16) -> i32;
    fn LoadKeyboardLayoutW(name: *const u16, flags: u32) -> usize;
    fn MapVirtualKeyExW(code: u32, kind: u32, layout: usize) -> u32;
    fn SystemParametersInfoW(action: u32, value: u32, target: *mut c_void, flags: u32) -> i32;
    fn ToUnicodeEx(
        key: u32,
        scan: u32,
        state: *const [u8; 256],
        target: *mut u16,
        size: i32,
        flags: u32,
        layout: usize,
    ) -> i32;
    fn UnloadKeyboardLayout(layout: usize) -> i32;
    fn VkKeyScanExW(unit: u16, layout: usize) -> i16;
}

fn name() -> String {
    let mut name = [0; 9];
    unsafe { GetKeyboardLayoutNameW(name.as_mut_ptr()) };
    String::from_utf16_lossy(&name[..8])
}

fn list() -> Vec<String> {
    unsafe {
        let mut all = vec![0; GetKeyboardLayoutList(0, null_mut()) as usize];
        GetKeyboardLayoutList(all.len() as i32, all.as_mut_ptr());
        all.iter()
            .map(|one| format!("{:08X}", *one as u32))
            .collect()
    }
}

/// What a series of keys gives, each one with those that go with it.
fn typed(layout: usize, keys: &[(u32, &[usize])]) -> String {
    let mut all = String::new();
    for (key, with) in keys {
        let mut state = [0; 256];
        for &other in *with {
            state[other] = if other == CAPITALS { 1 } else { 0x80 };
        }
        let mut units = [0; 8];
        let count = unsafe { ToUnicodeEx(*key, 0, &state, units.as_mut_ptr(), 8, 0, layout) };
        match count {
            -1 => all += "…",
            count => all += &String::from_utf16_lossy(&units[..count.max(0) as usize]),
        }
    }
    all
}

fn number(action: u32) -> i32 {
    let mut value = -1;
    unsafe { SystemParametersInfoW(action, 0, (&raw mut value).cast(), 0) };
    value
}

/// `STICKYKEYS` and `TOGGLEKEYS`.
fn flags(action: u32) -> u32 {
    let mut structure = [8u32, 0];
    unsafe { SystemParametersInfoW(action, 8, (&raw mut structure).cast(), 0) };
    structure[1]
}

fn filter() -> [u32; 6] {
    let mut structure = [24u32, 0, 0, 0, 0, 0];
    unsafe { SystemParametersInfoW(0x32, 24, (&raw mut structure).cast(), 0) };
    structure
}

const STICKY: u32 = 0x3A;
const TOGGLE: u32 = 0x34;
const DELAY: u32 = 0x16;
const SPEED: u32 = 0x0A;

/// What is written in the field of the page, once the keys have been pressed.
fn field(size: usize) -> String {
    let text = || after("Prueba aquí", 1).1;
    wait(|| text().chars().count() >= size);
    // In case there are more.
    sleep(Duration::from_millis(500));
    text()
}

fn say(text: &str) {
    println!("{text}");
    stdout().flush().ok();
}

fn read_line() -> String {
    let mut line = String::new();
    stdin().read_line(&mut line).ok();
    line.trim_end().to_owned()
}

fn functions() {
    println!("al empezar: {} {:?}", name(), list());
    let spanish = unsafe { GetKeyboardLayout(0) };
    println!("sin signo: {spanish:x}");
    let all = [
        "00000407", "0000040C", "00020409", "00010409", "00000419", "00000408", "0001041F",
    ];
    let [
        german,
        french,
        international,
        dvorak,
        russian,
        greek,
        turkish,
    ] = all.map(|id| {
        let handle = unsafe { LoadKeyboardLayoutW(wide(id).as_ptr(), 0) };
        println!("{id}: {handle:x}");
        handle
    });
    println!("siguen: {} {}", name(), list().len());
    println!("no hay: {:x}", unsafe {
        LoadKeyboardLayoutW(wide("00009999").as_ptr(), 0)
    });
    let (q, y, two, comma) = (0x51, 0x59, 0x32, 0xBC);
    let keys: &[(u32, &[usize])] = &[
        (q, &[]),
        (y, &[SHIFT]),
        (two, &[]),
        (comma, &[]),
        (0x45, &[CONTROL, ALT]),
        (0x30, &[SHIFT, CAPITALS]),
        (0x31, &[CAPITALS]),
        (0x49, &[CAPITALS]),
    ];
    for (which, layout) in [
        ("español", spanish),
        ("alemán", german),
        ("francés", french),
        ("dvorak", dvorak),
        ("ruso", russian),
        ("griego", greek),
        ("turco", turkish),
    ] {
        println!("{which}: {:?}", typed(layout, keys));
    }
    let space: (u32, &[usize]) = (0x20, &[]);
    let a: (u32, &[usize]) = (0x41, &[]);
    let quote: (u32, &[usize]) = (0xDE, &[]);
    let accents = [
        typed(spanish, &[quote, a]),
        typed(spanish, &[quote, space]),
        typed(spanish, &[quote, quote]),
        typed(spanish, &[quote, (0x58, &[])]),
        typed(international, &[quote, a]),
        typed(international, &[quote, (0x43, &[])]),
        typed(french, &[(0xDD, &[]), (0x45, &[])]),
        typed(greek, &[(0xBA, &[]), a]),
    ];
    println!("acentos: {accents:?}");
    println!(
        "qué tecla: {:x} {:x} {:x} {:x}",
        unsafe { VkKeyScanExW('@' as u16, spanish) },
        unsafe { VkKeyScanExW('@' as u16, german) },
        unsafe { VkKeyScanExW('ж' as u16, russian) },
        unsafe { VkKeyScanExW('ж' as u16, german) },
    );
    println!(
        "códigos: {:x} {:x} {:x} {:x}",
        unsafe { MapVirtualKeyExW(0x15, 1, german) },
        unsafe { MapVirtualKeyExW(q, 0, french) },
        unsafe { MapVirtualKeyExW(0xE038, 3, spanish) },
        unsafe { MapVirtualKeyExW(0x5B, 4, spanish) },
    );
    let mut text = [0; 40];
    let mut key_name = |code: i32| {
        let size = unsafe { GetKeyNameTextW(code, text.as_mut_ptr(), 40) };
        String::from_utf16_lossy(&text[..size as usize])
    };
    let names = [
        0x0E << 16,
        0x2A << 16,
        1 << 24 | 0x4B << 16,
        0x27 << 16,
        0x3B << 16,
    ];
    println!("nombres: {:?}", names.map(&mut key_name));
    unsafe {
        println!(
            "se usa: {:x} {}",
            ActivateKeyboardLayout(russian, 0),
            name()
        );
        println!(
            "la siguiente: {:x} {}",
            ActivateKeyboardLayout(1, 0),
            name()
        );
        println!("la de antes: {:x} {}", ActivateKeyboardLayout(0, 0), name());
        ActivateKeyboardLayout(spanish, 0);
        let all = [
            german,
            french,
            international,
            dvorak,
            russian,
            greek,
            turkish,
        ];
        println!("fuera: {:?}", all.map(|one| UnloadKeyboardLayout(one)));
        println!("la última: {}", UnloadKeyboardLayout(spanish));
    }
    println!("quedan: {} {:?}", name(), list());
}

/// The rows of the page that have a button to remove them.
fn removable() -> Vec<String> {
    let all = controls();
    let buttons = all
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| text == "Quitar");
    buttons.map(|(at, _)| all[at - 2].1.clone()).collect()
}

/// Chooses a layout from the list by its name.
fn add(name: &str) {
    let Some(row) = row_of("Distribución", name) else {
        return println!("no está {name}");
    };
    choose(("Distribución", 262), row);
    press(after("Añadir", 0).0);
    if !wait(|| removable().iter().any(|one| one == name)) {
        println!("no se añade {name}: {:?}", removable());
    }
}

/// The layout in use, in the taskbar, and changing it by pressing it.
fn taskbar() -> Result {
    let mut shell = Command::new(r"C:\Windows\RustShell\rust-shell.exe").spawn()?;
    let mut settings = open("distribuciones", "Distribuciones")?;
    add("Alemán");
    open("teclado", "Teclado")?.wait()?;
    // Until it is drawn, and the pointer is on it.
    sleep(Duration::from_secs(8));
    say("pulsa la barra.");
    let is_changed = wait(|| name() == "00000407");
    let is_seen = wait(|| after("Distribución", 1).1 == "Alemán");
    println!("con un clic: {is_changed} {is_seen}");
    sleep(Duration::from_secs(3));
    say("otra vez.");
    println!("con otro: {}", wait(|| name() == "0000040A"));
    settings.kill()?;
    shell.kill()?;
    Ok(())
}

fn main() -> Result {
    if std::env::args().nth(1).as_deref() == Some("taskbar") {
        return taskbar();
    }
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!("tras reiniciar: {} {:?}", name(), list());
        println!("se repite: {} {}", number(DELAY), number(SPEED));
        println!(
            "ayudas: {:x} {:x} {:x}",
            flags(STICKY),
            flags(TOGGLE),
            filter()[1]
        );
        say("escribe en la consola: ");
        println!("en la consola: {:?}", read_line());
        return power("/s");
    }
    functions();
    println!("se repite: {} {}", number(DELAY), number(SPEED));

    let mut settings = open("ms-settings:typing", "Teclado")?;
    let start = std::time::Instant::now();
    let read = (0..50).map(|_| controls().len()).sum::<usize>();
    println!(
        "leer: {} µs cada uno de {read}",
        start.elapsed().as_micros() / read as u128
    );
    println!("distribución: {}", after("Distribución", 1).1);
    println!("retraso: {}", after("Repetir tras", 2).1);
    println!("velocidad: {}", after("Velocidad", 2).1);
    say("escribe en español.");
    println!("escrito: {:?}", field(6));
    say("mantén pulsada.");
    let fast = field(20).chars().filter(|&c| c == 'x').count();
    drag(after("Repetir tras", 1).0, 80, 250);
    drag(after("Velocidad", 1).0, 206, 5);
    println!(
        "más despacio: {} {}, {}, {}",
        number(DELAY),
        number(SPEED),
        after("Repetir tras", 2).1,
        after("Velocidad", 2).1
    );
    say("mantén otra vez.");
    sleep(Duration::from_millis(3000));
    let slow = field(0).chars().filter(|&c| c == 'w').count();
    // A busy computer repeats fewer times.
    let is_right = fast > 2 * slow && (2..=5).contains(&slow);
    println!("repetidas: {is_right}");
    if !is_right {
        println!("    {fast} y {slow}");
    }
    say("foto del teclado.");
    sleep(Duration::from_millis(2500));

    // The window that is open changes its page.
    let mut second = open("distribuciones", "Distribuciones")?;
    println!("la segunda acaba: {}", second.wait()?.success());
    println!("hay para añadir: {}", rows("Distribución") > 100);
    println!("al principio: {:?}", removable());
    add("Alemán");
    add("Griego");
    println!("añadidas: {:?} {:?}", removable(), list());
    println!("en uso: {}", name());
    say("foto de las distribuciones.");
    sleep(Duration::from_millis(2500));

    let mut second = open("teclado", "Teclado")?;
    second.wait()?;
    say("cambia con Windows.");
    println!("con Windows y espacio: {:?}", field(4));
    println!("se ve: {}", wait(|| after("Distribución", 1).1 == "Griego"));
    say("cambia con Alt.");
    println!("con Alt y Mayús: {:?}", field(7));
    say("vuelve.");
    println!("la primera otra vez: {:?} {}", field(8), name());

    let mut second = open("distribuciones", "Distribuciones")?;
    second.wait()?;
    choose(("Predeterminada", 261), 1);
    println!(
        "predeterminada: {} {}",
        wait(|| removable().first().is_some_and(|one| one == "Alemán")),
        name()
    );
    let greek = after("Griego", 2).0;
    press(greek);
    println!("quitada: {} {:?}", wait(|| removable().len() == 2), list());

    let mut second = open("accesibilidad", "Accesibilidad")?;
    second.wait()?;
    press(after("Teclas especiales", 1).0);
    println!("teclas especiales: {:x}", flags(STICKY));
    let mut second = open("teclado", "Teclado")?;
    second.wait()?;
    say("de una en una.");
    println!("de una en una: {:?}", field(6));
    say("dos a la vez.");
    println!("dos a la vez: {:?} {:x}", field(8), flags(STICKY));

    let mut second = open("accesibilidad", "Accesibilidad")?;
    second.wait()?;
    press(after("Teclas de bloqueo", 1).0);
    drag(after("Repetida antes de", 1).0, 13, 110);
    press(after("Filtrar teclas", 1).0);
    let [_, on, wait_time, _, _, bounce] = filter();
    println!(
        "filtro: {on:x} {wait_time} {}, bloqueo: {:x}",
        (800..=1200).contains(&bounce),
        flags(TOGGLE)
    );
    say("foto de la accesibilidad.");
    sleep(Duration::from_millis(2500));
    let mut second = open("teclado", "Teclado")?;
    second.wait()?;
    say("dos veces seguidas.");
    println!("dos veces seguidas: {:?}", field(2));
    let mut second = open("accesibilidad", "Accesibilidad")?;
    second.wait()?;
    drag(after("Mantener al menos", 1).0, 13, 60);
    let [_, _, wait_time, _, _, bounce] = filter();
    println!("solo uno: {} {bounce}", (200..=1000).contains(&wait_time));
    let mut second = open("teclado", "Teclado")?;
    second.wait()?;
    say("corta y larga.");
    println!("corta y larga: {:?}", field(1));
    press_filter()?;
    say("cierra la ventana.");
    println!("cerrada: {:?}", settings.wait()?.code());
    std::fs::write(MARK, "")?;
    power("/r")
}

/// Turns the filter off.
fn press_filter() -> Result {
    open("accesibilidad", "Accesibilidad")?.wait()?;
    press(after("Filtrar teclas", 1).0);
    Ok(())
}
