//! `mpr`: the shared folders of other computers. windrost has no client for them, so no drive is
//! connected to one and there are none to look for.

use crate::other::USER;
use crate::text::{copy_text, to_wide, wide};
use alloc::vec::Vec;

const SUCCESS: u32 = 0;
const INVALID_HANDLE: u32 = 6;
const INVALID_PARAMETER: u32 = 87;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;
const BAD_DEVICE: u32 = 1200;
/// `ERROR_NO_NET_OR_BAD_PATH`: nobody takes care of that path.
const BAD_PATH: u32 = 1203;
const BAD_PROVIDER: u32 = 1204;
const NO_NETWORK: u32 = 1222;
const NOT_CONNECTED: u32 = 2250;

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $answer
        }
    )*)* };
}

answers! {
    BAD_PATH => {
        WNetAddConnectionA WNetAddConnectionW WNetAddConnection2A WNetAddConnection2W
        WNetAddConnection3A WNetAddConnection3W WNetAddConnection4A WNetAddConnection4W
        WNetUseConnectionA WNetUseConnectionW WNetUseConnection4A WNetUseConnection4W
    }
    NOT_CONNECTED => {
        WNetCancelConnectionA WNetCancelConnectionW WNetCancelConnection2A WNetCancelConnection2W
        WNetRestoreSingleConnectionW
    }
    NO_NETWORK => {
        WNetConnectionDialog WNetConnectionDialog1A WNetConnectionDialog1W WNetDisconnectDialog
        WNetDisconnectDialog1A WNetDisconnectDialog1W WNetGetProviderNameA WNetGetProviderNameW
        WNetGetResourceInformationA WNetGetResourceInformationW WNetGetResourceParentA
        WNetGetResourceParentW MultinetGetConnectionPerformanceA
        MultinetGetConnectionPerformanceW
    }
    BAD_PROVIDER => { WNetGetNetworkInformationA WNetGetNetworkInformationW }
}

/// What is said of the drive with which a text starts: it exists or not, but it is never of the
/// network.
fn drive(path: &[u16], is_whole: bool) -> u32 {
    let is_drive = match path {
        [letter, colon, rest @ ..] => {
            let is_letter = u8::try_from(*letter).is_ok_and(|letter| letter.is_ascii_alphabetic());
            is_letter && *colon == b':' as u16 && (!is_whole || rest.is_empty())
        }
        _ => false,
    };
    if is_drive { NOT_CONNECTED } else { BAD_DEVICE }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetConnectionW(
    local: *const u16,
    _remote: *mut u16,
    size: *mut u32,
) -> u32 {
    if local.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    drive(unsafe { wide(local) }, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetConnectionA(
    local: *const u8,
    _remote: *mut u8,
    size: *mut u32,
) -> u32 {
    if local.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    let local = unsafe { to_wide(local) };
    drive(&local[..local.len() - 1], true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetUniversalNameW(
    path: *const u16,
    _level: u32,
    _target: *mut u8,
    size: *mut u32,
) -> u32 {
    if path.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    drive(unsafe { wide(path) }, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetUniversalNameA(
    path: *const u8,
    _level: u32,
    _target: *mut u8,
    size: *mut u32,
) -> u32 {
    if path.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    drive(&unsafe { to_wide(path) }, false)
}

/// Without a name, that of whoever started the program.
unsafe fn give_user<T: Copy + Default>(is_own: bool, target: *mut T, size: *mut u32) -> u32
where
    Vec<T>: FromIterator<T>,
    T: From<u8>,
{
    if !is_own {
        return NOT_CONNECTED;
    }
    if size.is_null() {
        return INVALID_PARAMETER;
    }
    let user: Vec<T> = USER.bytes().map(T::from).collect();
    let needed = user.len() as u32 + 1;
    // SAFETY: the caller guarantees `size` characters.
    unsafe {
        if target.is_null() || *size < needed {
            *size = needed;
            return MORE_DATA;
        }
        copy_text(&user, target, *size);
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetUserW(
    name: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> u32 {
    unsafe { give_user(name.is_null(), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetUserA(
    name: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { give_user(name.is_null(), target, size) }
}

// --- Lists ---

/// Handle of the lists, all of them empty.
const LIST: u64 = 0x4D50_5201;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetOpenEnumW(
    scope: u32,
    _kind: u32,
    _usage: u32,
    _from: u64,
    list: *mut u64,
) -> u32 {
    /// What is connected and what is reconnected at startup: it is known that there is nothing.
    const CONNECTED: u32 = 1;
    const REMEMBERED: u32 = 3;
    if list.is_null() {
        return INVALID_PARAMETER;
    }
    let is_known = matches!(scope, CONNECTED | REMEMBERED);
    // SAFETY: the caller guarantees it.
    unsafe { *list = if is_known { LIST } else { 0 } };
    if is_known { SUCCESS } else { NO_NETWORK }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetOpenEnumA(
    scope: u32,
    kind: u32,
    usage: u32,
    from: u64,
    list: *mut u64,
) -> u32 {
    unsafe { WNetOpenEnumW(scope, kind, usage, from, list) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetEnumResourceW(
    list: u64,
    count: *mut u32,
    _target: *mut u8,
    _size: *mut u32,
) -> u32 {
    if list != LIST {
        return INVALID_HANDLE;
    }
    if !count.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *count = 0 };
    }
    NO_MORE_ITEMS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetEnumResourceA(
    list: u64,
    count: *mut u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { WNetEnumResourceW(list, count, target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WNetCloseEnum(list: u64) -> u32 {
    if list == LIST {
        SUCCESS
    } else {
        INVALID_HANDLE
    }
}

// --- The last error ---

/// Whoever takes care of a network explains its errors here: there is nobody.
unsafe fn no_error<T: Default>(error: *mut u32, texts: [(*mut T, u32); 2]) -> u32 {
    if error.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *error = SUCCESS;
        for (text, size) in texts {
            if !text.is_null() && size > 0 {
                text.write(T::default());
            }
        }
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetLastErrorW(
    error: *mut u32,
    text: *mut u16,
    text_size: u32,
    name: *mut u16,
    name_size: u32,
) -> u32 {
    unsafe { no_error(error, [(text, text_size), (name, name_size)]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WNetGetLastErrorA(
    error: *mut u32,
    text: *mut u8,
    text_size: u32,
    name: *mut u8,
    name_size: u32,
) -> u32 {
    unsafe { no_error(error, [(text, text_size), (name, name_size)]) }
}
