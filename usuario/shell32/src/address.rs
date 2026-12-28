//! Internet addresses: fixing them, joining them and getting their parts. Used by `shlwapi` and
//! `wininet`.

use crate::text::*;
use crate::urls::{decode, has_scheme};
use crate::{E_FAIL, E_INVALIDARG, S_FALSE, S_OK};
use alloc::string::String;
use alloc::vec::Vec;

const E_POINTER: i32 = 0x8000_4003_u32 as i32;

/// `size` goes in with what fits and comes out with what was written, not counting the null, or
/// with what would be needed, counting it.
pub unsafe fn give(text: &[u16], target: *mut u16, size: *mut u32) -> i32 {
    unsafe {
        if text.len() >= *size as usize {
            *size = text.len() as u32 + 1;
            return E_POINTER;
        }
        *size = text.len() as u32;
        put(target, text);
    }
    S_OK
}

/// Opciones (`URL_*`).
pub mod option {
    pub const NO_META: u32 = 0x0800_0000;
    pub const ESCAPE_SPACES: u32 = 0x0400_0000;
    pub const UNESCAPE: u32 = 0x1000_0000;
    pub const ESCAPE_UNSAFE: u32 = 0x2000_0000;
}

struct Url {
    scheme: Option<String>,
    authority: Option<String>,
    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

/// Those that have a server and folders: in them `\` counts as `/`.
fn is_known(scheme: &str) -> bool {
    ["http", "https", "ftp", "file", "gopher", "res", "ws", "wss"].contains(&scheme)
}

impl Url {
    fn new(text: &[u16]) -> Self {
        let text = String::from_utf16_lossy(text);
        // Spaces at the sides are removed, and line breaks and tabs in the middle.
        let text = text.trim_matches(|c: char| c <= ' ');
        let mut text: String = text.chars().filter(|c| !"\t\r\n".contains(*c)).collect();
        let scheme = has_scheme(&wide(&text)).then(|| {
            let at = text.find(':').unwrap_or(0);
            let scheme = text[..at].to_ascii_lowercase();
            text.drain(..=at);
            scheme
        });
        let mut cut = |mark: char| {
            text.find(mark).map(|at| {
                let rest = text[at + 1..].into();
                text.truncate(at);
                rest
            })
        };
        let fragment = cut('#');
        let query = cut('?');
        if scheme.as_deref().is_none_or(is_known) {
            text = text.replace('\\', "/");
        }
        let mut authority = None;
        if let Some(rest) = text.strip_prefix("//") {
            let end = rest.find('/').unwrap_or(rest.len());
            authority = Some(rest[..end].into());
            text = rest[end..].into();
        }
        Self {
            scheme,
            authority,
            path: text,
            query,
            fragment,
        }
    }

    /// Without folders: `mailto:alguien`.
    fn is_opaque(&self) -> bool {
        self.scheme.is_some() && self.authority.is_none() && !self.path.starts_with('/')
    }

    fn text(&self) -> String {
        let mut text = String::new();
        if let Some(scheme) = &self.scheme {
            text.push_str(scheme);
            text.push(':');
        }
        if let Some(authority) = &self.authority {
            text.push_str("//");
            text.push_str(authority);
        }
        text.push_str(&self.path);
        for (mark, part) in [('?', &self.query), ('#', &self.fragment)] {
            if let Some(part) = part {
                text.push(mark);
                text.push_str(part);
            }
        }
        text
    }

    /// The server in lowercase, and without `.` or `..`.
    fn arrange(&mut self, simplify: bool) {
        if let Some(authority) = &mut self.authority {
            let at = authority.rfind('@').map_or(0, |at| at + 1);
            let host = authority[at..].to_ascii_lowercase();
            authority.replace_range(at.., &host);
            if self.path.is_empty() && self.scheme.as_deref().is_some_and(is_known) {
                self.path.push('/');
            }
        }
        if simplify && !self.is_opaque() {
            self.path = without_dots(&self.path);
        }
    }

