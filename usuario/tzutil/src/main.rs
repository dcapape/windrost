//! `tzutil.exe`: says which time zone is set and changes it, with the options of the Windows one.
//! In addition, a city or part of the name is valid when choosing a zone.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::zone::{DynamicZone, Entry, FILE, SystemTime, entries, until_null};
use core::ptr;

comun::runtime!();

const INVALID_HANDLE: u64 = u64::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineW() -> *const u16;
    fn GetDynamicTimeZoneInformation(zone: *mut DynamicZone) -> u32;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn GetLastError() -> u32;
    fn GetStdHandle(which: u32) -> u64;
    fn GetSystemTime(time: *mut SystemTime);
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SetConsoleOutputCP(page: u32) -> i32;
    fn SetDynamicTimeZoneInformation(zone: *const DynamicZone) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

fn say(text: &str) {
    let text = format!("{text}\r\n");
    let mut done = 0;
    // SAFETY: the text is valid during the call.
    unsafe {
        let output = GetStdHandle(-11_i32 as u32);
        WriteFile(output, text.as_ptr(), text.len() as u32, &mut done, 0);
    }
}

const USAGE: &str = "\
Dice o cambia la zona horaria.\r
\r
  tzutil /g          la zona elegida\r
  tzutil /l [texto]  todas las zonas, o las que contengan ese texto\r
  tzutil /s Madrid   elige una, por su nombre o por una ciudad de su descripción\r
\r
Si el nombre acaba en _dstoff no se cambia la hora en verano.";

/// The text of the zone list.
fn read_list() -> Result<String, String> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const OPEN_EXISTING: u32 = 3;
    let path: Vec<u16> = FILE.encode_utf16().chain([0]).collect();
    // SAFETY: the pointers are valid in each call, and the buffer has that size.
    let data = unsafe {
        let file = CreateFileW(path.as_ptr(), GENERIC_READ, 1, 0, OPEN_EXISTING, 0, 0);
        if file == INVALID_HANDLE {
            return Err(format!(
                "no se puede abrir {FILE}: error {}",
                GetLastError()
            ));
        }
        let (mut size, mut read) = (0, 0);
        GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size as usize];
        ReadFile(file, data.as_mut_ptr(), size as u32, &mut read, 0);
        CloseHandle(file);
        data.truncate(read as usize);
        data
    };
    String::from_utf8(data).map_err(|_| format!("{FILE} está estropeado"))
}

/// The zones that have that text in their name or in their description.
fn matching<'a>(list: &'a str, text: &str) -> Vec<Entry<'a>> {
    let text = text.to_lowercase();
    let contains = |field: &str| field.to_lowercase().contains(&text);
    let mut found: Vec<Entry> = entries(list)
        .filter(|entry| contains(entry.key) || contains(entry.display))
        .collect();
    // From west to east, which is how Windows sorts them.
    found.sort_by_key(|entry| -entry.rule.bias);
    found
}

fn describe(entry: &Entry) {
    say(&format!("{}\r\n{}\r\n", entry.display, entry.key));
}

fn choose(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("falta el nombre de la zona".into());
    }
    let list = read_list()?;
    let (name, no_summer) = match name.strip_suffix("_dstoff") {
        Some(name) => (name, true),
        None => (name, false),
    };
    let exact = entries(&list).find(|entry| entry.key.eq_ignore_ascii_case(name));
    let entry = match exact {
        Some(entry) => entry,
        None => {
            let found = matching(&list, name);
            let [entry] = found[..] else {
                found.iter().for_each(describe);
                return Err(match found.len() {
                    0 => format!("no hay ninguna zona con «{name}». Con /l salen todas"),
                    count => format!("hay {count} zonas con «{name}»: hay que elegir una"),
                });
            };
            entry
        }
    };
    let mut now = SystemTime::default();
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTime(&mut now) };
    let mut rule = entry.rule_in(now.year);
    if no_summer {
        rule.standard = SystemTime::default();
        rule.daylight = SystemTime::default();
    }
    let mut zone = entry.describe(&rule);
    zone.fixed = no_summer as u8;
    // SAFETY: same as above.
    if unsafe { SetDynamicTimeZoneInformation(&zone) } == 0 {
        let error = unsafe { GetLastError() };
        return Err(format!("no se puede guardar la zona: error {error}"));
    }
    if exact.is_none() {
        describe(&entry);
    }
    Ok(())
}

fn show() -> Result<(), String> {
    let mut zone = DynamicZone {
        zone: comun::zone::ZoneInformation::EMPTY,
        key: [0; 128],
        fixed: 0,
    };
    // SAFETY: the pointer is valid during the call.
    unsafe { GetDynamicTimeZoneInformation(&mut zone) };
    let key = String::from_utf16_lossy(until_null(&zone.key));
    let suffix = if zone.fixed != 0 { "_dstoff" } else { "" };
    say(&format!("{key}{suffix}"));
    Ok(())
}

/// Separates the first word, which may be in quotes, from the rest.
fn split_word(line: &str) -> (&str, &str) {
    let line = line.trim();
    let (word, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    (word, rest.trim())
}

fn run(line: &str) -> Result<(), String> {
    let (_, arguments) = split_word(line);
    let (option, rest) = split_word(arguments);
    // The name has spaces: it is also valid without quotes.
    let name = rest.trim_matches('"');
    match option.trim_start_matches(['/', '-']) {
        "g" | "G" => show(),
        "l" | "L" => {
            matching(&read_list()?, name).iter().for_each(describe);
            Ok(())
        }
        "s" | "S" => choose(name),
        "?" | "" => {
            say(USAGE);
            Ok(())
        }
        _ => Err(format!("no existe la opción {option}\r\n\r\n{USAGE}")),
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    // SAFETY: the command line ends in a null and lasts as long as the process.
    let line = unsafe {
        SetConsoleOutputCP(65001);
        let line = GetCommandLineW();
        let length = (0..).take_while(|&at| *line.add(at) != 0).count();
        String::from_utf16_lossy(&*ptr::slice_from_raw_parts(line, length))
    };
    let code = match run(&line) {
        Ok(()) => 0,
        Err(error) => {
            say(&format!("Error: {error}"));
            1
        }
    };
    // SAFETY: it ends the process.
    unsafe { ExitProcess(code) }
}
