//! Formatting a USB stick with each format, writing on it, ejecting it, and taking it out while it is
//! being written. Whoever runs the test prepares it, and plugs it in and out when this says so: only
//! for windrost, in a virtual machine. With `window`, the one of `SHFormatDrive`.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::io::AsRawHandle;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn DeviceIoControl(
        handle: *mut c_void,
        order: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        system_size: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> u64;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHFormatDrive(owner: u64, drive: u32, kind: u32, how: u32) -> u32;
}

const LOCK: u32 = 0x9_0018;
const DISMOUNT: u32 = 0x9_0020;
const EJECT: u32 = 0x2D_4808;
/// Those of windrost, as `comun::nt::volume` has them.
const ASK_FORMAT: u32 = 0x2D_3FF8;
const FORMAT: u32 = 0x2D_FFF4;

const NOT_LOCKED: i32 = 158;
const ACCESS_DENIED: i32 = 5;

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check(name: &str, is_right: bool) {
    if !is_right {
        WRONG.fetch_add(1, Ordering::Relaxed);
    }
    println!("{name}: {}", if is_right { "bien" } else { "MAL" });
}

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(40) {
        if condition() {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

fn is_there() -> bool {
    // SAFETY: it has no requirements.
    unsafe { GetLogicalDrives() >> 3 & 1 != 0 }
}

fn device(letter: char) -> io::Result<File> {
    let path = format!(r"\\.\{letter}:");
    OpenOptions::new().read(true).write(true).open(path)
}

fn give(file: &File, order: u32, input: &[u8], output: &mut [u8]) -> i32 {
    let (from, to) = (input.as_ptr().cast(), output.as_mut_ptr().cast());
    let (size, room, mut done) = (input.len() as u32, output.len() as u32, 0);
    let handle = file.as_raw_handle();
    // SAFETY: both have those sizes.
    let worked =
        unsafe { DeviceIoControl(handle, order, from, size, to, room, &mut done, null_mut()) };
    match worked {
        0 => io::Error::last_os_error().raw_os_error().unwrap_or(-1),
        _ => 0,
    }
}

/// Why it can only be read, or zero.
fn only_read() -> u32 {
    let mut answer = [0; 16];
    let result = device('D').map(|drive| give(&drive, ASK_FORMAT, &[], &mut answer));
    match result {
        Ok(0) => u32::from_le_bytes(answer[12..].try_into().unwrap()),
        _ => u32::MAX,
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The name and the format.
fn identity() -> (String, String) {
    let (root, mut name, mut system) = (wide(r"D:\"), [0; 64], [0; 32]);
    let none = null_mut();
    // SAFETY: the text ends in a null, and the others have those sizes.
    unsafe {
        let (to, kind) = (name.as_mut_ptr(), system.as_mut_ptr());
        GetVolumeInformationW(root.as_ptr(), to, 64, none, none, none, kind, 32);
    }
    let text = |units: &[u16]| {
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(0);
        String::from_utf16_lossy(&units[..end])
    };
    (text(&name), text(&system))
}

/// The exit code of `format`, answering that to its question. What it says goes to the log if it is not
/// the one that was expected.
fn format(arguments: &[&str], answer: &str, expected: i32) -> bool {
    let mut command = Command::new("format");
    let pipes = command.args(arguments).stdin(Stdio::piped());
    let mut child = pipes.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let child = child.as_mut().expect("there is no format");
    _ = child.stdin.take().unwrap().write_all(answer.as_bytes());
    let mut said = Vec::new();
    _ = io::copy(&mut child.stdout.take().unwrap(), &mut said);
    _ = io::copy(&mut child.stderr.take().unwrap(), &mut said);
    let code = child.wait().unwrap().code();
    if code != Some(expected) {
        println!(
            "{arguments:?}: {code:?}\n{}",
            String::from_utf8_lossy(&said)
        );
    }
    code == Some(expected)
}

fn pattern(number: usize, size: usize) -> Vec<u8> {
    let bytes = (0..size).map(|at| (at / 512 * 31 + at * 7 + number) as u8);
    bytes.collect()
}

const SMALL: usize = 120;

fn small(number: usize) -> (String, Vec<u8>) {
    let name = format!(r"D:\Carpeta ñ\archivo {number} 😀.txt");
    (name, pattern(number, number * 97))
}

fn write_all() -> io::Result<()> {
    fs::create_dir(r"D:\Carpeta ñ")?;
    for number in 0..SMALL {
        let (name, data) = small(number);
        fs::write(name, data)?;
    }
    fs::write(r"D:\grande.bin", pattern(1, 5 << 20))?;
    for number in (0..SMALL).step_by(5) {
        fs::remove_file(small(number).0)?;
    }
    fs::create_dir_all(r"D:\uno\dos\tres")?;
    fs::rename(r"D:\uno\dos\tres", r"D:\movida")?;
    fs::rename(r"D:\grande.bin", r"D:\movida\Grande.bin")
}

fn is_as_written() -> io::Result<bool> {
    let names = fs::read_dir(r"D:\Carpeta ñ")?.count();
    let mut is_right = names == SMALL - SMALL.div_ceil(5);
    for number in (0..SMALL).filter(|number| number % 5 != 0) {
        let (name, data) = small(number);
        is_right &= fs::read(name)? == data;
    }
    Ok(is_right
        && fs::read(r"D:\movida\Grande.bin")? == pattern(1, 5 << 20)
        && fs::read_dir(r"D:\uno\dos")?.count() == 0)
}

fn said<T>(result: io::Result<T>) -> Option<T> {
    result.inspect_err(|error| println!("{error}")).ok()
}

/// Whoever runs the test takes it out and plugs it in again.
fn replug(number: usize) -> bool {
    println!("saca la memoria {number}.");
    sleep(Duration::from_secs(6));
    println!("pon la memoria {number}.");
    wait(is_there)
}

fn one(number: usize, system: &str) {
    let named = |what: &str| format!("{system}, {what}");
    let label = format!("PRUEBA {number}");
    let (fs, v) = (format!("/FS:{system}"), format!("/V:{label}"));
    check(
        &named("dar formato"),
        format(&["D:", &fs, &v, "/Q"], "y\r\n", 0),
    );
    let wanted = (label, system.to_owned());
    check(&named("nombre"), identity() == wanted);
    let is_empty = said(fs::read_dir(r"D:\")).is_some_and(|mut all| {
        all.all(|one| one.is_ok_and(|one| one.file_name() == "System Volume Information"))
    });
    check(&named("vacía"), is_empty);
    check(&named("escribir"), said(write_all()).is_some());
    check(&named("leer"), said(is_as_written()) == Some(true));

    let drive = device('D').unwrap();
    let orders = [LOCK, DISMOUNT, EJECT].map(|order| give(&drive, order, &[], &mut []));
    drop(drive);
    check(&named("expulsar"), orders == [0; 3] && !is_there());
    check(&named("vuelve"), replug(number));
    check(&named("nombre al volver"), identity() == wanted);
    check(&named("se puede cambiar"), only_read() == 0);
    check(
        &named("leer al volver"),
        said(is_as_written()) == Some(true),
    );

    // Without ejecting it, and in the middle.
    let writing = thread::spawn(|| {
        let data = pattern(2, 1 << 20);
        for turn in 0.. {
            let path = format!(r"D:\a medias {}.bin", turn % 8);
            if let Err(error) = fs::write(path, &data) {
                return error.raw_os_error();
            }
        }
        None
    });
    sleep(Duration::from_secs(1));
    println!("quita la memoria {number}.");
    check(&named("se quita"), wait(|| !is_there()));
    check(&named("escribir falla"), wait(|| writing.is_finished()));
    println!("{}", named(&format!("error {:?}", writing.join())));
    sleep(Duration::from_secs(2));
    println!("repón la memoria {number}.");
    check(&named("vuelve otra vez"), wait(is_there));
    // The one that says that it was being changed, which only Windows knows how to look at.
    const IN_USE: u32 = 3;
    let reason = only_read();
    println!("{}", named(&format!("motivo {reason}")));
    let wanted = if system == "NTFS" { IN_USE } else { 0 };
    check(&named("motivo"), reason == wanted);
    check(
        &named("lo de antes sigue"),
        said(is_as_written()) == Some(true),
    );
}

fn window() {
    // The title is that of the language of the system.
    let show = |letter: char, what: &str| {
        let what = what.to_owned();
        let waiting = thread::spawn(move || {
            let titles = ["Formatear", "Format"].map(|word| wide(&format!("{word} {letter}:")));
            // SAFETY: the titles end in a null.
            let is_open =
                |title: &Vec<u16>| unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) != 0 };
            let found = wait(|| titles.iter().any(is_open));
            sleep(Duration::from_secs(1));
            println!("{what}: {found}");
        });
        // SAFETY: it has no requirements.
        let result = unsafe { SHFormatDrive(0, letter as u32 - 'A' as u32, 0xFFFF, 1) };
        waiting.join().unwrap();
        result as i32
    };
    println!("la de windrost: {}", show('C', "ventana de C"));
    fs::write(r"D:\sigue.txt", "aquí").unwrap();
    println!("sin aceptar: {}", show('D', "ventana para dejarlo"));
    println!("sigue: {}", fs::exists(r"D:\sigue.txt").unwrap());
    println!("aceptada: {}", show('D', "ventana para aceptar"));
    println!("queda: {}", fs::exists(r"D:\sigue.txt").unwrap());
    println!("con las ventanas: {:?}", identity());
}

fn main() {
    // Only the kernel of windrost starts programs from there.
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    if std::env::args()
        .nth(1)
        .is_some_and(|argument| argument == "window")
    {
        return window();
    }
    check("está", wait(is_there));
    fs::write(r"D:\antes.txt", "antes").unwrap();

    check(
        "la de windrost, format",
        format(&["C:", "/FS:NTFS"], "y\r\n", 4),
    );
    let system = device('C').unwrap();
    let input = [2_u32.to_le_bytes(), [0; 4]].concat();
    let result = give(&system, FORMAT, &input, &mut [0; 4]);
    check("la de windrost, la orden", result == ACCESS_DENIED);

    let drive = device('D').unwrap();
    let result = give(&drive, FORMAT, &input, &mut [0; 4]);
    check("sin bloquear", result == NOT_LOCKED);
    drop(drive);
    let open = File::open(r"D:\antes.txt").unwrap();
    check("con algo abierto", format(&["D:", "/FS:exFAT"], "y\r\n", 4));
    drop(open);
    check("sin aceptar", format(&["D:", "/FS:exFAT"], "n\r\n", 5));
    check("sin respuesta", format(&["D:", "/FS:exFAT"], "", 5));
    check(
        "mal nombre",
        format(&["D:", "/FS:FAT32", "/V:a*b"], "y\r\n", 1),
    );
    let kept = fs::read_to_string(r"D:\antes.txt");
    check(
        "no se ha perdido nada",
        kept.is_ok_and(|text| text == "antes"),
    );

    for (number, system) in (1..).zip(["FAT32", "exFAT", "NTFS"]) {
        one(number, system);
    }
    // It can be formatted even if it could only be read.
    check(
        "para acabar",
        format(&["D:", "/FS:exFAT", "/V:FINAL"], "y\r\n", 0),
    );
    println!("formats: {} wrong", WRONG.load(Ordering::Relaxed));
}
