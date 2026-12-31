//! The screen: its modes and its colors, as programs change them and from the settings window, with
//! the desktop open; and that everything is still there after restarting. The rest is
//! `cargo xtask test settings-display`.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::Duration;
use window::{
    List, Result, after, choose, controls, drag, is_checked, open, power, press, press_tile, rows,
    tiles, wait,
};

/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-display";
const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";

/// `DEVMODEW`, of which these are the numbers of the screens, from the fields on.
#[repr(C, align(4))]
struct Mode([u8; 220]);

const SIZE: List = ("Resolución", 221);
const ORIENTATION: List = ("Orientación", 222);
const START: List = ("Desde", 242);
const END: List = ("Hasta", 243);
const COLOR: &str = "Color";

const FIELDS: usize = 72;
const TURN: usize = 84;
const BITS: usize = 168;
const WIDTH: usize = 172;
const HEIGHT: usize = 176;

const CURRENT: u32 = u32::MAX;
const TEST: u32 = 2;
const FULL_SCREEN: u32 = 4;

#[link(name = "user32")]
unsafe extern "system" {
    fn ChangeDisplaySettingsW(mode: *const Mode, flags: u32) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, index: u32, mode: *mut Mode) -> i32;
    fn GetDC(window: usize) -> usize;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(action: u32, parameter: u32, target: *mut [i32; 4], flags: u32)
    -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut [u16; 8]);
    fn SetLocalTime(time: *const [u16; 8]) -> i32;
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetDeviceGammaRamp(context: usize, ramp: *mut [u16; 768]) -> i32;
    fn SetDeviceGammaRamp(context: usize, ramp: *const [u16; 768]) -> i32;
}

/// Brightness, night light (on, warmth, with hours, from, to) and tint (on, color, strength).
type Colors = [u32; 9];

impl Mode {
    fn new(width: u32, height: u32) -> Self {
        const SIZE: u32 = 0x8_0000 | 0x10_0000;
        let mut mode = Self([0; 220]);
        mode.0[68] = 220;
        mode.set(FIELDS, SIZE);
        mode.set(WIDTH, width);
        mode.set(HEIGHT, height);
        mode
    }

    fn read(index: u32) -> Option<Self> {
        let mut mode = Self::new(0, 0);
        (unsafe { EnumDisplaySettingsW(null(), index, &mut mode) } != 0).then_some(mode)
    }

