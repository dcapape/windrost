//! El resto de `wininet`: formas que faltaban, y lo que era del Explorador de Internet (páginas
//! guardadas, sitios con sus propias galletas, módem), que no hay.

use super::options::{InternetCreateUrlW, cookies_for, set_cookie};
use super::requests::InternetWriteFile;
use super::{error, finish};
use crate::lazy::lazy;
use crate::text::{put, same, terminated, units, wide};
use crate::words::from_narrow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const NOT_FOUND: u32 = 1168;

macro_rules! refusals {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err($error));
            0
        }
    )*)* };
}

refusals! {
    error::FILE_NOT_FOUND => {
        DeleteUrlCacheContainerA DeleteUrlCacheContainerW GetUrlCacheEntryBinaryBlob
        GetUrlCacheGroupAttributeA GetUrlCacheGroupAttributeW LoadUrlCacheContent
        ReadUrlCacheEntryStream ReadUrlCacheEntryStreamEx RetrieveUrlCacheEntryStreamA
        RetrieveUrlCacheEntryStreamW SetUrlCacheEntryGroup SetUrlCacheEntryGroupA
        SetUrlCacheGroupAttributeA SetUrlCacheGroupAttributeW UnlockUrlCacheEntryStream
        UrlCacheCheckEntriesExist
    }
    error::NO_MORE_ITEMS => {
        FindFirstUrlCacheContainerA FindFirstUrlCacheContainerW FindNextUrlCacheContainerA
        FindNextUrlCacheContainerW FindNextUrlCacheEntryExA InternetEnumPerSiteCookieDecisionA
        InternetEnumPerSiteCookieDecisionW
    }
    error::INCORRECT_HANDLE_TYPE => {
        FtpGetFileEx FtpPutFileEx GopherGetLocatorTypeA GopherGetLocatorTypeW
    }
    error::NOT_SUPPORTED => {
        CreateMD5SSOHash CreateUrlCacheContainerA CreateUrlCacheContainerW CreateUrlCacheEntryExW
        ExportCookieFileA ExportCookieFileW GetUrlCacheHeaderData HttpCheckDavComplianceA
        HttpCheckDavComplianceW HttpWebSocketClose HttpWebSocketCompleteUpgrade
        HttpWebSocketQueryCloseStatus HttpWebSocketReceive HttpWebSocketSend HttpWebSocketShutdown
        ImportCookieFileA ImportCookieFileW IncrementUrlCacheHeaderData
        InternetGetSecurityInfoByURL InternetGetSecurityInfoByURLA InternetGetSecurityInfoByURLW
        InternetInitializeAutoProxyDll InternetSetDialState InternetSetDialStateA
        InternetSetDialStateW InternetSetPerSiteCookieDecisionA InternetSetPerSiteCookieDecisionW
        InternetShowSecurityInfoByURL InternetShowSecurityInfoByURLA InternetShowSecurityInfoByURLW
        ParseX509EncodedCertificateForListBoxEntry PerformOperationOverUrlCacheA
        ReadGuidsForConnectedNetworks RegisterUrlCacheNotification SetUrlCacheConfigInfoA
        SetUrlCacheConfigInfoW SetUrlCacheHeaderData UpdateUrlCacheContentPath
        FindP3PPolicySymbol InternalInternetGetCookie ShowClientAuthCerts ShowSecurityInfo
        ShowX509EncodedCertificate ResumeSuspendedDownload
    }
    // Sin red que marcar, y sin perfiles.
    0 => { DoConnectoidsExist IsProfilesEnabled }
}

/// Las que dan el error ellas mismas.
macro_rules! errors {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )*)* };
}

