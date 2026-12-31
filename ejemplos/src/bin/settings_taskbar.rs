//! The options of the taskbar: they are chosen in the settings window and RustShell follows them at
//! once. Who presses the mouse and takes the pictures is `cargo xtask test settings-taskbar`. Only for
//! windrost.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::io::{Write, stdout};
use std::process::{Child, Command};
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use window::{List, Result, after, choose, is_checked, open, press, rows, title, wait, wide};

const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";
/// Where the options were before, with some that are not the usual ones.
const OLD: &str = r#"{ "delay": 200, "bar": { "side": "Top", "volume": false } }"#;

const SIDE: List = ("Posición", 340);
const PLACE: List = ("Alineación", 341);
const SIZE: List = ("Tamaño", 342);
const SEARCH: List = ("Búsqueda", 343);
const GROUP: List = ("Agrupar ventanas", 344);
const SMALL: List = ("Iconos pequeños", 345);

#[link(name = "user32")]
unsafe extern "system" {
    fn SystemParametersInfoW(action: u32, w: u32, data: *mut [i32; 4], flags: u32) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: isize,
        path: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        data: *mut u32,
        size: *mut u32,
    ) -> u32;
}

/// What the taskbar leaves free.
fn free() -> [i32; 4] {
    let mut area = [0; 4];
    unsafe { SystemParametersInfoW(0x30, 0, &mut area, 0) };
    area
}

/// The numbers that are kept, in the order of the page.
fn kept() -> Vec<Option<u32>> {
    const USER: isize = 0x8000_0001_u32 as i32 as isize;
    const WINDOWS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
    const OWN: &str = r"Software\RustShell\Taskbar";
    let read = |(path, name): (&str, &str)| {
        let (mut number, mut size) = (0, 4);
        let (path, name) = (wide(path), wide(name));
        let (path, name) = (path.as_ptr(), name.as_ptr());
        let status =
            unsafe { RegGetValueW(USER, path, name, 0x10, null_mut(), &mut number, &mut size) };
        (status == 0).then_some(number)
    };
    let all = [
        (WINDOWS, "TaskbarLocation"),
        (WINDOWS, "TaskbarAl"),
        (WINDOWS, "TaskbarSize"),
        (SEARCH, "SearchboxTaskbarMode"),
        (WINDOWS, "TaskbarGlomLevel"),
        (WINDOWS, "IconSizePreference"),
        (OWN, "AutoHide"),
        (OWN, "ShowNetwork"),
        (OWN, "ShowVolume"),
        (OWN, "ShowHiddenIcons"),
        (OWN, "ShowBluetooth"),
    ];
    all.into_iter().map(read).collect()
}

fn write_kept() -> String {
    let all = kept();
    let all = all
        .iter()
        .map(|one| one.map_or("-".into(), |one| one.to_string()));
    all.collect::<Vec<_>>().join(" ")
}

/// What the page shows of each option.
fn shown() -> String {
    let lists = [SIDE, PLACE, SIZE, SEARCH, GROUP, SMALL].map(|(name, _)| after(name, 1).1);
    let boxes = ["Automáticamente", "Red", "Volumen"];
    let mut boxes = boxes.map(is_on).to_vec();
    boxes.push(is_on("Flecha de los iconos ocultos"));
    boxes.push(is_on("Bluetooth (si está disponible)"));
    format!("{} | {boxes:?}", lists.join(", "))
}

fn is_on(text: &str) -> bool {
    is_checked(text, 0)
}

/// Lets the script take a picture, or press something.
fn say(text: &str) {
    println!("{text}");
    let _ = stdout().flush();
    sleep(Duration::from_secs(4));
}

fn start_desktop() -> Result<Child> {
    let child = Command::new(DESKTOP).spawn()?;
    // Before it the whole screen is free, and with a taskbar that hides too.
    wait(|| kept().iter().all(Option::is_some));
    sleep(Duration::from_secs(8));
    Ok(child)
}

/// Whether the taskbar ends up leaving that free.
fn leaves(area: [i32; 4]) -> bool {
    let is_right = wait(|| free() == area);
    if !is_right {
        println!("    deja {:?}", free());
    }
    is_right
}

fn main() -> Result {
    let folder = format!(r"{}\RustShell", std::env::var("LOCALAPPDATA")?);
    std::fs::create_dir_all(&folder)?;
    let file = format!(r"{folder}\settings.json");
    std::fs::write(&file, OLD)?;
    println!("antes: {}", write_kept());
    let mut desktop = start_desktop()?;
    println!("de antes: {} {}", write_kept(), leaves([0, 48, 1024, 768]));

    let mut settings = open("ms-settings:taskbar", "Barra de tareas")?;
    println!("se ve: {}", shown());
    say("foto arriba.");
    choose(SIDE, 2);
    println!("izquierda: {}", leaves([70, 0, 1024, 768]));
    let is_above = wait(|| after(PLACE.0, 1).1 == "En el centro") && rows(PLACE.0) == 2;
    choose(PLACE, 0);
    println!(
        "al principio: {is_above} {}",
        wait(|| after(PLACE.0, 1).1 == "Arriba")
    );
    say("foto izquierda.");
    choose(SIDE, 3);
    println!("derecha: {}", leaves([0, 0, 954, 768]));
    say("foto derecha.");
    choose(SIDE, 0);
    println!("abajo: {}", leaves([0, 0, 1024, 720]));
    let is_left = wait(|| after(PLACE.0, 1).1 == "A la izquierda");
    println!("a la izquierda: {is_left}");
    choose(SEARCH, 2);
    choose(GROUP, 2);
    press(after("Volumen", 0).0);
    println!("cambiado: {}", wait(|| kept()[8] == Some(1)));
    say("foto etiquetas.");
    choose(SIZE, 1);
    println!("pequeña: {}", leaves([0, 0, 1024, 734]));
    choose(SMALL, 0);
    choose(SEARCH, 0);
    press(after("Red", 0).0);
    press(after("Flecha de los iconos ocultos", 0).0);
    press(after("Bluetooth (si está disponible)", 0).0);
    println!(
        "sin red: {}",
        wait(|| [7, 9, 10].iter().all(|&at| kept()[at] == Some(0)))
    );
    say("foto pequeña.");
    press(after("Automáticamente", 0).0);
    println!("escondida: {}", leaves([0, 0, 1024, 768]));
    say("foto escondida.");
    say("foto asomada.");
    println!("se ve: {}", shown());
    println!("queda: {}", write_kept());
    settings.kill()?;

    // The next time, they are the ones that were chosen, and not those of the old file.
    desktop.kill()?;
    desktop.wait()?;
    let mut desktop = start_desktop()?;
    println!("otra vez: {} {}", write_kept(), leaves([0, 0, 1024, 768]));
    // From its menu, with the page closed.
    say("pulsa el menú.");
    let is_open = wait(|| title() == "Barra de tareas");
    println!("desde el menú: {is_open}");
    desktop.kill()?;
    Ok(())
}
