//! `UrlEscapeW`: escribe `%XX` en lugar de lo que no puede ir en una dirección.

use crate::text::*;
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;

const E_POINTER: i32 = 0x8000_4003_u32 as i32;

/// También los `%` que ya haya.
const PERCENT: u32 = 0x1000;
/// Es solo un trozo: `/`, `?` y `#` no separan nada.
const SEGMENT: u32 = 0x2000;
/// Lo que no es ASCII, byte a byte de su UTF-8.
const UTF8: u32 = 0x4_0000;
/// Solo se queda lo que no significa nada en ninguna dirección.
const COMPONENT: u32 = 0x8_0000;
const ONLY_SPACES: u32 = 0x400_0000;

const PLAIN: &[u8] = b"-._~";
/// Esto además vale en cualquier trozo.
const IN_SEGMENT: &[u8] = b"!$'()*+,:;=@";

fn escape(byte: u8, result: &mut Vec<u16>) {
    let digit = |value: u8| b"0123456789ABCDEF"[value as usize] as u16;
    result.extend([b'%' as u16, digit(byte >> 4), digit(byte & 15)]);
}

/// Escribe un trozo. `also` son los separadores que se dejan.
fn write(text: &[u16], flags: u32, also: &[u8], result: &mut Vec<u16>) {
    for c in char::decode_utf16(text.iter().copied()) {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        let is_kept = |byte: u8| {
            byte.is_ascii_alphanumeric()
                || PLAIN.contains(&byte)
                || flags & COMPONENT == 0
                    && (IN_SEGMENT.contains(&byte)
                        || also.contains(&byte)
                        || byte == b'%' && flags & PERCENT == 0)
        };
        match c as u32 {
            0..0x80 if is_kept(c as u8) => result.push(c as u16),
            0..0x80 => escape(c as u8, result),
            _ if flags & UTF8 != 0 => {
                let bytes = c.encode_utf8(&mut [0; 4]).len();
                let mut buffer = [0; 4];
                c.encode_utf8(&mut buffer);
                buffer[..bytes].iter().for_each(|&b| escape(b, result));
            }
            code @ 0x80..0x100 => escape(code as u8, result),
            _ => result.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
}

/// Lo que mide el esquema, sin los dos puntos. Una sola letra es una unidad.
fn scheme_length(text: &[u16]) -> usize {
    let is_scheme = |c: &&u16| {
        u8::try_from(**c).is_ok_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))
    };
    let length = text.iter().take_while(is_scheme).count();
    if length > 1 && text.get(length) == Some(&COLON) {
        length
    } else {
        0
    }
}

fn escaped(text: &[u16], flags: u32) -> Vec<u16> {
    let mut result = Vec::with_capacity(text.len() * 2);
    if flags & ONLY_SPACES != 0 {
        for &c in text {
            match c {
                0x20 => escape(0x20, &mut result),
                c => result.push(c),
            }
        }
        return result;
    }
    if flags & (SEGMENT | COMPONENT) != 0 {
        write(text, flags, b"", &mut result);
        return result;
    }
    let length = scheme_length(text);
    let is = |name: &str| same(&text[..length], &wide(name));
    let is_file = is("file");
    let has_server = is("http") || is("https") || is("ftp");
    let mut rest = text;
    if length > 0 {
        let lower = |&c: &u16| (c as u8).to_ascii_lowercase() as u16;
        result.extend(text[..=length].iter().map(lower));
        rest = &text[length + 1..];
    }
    let is_bar = |c: u16| c == SLASH || c == BACKSLASH && (has_server || is_file);
    if has_server && rest.len() > 1 && is_bar(rest[0]) && is_bar(rest[1]) {
        // El nombre del servidor se queda como esté.
        let ends = |&c: &u16| is_bar(c) || c == b'?' as u16 || c == b'#' as u16;
        let end = rest[2..].iter().position(ends);
        let end = end.map_or(rest.len(), |end| end + 2);
        result.extend([SLASH, SLASH]);
        result.extend_from_slice(&rest[2..end]);
        rest = &rest[end..];
        if rest.first().is_some_and(|&c| !is_bar(c)) {
            result.push(SLASH);
        }
    }
    // Sin barra al principio, lo de detrás de un esquema no es una ruta.
    let is_opaque = length > 0 && !is_file && !has_server && !starts_with(rest, "//");
    // Lo de detrás de `?` y de `#` ya es cosa del servidor. En un archivo, `#` es parte del
    // nombre, y en una dirección de correo lo son los dos.
    let ends = |&c: &u16| match () {
        () if is("mailto") => false,
        () if is_file => c == b'?' as u16,
        () => c == b'?' as u16 || c == b'#' as u16,
    };
    let end = rest.iter().position(ends).unwrap_or(rest.len());
    let path: Vec<u16> = rest[..end]
        .iter()
        .map(|&c| if is_bar(c) { SLASH } else { c })
        .collect();
    let separators: &[u8] = if is_opaque { b"" } else { b"/" };
    write(&path, flags, separators, &mut result);
    result.extend_from_slice(&rest[end..]);
    result
}

/// El tamaño que hace falta, si no cabe, cuenta el nulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlEscapeW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    if url.is_null() || target.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if *size == 0 {
            return E_INVALIDARG;
        }
        let result = escaped(units(url), flags);
        if result.len() >= *size as usize {
            *size = result.len() as u32 + 1;
            return E_POINTER;
        }
        put(target, &result);
        *size = result.len() as u32;
    }
    S_OK
}
