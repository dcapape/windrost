//! Prueba de las zonas horarias. Sin argumentos, hace lo mismo en Windows y en mi-os: las
//! fechas y las zonas son fijas, y de la zona de cada equipo solo mira que todo cuadre.
//!
//! Con `reinicio`, solo en mi-os, cambia la zona y comprueba que se conserva al reiniciar.

use std::ffi::{CStr, CString, c_char, c_void};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::{env, fs, mem};

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Time {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

/// `TIME_ZONE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
struct Zone {
    bias: i32,
    standard_name: [u16; 32],
    standard: Time,
    standard_bias: i32,
    daylight_name: [u16; 32],
    daylight: Time,
    daylight_bias: i32,
}

/// `DYNAMIC_TIME_ZONE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
struct DynamicZone {
    zone: Zone,
    key: [u16; 128],
    disabled: u8,
}

type Convert = unsafe extern "system" fn(*const Zone, *const Time, *mut Time) -> i32;
type ConvertDynamic = unsafe extern "system" fn(*const DynamicZone, *const Time, *mut Time) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToLocalFileTime(source: *const i64, target: *mut i64) -> i32;
    fn GetDynamicTimeZoneInformation(zone: *mut DynamicZone) -> u32;
    fn GetLastError() -> u32;
    fn GetLocalTime(time: *mut Time);
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn GetSystemTime(time: *mut Time);
    fn GetTimeZoneInformation(zone: *mut Zone) -> u32;
    fn GetTimeZoneInformationForYear(year: u16, from: *const DynamicZone, to: *mut Zone) -> i32;
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn LocalFileTimeToFileTime(source: *const i64, target: *mut i64) -> i32;
    fn SystemTimeToFileTime(time: *const Time, target: *mut i64) -> i32;
    fn SystemTimeToTzSpecificLocalTime(z: *const Zone, from: *const Time, to: *mut Time) -> i32;
    fn TzSpecificLocalTimeToSystemTime(z: *const Zone, from: *const Time, to: *mut Time) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn EnumDynamicTimeZoneInformation(index: u32, zone: *mut DynamicZone) -> u32;
    fn GetDynamicTimeZoneInformationEffectiveYears(
        zone: *const DynamicZone,
        first: *mut u32,
        last: *mut u32,
    ) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut i32,
        size: *mut u32,
    ) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

const UNITS_PER_MINUTE: i64 = 600_000_000;

fn error() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetLastError() }
}

fn time(year: u16, month: u16, day: u16, hour: u16, minute: u16) -> Time {
    Time {
        year,
        month,
        day,
        hour,
        minute,
        // Windows no lo mira.
        day_of_week: 9,
        ..Time::default()
    }
}

/// Un cambio de hora: mes, qué domingo y hora.
fn sunday(month: u16, day: u16, hour: u16) -> Time {
    Time {
        month,
        day,
        hour,
        ..Time::default()
    }
}

fn text(time: &Time) -> String {
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} ({})",
        time.year,
        time.month,
        time.day,
        time.hour,
        time.minute,
        time.second,
        time.milliseconds,
        time.day_of_week
    )
}

fn units(time: &Time) -> i64 {
    let mut units = 0;
    // SAFETY: los punteros son válidos durante la llamada.
    assert_eq!(unsafe { SystemTimeToFileTime(time, &mut units) }, 1);
    units
}

fn key(name: &str) -> [u16; 128] {
    let mut key = [0; 128];
    for (target, unit) in key.iter_mut().zip(name.encode_utf16()) {
        *target = unit;
    }
    key
}

fn read_key(zone: &DynamicZone) -> String {
    let text = String::from_utf16_lossy(&zone.key);
    text.split('\0').next().unwrap_or_default().into()
}

fn convert(action: Convert, zone: &Zone, source: &Time) -> String {
    let mut target = Time::default();
    // SAFETY: los punteros son válidos durante la llamada.
    match unsafe { action(zone, source, &mut target) } {
        0 => format!("error {}", error()),
        _ => text(&target),
    }
}

fn both(zone: &Zone, source: Time) {
    println!(
        "  {}: local {}; universal {}",
        text(&source),
        convert(SystemTimeToTzSpecificLocalTime, zone, &source),
        convert(TzSpecificLocalTimeToSystemTime, zone, &source)
    );
}

