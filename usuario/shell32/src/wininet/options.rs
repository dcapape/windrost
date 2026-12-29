//! The options of each thing, the cookies that the program requests and the state of the
//! connection.

use super::handles::{Kind, Thing};
use super::requests::{Answer, give, text};
use super::{Result, cookies, error, find, finish};
use crate::text::{put, units, wide};
use alloc::string::String;
use core::sync::atomic::Ordering::Relaxed;

/// `INTERNET_OPTION_*`.
mod option {
    pub const CALLBACK: u32 = 1;
    pub const CONNECT_TIMEOUT: u32 = 2;
    pub const CONNECT_RETRIES: u32 = 3;
    pub const SEND_TIMEOUT: u32 = 5;
    pub const RECEIVE_TIMEOUT: u32 = 6;
    pub const HANDLE_TYPE: u32 = 9;
    pub const PARENT: u32 = 21;
    pub const SECURITY_FLAGS: u32 = 31;
    pub const URL: u32 = 34;
    pub const PROXY: u32 = 38;
    pub const VERSION: u32 = 40;
    pub const USER_AGENT: u32 = 41;
    pub const CONTEXT: u32 = 45;
    pub const CONNECTED_STATE: u32 = 50;
    pub const PER_CONNECTION: u32 = 75;
    pub const HTTP_VERSION: u32 = 59;
}

/// `INTERNET_PER_CONN_OPTION_LIST`: each one, its number and its value.
unsafe fn per_connection(target: *mut u8) -> Result {
    const DIRECT: u32 = 1;
    const FLAGS: u32 = 1;
    const FLAGS_SHOWN: u32 = 10;
    const COUNT: usize = 16;
    const LIST: usize = 24;
    const EACH: usize = 16;
    unsafe {
        let count = target.add(COUNT).cast::<u32>().read_unaligned() as usize;
        let list = target.add(LIST).cast::<*mut u8>().read_unaligned();
        for at in 0..count {
            let one = list.add(at * EACH);
            let value = match one.cast::<u32>().read_unaligned() {
                FLAGS | FLAGS_SHOWN => DIRECT as u64,
                // Neither proxies nor addresses that say which ones to use.
                _ => 0,
            };
            one.add(8).cast::<u64>().write_unaligned(value);
        }
    }
    Ok(())
}

fn number(value: u32) -> Result<Answer> {
    Ok(Answer::Number(value as u64, false))
}

fn ask(thing: Option<&Thing>, what: u32) -> Result<Answer> {
    let own = || thing.ok_or(error::INCORRECT_HANDLE_TYPE);
    match what {
        option::CONNECT_TIMEOUT => number(own()?.timeouts[0].load(Relaxed)),
        option::SEND_TIMEOUT => number(own()?.timeouts[1].load(Relaxed)),
        option::RECEIVE_TIMEOUT => number(own()?.timeouts[2].load(Relaxed)),
        option::CONNECT_RETRIES => number(1),
        option::HANDLE_TYPE => {
            const SESSION: u32 = 1;
            const SERVER: u32 = 4;
            const REQUEST: u32 = 11;
            number(match own()?.kind {
                Kind::Session => SESSION,
                Kind::Server(_) => SERVER,
                Kind::Request(_) => REQUEST,
            })
        }
        option::CALLBACK => {
            let callback = own()?.callback();
            Ok(Answer::Number(
                callback.map_or(0, |f| f as usize as u64),
                true,
            ))
        }
        option::CONTEXT => Ok(Answer::Number(own()?.context.load(Relaxed), true)),
        option::SECURITY_FLAGS => {
            const SECURE: u32 = 1;
            const STRONG: u32 = 0x2000_0000;
            let thing = own()?;
            let secure = match thing.request() {
                Ok(request) => request.with(|exchange| Ok(exchange.secure))?,
                Err(_) => false,
            };
            let ignored = thing.ignored.load(Relaxed);
            number(ignored | if secure { SECURE | STRONG } else { 0 })
        }
        option::URL => {
            let url = own()?.request()?.with(|exchange| Ok(exchange.url()))?;
            Ok(Answer::Text(url))
        }
        option::USER_AGENT => Ok(Answer::Text(own()?.agent.clone())),
        option::CONNECTED_STATE => {
            const CONNECTED: u32 = 1;
            number(CONNECTED)
        }
        // 1.1.
        option::HTTP_VERSION | option::VERSION => Ok(Answer::Number(1 | 1 << 32, true)),
        // Who created it is each program's business: nobody stores it.
        option::PARENT => Err(error::INVALID_OPTION),
        _ => Err(error::INVALID_OPTION),
    }
}

