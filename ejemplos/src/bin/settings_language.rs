//! The language of the programs: which of the texts inside a file is given, those that are apart in
//! `.mui` files, and changing it from the settings window. Who presses the keys is
//! `cargo xtask test settings-language`.

#![allow(non_snake_case)]

#[path = "settings/window.rs"]
mod window;

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::ptr::null_mut;
use std::thread::sleep;
use std::time::Duration;
use window::{Result, after, choose, controls, open, power, press, row_of, wait, wide};

/// It is there when this has already restarted the machine.
const MARK: &str = r"C:\Temp\settings-language";
const FOLDER: &str = r"C:\Temp\languages";
/// How it is asked, in a program of its own, what the files say.
const TEXTS: &str = "texts";

const FRENCH: u16 = 0x40C;
const ENGLISH: u16 = 0x409;
const GERMAN: u16 = 0x407;
const SPANISH: u16 = 0xC0A;
const MEXICAN: u16 = 0x80A;

type List = unsafe extern "system" fn(u32, *mut u32, *mut u16, *mut u32) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindResourceExW(module: usize, kind: usize, name: usize, language: u16) -> usize;
    fn GetLastError() -> u32;
    fn GetProcessPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn GetSystemDefaultUILanguage() -> u16;
    fn GetThreadPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn GetThreadUILanguage() -> u16;
    fn GetUserDefaultUILanguage() -> u16;
    fn GetUserPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn SetProcessPreferredUILanguages(flags: u32, list: *const u16, count: *mut u32) -> i32;
    fn SetThreadPreferredUILanguages(flags: u32, list: *const u16, count: *mut u32) -> i32;
    fn SetThreadUILanguage(language: u16) -> u16;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadStringW(module: usize, id: u32, target: *mut u16, size: i32) -> i32;
}

const BY_NAME: u32 = 8;
const BY_NUMBER: u32 = 4;
const WITH_ALL: u32 = 0x30;

fn list(function: List, flags: u32) -> String {
    let (mut count, mut size) = (0, 0);
    unsafe {
        let is_known = function(flags, &mut count, null_mut(), &mut size);
        let mut list = vec![0xFFFF; size as usize];
        let is_done = function(flags, &mut count, list.as_mut_ptr(), &mut size);
        let text = String::from_utf16_lossy(&list).replace('\0', ".");
        format!("{is_known}{is_done} {count} {text}")
    }
}

/// The resources of a file: one text in each language, and the mark of those that have others apart.
fn resources(texts: &[(u16, &str)], has_others: bool) -> Vec<u8> {
    const BASE: u32 = 0x1000;
    const STRINGS: u32 = 6;
    const IS_FOLDER: u32 = 0x8000_0000;
    let folder = |names: u16, numbers: u16| {
        let mut header = vec![0; 12];
        header.extend(names.to_le_bytes());
        header.extend(numbers.to_le_bytes());
        header
    };
    let row = |name: u32, target: u32| [name.to_le_bytes(), target.to_le_bytes()].concat();
    let count = texts.len() as u32;
    let marks = u32::from(has_others);
    // First all the folders, then the descriptions, the name and the data.
    let kinds_end = 16 + 8 * (1 + marks);
    let strings_end = kinds_end + 24 + 16 + 8 * count;
    let mark_end = strings_end + 48 * marks;
    let name_at = mark_end + 16 * (count + marks);
    let mut data_at = name_at + 8;
    let mut described = Vec::new();
    let mut data = Vec::new();
    let mut describe = |bytes: &[u8]| {
        let one = [BASE + data_at, bytes.len() as u32, 0, 0];
        described.extend(one.iter().flat_map(|part| part.to_le_bytes()));
        data.extend(bytes);
        while data.len() % 8 != 0 {
            data.push(0);
        }
        data_at = name_at + 8 + data.len() as u32;
    };
    let mut all = folder(marks as u16, 1);
    if has_others {
        all.extend(row(IS_FOLDER | name_at, IS_FOLDER | strings_end));
    }
    all.extend(row(STRINGS, IS_FOLDER | kinds_end));
    all.extend(folder(0, 1));
    all.extend(row(1, IS_FOLDER | (kinds_end + 24)));
    all.extend(folder(0, count as u16));
    for (at, (language, text)) in (0..).zip(texts) {
        all.extend(row(u32::from(*language), mark_end + 16 * at));
        // The one in place 1 of the sixteen.
        let mut group = vec![0, 0, text.encode_utf16().count() as u8, 0];
        group.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        group.resize(group.len() + 28, 0);
        describe(&group);
    }
    if has_others {
        all.extend(folder(0, 1));
        all.extend(row(1, IS_FOLDER | (strings_end + 24)));
        all.extend(folder(0, 1));
        all.extend(row(ENGLISH.into(), mark_end + 16 * count));
        describe(&[0xCD, 0xFE, 0xCD, 0xFE]);
    }
    all.extend(described);
    all.extend(
        [3u16, 77, 85, 73]
            .iter()
            .flat_map(|unit| unit.to_le_bytes()),
    );
    all.extend(data);
    all
}

