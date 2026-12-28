//! Who provides the names and the protocols (`WSC*`, which are for installing others), and
//! `GetAddrInfoExW`, which is `GetAddrInfoW` saying which one to ask.

use crate::names::{Information, look_up, narrow, wide};
use crate::socket::{Address, ProtocolInformation, WSAEnumProtocolsW};
use crate::{WSAGetLastError, WSASetLastError, error, finish};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;

/// The one for Internet names.
const DNS: u32 = 12;
const DNS_ID: Id = Id(
    0x22059D40,
    0x7E9E,
    0x11CF,
    [0xAE, 0x5A, 0, 0xAA, 0, 0xA7, 0x11, 0x2B],
);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Id(u32, u16, u16, [u8; 8]);

/// `ADDRINFOEXW`.
#[repr(C)]
pub struct Extended {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    length: usize,
    canonical_name: *mut u16,
    address: *mut Address,
    blob: u64,
    blob_length: usize,
    provider: *mut Id,
    next: *mut Extended,
}

/// Each element of the list, with what it points to.
#[repr(C)]
struct Node {
    information: Extended,
    address: Address,
    name: Vec<u16>,
}

/// It answers before returning, also if it is given an event: it says so by not returning
/// `WSA_IO_PENDING`, and then Windows does not notify either.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAddrInfoExW(
    name: *const u16,
    service: *const u16,
    space: u32,
    _provider: *const Id,
    hints: *const Extended,
    target: *mut *mut Extended,
    _timeout: u64,
    _overlapped: u64,
    _routine: u64,
    handle: *mut u64,
) -> i32 {
    const ANY: u32 = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        if !handle.is_null() {
            *handle = 0;
        }
        let found = match space {
            ANY | DNS => {
                let hints = hints.as_ref().map(|hints| Information {
                    flags: hints.flags,
                    family: hints.family,
                    kind: hints.kind,
                    protocol: hints.protocol,
                    length: 0,
                    canonical_name: ptr::null_mut(),
                    address: ptr::null_mut(),
                    next: ptr::null_mut(),
                });
                let encode = |name: &str| -> Vec<u16> { name.encode_utf16().chain([0]).collect() };
                let (name, service) = (wide(name), wide(service));
                look_up(name.as_deref(), service.as_deref(), hints.as_ref(), encode)
            }
            _ => Err(error::HOST_NOT_FOUND),
        };
        let first = match found {
            Ok(first) => first,
            Err(code) => {
                WSASetLastError(code);
                return code;
            }
        };
        let mut place = target;
        let mut at = first;
        while let Some(old) = at.as_ref() {
            let node = Box::leak(Box::new(Node {
                information: Extended {
                    flags: old.flags,
                    family: old.family,
                    kind: old.kind,
                    protocol: old.protocol,
                    length: old.length,
                    canonical_name: ptr::null_mut(),
                    address: ptr::null_mut(),
                    blob: 0,
                    blob_length: 0,
                    provider: ptr::null_mut(),
                    next: ptr::null_mut(),
                },
                address: *old.address,
                name: wide(old.canonical_name)
                    .map(|name| name.encode_utf16().chain([0]).collect())
                    .unwrap_or_default(),
            }));
            node.information.address = &mut node.address;
            if !node.name.is_empty() {
                node.information.canonical_name = node.name.as_mut_ptr();
            }
            let node = ptr::from_mut(node);
            *place = node.cast();
            place = &raw mut (*node).information.next;
            at = old.next;
        }
        crate::names::FreeAddrInfoW(first);
    }
    WSASetLastError(0);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeAddrInfoExW(mut information: *mut Extended) {
    while !information.is_null() {
        // SAFETY: each element came from the function above, inside a `Node`.
        let node = unsafe { Box::from_raw(information.cast::<Node>()) };
        information = node.information.next;
    }
}

/// Nunca queda ninguna pendiente.
#[unsafe(no_mangle)]
pub extern "system" fn GetAddrInfoExCancel(_handle: *const u64) -> i32 {
    const INVALID_HANDLE: i32 = 6;
    INVALID_HANDLE
}

/// `WSANAMESPACE_INFOW`.
#[repr(C)]
pub struct NameSpace {
    provider: Id,
    space: u32,
    is_active: i32,
    version: u32,
    name: *const u16,
}

/// Only the Internet one. The name goes after it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAEnumNameSpaceProvidersW(
    size: *mut u32,
    target: *mut NameSpace,
) -> i32 {
    if size.is_null() {
        return finish(Err(error::FAULT));
    }
    let name: Vec<u16> = "Tcpip\0".encode_utf16().collect();
    let needed = (size_of::<NameSpace>() + name.len() * 2) as u32;
    // SAFETY: the caller guarantees it.
    unsafe {
        if size.replace(needed) < needed || target.is_null() {
            return finish(Err(error::FAULT));
        }
        let place = target.add(1).cast::<u16>();
        place.copy_from_nonoverlapping(name.as_ptr(), name.len());
        target.write(NameSpace {
            provider: DNS_ID,
            space: DNS,
            is_active: 1,
            version: 0,
            name: place,
        });
    }
    1
}

