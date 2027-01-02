//! The queries that notify a window (`WSAAsyncGet*`), which are those of the oldest programs,
//! connecting by name, and what is only useful for installing other providers.

use crate::events::poster;
use crate::names::{Information, look_up, narrow, wide};
use crate::records::{self, HostEntry, ProtocolEntry, ServiceEntry};
use crate::socket::{self, Address, options, shutdown};
use crate::{AF_INET6, Result, WSAGetLastError, WSASetLastError, error, finish};
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

// --- With notification to a window ---

/// What a pointer takes up in this program: in one of 32 bits, where everything is below 4 GB, half.
fn pointer_size() -> usize {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn IsWow64Process(process: u64, result: *mut i32) -> i32;
    }
    const CURRENT: u64 = u64::MAX;
    let mut is_translated = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { IsWow64Process(CURRENT, &mut is_translated) };
    if is_translated != 0 { 4 } else { 8 }
}

/// An answer copied into a single block, which carries inside everything it points to.
struct Flat {
    /// What a pointer takes up in the program.
    word: usize,
    data: Vec<u8>,
    /// Where there are pointers, and to which place of the block.
    pointers: Vec<(usize, usize)>,
}

impl Flat {
    /// With the space of the structure, which goes first and takes up as many pointers.
    fn new(words: usize) -> Self {
        let word = pointer_size();
        Self {
            word,
            data: alloc::vec![0; words * word],
            pointers: Vec::new(),
        }
    }

    fn put(&mut self, at: usize, value: &[u8]) {
        self.data[at..at + value.len()].copy_from_slice(value);
    }

    /// Adds something at the end and points to it from `from`.
    fn point(&mut self, from: usize, value: &[u8]) {
        self.data.resize(self.data.len().next_multiple_of(8), 0);
        self.pointers.push((from, self.data.len()));
        self.data.extend(value);
    }

    /// A list that ends in a null.
    fn list(&mut self, from: usize, values: &[Vec<u8>]) {
        let size = (values.len() + 1) * self.word;
        self.point(from, &alloc::vec![0; size]);
        let start = self.data.len() - size;
        for (index, value) in values.iter().enumerate() {
            self.point(start + index * self.word, value);
        }
    }

    unsafe fn text(&mut self, from: usize, text: *const u8) {
        // SAFETY: the caller guarantees it.
        self.point(from, unsafe { terminated(text) });
    }

    /// Leaves it in its final place. Fails if it does not fit, and always says how much it takes
    /// up.
    unsafe fn finish(self, target: *mut u8, size: i32) -> (i32, usize) {
        if target.is_null() || (size as usize) < self.data.len() {
            return (error::NO_BUFFERS, self.data.len());
        }
        // SAFETY: the caller guarantees it. It may not be aligned.
        unsafe {
            target.copy_from_nonoverlapping(self.data.as_ptr(), self.data.len());
            for (from, to) in &self.pointers {
                let (place, address) = (target.add(*from), target.add(*to) as u64);
                let bytes = address.to_le_bytes();
                place.copy_from_nonoverlapping(bytes.as_ptr(), self.word);
            }
        }
        (0, self.data.len())
    }
}

unsafe fn terminated<'a>(text: *const u8) -> &'a [u8] {
    match text.is_null() {
        true => &[0],
        // SAFETY: the caller guarantees it.
        false => unsafe { CStr::from_ptr(text.cast()) }.to_bytes_with_nul(),
    }
}

/// The elements of a list of pointers that ends in a null.
unsafe fn all<T: Copy>(mut list: *const *const T) -> Vec<*const T> {
    let mut found = Vec::new();
    // SAFETY: the caller guarantees it.
    unsafe {
        while !list.is_null() && !(*list).is_null() {
            found.push(*list);
            list = list.add(1);
        }
    }
    found
}

/// Its names are in the same places as in `HOSTENT`.
const NAME: usize = 0;

unsafe fn aliases(flat: &mut Flat, list: *const *const u8) {
    // SAFETY: the caller guarantees it.
    let texts = unsafe { all(list).into_iter().map(|text| terminated(text).to_vec()) };
    flat.list(flat.word, &texts.collect::<Vec<_>>());
}

