//! Los formatos de Visual Basic (`VarFormat`) y las conversiones de un tipo a otro
//! (`VarI2FromR8` y las demás), que son una función para cada pareja.

use crate::{ENGLISH, null_mut, take, wide};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VarTokenizeFormatString(
        format: *const u16,
        tokens: *mut u8,
        size: i32,
        first_day: i32,
        first_week: i32,
        language: u32,
        needed: *mut i32,
    ) -> i32;
    fn VarFormatFromTokens(
        value: *const Value,
        format: *const u16,
        tokens: *const u8,
        flags: u32,
        target: *mut *mut u16,
        language: u32,
    ) -> i32;
    fn VarFormatNumber(
        value: *const Value,
        decimals: i32,
        zero: i32,
        parentheses: i32,
        grouped: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarFormatPercent(
        value: *const Value,
        decimals: i32,
        zero: i32,
        parentheses: i32,
        grouped: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarFormatCurrency(
        value: *const Value,
        decimals: i32,
        zero: i32,
        parentheses: i32,
        grouped: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn VarFormatDateTime(value: *const Value, which: i32, flags: u32, target: *mut *mut u16)
    -> i32;
    fn VarMonthName(month: i32, is_short: i32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarWeekdayName(
        day: i32,
        is_short: i32,
        first: i32,
        flags: u32,
        target: *mut *mut u16,
    ) -> i32;
    fn SysAllocString(text: *const u16) -> *const u16;
    fn VarDecFromR8(value: f64, target: *mut [u64; 2]) -> i32;
    fn VarCyMulI4(first: i64, second: i32, target: *mut i64) -> i32;
    fn VarCyFix(value: i64, target: *mut i64) -> i32;
    fn VarCyInt(value: i64, target: *mut i64) -> i32;
    fn VarCyRound(value: i64, decimals: i32, target: *mut i64) -> i32;
    fn VarCyCmpR8(first: i64, second: f64) -> i32;
    fn VarR8Pow(base: f64, power: f64, target: *mut f64) -> i32;
    fn VarR8Round(value: f64, decimals: i32, target: *mut f64) -> i32;
    fn VarR4CmpR8(first: f32, second: f64) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn LoadLibraryW(name: *const u16) -> u64;
}

type Value = [u64; 3];

/// Para números.
const NUMBERS: [&str; 63] = [
    "",
    "0",
    "#",
    "0.00",
    "#.##",
    "#,##0",
    "#,##0.00",
    "#,##0.00;(#,##0.00)",
    "0;-0;cero",
    "0;-0;cero;nulo",
    "0;;z",
    "0%",
    "0.0%",
    "0.00E+00",
    "0.00E-00",
    "0.##e+0",
    "##0.0E+0",
    "0,",
    "0,,.00",
    "$#,##0.00",
    "000000.000",
    "0 kg",
    "0\" uds\"",
    "\\x0\\y",
    "(0)",
    "0.",
    ".00",
    "#,#",
    "0-00-00",
    "+0",
    "a0b",
    "0 days",
    "0:00",
    "0/0",
    "#%",
    "%0",
    "\"x\"",
    "x",
    ";",
    "0;",
    "#;#;",
    "0.0.0",
    "1.0",
    "<0",
    "*0",
    "0*",
    "_0",
    "0_)",
    "\\",
    "\"abc",
    "0\\",
    "0,0,0",
    "0000,0000",
    "#,##0,",
    "0.00,",
    "0,.0",
    "E+0",
    "0E+0",
    "0E0",
    "0E",
    "0e+00",
    "€0",
    "ñ0",
];
/// Los que tienen nombre.
const NAMED: [&str; 18] = [
    "General Number",
    "Currency",
    "Fixed",
    "Standard",
    "Percent",
    "Scientific",
    "Yes/No",
    "True/False",
    "On/Off",
    "General Date",
    "Long Date",
    "Medium Date",
    "Short Date",
    "Long Time",
    "Medium Time",
    "Short Time",
    "general number",
    "FIXED",
];
/// Para fechas.
const DATES: [&str; 71] = [
    "c",
    "d",
    "dd",
    "ddd",
    "dddd",
    "ddddd",
    "dddddd",
    "w",
    "ww",
    "m",
    "mm",
    "mmm",
    "mmmm",
    "mmmmm",
    "q",
    "y",
    "yy",
    "yyy",
    "yyyy",
    "h",
    "hh",
    "n",
    "nn",
    "s",
    "ss",
    "t",
    "tt",
    "ttttt",
    "h AM/PM",
    "hh:nn am/pm",
    "h A/P",
    "h a/p",
    "h AMPM",
    "hh:mm:ss",
    "h:m",
    "m/d/yyyy",
    "dd-mmm-yy",
    "yyyy-mm-dd hh:nn:ss",
    "\"d\"d",
    "\\dd",
    "d \"de\" mmmm",
    "m h",
    "hm",
    "h:mm:ss AM/PM",
    "n:m",
    "ss.00",
    "dd.mm",
    "aaaa",
    "oooo",
    "e",
    "g",
    "b",
    "d;m",
    "D",
    "MMMM",
    "YYYY",
    "H",
    "N",
    "S",
    "Q",
    "W",
    "yyyymmdd",
    "hhnnss",
    "mm/dd",
    "hh.mm",
    "d,m",
    "z d",
    "dx",
    "@d",
    "d@",
    "d0",
];
/// Para textos.
const TEXTS: [&str; 23] = [
    "@",
    "@@@@@",
    "!@@@@@",
    "&",
    "&&&&&",
    "!&&&&&",
    "<",
    ">",
    "<@@",
    ">@@@@@@",
    "@-@",
    "@;vacío",
    "@@;z",
    "(@@@) @@@",
    "!(@@@) @@@",
    "x@",
    "&-&",
    "a>",
    "<>",
    "@ d",
    "!@",
    "!",
    "@@@!",
];

fn real(value: f64) -> Value {
    [5, value.to_bits(), 0]
}

fn date(value: f64) -> Value {
    [7, value.to_bits(), 0]
}

fn whole(value: i32) -> Value {
    [3, value as u32 as u64, 0]
}

fn text(value: &str) -> Value {
    // SAFETY: acaba en nulo. No se suelta: son pocos.
    [8, unsafe { SysAllocString(wide(value).as_ptr()) } as u64, 0]
}

const EMPTY: Value = [0; 3];
const NULL: Value = [1, 0, 0];
const TRUE: Value = [11, 0xFFFF, 0];

/// Lo que ha dejado una de estas funciones.
unsafe fn shown(status: i32, result: *mut u16) -> String {
    match unsafe { take(result) } {
        Some(text) => format!("«{text}»"),
        None if status == 0 => "nada".into(),
        None => format!("error {status:X}"),
    }
}

unsafe fn formatted(value: &Value, format: &str, weeks: (i32, i32)) -> String {
    let mut result = null_mut();
    unsafe {
        let mut tokens = [0_u8; 1024];
        let text = wide(format);
        let (day, week) = weeks;
        let buffer = tokens.as_mut_ptr();
        let mut status =
            VarTokenizeFormatString(text.as_ptr(), buffer, 1024, day, week, ENGLISH, null_mut());
        if status == 0 {
            status = VarFormatFromTokens(value, text.as_ptr(), buffer, 0, &mut result, ENGLISH);
        }
        shown(status, result)
    }
}

unsafe fn formats() {
    let day = date(46385.0 + (14 * 3600 + 5 * 60 + 9) as f64 / 86400.0);
    let start = date(36526.0);
    let numbers: Vec<Value> = [0, 5, -5, 1234567].map(whole).into_iter().collect();
    let reals = [
        0.0, 0.5, -0.5, 1234.5678, -1234.5678, 1e20, 1.5e-7, 12.345, 2.5, 0.045,
    ];
    let numbers = [numbers, reals.map(real).to_vec()].concat();
    let mixed = [
        NULL,
        EMPTY,
        TRUE,
        text("12"),
        text("abc"),
        text(""),
        day,
        real(-0.004),
        real(0.5),
    ];
    let dates = [
        day,
        start,
        date(0.25),
        date(-1.25),
        real(1.5),
        text("abc"),
        text("2/3/2004 5:06"),
    ];
    let texts = ["Hola", "a", "", "larguísimo texto"].map(text);
    let texts = [&texts[..], &[real(12.5), day, NULL, EMPTY, TRUE]].concat();
    let groups: [(&[&str], &[Value]); 5] = [
        (&NUMBERS, &numbers),
        (&NUMBERS[..12], &mixed),
        (&NAMED, &[&mixed[..], &numbers].concat()),
        (&DATES, &dates),
        (&TEXTS, &texts),
    ];
    for (formats, values) in groups {
        for format in formats {
            let all = values
                .iter()
                .map(|value| unsafe { formatted(value, format, (0, 0)) });
            println!("{format}: {}", all.collect::<Vec<_>>().join(" "));
        }
    }
    for first_day in 0..=8 {
        for first_week in 0..4 {
            let days = [0, 1, 2, 6, 363, 364, 365].map(|after| {
                let value = date(36526.0 + after as f64);
                unsafe { formatted(&value, "w ww", (first_day, first_week)) }
            });
            println!("semanas {first_day} {first_week}: {}", days.join(" "));
        }
    }
}

unsafe fn styles() {
    type Style =
        unsafe extern "system" fn(*const Value, i32, i32, i32, i32, u32, *mut *mut u16) -> i32;
    let styles: [(&str, Style); 3] = [
        ("número", VarFormatNumber),
        ("tanto por ciento", VarFormatPercent),
        ("dinero", VarFormatCurrency),
    ];
    let given = [
        (-1, -2, -2, -2),
        (0, -2, -2, -2),
        (3, 0, -1, 0),
        (1, -1, 0, -1),
        (2, 0, 0, -2),
    ];
    let values = [
        real(1234.567),
        real(-1234.567),
        real(0.05),
        real(-0.001),
        whole(0),
        text("7,5"),
        text("x"),
    ];
    for (name, style) in styles {
        for (decimals, zero, parentheses, grouped) in given {
            let all = values.iter().map(|value| unsafe {
                let mut result = null_mut();
                let status = style(value, decimals, zero, parentheses, grouped, 0, &mut result);
                shown(status, result)
            });
            println!(
                "{name} {decimals} {zero} {parentheses} {grouped}: {}",
                all.collect::<Vec<_>>().join(" ")
            );
        }
    }
    unsafe {
        let day = date(46385.25);
        let mut result = null_mut();
        for which in 0..=5 {
            let status = VarFormatDateTime(&day, which, 0, &mut result);
            println!("fecha {which}: {}", shown(status, result));
            result = null_mut();
        }
        for (month, is_short) in [(1, 0), (9, 1), (12, 0), (0, 0), (13, 0)] {
            let status = VarMonthName(month, is_short, 0, &mut result);
            println!("mes {month}: {}", shown(status, result));
            result = null_mut();
        }
        for (day, is_short, first) in [
            (1, 0, 0),
            (1, 0, 1),
            (1, 1, 2),
            (7, 0, 2),
            (0, 0, 0),
            (8, 0, 0),
            (1, 0, 8),
        ] {
            let status = VarWeekdayName(day, is_short, first, 0, &mut result);
            println!("día {day} {first}: {}", shown(status, result));
            result = null_mut();
        }
    }
}

/// Los tipos que se convierten entre sí.
const KINDS: [&str; 14] = [
    "I1", "UI1", "I2", "UI2", "I4", "UI4", "I8", "UI8", "R4", "R8", "Cy", "Date", "Bool", "Dec",
];

/// Cada función, con unos cuantos valores: los enteros van en un registro, los reales en otro
/// y los decimales por su dirección.
unsafe fn conversions() {
    let wholes = [
        0_i64,
        1,
        -1,
        127,
        128,
        255,
        256,
        32767,
        32768,
        65535,
        65536,
        i32::MAX as i64,
        1 << 31,
        u32::MAX as i64,
        1 << 32,
        i64::MAX,
        i64::MIN,
    ];
    let reals = [
        0.0, 0.5, 1.5, 2.5, -0.5, -1.5, 127.5, 255.4, 40000.0, 3e9, 5e9, 1e19, 1e30, 36526.75,
        -2.25,
    ];
    unsafe {
        let library = LoadLibraryW(wide("oleaut32.dll").as_ptr());
        for from in KINDS {
            for to in KINDS {
                let name = format!("Var{to}From{from}\0");
                let address = GetProcAddress(library, name.as_ptr());
                if address == 0 {
                    continue;
                }
                let size = match to {
                    "I1" | "UI1" => 1,
                    "I2" | "UI2" | "Bool" => 2,
                    "I4" | "UI4" | "R4" => 4,
                    "Dec" => 16,
                    _ => 8,
                };
                let show = |status: i32, target: [u64; 2]| {
                    if status != 0 {
                        return format!("{:X}", status);
                    }
                    let bytes = std::slice::from_raw_parts((&raw const target).cast::<u8>(), size);
                    match to {
                        "R4" => format!("{}", f32::from_bits(target[0] as u32)),
                        "R8" | "Date" => format!("{}", f64::from_bits(target[0])),
                        // Los dos primeros bytes no dicen nada.
                        "Dec" => format!(
                            "{}/{}/{:X}",
                            target[1],
                            target[0] >> 32,
                            target[0] as u32 >> 16
                        ),
                        _ if to.starts_with('U') => {
                            format!(
                                "{}",
                                bytes
                                    .iter()
                                    .rev()
                                    .fold(0_u64, |sum, &byte| sum << 8 | byte as u64)
                            )
                        }
                        _ => {
                            let start = if bytes[size - 1] >> 7 == 1 { -1 } else { 0 };
                            format!(
                                "{}",
                                bytes
                                    .iter()
                                    .rev()
                                    .fold(start, |sum: i64, &byte| sum << 8 | byte as i64)
                            )
                        }
                    }
                };
                let mut found = Vec::new();
                match from {
                    "R4" | "R8" | "Date" | "Dec" => {
                        for value in reals {
                            let mut target = [0_u64; 2];
                            let status = match from {
                                "R4" => {
                                    let own: unsafe extern "system" fn(f32, *mut [u64; 2]) -> i32 =
                                        std::mem::transmute(address);
                                    own(value as f32, &mut target)
                                }
                                "Dec" => {
                                    let mut decimal = [0; 2];
                                    if VarDecFromR8(value, &mut decimal) != 0 {
                                        continue;
                                    }
                                    let own: unsafe extern "system" fn(
                                        *const [u64; 2],
                                        *mut [u64; 2],
                                    )
                                        -> i32 = std::mem::transmute(address);
                                    own(&decimal, &mut target)
                                }
                                _ => {
                                    let own: unsafe extern "system" fn(f64, *mut [u64; 2]) -> i32 =
                                        std::mem::transmute(address);
                                    own(value, &mut target)
                                }
                            };
                            found.push(show(status, target));
                        }
                    }
                    _ => {
                        for value in wholes {
                            // Windows redondea mal este: -0,0001 le da -1.
                            if (from, value) == ("Cy", -1) {
                                continue;
                            }

                            let mut target = [0_u64; 2];
                            // Un sí o no solo es eso.
                            let value = if from == "Bool" { -(value & 1) } else { value };
                            let own: unsafe extern "system" fn(i64, *mut [u64; 2]) -> i32 =
                                std::mem::transmute(address);
                            let status = own(value, &mut target);
                            found.push(show(status, target));
                        }
                    }
                }
                println!("{to} de {from}: {}", found.join(" "));
            }
        }
    }
}

unsafe fn sums() {
    let show = |name: &str, status: i32, value: String| println!("{name}: {status:X} {value}");
    unsafe {
        for value in [15_000_i64, -15_000, 12_345, -12_355, i64::MAX] {
            let mut target = 0;
            let status = VarCyMulI4(value, 3, &mut target);
            show(
                "por tres",
                status,
                if status == 0 {
                    target.to_string()
                } else {
                    String::new()
                },
            );
            let status = VarCyFix(value, &mut target);
            show("sin decimales", status, target.to_string());
            let status = VarCyInt(value, &mut target);
            show("hacia abajo", status, target.to_string());
            for decimals in [0, 1, 2, 3, 5] {
                let status = VarCyRound(value, decimals, &mut target);
                show(
                    "redondeo",
                    status,
                    if status == 0 {
                        target.to_string()
                    } else {
                        String::new()
                    },
                );
            }
            println!("comparar: {}", VarCyCmpR8(value, 1.5));
        }
        for (base, power) in [
            (2.0, 10.0),
            (2.0, -1.0),
            (-8.0, 1.0 / 3.0),
            (10.0, 400.0),
            (0.0, 0.0),
        ] {
            let mut target = 0.0;
            let status = VarR8Pow(base, power, &mut target);
            show(
                "potencia",
                status,
                if status == 0 {
                    target.to_string()
                } else {
                    String::new()
                },
            );
        }
        for (value, decimals) in [
            (2.5, 0),
            (3.5, 0),
            (-2.5, 0),
            (1.005, 2),
            (1234.5678, 2),
            (1.5, -1),
            (0.125, 2),
        ] {
            let mut target = 0.0;
            let status = VarR8Round(value, decimals, &mut target);
            show("redondeo", status, target.to_string());
        }
        println!(
            "comparar: {} {} {}",
            VarR4CmpR8(0.1, 0.1),
            VarR4CmpR8(1.0, 2.0),
            VarR4CmpR8(3.0, 2.0)
        );
    }
}

/// Estos los escriben como se diga en la configuración de Windows, así que solo se pueden
/// comparar con uno en inglés de Estados Unidos.
pub unsafe fn run_local() {
    unsafe { styles() };
}

pub unsafe fn run() {
    unsafe {
        formats();
        conversions();
        sums();
    }
}
