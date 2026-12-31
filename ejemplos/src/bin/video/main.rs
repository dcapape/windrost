//! Video with Media Foundation, which `cargo xtask test video` looks at and listens to: the images
//! and the sound of each file, a session, the player of `mfplay` and the one of the browsers.
//!
//! The files are ours, made with FFmpeg. In each second there are two colours, one on each side,
//! and those with sound have a tone of 440 Hz.
//!
//! With `VIDEO_DLL`, everything is asked of that DLL and the session has no sound: it is for
//! trying `mfplat.dll` outside windrost.

mod engine;
mod player;
mod reader;
mod session;
mod window;

use std::error::Error;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HRESULT, HSTRING, Interface, PCSTR};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const FILES: [(&str, &[u8]); 4] = [
    ("h264.mp4", include_bytes!("../../../videos/h264.mp4")),
    ("vp9.webm", include_bytes!("../../../videos/vp9.webm")),
    ("hevc.mp4", include_bytes!("../../../videos/hevc.mp4")),
    ("av1.mp4", include_bytes!("../../../videos/av1.mp4")),
];
/// The two colours of each second, with red first.
const COLORS: [[[u8; 3]; 2]; 3] = [
    [[255, 0, 0], [0, 0, 255]],
    [[0, 255, 0], [255, 255, 255]],
    [[0, 0, 0], [255, 255, 0]],
];
const SIZE: [u32; 2] = [320, 180];
/// Hundreds of nanoseconds.
const SECOND: i64 = 10_000_000;

fn override_dll() -> Option<String> {
    std::env::var("VIDEO_DLL").ok()
}

/// A function of a DLL. They are asked for by name to try each DLL with its own.
fn function(dll: &str, name: &str) -> Result<*const c_void> {
    named(override_dll().as_deref().unwrap_or(dll), name)
}

fn named(dll: &str, name: &str) -> Result<*const c_void> {
    let dll = HSTRING::from(dll);
    let own = format!("{name}\0");
    // SAFETY: the texts are there while the calls last.
    let found = unsafe { GetProcAddress(LoadLibraryW(&dll)?, PCSTR(own.as_ptr())) };
    Ok(found.ok_or_else(|| format!("no está {name}"))? as *const c_void)
}

/// Calls a function whose last argument is where it leaves an object.
macro_rules! make {
    ($dll:literal, $name:ident($($value:expr => $kind:ty),*) -> $result:ty) => {{
        type Own = unsafe extern "system" fn($($kind,)* *mut *mut std::ffi::c_void) -> windows::core::HRESULT;
        let mut target = std::ptr::null_mut();
        // SAFETY: that is how the function is, and what it gives is a counted object.
        unsafe {
            let own: Own = std::mem::transmute($crate::function($dll, stringify!($name))?);
            own($($value,)* &mut target).ok()?;
            <$result as windows::core::Interface>::from_raw(target)
        }
    }};
}
pub(crate) use make;

/// An object of a class, as `CoCreateInstance`.
fn create<T: Interface>(class: &windows::core::GUID) -> Result<T> {
    if override_dll().is_none() {
        // SAFETY: a call with a pointer that is there while it lasts.
        return Ok(unsafe { CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)? });
    }
    let factory: IClassFactory = make!("mfplat.dll", DllGetClassObject(
        class => *const windows::core::GUID,
        &IClassFactory::IID => *const windows::core::GUID
    ) -> IClassFactory);
    // SAFETY: a call to an object.
    Ok(unsafe { factory.CreateInstance(None)? })
}

fn near(own: [u8; 3], wanted: [u8; 3]) -> bool {
    own.iter()
        .zip(&wanted)
        .all(|(own, wanted)| own.abs_diff(*wanted) <= 12)
}

/// Which second an image is of, from its two colours.
fn second_of(sides: [[u8; 3]; 2]) -> Option<usize> {
    COLORS
        .iter()
        .position(|colors| near(sides[0], colors[0]) && near(sides[1], colors[1]))
}

fn main() -> Result {
    let folder: PathBuf = std::env::temp_dir().join(format!("video-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    for (name, data) in FILES {
        std::fs::write(folder.join(name), data)?;
    }
    // SAFETY: these are how the functions are.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
        let start: Start = std::mem::transmute(function("mfplat.dll", "MFStartup")?);
        start(0x20070, 0).ok()?;
    }
    let files: Vec<_> = std::env::args().skip(1).collect();
    if let [mode, files @ ..] = files.as_slice()
        && mode == "ver"
    {
        std::fs::remove_dir_all(&folder)?;
        return files
            .iter()
            .try_for_each(|path| player::watch(Path::new(path)));
    }
    let parts: [(&str, fn(&Path) -> Result); 5] = [
        ("lector", reader::run),
        ("sesión", session::run),
        ("reproductor", player::run),
        ("motor", engine::run),
        ("texturas", engine::textures),
    ];
    let wanted = std::env::args().nth(1);
    let mut failures = 0;
    for (name, run) in parts {
        // The one of the textures, only when it is asked for.
        if wanted
            .as_deref()
            .map_or(name == "texturas", |wanted| wanted != name)
        {
            continue;
        }
        println!("{name}:");
        if let Err(error) = run(&folder) {
            println!("  MAL: {error}");
            failures += 1;
        }
    }
    std::fs::remove_dir_all(&folder)?;
    // SAFETY: the same.
    unsafe {
        let end: unsafe extern "system" fn() -> HRESULT =
            std::mem::transmute(function("mfplat.dll", "MFShutdown")?);
        end().ok()?;
    }
    if failures > 0 {
        return Err(format!("{failures} partes de vídeo mal").into());
    }
    println!("vídeo terminado");
    Ok(())
}
