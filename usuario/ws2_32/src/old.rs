//! Las consultas que avisan a una ventana (`WSAAsyncGet*`), que son las de los programas más
//! antiguos, conectar por nombre, y lo que solo sirve para instalar otros proveedores.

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

// --- Con aviso a una ventana ---

/// Una respuesta copiada en un solo bloque, que lleva dentro todo lo que señala.
struct Flat {
    data: Vec<u8>,
    /// Dónde hay punteros, y a qué sitio del bloque.
    pointers: Vec<(usize, usize)>,
}

impl Flat {
    /// Con el sitio de la estructura, que va lo primero.
    fn new(size: usize) -> Self {
        Self {
            data: alloc::vec![0; size],
            pointers: Vec::new(),
        }
    }

    fn put(&mut self, at: usize, value: &[u8]) {
        self.data[at..at + value.len()].copy_from_slice(value);
    }

    /// Añade algo detrás y apunta a ello desde `from`.
    fn point(&mut self, from: usize, value: &[u8]) {
        self.data.resize(self.data.len().next_multiple_of(8), 0);
        self.pointers.push((from, self.data.len()));
        self.data.extend(value);
    }

    /// Una lista que acaba en nulo.
    fn list(&mut self, from: usize, values: &[Vec<u8>]) {
        self.point(from, &alloc::vec![0; (values.len() + 1) * 8]);
        let start = self.data.len() - (values.len() + 1) * 8;
        for (index, value) in values.iter().enumerate() {
            self.point(start + index * 8, value);
        }
    }

    unsafe fn text(&mut self, from: usize, text: *const u8) {
        // SAFETY: lo garantiza quien llama.
        self.point(from, unsafe { terminated(text) });
    }

    /// Lo deja en su sitio definitivo. Falla si no cabe, y dice siempre lo que ocupa.
    unsafe fn finish(self, target: *mut u8, size: i32) -> (i32, usize) {
        if target.is_null() || (size as usize) < self.data.len() {
            return (error::NO_BUFFERS, self.data.len());
        }
        // SAFETY: lo garantiza quien llama. Puede no estar alineado.
        unsafe {
            target.copy_from_nonoverlapping(self.data.as_ptr(), self.data.len());
            for (from, to) in &self.pointers {
                let place = target.add(*from).cast::<*mut u8>();
                place.write_unaligned(target.add(*to));
            }
        }
        (0, self.data.len())
    }
}

unsafe fn terminated<'a>(text: *const u8) -> &'a [u8] {
    match text.is_null() {
        true => &[0],
        // SAFETY: lo garantiza quien llama.
        false => unsafe { CStr::from_ptr(text.cast()) }.to_bytes_with_nul(),
    }
}

/// Los elementos de una lista de punteros que acaba en nulo.
unsafe fn all<T: Copy>(mut list: *const *const T) -> Vec<*const T> {
    let mut found = Vec::new();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        while !list.is_null() && !(*list).is_null() {
            found.push(*list);
            list = list.add(1);
        }
    }
    found
}

/// Sus nombres están en los mismos sitios que en `HOSTENT`.
const NAME: usize = 0;
const ALIASES: usize = 8;

unsafe fn aliases(flat: &mut Flat, list: *const *const u8) {
    // SAFETY: lo garantiza quien llama.
    let texts = unsafe { all(list).into_iter().map(|text| terminated(text).to_vec()) };
    flat.list(ALIASES, &texts.collect::<Vec<_>>());
}

unsafe fn flat_host(host: *const HostEntry) -> Flat {
    let mut flat = Flat::new(size_of::<HostEntry>());
    // SAFETY: lo acaba de dar `gethostby*`, y dura hasta otra llamada.
    unsafe {
        let host = &*host;
        flat.put(16, &host.family.to_le_bytes());
        flat.put(18, &host.length.to_le_bytes());
        flat.text(NAME, host.name);
        aliases(&mut flat, host.aliases);
        let addresses = all(host.addresses).into_iter();
        let addresses = addresses.map(|address| (&*address)[..host.length as usize].to_vec());
        flat.list(24, &addresses.collect::<Vec<_>>());
    }
    flat
}

unsafe fn flat_service(service: *const ServiceEntry) -> Flat {
    let mut flat = Flat::new(size_of::<ServiceEntry>());
    // SAFETY: igual.
    unsafe {
        let service = &*service;
        flat.put(24, &service.port);
        flat.text(NAME, service.name);
        aliases(&mut flat, service.aliases);
        flat.text(16, service.protocol);
    }
    flat
}

