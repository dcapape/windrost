//! Which fonts there are, for the programs that offer them.

use crate::text::{AnyLogFont, Font, LogFont, Metrics, metrics};
use alloc::string::String;
use alloc::vec::Vec;

/// The two names of each one: the usual one in Windows, which is the one programs ask for, and that
/// of the file it is drawn with.
const FAMILIES: [&str; 10] = [
    "Arial",
    "Arimo",
    "Courier New",
    "Cousine",
    "Segoe Fluent Icons",
    "Segoe MDL2 Assets",
    "Segoe UI",
    "Selawik",
    "Times New Roman",
    "Tinos",
];
const STYLES: [(&str, i32, bool); 4] = [
    ("Normal", 400, false),
    ("Cursiva", 400, true),
    ("Negrita", 700, false),
    ("Negrita cursiva", 700, true),
];
/// Charsets: Western, Greek, Turkish, Baltic, Cyrillic and Central European.
const SCRIPTS: [(u8, &str); 6] = [
    (0, "Occidental"),
    (161, "Griego"),
    (162, "Turco"),
    (186, "Báltico"),
    (204, "Cirílico"),
    (238, "Centroeuropeo"),
];
const ANY_SCRIPT: u8 = 1;
const TRUE_TYPE: u32 = 4;
const HEIGHT: i32 = 32;

/// `ENUMLOGFONTEXW` and `ENUMLOGFONTEXA`.
#[repr(C)]
struct Described<T> {
    font: AnyLogFont<T>,
    full: [T; 64],
    style: [T; 32],
    script: [T; 32],
}

/// `NEWTEXTMETRICEXW` and `NEWTEXTMETRICEXA`.
#[repr(C)]
struct Measured<T> {
    metrics: Metrics<T>,
    flags: u32,
    em: u32,
    cell: u32,
    average: u32,
    /// Which letters it has (`FONTSIGNATURE`).
    signature: [u32; 6],
}

type Told = unsafe extern "system" fn(u64, u64, u32, u64) -> i32;

/// A character type of the texts.
trait Unit: Copy + Default {
    /// The limits of `metrics`.
    const LIMITS: [Self; 4];
    fn all(text: &str) -> Vec<Self>;
    fn font(log: &LogFont) -> AnyLogFont<Self>;
}

impl Unit for u16 {
    const LIMITS: [Self; 4] = [' ' as u16, 0xFFFC, 0x1F, ' ' as u16];
    fn all(text: &str) -> Vec<Self> {
        text.encode_utf16().collect()
    }
    fn font(log: &LogFont) -> AnyLogFont<Self> {
        *log
    }
}

impl Unit for u8 {
    const LIMITS: [Self; 4] = [b' ', 255, 0x1F, b' '];
    fn all(text: &str) -> Vec<Self> {
        text.as_bytes().to_vec()
    }
    fn font(log: &LogFont) -> AnyLogFont<Self> {
        log.narrow()
    }
}

fn filled<T: Unit, const N: usize>(text: &str) -> [T; N] {
    let mut target = [T::default(); N];
    let units = T::all(text);
    for (target, unit) in target.iter_mut().take(N - 1).zip(units) {
        *target = unit;
    }
    target
}

/// In lowercase, to compare the names. It only changes the English letters.
pub fn lower(name: &[u16]) -> Vec<u16> {
    let one = |&unit: &u16| match u8::try_from(unit) {
        Ok(byte) => byte.to_ascii_lowercase() as u16,
        Err(_) => unit,
    };
    name.iter().map(one).collect()
}

fn same(first: &str, second: &[u16]) -> bool {
    let first: Vec<u16> = first.encode_utf16().collect();
    lower(&first) == lower(second)
}

