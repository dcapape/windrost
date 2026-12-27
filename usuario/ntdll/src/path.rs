//! Rutas de Windows. El núcleo solo entiende rutas completas: las relativas, los
//! puntos y las barras normales se resuelven aquí, como en NT.

use crate::peb;
use crate::sync::Lock;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::slice;

const SEPARATOR: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
/// Prefijo con el que el núcleo distingue las rutas de Win32.
const NT_PREFIX: &[u8; 4] = br"\??\";

pub unsafe fn from_pointer<'a>(string: *const u16) -> &'a [u16] {
    if string.is_null() {
        return &[];
    }
    unsafe {
        let length = (0..).find(|&i| *string.add(i) == 0).unwrap_or(0);
        slice::from_raw_parts(string, length)
    }
}

pub fn units(string: &UnicodeString) -> &[u16] {
    if string.length == 0 {
        return &[];
    }
    // SAFETY: es una cadena válida de `length` bytes.
    unsafe { slice::from_raw_parts(string.buffer, string.length as usize / 2) }
}

fn is_separator(c: u16) -> bool {
    c == SEPARATOR || c == b'/' as u16
}

/// Protege la carpeta actual, que está en los parámetros del proceso.
static DIRECTORY: Lock<()> = Lock::new(());

fn current_directory() -> Vec<u16> {
    let _guard = DIRECTORY.lock();
    // SAFETY: el núcleo rellena los parámetros.
    unsafe { units(&(*(*peb()).parameters).current_directory).to_vec() }
}

/// Prefijo de los dispositivos: `\\.\NUL`.
const DEVICES: &[u8; 4] = br"\\.\";

/// Si empieza por `\\.\` o `\\?\`.
fn has_prefix(path: &[u16]) -> bool {
    matches!(path, &[a, b, 0x2E | 0x3F, c, ..] if [a, b, c].into_iter().all(is_separator))
}

/// El nombre del dispositivo al que se refiere una ruta, como `NUL` o `CONOUT$`. Solo
/// vale el nombre suelto, salvo `NUL`, que está en todas las carpetas. Un archivo
/// `nul.txt` es corriente.
fn device(path: &[u16]) -> Option<&[u16]> {
    const NAMES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let is = |name: &[u16], device: &str| {
        let upper = |&c: &u16| char::from_u32(c as u32).map(|c| c.to_ascii_uppercase());
        name.iter().map(upper).eq(device.chars().map(Some))
    };
    if has_prefix(path) {
        return None;
    }
    // Windows no hace caso de lo que haya detrás: `NUL:`, `nul.`.
    let mut whole = path;
    while let [rest @ .., 0x20 | 0x2E | COLON] = whole {
        whole = rest;
    }
    let is_port = match whole {
        [kind @ .., number] => {
            // También valen los números pequeños: `COM¹`.
            let digits = [0x31..=0x39, 0xB2..=0xB3, 0xB9..=0xB9];
            digits.iter().any(|digits| digits.contains(number))
                && (is(kind, "COM") || is(kind, "LPT"))
        }
        [] => false,
    };
    if is_port || NAMES.iter().any(|device| is(whole, device)) {
        return Some(whole);
    }
    let last = whole.rsplit(|&c| is_separator(c) || c == COLON).next()?;
    is(last, "NUL").then_some(last)
}

/// Convierte una ruta cualquiera en otra completa, como `C:\carpeta\archivo`.
fn full_path(path: &[u16]) -> Vec<u16> {
    if let Some(name) = device(path) {
        return DEVICES
            .iter()
            .map(|&c| c.into())
            .chain(name.iter().copied())
            .collect();
    }
    let current = current_directory();
    let has_drive = path.len() >= 2 && path[1] == COLON;
    // Tras `\\.\` o `\\?\` no hay unidad: el prefijo hace sus veces, sin la última barra.
    let has_prefix = has_prefix(path);
    let (drive, rest) = if has_prefix {
        path.split_at(3)
    } else if has_drive {
        path.split_at(2)
    } else {
        (&current[..2], path)
    };
    let absolute = rest.first().is_some_and(|&c| is_separator(c));
    let start: &[u16] = if absolute { &[] } else { &current[2..] };

    let mut parts: Vec<&[u16]> = Vec::new();
    for part in start
        .split(|&c| is_separator(c))
        .chain(rest.split(|&c| is_separator(c)))
    {
        let is_dots = |count| part.len() == count && part.iter().all(|&c| c == b'.' as u16);
        if is_dots(2) {
            parts.pop();
        } else if !part.is_empty() && !is_dots(1) {
            parts.push(part);
        }
    }

    let slashes = |&c: &u16| if is_separator(c) { SEPARATOR } else { c };
    let mut full: Vec<u16> = drive.iter().map(slashes).collect();
    for (index, part) in parts.iter().enumerate() {
        full.push(SEPARATOR);
        // A las carpetas intermedias Windows solo les quita un punto final.
        let part = match part {
            [rest @ .., 0x2E] if index + 1 < parts.len() => rest,
            part => part,
        };
        full.extend(part);
    }
    // Windows ignora los puntos y espacios finales del nombre.
    while !parts.is_empty() && matches!(full.last(), Some(0x20 | 0x2E)) {
        full.pop();
    }
    // Una barra final se conserva; la de la raíz es obligatoria.
    if parts.is_empty() || path.last().is_some_and(|&c| is_separator(c)) {
        full.push(SEPARATOR);
    }
    full
}

