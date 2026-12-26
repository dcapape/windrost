//! `InternetCrackUrlW`, de `wininet.dll`: separa las partes de una dirección.

use crate::text::{put, units};
use alloc::vec::Vec;
use core::slice;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const INVALID_URL: u32 = 12005;
const UNRECOGNIZED_SCHEME: u32 = 12006;

/// Un texto que se pide: dónde copiarlo o, sin sitio, dónde está dentro de la dirección.
/// Si la longitud también es cero, no interesa. En el hueco de detrás va otro dato.
#[repr(C)]
struct Field<T> {
    text: *mut u16,
    length: u32,
    other: T,
}

/// `URL_COMPONENTSW`.
#[repr(C)]
pub struct Components {
    size: u32,
    /// Con su número.
    scheme: Field<i32>,
    /// Con el puerto.
    host: Field<u16>,
    user: Field<()>,
    password: Field<()>,
    path: Field<()>,
    extra: Field<()>,
}

const _: () = assert!(size_of::<Components>() == 104);

struct Scheme {
    name: &'static str,
    kind: i32,
    port: u16,
    shape: Shape,
}

/// Lo que va detrás de los dos puntos.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// `//servidor/ruta`
    Server,
    /// `//ruta`
    File,
    /// `usuario@servidor`, sin barras.
    Address,
    /// Cualquier cosa.
    Text,
}

const fn scheme(name: &'static str, kind: i32, port: u16, shape: Shape) -> Scheme {
    Scheme {
        name,
        kind,
        port,
        shape,
    }
}

const SCHEMES: [Scheme; 11] = [
    scheme("ftp", 1, 21, Shape::Server),
    scheme("gopher", 2, 0, Shape::Server),
    scheme("http", 3, 80, Shape::Server),
    scheme("https", 4, 443, Shape::Server),
    scheme("file", 5, 0, Shape::File),
    scheme("news", 6, 0, Shape::Text),
    scheme("mailto", 7, 0, Shape::Address),
    scheme("socks", 8, 0, Shape::Server),
    scheme("javascript", 9, 0, Shape::Address),
    scheme("vbscript", 10, 0, Shape::Address),
    scheme("res", 11, 0, Shape::Server),
];
const UNKNOWN: i32 = -1;

/// Las partes, que son trozos de la dirección. Las que pueden faltar son opcionales.
struct Parts<'a> {
    scheme: &'a [u16],
    kind: i32,
    host: Option<&'a [u16]>,
    port: u16,
    user: Option<&'a [u16]>,
    password: Option<&'a [u16]>,
    path: &'a [u16],
    extra: Option<&'a [u16]>,
}

fn find(text: &[u16], wanted: &[u8]) -> Option<usize> {
    text.iter()
        .position(|&unit| u8::try_from(unit).is_ok_and(|unit| wanted.contains(&unit)))
}