fn conversions() {
    let madrid = Zone {
        bias: -60,
        standard: sunday(10, 5, 3),
        daylight: sunday(3, 5, 2),
        daylight_bias: -60,
        ..Zone::default()
    };
    println!("Madrid");
    for (month, day) in [(3, 29), (10, 25)] {
        for hour in 0..4 {
            both(&madrid, time(2026, month, day, hour, 0));
            let last = Time {
                second: 59,
                milliseconds: 999,
                ..time(2026, month, day, hour, 59)
            };
            both(&madrid, last);
        }
    }
    both(&madrid, time(2026, 1, 1, 0, 0));
    both(&madrid, time(2025, 12, 31, 23, 30));
    both(&madrid, time(2024, 2, 29, 23, 30));

    let sydney = Zone {
        bias: -600,
        standard: sunday(4, 1, 3),
        daylight: sunday(10, 1, 2),
        daylight_bias: -60,
        ..Zone::default()
    };
    println!("Sídney");
    for (month, day, hour) in [
        (4, 4, 15),
        (4, 4, 16),
        (4, 5, 1),
        (4, 5, 2),
        (4, 5, 3),
        (10, 3, 15),
        (10, 3, 16),
        (10, 4, 1),
        (10, 4, 2),
        (10, 4, 3),
        (12, 31, 13),
    ] {
        both(&sydney, time(2026, month, day, hour, 30));
    }

    // Terranova cambiaba a las 00:01, y tiene media hora de más.
    let newfoundland = Zone {
        bias: 210,
        standard: Time {
            minute: 1,
            ..sunday(11, 1, 0)
        },
        daylight: Time {
            minute: 1,
            ..sunday(3, 2, 0)
        },
        daylight_bias: -60,
        ..Zone::default()
    };
    println!("Terranova");
    for (month, day, hour, minute) in [
        (3, 14, 3, 30),
        (3, 14, 3, 31),
        (11, 7, 2, 30),
        (11, 7, 2, 31),
    ] {
        both(&newfoundland, time(2010, month, day, hour, minute));
    }
    for (month, minute) in [(3, 0), (3, 1), (3, 59), (11, 0), (11, 1)] {
        let day = if month == 3 { 14 } else { 7 };
        both(&newfoundland, time(2010, month, day, 0, minute));
    }

    // Con fechas concretas solo cambia ese año.
    let once = Zone {
        standard: time(2026, 9, 10, 3, 0),
        daylight: time(2026, 5, 4, 2, 0),
        ..madrid
    };
    println!("solo en 2026");
    for (year, month, day, hour) in [
        (2025, 7, 1, 0),
        (2026, 5, 4, 0),
        (2026, 5, 4, 1),
        (2026, 9, 10, 0),
        (2026, 9, 10, 1),
        (2027, 7, 1, 0),
    ] {
        both(&once, time(year, month, day, hour, 0));
    }

    println!("otras");
    let summer = time(2026, 7, 1, 12, 0);
    let extra = Zone {
        standard_bias: -15,
        ..madrid
    };
    both(&extra, time(2026, 1, 1, 12, 0));
    both(&extra, time(2026, 3, 29, 0, 50));
    both(&extra, summer);
    // Sin cambios de hora no se mira `StandardBias`.
    let without = Zone {
        standard: Time::default(),
        daylight: Time::default(),
        ..extra
    };
    both(&without, summer);
    let half = Zone {
        daylight: Time::default(),
        ..madrid
    };
    both(&half, summer);

    println!("mal hechas");
    for standard in [
        sunday(13, 5, 3),
        sunday(10, 0, 3),
        sunday(10, 6, 3),
        sunday(10, 5, 24),
        time(2026, 2, 30, 3, 0),
    ] {
        both(&Zone { standard, ..madrid }, summer);
    }
    both(&madrid, time(2026, 2, 30, 0, 0));
    both(&madrid, time(2026, 2, 28, 24, 0));
    both(&madrid, time(1600, 1, 1, 0, 0));
    both(&madrid, time(1601, 1, 1, 0, 0));
    both(&madrid, time(30827, 12, 31, 23, 59));
    both(&madrid, time(30828, 1, 1, 0, 0));
}

fn rule(zone: &Zone) -> String {
    let (standard, daylight) = (text(&zone.standard), text(&zone.daylight));
    let (bias, extra, summer) = (zone.bias, zone.standard_bias, zone.daylight_bias);
    format!("{bias}; {standard} {extra}; {daylight} {summer}")
}