unsafe fn flat_host(host: *const HostEntry) -> Flat {
    let mut flat = Flat::new(4);
    // SAFETY: `gethostby*` has just given it, and it lasts until another call.
    unsafe {
        let host = &*host;
        flat.put(2 * flat.word, &host.family.to_le_bytes());
        flat.put(2 * flat.word + 2, &host.length.to_le_bytes());
        flat.text(NAME, host.name);
        aliases(&mut flat, host.aliases);
        let addresses = all(host.addresses).into_iter();
        let addresses = addresses.map(|address| (&*address)[..host.length as usize].to_vec());
        flat.list(3 * flat.word, &addresses.collect::<Vec<_>>());
    }
    flat
}

unsafe fn flat_service(service: *const ServiceEntry) -> Flat {
    let mut flat = Flat::new(4);
    // SAFETY: igual.
    unsafe {
        let service = &*service;
        // In 32 bits they are the other way around.
        let (protocol, port) = if flat.word == 8 { (16, 24) } else { (12, 8) };
        flat.put(port, &service.port);
        flat.text(NAME, service.name);
        aliases(&mut flat, service.aliases);
        flat.text(protocol, service.protocol);
    }
    flat
}

unsafe fn flat_protocol(protocol: *const ProtocolEntry) -> Flat {
    let mut flat = Flat::new(3);
    // SAFETY: igual.
    unsafe {
        let protocol = &*protocol;
        flat.put(2 * flat.word, &protocol.number.to_le_bytes());
        flat.text(NAME, protocol.name);
        aliases(&mut flat, protocol.aliases);
    }
    flat
}

/// Copies the answer and sends the message, which carries the number of the query. The high half of
/// the other value is the error and the low one, what it takes up.
unsafe fn notify<T>(
    window: u64,
    message: u32,
    answer: *const T,
    flatten: unsafe fn(*const T) -> Flat,
    target: *mut u8,
    size: i32,
) -> u64 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let Some(post) = poster().filter(|_| window != 0) else {
        WSASetLastError(error::INVALID);
        return 0;
    };
    let (code, length) = match answer.is_null() {
        true => (WSAGetLastError(), 0),
        // SAFETY: the answer is from here; the caller guarantees the destination.
        false => unsafe { flatten(answer).finish(target, size) },
    };
    let id = NEXT.fetch_add(1, Relaxed).max(1) as u64;
    let detail = (code as u32 as u64) << 16 | length.min(0xFFFF) as u64;
    // SAFETY: it is `PostMessageW`.
    unsafe { post(window, message, id, detail) };
    id
}

macro_rules! notified {
    ($($name:ident = $ask:path, $flatten:ident, ($($arg:ident: $kind:ty),*);)*) => { $(
        pub unsafe extern "system" fn $name(
            window: u64,
            message: u32,
            $($arg: $kind,)*
            target: *mut u8,
            size: i32,
        ) -> u64 {
            // SAFETY: the caller guarantees it.
            #[allow(unused_unsafe)]
            unsafe {
                notify(window, message, $ask($($arg),*), $flatten, target, size)
            }
        }
    )* };
}

notified! {
    WSAAsyncGetHostByName = records::gethostbyname, flat_host, (name: *const u8);
    WSAAsyncGetHostByAddr = records::gethostbyaddr, flat_host,
        (address: *const u8, length: i32, family: i32);
    WSAAsyncGetServByName = records::getservbyname, flat_service,
        (name: *const u8, protocol: *const u8);
    WSAAsyncGetServByPort = records::getservbyport, flat_service,
        (port: i32, protocol: *const u8);
    WSAAsyncGetProtoByName = records::getprotobyname, flat_protocol, (name: *const u8);
    WSAAsyncGetProtoByNumber = records::getprotobynumber, flat_protocol, (number: i32);
}

/// By the time it can be requested, it has already been answered.
pub extern "system" fn WSACancelAsyncRequest(_request: u64) -> i32 {
    const ALREADY: i32 = 10037;
    finish(Err(ALREADY))
}

/// Waits do not serve the windows in the meantime, and Windows no longer allows changing it either.
pub extern "system" fn WSASetBlockingHook(_hook: u64) -> u64 {
    WSASetLastError(error::NOT_SUPPORTED);
    0
}

macro_rules! refused {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Err(error::NOT_SUPPORTED))
        }
    )* };
}

refused! {
    WSANSPIoctl WSAProviderConfigChange ProcessSocketNotifications SetAddrInfoExA SetAddrInfoExW
    WSAInstallServiceClassA WSAInstallServiceClassW WSARemoveServiceClass
    WSAAdvertiseProvider WSAUnadvertiseProvider WSAProviderCompleteAsyncCall
    WPUCompleteOverlappedRequest
}

