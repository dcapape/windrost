//! Opens the settings window, says how long it takes and what it shows, and checks that what is
//! chosen in it changes the system: the time zone, the country and all the formats. Who types is
//! `cargo xtask test settings`. It leaves things changed: only for windrost.

#![allow(non_snake_case)]

use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

// That of `C:\Windows` opens this one and ends, so it could not be closed from here.
const PROGRAM: &str = r"C:\Program Files\Gestor\configuracion\configuracion.exe";
const CLASS: &str = "WindrostSettings";

#[link(name = "user32")]
unsafe extern "system" {
    fn CloseClipboard() -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn GetClipboardData(format: u32) -> usize;
    fn GetWindowTextW(window: usize, text: *mut u16, size: i32) -> i32;
    fn IsWindowVisible(window: usize) -> i32;
    fn OpenClipboard(window: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrencyFormatW(
        locale: u32,
        flags: u32,
        value: *const u16,
        format: usize,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetDateFormatW(
        locale: u32,
        flags: u32,
        date: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetDynamicTimeZoneInformation(zone: *mut [u16; 216]) -> u32;
    fn GetLocaleInfoW(locale: u32, kind: u32, target: *mut u16, size: i32) -> i32;
    fn GetNumberFormatW(
        locale: u32,
        flags: u32,
        value: *const u16,
        format: usize,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetTimeFormatW(
        locale: u32,
        flags: u32,
        time: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetUserGeoID(class: u32) -> i32;
    fn GlobalLock(block: usize) -> *const u16;
    fn GlobalUnlock(block: usize) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn until_null(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

/// The name of the zone that is set, which is after its rules, and whether the time does not change
/// in summer.
fn zone() -> (String, bool) {
    const NAME: usize = 172 / 2;
    let mut zone = [0; 216];
    // SAFETY: it has the size of a `DYNAMIC_TIME_ZONE_INFORMATION`.
    unsafe { GetDynamicTimeZoneInformation(&mut zone) };
    let is_fixed = zone[NAME + 128] & 0xFF != 0;
    (until_null(&zone[NAME..NAME + 128]), is_fixed)
}

const USER: u32 = 0x400;
/// Without the changes of the user.
const ORIGINAL: u32 = 0x8000_0000;

fn data(kind: u32) -> String {
    let mut text = [0; 128];
    // SAFETY: the room is given.
    unsafe { GetLocaleInfoW(USER, kind, text.as_mut_ptr(), 128) };
    until_null(&text)
}

fn date(flags: u32) -> String {
    // The fifth of April of 2026, a Sunday, at 9:40:07.
    const DATE: [u16; 8] = [2026, 4, 0, 5, 9, 40, 7, 0];
    let mut text = [0; 128];
    // SAFETY: same as above.
    unsafe { GetDateFormatW(USER, flags, &DATE, null(), text.as_mut_ptr(), 128) };
    until_null(&text)
}

fn time(flags: u32) -> String {
    const TIME: [u16; 8] = [2026, 4, 0, 5, 9, 40, 7, 0];
    let mut text = [0; 128];
    // SAFETY: same as above.
    unsafe { GetTimeFormatW(USER, flags, &TIME, null(), text.as_mut_ptr(), 128) };
    until_null(&text)
}

/// How any program writes things now.
fn samples() -> String {
    const LONG: u32 = 2;
    const NO_SECONDS: u32 = 2;
    let value = wide("-1234567.891");
    let (mut number, mut money) = ([0; 128], [0; 128]);
    // SAFETY: the number ends in a null and the room is given.
    unsafe {
        GetNumberFormatW(USER, 0, value.as_ptr(), 0, number.as_mut_ptr(), 128);
        GetCurrencyFormatW(USER, 0, value.as_ptr(), 0, money.as_mut_ptr(), 128);
    }
    let all = [
        date(0),
        date(LONG),
        time(NO_SECONDS),
        time(0),
        until_null(&number),
        until_null(&money),
    ];
    format!("{} {}", data(0x5C), all.join(" | "))
}

/// A drop-down list: its name, and its number inside the window.
type List<'a> = (&'a str, u16);

/// Chooses a row of a drop-down list, as if with the mouse.
fn choose(window: usize, (name, id): List, index: usize) {
    const SET_SELECTED: u32 = 0x14E;
    const COMMAND: u32 = 0x111;
    const SELECTION_CHANGED: usize = 1;
    let control = list(window, name);
    // The change before this one is seen from here before the window has finished with it. What a
    // person does waits in its queue, but not these messages.
    sleep(Duration::from_millis(200));
    // SAFETY: they carry no pointers.
    unsafe {
        SendMessageW(control, SET_SELECTED, index, 0);
        let notice = usize::from(id) | SELECTION_CHANGED << 16;
        SendMessageW(window, COMMAND, notice, control);
    }
}

/// How many rows a list has and which one is selected.
fn rows(window: usize, name: &str) -> (usize, usize) {
    const COUNT: u32 = 0x146;
    const GET_SELECTED: u32 = 0x147;
    let control = list(window, name);
    // SAFETY: they carry no pointers.
    let ask = |message| unsafe { SendMessageW(control, message, 0, 0) as usize };
    // The page may still be filling it.
    wait(|| (ask(COUNT) as isize > 0 && ask(GET_SELECTED) as isize >= 0).then_some(()));
    (ask(COUNT), ask(GET_SELECTED))
}

/// Chooses all the rows of each list and says how many change the system. It ends with the last one
/// of each.
fn try_all(window: usize, lists: &[(&str, u32)]) {
    for (&(name, kind), id) in lists.iter().zip(300..) {
        let (count, first) = rows(window, name);
        let others = (0..count).filter(|&index| index != first);
        let mut changed = 0;
        for index in others {
            let before = data(kind);
            choose(window, (name, id), index);
            let after = wait(|| Some(data(kind)).filter(|now| *now != before));
            changed += usize::from(after.is_some());
        }
        println!("{name}: {changed} de {}", count.saturating_sub(1));
    }
}

/// Presses the button or the box with that text.
fn click(window: usize, text: &str) {
    const CLICK: u32 = 0xF5;
    let all = controls(window);
    let found = all.iter().find(|(_, own)| own == text);
    let &(control, _) = found.expect("no está el botón");
    // SAFETY: it carries no pointers.
    unsafe { SendMessageW(control, CLICK, 0, 0) };
}

/// What `reg.exe` says that a value has.
fn saved(key: &str, value: &str) -> Option<String> {
    let mut order = Command::new(r"C:\Windows\System32\reg.exe");
    let output = order.args(["query", key, "/v", value]).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().find(|line| line.contains(value))?;
    Some(line.split_whitespace().last()?.into())
}

/// Opens a page in the window that was already open, and says how long it takes.
fn page(window: usize, name: &str, row: &str) {
    let start = Instant::now();
    let mut second = Command::new(PROGRAM);
    let status = second.arg(name).status().expect("no se abre");
    let shown = wait(|| Some(texts(window)).filter(|all| all.iter().any(|text| text == row)));
    let time = start.elapsed().as_millis();
    println!("la segunda se cierra: {status}, en {time} ms");
    println!("{}", shown.unwrap_or_default().join(" | "));
}

fn window() -> Option<usize> {
    // SAFETY: the name ends in a null.
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// Its controls, in order, and what they say.
fn controls(window: usize) -> Vec<(usize, String)> {
    let mut all = Vec::new();
    let mut control = 0;
    loop {
        let mut text = [0; 256];
        // SAFETY: how much fits is given.
        unsafe {
            control = FindWindowExW(window, control, null(), null());
            if control == 0 {
                return all;
            }
            GetWindowTextW(control, text.as_mut_ptr(), text.len() as i32);
        }
        all.push((control, until_null(&text)));
    }
}

fn texts(window: usize) -> Vec<String> {
    let all = controls(window).into_iter();
    all.map(|(_, text)| text).collect()
}

/// The list that goes after a name. `GetDlgItem` is not for the windows of other programs.
fn list(window: usize, name: &str) -> usize {
    let find = || {
        let all = controls(window);
        let at = all.iter().position(|(_, text)| text == name)?;
        all.get(at + 1).map(|&(control, _)| control)
    };
    wait(find).unwrap_or_default()
}

fn copied() -> Option<String> {
    const UNICODE: u32 = 13;
    // SAFETY: the text of the clipboard ends in a null and is read while it is locked.
    unsafe {
        if OpenClipboard(0) == 0 {
            return None;
        }
        let block = GetClipboardData(UNICODE);
        let text = GlobalLock(block);
        let copy = (!text.is_null()).then(|| {
            let units = (0..).map(|at| *text.add(at));
            let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            GlobalUnlock(block);
            String::from_utf16_lossy(&units)
        });
        CloseClipboard();
        copy
    }
}

/// Waits until something happens, for as long as whoever types may take.
fn wait<T>(what: impl Fn() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if let Some(result) = what() {
            return Some(result);
        }
        sleep(Duration::from_millis(2));
    }
    None
}

fn main() {
    let start = Instant::now();
    let before = zone();
    println!("leer la zona: {} ms", start.elapsed().as_millis());
    let start = Instant::now();
    data(0x1F);
    println!("leer un formato: {} ms", start.elapsed().as_millis());
    let start = Instant::now();
    let mut first = Command::new(PROGRAM).spawn().expect("no se abre");
    let open = wait(window).expect("no aparece la ventana");
    println!("tarda en abrir: {} ms", start.elapsed().as_millis());
    println!("{}", texts(open).join(" | "));
    println!("página de la hora");
    let after = wait(|| Some(zone()).filter(|zone| *zone != before));
    println!("cambia la zona: {}", after.is_some());
    println!("de {} a {}", before.0, after.unwrap_or_default().0);
    println!("casilla del verano");
    println!(
        "cambia el verano: {}",
        wait(|| zone().1.then_some(())).is_some()
    );

    let is_asking = || {
        texts(open)
            .iter()
            .any(|text| text.starts_with("Sincronizando"))
    };
    let last_time = || {
        let last = texts(open);
        let at = last.iter().position(|text| text == "Última sincronización");
        at.map_or(String::new(), |at| last[at + 1].clone())
    };
    // Without a taskbar and without a network: only what is saved and what it says.
    let advanced = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    let time = r"HKLM\SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
    for (text, key, value) in [
        ("Mostrar los segundos", advanced, "ShowSecondsInSystemClock"),
        (
            "Mostrar la hora y la fecha",
            advanced,
            "ShowSystrayDateTimeValueName",
        ),
        ("Sincronizar al iniciar", time, "Type"),
    ] {
        click(open, text);
        let first = wait(|| saved(key, value));
        // Until what it was doing ends, and then back.
        wait(|| (!is_asking()).then_some(()));
        if key == time {
            // Turning it off clears it.
            println!("sin red: {}", last_time());
        }
        click(open, text);
        let second = wait(|| saved(key, value).filter(|now| Some(now) != first.as_ref()));
        println!("{text}: {first:?} y luego {second:?}");
    }
    // It is saved a little before it starts to ask.
    wait(|| (!is_asking()).then_some(()));

    // For the screenshots, before going on.
    sleep(Duration::from_secs(3));
    const NATION: u32 = 16;
    const COUNTRY: List = ("País o región", 200);
    const LANGUAGE: List = ("Formato regional", 201);
    println!("de fábrica: {}", samples());
    page(open, "región", "País o región");
    println!("página de la región");
    sleep(Duration::from_secs(3));
    // SAFETY: it carries no pointers.
    let nation = || unsafe { GetUserGeoID(NATION) };
    let (before, countries) = (nation(), rows(open, COUNTRY.0).0);
    choose(open, COUNTRY, 0);
    let after = wait(|| Some(nation()).filter(|&now| now != before));
    println!("País o región: {before} -> {after:?}, de {countries}");
    let spanish = rows(open, LANGUAGE.0).1;
    let english = find_language(open, LANGUAGE, "en-US");
    println!("en inglés: {}", samples());
    println!("formatos en inglés");
    sleep(Duration::from_secs(3));
    choose(open, LANGUAGE, spanish);
    wait(|| Some(data(0x5C)).filter(|name| name == "es-ES"));
    // The last row of the halves is without any, and that is tried separately.
    try_all(
        open,
        &[
            ("Primer día de la semana", 0x100C),
            ("Fecha corta", 0x1F),
            ("Fecha larga", 0x20),
            ("Hora corta", 0x79),
            ("Hora larga", 0x1003),
            ("Mañana y tarde", 0x28),
        ],
    );
    choose(open, ("Mañana y tarde", 305), 0);
    wait(|| Some(data(0x28)).filter(|text| text == "a. m."));
    page(open, "números", "Separador de listas");
    println!("página de los números");
    sleep(Duration::from_secs(3));
    try_all(
        open,
        &[
            ("Símbolo decimal", 0x0E),
            ("Decimales", 0x11),
            ("Separador de miles", 0x0F),
            ("Grupos de cifras", 0x10),
            ("Signo negativo", 0x51),
            ("Números negativos", 0x1010),
            ("Menores que uno", 0x12),
            ("Separador de listas", 0x0C),
            ("Sistema de medidas", 0x0D),
        ],
    );
    // A combination that is easy to recognize: 1 decimal, spaces, groups of three and "-n".
    let numbers = [
        (("Decimales", 301), 1, 0x11),
        (("Separador de miles", 302), 2, 0x0F),
        (("Grupos de cifras", 303), 0, 0x10),
        (("Signo negativo", 304), 0, 0x51),
        (("Números negativos", 305), 1, 0x1010),
    ];
    pick(open, &numbers);
    page(open, "moneda", "Cantidades positivas");
    println!("página de la moneda");
    sleep(Duration::from_secs(3));
    try_all(
        open,
        &[
            ("Símbolo", 0x14),
            ("Cantidades positivas", 0x1B),
            ("Cantidades negativas", 0x1C),
            ("Símbolo decimal", 0x16),
            ("Decimales", 0x19),
            ("Separador de miles", 0x17),
            ("Grupos de cifras", 0x18),
        ],
    );
    let money = [
        (("Símbolo", 300), 2, 0x14),
        (("Cantidades negativas", 302), 8, 0x1C),
        (("Decimales", 304), 1, 0x19),
        (("Grupos de cifras", 306), 0, 0x18),
    ];
    pick(open, &money);
    println!("cambiado: {}", samples());
    println!("sin cambios: {}", date(ORIGINAL));
    page(open, "región", "País o región");
    choose(open, LANGUAGE, english);
    wait(|| Some(data(0x5C)).filter(|name| name == "en-US"));
    choose(open, LANGUAGE, spanish);
    wait(|| Some(data(0x5C)).filter(|name| name == "es-ES"));
    println!("otra vez de fábrica: {}", samples());

    page(open, "ms-settings:about", "Sistema");
    println!("página del sistema");
    println!("copiado: {}", wait(copied).unwrap_or_default());
    println!("cerrada: {}", first.wait().expect("no se cierra"));

    // Again, now that everything has been read from the disk once.
    let start = Instant::now();
    let mut again = Command::new(PROGRAM).spawn().expect("no se abre");
    wait(window).expect("no aparece la ventana");
    println!("tarda otra vez: {} ms", start.elapsed().as_millis());
    again.kill().expect("no se puede cerrar");
}

/// Goes down the list until that language is chosen, and says which row it is.
fn find_language(window: usize, list: List, wanted: &str) -> usize {
    let (count, chosen) = rows(window, list.0);
    for index in chosen + 1..count {
        let before = data(0x5C);
        choose(window, list, index);
        let now = wait(|| Some(data(0x5C)).filter(|now| *now != before));
        if now.as_deref() == Some(wanted) {
            return index;
        }
    }
    println!("no está {wanted}");
    chosen
}

/// Chooses a row of each list, and waits until the piece of data changes if it was another one.
fn pick(window: usize, all: &[(List, usize, u32)]) {
    for &(list, index, kind) in all {
        if rows(window, list.0).1 != index {
            let before = data(kind);
            choose(window, list, index);
            wait(|| Some(data(kind)).filter(|now| *now != before));
        }
    }
}