/// La lista de zonas y cómo han ido cambiando.
fn list() {
    // SAFETY: son enteros, y los punteros son válidos en cada llamada.
    unsafe {
        let mut zone: DynamicZone = mem::zeroed();
        let mut zones = Vec::new();
        while EnumDynamicTimeZoneInformation(zones.len() as u32, &mut zone) == 0 {
            zones.push(zone);
        }
        println!("zonas: {}", zones.len());
        for zone in &zones {
            let (mut first, mut last) = (0, 0);
            let found = GetDynamicTimeZoneInformationEffectiveYears(zone, &mut first, &mut last);
            println!("{}: {}", read_key(zone), rule(&zone.zone));
            println!("  años: {found} {first} {last}");
        }
        let find = |name: &str| zones.iter().find(|zone| read_key(zone) == name).copied();
        let ex = |name: &CStr| -> ConvertDynamic {
            // Rust no las tiene en su biblioteca de importación.
            let module = LoadLibraryA(c"kernel32.dll".as_ptr());
            mem::transmute(GetProcAddress(module, name.as_ptr()))
        };
        let to_local = ex(c"SystemTimeToTzSpecificLocalTimeEx");
        let to_universal = ex(c"TzSpecificLocalTimeToSystemTimeEx");
        for name in ["Eastern Standard Time", "Morocco Standard Time"] {
            println!("{name}");
            let mut zone = find(name).unwrap();
            for year in [1990, 2006, 2007, 2016, 2026, 2100] {
                let mut old = Zone::default();
                let done = GetTimeZoneInformationForYear(year, &zone, &mut old);
                println!("  {year}: {done} {}", rule(&old));
            }
            for disabled in [0, 1] {
                zone.disabled = disabled;
                for year in [2006, 2007] {
                    let (mut local, mut universal) = (Time::default(), Time::default());
                    let spring = time(year, 3, 20, 12, 0);
                    let a = to_local(&zone, &spring, &mut local);
                    let b = to_universal(&zone, &spring, &mut universal);
                    println!("  {a} {}, {b} {}", text(&local), text(&universal));
                }
            }
        }
        zone.key = key("No existe");
        let done = GetTimeZoneInformationForYear(2026, &zone, &mut Zone::default());
        println!("desconocida: {done} {}", error());
        let (mut first, mut last) = (0, 0);
        println!(
            "desconocida: {}",
            GetDynamicTimeZoneInformationEffectiveYears(&zone, &mut first, &mut last)
        );
    }
}

/// Lo que dice el registro de la zona elegida.
fn stored(name: &str) -> i32 {
    const LOCAL_MACHINE: u64 = 0x8000_0002;
    const ONLY_DWORD: u32 = 0x10;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let path = wide(r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation");
    let (name, mut value, mut size) = (wide(name), 0, 4);
    // SAFETY: los punteros son válidos durante la llamada.
    let code = unsafe {
        let (path, name) = (path.as_ptr(), name.as_ptr());
        RegGetValueW(
            LOCAL_MACHINE,
            path,
            name,
            ONLY_DWORD,
            null_mut(),
            &mut value,
            &mut size,
        )
    };
    assert_eq!(code, 0);
    value
}

fn current() -> (u32, DynamicZone) {
    // SAFETY: son enteros, y el puntero es válido durante la llamada.
    unsafe {
        let mut zone: DynamicZone = mem::zeroed();
        let state = GetDynamicTimeZoneInformation(&mut zone);
        (state, zone)
    }
}

/// Minutos que hay que sumar ahora a la hora local para tener la universal.
fn offset() -> i64 {
    let (mut universal, mut local) = (Time::default(), Time::default());
    // SAFETY: los punteros son válidos en cada llamada.
    unsafe {
        GetSystemTime(&mut universal);
        GetLocalTime(&mut local);
    }
    let difference = units(&universal) - units(&local);
    // Entre las dos llamadas pasa un momento.
    (difference + UNITS_PER_MINUTE / 2).div_euclid(UNITS_PER_MINUTE)
}

/// La zona de este equipo no se escribe: solo si todos dicen lo mismo de ella.
fn own() {
    let (state, zone) = current();
    // SAFETY: los punteros son válidos en cada llamada.
    unsafe {
        let mut old = Zone::default();
        let same = GetTimeZoneInformation(&mut old) == state;
        println!("la misma: {}", same && old == zone.zone);
        let rules = zone.zone.standard.month != 0;
        println!("estado: {}", (state != 0) == rules && state <= 2);
        let extra = match state {
            0 => 0,
            1 => zone.zone.standard_bias,
            _ => zone.zone.daylight_bias,
        };
        let expected = (zone.zone.bias + extra) as i64;
        println!("hora local: {}", offset() == expected);
        println!("registro: {}", stored("Bias") == zone.zone.bias);

        let (mut now, mut converted) = (Time::default(), Time::default());
        GetSystemTime(&mut now);
        let done = SystemTimeToTzSpecificLocalTime(null(), &now, &mut converted);
        let difference = (units(&now) - units(&converted)) / UNITS_PER_MINUTE;
        println!("convertida: {done} {}", difference == expected);
        let mut back = Time::default();
        let done = TzSpecificLocalTimeToSystemTime(null(), &converted, &mut back);
        println!("de vuelta: {done} {}", back == now);

        // Con archivos se usa siempre la diferencia de ahora.
        for month in [1, 7] {
            let source = units(&time(2026, month, 5, 12, 0));
            let (mut local, mut back) = (0, 0);
            let there = FileTimeToLocalFileTime(&source, &mut local);
            let again = LocalFileTimeToFileTime(&local, &mut back);
            let right = source - local == expected * UNITS_PER_MINUTE && back == source;
            println!("de archivo: {there} {again} {right}");
        }
        let mut year = Zone::default();
        println!(
            "por año: {} {}",
            GetTimeZoneInformationForYear(now.year, null(), &mut year),
            rule(&year) == rule(&zone.zone)
        );
    }
}

// --- La biblioteca de C ---

/// `struct tm`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Broken {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    month: i32,
    year: i32,
    week_day: i32,
    year_day: i32,
    daylight: i32,
}