errors! {
    error::NOT_SUPPORTED => {
        AppCacheCheckManifest AppCacheCreateAndCommitFile AppCacheDeleteGroup AppCacheDeleteIEGroup
        AppCacheDuplicateHandle AppCacheFinalize AppCacheFreeIESpace AppCacheFreeSpace
        AppCacheGetDownloadList AppCacheGetFallbackUrl AppCacheGetGroupList AppCacheGetIEGroupList
        AppCacheGetInfo AppCacheGetManifestUrl AppCacheLookup CommitUrlCacheEntryBinaryBlob
        HttpDuplicateDependencyHandle HttpGetServerCredentials HttpOpenDependencyHandle
        HttpPushClose HttpPushEnable HttpPushWait InternetDial InternetDialA InternetDialW
        InternetFortezzaCommand InternetHangUp InternetQueryFortezzaStatus
        PrivacyGetZonePreferenceW PrivacySetZonePreferenceW UrlCacheContainerSetEntryMaximumAge
        UrlCacheCreateContainer UrlCacheGetContentPaths UrlCacheSetGlobalLimit
        UrlCacheUpdateEntryExtraData
    }
    error::FILE_NOT_FOUND => {
        UrlCacheFindFirstEntry UrlCacheGetEntryInfo UrlCacheReadEntryStream
        UrlCacheRetrieveEntryFile UrlCacheRetrieveEntryStream
    }
    error::NO_MORE_ITEMS => { UrlCacheFindNextEntry }
    // No hay nada guardado que quitar, ni zonas que confirmar.
    0 => {
        DeleteWpadCacheForNetworks UrlCacheFreeGlobalSpace UrlCacheReloadSettings UrlCacheServer
        InternetConfirmZoneCrossing InternetConfirmZoneCrossingA InternetConfirmZoneCrossingW
    }
}

macro_rules! accepted {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Ok(()))
        }
    )* };
}

accepted! {
    DeleteIE3Cache FreeUrlCacheSpaceA FreeUrlCacheSpaceW InternetClearAllPerSiteCookieDecisions
    InternetGoOnline InternetGoOnlineA RunOnceUrlCache
}

macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() {}
    )* };
}

nothing! {
    AppCacheCloseHandle AppCacheFreeDownloadList AppCacheFreeGroupList HttpCloseDependencyHandle
    HttpIndicatePageLoadComplete UrlCacheCloseEntryHandle UrlCacheFreeEntryInfo
}

// --- Formas que faltaban ---