    fn set(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn get(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    fn apply(&self, flags: u32) -> i32 {
        unsafe { ChangeDisplaySettingsW(self, flags) }
    }
}

fn size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
}

/// What the taskbar leaves free.
fn free() -> [i32; 4] {
    let mut area = [0; 4];
    unsafe { SystemParametersInfoW(0x30, 0, &mut area, 0) };
    area
}

/// Reads or writes the colors, with functions that only the `user32.dll` of windrost has.
fn exchange(name: &CStr, colors: &mut Colors) {
    unsafe {
        let module = GetModuleHandleA(c"user32.dll".as_ptr());
        let address = GetProcAddress(module, name.as_ptr());
        assert!(!address.is_null(), "falta {name:?}");
        let run: unsafe extern "system" fn(*mut Colors) -> i32 = std::mem::transmute(address);
        assert!(run(colors) != 0, "{name:?}");
    }
}

fn colors() -> Colors {
    let mut colors = [0; 9];
    exchange(c"MiosGetDisplayColors", &mut colors);
    colors
}

/// Moves the clock to that hour, on the dot: that way it does not become the next one meanwhile.
fn set_hour(hour: u32) -> bool {
    let mut time = [0; 8];
    unsafe {
        GetLocalTime(&mut time);
        time[4] = (hour % 24) as u16;
        time[5] = 0;
        SetLocalTime(&time) != 0
    }
}

/// Whether the night light turns on or off when that hour comes. The taskbar is the one that does it.
fn follows(hour: u32, is_night: u32) -> bool {
    set_hour(hour) && wait(|| colors()[1] == is_night)
}

fn current() -> String {
    let mode = Mode::read(CURRENT).unwrap_or(Mode::new(0, 0));
    let [width, height, bits, turn] = [WIDTH, HEIGHT, BITS, TURN].map(|at| mode.get(at));
    format!("{width}x{height}, {bits} bits, giro {turn}, {:?}", size())
}

/// The kernel composes every hundredth of a second, and the picture takes a while.
fn photo(name: &str) {
    println!("foto: {name}.");
    sleep(Duration::from_millis(3000));
}

fn modes() -> Result {
    println!("modo: {}", current());
    let all: Vec<Mode> = (0..).map_while(Mode::read).collect();
    let has = |width, height| {
        all.iter()
            .any(|mode| (mode.get(WIDTH), mode.get(HEIGHT)) == (width, height))
    };
    println!(
        "modos: {}, {}, {}",
        all.len() > 5,
        has(800, 600),
        has(1920, 1080)
    );
    println!("uno que no hay: {}", Mode::new(801, 601).apply(0));
    println!(
        "solo probar: {}, {}",
        Mode::new(800, 600).apply(TEST),
        current()
    );
    println!("cambiar: {}, {}", Mode::new(800, 600).apply(0), current());
    photo("pequeña");
    let code = unsafe { ChangeDisplaySettingsW(null(), 0) };
    println!("volver: {code}, {}", current());
    // What a game does, which may not put it back.
    let game = Command::new(std::env::current_exe()?)
        .arg("game")
        .output()?;
    print!("{}", String::from_utf8_lossy(&game.stdout));
    let is_back = wait(|| size() == (1024, 768));
    println!("al acabar el juego: {is_back}, {}", current());
    Ok(())
}

fn ramp() {
    let mut ramp = [0; 768];
    let context = unsafe { GetDC(0) };
    let darker: [u16; 768] = std::array::from_fn(|at| (at % 256) as u16 * 0x80);
    unsafe {
        GetDeviceGammaRamp(context, &mut ramp);
        println!("rampa: {:?}", [ramp[0], ramp[128], ramp[767]]);
        let is_set = SetDeviceGammaRamp(context, &darker) != 0;
        let mut now = [0; 768];
        GetDeviceGammaRamp(context, &mut now);
        println!("otra: {is_set}, {}", now == darker);
        photo("rampa");
        SetDeviceGammaRamp(context, &ramp);
    }
}

/// The window has the same ones, from the largest to the smallest.
fn sizes() -> Vec<(u32, u32)> {
    let all = (0..).map_while(Mode::read);
    let mut sizes: Vec<_> = all
        .map(|mode| (mode.get(WIDTH), mode.get(HEIGHT)))
        .collect();
    sizes.sort();
    sizes.reverse();
    sizes
}

/// Whether the page has just been built, asking whether the mode is seen well or not.
fn asks(wanted: bool) -> bool {
    wait(|| {
        // All at once: between one look and the next it may have become another page.
        let all = controls();
        let has = |name| all.iter().any(|(_, text)| text == name);
        has("Tarjeta gráfica") && has("Adaptador de pantalla") && has("Deshacer") == wanted
    })
}

fn choose_size(width: u32, height: u32) {
    let row = sizes().iter().position(|&size| size == (width, height));
    choose(SIZE, row.unwrap_or(usize::MAX));
}

fn window_modes() {
    let has_bar = |width: i32, height: i32| {
        wait(|| {
            let [left, top, right, bottom] = free();
            size() == (width, height)
                && (left, top, right) == (0, 0, width)
                && (height - 60..height - 30).contains(&bottom)
        })
    };
    println!("la barra: {}", has_bar(1024, 768));
    let is_whole = rows(SIZE.0) == sizes().len() as isize;
    println!("resoluciones: {is_whole}");
    println!("orientaciones: {}", rows(ORIENTATION.0));
    println!("frecuencia: {}", after("Frecuencia", 1).1);
    println!("escala: {}", after("Escala", 1).1);
    println!("tarjeta: {}", after("Tarjeta gráfica", 1).1);
    photo("pantalla");

    choose_size(1280, 800);
    println!("elegida: {}", has_bar(1280, 800));
    println!("pregunta: {}", asks(true));
    photo("elegida");
    press(after("Deshacer", 0).0);
    println!("deshecha: {}", has_bar(1024, 768));
    println!("sin pregunta: {}", asks(false));

    choose_size(800, 600);
    println!("otra: {}", has_bar(800, 600));
    // Without an answer, it goes back in 15 seconds.
    sleep(Duration::from_secs(8));
    println!("a los 8 s: {:?}", size());
    println!("sola: {}", has_bar(1024, 768));
    asks(false);

    choose(ORIENTATION, 1);
    println!("de lado: {}", has_bar(768, 1024));
    asks(true);
    println!("giro: {}", current());
    photo("de lado");
    press(after("Deshacer", 0).0);
    println!("derecha: {}", has_bar(1024, 768));
    asks(false);

    choose_size(1280, 800);
    println!("otra vez: {}", has_bar(1280, 800));
    asks(true);
    press(after("Conservar", 0).0);
    println!("conservada: {}", asks(false));
}

fn window_colors() -> Result {
    drag(after("Brillo", 1).0, 205, 110);
    let brightness = colors()[0];
    println!("brillo: {}", (40..=70).contains(&brightness));
    println!(
        "escrito: {}",
        after("Brillo", 2).1 == format!("{brightness} %")
    );
    photo("brillo");
    drag(after("Brillo", 1).0, 110, 215);
    println!("todo el brillo: {}", colors()[0]);

    open("ms-settings:nightlight", "Luz nocturna")?.wait()?;
    println!("horas: {}", rows(START.0));
    press(after("Luz nocturna", 2).0);
    drag(after("Intensidad", 1).0, 110, 215);
    println!("cálida: {:?}", &colors()[1..3]);
    photo("cálida");
    press(after("Luz nocturna", 2).0);
    // At all hours but one, which is not this one: whatever the clock says, it has to be on.
    press(after("Horario", 1).0);
    println!("con horario: {}", colors()[3]);
    let now = hour();
    set_hour(now);
    let (start, end) = ((now * 2 + 4) % 48, (now * 2 + 2) % 48);
    choose(START, start as usize);
    let is_there = wait(|| colors()[4] == start * 30);
    choose(END, end as usize);
    let is_there = is_there && wait(|| colors()[5] == end * 30);
    println!("a su hora: {is_there}, {}", colors()[1]);
    press(after("Luz nocturna", 2).0);
    sleep(Duration::from_secs(7));
    println!("a mano se queda: {}", colors()[1] == 0);
    // The only hour when it is off is the next one. The taskbar has to see that it comes.
    follows(now + 1, 0);
    sleep(Duration::from_secs(7));
    println!("se hace de noche: {}", follows(now + 3, 1));
    println!("se hace de día: {}", follows(now + 1, 0));
    press(after("Horario", 1).0);
    println!("sin horario: {:?}", [colors()[1], colors()[3]]);

    open("tono", "Tono")?.wait()?;
    println!("tonos: {}", tiles(COLOR, 2));
    press_tile(COLOR, 2, 4);
    println!("menta: {}", wait(|| colors()[6..8] == [1, 0xBD_E8CF]));
    let is_seen = wait(|| is_checked("Tono de pantalla", 1));
    println!("activado: {is_seen}");
    drag(after("Intensidad", 1).0, 110, 215);
    println!("intensidad: {}", colors()[8]);
    photo("tono");
    Ok(())
}

fn hour() -> u32 {
    let mut time = [0; 8];
    unsafe { GetLocalTime(&mut time) };
    time[4].into()
}

fn main() -> Result {
    if std::env::args().nth(1).as_deref() == Some("game") {
        let code = Mode::new(640, 480).apply(FULL_SCREEN);
        println!("juego: {code}, {}", current());
        return Ok(());
    }
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!("tras reiniciar: {}", current());
        let [brightness, _, warmth, .., is_tinted, tint, strength] = colors();
        println!("colores: {brightness}, {warmth}, {is_tinted}, {tint:06x}, {strength}");
        photo("reinicio");
        return power("/s");
    }
    modes()?;
    ramp();
    let mut desktop = Command::new(DESKTOP).spawn()?;
    let mut settings = open("ms-settings:display", "Pantalla")?;
    window_modes();
    window_colors()?;
    println!("cierra la ventana.");
    println!("cerrada: {:?}", settings.wait()?.code());
    desktop.kill()?;
    std::fs::write(MARK, "")?;
    power("/r")
}