impl Broken {
    fn new(year: i32, month: i32, day: i32, hour: i32, daylight: i32) -> Self {
        Self {
            year: year - 1900,
            month: month - 1,
            day,
            hour,
            minute: 30,
            daylight,
            ..Self::default()
        }
    }

    fn text(&self) -> String {
        format!(
            "{}-{:02}-{:02} {:02}:{:02}:{:02} ({}, {}) {}",
            self.year + 1900,
            self.month + 1,
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.week_day,
            self.year_day,
            self.daylight
        )
    }
}

/// Una de las dos bibliotecas, cargada por su nombre.
struct Library(*mut c_void);

impl Library {
    fn new(name: &CStr) -> Self {
        // SAFETY: el nombre acaba en nulo.
        let module = unsafe { LoadLibraryA(name.as_ptr()) };
        assert!(!module.is_null());
        Self(module)
    }

    fn address(&self, name: &str) -> *mut c_void {
        let name = CString::new(name).unwrap();
        // SAFETY: igual que arriba.
        let address = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        assert!(!address.is_null(), "falta {name:?}");
        address
    }

    fn convert(&self, name: &str, time: i64) -> Option<Broken> {
        // SAFETY: es el tipo de estas funciones, y el resultado dura hasta la siguiente.
        unsafe {
            let function: extern "C" fn(*const i64) -> *const Broken =
                mem::transmute(self.address(name));
            function(&time).as_ref().copied()
        }
    }

    fn make(&self, name: &str, mut date: Broken) -> (i64, Broken) {
        // SAFETY: es el tipo de estas funciones.
        let function: extern "C" fn(*mut Broken) -> i64 =
            unsafe { mem::transmute(self.address(name)) };
        (function(&mut date), date)
    }

    fn format(&self, pattern: &CStr, date: &Broken) -> String {
        let mut buffer = [0_u8; 200];
        // SAFETY: es el tipo de `strftime`.
        let count = unsafe {
            let function: extern "C" fn(*mut u8, usize, *const c_char, *const Broken) -> usize =
                mem::transmute(self.address("strftime"));
            function(buffer.as_mut_ptr(), 200, pattern.as_ptr(), date)
        };
        String::from_utf8_lossy(&buffer[..count]).into_owned()
    }

    fn set_zone(&self, zone: &str) {
        let text = CString::new(format!("TZ={zone}")).unwrap();
        // SAFETY: son los tipos de estas funciones.
        unsafe {
            let put: extern "C" fn(*const c_char) -> i32 = mem::transmute(self.address("_putenv"));
            assert_eq!(put(text.as_ptr()), 0);
            let update: extern "C" fn() = mem::transmute(self.address("_tzset"));
            update();
        }
    }