unsafe fn flat_protocol(protocol: *const ProtocolEntry) -> Flat {
    let mut flat = Flat::new(size_of::<ProtocolEntry>());
    // SAFETY: igual.
    unsafe {
        let protocol = &*protocol;
        flat.put(16, &protocol.number.to_le_bytes());
        flat.text(NAME, protocol.name);
        aliases(&mut flat, protocol.aliases);
    }
    flat
}

/// Copia la respuesta y manda el aviso, que lleva el número de la consulta. La mitad alta del
/// otro dato es el error y la baja, lo que ocupa.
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
        // SAFETY: la respuesta es de ahora; el destino lo garantiza quien llama.
        false => unsafe { flatten(answer).finish(target, size) },
    };
    let id = NEXT.fetch_add(1, Relaxed).max(1) as u64;
    let detail = (code as u32 as u64) << 16 | length.min(0xFFFF) as u64;
    // SAFETY: es `PostMessageW`.
    unsafe { post(window, message, id, detail) };
    id
}

macro_rules! notified {
    ($($name:ident = $ask:path, $flatten:ident, ($($arg:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            window: u64,
            message: u32,
            $($arg: $kind,)*
            target: *mut u8,
            size: i32,
        ) -> u64 {
            // SAFETY: lo garantiza quien llama.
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

/// Cuando se puede pedir, ya se ha contestado.
pub extern "system" fn WSACancelAsyncRequest(_request: u64) -> i32 {
    const ALREADY: i32 = 10037;
    finish(Err(ALREADY))
}

/// Las esperas no atienden a las ventanas mientras tanto, y Windows ya tampoco deja cambiarlo.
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
    WSAUnhookBlockingHook WSACancelBlockingCall
    WSANSPIoctl WSAProviderConfigChange ProcessSocketNotifications SetAddrInfoExA SetAddrInfoExW
    WSAInstallServiceClassA WSAInstallServiceClassW WSARemoveServiceClass
    WSAAdvertiseProvider WSAUnadvertiseProvider WSAProviderCompleteAsyncCall
    WPUCompleteOverlappedRequest
}

pub extern "system" fn WSAIsBlocking() -> i32 {
    0
}

// --- Conectar por nombre ---

/// Prueba una dirección tras otra hasta que alguna contesta.
unsafe fn connect_any(
    socket: u64,
    addresses: &[(*const Address, i32)],
    own: (*mut i32, *mut Address),
    other: (*mut i32, *mut Address),
) -> Result {
    let mut result = Err(error::HOST_NOT_FOUND);
    for (address, length) in addresses {
        // SAFETY: lo garantiza quien llama.
        if unsafe { socket::connect(socket, *address, *length) } == 0 {
            result = Ok(());
            break;
        }
        result = Err(WSAGetLastError());
    }
    result?;
    // SAFETY: lo garantiza quien llama.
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
    /// Las de IPv4, también, escritas como de IPv6.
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
        // SAFETY: es la lista que acaba de dar, y se suelta después de usarla.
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

/// Un `BOOL`, con el error anotado.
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
    // SAFETY: lo garantiza quien llama.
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
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let count = (*list).count.max(0) as usize;
        let first = (&raw const (*list).first).cast::<Place>();
        let places = (0..count).map(|at| *first.add(at));
        let addresses: Vec<_> = places.map(|place| (place.address, place.length)).collect();
        let (own, other) = ((own_length, own), (other_length, other));
        success(connect_any(socket, &addresses, own, other))
    }
}

/// Los datos de despedida solo los tienen otros protocolos.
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

/// Unirse a una conexión de varios, que ningún protocolo de aquí tiene.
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
        /// Las clases de servicio no se apuntan en ningún sitio.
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

// --- Otros proveedores: los instala el administrador, y aquí no hay ninguno ---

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
        /// Devuelve el error en vez de anotarlo.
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
        /// El error va en el último parámetro.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: u64,)* code: *mut i32) -> i32 {
            // SAFETY: lo garantiza quien llama.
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
    // Los de 32 bits, que no hay, y lo que nadie ha apuntado.
    INVALID:
        WSCGetProviderInfo(_a _b _c _d _e) WSCGetProviderInfo32(_a _b _c _d _e)
        WSCGetApplicationCategory(_a _b _c _d _e) WSCGetProviderPath32(_a _b _c);
}

/// Ninguno de 32 bits.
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

/// Solo está el de Internet, que no se quita.
#[unsafe(no_mangle)]
pub extern "system" fn WSCEnableNSProvider(_provider: u64, enable: i32) -> i32 {
    match enable {
        0 => finish(Err(error::NO_RECOVERY)),
        _ => 0,
    }
}