pub extern "system" fn WSAUnhookBlockingHook() -> i32 {
    finish(Err(error::NOT_SUPPORTED))
}

pub extern "system" fn WSACancelBlockingCall() -> i32 {
    finish(Err(error::NOT_SUPPORTED))
}

pub extern "system" fn WSAIsBlocking() -> i32 {
    0
}

// --- Connecting by name ---

/// Tries one address after another until one answers.
unsafe fn connect_any(
    socket: u64,
    addresses: &[(*const Address, i32)],
    own: (*mut i32, *mut Address),
    other: (*mut i32, *mut Address),
) -> Result {
    let mut result = Err(error::HOST_NOT_FOUND);
    for (address, length) in addresses {
        // SAFETY: the caller guarantees it.
        if unsafe { socket::connect(socket, *address, *length) } == 0 {
            result = Ok(());
            break;
        }
        result = Err(WSAGetLastError());
    }
    result?;
    // SAFETY: the caller guarantees it.
    unsafe {
        if !own.0.is_null() && !own.1.is_null() {
            socket::getsockname(socket, own.1, own.0);
        }
        if !other.0.is_null() && !other.1.is_null() {
            socket::getpeername(socket, other.1, other.0);
        }
    }
    Ok(())
}

unsafe fn connect_name(
    socket: u64,
    name: Option<String>,
    service: Option<String>,
    own: (*mut i32, *mut Address),
    other: (*mut i32, *mut Address),
) -> i32 {
    /// The IPv4 ones too, written as IPv6.
    const MAPPED_TOO: i32 = 0x900;
    let result = (|| {
        let options = options(socket)?;
        if name.is_none() || service.is_none() {
            return Err(error::INVALID);
        }
        let hints = Information {
            flags: if options.family == AF_INET6 {
                MAPPED_TOO
            } else {
                0
            },
            family: options.family,
            kind: options.kind,
            protocol: options.protocol,
            length: 0,
            canonical_name: ptr::null_mut(),
            address: ptr::null_mut(),
            next: ptr::null_mut(),
        };
        let encode = |name: &str| -> Vec<u16> { name.encode_utf16().chain([0]).collect() };
        let first = look_up(name.as_deref(), service.as_deref(), Some(&hints), encode)?;
        let mut addresses = Vec::new();
        let mut at = first;
        // SAFETY: it is the list it has just given, and it is freed after being used.
        unsafe {
            while let Some(one) = at.as_ref() {
                addresses.push((one.address.cast_const(), one.length as i32));
                at = one.next;
            }
            let result = connect_any(socket, &addresses, own, other);
            crate::names::FreeAddrInfoW(first);
            result
        }
    })();
    success(result)
}

/// A `BOOL`, with the error recorded.
fn success(result: Result) -> i32 {
    (finish(result) == 0) as i32
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn WSAConnectByNameW(
    socket: u64,
    name: *const u16,
    service: *const u16,
    own_length: *mut i32,
    own: *mut Address,
    other_length: *mut i32,
    other: *mut Address,
    _timeout: u64,
    _reserved: u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (own, other) = ((own_length, own), (other_length, other));
        connect_name(socket, wide(name), wide(service), own, other)
    }
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn WSAConnectByNameA(
    socket: u64,
    name: *const u8,
    service: *const u8,
    own_length: *mut i32,
    own: *mut Address,
    other_length: *mut i32,
    other: *mut Address,
    _timeout: u64,
    _reserved: u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let (own, other) = ((own_length, own), (other_length, other));
        connect_name(socket, narrow(name), narrow(service), own, other)
    }
}

/// `SOCKET_ADDRESS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Place {
    address: *const Address,
    length: i32,
}