/// Like `WSAEnumProtocolsW`, with the error separate.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSCEnumProtocols(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
    code: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let count = WSAEnumProtocolsW(wanted, target, space);
        if count < 0 && !code.is_null() {
            *code = WSAGetLastError();
        }
        count
    }
}

/// Which library serves a protocol. In Windows it is another, but the one there is is this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSCGetProviderPath(
    provider: *const [u32; 4],
    target: *mut u16,
    size: *mut i32,
    code: *mut i32,
) -> i32 {
    const PATH: &str = "%SystemRoot%\\system32\\ws2_32.dll\0";
    // SAFETY: the caller guarantees it.
    unsafe {
        let status = if provider.is_null() || target.is_null() || size.is_null() {
            error::FAULT
        } else if provider.read_unaligned() != ProtocolInformation::PROVIDER {
            error::INVALID
        } else {
            let path: Vec<u16> = PATH.encode_utf16().collect();
            let fits = size.replace(path.len() as i32) >= path.len() as i32;
            if fits {
                target.copy_from_nonoverlapping(path.as_ptr(), path.len());
                return 0;
            }
            error::FAULT
        };
        if !code.is_null() {
            *code = status;
        }
    }
    -1
}

/// Installing others is up to the administrator, and there are none to install.
macro_rules! not_allowed {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            const ACCESS_DENIED: i32 = 10013;
            finish(Err(ACCESS_DENIED))
        }
    )* };
}

not_allowed! { WSCInstallNameSpace WSCUnInstallNameSpace }

// --- In one-byte letters ---

/// `ADDRINFOEXA` differs in the letters of the name, and is freed the same way.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn GetAddrInfoExA(
    name: *const u8,
    service: *const u8,
    space: u32,
    provider: *const Id,
    hints: *const Extended,
    target: *mut *mut Extended,
    timeout: u64,
    overlapped: u64,
    routine: u64,
    handle: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it. The long texts live until the call ends.
    unsafe {
        let widen = |text: *const u8| -> Option<Vec<u16>> {
            Some(narrow(text)?.encode_utf16().chain([0]).collect())
        };
        let (name, service) = (widen(name), widen(service));
        let at = |text: &Option<Vec<u16>>| text.as_ref().map_or(ptr::null(), |text| text.as_ptr());
        let (name, service) = (at(&name), at(&service));
        let code = GetAddrInfoExW(
            name, service, space, provider, hints, target, timeout, overlapped, routine, handle,
        );
        let mut one = *target;
        while let Some(found) = one.cast::<Node>().as_mut() {
            if let Some(text) = wide(found.information.canonical_name) {
                // It is stored in the same place, which is where it is freed: two letters in each
                // unit.
                let mut text = text.into_bytes();
                text.resize((text.len() + 1).next_multiple_of(2), 0);
                let pairs = text.chunks(2);
                found.name = pairs
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                found.information.canonical_name = found.name.as_mut_ptr();
            }
            one = found.information.next;
        }
        code
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeAddrInfoEx(information: *mut Extended) {
    // SAFETY: the caller guarantees it.
    unsafe { FreeAddrInfoExW(information) }
}

/// Queries finish before returning, so there are none half done.
#[unsafe(no_mangle)]
pub extern "system" fn GetAddrInfoExOverlappedResult(_overlapped: u64) -> i32 {
    0
}

macro_rules! spaces {
    ($($name:ident: $text:expr, $extra:expr;)*) => { $(
        /// Only the Internet one. The long structures end in provider data, which does not exist.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(size: *mut u32, target: *mut NameSpace) -> i32 {
            const EXTRA: usize = $extra;
            let name: &[u8] = &$text;
            if size.is_null() {
                return finish(Err(error::FAULT));
            }
            let start = size_of::<NameSpace>() + EXTRA;
            let needed = (start + name.len()) as u32;
            // SAFETY: the caller guarantees it.
            unsafe {
                if size.replace(needed) < needed || target.is_null() {
                    return finish(Err(error::FAULT));
                }
                let base = target.cast::<u8>();
                base.write_bytes(0, start);
                base.add(start).copy_from_nonoverlapping(name.as_ptr(), name.len());
                target.write(NameSpace {
                    provider: DNS_ID,
                    space: DNS,
                    is_active: 1,
                    version: 0,
                    name: base.add(start).cast(),
                });
            }
            1
        }
    )* };
}

spaces! {
    WSAEnumNameSpaceProvidersA: *b"Tcpip\0", 0;
    WSAEnumNameSpaceProvidersExA: *b"Tcpip\0", 16;
    WSAEnumNameSpaceProvidersExW: *b"T\0c\0p\0i\0p\0\0\0", 16;
}
