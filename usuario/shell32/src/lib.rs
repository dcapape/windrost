//! `shell32.dll` de mi-os: dónde están las carpetas del usuario y cómo se reparte
//! una línea de órdenes. También hace de `shlwapi.dll`.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use alloc::vec::Vec;
use core::{ptr, slice};

comun::runtime!();

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// La carpeta pedida no existe.
const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn SetLastError(error: u32);
    fn lstrlenW(text: *const u16) -> i32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_shell32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

// --- Carpetas ---

/// Dónde empieza la ruta de una carpeta.
enum Base {
    Drive,
    /// La que diga `USERPROFILE`.
    Profile,
}
use Base::{Drive, Profile};

struct Folder {
    /// `KNOWNFOLDERID`, con los números en el orden en que se escriben.
    id: u128,
    /// El número que tenía antes (`CSIDL`), o -1.
    old: i32,
    base: Base,
    path: &'static str,
}

const fn folder(id: u128, old: i32, base: Base, path: &'static str) -> Folder {
    Folder {
        id,
        old,
        base,
        path,
    }
}

const FOLDERS: [Folder; 20] = [
    folder(0x5E6C858F_0E22_4760_9AFE_EA3317B67173, 0x28, Profile, ""),
    folder(
        0x3EB685DB_65F9_4CF6_A03A_E3EF65729F3D,
        0x1A,
        Profile,
        r"AppData\Roaming",
    ),
    folder(
        0xF1B32785_6FBA_4FCF_9D55_7B8E7F157091,
        0x1C,
        Profile,
        r"AppData\Local",
    ),
    folder(
        0xA520A1A4_1780_4FF6_BD18_167343C5AF16,
        -1,
        Profile,
        r"AppData\LocalLow",
    ),
    folder(
        0xB4BFCC3A_DB2C_424C_B029_7FE99A87C641,
        0x10,
        Profile,
        "Desktop",
    ),
    folder(
        0xFDD39AD0_238F_46AF_ADB4_6C85480369C7,
        0x05,
        Profile,
        "Documents",
    ),
    folder(
        0x374DE290_123F_4565_9164_39C4925E467B,
        -1,
        Profile,
        "Downloads",
    ),
    folder(
        0x4BD8D571_6D19_48D3_BE97_422220080E43,
        0x0D,
        Profile,
        "Music",
    ),
    folder(
        0x33E28130_4E1E_4676_835A_98395C3BC3BB,
        0x27,
        Profile,
        "Pictures",
    ),
    folder(
        0x18989B1D_99B5_455B_841C_AB7C74E4DDFC,
        0x0E,
        Profile,
        "Videos",
    ),
    folder(
        0xA63293E8_664E_48DB_A079_DF759E0509F7,
        0x15,
        Profile,
        r"AppData\Roaming\Microsoft\Windows\Templates",
    ),
    folder(
        0xDFDF76A2_C82A_4D63_906A_5644AC457385,
        -1,
        Drive,
        r"Users\Public",
    ),
    folder(
        0x62AB5D82_FDC1_4DC3_A9DD_070D1D495D97,
        0x23,
        Drive,
        "ProgramData",
    ),
    folder(
        0x905E63B6_C1BF_494E_B29C_65B732D3D21A,
        0x26,
        Drive,
        "Program Files",
    ),
    folder(
        0x6D809377_6AF0_444B_8957_A3773F02200E,
        -1,
        Drive,
        "Program Files",
    ),
    folder(
        0x7C5A40EF_A0FB_4BFC_874A_C0F2E0B9FA8E,
        0x2A,
        Drive,
        "Program Files (x86)",
    ),
    folder(
        0xF38BF404_1D43_42F2_9305_67DE0B28FC23,
        0x24,
        Drive,
        "Windows",
    ),
    folder(
        0x1AC14E77_02E7_4E5D_B744_2EB1AE5198B7,
        0x25,
        Drive,
        r"Windows\System32",
    ),
    folder(
        0xD65231B0_B2F1_4857_A4CE_A8E7C6EA7D27,
        0x29,
        Drive,
        r"Windows\System32",
    ),
    folder(
        0xFD228CB7_AE11_4AE3_864C_16F3910AB8FE,
        0x14,
        Drive,
        r"Windows\Fonts",
    ),
];

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Ruta de una carpeta, con su nulo. En Windows existen desde que se crea el
/// usuario; aquí, desde que alguien las pide.
fn place(folder: &Folder, create: bool) -> Vec<u16> {
    let root = wide("C:\\");
    let mut path = match folder.base {
        Drive => root,
        Profile => {
            let name = [&wide("USERPROFILE")[..], &[0]].concat();
            let mut value = alloc::vec![0; 260];
            // SAFETY: los punteros son válidos y se dice cuánto cabe.
            let length = unsafe {
                GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), value.len() as u32)
            } as usize;
            if (1..value.len()).contains(&length) {
                value.truncate(length);
                value
            } else {
                root
            }
        }
    };
    for part in folder.path.split('\\').filter(|part| !part.is_empty()) {
        if path.last() != Some(&(b'\\' as u16)) {
            path.push(b'\\' as u16);
        }
        path.extend(part.encode_utf16());
        if create {
            path.push(0);
            // SAFETY: la ruta acaba en nulo. Si ya existe, no hace nada.
            unsafe { CreateDirectoryW(path.as_ptr(), 0) };
            path.pop();
        }
    }
    path.push(0);
    path
}

