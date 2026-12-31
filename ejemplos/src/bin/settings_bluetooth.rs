//! The Bluetooth pages of the settings window, with the made-up radio of `xtask/src/radio.rs`: they
//! find the devices around, pair with them, connect them, remove them and turn the radio off. Who
//! types and takes the screenshots is `cargo xtask test settings-bluetooth`.

#[path = "settings/window.rs"]
mod window;

use std::thread::sleep;
use std::time::Duration;
use window::{Result, after, controls, open, press, wait};

const DEVICES: &str = "Bluetooth";
const ADD: &str = "Agregar dispositivo";
const KEYBOARD: &str = "Teclado de prueba";
const PHONE: &str = "Móvil de prueba";
const OLD_MOUSE: &str = "Ratón antiguo";
const LOW_MOUSE: &str = "Ratón de bajo consumo";

fn title() -> String {
    controls().get(1).cloned().unwrap_or_default().1
}

/// What it says next to a device.
fn state(device: &str) -> String {
    after(device, 1).1
}

/// The control of the page that says that. The title may say the same.
fn find(text: &str) -> usize {
    let found = controls().into_iter().skip(2).find(|one| one.1 == text);
    found.unwrap_or_default().0
}

fn see(what: &str, is_so: impl Fn() -> bool) {
    println!("{what}: {}", wait(is_so));
}

/// The button of a device, which is only pressed when it can be.
fn press_of(device: &str, name: &str) {
    const FIRST: usize = 2;
    let button = || {
        (FIRST..FIRST + 2)
            .map(|at| after(device, at))
            .find(|one| one.1 == name)
    };
    wait(|| button().is_some());
    press(button().unwrap_or_default().0);
}

fn start_pairing(device: &str) {
    wait(|| find(ADD) != 0);
    press(find(ADD));
    see("agregar", || title() == ADD);
    see(&format!("aparece «{device}»"), || find(device) != 0);
    if device == LOW_MOUSE {
        println!("foto de agregar.");
        sleep(Duration::from_secs(2));
    }
    press_of(device, "Emparejar");
}

fn test() -> Result {
    let mut child = open("bluetooth", DEVICES)?;
    see("detectable", || after("Detectable como", 1).1 == "WINDROST");
    start_pairing(KEYBOARD);
    see("número", || after("Número", 1).1 == "246810");
    println!("foto del número.");
    see("vuelve", || title() == DEVICES);
    see("teclado", || state(KEYBOARD) == "Conectado");
    start_pairing(PHONE);
    see("comparar", || {
        after("Número", 1).1 == "246810" && find("Sí") != 0
    });
    press(find("Sí"));
    see("móvil", || !state(PHONE).is_empty() && title() == DEVICES);
    println!(
        "el móvil no se conecta: {}",
        after(PHONE, 3).1 != "Conectar"
    );
    println!("cambia el PIN.");
    sleep(Duration::from_secs(2));
    start_pairing(OLD_MOUSE);
    see("pide el PIN", || find("PIN") != 0);
    println!("escribe el PIN.");
    see("ratón", || state(OLD_MOUSE) == "Conectado");
    start_pairing(LOW_MOUSE);
    see("otro ratón", || state(LOW_MOUSE) == "Conectado");
    press_of(KEYBOARD, "Desconectar");
    see("desconectado", || state(KEYBOARD) == "Emparejado");
    press_of(KEYBOARD, "Conectar");
    see("conectado", || state(KEYBOARD) == "Conectado");
    println!("foto de los dispositivos.");
    sleep(Duration::from_secs(3));
    press_of(PHONE, "Quitar");
    see("quitado", || find(PHONE) == 0 && find(KEYBOARD) != 0);
    press(find("Activado"));
    see("apagado", || {
        find("Detectable como") == 0 && find(KEYBOARD) == 0
    });
    press(find("Activado"));
    see("encendido", || {
        find("Detectable como") != 0 && find(KEYBOARD) != 0
    });
    println!("cierra.");
    println!("cerrada: {:?}", child.wait()?.code());
    Ok(())
}

fn main() {
    match test() {
        Ok(()) => println!("[ok] settings-bluetooth"),
        Err(error) => println!("error: {error}"),
    }
}