pub unsafe fn query(handle: u64, what: u32, target: *mut u8, size: *mut u32, wide: bool) -> Result {
    /// `INTERNET_PROXY_INFO`: direct, with nothing else.
    const PROXY_INFO: u32 = 24;
    const DIRECT: u32 = 1;
    if size.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let thing = match handle {
        0 => None,
        handle => Some(find(handle)?),
    };
    unsafe {
        match what {
            option::PROXY => {
                let room = core::mem::replace(&mut *size, PROXY_INFO);
                if target.is_null() || room < PROXY_INFO {
                    return Err(error::INSUFFICIENT_BUFFER);
                }
                target.write_bytes(0, PROXY_INFO as usize);
                target.cast::<u32>().write_unaligned(DIRECT);
                Ok(())
            }
            option::PER_CONNECTION if !target.is_null() => per_connection(target),
            _ => give(ask(thing.as_deref(), what)?, target, size, wide),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetQueryOptionW(
    handle: u64,
    what: u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    finish(unsafe { query(handle, what, target, size, true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetQueryOptionA(
    handle: u64,
    what: u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    finish(unsafe { query(handle, what, target, size, false) })
}

/// Those that only tune how it works inside are simply accepted, as Windows does with the ones it
/// cannot honor.
unsafe fn set(handle: u64, what: u32, data: *const u8, size: u32) -> Result {
    let value = || match data.is_null() || size < 4 {
        true => Err(error::INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        false => Ok(unsafe { data.cast::<u32>().read_unaligned() }),
    };
    let thing = match handle {
        // Without saying whose, they are for everyone: they are not stored.
        0 => return Ok(()),
        handle => find(handle)?,
    };
    match what {
        option::CONNECT_TIMEOUT => thing.timeouts[0].store(value()?, Relaxed),
        option::SEND_TIMEOUT => thing.timeouts[1].store(value()?, Relaxed),
        option::RECEIVE_TIMEOUT => thing.timeouts[2].store(value()?, Relaxed),
        option::SECURITY_FLAGS => {
            // The certificate errors that are forgiven.
            const FORGIVABLE: u32 = 0x3380;
            thing.ignored.store(value()? & FORGIVABLE, Relaxed);
        }
        option::CONTEXT if size >= 8 => {
            // SAFETY: the caller guarantees it.
            let context = unsafe { data.cast::<u64>().read_unaligned() };
            thing.context.store(context, Relaxed);
        }
        option::HANDLE_TYPE | option::PARENT | option::URL => return Err(error::INVALID_OPTION),
        _ => {}
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetOptionW(
    handle: u64,
    what: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    finish(unsafe { set(handle, what, data, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetOptionA(
    handle: u64,
    what: u32,
    data: *const u8,
    size: u32,
) -> i32 {
    finish(unsafe { set(handle, what, data, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetOptionExW(
    handle: u64,
    what: u32,
    data: *const u8,
    size: u32,
    _flags: u32,
) -> i32 {
    finish(unsafe { set(handle, what, data, size) })
}

const INVALID_CALLBACK: u64 = u64::MAX;

fn set_callback(handle: u64, callback: u64, narrow: bool) -> u64 {
    match find(handle) {
        Ok(thing) => thing.set_callback(callback, narrow),
        Err(error) => {
            finish(Err(error));
            INVALID_CALLBACK
        }
    }
}

/// Returns the previous function.
#[unsafe(no_mangle)]
pub extern "system" fn InternetSetStatusCallbackW(handle: u64, callback: u64) -> u64 {
    set_callback(handle, callback, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetSetStatusCallbackA(handle: u64, callback: u64) -> u64 {
    set_callback(handle, callback, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetSetStatusCallback(handle: u64, callback: u64) -> u64 {
    set_callback(handle, callback, true)
}

// --- Galletas ---

pub fn cookies_for(url: &[u16], with_hidden: bool) -> Result<String> {
    let place = crate::crack::Place::parse(url)?;
    let found = cookies::matching(
        cookies::COMMON,
        &place.host,
        &place.path,
        place.secure,
        !with_hidden,
    );
    found.ok_or(error::NO_MORE_ITEMS)
}

pub fn set_cookie(url: &[u16], name: &str, data: &str) -> Result {
    let place = crate::crack::Place::parse(url)?;
    let text = match name.is_empty() {
        true => data.into(),
        false => alloc::format!("{name}={data}"),
    };
    match cookies::store(cookies::COMMON, &place.host, &place.path, &text) {
        true => Ok(()),
        false => Err(error::INVALID_PARAMETER),
    }
}

/// The size is in characters, and includes the null.
unsafe fn give_cookies(found: Result<String>, target: *mut u16, size: *mut u32) -> i32 {
    unsafe {
        let result = found.and_then(|found| {
            let text = wide(&found);
            let needed = text.len() as u32 + 1;
            let room = core::mem::replace(&mut *size, needed);
            match () {
                _ if target.is_null() => Ok(()),
                _ if room < needed => Err(error::INSUFFICIENT_BUFFER),
                _ => {
                    put(target, &text);
                    Ok(())
                }
            }
        });
        finish(result)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetCookieW(
    url: *const u16,
    _name: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    unsafe { give_cookies(cookies_for(units(url), false), target, size) }
}

const HIDDEN: u32 = 0x2000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetCookieExW(
    url: *const u16,
    name: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
    _reserved: u64,
) -> i32 {
    unsafe {
        let found = cookies_for(units(url), flags & HIDDEN != 0);
        // With a name, only that one.
        let wanted = text(name);
        let found = found.and_then(|all| match wanted.is_empty() {
            true => Ok(all),
            false => {
                let mut each = all.split("; ");
                let one = each.find(|one| one.split('=').next() == Some(&wanted));
                one.map(String::from).ok_or(error::NO_MORE_ITEMS)
            }
        });
        give_cookies(found, target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetCookieW(
    url: *const u16,
    name: *const u16,
    data: *const u16,
) -> i32 {
    unsafe { finish(set_cookie(units(url), &text(name), &text(data))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetCookieExW(
    url: *const u16,
    name: *const u16,
    data: *const u16,
    _flags: u32,
    _reserved: u64,
) -> u32 {
    const ACCEPTED: u32 = 1;
    match unsafe { InternetSetCookieW(url, name, data) } {
        0 => 0,
        _ => ACCEPTED,
    }
}

// --- The state of the connection ---

crate::lazy::lazy! { c"iphlpapi.dll":
    fn GetBestInterface(address: u32, index: *mut u32) -> u32;
}

/// There is a way out to the Internet.
fn is_connected() -> bool {
    const SOMEWHERE: u32 = u32::from_le_bytes([1, 1, 1, 1]);
    let mut index = 0;
    // SAFETY: it writes a number.
    unsafe { GetBestInterface(SOMEWHERE, &mut index) == 0 }
}

const BY_NETWORK: u32 = 2;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedState(flags: *mut u32, _reserved: u32) -> i32 {
    let connected = is_connected();
    if !flags.is_null() {
        unsafe { *flags = if connected { BY_NETWORK } else { 0 } };
    }
    connected as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedStateExW(
    flags: *mut u32,
    name: *mut u16,
    size: u32,
    reserved: u32,
) -> i32 {
    unsafe {
        let connected = InternetGetConnectedState(flags, reserved);
        if !name.is_null() && size > 0 {
            let text = wide("LAN");
            put(name, &text[..text.len().min(size as usize - 1)]);
        }
        connected
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetAttemptConnect(_reserved: u32) -> u32 {
    const NOT_CONNECTED: u32 = 2250;
    if is_connected() { 0 } else { NOT_CONNECTED }
}

/// Checks whether that address can be reached.
pub fn check(url: &[u16]) -> Result {
    const NOT_CONNECTED: u32 = 2250;
    const CONNECT_ONLY: [u32; 3] = [10_000; 3];
    if url.is_empty() {
        return is_connected().then_some(()).ok_or(NOT_CONNECTED);
    }
    let place = crate::crack::Place::parse(url)?;
    super::channel::Channel::open(&place.host, place.port, false, 0, CONNECT_ONLY).map(|_| ())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCheckConnectionW(
    url: *const u16,
    _flags: u32,
    _reserved: u32,
) -> i32 {
    finish(check(unsafe { units(url) }))
}

// --- Direcciones ---

/// The `ICU_*` options are the same as those of `shlwapi`. The size is in characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCanonicalizeUrlW(
    url: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        if url.is_null() || size.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        give_url(
            &crate::address::canonicalize(units(url), escaping(flags)),
            target,
            size,
        )
    }
}

/// Here, if nothing is said, the characters that are not allowed are written with `%XX`.
pub fn escaping(flags: u32) -> u32 {
    use crate::address::option;
    const NO_ENCODE: u32 = 0x2000_0000;
    let rest = flags & !NO_ENCODE;
    match flags & NO_ENCODE {
        0 => rest | option::ESCAPE_UNSAFE,
        _ => rest,
    }
}

unsafe fn give_url(text: &[u16], target: *mut u16, size: *mut u32) -> i32 {
    unsafe {
        let room = *size as usize;
        if target.is_null() || room <= text.len() {
            *size = text.len() as u32 + 1;
            return finish(Err(error::INSUFFICIENT_BUFFER));
        }
        put(target, text);
        *size = text.len() as u32;
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCombineUrlW(
    base: *const u16,
    relative: *const u16,
    target: *mut u16,
    size: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        if base.is_null() || relative.is_null() || size.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        let whole = crate::address::combine(units(base), units(relative), escaping(flags));
        give_url(&whole, target, size)
    }
}

/// Joins the parts that `InternetCrackUrlW` separates.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCreateUrlW(
    parts: *const crate::crack::Components,
    _flags: u32,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    unsafe {
        let Some(parts) = parts.as_ref().filter(|_| !size.is_null()) else {
            return finish(Err(error::INVALID_PARAMETER));
        };
        match parts.join() {
            Some(whole) => give_url(&whole, target, size),
            None => finish(Err(error::INVALID_PARAMETER)),
        }
    }
}