    /// Completes the given one with this one.
    fn join(&self, relative: Url) -> Url {
        if relative.scheme.is_some() && (relative.scheme != self.scheme || !relative.is_opaque()) {
            return relative;
        }
        let mut joined = Url {
            scheme: self.scheme.clone(),
            ..relative
        };
        if joined.authority.is_some() {
            return joined;
        }
        joined.authority = self.authority.clone();
        if joined.path.is_empty() {
            joined.path = self.path.clone();
            joined.query = joined.query.or_else(|| self.query.clone());
        } else if !joined.path.starts_with('/') {
            let folder = self.path.rfind('/').map_or(0, |at| at + 1);
            let start = match self.authority.is_some() && self.path.is_empty() {
                true => "/",
                false => &self.path[..folder],
            };
            joined.path = alloc::format!("{start}{}", joined.path);
        }
        joined
    }
}

/// As RFC 3986 says: `..` removes the previous folder, and does not go above the beginning.
fn without_dots(path: &str) -> String {
    let is_whole = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    let body = path.strip_prefix('/').unwrap_or(path);
    let mut ends_in_folder = false;
    for part in body.split('/') {
        ends_in_folder = matches!(part, "." | "..");
        match part {
            "." => {}
            ".." if parts.last().is_some_and(|&last| last != "..") => {
                parts.pop();
            }
            ".." if is_whole => {}
            _ => parts.push(part),
        }
    }
    let mut result: String = if is_whole { "/".into() } else { String::new() };
    result.push_str(&parts.join("/"));
    if ends_in_folder && !parts.is_empty() {
        result.push('/');
    }
    result
}

/// Writes `%XX` in place of spaces or of everything that cannot go.
fn escape(text: &str, only_spaces: bool) -> String {
    let mut result = String::new();
    let mut units = [0; 4];
    for c in text.chars() {
        let is_unsafe = match only_spaces {
            true => c == ' ',
            false => c <= ' ' || c >= '\u{7F}' || "\"<>\\^`{|}".contains(c),
        };
        if !is_unsafe {
            result.push(c);
            continue;
        }
        for byte in c.encode_utf8(&mut units).bytes() {
            result.push_str(&alloc::format!("%{byte:02X}"));
        }
    }
    result
}

fn finish(mut url: Url, flags: u32) -> Vec<u16> {
    url.arrange(flags & option::NO_META == 0);
    if flags & option::UNESCAPE != 0
        && let Some(plain) = decode(&wide(&url.path))
    {
        url.path = String::from_utf16_lossy(&plain);
    }
    let text = url.text();
    wide(&match flags {
        flags if flags & option::ESCAPE_UNSAFE != 0 => escape(&text, false),
        flags if flags & option::ESCAPE_SPACES != 0 => escape(&text, true),
        _ => text,
    })
}

pub fn canonicalize(url: &[u16], flags: u32) -> Vec<u16> {
    finish(Url::new(url), flags)
}

pub fn combine(base: &[u16], relative: &[u16], flags: u32) -> Vec<u16> {
    finish(Url::new(base).join(Url::new(relative)), flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCanonicalizeW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    if url.is_null() || target.is_null() || size.is_null() || unsafe { *size } == 0 {
        return E_INVALIDARG;
    }
    unsafe { give(&canonicalize(units(url), flags), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCombineW(
    base: *const u16,
    relative: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    if base.is_null() || relative.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let whole = combine(units(base), units(relative), flags);
        if target.is_null() {
            *size = whole.len() as u32 + 1;
            return E_POINTER;
        }
        give(&whole, target, size)
    }
}

/// With the option of doing it in place, it changes the same text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlUnescapeW(
    url: *mut u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    const IN_PLACE: u32 = 0x10_0000;
    const NOT_EXTRA: u32 = 0x0200_0000;
    if url.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let text = units(url);
        let is_extra = |&c: &u16| c == b'?' as u16 || c == b'#' as u16;
        let end = match flags & NOT_EXTRA {
            0 => text.len(),
            _ => text.iter().position(is_extra).unwrap_or(text.len()),
        };
        let mut plain = decode(&text[..end]).unwrap_or_else(|| text[..end].to_vec());
        plain.extend(&text[end..]);
        if flags & IN_PLACE != 0 {
            put(url, &plain);
            return S_OK;
        }
        if target.is_null() || size.is_null() {
            return E_INVALIDARG;
        }
        give(&plain, target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlIsW(url: *const u16, what: i32) -> i32 {
    const URL: i32 = 0;
    const OPAQUE: i32 = 1;
    const NO_HISTORY: i32 = 2;
    const FILE: i32 = 3;
    const APPLIABLE: i32 = 4;
    const DIRECTORY: i32 = 5;
    const HAS_QUERY: i32 = 6;
    let text = unsafe { units(url) };
    let parts = Url::new(text);
    let scheme = parts.scheme.as_deref().unwrap_or("");
    (match what {
        URL => parts.scheme.is_some(),
        OPAQUE => parts.is_opaque(),
        NO_HISTORY => ["javascript", "vbscript", "about"].contains(&scheme),
        FILE => scheme == "file",
        APPLIABLE => parts.scheme.is_none() && is_letter(text.first().copied().unwrap_or(0)),
        DIRECTORY => parts.path.ends_with('/'),
        HAS_QUERY => parts.query.is_some(),
        _ => false,
    }) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlIsOpaqueW(url: *const u16) -> i32 {
    unsafe { UrlIsW(url, 1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlIsNoHistoryW(url: *const u16) -> i32 {
    unsafe { UrlIsW(url, 2) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlGetPartW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    part: u32,
    flags: u32,
) -> i32 {
    const KEEP_SCHEME: u32 = 1;
    if url.is_null() || target.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    let url = Url::new(unsafe { units(url) });
    let scheme = url.scheme.clone().unwrap_or_default();
    let authority = url.authority.as_deref().unwrap_or("");
    let (who, place) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    let after = place.rfind(']').unwrap_or(0);
    let (host, port) = match place[after..].find(':') {
        Some(at) => (&place[..after + at], Some(&place[after + at + 1..])),
        None => (place, None),
    };
    let found = match part {
        1 => url.scheme.as_deref(),
        2 => Some(host).filter(|host| !host.is_empty()),
        3 => who.map(|who| who.split(':').next().unwrap_or("")),
        4 => who
            .and_then(|who| who.split_once(':'))
            .map(|(_, word)| word),
        5 => port,
        6 => url.query.as_deref(),
        _ => return E_INVALIDARG,
    };
    let Some(found) = found else {
        // Without a server, or with another missing part.
        unsafe {
            (*target, *size) = (0, 0);
        }
        return if part == 2 { E_INVALIDARG } else { S_FALSE };
    };
    let text = match flags & KEEP_SCHEME != 0 && part != 1 {
        true => alloc::format!("{scheme}:{found}"),
        false => found.into(),
    };
    unsafe { give(&wide(&text), target, size) }
}

/// From the `#`, if there is one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlGetLocationW(url: *const u16) -> *const u16 {
    let text = unsafe { units(url) };
    let at = text.iter().position(|&c| c == b'#' as u16);
    match at.filter(|_| has_scheme(text)) {
        Some(at) => url.wrapping_add(at),
        None => core::ptr::null(),
    }
}

/// Compares two already fixed ones, not counting the final slash if so requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCompareW(a: *const u16, b: *const u16, ignore: i32) -> i32 {
    let arranged = |url: *const u16| {
        let mut url = canonicalize(unsafe { units(url) }, option::ESCAPE_UNSAFE);
        if ignore != 0 && url.last() == Some(&SLASH) {
            url.pop();
        }
        url
    };
    let (a, b) = (arranged(a), arranged(b));
    a.cmp(&b) as i32
}

/// Adds the scheme it lacks: the one its beginning suggests, that of a file or `http`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlApplySchemeW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    const DEFAULT: u32 = 1;
    const GUESS_SCHEME: u32 = 2;
    const GUESS_FILE: u32 = 4;
    const FORCE: u32 = 8;
    if url.is_null() || target.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    let text = unsafe { units(url) };
    let known = [
        ("www.", "http://"),
        ("ftp.", "ftp://"),
        ("gopher.", "gopher://"),
    ];
    let is_path = matches!(text, [letter, COLON, ..] if is_letter(*letter))
        || text.starts_with(&[BACKSLASH; 2]);
    let whole = if has_scheme(text) && flags & FORCE == 0 {
        return S_FALSE;
    } else if is_path && (flags & GUESS_FILE != 0 || flags == 0) {
        wide(&crate::urls::from_path(text))
    } else if let Some((_, scheme)) = known
        .iter()
        .find(|(start, _)| flags & GUESS_SCHEME != 0 && starts_with(text, start))
    {
        [&wide(scheme)[..], text].concat()
    } else if flags & DEFAULT != 0 {
        [&wide("http://")[..], text].concat()
    } else {
        return S_FALSE;
    };
    unsafe { give(&whole, target, size) }
}

/// A hash of a text, for tables. Each program only compares it with its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HashData(
    data: *const u8,
    size: u32,
    target: *mut u8,
    target_size: u32,
) -> i32 {
    if data.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let data = core::slice::from_raw_parts(data, size as usize);
        for at in 0..target_size as usize {
            // FNV-1a, with a different start for each byte of the result.
            let start = 0x811C_9DC5u32 ^ (at as u32).wrapping_mul(0x9E37_79B9);
            let mix = |hash: u32, &byte: &u8| (hash ^ byte as u32).wrapping_mul(0x0100_0193);
            let hash = data.iter().fold(start, mix);
            *target.add(at) = (hash ^ hash >> 16) as u8;
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlHashW(url: *const u16, target: *mut u8, size: u32) -> i32 {
    let url = String::from_utf16_lossy(unsafe { units(url) });
    match url.is_empty() {
        true => E_FAIL,
        false => unsafe { HashData(url.as_ptr(), url.len() as u32, target, size) },
    }
}