/// A DLL with nothing but resources. All of them want the same place, like the real ones.
fn library(resources: &[u8]) -> Vec<u8> {
    let mut file = vec![0; 0x200];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    let size = resources.len() as u32;
    let filled = size.next_multiple_of(0x200);
    put(0, b"MZ");
    put(0x3C, &0x40u32.to_le_bytes());
    put(0x40, b"PE\0\0");
    let header = [0x8664u16, 1, 0, 0, 0, 0, 0, 0, 240, 0x2022];
    put(0x44, &header.map(u16::to_le_bytes).concat());
    let optional = 0x58;
    put(optional, &0x20Bu16.to_le_bytes());
    put(optional + 24, &0x1_8000_0000u64.to_le_bytes());
    let numbers = [
        (32, 0x1000),
        (36, 0x200),
        (40, 6),
        (48, 6),
        (56, 0x1000 + size.next_multiple_of(0x1000)),
        (60, 0x200),
        // Of the console, and it can go anywhere and is not run.
        (68, 0x0140_0003),
        (72, 0x10_0000),
        (80, 0x1000),
        (88, 0x10_0000),
        (96, 0x1000),
        (108, 16),
        (112 + 16, 0x1000),
        (112 + 20, size),
    ];
    for (at, number) in numbers {
        put(optional + at, &u32::to_le_bytes(number));
    }
    let section = optional + 240;
    put(section, b".rsrc");
    for (at, number) in [
        (8, size),
        (12, 0x1000),
        (16, filled),
        (20, 0x200),
        (36, 0x4000_0040),
    ] {
        put(section + at, &u32::to_le_bytes(number));
    }
    file.extend(resources);
    file.resize(0x200 + filled as usize, 0);
    file
}

fn write_files() -> Result {
    let folder = Path::new(FOLDER);
    let write = |name: &str, texts: &[(u16, &str)], has_others: bool| -> Result {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        Ok(std::fs::write(
            path,
            library(&resources(texts, has_others)),
        )?)
    };
    let all = [
        (GERMAN, "Baum"),
        (ENGLISH, "tree"),
        (FRENCH, "arbre"),
        (MEXICAN, "árbol"),
    ];
    write("inside.dll", &all, false)?;
    write("few.dll", &[(GERMAN, "Haus"), (ENGLISH, "house")], false)?;
    write("one.dll", &[(GERMAN, "Wort")], false)?;
    write("apart.dll", &[(ENGLISH, "inside")], true)?;
    write(r"es-ES\apart.dll.mui", &[(SPANISH, "aparte")], false)?;
    write(r"fr\apart.dll.mui", &[(FRENCH, "à part")], false)?;
    write(r"en-US\apart.dll.mui", &[(ENGLISH, "apart")], false)?;
    // There are others, but the file does not say so.
    write("alone.dll", &[(ENGLISH, "alone")], false)?;
    write(r"es-ES\alone.dll.mui", &[(SPANISH, "no")], false)?;
    Ok(())
}

fn load(name: &str) -> usize {
    unsafe { LoadLibraryW(wide(&format!(r"{FOLDER}\{name}.dll")).as_ptr()) }
}

fn text(module: usize) -> String {
    let mut text = [0; 40];
    let size = unsafe { LoadStringW(module, 1, text.as_mut_ptr(), 40) };
    String::from_utf16_lossy(&text[..size as usize])
}

fn texts() -> String {
    let names = ["inside", "few", "one", "apart", "alone"];
    names.map(|name| text(load(name))).join(", ")
}

/// In a new program, which is when the language of the user is looked at.
fn say_texts() -> Result {
    std::io::stdout().flush()?;
    let status = Command::new(std::env::current_exe()?).arg(TEXTS).status()?;
    if !status.success() {
        println!("falla: {status}");
    }
    Ok(())
}