/// `GUID` como un solo número, con sus partes en el orden en que se escriben.
unsafe fn guid(id: *const u8) -> u128 {
    unsafe {
        let first = id.cast::<u32>().read_unaligned() as u128;
        let second = id.add(4).cast::<u16>().read_unaligned() as u128;
        let third = id.add(6).cast::<u16>().read_unaligned() as u128;
        let rest = u64::from_be(id.add(8).cast::<u64>().read_unaligned()) as u128;
        first << 96 | second << 80 | third << 64 | rest
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderPath(
    id: *const u8,
    flags: u32,
    _token: u64,
    target: *mut *mut u16,
) -> i32 {
    const DONT_VERIFY: u32 = 0x4000;
    unsafe {
        *target = ptr::null_mut();
        let id = guid(id);
        let Some(folder) = FOLDERS.iter().find(|folder| folder.id == id) else {
            return FILE_NOT_FOUND;
        };
        let path = place(folder, flags & DONT_VERIFY == 0);
        let block: *mut u16 = CoTaskMemAlloc(path.len() * 2).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.copy_from_nonoverlapping(path.as_ptr(), path.len());
        *target = block;
    }
    S_OK
}

/// En `target` tienen que caber 260 caracteres.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathW(
    _window: u64,
    old: i32,
    _token: u64,
    _flags: u32,
    target: *mut u16,
) -> i32 {
    let old = old & 0xFF; // por encima van opciones
    let Some(folder) = FOLDERS.iter().find(|folder| folder.old == old) else {
        return E_INVALIDARG;
    };
    let path = place(folder, true);
    unsafe { target.copy_from_nonoverlapping(path.as_ptr(), path.len()) };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderPathW(
    window: u64,
    target: *mut u16,
    old: i32,
    _create: i32,
) -> i32 {
    unsafe { (SHGetFolderPathW(window, old, 0, 0, target) == S_OK) as i32 }
}

// --- Línea de órdenes ---

const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

fn is_blank(c: u16) -> bool {
    c == b' ' as u16 || c == b'\t' as u16
}

/// Reparte una línea según las reglas que publica Microsoft: el nombre del programa
/// acaba en la siguiente comilla o en un espacio, y en los demás las barras solo
/// son especiales delante de una comilla.
fn split(line: &[u16]) -> Vec<Vec<u16>> {
    let (program, mut rest) = match line {
        [QUOTE, inside @ ..] => {
            let end = inside.iter().position(|&c| c == QUOTE);
            let end = end.unwrap_or(inside.len());
            (&inside[..end], &inside[(end + 1).min(inside.len())..])
        }
        _ => {
            let end = line.iter().position(|&c| is_blank(c));
            line.split_at(end.unwrap_or(line.len()))
        }
    };
    let mut all = alloc::vec![program.to_vec()];
    loop {
        let start = rest.iter().position(|&c| !is_blank(c));
        let Some(start) = start else {
            return all;
        };
        rest = &rest[start..];
        let mut argument = Vec::new();
        let mut quoted = false;
        while let Some((&c, after)) = rest.split_first() {
            if is_blank(c) && !quoted {
                break;
            }
            let bars = rest.iter().take_while(|&&c| c == BACKSLASH).count();
            if bars > 0 {
                let before_quote = rest.get(bars) == Some(&QUOTE);
                let kept = if before_quote { bars / 2 } else { bars };
                argument.extend(core::iter::repeat_n(BACKSLASH, kept));
                rest = &rest[bars..];
                if before_quote && bars % 2 == 1 {
                    argument.push(QUOTE);
                    rest = &rest[1..];
                }
                continue;
            }
            rest = after;
            if c != QUOTE {
                argument.push(c);
            } else if quoted && rest.first() == Some(&QUOTE) {
                // Dos seguidas dentro de otras: una de verdad, y se cierran.
                argument.push(QUOTE);
                rest = &rest[1..];
                quoted = false;
            } else {
                quoted = !quoted;
            }
        }
        all.push(argument);
    }
}

/// Todo va en un solo bloque, que el programa suelta con `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CommandLineToArgvW(
    line: *const u16,
    count: *mut i32,
) -> *mut *mut u16 {
    const INVALID_PARAMETER: u32 = 87;
    if line.is_null() || count.is_null() {
        unsafe { SetLastError(INVALID_PARAMETER) };
        return ptr::null_mut();
    }
    let arguments = unsafe {
        let line = slice::from_raw_parts(line, lstrlenW(line) as usize);
        if line.is_empty() {
            let mut name = alloc::vec![0; 1024];
            let length = GetModuleFileNameW(0, name.as_mut_ptr(), name.len() as u32);
            name.truncate(length as usize);
            alloc::vec![name]
        } else {
            split(line)
        }
    };
    // Los punteros acaban en uno nulo, y cada texto también.
    let table = (arguments.len() + 1) * 8;
    let units: usize = arguments.iter().map(|text| text.len() + 1).sum();
    unsafe {
        let block: *mut *mut u16 = LocalAlloc(0, table + units * 2).cast();
        if block.is_null() {
            return block;
        }
        let mut text: *mut u16 = block.cast::<u8>().add(table).cast();
        for (index, argument) in arguments.iter().enumerate() {
            *block.add(index) = text;
            text.copy_from_nonoverlapping(argument.as_ptr(), argument.len());
            *text.add(argument.len()) = 0;
            text = text.add(argument.len() + 1);
        }
        *block.add(arguments.len()) = ptr::null_mut();
        *count = arguments.len() as i32;
        block
    }
}

// --- Lo que no se puede hacer ---

/// No hay programas asociados a los tipos de archivo.
#[unsafe(no_mangle)]
pub extern "system" fn ShellExecuteW(
    _window: u64,
    _verb: u64,
    _file: u64,
    _arguments: u64,
    _folder: u64,
    _show: i32,
) -> u64 {
    const NO_ASSOCIATION: u64 = 31;
    NO_ASSOCIATION
}

#[unsafe(no_mangle)]
pub extern "system" fn ShellExecuteExW(_information: u64) -> i32 {
    const NO_ASSOCIATION: u32 = 1155;
    // SAFETY: no tiene requisitos.
    unsafe { SetLastError(NO_ASSOCIATION) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemFromParsingName(
    _path: u64,
    _context: u64,
    _interface: u64,
    item: *mut u64,
) -> i32 {
    unsafe { *item = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderItem(
    _id: u64,
    _flags: u32,
    _token: u64,
    _interface: u64,
    item: *mut u64,
) -> i32 {
    unsafe { *item = 0 };
    E_NOTIMPL
}

// --- `shlwapi`: rutas y textos ---

/// ¿Es la de un equipo de la red (`\\equipo\carpeta`)? Las que empiezan por `\\?\`
/// o `\\.\` son de este.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathIsNetworkPathW(path: *const u16) -> i32 {
    if path.is_null() {
        return 0;
    }
    let path = unsafe { slice::from_raw_parts(path, lstrlenW(path) as usize) };
    let special = |c: &u16| *c == b'?' as u16 || *c == b'.' as u16;
    match path {
        [BACKSLASH, BACKSLASH, rest @ ..] => !rest.first().is_some_and(special) as i32,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStrDupW(text: *const u16, copy: *mut *mut u16) -> i32 {
    unsafe {
        *copy = ptr::null_mut();
        if text.is_null() {
            return E_INVALIDARG;
        }
        let units = lstrlenW(text) as usize + 1;
        let block: *mut u16 = CoTaskMemAlloc(units * 2).cast();
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.copy_from_nonoverlapping(text, units);
        *copy = block;
    }
    S_OK
}
