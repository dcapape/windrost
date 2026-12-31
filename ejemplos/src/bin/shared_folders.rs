//! The folders that VirtualBox shares, which are drives, and the USB sticks, which are too. Whoever
//! runs the test prepares them, and changes them when this says so: only for windrost, in a virtual
//! machine.

#![allow(non_snake_case)]

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetLogicalDriveStringsW(size: u32, target: *mut u16) -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_size: u32,
        serial: *mut u32,
        maximum: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        system_size: u32,
    ) -> i32;
    fn GetDiskFreeSpaceExW(
        folder: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetVolumePathNameW(path: *const u16, target: *mut u16, size: u32) -> i32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    fn CreateFileMappingW(
        file: isize,
        security: *const u8,
        protection: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> isize;
    fn MapViewOfFile(section: isize, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn UnmapViewOfFile(view: *const u8) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn narrow(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if condition() {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

type Done = Result<(), String>;

/// What is checked, with its place in the program.
macro_rules! check {
    ($found:expr, $wanted:expr) => {
        match ($found, $wanted) {
            (found, wanted) if found != wanted => {
                return Err(format!("línea {}: {found:?} y no {wanted:?}", line!()));
            }
            _ => {}
        }
    };
}

fn show(what: &str, work: impl FnOnce() -> Done) {
    match work() {
        Ok(()) => println!("{what}: bien"),
        Err(why) => println!("{what}: mal, {why}"),
    }
}

/// The Windows error code of what has failed.
fn code<T>(result: std::io::Result<T>) -> i32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(-1), |_| 0)
}

fn text(error: std::io::Error) -> String {
    error.to_string()
}

fn drives() -> String {
    // SAFETY: it has no requirements.
    let present = unsafe { GetLogicalDrives() };
    let letters = (0..26_u8).filter(|at| present >> at & 1 != 0);
    letters.map(|at| (b'A' + at) as char).collect()
}

fn describe(drive: char) {
    let letters = drives();
    let spaced: Vec<String> = letters.chars().map(String::from).collect();
    println!("unidades: {}", spaced.join(" "));
    let kind = |letter: char| {
        let root = wide(&format!("{letter}:\\"));
        // SAFETY: the text ends in a null.
        unsafe { GetDriveTypeW(root.as_ptr()) }.to_string()
    };
    let kinds: Vec<String> = letters.chars().map(kind).collect();
    println!("clases: {}", kinds.join(" "));
    let (mut label, mut system, mut device) = ([0; 64], [0; 64], [0; 128]);
    let (mut serial, mut maximum, mut flags) = (0, 0, 0);
    let (root, name) = (wide(&format!("{drive}:\\")), wide(&format!("{drive}:")));
    // SAFETY: each buffer has the size it says.
    unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            64,
            &mut serial,
            &mut maximum,
            &mut flags,
            system.as_mut_ptr(),
            64,
        );
        QueryDosDeviceW(name.as_ptr(), device.as_mut_ptr(), 128);
    }
    let [label, system, device] = [&label[..], &system, &device].map(narrow);
    println!("{drive}: es {label}, {system}, {device}");
}

/// With how much fits at least, and the drives there are.
fn sizes(least: u64, drives: &str) -> Done {
    let (mut available, mut total, mut free) = (0, 0, 0);
    let mut root = [0; 16];
    let mut list = [0; 64];
    let folder = wide(r"E:\Una carpeta");
    // SAFETY: the pointers are valid during the calls.
    let length = unsafe {
        GetDiskFreeSpaceExW(folder.as_ptr(), &mut available, &mut total, &mut free);
        GetVolumePathNameW(folder.as_ptr(), root.as_mut_ptr(), 16);
        GetLogicalDriveStringsW(64, list.as_mut_ptr())
    };
    check!(total > least && free <= total && available <= total, true);
    check!(narrow(&root), r"E:\");
    let list = String::from_utf16_lossy(&list[..length as usize]);
    check!(list.as_str(), drives);
    Ok(())
}

fn reading() -> Done {
    check!(
        fs::read_to_string(r"E:\hola.txt").map_err(text)?,
        "hola desde work"
    );
    check!(
        fs::read_to_string(r"e:\HOLA.TXT").map_err(text)?,
        "hola desde work"
    );
    let strange = fs::read_to_string(r"E:\Una carpeta\año 😀 €.txt");
    check!(strange.map_err(text)?, "con nombre raro");
    let large = fs::read(r"E:\grande.bin").map_err(text)?;
    check!(large.len(), 5_000_000);
    let mut bytes = large.iter().enumerate();
    check!(bytes.position(|(at, &byte)| byte != (at % 251) as u8), None);
    let mut file = File::open(r"E:\grande.bin").map_err(text)?;
    file.seek(SeekFrom::End(-3)).map_err(text)?;
    let mut last = Vec::new();
    file.read_to_end(&mut last).map_err(text)?;
    check!(last, large[large.len() - 3..].to_vec());
    Ok(())
}

fn writing() -> Done {
    let path = r"E:\escrito.bin";
    let large: Vec<u8> = (0..3_000_001_u32).map(|at| (at * 7 % 253) as u8).collect();
    fs::write(path, &large).map_err(text)?;
    check!(fs::read(path).map_err(text)? == large, true);
    let mut file = OpenOptions::new().append(true).open(path).map_err(text)?;
    file.write_all(b"fin").map_err(text)?;
    file.sync_all().map_err(text)?;
    drop(file);
    let mut options = OpenOptions::new();
    let mut file = options.read(true).write(true).open(path).map_err(text)?;
    check!(file.metadata().map_err(text)?.len(), 3_000_004);
    file.seek(SeekFrom::Start(10)).map_err(text)?;
    file.write_all(b"medio").map_err(text)?;
    file.set_len(20).map_err(text)?;
    file.rewind().map_err(text)?;
    let mut all = Vec::new();
    file.read_to_end(&mut all).map_err(text)?;
    check!(all, [&large[..10], b"medio", &large[15..20]].concat());
    drop(file);
    // Shorter than before: nothing of the old one stays.
    fs::write(path, "corto").map_err(text)?;
    check!(fs::read_to_string(path).map_err(text)?, "corto");
    fs::remove_file(path).map_err(text)?;
    check!(Path::new(path).exists(), false);
    Ok(())
}

fn names(folder: &str) -> std::io::Result<Vec<String>> {
    let entries = fs::read_dir(folder)?;
    let mut names = entries
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<std::io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

fn folders() -> Done {
    let root = names(r"E:\").map_err(text)?;
    let wanted = ["Una carpeta", "grande.bin", "hola.txt", "programa.exe"];
    check!(root, wanted.map(String::from).to_vec());
    fs::create_dir_all(r"E:\a\b\c").map_err(text)?;
    for number in 0..300 {
        fs::write(format!(r"E:\a\b\fichero número {number:03}.txt"), "").map_err(text)?;
    }
    let found = names(r"E:\a\b").map_err(text)?;
    check!((found.len(), found[0].as_str()), (301, "c"));
    check!(found[300].as_str(), "fichero número 299.txt");
    check!(fs::metadata(r"E:\a\b").map_err(text)?.is_dir(), true);

    fs::rename(r"E:\a\b", r"E:\a\otro").map_err(text)?;
    check!(names(r"E:\a").map_err(text)?, ["otro".to_owned()].to_vec());
    let (one, two) = (r"E:\a\otro\uno.txt", r"E:\a\dos.txt");
    fs::write(one, "uno").map_err(text)?;
    fs::write(two, "dos").map_err(text)?;
    fs::rename(one, two).map_err(text)?;
    check!(fs::read_to_string(two).map_err(text)?, "uno");
    // Only the case changes.
    fs::rename(two, r"E:\a\DOS.txt").map_err(text)?;
    check!(names(r"E:\a").map_err(text)?[0].as_str(), "DOS.txt");
    check!(code(fs::remove_dir(r"E:\a")), 145);
    fs::remove_dir_all(r"E:\a").map_err(text)?;
    check!(code(fs::metadata(r"E:\a")), 2);
    Ok(())
}

fn errors() -> Done {
    check!(code(File::open(r"E:\no.txt")), 2);
    check!(code(File::open(r"E:\no\no.txt")), 3);
    check!(code(fs::create_dir(r"E:\Una carpeta")), 183);
    check!(code(File::create_new(r"E:\hola.txt")), 80);
    check!(code(File::open(r"E:\Una carpeta")), 5);
    check!(code(fs::remove_file(r"E:\Una carpeta")), 5);
    check!(code(File::open(r"Q:\no.txt")), 3);
    let alone = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(r"E:\hola.txt");
    let alone = alone.map_err(text)?;
    check!(code(File::open(r"E:\hola.txt")), 32);
    // Its attributes can be seen all the same.
    check!(fs::metadata(r"E:\hola.txt").map_err(text)?.len(), 15);
    drop(alone);
    check!(code(File::open(r"E:\hola.txt")), 0);
    Ok(())
}

fn attributes() -> Done {
    const READ_ONLY: u32 = 1;
    let path = r"E:\atributos.txt";
    fs::write(path, "algo").map_err(text)?;
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = OpenOptions::new().write(true).open(path).map_err(text)?;
    let times = FileTimes::new().set_modified(then);
    file.set_times(times).map_err(text)?;
    drop(file);
    let data = fs::metadata(path).map_err(text)?;
    check!(data.modified().map_err(text)?, then);
    let mut permissions = data.permissions();
    permissions.set_readonly(true);
    fs::set_permissions(path, permissions.clone()).map_err(text)?;
    let now = fs::metadata(path).map_err(text)?.file_attributes();
    check!(now & READ_ONLY, READ_ONLY);
    check!(code(OpenOptions::new().write(true).open(path)), 5);
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).map_err(text)?;
    fs::remove_file(path).map_err(text)?;
    Ok(())
}

fn across() -> Done {
    let (inside, outside) = (r"C:\Temp\compartido.txt", r"E:\compartido.txt");
    fs::write(inside, "de un lado a otro").map_err(text)?;
    fs::copy(inside, outside).map_err(text)?;
    check!(
        fs::read_to_string(outside).map_err(text)?,
        "de un lado a otro"
    );
    // This one only changes the name.
    check!(code(fs::rename(outside, r"C:\Temp\otro.txt")), 17);
    fs::remove_file(inside).map_err(text)?;
    let (from, to) = (wide(outside), wide(inside));
    // SAFETY: the texts end in a null.
    check!(unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) }, 1);
    check!(Path::new(outside).exists(), false);
    check!(
        fs::read_to_string(inside).map_err(text)?,
        "de un lado a otro"
    );
    fs::remove_file(inside).map_err(text)?;
    Ok(())
}

fn current() -> Done {
    let old = std::env::current_dir().map_err(text)?;
    std::env::set_current_dir(r"E:\Una carpeta").map_err(text)?;
    let here = std::env::current_dir().map_err(text)?;
    check!(here.to_string_lossy().as_ref(), r"E:\Una carpeta");
    check!(
        fs::read_to_string(r"..\hola.txt").map_err(text)?,
        "hola desde work"
    );
    check!(
        fs::read_to_string(r"\hola.txt").map_err(text)?,
        "hola desde work"
    );
    check!(Path::new(r"C:\Windows").exists(), true);
    let whole = fs::canonicalize("año 😀 €.txt").map_err(text)?;
    let wanted = r"\\?\E:\Una carpeta\año 😀 €.txt";
    check!(whole.to_string_lossy().as_ref(), wanted);
    std::env::set_current_dir(old).map_err(text)?;
    Ok(())
}

fn mapped() -> Done {
    const READ_WRITE: u32 = 4;
    const WRITE: u32 = 2;
    let path = r"E:\memoria.bin";
    fs::write(path, vec![7; 10_000]).map_err(text)?;
    let mut options = OpenOptions::new();
    let file = options.read(true).write(true).open(path).map_err(text)?;
    // SAFETY: only what is mapped is touched, before it is closed.
    unsafe {
        let handle = file.as_raw_handle() as isize;
        let section = CreateFileMappingW(handle, null(), READ_WRITE, 0, 0, null());
        let view = MapViewOfFile(section, WRITE, 0, 0, 0);
        if view.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let view_bytes = std::slice::from_raw_parts_mut(view, 10_000);
        check!(view_bytes.iter().all(|&byte| byte == 7), true);
        view_bytes[9_000] = 9;
        UnmapViewOfFile(view);
        CloseHandle(section);
    }
    drop(file);
    let data = fs::read(path).map_err(text)?;
    check!((data.len(), data[8_999], data[9_000]), (10_000, 7, 9));
    fs::remove_file(path).map_err(text)?;
    Ok(())
}

fn program() -> Done {
    let output = Command::new(r"E:\programa.exe").arg("here").output();
    let output = output.map_err(text)?;
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    check!(said.trim(), r"E:\programa.exe");
    Ok(())
}

fn only_read() -> Done {
    check!(
        fs::read_to_string(r"Z:\hola.txt").map_err(text)?,
        "hola desde only-read"
    );
    check!(code(fs::write(r"Z:\nuevo.txt", "no")), 19);
    check!(
        code(OpenOptions::new().write(true).open(r"Z:\hola.txt")),
        19
    );
    check!(code(fs::create_dir(r"Z:\carpeta")), 19);
    check!(code(fs::remove_file(r"Z:\hola.txt")), 19);
    check!(code(fs::rename(r"Z:\hola.txt", r"Z:\otro.txt")), 19);
    check!(
        names(r"Z:\").map_err(text)?,
        ["hola.txt".to_owned()].to_vec()
    );
    Ok(())
}

fn changing() -> Done {
    println!("cambiar desde fuera");
    let is_there = wait(|| fs::read_to_string(r"E:\nuevo.txt").is_ok_and(|t| t == "desde fuera"));
    check!(is_there, true);
    fs::write(r"E:\dentro.txt", "desde dentro: ñ €").map_err(text)?;
    println!("mirar desde fuera");
    Ok(())
}

/// A stick that was already plugged in, and another one that comes and goes.
fn usb() {
    const KEPT: &str = r"E:\fuera.txt";
    println!("hay una: {}", wait(|| drives().contains('D')));
    describe('D');
    let read = fs::read_to_string(r"D:\hola.txt").map_err(text);
    println!("sin tabla: {read:?}");
    println!("enchufar otra");
    println!("llega otra: {}", wait(|| drives().contains('E')));
    describe('E');
    show("tamaño", || sizes(290 << 20, "C:\\\0D:\\\0E:\\\0"));
    show("leer", reading);
    show("escribir", writing);
    show("carpetas", folders);
    show("errores", errors);
    show("atributos", attributes);
    show("entre unidades", across);
    show("carpeta actual", current);
    show("en memoria", mapped);
    show("un programa", program);
    fs::write(KEPT, "desde dentro: ñ €").unwrap();
    let mut open = File::open(r"E:\grande.bin").unwrap();
    // What is left to be saved takes a second.
    sleep(Duration::from_secs(3));
    println!("desenchufar");
    println!("se va: {}", wait(|| !drives().contains('E')));
    println!("lo que estaba abierto: {}", code(open.read(&mut [0; 9])));
    println!("lo demás: {}", code(File::open(KEPT)));
    drop(open);
    println!("enchufar otra vez");
    let read = || fs::read_to_string(KEPT).is_ok_and(|text| text == "desde dentro: ñ €");
    println!("vuelve: {}", wait(read));
    println!("la otra sigue: {}", fs::read(r"D:\hola.txt").is_ok());
}

fn main() {
    // Only the kernel of windrost starts programs from there.
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    if std::env::args().nth(1).as_deref() == Some("here") {
        println!("{}", std::env::current_exe().unwrap().display());
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("usb") {
        return usb();
    }
    wait(|| drives().contains('E'));
    describe('E');
    // The disk of the test has much less.
    show("tamaño", || sizes(2 << 30, "C:\\\0E:\\\0Z:\\\0"));
    show("leer", reading);
    show("escribir", writing);
    show("carpetas", folders);
    show("errores", errors);
    show("atributos", attributes);
    show("entre unidades", across);
    show("carpeta actual", current);
    show("en memoria", mapped);
    show("un programa", program);
    show("solo para leer", only_read);
    show("cambiar desde fuera", changing);
    println!("compartir otra");
    let read = || fs::read_to_string(r"Y:\hola.txt").is_ok_and(|text| text == "hola desde later");
    println!("llega otra: {}", if wait(read) { "bien" } else { "mal" });
    println!("dejar de compartirla");
    let left = wait(|| !drives().contains('Y') && fs::read_dir(r"Y:\").is_err());
    println!("se va: {}", if left { "bien" } else { "mal" });
}
