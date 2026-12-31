//! The sound pages of the settings window: what is moved there changes the volume, what changes
//! somewhere else is seen there, and the volume is still there after restarting. Who presses the
//! keys is `cargo xtask test settings-sound`.

#![allow(non_snake_case)]

#[path = "sound/com.rs"]
mod com;
#[path = "settings/window.rs"]
mod window;

use com::{Guid, Object, call, check, guid};
use std::ffi::{c_char, c_void};
use std::path::Path;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use window::{Result, after, drag, is_checked, open, power, press, wait};

/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-sound";
/// Where the kernel keeps the volume.
const SAVED: &str = r"C:\Windows\System32\config\sonido";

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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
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

/// Whether both sides play the same.
fn is_mono() -> bool {
    // SAFETY: it is a function that only the `mmdevapi.dll` of windrost has, already loaded.
    unsafe {
        let module = GetModuleHandleA(c"mmdevapi.dll".as_ptr());
        let address = GetProcAddress(module, c"MiosIsMono".as_ptr());
        assert!(!address.is_null());
        std::mem::transmute::<*const c_void, unsafe extern "system" fn() -> i32>(address)() != 0
    }
}

fn main() -> Result {
    let sound = Sound::open()?;
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!(
            "tras reiniciar: {:?}, silenciado: {}, mono: {}",
            sound.sides(),
            sound.is_muted(),
            is_mono()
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

    let was_double = !is_mono();
    press(after("Sonido mono", 1).0);
    let is_set = is_mono();
    press(after("Sonido mono", 1).0);
    println!("mono: {:?}", [was_double, is_set, is_mono()]);
    // It has to stay like this after the restart.
    press(after("Sonido mono", 1).0);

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
    press(after("Restablecer", 0).0);
    println!("restablecido: {:?}", sound.session(own));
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