/// `SOCKET_ADDRESS_LIST`.
#[repr(C)]
pub struct Places {
    count: i32,
    first: [Place; 1],
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn WSAConnectByList(
    socket: u64,
    list: *const Places,
    own_length: *mut i32,
    own: *mut Address,
    other_length: *mut i32,
    other: *mut Address,
    _timeout: u64,
    _reserved: u64,
) -> i32 {
    if list.is_null() {
        return success(Err(error::FAULT));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let count = (*list).count.max(0) as usize;
        let first = (&raw const (*list).first).cast::<Place>();
        let places = (0..count).map(|at| *first.add(at));
        let addresses: Vec<_> = places.map(|place| (place.address, place.length)).collect();
        let (own, other) = ((own_length, own), (other_length, other));
        success(connect_any(socket, &addresses, own, other))
    }
}

/// Only other protocols have farewell data.
#[unsafe(no_mangle)]
pub extern "system" fn WSASendDisconnect(socket: u64, _data: u64) -> i32 {
    const SEND: i32 = 1;
    shutdown(socket, SEND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSARecvDisconnect(socket: u64, _data: u64) -> i32 {
    const RECEIVE: i32 = 0;
    shutdown(socket, RECEIVE)
}

/// Joining a connection of several, which no protocol here has.
#[unsafe(no_mangle)]
pub extern "system" fn WSAJoinLeaf() -> u64 {
    WSASetLastError(error::NOT_SUPPORTED);
    u64::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAGetQOSByName() -> i32 {
    success(Err(error::NOT_SUPPORTED))
}

macro_rules! no_classes {
    ($($name:ident)*) => { $(
        /// Service classes are not recorded anywhere.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Err(error::TYPE_NOT_FOUND))
        }
    )* };
}

no_classes! {
    WSAGetServiceClassInfoA WSAGetServiceClassInfoW
    WSAGetServiceClassNameByClassIdA WSAGetServiceClassNameByClassIdW
}

// --- Other providers: the administrator installs them, and there are none here ---

macro_rules! not_allowed {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            const ACCESS_DENIED: i32 = 10013;
            finish(Err(ACCESS_DENIED))
        }
    )* };
}

not_allowed! {
    WSCInstallNameSpaceEx WSCInstallNameSpace32 WSCInstallNameSpaceEx32 WSCUnInstallNameSpace32
}

macro_rules! no_order {
    ($($name:ident)*) => { $(
        /// Returns the error instead of recording it.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            const ACCESS_DENIED: i32 = 10013;
            ACCESS_DENIED
        }
    )* };
}

no_order! {
    WSCWriteNameSpaceOrder WSCWriteNameSpaceOrder32 WSCWriteProviderOrder
    WSCWriteProviderOrder32
}

macro_rules! coded {
    ($($code:ident: $($name:ident($($arg:ident)*))*;)*) => { $($(
        /// The error goes in the last parameter.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: u64,)* code: *mut i32) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                if !code.is_null() {
                    *code = error::$code;
                }
            }
            -1
        }
    )*)* };
}

coded! {
    NO_RECOVERY:
        WSCDeinstallProvider(_a) WSCDeinstallProvider32(_a)
        WSCInstallProvider(_a _b _c _d) WSCInstallProvider64_32(_a _b _c _d)
        WSCInstallProviderAndChains64_32(_a _b _c _d _e _f _g _h)
        WSCUpdateProvider(_a _b _c _d) WSCUpdateProvider32(_a _b _c _d)
        WSCSetProviderInfo(_a _b _c _d _e) WSCSetProviderInfo32(_a _b _c _d _e)
        WSCSetApplicationCategory(_a _b _c _d _e _f);
    // The 32-bit ones, which do not exist, and what nobody has registered.
    INVALID:
        WSCGetProviderInfo(_a _b _c _d _e) WSCGetProviderInfo32(_a _b _c _d _e)
        WSCGetApplicationCategory(_a _b _c _d _e) WSCGetProviderPath32(_a _b _c);
}

/// No 32-bit one.
#[unsafe(no_mangle)]
pub extern "system" fn WSCEnumProtocols32() -> i32 {
    0
}

macro_rules! none {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            0
        }
    )* };
}

none! {
    WSCEnumNameSpaceProviders32 WSCEnumNameSpaceProvidersEx32
    WSCEnableNSProvider32
}

/// There is only the Internet one, which cannot be removed.
#[unsafe(no_mangle)]
pub extern "system" fn WSCEnableNSProvider(_provider: u64, enable: i32) -> i32 {
    match enable {
        0 => finish(Err(error::NO_RECOVERY)),
        _ => 0,
    }
}

// --- `qwave.dll`, which the loader looks for here: no connection has priority over the others ---

macro_rules! without_priority {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            const ERROR_NOT_SUPPORTED: i32 = 50;
            WSASetLastError(ERROR_NOT_SUPPORTED);
            0
        }
    )* };
}

without_priority! { QOSCreateHandle QOSCloseHandle QOSAddSocketToFlow QOSRemoveSocketFromFlow }
