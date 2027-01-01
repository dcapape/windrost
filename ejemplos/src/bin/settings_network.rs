//! Opens the network pages of the settings window and checks that what is typed in them changes the
//! card and the proxy. Who types is `cargo xtask test settings-network`. It leaves things changed:
//! only for windrost.

#![allow(non_snake_case)]

use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

// That of `C:\Windows` opens this one and ends, so it could not be closed from here.
const PROGRAM: &str = r"C:\Program Files\Gestor\configuracion\configuracion.exe";
const CLASS: &str = "WindrostSettings";

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn IsWindowVisible(window: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn window() -> Option<usize> {
    // SAFETY: the name ends in a null.
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// What its controls say, in order.
fn texts(window: usize) -> Vec<String> {
    const GET_TEXT: u32 = 0xD;
    let mut all = Vec::new();
    let mut control = 0;
    loop {
        let mut text = [0; 256];
        // SAFETY: how much fits is given.
        let size = unsafe {
            control = FindWindowExW(window, control, null(), null());
            if control == 0 {
                return all;
            }
            SendMessageW(control, GET_TEXT, text.len(), text.as_mut_ptr() as usize)
        };
        all.push(String::from_utf16_lossy(&text[..size.max(0) as usize]));
    }
}

/// What goes after a name.
fn value(window: usize, name: &str) -> String {
    let all = texts(window);
    let at = all.iter().position(|text| text == name);
    at.and_then(|at| all.get(at + 1).cloned())
        .unwrap_or_default()
}

/// Waits until something happens, for as long as whoever types may take.
fn wait(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(100));
    }
    false
}

fn output(program: &str, arguments: &[&str]) -> String {
    let path = format!(r"C:\Windows\System32\{program}.exe");
    let output = Command::new(path).args(arguments).output();
    output.map_or_else(
        |error| error.to_string(),
        |output| String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// Goes to a page and says that it can be typed in.
fn page(name: &str, row: &str) -> usize {
    let mut order = Command::new(PROGRAM);
    let mut child = order.arg(name).spawn().expect("no se abre");
    let is_shown = || window().is_some_and(|window| texts(window).iter().any(|text| text == row));
    println!("se ve {name}: {}", wait(is_shown));
    // The first one is the window itself, and does not end.
    let _ = child.try_wait();
    sleep(Duration::from_millis(500));
    println!("escribe en {name}");
    window().unwrap_or_default()
}

/// Is all of that in what `ipconfig` says?
fn has(all: &[&str]) -> bool {
    let text = output("ipconfig", &["/all"]);
    all.iter().all(|one| text.contains(one))
}

fn main() {
    // The network may still be answering.
    wait(|| has(&["10.0.2.15"]));
    let open = page("red", "Dirección física");
    for name in [
        "Estado",
        "Dirección IPv4",
        "Puerta de enlace",
        "Servidores DNS",
    ] {
        println!("{name}: {}", value(open, name).replace("\r\n", ", "));
    }
    let state = |wanted: &str| wait(|| value(open, "Estado").starts_with(wanted));
    println!("cambia de nombre: {}", wait(|| has(&["Ethernet Casa:"])));
    println!("apagar la tarjeta");
    println!("se apaga: {}", state("Deshabilitado"));
    println!("encender la tarjeta");
    println!("se enciende: {}", state("Conectado"));
    println!("otra vez con dirección: {}", wait(|| has(&["10.0.2.15"])));
    println!("elegir la red privada");
    let category = || output("netsh", &["interface", "show", "category"]);
    println!("es privada: {}", wait(|| category().contains("privada")));
    sleep(Duration::from_secs(2));

    page("ipv4", "Máscara de subred");
    println!("IPv4 a mano: {}", wait(|| has(&["10.0.2.77", "9.9.9.9"])));
    println!("volver a la automática");
    println!(
        "IPv4 automática: {}",
        wait(|| has(&["10.0.2.15"]) && !has(&["9.9.9.9"]))
    );

    page("ipv6", "Longitud del prefijo");
    println!("IPv6 a mano: {}", wait(|| has(&["2001:db8::5"])));

    page("proxy", "Excepciones");
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    let saved = |name: &str| output("reg", &["query", key, "/v", name]);
    println!("proxy: {}", wait(|| saved("ProxyEnable").contains("0x1")));
    println!(
        "servidor: {}",
        saved("ProxyServer").contains("proxy.casa:8080")
    );
    println!(
        "excepciones: {}",
        saved("ProxyOverride").contains("*.casa;<local>")
    );

    println!("cerrar");
    println!("cerrada: {}", wait(|| window().is_none()));
}
