//! The sound pages of the settings window: what is moved there changes the volume, what changes
//! somewhere else is seen there, and the volume is still there after restarting. Who presses the
//! keys is `cargo xtask test settings-sound`.

#![allow(non_snake_case)]

#[path = "sound/com.rs"]
mod com;

use com::{Guid, Object, call, check, guid};
use std::error::Error;
use std::path::Path;
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const PROGRAM: &str = r"C:\Windows\configuracion.exe";
const CLASS: &str = "WindrostSettings";
const CORNER: (i32, i32) = (34, 27);
/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-sound";
/// Where the kernel keeps the volume.
const SAVED: &str = r"C:\Windows\System32\config\sonido";

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn IsWindowVisible(window: usize) -> i32;
    fn PostMessageW(window: usize, message: u32, w: usize, l: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const Guid,
        outer: usize,
        context: u32,
        id: *const Guid,
        object: *mut Object,
    ) -> i32;
    fn CoInitializeEx(reserved: usize, model: u32) -> i32;
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u8, module: usize, flags: u32) -> i32;
}

const ENUMERATOR_CLASS: Guid = guid(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const ENUMERATOR: Guid = guid(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const VOLUME: Guid = guid(0x5CDF2C82_841E_4546_9722_0CF74078229A);
const MANAGER: Guid = guid(0x77AA99A0_1BD6_484F_8BC7_2C654C9A9B6F);
const CONTROL: Guid = guid(0xBFB7FF88_7239_4FC9_8FA2_07C950BE9C6D);
const SESSION_VOLUME: Guid = guid(0x87CE5498_68D6_44E5_9215_6DA47EF883D8);

/// What the system says of the sound.
struct Sound {
    volume: Object,
    manager: Object,
}

impl Sound {
    fn open() -> Result<Self> {
        let (mut all, mut device) = (null_mut(), null_mut());
        let (mut volume, mut manager) = (null_mut(), null_mut());
        unsafe {
            check("CoInitializeEx", CoInitializeEx(0, 0))?;
            let status = CoCreateInstance(&ENUMERATOR_CLASS, 0, 1, &ENUMERATOR, &mut all);
            check("CoCreateInstance", status)?;
            let status = call!(all, 4, 0 => u32, 0 => u32, &mut device => *mut Object);
            check("GetDefaultAudioEndpoint", status)?;
            for (id, target) in [(&VOLUME, &mut volume), (&MANAGER, &mut manager)] {
                let status = call!(device, 3, id => *const Guid, 1 => u32, 0 => usize,
                    target => *mut Object);
                check("Activate", status)?;
            }
        }
        Ok(Self { volume, manager })
    }

    fn sides(&self) -> [i32; 2] {
        [0, 1].map(|side| {
            let mut level = 0.0f32;
            unsafe { call!(self.volume, 13, side => u32, &mut level => *mut f32) };
            (level * 100.0).round() as i32
        })
    }

    fn is_muted(&self) -> bool {
        let mut muted = 0;
        unsafe { call!(self.volume, 15, &mut muted => *mut i32) };
        muted != 0
    }

    fn set(&self, level: f32, muted: bool) {
        unsafe {
            call!(self.volume, 7, level => f32, 0 => usize);
            call!(self.volume, 14, muted as i32 => i32, 0 => usize);
        }
    }

    /// The volume of a process, whether it is muted and whether it is sounding.
    fn session(&self, wanted: u32) -> Option<(i32, bool, bool)> {
        let (mut list, mut count) = (null_mut(), 0);
        unsafe {
            call!(self.manager, 5, &mut list => *mut Object);
            call!(list, 3, &mut count => *mut i32);
            for index in 0..count {
                let (mut session, mut control, mut volume) = (null_mut(), null_mut(), null_mut());
                let (mut process, mut active, mut level, mut muted) = (0, 0, 0.0f32, 0);
                call!(list, 4, index => i32, &mut session => *mut Object);
                call!(session, 0, &CONTROL => *const Guid, &mut control => *mut Object);
                call!(session, 0, &SESSION_VOLUME => *const Guid, &mut volume => *mut Object);
                call!(control, 14, &mut process => *mut u32);
                if process == wanted {
                    call!(control, 3, &mut active => *mut u32);
                    call!(volume, 4, &mut level => *mut f32);
                    call!(volume, 6, &mut muted => *mut i32);
                    return Some(((level * 100.0).round() as i32, muted != 0, active == 1));
                }
            }
        }
        None
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn window() -> Option<usize> {
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// The controls of the window, in order, with what they say.
fn controls() -> Vec<(usize, String)> {
    const GET_TEXT: u32 = 0xD;
    let Some(window) = window() else {
        return Vec::new();
    };
    let mut all = Vec::new();
    let mut control = 0;
    loop {
        let mut text = [0; 256];
        let size = unsafe {
            control = FindWindowExW(window, control, null(), null());
            if control == 0 {
                return all;
            }
            SendMessageW(control, GET_TEXT, text.len(), text.as_mut_ptr() as usize)
        };
        let text = String::from_utf16_lossy(&text[..size.max(0) as usize]);
        all.push((control, text));
    }
}

/// The control that comes that many places after the one that says that.
fn after(name: &str, places: usize) -> (usize, String) {
    let all = controls();
    let at = all.iter().position(|(_, text)| text == name);
    at.and_then(|at| all.get(at + places).cloned())
        .unwrap_or_default()
}

fn is_checked(name: &str, places: usize) -> bool {
    const GET_CHECK: u32 = 0xF0;
    unsafe { SendMessageW(after(name, places).0, GET_CHECK, 0, 0) != 0 }
}

fn press(control: usize) {
    const CLICK: u32 = 0xF5;
    unsafe { SendMessageW(control, CLICK, 0, 0) };
}

/// With the mouse, from one place to another in several steps.
fn drag(slider: usize, from: i32, to: i32) {
    const DOWN: u32 = 0x201;
    const MOVE: u32 = 0x200;
    const UP: u32 = 0x202;
    let point = |x: i32| (13 << 16 | x) as usize;
    unsafe {
        PostMessageW(slider, DOWN, 1, point(from));
        for step in 1..=10 {
            sleep(Duration::from_millis(20));
            PostMessageW(slider, MOVE, 1, point(from + (to - from) * step / 10));
        }
        PostMessageW(slider, UP, 0, point(to));
    }
    sleep(Duration::from_millis(100));
}

fn wait(what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    false
}

fn open(page: &str, title: &str) -> Result<Child> {
    const NO_SIZE_OR_ORDER: u32 = 0x1 | 0x4;
    let child = Command::new(PROGRAM).arg(page).spawn()?;
    if !wait(|| controls().get(1).is_some_and(|(_, text)| text == title)) {
        return Err(format!("no se abre {title}").into());
    }
    let window = window().unwrap_or_default();
    unsafe { SetWindowPos(window, 0, CORNER.0, CORNER.1, 0, 0, NO_SIZE_OR_ORDER) };
    Ok(child)
}

/// A second of silence.
fn silence() -> Vec<u8> {
    const SIZE: u32 = 96_000;
    let mut file = b"RIFF".to_vec();
    file.extend((36 + SIZE).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\xBB\0\0\0\x77\x01\0\x02\0\x10\0data");
    file.extend(SIZE.to_le_bytes());
    file.resize(file.len() + SIZE as usize, 0);
    file
}

fn power(how: &str) -> Result {
    Command::new(r"C:\Windows\System32\shutdown.exe")
        .args([how, "/t", "0"])
        .status()?;
    sleep(Duration::from_secs(60));
    Err("no se apaga".into())
}

fn main() -> Result {
    let sound = Sound::open()?;
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!(
            "tras reiniciar: {:?}, silenciado: {}",
            sound.sides(),
            sound.is_muted()
        );
        return power("/s");
    }

    println!("al empezar: {:?}", sound.sides());
    let mut settings = open("ms-settings:sound", "Sonido")?;
    println!("salida: {}", after("Salida", 1).1);
    println!("formato: {}", after("Formato", 1).1);
    println!("volumen: {}", after("Volumen", 2).1);
    println!("balance: {}", after("Balance", 2).1);

    println!("baja el volumen.");
    let is_low = wait(|| sound.sides() == [0, 0]);
    println!("a cero: {is_low}, {}", after("Volumen", 2).1);
    println!("sube el volumen.");
    let is_there = wait(|| sound.sides() == [3, 3]);
    println!("tres pasos: {is_there}, {}", after("Volumen", 2).1);

    let slider = after("Volumen", 1).0;
    drag(slider, 17, 110);
    let [left, right] = sound.sides();
    let is_there = left == right && (46..=54).contains(&left);
    let is_written = after("Volumen", 2).1 == format!("{left} %");
    println!("arrastrado: {is_there}, y escrito: {is_written}");
    // Another second, in case the window put it back.
    sleep(Duration::from_millis(1500));
    println!("sigue ahí: {}", sound.sides() == [left, right]);

    let slider = after("Balance", 1).0;
    drag(slider, 110, 240);
    println!(
        "a la derecha: {}, {}",
        sound.sides() == [0, left],
        after("Balance", 2).1
    );
    // The balance stays, even through silence.
    let slider = after("Volumen", 1).0;
    drag(slider, 110, 5);
    let is_silent = sound.sides() == [0, 0];
    drag(slider, 13, 110);
    let [left, right] = sound.sides();
    println!("por el silencio: {is_silent}, {left}, {}", right > 40);

    press(after("Volumen", 4).0);
    println!("silenciado: {}", sound.is_muted());
    press(after("Volumen", 4).0);
    println!("y otra vez no: {}", !sound.is_muted());

    unsafe {
        for side in 0..2 {
            call!(sound.volume, 11, side => u32, 0.3 => f32, 0 => usize);
        }
    }
    sound.set(0.3, true);
    let is_seen = wait(|| {
        let level = after("Volumen", 2).1;
        level == "30 %" && after("Balance", 2).1 == "Centro" && is_checked("Volumen", 4)
    });
    println!("cambiado desde fuera: {is_seen}");
    sound.set(0.3, false);
    println!("foto del sonido.");
    sleep(Duration::from_millis(2500));
    press(after("Probar", 0).0);
    let process = settings.id();
    let sounds = wait(|| sound.session(process).is_some_and(|(_, _, active)| active));
    println!("la prueba suena: {sounds}");

    let file = silence();
    const FROM_MEMORY_ON_AND_ON: u32 = 0x4 | 0x1 | 0x8;
    let own = std::process::id();
    unsafe { PlaySoundW(file.as_ptr(), 0, FROM_MEMORY_ON_AND_ON) };
    // The window that is open changes its page.
    let mut second = open("programas", "Programas")?;
    println!("la segunda acaba: {}", second.wait()?.success());
    let is_listed = wait(|| after("settings_sound", 0).0 != 0);
    println!("sale en la lista: {is_listed}");
    let slider = after("settings_sound", 1).0;
    drag(slider, 205, 110);
    press(after("settings_sound", 4).0);
    let (level, is_muted, _) = sound.session(own).unwrap_or_default();
    println!(
        "su volumen: {}, silenciado: {is_muted}",
        (46..=54).contains(&level)
    );
    println!("el de todo no cambia: {:?}", sound.sides());
    println!("foto de los programas.");
    sleep(Duration::from_millis(2500));
    println!("cierra la ventana.");
    println!("cerrada: {:?}", settings.wait()?.code());

    // One is saved after a while, and the other one when powering off.
    std::fs::remove_file(SAVED).ok();
    sound.set(0.6, false);
    println!("se guarda solo: {}", wait(|| Path::new(SAVED).exists()));
    std::fs::write(MARK, "")?;
    sound.set(0.37, true);
    power("/r")
}
