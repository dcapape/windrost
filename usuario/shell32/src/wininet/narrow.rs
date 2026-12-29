//! The forms with single-byte texts.

use super::options::{self, escaping};
use super::proxy::Choice;
use super::requests::{self, Parts, give, query};
use super::{Result, error, finish, finish_handle};
use crate::text::wide;
use crate::words::from_narrow;
use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

unsafe fn text(text: *const u8) -> String {
    String::from_utf16_lossy(&unsafe { from_narrow(text) })
}

/// With length -1 it goes up to the null.
unsafe fn counted(text: *const u8, length: u32) -> String {
    match length {
        _ if text.is_null() => String::new(),
        u32::MAX => unsafe { self::text(text) },
        _ => {
            let bytes = unsafe { slice::from_raw_parts(text, length as usize) };
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetOpenA(
    agent: *const u8,
    access: u32,
    servers: *const u8,
    bypass: *const u8,
    flags: u32,
) -> u64 {
    let open = || unsafe {
        let proxy = Choice::new(access, text(servers), text(bypass), Choice::User)?;
        requests::open(text(agent), proxy, flags)
    };
    finish_handle(open())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetConnectA(
    session: u64,
    host: *const u8,
    port: u16,
    user: *const u8,
    password: *const u8,
    service: u32,
    _flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let user = (!user.is_null()).then(|| (text(user), text(password)));
        let host = text(host);
        finish_handle(requests::connect(
            session, host, port, user, service, context,
        ))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpOpenRequestA(
    server: u64,
    verb: *const u8,
    path: *const u8,
    _version: *const u8,
    referrer: *const u8,
    accepted: *const *const u8,
    flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let accepted = (0..).map_while(|at| {
            let kind = (!accepted.is_null()).then(|| *accepted.add(at))?;
            (!kind.is_null()).then(|| text(kind))
        });
        finish_handle(requests::request(
            server,
            text(verb),
            text(path),
            text(referrer),
            accepted.collect(),
            flags,
            context,
        ))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpAddRequestHeadersA(
    request: u64,
    headers: *const u8,
    length: u32,
    how: u32,
) -> i32 {
    let headers = unsafe { counted(headers, length) };
    finish(requests::add_headers(request, &headers, how))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpSendRequestA(
    request: u64,
    headers: *const u8,
    length: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    unsafe {
        let headers = counted(headers, length);
        let data = match data.is_null() {
            true => Vec::new(),
            false => slice::from_raw_parts(data, size as usize).to_vec(),
        };
        finish(requests::send(request, &headers, data))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpSendRequestExA(
    request: u64,
    parts: *const Parts,
    _out: *mut Parts,
    _flags: u32,
    _context: u64,
) -> i32 {
    unsafe {
        let headers = parts.as_ref().map_or(String::new(), |parts| {
            counted(parts.headers, parts.headers_length)
        });
        finish(requests::send_start(request, &headers, parts))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetOpenUrlA(
    session: u64,
    url: *const u8,
    headers: *const u8,
    length: u32,
    flags: u32,
    context: u64,
) -> u64 {
    unsafe {
        let (url, headers) = (from_narrow(url), counted(headers, length));
        finish_handle(requests::open_url(session, &url, &headers, flags, context))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpQueryInfoA(
    request: u64,
    what: u32,
    target: *mut u8,
    size: *mut u32,
    index: *mut u32,
) -> i32 {
    const CUSTOM: u32 = 65535;
    unsafe {
        let name = match what & 0xFFFF {
            CUSTOM => text(target),
            _ => String::new(),
        };
        let answer = query(request, what, &name, index);
        finish(answer.and_then(|answer| give(answer, target, size, false)))
    }
}

/// Counting the null if it does not fit, and not counting it if it does.
unsafe fn give_text(text: &[u16], target: *mut u8, size: *mut u32) -> i32 {
    let text = String::from_utf16_lossy(text);
    unsafe {
        if target.is_null() || *size as usize <= text.len() {
            *size = text.len() as u32 + 1;
            return finish(Err(error::INSUFFICIENT_BUFFER));
        }
        target.copy_from(text.as_ptr(), text.len());
        *target.add(text.len()) = 0;
        *size = text.len() as u32;
    }
    finish(Ok(()))
}

unsafe fn give_cookies(found: Result<String>, target: *mut u8, size: *mut u32) -> i32 {
    unsafe {
        match found {
            Err(error) => finish(Err(error)),
            Ok(found) if target.is_null() => {
                *size = found.len() as u32 + 1;
                finish(Ok(()))
            }
            Ok(found) => give_text(&wide(&found), target, size),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetCookieA(
    url: *const u8,
    _name: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    unsafe { give_cookies(options::cookies_for(&from_narrow(url), false), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetCookieExA(
    url: *const u8,
    name: *const u8,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
    _reserved: u64,
) -> i32 {
    unsafe { InternetGetCookieA(url, name, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetCookieA(
    url: *const u8,
    name: *const u8,
    data: *const u8,
) -> i32 {
    unsafe {
        let url = from_narrow(url);
        finish(options::set_cookie(&url, &text(name), &text(data)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetCookieExA(
    url: *const u8,
    name: *const u8,
    data: *const u8,
    _flags: u32,
    _reserved: u64,
) -> u32 {
    unsafe { InternetSetCookieA(url, name, data) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCheckConnectionA(
    url: *const u8,
    _flags: u32,
    _reserved: u32,
) -> i32 {
    finish(options::check(&unsafe { from_narrow(url) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedStateExA(
    flags: *mut u32,
    name: *mut u8,
    size: u32,
    reserved: u32,
) -> i32 {
    const NAME: &core::ffi::CStr = c"LAN";
    unsafe {
        let connected = options::InternetGetConnectedState(flags, reserved);
        if !name.is_null() && size as usize > NAME.count_bytes() {
            name.copy_from(NAME.as_ptr().cast(), NAME.count_bytes() + 1);
        }
        connected
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCanonicalizeUrlA(
    url: *const u8,
    target: *mut u8,
    size: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        if url.is_null() || size.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        let whole = crate::address::canonicalize(&from_narrow(url), escaping(flags));
        give_text(&whole, target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCombineUrlA(
    base: *const u8,
    relative: *const u8,
    target: *mut u8,
    size: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        if base.is_null() || relative.is_null() || size.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        let (base, relative) = (from_narrow(base), from_narrow(relative));
        let whole = crate::address::combine(&base, &relative, escaping(flags));
        give_text(&whole, target, size)
    }
}