    /// Las variables que describen la zona, y sus nombres.
    fn zone(&self, modern: bool) -> (i32, bool, i32, [String; 2]) {
        // SAFETY: son datos y funciones de la biblioteca, con sus tipos.
        unsafe {
            if modern {
                let get = |name: &str| {
                    let get: extern "C" fn(*mut i32) -> i32 = mem::transmute(self.address(name));
                    let mut value = 0;
                    assert_eq!(get(&mut value), 0);
                    value
                };
                type Name = extern "C" fn(*mut usize, *mut c_char, usize, i32) -> i32;
                let get_name: Name = mem::transmute(self.address("_get_tzname"));
                let names = [0, 1].map(|index| {
                    let (mut size, mut name) = (0, [0; 64]);
                    assert_eq!(get_name(&mut size, name.as_mut_ptr(), 64, index), 0);
                    let name = CStr::from_ptr(name.as_ptr());
                    assert_eq!(size, name.count_bytes() + 1);
                    name.to_string_lossy().into_owned()
                });
                let daylight = get("_get_daylight") != 0;
                return (get("_get_timezone"), daylight, get("_get_dstbias"), names);
            }
            let get = |name: &str| *self.address(name).cast::<i32>();
            let names = *self.address("_tzname").cast::<[*const c_char; 2]>();
            let names = names.map(|name| CStr::from_ptr(name).to_string_lossy().into_owned());
            (
                get("_timezone"),
                get("_daylight") != 0,
                get("_dstbias"),
                names,
            )
        }
    }
}

fn c_library(name: &CStr, modern: bool) {
    let library = Library::new(name);
    println!("{name:?}");
    if modern {
        // En mi-os las dos son la misma, que con esto se comporta como la nueva.
        // SAFETY: es el tipo de esta función.
        unsafe {
            let start: extern "C" fn(i32) -> i32 =
                mem::transmute(library.address("_configure_narrow_argv"));
            start(1);
        }
    } else {
        println!("  antes de usarla: {:?}", library.zone(false));
    }
    for zone in [
        "CET-1CEST",
        "XXX3",
        "IST-5:30",
        "NST3:30:15NDT",
        "UTC0",
        "UTC",
        "EST+5",
        "<+03>-3",
        "EST 5EDT",
        "EST5:EDT",
        "EST5E",
        "AB5CD",
        "A5",
        "EST-",
        "EST5EDT,M3.2.0,M11.1.0",
        "EST5EDT",
    ] {
        library.set_zone(zone);
        println!("  «{zone}»: {:?}", library.zone(modern));
    }

    // Con `TZ`, los cambios de hora son los de Estados Unidos.
    for time in [
        -43_201,
        -43_200,
        -1,
        0,
        331_257_600,
        1_143_961_199,
        1_143_961_200,
        1_162_101_599,
        1_162_101_600,
        1_772_953_199,
        1_772_953_200,
        1_793_512_799,
        1_793_512_800,
    ] {
        let local = library.convert("_localtime64", time);
        let universal = library.convert("_gmtime64", time);
        let show = |date: Option<Broken>| date.map_or("no".into(), |date| date.text());
        println!("  {time}: {}; {}", show(local), show(universal));
        if let Some(date) = local {
            let name = library.format(c"%Z %z %H:%M", &date);
            let unsure = Broken {
                daylight: -1,
                ..date
            };
            println!(
                "    {name}; {} {}",
                library.make("_mktime64", date).0 - time,
                library.make("_mktime64", unsure).0 - time
            );
        }
    }
    for (month, day, hour) in [
        (1, 1, 12),
        (3, 8, 1),
        (3, 8, 2),
        (3, 8, 3),
        (7, 1, 12),
        (11, 1, 0),
        (11, 1, 1),
        (11, 1, 2),
    ] {
        for daylight in [-1, 0, 1] {
            let date = Broken::new(2026, month, day, hour, daylight);
            let (time, fixed) = library.make("_mktime64", date);
            println!("  {} -> {time} {}", date.text(), fixed.text());
        }
    }
    let (time, fixed) = library.make("_mkgmtime64", Broken::new(2026, 7, 1, 12, 1));
    println!("  universal: {time} {}", fixed.text());
    let (time, fixed) = library.make("_mktime64", Broken::new(1969, 12, 31, 12, -1));
    println!("  demasiado pronto: {time} {}", fixed.text());

    // Sin la variable, la de Windows.
    library.set_zone("");
    let zone = current().1.zone;
    let (seconds, daylight, bias, _) = library.zone(modern);
    let rules = zone.standard.month != 0;
    println!(
        "  la del equipo: {} {} {}",
        seconds == (zone.bias + zone.standard_bias) * 60,
        daylight == (rules && zone.daylight_bias != 0),
        !daylight || bias == (zone.daylight_bias - zone.standard_bias) * 60
    );
    let agree = (0..4 * 365).all(|day| {
        let moment = 1_700_000_000 + day * 86_400;
        let date = library.convert("_localtime64", moment).unwrap();
        // De los años con reglas propias la biblioteca no sabe nada.
        let mut local = Time::default();
        let units = (moment + 11_644_473_600) * 10_000_000;
        let source = from_units(units);
        // SAFETY: los punteros son válidos durante la llamada.
        unsafe { SystemTimeToTzSpecificLocalTime(&zone, &source, &mut local) };
        (date.month + 1, date.day, date.hour, date.minute)
            == (
                local.month as i32,
                local.day as i32,
                local.hour as i32,
                local.minute as i32,
            )
    });
    println!("  como Windows: {agree}");
}

