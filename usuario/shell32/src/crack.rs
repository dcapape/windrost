//! `InternetCrackUrl`, from `wininet.dll`: separates the parts of an address.

use crate::text::{put, units};
use alloc::string::String;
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

/// A requested text: where to copy it or, without a buffer, where it is inside the address. If the
/// length is also zero, it is of no interest. The gap after it holds another piece of data.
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
    /// With its number.
    scheme: Field<i32>,
    /// With the port.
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

/// What goes after the colon.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// `//servidor/ruta`
    Server,
    /// `//ruta`
    File,
    /// `usuario@servidor`, without slashes.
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

/// The parts, which are slices of the address. The ones that may be missing are optional.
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
        // Version 6 addresses have colons between brackets.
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

    /// With `decoded`, undoes the `%XX`; only if it is copied.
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
        // SAFETY: it fits with its null.
        unsafe { put(self.text, part) };
        Ok(())
    }
}

/// With length zero, the address goes up to its null.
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
        // SAFETY: it only changes the thread's error.
        unsafe { SetLastError(INVALID_PARAMETER) };
        return 0;
    }
    // SAFETY: the caller guarantees it.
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
        // What is pointed to cannot be changed.
        if decoded && changing.into_iter().any(Field::asks_place) {
            return Err(INVALID_PARAMETER);
        }
        let parts = split(url)?;
        (target.scheme.other, target.host.other) = (parts.kind, parts.port);
        // SAFETY: same as above.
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
        // SAFETY: it only changes the thread's error.
        unsafe { SetLastError(error) };
    }
    result.is_ok() as i32
}

/// An HTTP address with its parts, to request it.
pub struct Place {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub user: Option<(String, String)>,
    /// With whatever goes after the `?`, and without what goes after the `#`.
    pub path: String,
}

impl Place {
    pub fn parse(url: &[u16]) -> Result<Self, u32> {
        const HTTP: i32 = 3;
        const HTTPS: i32 = 4;
        let parts = split(url)?;
        if !matches!(parts.kind, HTTP | HTTPS) {
            return Err(UNRECOGNIZED_SCHEME);
        }
        let text = |part: &[u16]| String::from_utf16_lossy(part);
        let extra = parts.extra.unwrap_or_default();
        let end = extra.iter().position(|&unit| unit == b'#' as u16);
        let mut path = text(parts.path) + &text(&extra[..end.unwrap_or(extra.len())]);
        if !path.starts_with('/') {
            path.insert(0, '/');
        }
        Ok(Self {
            secure: parts.kind == HTTPS,
            host: text(parts.host.ok_or(INVALID_URL)?),
            port: parts.port,
            user: parts
                .user
                .map(|user| (text(user), text(parts.password.unwrap_or_default()))),
            path: path.replace(' ', "%20"),
        })
    }
}

impl<T> Field<T> {
    /// With length zero, the text goes up to its null.
    unsafe fn given(&self) -> Option<&[u16]> {
        // SAFETY: the caller guarantees it.
        unsafe {
            match self.length {
                _ if self.text.is_null() => None,
                0 => Some(units(self.text)),
                length => Some(slice::from_raw_parts(self.text, length as usize)),
            }
        }
    }
}

impl Components {
    /// `winhttp.dll` numbers the schemes in another way.
    pub fn kind_mut(&mut self) -> &mut i32 {
        &mut self.scheme.other
    }

    /// The whole address. Nothing if it lacks the scheme.
    pub unsafe fn join(&self) -> Option<Vec<u16>> {
        // SAFETY: the caller guarantees it.
        unsafe {
            let known = SCHEMES.iter().find(|known| known.kind == self.scheme.other);
            let mut url = match self.scheme.given() {
                Some(text) => text.to_vec(),
                None => crate::text::wide(known?.name),
            };
            url.push(b':' as u16);
            if let Some(host) = self.host.given() {
                url.extend([b'/' as u16; 2]);
                if let Some(user) = self.user.given() {
                    url.extend(user);
                    if let Some(password) = self.password.given() {
                        url.push(b':' as u16);
                        url.extend(password);
                    }
                    url.push(b'@' as u16);
                }
                url.extend(host);
                let port = self.host.other;
                if port != 0 && known.is_none_or(|known| known.port != port) {
                    url.extend(crate::text::wide(&alloc::format!(":{port}")));
                }
            }
            url.extend(self.path.given().unwrap_or_default());
            url.extend(self.extra.given().unwrap_or_default());
            Some(url)
        }
    }
}

/// The same structure, with one-byte texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCrackUrlA(
    url: *const u8,
    length: u32,
    flags: u32,
    target: *mut Components,
) -> i32 {
    if url.is_null() || target.is_null() {
        // SAFETY: it only changes the thread's error.
        unsafe { SetLastError(INVALID_PARAMETER) };
        return 0;
    }
    /// What is requested of a part, and where it is in the address.
    unsafe fn give<T>(
        field: &mut Field<T>,
        part: Option<&[u16]>,
        start: *const u8,
        url: &[u16],
        decoded: bool,
    ) -> Result<(), u32> {
        let part = part.unwrap_or_default();
        let text = String::from_utf16_lossy(part);
        unsafe {
            if field.text.is_null() {
                if field.length != 0 {
                    let before = match part.is_empty() {
                        true => 0,
                        false => part.as_ptr().offset_from(url.as_ptr()) as usize,
                    };
                    let before = String::from_utf16_lossy(&url[..before]).len();
                    field.text = match part.is_empty() {
                        true => core::ptr::null_mut(),
                        false => start.add(before).cast_mut().cast(),
                    };
                    field.length = text.len() as u32;
                }
                return Ok(());
            }
            let text = match decoded.then(|| crate::urls::decode(part)).flatten() {
                Some(plain) => String::from_utf16_lossy(&plain),
                None => text,
            };
            if text.len() >= field.length as usize {
                return Err(INSUFFICIENT_BUFFER);
            }
            let place: *mut u8 = field.text.cast();
            place.copy_from_nonoverlapping(text.as_ptr(), text.len());
            *place.add(text.len()) = 0;
            field.length = text.len() as u32;
        }
        Ok(())
    }
    const DECODE: u32 = 0x1000_0000;
    const ESCAPE: u32 = 0x8000_0000;
    let decoded = flags & (DECODE | ESCAPE) != 0;
    // SAFETY: the caller guarantees it.
    let result = unsafe {
        let bytes = match length {
            0 => core::ffi::CStr::from_ptr(url.cast()).to_bytes(),
            _ => {
                let all = slice::from_raw_parts(url, length as usize);
                all.split(|&byte| byte == 0).next().unwrap_or_default()
            }
        };
        let text = crate::text::wide(&String::from_utf8_lossy(bytes));
        let target = &mut *target;
        split(&text).and_then(|parts| {
            (target.scheme.other, target.host.other) = (parts.kind, parts.port);
            give(&mut target.scheme, Some(parts.scheme), url, &text, false)?;
            give(&mut target.host, parts.host, url, &text, false)?;
            give(&mut target.user, parts.user, url, &text, decoded)?;
            give(&mut target.password, parts.password, url, &text, decoded)?;
            give(&mut target.path, Some(parts.path), url, &text, decoded)?;
            give(&mut target.extra, parts.extra, url, &text, decoded)
        })
    };
    if let Err(error) = result {
        // SAFETY: it only changes the thread's error.
        unsafe { SetLastError(error) };
    }
    result.is_ok() as i32
}
