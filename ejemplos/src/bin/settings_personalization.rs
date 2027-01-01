//! The personalization pages of the settings window: the background, the colors, the desktop, Start,
//! the pointer and the themes. Who takes the pictures is `cargo xtask test settings-personalization`.
//! Only for windrost.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::io::{Write, stdout};
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use window::{
    List, Result, after, choose, drag, is_checked, open, press, press_tile, tiles, wait, wide,
};

const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";
const PICTURES: &str = r"C:\Windows\Web\Wallpaper\Theme1\";

const KIND: List = ("Tipo", 370);
const PICTURE: &str = "Imagen elegida";
const FIT: List = ("Ajuste", 373);
const COLOR: &str = "Color de fondo";
const SYSTEM_MODE: List = ("Barra e Inicio", 380);
const PROGRAMS_MODE: List = ("Aplicaciones", 381);
const ACCENT: &str = "Color de énfasis";
const ICON_SIZE: List = ("Tamaño", 390);
const POINTER_COLOR: &str = "Color";
const THEME: &str = "Tema";
/// The grids go after the name of what they have and what is chosen in them.
const GRID: usize = 2;

const THEMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const DWM: &str = r"Software\Microsoft\Windows\DWM";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

#[repr(C)]
#[derive(Default)]
struct PointerLook {
    size: u32,
    fill: u32,
    line: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SystemParametersInfoW(action: u32, w: u32, data: *mut u16, flags: u32) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn GetSysColor(index: i32) -> u32;
}

// Only the one of windrost has it.
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MiosGetPointerLook(look: *mut PointerLook) -> i32;
}

#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DwmGetColorizationColor(color: *mut u32, is_opaque: *mut i32) -> i32;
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

/// The file that is behind the icons, or nothing.
fn wallpaper() -> String {
    const GET_WALLPAPER: u32 = 0x73;
    let mut path = [0; 260];
    unsafe { SystemParametersInfoW(GET_WALLPAPER, 260, path.as_mut_ptr(), 0) };
    let size = path.iter().position(|&unit| unit == 0).unwrap_or(260);
    String::from_utf16_lossy(&path[..size])
}

fn number(path: &str, name: &str) -> Option<u32> {
    const USER: isize = 0x8000_0001_u32 as i32 as isize;
    let (mut number, mut size) = (0, 4);
    let (path, name) = (wide(path), wide(name));
    let (path, name) = (path.as_ptr(), name.as_ptr());
    let status =
        unsafe { RegGetValueW(USER, path, name, 0x10, null_mut(), &mut number, &mut size) };
    (status == 0).then_some(number)
}

fn accent() -> u32 {
    let (mut color, mut is_opaque) = (0, 0);
    unsafe { DwmGetColorizationColor(&mut color, &mut is_opaque) };
    color & 0xFF_FFFF
}

fn pointer() -> (u32, u32, u32) {
    let mut look = PointerLook::default();
    unsafe { MiosGetPointerLook(&mut look) };
    (look.size, look.fill, look.line)
}

/// Whether it ends up being so.
fn says(what: &str, is_so: impl Fn() -> bool) {
    println!("{what}: {}", wait(is_so));
    // The page also shows again what there is, which would undo what `row_of` tries.
    sleep(Duration::from_secs(1));
}

/// Lets the script take a picture.
fn say(text: &str) {
    sleep(Duration::from_secs(4));
    println!("{text}");
    let _ = stdout().flush();
    sleep(Duration::from_secs(3));
}

fn background() -> Result {
    let mut page = open("fondo", "Fondo")?;
    println!("fondo: «{}» {}", wallpaper(), after(KIND.0, 1).1);
    choose(KIND, 0);
    says("imagen", || wallpaper() == format!("{PICTURES}Aurora.jpg"));
    // The last one is to look for others.
    let count = tiles(PICTURE, GRID).max(1) as usize - 1;
    let is_there = (0..count).any(|tile| {
        press_tile(PICTURE, GRID, tile);
        sleep(Duration::from_millis(1500));
        after(PICTURE, 1).1 == "Flor"
    });
    println!("está: {is_there}");
    says("otra imagen", || {
        wallpaper() == format!("{PICTURES}Flor.jpg")
    });
    choose(FIT, 1);
    say("foto fondo.");
    choose(KIND, 1);
    says("color liso", || wallpaper().is_empty());
    press_tile(COLOR, GRID, 6);
    // Of the palette of the page, as `0xBBGGRR`.
    says("verde", || unsafe { GetSysColor(1) } == 0x10_7C10);
    choose(KIND, 2);
    says("presentación", || {
        after("Carpeta", 1).1.contains("Wallpaper") && after("Carpeta", 2).1 == "Examinar…"
    });
    say("foto presentación.");
    choose(KIND, 0);
    says("vuelve", || wallpaper().ends_with("Flor.jpg"));
    page.kill()?;
    Ok(())
}

fn colors() -> Result {
    let mut page = open("ms-settings:colors", "Colores")?;
    println!("énfasis: {:06x}", accent());
    choose(SYSTEM_MODE, 1);
    says("barra oscura", || {
        number(THEMES, "SystemUsesLightTheme") == Some(0)
    });
    choose(PROGRAMS_MODE, 1);
    says("aplicaciones oscuras", || {
        number(THEMES, "AppsUseLightTheme") == Some(0)
    });
    press_tile(ACCENT, GRID, 7);
    says("oro", || {
        accent() == 0xFF_B900 && after(ACCENT, 1).1 == "Oro"
    });
    press(after("Barras de título", 0).0);
    says("títulos", || number(DWM, "ColorPrevalence") == Some(1));
    say("foto colores.");
    press(after("Según la imagen de fondo", 0).0);
    says("según el fondo", || {
        ![0xFF_B900, 0x00_78D7].contains(&accent())
    });
    println!("énfasis: {:06x}", accent());
    page.kill()?;
    Ok(())
}