/// With a name, enumerates the styles of that font; without it, one of each.
unsafe fn tell<T: Unit>(name: &[u16], script: u8, by_script: bool, told: u64, data: u64) -> i32 {
    // SAFETY: it is the function given by the program.
    let told: Told = unsafe { core::mem::transmute(told) };
    let mut result = 1;
    // The usual ones, the rest of those installed and those the program may have brought.
    let mut families: Vec<String> = FAMILIES.iter().map(|&family| family.into()).collect();
    if !families.iter().any(|family| same(family, name)) {
        for family in crate::face::other_families() {
            if !families.contains(&family) {
                families.push(family);
            }
        }
        families.sort_by_key(|family| family.to_lowercase());
    }
    for (family, ..) in crate::face::installed() {
        let family = String::from_utf16_lossy(&family);
        if !families.contains(&family) {
            families.push(family);
        }
    }
    let named = families
        .iter()
        .filter(|family| name.is_empty() || same(family, name));
    for family in named {
        let styles = if name.is_empty() { 1 } else { STYLES.len() };
        for &(style, weight, italic) in &STYLES[..styles] {
            let wanted = |(at, (number, _)): (usize, &(u8, &str))| match script {
                ANY_SCRIPT => at == 0 || by_script,
                _ => *number == script,
            };
            let scripts = SCRIPTS.iter().enumerate();
            for (_, &(number, script)) in scripts.filter(|&(at, entry)| wanted((at, entry))) {
                let log = LogFont::listed(HEIGHT, family, weight, italic, number);
                let font = Font::new(log);
                let metrics = metrics(&font, T::LIMITS);
                let log =
                    LogFont::listed(HEIGHT, family, weight, italic, number).measured(&metrics);
                let full = match style {
                    "Normal" => family.clone(),
                    _ => alloc::format!("{family} {style}"),
                };
                let described = Described::<T> {
                    font: T::font(&log),
                    full: filled(&full),
                    style: filled(style),
                    script: filled(script),
                };
                let flags = match (weight, italic) {
                    (400, false) => 0x40,
                    (_, italic) => ((weight == 700) as u32 * 0x20) | italic as u32,
                };
                let measured = Measured::<T> {
                    average: metrics.average() as u32,
                    metrics,
                    flags,
                    em: crate::face::UNITS as u32,
                    cell: crate::face::UNITS as u32,
                    signature: [0xE000_2AFF, 0xC000_7843, 9, 0, 0x2000_019F, 0],
                };
                // SAFETY: both structures live until it returns.
                result = unsafe {
                    told(
                        &raw const described as u64,
                        &raw const measured as u64,
                        TRUE_TYPE,
                        data,
                    )
                };
                if result == 0 {
                    return 0;
                }
            }
        }
    }
    result
}

unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    if text.is_null() {
        return &[];
    }
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    }
}

unsafe fn narrow(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    unsafe { crate::wide(text, core::ffi::CStr::from_ptr(text.cast()).count_bytes()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesExW(
    _context: u64,
    wanted: *const LogFont,
    told: u64,
    data: u64,
    _flags: u32,
) -> i32 {
    unsafe {
        let wanted = wanted.read_unaligned();
        tell::<u16>(wanted.name(), wanted.script(), true, told, data)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFontFamiliesExA(
    _context: u64,
    wanted: *const AnyLogFont<u8>,
    told: u64,
    data: u64,
    _flags: u32,
) -> i32 {
    unsafe {
        let wanted = wanted.read_unaligned();
        let name = narrow(wanted.name().as_ptr());
        tell::<u8>(&name, wanted.script(), true, told, data)
    }
}

/// The two older ones, which give each font only once.
macro_rules! families {
    ($($wide:ident $narrow:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(
            _context: u64,
            name: *const u16,
            told: u64,
            data: u64,
        ) -> i32 {
            unsafe { tell::<u16>(units(name), ANY_SCRIPT, false, told, data) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow(
            _context: u64,
            name: *const u8,
            told: u64,
            data: u64,
        ) -> i32 {
            unsafe { tell::<u8>(&narrow(name), ANY_SCRIPT, false, told, data) }
        }
    )* };
}

families! {
    EnumFontFamiliesW EnumFontFamiliesA
    EnumFontsW EnumFontsA
}