/// `URL_COMPONENTSA` es como la otra: solo cambian los textos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetCreateUrlA(
    parts: *const [u64; 13],
    flags: u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    if parts.is_null() || size.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: lo garantiza quien llama, aquí y en las demás.
    unsafe {
        let mut parts = parts.read();
        let mut texts: Vec<Vec<u16>> = Vec::new();
        // El tamaño, y seis textos con su longitud y otro número.
        for at in (1..13).step_by(2) {
            let (text, length) = (parts[at] as *const u8, parts[at + 1] as u32 as usize);
            if text.is_null() {
                continue;
            }
            let text = match length {
                0 => from_narrow(text),
                _ => wide(&String::from_utf8_lossy(core::slice::from_raw_parts(
                    text, length,
                ))),
            };
            parts[at + 1] = parts[at + 1] >> 32 << 32 | text.len() as u64;
            texts.push(terminated(&text));
            parts[at] = texts[texts.len() - 1].as_ptr() as u64;
        }
        let mut url = alloc::vec![0u16; 0x1000];
        let mut count = url.len() as u32;
        let place = url.as_mut_ptr();
        if InternetCreateUrlW((&raw const parts).cast(), flags, place, &mut count) == 0 {
            return 0;
        }
        let url = String::from_utf16_lossy(units(url.as_ptr()));
        let room = *size as usize;
        if target.is_null() || room <= url.len() {
            *size = url.len() as u32 + 1;
            return finish(Err(error::INSUFFICIENT_BUFFER));
        }
        target.copy_from_nonoverlapping(url.as_ptr(), url.len());
        target.add(url.len()).write(0);
        *size = url.len() as u32;
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetOptionExA(
    handle: u64,
    what: u32,
    data: *const u8,
    size: u32,
    _flags: u32,
) -> i32 {
    unsafe { super::options::InternetSetOptionA(handle, what, data, size) }
}

/// `INTERNET_BUFFERS`, hasta los datos.
#[repr(C)]
pub struct Buffers {
    size: u32,
    next: *const Buffers,
    headers: *const u8,
    headers_size: u32,
    headers_total: u32,
    data: *const u8,
    data_size: u32,
}

/// Varios trozos, uno detrás de otro.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetWriteFileExW(
    request: u64,
    mut buffers: *const Buffers,
    _flags: u32,
    _context: u64,
) -> i32 {
    unsafe {
        while let Some(buffer) = buffers.as_ref() {
            let mut done = 0;
            if InternetWriteFile(request, buffer.data, buffer.data_size, &mut done) == 0 {
                return 0;
            }
            buffers = buffer.next;
        }
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetWriteFileExA(
    request: u64,
    buffers: *const Buffers,
    flags: u32,
    context: u64,
) -> i32 {
    unsafe { InternetWriteFileExW(request, buffers, flags, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetConnectedStateEx(
    flags: *mut u32,
    name: *mut u8,
    size: u32,
    reserved: u32,
) -> i32 {
    unsafe { super::narrow::InternetGetConnectedStateExA(flags, name, size, reserved) }
}

/// Lo bajado no va a un archivo: no hay nada que se pueda borrar mientras se usa.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetLockRequestFile(_request: u64, lock: *mut u64) -> i32 {
    if lock.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    unsafe { *lock = 1 };
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetUnlockRequestFile(_lock: u64) -> i32 {
    finish(Ok(()))
}

/// Una dirección tal como llega por la red, relativa a otra.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetConvertUrlFromWireToWideChar(
    url: *const u8,
    size: u32,
    base: *const u16,
    _host_page: u32,
    _path_page: u32,
    _encodes_extra: i32,
    _extra_page: u32,
    target: *mut *mut u16,
) -> u32 {
    if url.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe {
        let text = core::slice::from_raw_parts(url, size as usize);
        let url = terminated(&wide(&String::from_utf8_lossy(text)));
        let mut whole = alloc::vec![0u16; 0x1000];
        let mut count = whole.len() as u32;
        let status = match base.is_null() {
            true => -1,
            false => {
                let place = whole.as_mut_ptr();
                crate::address::UrlCombineW(base, url.as_ptr(), place, &mut count, 0)
            }
        };
        let found = if status < 0 {
            url.as_ptr()
        } else {
            whole.as_ptr()
        };
        match crate::SHStrDupW(found, target) {
            0 => 0,
            _ => error::NOT_ENOUGH_MEMORY,
        }
    }
}

// --- Nombres ---

unsafe fn name(text: &str, target: *mut u16, size: *mut u32) -> i32 {
    unsafe {
        let text = wide(text);
        let room = core::mem::replace(&mut *size, text.len() as u32);
        if target.is_null() || (room as usize) <= text.len() {
            *size += 1;
            return finish(Err(error::INSUFFICIENT_BUFFER));
        }
        put(target, &text);
    }
    finish(Ok(()))
}

unsafe fn narrow_name(text: &str, target: *mut u8, size: *mut u32) -> i32 {
    unsafe {
        let room = core::mem::replace(&mut *size, text.len() as u32);
        if target.is_null() || (room as usize) <= text.len() {
            *size += 1;
            return finish(Err(error::INSUFFICIENT_BUFFER));
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        target.add(text.len()).write(0);
    }
    finish(Ok(()))
}

/// Los números de `ALG_ID`.
fn algorithm(id: u32) -> Option<&'static str> {
    Some(match id {
        0x8003 => "MD5",
        0x8004 => "SHA",
        0x800C => "SHA-256",
        0x800D => "SHA-384",
        0x800E => "SHA-512",
        0x6601 => "DES",
        0x6602 => "RC2",
        0x6603 => "3DES",
        0x660E => "AES 128",
        0x6610 => "AES 256",
        0x6801 => "RC4",
        0xA400 => "RSA",
        0x2400 => "RSA",
        0xAA01 | 0xAA02 => "Diffie-Hellman",
        0xAE06 => "ECDH_Ephemeral",
        _ => return None,
    })
}

/// Los de `SP_PROT_*`: el del servidor y el del cliente.
fn protocol(id: u32) -> Option<&'static str> {
    Some(match id {
        0x4 | 0x8 => "SSL 2.0",
        0x10 | 0x20 => "SSL 3.0",
        0x40 | 0x80 => "TLS 1.0",
        0x100 | 0x200 => "TLS 1.1",
        0x400 | 0x800 => "TLS 1.2",
        0x1000 | 0x2000 => "TLS 1.3",
        _ => return None,
    })
}

macro_rules! names {
    ($($name:ident = $of:ident, $give:ident, $unit:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            id: u32,
            target: *mut $unit,
            size: *mut u32,
            _reserved: u32,
        ) -> i32 {
            match $of(id) {
                Some(text) if !size.is_null() => unsafe { $give(text, target, size) },
                _ => finish(Err(error::INVALID_PARAMETER)),
            }
        }
    )* };
}

names! {
    InternetAlgIdToStringA = algorithm, narrow_name, u8;
    InternetAlgIdToStringW = algorithm, name, u16;
    InternetSecurityProtocolToStringA = protocol, narrow_name, u8;
    InternetSecurityProtocolToStringW = protocol, name, u16;
}

// --- Galletas ---

/// `INTERNET_COOKIE2`.
#[repr(C)]
pub struct Cookie {
    name: *mut u16,
    value: *mut u16,
    domain: *mut u16,
    path: *mut u16,
    flags: u32,
    expires: [u32; 2],
    has_end: i32,
}

lazy! { c"combase.dll":
    fn CoTaskMemAlloc(size: usize) -> *mut Cookie;
    fn CoTaskMemFree(block: u64) -> i32;
}

/// Las que se mandarían a esa dirección, con su nombre y su valor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetCookieEx2(
    url: *const u16,
    wanted: *const u16,
    flags: u32,
    target: *mut *mut Cookie,
    count: *mut u32,
) -> u32 {
    const HIDDEN: u32 = 0x2000;
    if url.is_null() || target.is_null() || count.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe {
        (*target, *count) = (ptr::null_mut(), 0);
        let all = match cookies_for(units(url), flags & HIDDEN != 0) {
            Ok(all) => all,
            Err(error::NO_MORE_ITEMS) => return 0,
            Err(error) => return error,
        };
        let wanted = units(wanted);
        let each = all
            .split("; ")
            .map(|one| one.split_once('=').unwrap_or(("", one)));
        let found: Vec<_> = each
            .filter(|(name, _)| wanted.is_empty() || same(&wide(name), wanted))
            .collect();
        if found.is_empty() {
            return 0;
        }
        let list = CoTaskMemAlloc(found.len() * size_of::<Cookie>());
        if list.is_null() {
            return error::NOT_ENOUGH_MEMORY;
        }
        for (at, (name, value)) in found.iter().enumerate() {
            let mut cookie = Cookie {
                name: ptr::null_mut(),
                value: ptr::null_mut(),
                domain: ptr::null_mut(),
                path: ptr::null_mut(),
                flags: 0,
                expires: [0; 2],
                has_end: 0,
            };
            crate::SHStrDupW(terminated(&wide(name)).as_ptr(), &mut cookie.name);
            crate::SHStrDupW(terminated(&wide(value)).as_ptr(), &mut cookie.value);
            list.add(at).write(cookie);
        }
        (*target, *count) = (list, found.len() as u32);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetFreeCookies(list: *mut Cookie, count: u32) {
    if list.is_null() {
        return;
    }
    unsafe {
        for at in 0..count as usize {
            let cookie = &*list.add(at);
            for text in [cookie.name, cookie.value, cookie.domain, cookie.path] {
                CoTaskMemFree(text as u64);
            }
        }
        CoTaskMemFree(list as u64);
    }
}

/// Lo que ha pasado con ella: aceptada o rechazada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetSetCookieEx2(
    url: *const u16,
    cookie: *const Cookie,
    _policy: *const u16,
    _flags: u32,
    state: *mut u32,
) -> u32 {
    const ACCEPTED: u32 = 1;
    const REJECTED: u32 = 5;
    const SECURE: u32 = 1;
    const HIDDEN: u32 = 0x2000;
    if url.is_null() || state.is_null() {
        return error::INVALID_PARAMETER;
    }
    let result = unsafe {
        let Some(cookie) = cookie.as_ref() else {
            return error::INVALID_PARAMETER;
        };
        let text = |text: *const u16| String::from_utf16_lossy(units(text));
        let mut data = text(cookie.value);
        for (name, value) in [("domain", cookie.domain), ("path", cookie.path)] {
            if !value.is_null() {
                data += &alloc::format!("; {name}={}", text(value));
            }
        }
        if cookie.has_end != 0 {
            let time = (cookie.expires[1] as u64) << 32 | cookie.expires[0] as u64;
            let left = time.saturating_sub(super::dates::now()) / 10_000_000;
            data += &alloc::format!("; max-age={left}");
        }
        if cookie.flags & SECURE != 0 {
            data += "; secure";
        }
        if cookie.flags & HIDDEN != 0 {
            data += "; httponly";
        }
        set_cookie(units(url), &text(cookie.name), &data)
    };
    unsafe { *state = if result.is_ok() { ACCEPTED } else { REJECTED } };
    result.err().unwrap_or(0)
}

/// Un dominio entero, y no `com`: que sea el del sitio o uno de los de arriba con un punto.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDomainLegalCookieDomainW(
    domain: *const u16,
    host: *const u16,
) -> i32 {
    unsafe {
        let text = |text: *const u16| String::from_utf16_lossy(units(text)).to_ascii_lowercase();
        let (domain, host) = (text(domain), text(host));
        let domain = domain.trim_start_matches('.');
        let ends = host.strip_suffix(domain);
        let is_inside = ends.is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        let is_legal = domain.contains('.') && is_inside;
        finish(if is_legal {
            Ok(())
        } else {
            Err(error::INVALID_PARAMETER)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsDomainLegalCookieDomainA(
    domain: *const u8,
    host: *const u8,
) -> i32 {
    unsafe {
        let (domain, host) = (from_narrow(domain), from_narrow(host));
        let (domain, host) = (terminated(&domain), terminated(&host));
        IsDomainLegalCookieDomainW(domain.as_ptr(), host.as_ptr())
    }
}

/// Lo decidido para un sitio: nada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetPerSiteCookieDecisionW(
    _host: *const u16,
    decision: *mut u32,
) -> i32 {
    unsafe {
        if !decision.is_null() {
            *decision = 0;
        }
    }
    finish(Err(NOT_FOUND))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetPerSiteCookieDecisionA(
    _host: *const u8,
    decision: *mut u32,
) -> i32 {
    unsafe { InternetGetPerSiteCookieDecisionW(ptr::null(), decision) }
}

// --- El servidor intermedio ---

/// Siempre directo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetProxyForUrl(
    _session: u64,
    _url: *const u16,
    list: *mut [u64; 2],
) -> u32 {
    unsafe {
        if list.is_null() {
            return error::INVALID_PARAMETER;
        }
        *list = [0; 2];
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetFreeProxyInfoList(_list: *mut [u64; 2]) {}

#[unsafe(no_mangle)]
pub extern "system" fn IsHostInProxyBypassList(_scheme: i32, _host: *const u8, _size: u32) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HttpIsHostHstsEnabled(_url: *const u16, is_it: *mut i32) -> u32 {
    unsafe {
        if is_it.is_null() {
            return error::INVALID_PARAMETER;
        }
        *is_it = 0;
    }
    0
}

// --- Páginas guardadas ---

/// La que no está, está caducada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsUrlCacheEntryExpiredW(
    _url: *const u16,
    _flags: u32,
    changed: *mut u64,
) -> i32 {
    unsafe {
        if !changed.is_null() {
            changed.write_unaligned(0);
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsUrlCacheEntryExpiredA(
    _url: *const u8,
    flags: u32,
    changed: *mut u64,
) -> i32 {
    unsafe { IsUrlCacheEntryExpiredW(ptr::null(), flags, changed) }
}

/// Lo que ocupan y lo que pueden ocupar: nada.
macro_rules! zero {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_which: u32, target: *mut u64) -> u32 {
            unsafe { *target = 0 };
            0
        }
    )* };
}
zero!(UrlCacheGetGlobalCacheSize UrlCacheGetGlobalLimit);

/// Con la cuota a cero: no se guarda nada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUrlCacheConfigInfoW(
    info: *mut u32,
    _size: *const u32,
    _fields: u32,
) -> i32 {
    /// El tamaño, y detrás cinco números hasta cuántas carpetas hay.
    const FIELDS: usize = 7;
    unsafe {
        if info.is_null() {
            return finish(Err(error::INVALID_PARAMETER));
        }
        info.add(1).write_bytes(0, FIELDS - 1);
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUrlCacheConfigInfoA(
    info: *mut u32,
    size: *const u32,
    fields: u32,
) -> i32 {
    unsafe { GetUrlCacheConfigInfoW(info, size, fields) }
}

/// Lo que ocupa un trozo del disco, lo libre y el total.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskInfoA(
    path: *const u8,
    cluster: *mut u32,
    available: *mut u64,
    total: *mut u64,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceW(
            root: *const u16,
            sectors: *mut u32,
            bytes: *mut u32,
            free: *mut u32,
            all: *mut u32,
        ) -> i32;
    }
    unsafe {
        let path = terminated(&from_narrow(path));
        let (mut sectors, mut bytes, mut free, mut all) = (0, 0, 0, 0);
        let done = GetDiskFreeSpaceW(path.as_ptr(), &mut sectors, &mut bytes, &mut free, &mut all);
        let size = sectors * bytes;
        if !cluster.is_null() {
            *cluster = size;
        }
        for (place, count) in [(available, free), (total, all)] {
            if !place.is_null() {
                *place = size as u64 * count as u64;
            }
        }
        done
    }
}