fn split(url: &[u16]) -> Result<Parts<'_>, u32> {
    let colon = find(url, b":").filter(|&at| at > 0);
    let (scheme, rest) = url.split_at(colon.ok_or(UNRECOGNIZED_SCHEME)?);
    let rest = &rest[1..];
    let same = |known: &&Scheme| crate::text::same(scheme, &crate::text::wide(known.name));
    let known = SCHEMES.iter().find(same);
    let after_bars = rest.strip_prefix(&[b'/' as u16; 2]);
    let (shape, rest) = match (known.map(|known| known.shape), after_bars) {
        (Some(shape @ (Shape::Server | Shape::File)), Some(rest)) => (shape, rest),
        (Some(Shape::Server | Shape::File), None) => return Err(UNRECOGNIZED_SCHEME),
        (Some(shape), _) => (shape, rest),
        (None, Some(rest)) => (Shape::Server, rest),
        (None, None) => (Shape::Text, rest),
    };
    let mut parts = Parts {
        scheme,
        kind: known.map_or(UNKNOWN, |known| known.kind),
        host: None,
        port: known.map_or(0, |known| known.port),
        user: None,
        password: None,
        path: rest,
        extra: None,
    };
    if matches!(shape, Shape::Server | Shape::Address) {
        let end = find(rest, b"/?#").unwrap_or(rest.len());
        let (mut place, path) = rest.split_at(end);
        parts.path = path;
        if let Some(at) = place.iter().rposition(|&unit| unit == b'@' as u16) {
            let (who, host) = (&place[..at], &place[at + 1..]);
            place = host;
            match find(who, b":") {
                Some(at) => (parts.user, parts.password) = (Some(&who[..at]), Some(&who[at + 1..])),
                None => parts.user = Some(who),
            }
        }
        // Las direcciones de la versión 6 llevan dos puntos entre corchetes.
        let closed = find(place, b"]").unwrap_or(0);
        if let Some(at) = find(&place[closed..], b":").map(|at| at + closed) {
            let digits = place[at + 1..].iter();
            let digit = |&unit: &u16| char::from_u32(unit as u32)?.to_digit(10);
            let port = digits.map(digit).try_fold(0u32, |port, digit| {
                let port = port * 10 + digit?;
                (port <= u16::MAX as u32).then_some(port)
            });
            match port.ok_or(INVALID_URL)? {
                0 => {}
                port => parts.port = port as u16,
            }
            place = &place[..at];
        }
        if place.is_empty() {
            return Err(INVALID_URL);
        }
        parts.host = Some(place);
    }
    if let Some(at) = find(parts.path, b"?#") {
        let (path, extra) = parts.path.split_at(at);
        (parts.path, parts.extra) = (path, Some(extra));
    }
    Ok(parts)
}

impl<T> Field<T> {
    fn asks_place(&self) -> bool {
        self.text.is_null() && self.length != 0
    }

    /// Con `decoded`, deshace los `%XX`; solo si se copia.
    unsafe fn set(&mut self, part: Option<&[u16]>, decoded: bool) -> Result<(), u32> {
        if self.text.is_null() {
            if self.length != 0 {
                let part = part.map(|part| (part.as_ptr().cast_mut(), part.len() as u32));
                (self.text, self.length) = part.unwrap_or((core::ptr::null_mut(), 0));
            }
            return Ok(());
        }
        let part = part.unwrap_or_default();
        let changed: Option<Vec<u16>> = decoded.then(|| crate::urls::decode(part)).flatten();
        let part = changed.as_deref().unwrap_or(part);
        if part.len() >= self.length as usize {
            return Err(INSUFFICIENT_BUFFER);
        }
        self.length = part.len() as u32;
        // SAFETY: cabe con su nulo.
        unsafe { put(self.text, part) };
        Ok(())
    }
}

/// Con longitud cero, la dirección llega hasta su nulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCrackUrlW(
    url: *const u16,
    length: u32,
    flags: u32,
    target: *mut Components,
) -> i32 {
    const DECODE: u32 = 0x1000_0000;
    const ESCAPE: u32 = 0x8000_0000;
    if url.is_null() || target.is_null() {
        // SAFETY: solo cambia el error del hilo.
        unsafe { SetLastError(INVALID_PARAMETER) };
        return 0;
    }
    // SAFETY: lo garantiza quien llama.
    let (url, target) = unsafe {
        let all = match length {
            0 => units(url),
            _ => {
                let all = slice::from_raw_parts(url, length as usize);
                all.split(|&unit| unit == 0).next().unwrap_or_default()
            }
        };
        (all, &mut *target)
    };
    let result = (|| {
        let decoded = flags & (DECODE | ESCAPE) != 0;
        let changing = [&target.user, &target.password, &target.path, &target.extra];
        // Lo que se señala no se puede cambiar.
        if decoded && changing.into_iter().any(Field::asks_place) {
            return Err(INVALID_PARAMETER);
        }
        let parts = split(url)?;
        (target.scheme.other, target.host.other) = (parts.kind, parts.port);
        // SAFETY: igual que arriba.
        unsafe {
            target.scheme.set(Some(parts.scheme), false)?;
            target.host.set(parts.host, false)?;
            target.user.set(parts.user, decoded)?;
            target.password.set(parts.password, decoded)?;
            target.path.set(Some(parts.path), decoded)?;
            target.extra.set(parts.extra, decoded)
        }
    })();
    if let Err(error) = result {
        // SAFETY: solo cambia el error del hilo.
        unsafe { SetLastError(error) };
    }
    result.is_ok() as i32
}