fn functions() {
    println!(
        "del usuario: {}",
        list(GetUserPreferredUILanguages, BY_NAME)
    );
    println!(
        "con números: {}",
        list(GetUserPreferredUILanguages, BY_NUMBER)
    );
    println!(
        "del hilo: {}",
        list(GetThreadPreferredUILanguages, BY_NAME | WITH_ALL)
    );
    println!(
        "del programa: {}",
        list(GetProcessPreferredUILanguages, BY_NAME)
    );
    let [user, thread, system] = unsafe {
        [
            GetUserDefaultUILanguage(),
            GetThreadUILanguage(),
            GetSystemDefaultUILanguage(),
        ]
    };
    println!("números: {user:x} {thread:x} {system:x}");
    println!("textos: {}", texts());
    let inside = load("inside");
    let mut count = 0;
    unsafe {
        SetProcessPreferredUILanguages(BY_NAME, wide("fr-CA\0de-DE\0").as_ptr(), &mut count);
        println!("el programa, en francés: {count} {}", text(inside));
        SetThreadPreferredUILanguages(BY_NAME, wide("de\0").as_ptr(), &mut count);
        println!("el hilo, en alemán: {count} {}", text(inside));
        println!(
            "todos: {}",
            list(GetThreadPreferredUILanguages, BY_NAME | WITH_ALL)
        );
        let other = std::thread::spawn(move || text(inside)).join();
        println!("otro hilo: {}", other.unwrap_or_default());
        println!(
            "de otra manera: {:x} {}",
            SetThreadUILanguage(FRENCH),
            text(inside)
        );
        SetThreadPreferredUILanguages(0, std::ptr::null(), &mut count);
        SetProcessPreferredUILanguages(0, std::ptr::null(), &mut count);
        println!("como antes: {}", text(inside));
        let find = |language: u16| {
            let found = FindResourceExW(inside, 6, 1, language);
            if found == 0 { GetLastError() } else { 0 }
        };
        // Exact, only the language, one that there is not, and that of the user.
        let found = [GERMAN, 0x0A, 0x0C, 0x40A, 0x410, 0x400].map(find);
        println!("los que hay: {found:?}");
    }
}

/// The languages that the page shows, which are those with a button to remove them.
fn shown() -> Vec<String> {
    let all = controls();
    let buttons = all
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| text == "Quitar");
    buttons.map(|(at, _)| all[at - 3].1.clone()).collect()
}

/// Presses the button that raises it until it is the first one.
fn raise(name: &str) {
    let place = || shown().iter().position(|one| one == name);
    while let Some(at @ 1..) = place() {
        press(after(name, 1).0);
        if !wait(|| place() == Some(at - 1)) {
            return println!("no sube {name}: {:?}", shown());
        }
    }
}

fn add(name: &str) {
    let Some(row) = row_of("Nuevo", name) else {
        return println!("no está {name}");
    };
    choose(("Nuevo", 281), row);
    press(after("Añadir", 0).0);
    if !wait(|| shown().iter().any(|one| one == name)) {
        println!("no se añade {name}: {:?}", shown());
    }
}

fn main() -> Result {
    if std::env::args().nth(1).as_deref() == Some(TEXTS) {
        println!(
            "    {} | {}",
            list(GetUserPreferredUILanguages, BY_NAME),
            texts()
        );
        return Ok(());
    }
    if Path::new(MARK).exists() {
        std::fs::remove_file(MARK)?;
        println!("tras reiniciar:");
        say_texts()?;
        return power("/s");
    }
    write_files()?;
    functions();
    let mut settings = open("ms-settings:regionlanguage", "Idioma")?;
    println!("al principio: {:?}", shown());
    say_texts()?;
    add("Francés (Francia)");
    println!("añadido: {:?}", shown());
    raise("Francés (Francia)");
    let is_first = wait(|| {
        shown()
            .first()
            .is_some_and(|one| one == "Francés (Francia)")
    });
    println!("preferido: {is_first} {:?}", shown());
    println!("foto del idioma.");
    sleep(Duration::from_millis(2500));
    say_texts()?;
    // The one that was first.
    press(after("Español (España)", 3).0);
    println!("quitado: {} {:?}", wait(|| shown().len() == 2), shown());
    add("Alemán (Alemania)");
    raise("Alemán (Alemania)");
    println!(
        "alemán: {}",
        wait(|| shown().first().is_some_and(|one| one.starts_with("Alemán")))
    );
    say_texts()?;
    println!("cierra la ventana.");
    println!("cerrada: {:?}", settings.wait()?.code());
    std::fs::write(MARK, "")?;
    power("/r")
}
