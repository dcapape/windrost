//! The wifi page of the settings window, with the made-up card of `xtask/src/air.rs`: going into its
//! networks and out of them, with a wrong password and with the right one, into a hidden one and
//! into an open one, forgetting them and turning the card off. Who types and takes the screenshots
//! is `cargo xtask test settings-wifi`.

#[path = "settings/window.rs"]
mod window;

use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};
use window::{Result, after, choose, controls, open, press, wide};

const PAGE: &str = "Wi-Fi";
const HOME: &str = "Casa";
const STUDY: &str = "Estudio ñ";
const SQUARE: &str = "Plaza";
const HIDDEN: &str = "Secreta";

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
}

/// There is a message with what has gone wrong.
fn has_message() -> bool {
    // SAFETY: the text ends in a null.
    unsafe { FindWindowW(wide("#32770").as_ptr(), null()) != 0 }
}

/// The control of the page that says that. The title may say the same.
fn find(text: &str) -> usize {
    let found = controls().into_iter().skip(3).find(|one| one.1 == text);
    found.unwrap_or_default().0
}

/// What it says next to a network.
fn state(network: &str) -> String {
    after(network, 1).1
}

fn is_in(network: &str) -> bool {
    state(network).starts_with("Conectado")
}

/// Searching and going into a network take longer than what the others wait.
fn wait(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(40) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

fn see(what: &str, is_so: impl Fn() -> bool) {
    println!("{what}: {}", wait(is_so));
}

fn button(network: &str, name: &str) -> Option<usize> {
    const FIRST: usize = 2;
    let all = controls();
    let at = all.iter().position(|one| one.1 == network)?;
    // Those of another network come after its name and its state.
    let mut own = all[at..].iter().skip(FIRST).take(2);
    let known = ["Conectar", "Desconectar", "Olvidar"];
    let mut own = own.by_ref().take_while(|one| known.contains(&&*one.1));
    own.find(|one| one.1 == name).map(|one| one.0)
}

fn press_of(network: &str, name: &str) {
    wait(|| button(network, name).is_some());
    press(button(network, name).unwrap_or_default());
}

fn test() -> Result {
    let mut child = open("wifi", PAGE)?;
    see("redes", || {
        [HOME, STUDY, SQUARE].iter().all(|name| find(name) != 0)
    });
    see("termina de buscar", || find("Buscando redes…") == 0);
    println!("la oculta no sale: {}", find(HIDDEN) == 0);
    println!("foto de las redes.");
    sleep(Duration::from_secs(2));

    press_of(HOME, "Conectar");
    see("pide la contraseña", || find("Contraseña") != 0);
    println!("escríbela mal.");
    sleep(Duration::from_secs(4));
    press(find("Conectar"));
    see("avisa del fallo", has_message);
    println!("cierra el aviso.");
    see("sin aviso", || !has_message());
    println!("no la recuerda: {}", button(HOME, "Olvidar").is_none());
    press_of(HOME, "Conectar");
    wait(|| find("Contraseña") != 0);
    println!("escríbela bien.");
    sleep(Duration::from_secs(3));
    press(find("Conectar"));
    see("dentro", || is_in(HOME));
    see("la recuerda", || button(HOME, "Olvidar").is_some());
    println!("foto de la conexión.");
    sleep(Duration::from_secs(2));

    press_of(HOME, "Desconectar");
    see("fuera", || state(HOME).starts_with("WPA2"));
    press_of(HOME, "Conectar");
    see("dentro sin preguntar", || is_in(HOME));

    press(find("Red oculta"));
    see("pide el nombre", || find("Nombre de la red") != 0);
    println!("escribe la oculta.");
    sleep(Duration::from_secs(3));
    choose(("Seguridad", 214), 1);
    println!("foto de la oculta.");
    sleep(Duration::from_secs(2));
    press(find("Conectar"));
    see("en la oculta", || is_in(HIDDEN));

    press_of(SQUARE, "Conectar");
    see("avisa de que es abierta", || {
        find("Conectar a") != 0 && find("Contraseña") == 0
    });
    press(find("Conectar"));
    see("en la abierta", || is_in(SQUARE) && !is_in(HIDDEN));

    press_of(HOME, "Olvidar");
    see("olvidada", || {
        find(HOME) != 0 && button(HOME, "Olvidar").is_none()
    });
    press(find("Activado"));
    see("apagado", || find(SQUARE) == 0);
    press(find("Activado"));
    see("encendido, y vuelve a una conocida", || {
        is_in(SQUARE) || is_in(HIDDEN)
    });
    println!("cierra.");
    println!("cerrada: {:?}", child.wait()?.code());
    Ok(())
}

fn main() {
    match test() {
        Ok(()) => println!("[ok] settings-wifi"),
        Err(error) => println!("error: {error}"),
    }
}