/// Ruta para el núcleo, terminada en nulo.
pub fn to_nt(path: &[u16]) -> Vec<u16> {
    let prefix = NT_PREFIX.map(u16::from);
    let verbatim = br"\\?\".map(u16::from);
    let mut nt = prefix.to_vec();
    match path.strip_prefix(&verbatim).or(path.strip_prefix(&prefix)) {
        Some(rest) => nt.extend(rest),
        None => {
            let full = full_path(path);
            let device = full.strip_prefix(&DEVICES.map(u16::from));
            nt.extend(device.unwrap_or(&full));
        }
    }
    nt.push(0);
    nt
}

/// Cadena que apunta a un texto terminado en nulo.
pub fn unicode(text: &[u16]) -> UnicodeString {
    let bytes = (text.len() * 2) as u16;
    UnicodeString {
        length: bytes - 2,
        maximum_length: bytes,
        buffer: text.as_ptr() as *mut u16,
    }
}

/// Copia un texto con su nulo final. Si no cabe, devuelve el tamaño necesario.
unsafe fn copy_out(text: &[u16], buffer: *mut u16, size: u32) -> u32 {
    let needed = (text.len() as u32 + 1) * 2;
    if needed > size {
        return needed;
    }
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *buffer.add(text.len()) = 0;
    }
    needed - 2
}

/// Devuelve bytes, no caracteres.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetFullPathName_U(
    path: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let path = unsafe { from_pointer(path) };
    if path.is_empty() {
        return 0;
    }
    let full = full_path(path);
    let result = unsafe { copy_out(&full, buffer, size) };
    if !file_part.is_null() {
        let is_device = device(path).is_some();
        let name = full
            .iter()
            .rposition(|&c| c == SEPARATOR)
            .map_or(0, |i| i + 1);
        let found = result < size && name < full.len() && !is_device;
        let pointer = if found {
            buffer.wrapping_add(name)
        } else {
            core::ptr::null_mut()
        };
        unsafe { *file_part = pointer };
    }
    result
}

/// La cadena resultante se libera con `RtlFreeUnicodeString`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U(
    path: *const u16,
    result: *mut UnicodeString,
    file_part: *mut *mut u16,
    _relative: u64,
) -> u8 {
    let path = unsafe { from_pointer(path) };
    if path.is_empty() || path.len() > 32_000 {
        return 0;
    }
    let nt = to_nt(path);
    let block = unsafe { crate::heap::RtlAllocateHeap(0, 0, nt.len() * 2) }.cast::<u16>();
    if block.is_null() {
        return 0;
    }
    unsafe {
        block.copy_from_nonoverlapping(nt.as_ptr(), nt.len());
        *result = unicode(slice::from_raw_parts(block, nt.len()));
        if !file_part.is_null() {
            *file_part = core::ptr::null_mut();
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetCurrentDirectory_U(size: u32, buffer: *mut u16) -> u32 {
    let directory = current_directory();
    // Sin la barra final, salvo en la raíz.
    let trimmed = if directory.len() > 3 {
        directory.len() - 1
    } else {
        directory.len()
    };
    unsafe { copy_out(&directory[..trimmed], buffer, size) }
}

/// No comprueba que la carpeta exista: eso lo hace antes `kernel32`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCurrentDirectory_U(path: *const UnicodeString) -> Status {
    let mut full = full_path(units(unsafe { &*path }));
    if full.last() != Some(&SEPARATOR) {
        full.push(SEPARATOR);
    }
    let _guard = DIRECTORY.lock();
    // SAFETY: el núcleo rellena los parámetros.
    let current = unsafe { &mut (*(*peb()).parameters).current_directory };
    if (full.len() + 1) * 2 > current.maximum_length as usize {
        return Status::OBJECT_NAME_INVALID;
    }
    current.length = full.len() as u16 * 2;
    // SAFETY: se acaba de comprobar que cabe, con el nulo final.
    unsafe {
        current
            .buffer
            .copy_from_nonoverlapping(full.as_ptr(), full.len());
        *current.buffer.add(full.len()) = 0;
    }
    Status::SUCCESS
}

/// El valor de `PATH`, vacío si no existe.
pub fn search_path() -> Vec<u16> {
    const NAME: [u8; 5] = *b"PATH=";
    // SAFETY: el entorno es una lista de textos con nulo que acaba en uno vacío.
    unsafe {
        let mut text = (*(*crate::peb()).parameters).environment.cast_const();
        while !text.is_null() && *text != 0 {
            let length = (0..).find(|&at| *text.add(at) == 0).unwrap_or(0);
            let variable = core::slice::from_raw_parts(text, length);
            let same = |(&unit, name): (&u16, u8)| {
                unit < 0x80 && (unit as u8).to_ascii_uppercase() == name
            };
            if length >= NAME.len() && variable.iter().zip(NAME).all(same) {
                return variable[NAME.len()..].to_vec();
            }
            text = text.add(length + 1);
        }
    }
    Vec::new()
}
