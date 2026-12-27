//! Quién da los nombres y los protocolos (`WSC*`, que son para instalar otros), y
//! `GetAddrInfoExW`, que es `GetAddrInfoW` diciendo a cuál preguntar.

use crate::names::{Information, look_up, wide};
use crate::socket::{Address, ProtocolInformation, WSAEnumProtocolsW};
use crate::{WSAGetLastError, WSASetLastError, error, finish};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;

/// El de los nombres de Internet.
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

/// Cada elemento de la lista, con lo que señala.
#[repr(C)]
struct Node {
    information: Extended,
    address: Address,
    name: Vec<u16>,
}

/// Contesta antes de volver, también si se le da un suceso: se lo dice no devolviendo
/// `WSA_IO_PENDING`, y entonces Windows tampoco avisa.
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
    // SAFETY: lo garantiza quien llama.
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
        // SAFETY: cada elemento salió de la función de arriba, dentro de un `Node`.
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

/// Solo el de Internet. El nombre va detrás.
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
    // SAFETY: lo garantiza quien llama.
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

/// Como `WSAEnumProtocolsW`, con el error aparte.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSCEnumProtocols(
    wanted: *const i32,
    target: *mut u8,
    space: *mut u32,
    code: *mut i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let count = WSAEnumProtocolsW(wanted, target, space);
        if count < 0 && !code.is_null() {
            *code = WSAGetLastError();
        }
        count
    }
}

/// Qué biblioteca atiende un protocolo. En Windows es otra, pero la que hay es esta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSCGetProviderPath(
    provider: *const [u32; 4],
    target: *mut u16,
    size: *mut i32,
    code: *mut i32,
) -> i32 {
    const PATH: &str = "%SystemRoot%\\system32\\ws2_32.dll\0";
    // SAFETY: lo garantiza quien llama.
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

/// Instalar otros es cosa del administrador, y no hay ninguno que instalar.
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
