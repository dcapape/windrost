//! Direcciones `file:` de `shlwapi`.

use crate::text::*;
use crate::{E_INVALIDARG, E_OUTOFMEMORY, S_FALSE, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const E_POINTER: i32 = 0x8000_4003_u32 as i32;

/// ¿Empieza por un esquema, como `http:`? Una sola letra es una unidad.
pub fn has_scheme(text: &[u16]) -> bool {
    let is_scheme =
        |&c: &u16| u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c));
    let length = text.iter().take_while(|c| is_scheme(c)).count();
    length > 1 && text.get(length) == Some(&COLON)
}

/// Las carpetas `.` y `..` llevan siempre su barra, también al final.
fn ends_in_dots(path: &[u16]) -> bool {
    let is_bar = |&c: &u16| c == SLASH || c == BACKSLASH;
    let last = path.rsplit(is_bar).next();
    matches!(last, Some([DOT] | [DOT, DOT]))
}

/// Escribe `%XX` en lugar de lo que no puede ir en una dirección. Lo que no es ASCII va
/// en UTF-8, que es la página de códigos de mi-os.
pub fn from_path(path: &[u16]) -> String {
    const BLANK: u16 = b' ' as u16;
    let start = path.iter().position(|&c| c > BLANK).unwrap_or(path.len());
    let end = path
        .iter()
        .rposition(|&c| c > BLANK)
        .map_or(start, |at| at + 1);
    let ignored = |c: &u16| matches!(u8::try_from(*c), Ok(b'\t' | b'\r' | b'\n'));
    let mut path: Vec<u16> = path[start..end].to_vec();
    path.retain(|c| !ignored(c));
    if ends_in_dots(&path) {
        path.push(SLASH);
    }
    let bars = path.iter().take_while(|&&c| c == SLASH || c == BACKSLASH);
    let bars = bars.count();
    let mut url = String::from(match bars {
        0 if matches!(path[..], [letter, COLON, ..] if is_letter(letter)) => "file:///",
        0 => "file:",
        // Dos barras son las de un equipo de la red.
        _ if bars % 2 == 0 => "file://",
        _ => "file:///",
    });
    let rest = &path[bars..];
    if bars > 0 && bars % 2 == 0 && !rest.iter().any(|&c| c == SLASH || c == BACKSLASH) {
        path.push(SLASH);
    }
    for byte in String::from_utf16_lossy(&path[bars..]).bytes() {
        match byte {
            b'\\' => url.push('/'),
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' => url.push(byte as char),
            _ if b"/:;+=@!$'(),~-_.*".contains(&byte) => url.push(byte as char),
            _ => {
                let digit = |value: u8| b"0123456789ABCDEF"[value as usize] as char;
                url.extend(['%', digit(byte >> 4), digit(byte & 15)]);
            }
        }
    }
    url
}

/// `size` entra con lo que cabe y sale con lo escrito, sin contar el nulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCreateFromPathW(
    path: *const u16,
    target: *mut u16,
    size: *mut u32,
    _reserved: u32,
) -> i32 {
    if path.is_null() || target.is_null() || size.is_null() || unsafe { *size } == 0 {
        return E_INVALIDARG;
    }
    let path = unsafe { units(path) };
    // Si ya es una dirección, se queda como está.
    let (url, result) = match has_scheme(path) {
        true => (path.to_vec(), S_FALSE),
        false => (wide(&from_path(path)), S_OK),
    };
    unsafe {
        if url.len() >= *size as usize {
            *size = url.len() as u32 + 1;
            return E_POINTER;
        }
        *size = url.len() as u32;
        put(target, &url);
    }
    result
}

/// Deshace los `%XX`.
pub fn decode(text: &[u16]) -> Option<Vec<u16>> {
    let text = String::from_utf16_lossy(text).into_bytes();
    let mut bytes = Vec::new();
    let mut rest = &text[..];
    while let [first, after @ ..] = rest {
        let digit = |at: usize| (*after.get(at)? as char).to_digit(16);
        match (first, digit(0), digit(1)) {
            (b'%', Some(0), Some(0)) => return None,
            (b'%', Some(high), Some(low)) => {
                bytes.push((high << 4 | low) as u8);
                rest = &after[2..];
            }
            _ => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    Some(wide(&String::from_utf8_lossy(&bytes)))
}

/// Lo que va detrás de `#` solo es una parte del documento si es una página: también
/// puede estar en el nombre de un archivo.
fn fragment(url: &[u16]) -> Option<usize> {
    let at = url.iter().position(|&c| c == b'#' as u16)?;
    let is_page = [".htm", ".html"].iter().any(|extension| {
        at.checked_sub(extension.len())
            .is_some_and(|start| starts_with(&url[start..at], extension))
    });
    is_page.then_some(at)
}

/// Ruta que indica una dirección `file:`.
pub fn to_path(url: &[u16]) -> Option<Vec<u16>> {
    if !starts_with(url, "file:") {
        return None;
    }
    let mut url = url[5..].to_vec();
    if let Some(end) = url.iter().position(|&c| c == b'?' as u16) {
        url.truncate(end);
    }
    if let Some(end) = fragment(&url) {
        url.truncate(end);
    }
    if ends_in_dots(&url) {
        url.push(SLASH);
    }
    for c in &mut url {
        if *c == SLASH {
            *c = BACKSLASH;
        }
    }
    let count_bars = |text: &[u16]| text.iter().take_while(|&&c| c == BACKSLASH).count();
    let mut bars = count_bars(&url);
    url.drain(..bars);
    // Un número par de barras va delante de un equipo, y «localhost» es este.
    const LOCAL: &str = "localhost";
    if matches!(bars, 2 | 4..) && starts_with(&url, LOCAL) {
        let after = &url[LOCAL.len()..];
        if after.is_empty() || after[0] == BACKSLASH {
            bars = 1;
            url.drain(..LOCAL.len() + count_bars(after));
        }
    }
    let is_drive = match url[..] {
        [letter, c, ..] => is_letter(letter) && (c == COLON || c == b'|' as u16),
        _ => false,
    };
    if is_drive {
        url[1] = COLON;
    } else if !url.is_empty() {
        let bars = match bars {
            0 => 0,
            1 | 3 => 1,
            _ => 2,
        };
        url.splice(0..0, core::iter::repeat_n(BACKSLASH, bars));
    }
    decode(&url)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCreateFromUrlAlloc(
    url: *const u16,
    target: *mut *mut u16,
    _reserved: u32,
) -> i32 {
    if url.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let Some(path) = to_path(units(url)) else {
            return E_INVALIDARG;
        };
        *target = allocated(&path);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}