fn from_units(units: i64) -> Time {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(source: *const i64, target: *mut Time) -> i32;
    }
    let mut time = Time::default();
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { FileTimeToSystemTime(&units, &mut time) };
    time
}

// --- Solo en mi-os ---

fn tzutil(arguments: &[&str]) -> String {
    let output = Command::new("tzutil").args(arguments).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).replace("\r\n", "|");
    format!("{} {text}", output.status.code().unwrap_or(-1))
}

fn describe(what: &str) {
    let (state, zone) = current();
    let name = String::from_utf16_lossy(&zone.zone.standard_name);
    let name = name.split('\0').next().unwrap_or_default();
    println!(
        "{what}: {} ({name}), estado {}, {} {} minutos",
        read_key(&zone),
        state != 0,
        zone.zone.bias,
        stored("Bias")
    );
}

fn reboot_test() {
    const MARK: &str = r"C:\Temp\zona.txt";
    const REBOOT: u32 = 2;
    const POWER_OFF: u32 = 8;
    let list = fs::read_to_string(r"C:\Windows\System32\zonas.txt").unwrap();
    let first = list.split('\t').next().unwrap();
    if !fs::exists(MARK).unwrap() {
        println!("de fábrica: {}", read_key(&current().1) == first);
        println!("orden: {}", tzutil(&["/g"]) == format!("0 {first}|"));
        let library = Library::new(c"msvcrt.dll");
        library.convert("_localtime64", 0);
        // Con el programa ya en marcha.
        println!("elegir: {}", tzutil(&["/s", "Tokyo Standard Time"]) + "|");
        describe("Tokio");
        println!("ahora: {}", offset());
        let hour = |library: &Library| library.convert("_localtime64", 0).unwrap().hour;
        library.set_zone("");
        println!("biblioteca de C: {}", hour(&library));
        println!("otro proceso: {}", run_self());
        println!("no existe: {}", tzutil(&["/s", "Marte"]));
        println!(
            "varias: {}",
            tzutil(&["/s", "Standard Time"]).ends_with("elegir una|")
        );
        println!(
            "sin verano: {}",
            tzutil(&["/s", "Eastern Standard Time_dstoff"])
        );
        describe("Nueva York sin verano");
        println!("orden: {}", tzutil(&["/g"]));
        println!("elegir: {}", tzutil(&["/s", "UTC"]));
        describe("universal");
        println!("elegir: {}", tzutil(&["/s", "india standard time"]));
        fs::write(MARK, "").unwrap();
        // SAFETY: no recibe punteros. Si sale bien, no vuelve.
        unsafe { ExitWindowsEx(REBOOT, 0) };
    } else {
        describe("tras reiniciar");
        println!("ahora: {}", offset());
        println!("[ok] zona");
        // SAFETY: igual que arriba.
        unsafe { ExitWindowsEx(POWER_OFF, 0) };
    }
}

fn run_self() -> String {
    let this = env::current_exe().unwrap();
    let output = Command::new(this).arg("hora").output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().into()
}

fn main() {
    match env::args().nth(1).as_deref() {
        // Reinicia: en Windows no debe hacer nada.
        Some("reinicio") if fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() => {
            reboot_test();
        }
        Some("hora") => println!("{}", offset()),
        Some(_) => std::process::exit(2),
        None => {
            conversions();
            list();
            own();
            c_library(c"msvcrt.dll", false);
            c_library(c"ucrtbase.dll", true);
        }
    }
}