fn desktop() -> Result {
    let mut page = open("escritorio", "Escritorio")?;
    let names = ["Iconos del escritorio", "Extensiones de nombre de archivo"];
    println!("escritorio: {:?}", names.map(|name| is_checked(name, 0)));
    choose(ICON_SIZE, 2);
    say("foto iconos grandes.");
    press(after(names[0], 0).0);
    says("sin iconos", || number(ADVANCED, "HideIcons") == Some(1));
    say("foto sin iconos.");
    press(after(names[0], 0).0);
    says("con iconos", || number(ADVANCED, "HideIcons") == Some(0));
    page.kill()?;
    let mut page = open("inicio", "Inicio")?;
    press(after("Contenido en reproducción", 0).0);
    says("sin lo que suena", || {
        number(r"Software\RustShell\Start", "ShowPlaying") == Some(0)
    });
    page.kill()?;
    Ok(())
}

fn pointers() -> Result {
    let mut page = open("puntero", "Puntero")?;
    println!("puntero: {:?}", pointer());
    drag(after("Tamaño", 1).0, 15, 400);
    says("grande", || pointer().0 == 6);
    press_tile(POINTER_COLOR, GRID, 2);
    sleep(Duration::from_secs(1));
    println!("amarillo: {:?}", pointer());
    say("foto puntero.");
    page.kill()?;
    Ok(())
}

fn themes() -> Result {
    const SET_TEXT: u32 = 0xC;
    let mut page = open("ms-settings:themes", "Personalización")?;
    let (own, before) = (tiles(THEME, GRID), pointer());
    let name = wide("De prueba");
    unsafe { SendMessageW(after("Nombre", 1).0, SET_TEXT, 0, name.as_ptr() as usize) };
    press(after("Guardar", 0).0);
    says("guardado", || tiles(THEME, GRID) == own + 1);
    press_tile(THEME, GRID, 0);
    says("el de siempre", || {
        wallpaper() != format!("{PICTURES}Flor.jpg")
            && pointer().0 == 1
            && accent() == 0x00_78D7
            && number(THEMES, "AppsUseLightTheme") == Some(1)
    });
    say("foto tema.");
    press_tile(THEME, GRID, own as usize);
    says("el guardado", || {
        wallpaper() == format!("{PICTURES}Flor.jpg")
            && pointer() == before
            && number(THEMES, "AppsUseLightTheme") == Some(0)
    });
    let local = std::env::var("LOCALAPPDATA")?;
    let file = format!(r"{local}\Microsoft\Windows\Themes\De prueba.theme");
    println!("archivo: {}", Path::new(&file).exists());
    press(after("Borrar el tema", 0).0);
    says("borrado", || {
        !Path::new(&file).exists() && tiles(THEME, GRID) == own
    });
    page.kill()?;
    file_pointer(Path::new(&file))
}

/// A square of one color, as the `.cur` files are.
fn cursor_file() -> Vec<u8> {
    const SIDE: usize = 32;
    let pixels = [0x20, 0x20, 0xE0, 0xFF].repeat(SIDE * SIDE);
    let mask = [0; SIDE * SIDE / 8];
    let size = (40 + pixels.len() + mask.len()) as u32;
    let mut file = vec![0, 0, 2, 0, 1, 0, SIDE as u8, SIDE as u8, 0, 0, 0, 0, 0, 0];
    file.extend(size.to_le_bytes());
    file.extend(22_u32.to_le_bytes());
    // The height counts the mask too.
    for number in [40, SIDE as u32, 2 * SIDE as u32, 32 << 16 | 1] {
        file.extend(number.to_le_bytes());
    }
    file.extend([0; 24]);
    file.extend(pixels);
    file.extend(mask);
    file
}

/// A theme from another place, with a file for the pointer.
fn file_pointer(theme: &Path) -> Result {
    let cursor = theme.with_file_name("cuadrado.cur");
    let cursor = cursor.to_str().ok_or("la carpeta no es de texto")?;
    std::fs::write(cursor, cursor_file())?;
    let text = [
        "[Theme]",
        "DisplayName=Con puntero",
        r"[Control Panel\Cursors]",
        &format!("Arrow={cursor}"),
        "[MasterThemeSelector]",
        "MTSM=RJSPBS",
    ];
    let theme = theme.with_file_name("Con puntero.theme");
    std::fs::write(&theme, text.join("\r\n"))?;
    let mut page = open("ms-settings:themes", "Personalización")?;
    press_tile(THEME, GRID, tiles(THEME, GRID) as usize - 1);
    sleep(Duration::from_secs(2));
    page.kill()?;
    let mut page = open("puntero", "Puntero")?;
    says("de archivo", || after("Archivo", 1).1.contains("cuadrado"));
    say("foto archivo.");
    press(after("Restablecer todos", 0).0);
    says("predeterminados", || {
        after("Archivo", 1).1 == "Predeterminado"
    });
    say("foto sin archivo.");
    page.kill()?;
    std::fs::remove_file(theme)?;
    Ok(())
}

fn main() -> Result {
    let mut shell = Command::new(DESKTOP).spawn()?;
    sleep(Duration::from_secs(8));
    background()?;
    colors()?;
    desktop()?;
    pointers()?;
    themes()?;
    shell.kill()?;
    Ok(())
}
