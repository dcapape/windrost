//! `urlmon.dll`: downloading a file with a single call, and Internet addresses as objects (`IUri`).
//! The rest belonged to Internet Explorer: active pages, security zones and controls that installed
//! themselves, which do not exist here.

use crate::lazy::lazy;
use crate::object::{Object, Table, add_reference, method, query, release};
use crate::text::*;
use crate::wininet::error;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use core::arch::global_asm;
use core::ptr;

// In Windows `urlmon.dll` has these too. They are in `combase.dll`, and the export table forwards
// to it.
global_asm!(
    ".section .drectve,\"yn\"",
    ".ascii \" -export:CreateFormatEnumerator=combase.CreateFormatEnumerator\"",
    ".ascii \" -export:CoInstall=combase.CoInstall\"",
    ".text",
);

const E_ABORT: i32 = 0x8000_4004_u32 as i32;
const NOT_ENOUGH_ROOM: i32 = 0x8000_4003_u32 as i32;
/// Its own errors (`INET_E_*`).
const INVALID_URL: i32 = 0x800C_0002_u32 as i32;
const CANNOT_CONNECT: i32 = 0x800C_0004_u32 as i32;
const RESOURCE_NOT_FOUND: i32 = 0x800C_0005_u32 as i32;
const OBJECT_NOT_FOUND: i32 = 0x800C_0006_u32 as i32;
const DOWNLOAD_FAILURE: i32 = 0x800C_0008_u32 as i32;
const TIMED_OUT: i32 = 0x800C_000B_u32 as i32;
const SECURITY_PROBLEM: i32 = 0x800C_000E_u32 as i32;
const DEFAULT_ACTION: i32 = 0x800C_0011_u32 as i32;

/// How Internet Explorer programs introduce themselves to servers.
const AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; Trident/7.0; rv:11.0) like Gecko";

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    E_NOTIMPL => i32 {
        CoGetClassObjectFromURL CoInternetCreateSecurityManager CoInternetCreateZoneManager
        CoInternetGetProtocolFlags CreateAsyncBindCtx CreateAsyncBindCtxEx CreateIUriBuilder
        CreateURLMoniker CreateURLMonikerEx CreateURLMonikerEx2 FaultInIEFeature FindMediaType
        FindMediaTypeClass GetComponentIDFromCLSSPEC GetSoftwareUpdateInfo
        HlinkSimpleNavigateToMoniker HlinkNavigateMoniker MkParseDisplayNameEx
        RegisterBindStatusCallback RegisterFormatEnumerator RegisterMediaTypeClass
        RegisterMediaTypes RevokeBindStatusCallback RevokeFormatEnumerator
        SetAccessForIEAppContainer SetSoftwareUpdateAdvertisementState URLOpenPullStreamA
        URLOpenPullStreamW
    }
    // There is no Internet Explorer window to move.
    E_FAIL => i32 { HlinkGoBack HlinkGoForward }
    // None of the Internet Explorer options is set, and none gets set.
    S_FALSE => i32 {
        CoInternetIsFeatureEnabled CoInternetIsFeatureEnabledForIUri
        CoInternetIsFeatureEnabledForUrl CoInternetIsFeatureZoneElevationEnabled IsAsyncMoniker
    }
    S_OK => i32 { CoInternetSetFeatureEnabled }
    0 => u64 { IEGetUserPrivateNamespaceName IsLoggingEnabledA IsLoggingEnabledW WriteHitLogging }
    0x8004_0154_u32 as i32 => i32 { GetClassURL GetClassFileOrMime CompatFlagsFromClsid }
}

// --- Bajar ---

/// What it is doing, for `IBindStatusCallback::OnProgress`.
mod step {
    pub const CONNECTING: u32 = 2;
    pub const BEGIN: u32 = 4;
    pub const DATA: u32 = 5;
    pub const END: u32 = 6;
}

/// The program's object that watches the progress. There may be none.
#[derive(Clone, Copy)]
struct Watcher(u64);

impl Watcher {
    /// `false` if it wants to stop.
    fn tell(self, done: usize, all: usize, step: u32, text: &[u16]) -> bool {
        type Progress = unsafe extern "system" fn(u64, u32, u32, u32, *const u16) -> i32;
        /// After `IUnknown`, the fourth.
        const ON_PROGRESS: usize = 6;
        if self.0 == 0 {
            return true;
        }
        let text = terminated(text);
        // SAFETY: guaranteed by the caller.
        let status = unsafe {
            let tell = method::<Progress>(self.0, ON_PROGRESS);
            tell(self.0, done as u32, all as u32, step, text.as_ptr())
        };
        status != E_ABORT
    }
}

fn status_of(error: u32) -> i32 {
    match error {
        error::NAME_NOT_RESOLVED => RESOURCE_NOT_FOUND,
        error::CANNOT_CONNECT | error::CONNECTION_ABORTED => CANNOT_CONNECT,
        error::TIMEOUT => TIMED_OUT,
        error::CERTIFICATE_DATE | error::CERTIFICATE_NAME => SECURITY_PROBLEM,
        error::CERTIFICATE_AUTHORITY | error::SECURITY_CHANNEL => SECURITY_PROBLEM,
        12005 | 12006 => INVALID_URL,
        _ => DOWNLOAD_FAILURE,
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetLastError() -> u32;
    fn GetTempFileNameW(
        folder: *const u16,
        prefix: *const u16,
        number: u32,
        target: *mut u16,
    ) -> u32;
    fn GetTempPathW(size: u32, target: *mut u16) -> u32;
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

/// A file or something from the Internet, which closes itself.
enum Opened {
    File(u64),
    Request(u64, u64),
}

impl Drop for Opened {
    fn drop(&mut self) {
        match *self {
            // SAFETY: it was opened by `open`.
            Self::File(file) => unsafe { _ = CloseHandle(file) },
            Self::Request(session, request) => {
                crate::wininet::InternetCloseHandle(request);
                crate::wininet::InternetCloseHandle(session);
            }
        }
    }
}

impl Opened {
    /// Opens an address, and says its size if known.
    fn new(url: &[u16]) -> Result<(Self, usize), i32> {
        const SKIP_CACHE: u32 = 0x8400_0000;
        const HAS_NUMBER: u32 = 0x2000_0000;
        const STATUS: u32 = 19;
        const LENGTH: u32 = 5;
        let url = terminated(url);
        // SAFETY: the texts end in a null and the available room is stated.
        unsafe {
            if starts_with(&url, "file:") {
                return Self::file(&url);
            }
            let agent = terminated(&wide(AGENT));
            let none = ptr::null();
            let session = crate::wininet::InternetOpenW(agent.as_ptr(), 0, none, none, 0);
            let address = url.as_ptr();
            let request =
                crate::wininet::InternetOpenUrlW(session, address, none, 0, SKIP_CACHE, 0);
            let error = GetLastError();
            let opened = Self::Request(session, request);
            if request == 0 {
                return Err(status_of(error));
            }
            let ask = |what: u32| {
                let (mut number, mut size) = (0u32, 4);
                let place = (&raw mut number).cast();
                let what = what | HAS_NUMBER;
                let none = ptr::null_mut();
                let done = crate::wininet::HttpQueryInfoW(request, what, place, &mut size, none);
                if done != 0 { number } else { 0 }
            };
            match ask(STATUS) {
                404 | 410 => Err(OBJECT_NOT_FOUND),
                400.. => Err(DOWNLOAD_FAILURE),
                _ => Ok((opened, ask(LENGTH) as usize)),
            }
        }
    }

    unsafe fn file(url: &[u16]) -> Result<(Self, usize), i32> {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
        }
        const READ: u32 = 0x8000_0000;
        const SHARE: u32 = 7;
        const OPEN_EXISTING: u32 = 3;
        let mut path = [0u16; MAX_PATH];
        let mut size = path.len() as u32;
        // SAFETY: the caller guarantees it.
        unsafe {
            let place = path.as_mut_ptr();
            if crate::routes::PathCreateFromUrlW(url.as_ptr(), place, &mut size, 0) < 0 {
                return Err(INVALID_URL);
            }
            let file = CreateFileW(path.as_ptr(), READ, SHARE, 0, OPEN_EXISTING, 0, 0);
            if file == u64::MAX {
                return Err(OBJECT_NOT_FOUND);
            }
            let mut length = 0;
            GetFileSizeEx(file, &mut length);
            Ok((Self::File(file), length as usize))
        }
    }

    fn read(&self, block: &mut [u8]) -> Result<usize, i32> {
        let mut done = 0;
        let (place, size) = (block.as_mut_ptr(), block.len() as u32);
        // SAFETY: the available room is stated.
        let is_done = unsafe {
            match *self {
                Self::File(file) => ReadFile(file, place, size, &mut done, 0),
                Self::Request(_, request) => {
                    crate::wininet::InternetReadFile(request, place, size, &mut done)
                }
            }
        };
        match is_done {
            // SAFETY: it has no requirements.
            0 => Err(status_of(unsafe { GetLastError() })),
            _ => Ok(done as usize),
        }
    }
}

/// Downloads an address in chunks. `keep` says whether each one could be stored.
fn fetch(url: &[u16], watcher: Watcher, mut keep: impl FnMut(&[u8]) -> bool) -> Result<(), i32> {
    let mut block = alloc::vec![0u8; 0x1_0000];
    let stop = |goes_on: bool| if goes_on { Ok(()) } else { Err(E_ABORT) };
    stop(watcher.tell(0, 0, step::CONNECTING, url))?;
    let (opened, size) = Opened::new(url)?;
    stop(watcher.tell(0, size, step::BEGIN, url))?;
    let mut done = 0;
    loop {
        let count = opened.read(&mut block)?;
        if count == 0 {
            break;
        }
        if !keep(&block[..count]) {
            return Err(DOWNLOAD_FAILURE);
        }
        done += count;
        stop(watcher.tell(done, size.max(done), step::DATA, url))?;
    }
    if done < size {
        return Err(DOWNLOAD_FAILURE);
    }
    stop(watcher.tell(done, done, step::END, url))
}

/// An address without a protocol is a path.
fn address(text: &[u16]) -> Vec<u16> {
    let is_path = text.get(1) == Some(&COLON) || text.starts_with(&[BACKSLASH; 2]);
    if is_path {
        [&wide("file:"), text].concat()
    } else {
        text.to_vec()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLDownloadToFileW(
    _control: u64,
    url: *const u16,
    path: *const u16,
    _reserved: u32,
    callback: u64,
) -> i32 {
    const WRITE: u32 = 0x4000_0000;
    const ALWAYS_NEW: u32 = 2;
    if url.is_null() || path.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it. The file belongs to this function.
    unsafe {
        // It is created when the first data arrives: if it fails earlier, no empty one is left.
        let mut file = 0;
        let open = || CreateFileW(path, WRITE, 0, 0, ALWAYS_NEW, 0, 0);
        let result = fetch(&address(units(url)), Watcher(callback), |data| {
            if file == 0 {
                file = open();
            }
            let mut done = 0;
            let size = data.len() as u32;
            file != u64::MAX
                && WriteFile(file, data.as_ptr(), size, &mut done, 0) != 0
                && done == size
        });
        if file == 0 && result.is_ok() {
            file = open();
        }
        if file != 0 && file != u64::MAX {
            CloseHandle(file);
            if result.is_err() {
                DeleteFileW(path);
            }
        }
        match result {
            Ok(()) if file == u64::MAX => DOWNLOAD_FAILURE,
            Ok(()) => S_OK,
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLDownloadToFileA(
    control: u64,
    url: *const u8,
    path: *const u8,
    reserved: u32,
    callback: u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let (url, path) = (crate::narrow::given(url), crate::narrow::given(path));
        let (url, path) = (crate::narrow::pointer(&url), crate::narrow::pointer(&path));
        URLDownloadToFileW(control, url, path, reserved, callback)
    }
}

/// To a temporary file, and says which one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLDownloadToCacheFileW(
    control: u64,
    url: *const u16,
    target: *mut u16,
    size: u32,
    reserved: u32,
    callback: u64,
) -> i32 {
    if url.is_null() || target.is_null() || size == 0 {
        return E_INVALIDARG;
    }
    let (mut folder, mut path) = ([0u16; MAX_PATH], [0u16; MAX_PATH]);
    let prefix = terminated(&wide("url"));
    // SAFETY: there is room for a path; the caller guarantees the rest.
    unsafe {
        GetTempPathW(MAX_PATH as u32, folder.as_mut_ptr());
        if GetTempFileNameW(folder.as_ptr(), prefix.as_ptr(), 0, path.as_mut_ptr()) == 0 {
            return E_FAIL;
        }
        let made = units(path.as_ptr());
        if made.len() >= size as usize {
            DeleteFileW(path.as_ptr());
            return E_INVALIDARG;
        }
        let status = URLDownloadToFileW(control, url, path.as_ptr(), reserved, callback);
        match status {
            S_OK => put(target, made),
            _ => _ = DeleteFileW(path.as_ptr()),
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLDownloadToCacheFileA(
    control: u64,
    url: *const u8,
    target: *mut u8,
    size: u32,
    reserved: u32,
    callback: u64,
) -> i32 {
    let mut path = [0u16; MAX_PATH];
    // SAFETY: igual.
    unsafe {
        let url = crate::narrow::given(url);
        let (url, place) = (crate::narrow::pointer(&url), path.as_mut_ptr());
        let room = path.len() as u32;
        let status = URLDownloadToCacheFileW(control, url, place, room, reserved, callback);
        let path = units(path.as_ptr());
        if status == S_OK && !crate::narrow::write(target, size as usize, path) {
            return E_INVALIDARG;
        }
        status
    }
}

/// Everything at once, in memory.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLOpenBlockingStreamW(
    _control: u64,
    url: *const u16,
    target: *mut u64,
    _reserved: u32,
    callback: u64,
) -> i32 {
    if url.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let mut all = Vec::new();
        let keep = |data: &[u8]| {
            all.extend_from_slice(data);
            true
        };
        if let Err(error) = fetch(&address(units(url)), Watcher(callback), keep) {
            return error;
        }
        *target = crate::storage::SHCreateMemStream(all.as_ptr(), all.len() as u32);
        if *target == 0 { E_FAIL } else { S_OK }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLOpenBlockingStreamA(
    control: u64,
    url: *const u8,
    target: *mut u64,
    reserved: u32,
    callback: u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let url = crate::narrow::given(url);
        let url = crate::narrow::pointer(&url);
        URLOpenBlockingStreamW(control, url, target, reserved, callback)
    }
}

/// Gives it to the program's object once it is complete.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLOpenStreamW(
    control: u64,
    url: *const u16,
    reserved: u32,
    callback: u64,
) -> i32 {
    /// `FORMATETC` and `STGMEDIUM`, which here is an `IStream`.
    #[repr(C)]
    struct Format {
        format: u16,
        device: u64,
        aspect: u32,
        index: i32,
        medium: u32,
    }
    type Given = unsafe extern "system" fn(u64, u32, u32, *const Format, *const [u64; 3]) -> i32;
    type Stopped = unsafe extern "system" fn(u64, i32, *const u16) -> i32;
    const ON_STOP: usize = 7;
    const ON_DATA: usize = 9;
    const FIRST_AND_LAST: u32 = 1 | 4 | 8;
    const IN_STREAM: u32 = 4;
    const AS_CONTENT: u32 = 1;
    if callback == 0 {
        return E_INVALIDARG;
    }
    let mut stream = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        let status = URLOpenBlockingStreamW(control, url, &mut stream, reserved, callback);
        if status == S_OK {
            let mut size = 0;
            crate::numbers::IStream_Size(stream, &mut size);
            let format = Format {
                format: 0,
                device: 0,
                aspect: AS_CONTENT,
                index: -1,
                medium: IN_STREAM,
            };
            let medium = [IN_STREAM as u64, stream, 0];
            let give = method::<Given>(callback, ON_DATA);
            give(callback, FIRST_AND_LAST, size as u32, &format, &medium);
            release(stream);
        }
        method::<Stopped>(callback, ON_STOP)(callback, status, ptr::null());
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn URLOpenStreamA(
    control: u64,
    url: *const u8,
    reserved: u32,
    callback: u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let url = crate::narrow::given(url);
        URLOpenStreamW(control, crate::narrow::pointer(&url), reserved, callback)
    }
}

// --- The parts of an address ---

/// Where each part is. A missing one is `None`, which is not the same as empty.
#[derive(Default)]
struct Parts {
    raw: Vec<u16>,
    absolute: Vec<u16>,
    scheme: Vec<u16>,
    user_info: Option<Vec<u16>>,
    host: Option<Vec<u16>>,
    port: Option<u32>,
    has_port: bool,
    path: Vec<u16>,
    query: Option<Vec<u16>>,
    fragment: Option<Vec<u16>>,
}

/// The `URL_SCHEME` number, and its port.
const SCHEMES: [(&str, u32, u32); 12] = [
    ("ftp", 1, 21),
    ("http", 2, 80),
    ("gopher", 3, 70),
    ("mailto", 4, 0),
    ("news", 5, 119),
    ("nntp", 6, 119),
    ("telnet", 7, 23),
    ("file", 9, 0),
    ("https", 11, 443),
    ("javascript", 15, 0),
    ("about", 17, 0),
    ("res", 18, 0),
];

/// Protocols of two letters or more, as the standard requires.
fn scheme_end(text: &[u16]) -> Option<usize> {
    let end = text
        .iter()
        .position(|&c| c == COLON)
        .filter(|&end| end > 1)?;
    let is_part = |&c: &u16| {
        u8::try_from(c).is_ok_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'))
    };
    text[..end].iter().all(is_part).then_some(end)
}

impl Parts {
    fn new(raw: &[u16], flags: u32) -> Option<Self> {
        const RELATIVE: u32 = 1;
        const IMPLICIT_FILE: u32 = 4;
        const AS_WRITTEN: u32 = 0x10;
        const WITHOUT_FRAGMENT: u32 = 8;
        let mut text = raw.to_vec();
        let mut own = Self {
            raw: raw.to_vec(),
            ..Self::default()
        };
        if scheme_end(&text).is_none() {
            let path = address(&text);
            if flags & IMPLICIT_FILE != 0 && path.len() != text.len() {
                text = from_path(&text);
            } else if flags & RELATIVE == 0 {
                return None;
            }
        } else if flags & AS_WRITTEN == 0 {
            text = canonical(&text);
        }
        if let Some(at) = text.iter().position(|&c| c == b'#' as u16) {
            let fragment = text.split_off(at);
            if flags & WITHOUT_FRAGMENT == 0 {
                own.fragment = Some(fragment);
            }
        }
        own.absolute = text.clone();
        own.absolute.extend(own.fragment.iter().flatten());
        let scheme = scheme_end(&text);
        if let Some(end) = scheme {
            own.scheme = wide(&String::from_utf16_lossy(&text[..end]).to_ascii_lowercase());
            text.drain(..=end);
        }
        if let Some(at) = text.iter().position(|&c| c == b'?' as u16) {
            own.query = Some(text.split_off(at));
        }
        if text.starts_with(&[SLASH; 2]) {
            text.drain(..2);
            let end = text.iter().position(|&c| c == SLASH).unwrap_or(text.len());
            let path = text.split_off(end);
            own.read_authority(&text)?;
            text = path;
        }
        own.path = text;
        if own.port.is_none() {
            own.port = own.known().map(|known| known.2).filter(|&port| port != 0);
        }
        Some(own)
    }

    fn read_authority(&mut self, text: &[u16]) -> Option<()> {
        let at = text.iter().rposition(|&c| c == b'@' as u16);
        if let Some(at) = at {
            self.user_info = Some(text[..at].to_vec());
        }
        let text = &text[at.map_or(0, |at| at + 1)..];
        // The colons of a long address go inside brackets.
        let after = text.iter().rposition(|&c| c == b']' as u16).unwrap_or(0);
        let colon = text[after..].iter().position(|&c| c == COLON);
        let host = &text[..colon.map_or(text.len(), |at| after + at)];
        if let Some(at) = colon {
            let port = String::from_utf16_lossy(&text[after + at + 1..]);
            if !port.is_empty() {
                self.port = Some(port.parse::<u16>().ok()? as u32);
                self.has_port = true;
            }
        }
        if !host.is_empty() {
            self.host = Some(host.to_vec());
        }
        Some(())
    }

    fn known(&self) -> Option<&'static (&'static str, u32, u32)> {
        SCHEMES
            .iter()
            .find(|known| same(&self.scheme, &wide(known.0)))
    }

    fn port_is_usual(&self) -> bool {
        self.known().map(|known| known.2) == self.port
    }

    /// The user and the password.
    fn user(&self) -> (Option<Vec<u16>>, Option<Vec<u16>>) {
        let Some(info) = &self.user_info else {
            return (None, None);
        };
        match info.iter().position(|&c| c == COLON) {
            Some(at) => (Some(info[..at].to_vec()), Some(info[at + 1..].to_vec())),
            None => (Some(info.clone()), None),
        }
    }

    /// What form the host has: a name, a short address, a long one or something else.
    fn host_kind(&self) -> u32 {
        let Some(host) = &self.host else {
            return 0;
        };
        let host = String::from_utf16_lossy(host);
        match host.trim_matches(['[', ']']).parse::<core::net::IpAddr>() {
            Ok(core::net::IpAddr::V4(_)) => 2,
            Ok(core::net::IpAddr::V6(_)) => 3,
            Err(_) => 1,
        }
    }

    /// `ejemplo.com` from `www.ejemplo.com`. With a two-letter ending and a short one before it,
    /// such as `co.uk`, it is three.
    fn domain(&self) -> Option<Vec<u16>> {
        if self.host_kind() != 1 {
            return None;
        }
        let host = String::from_utf16_lossy(self.host.as_ref()?);
        let labels: Vec<&str> = host.split('.').collect();
        let count = match labels[..] {
            [.., _, second, last] if last.len() == 2 && second.len() <= 3 => 3,
            _ => 2,
        };
        let start = labels.len().checked_sub(count)?;
        (labels.len() > 1).then(|| wide(&labels[start..].join(".")))
    }

    fn extension(&self) -> Option<Vec<u16>> {
        let name = self.path.rsplit(|&c| c == SLASH).next()?;
        let at = name.iter().rposition(|&c| c == DOT)?;
        Some(name[at..].to_vec())
    }

    fn authority(&self) -> Option<Vec<u16>> {
        let host = self.host.as_ref()?;
        let mut all = Vec::new();
        if let Some(info) = &self.user_info {
            all.extend(info);
            all.push(b'@' as u16);
        }
        all.extend(host);
        if let Some(port) = self.port.filter(|_| self.has_port && !self.port_is_usual()) {
            all.extend(wide(&alloc::format!(":{port}")));
        }
        Some(all)
    }

    fn text(&self, property: u32) -> Option<Vec<u16>> {
        let full = |text: &Vec<u16>| (!text.is_empty()).then(|| text.clone());
        match property {
            0 => full(&self.absolute),
            1 => self.authority(),
            2 => {
                // The displayed one has neither the user nor the password.
                let Some(info) = &self.user_info else {
                    return full(&self.absolute);
                };
                let hidden = [&info[..], &[b'@' as u16]].concat();
                let at = self
                    .absolute
                    .windows(hidden.len())
                    .position(|part| part == hidden)?;
                Some([&self.absolute[..at], &self.absolute[at + hidden.len()..]].concat())
            }
            3 => self.domain(),
            4 => self.extension(),
            5 => self.fragment.clone(),
            6 => {
                let host = self.host.as_ref()?;
                let is_long = host.first() == Some(&(b'[' as u16));
                Some(if is_long {
                    host[1..host.len() - 1].to_vec()
                } else {
                    host.clone()
                })
            }
            7 => self.user().1,
            8 => full(&self.path),
            9 => full(&[&self.path[..], self.query.as_deref().unwrap_or(&[])].concat()),
            10 => self.query.clone(),
            11 => full(&self.raw),
            12 => full(&self.scheme),
            13 => self.user_info.clone(),
            14 => self.user().0,
            _ => None,
        }
    }

    fn number(&self, property: u32) -> Option<u32> {
        const UNKNOWN: u32 = 0;
        const INVALID: u32 = u32::MAX;
        match property {
            15 => self.host.as_ref().map(|_| self.host_kind()),
            16 => self.port,
            17 if self.scheme.is_empty() => Some(INVALID),
            17 => Some(self.known().map_or(UNKNOWN, |known| known.1)),
            // The zone is decided by the security manager, which does not exist here.
            _ => None,
        }
    }
}

/// With unusual characters escaped and without `.` or `..`.
fn canonical(url: &[u16]) -> Vec<u16> {
    let url = terminated(url);
    let mut size = 0x4000;
    let mut target = alloc::vec![0u16; size as usize];
    // SAFETY: the available room is stated.
    unsafe {
        let status =
            crate::address::UrlCanonicalizeW(url.as_ptr(), target.as_mut_ptr(), &mut size, 0);
        match status {
            0.. => units(target.as_ptr()).to_vec(),
            _ => units(url.as_ptr()).to_vec(),
        }
    }
}

fn from_path(path: &[u16]) -> Vec<u16> {
    let path = terminated(path);
    let mut size = 0x4000;
    let mut target = alloc::vec![0u16; size as usize];
    // SAFETY: igual.
    unsafe {
        crate::urls::UrlCreateFromPathW(path.as_ptr(), target.as_mut_ptr(), &mut size, 0);
        units(target.as_ptr()).to_vec()
    }
}

// --- `IUri` ---

const URI: u128 = 0xA39EE748_6A27_4817_A6F2_13914BEF5890;
type Uri = Object<Parts>;

lazy! { c"oleaut32.dll":
    fn SysAllocStringLen(text: *const u16, length: u32) -> u64;
}

unsafe extern "system" fn uri_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe { query(this, id, target, &[URI]) }
}

/// A text. A missing one is returned empty, with `S_FALSE`.
unsafe extern "system" fn uri_text(this: u64, property: i32, target: *mut u64, _flags: u32) -> i32 {
    if target.is_null() {
        return NOT_ENOUGH_ROOM;
    }
    if !(0..15).contains(&property) {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        let found = Uri::at(this).data.text(property as u32);
        let text = found.as_deref().unwrap_or(&[]);
        *target = SysAllocStringLen(text.as_ptr(), text.len() as u32);
        if found.is_some() { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn uri_length(this: u64, property: i32, target: *mut u32, _: u32) -> i32 {
    if target.is_null() || !(0..15).contains(&property) {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        let found = Uri::at(this).data.text(property as u32);
        *target = found.as_ref().map_or(0, |text| text.len() as u32);
        if found.is_some() { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn uri_number(this: u64, property: i32, target: *mut u32, _: u32) -> i32 {
    if target.is_null() || !(15..19).contains(&property) {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        let found = Uri::at(this).data.number(property as u32);
        *target = found.unwrap_or(0);
        if found.is_some() { S_OK } else { S_FALSE }
    }
}

fn has(parts: &Parts, property: u32) -> bool {
    match property {
        // The default port counts even if it is not written.
        15..=18 => parts.number(property).is_some(),
        _ => parts.text(property).is_some(),
    }
}

unsafe extern "system" fn uri_has(this: u64, property: i32, target: *mut i32) -> i32 {
    if target.is_null() || !(0..19).contains(&property) {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe { *target = has(&Uri::at(this).data, property as u32) as i32 };
    S_OK
}

/// Each text also has its method.
unsafe extern "system" fn uri_own<const PROPERTY: i32>(this: u64, target: *mut u64) -> i32 {
    // SAFETY: igual.
    unsafe { uri_text(this, PROPERTY, target, 0) }
}

unsafe extern "system" fn uri_own_number<const PROPERTY: i32>(this: u64, target: *mut u32) -> i32 {
    // SAFETY: igual.
    unsafe { uri_number(this, PROPERTY, target, 0) }
}

/// One bit for each property it has.
unsafe extern "system" fn uri_properties(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return NOT_ENOUGH_ROOM;
    }
    // SAFETY: igual.
    unsafe {
        let parts = &Uri::at(this).data;
        *target = (0..19)
            .filter(|&at| has(parts, at))
            .fold(0, |all, at| all | 1 << at);
    }
    S_OK
}

unsafe fn absolute(uri: u64) -> Option<Vec<u16>> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn lstrlenW(text: *const u16) -> i32;
    }
    lazy! { c"oleaut32.dll":
        fn SysFreeString(text: u64) -> i32;
    }
    type Get = unsafe extern "system" fn(u64, *mut u64) -> i32;
    /// `GetAbsoluteUri` comes after the four property ones.
    const ABSOLUTE: usize = 7;
    if uri == 0 {
        return None;
    }
    let mut text = 0;
    // SAFETY: the caller guarantees it. The text ends in a null and is freed.
    unsafe {
        if method::<Get>(uri, ABSOLUTE)(uri, &mut text) < 0 || text == 0 {
            return None;
        }
        let units = text as *const u16;
        let copy = core::slice::from_raw_parts(units, lstrlenW(units) as usize).to_vec();
        SysFreeString(text);
        Some(copy)
    }
}

unsafe extern "system" fn uri_equal(this: u64, other: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return NOT_ENOUGH_ROOM;
    }
    // SAFETY: igual.
    unsafe {
        let own = &Uri::at(this).data.absolute;
        *target = absolute(other).is_some_and(|other| other == *own) as i32;
    }
    S_OK
}

static URI_TABLE: Table<28> = Table([
    uri_query as *const (),
    Uri::add_reference as *const (),
    Uri::release as *const (),
    uri_text as *const (),
    uri_length as *const (),
    uri_number as *const (),
    uri_has as *const (),
    uri_own::<0> as *const (),
    uri_own::<1> as *const (),
    uri_own::<2> as *const (),
    uri_own::<3> as *const (),
    uri_own::<4> as *const (),
    uri_own::<5> as *const (),
    uri_own::<6> as *const (),
    uri_own::<7> as *const (),
    uri_own::<8> as *const (),
    uri_own::<9> as *const (),
    uri_own::<10> as *const (),
    uri_own::<11> as *const (),
    uri_own::<12> as *const (),
    uri_own::<13> as *const (),
    uri_own::<14> as *const (),
    uri_own_number::<15> as *const (),
    uri_own_number::<16> as *const (),
    uri_own_number::<17> as *const (),
    uri_own_number::<18> as *const (),
    uri_properties as *const (),
    uri_equal as *const (),
]);

fn create(text: &[u16], flags: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let parts = match text.is_empty() {
        true => None,
        false => Parts::new(text, flags),
    };
    let uri = parts.map(|parts| Uri::create(&URI_TABLE, parts));
    // SAFETY: the caller guarantees it.
    unsafe { *target = uri.unwrap_or(0) };
    if uri.is_some() { S_OK } else { E_INVALIDARG }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateUri(
    text: *const u16,
    flags: u32,
    _reserved: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    create(unsafe { units(text) }, flags, target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateUriWithFragment(
    text: *const u16,
    fragment: *const u16,
    flags: u32,
    _reserved: u64,
    target: *mut u64,
) -> i32 {
    const MARK: u16 = b'#' as u16;
    // SAFETY: igual.
    let (text, fragment) = unsafe { (units(text), units(fragment)) };
    if text.contains(&MARK) {
        return E_INVALIDARG;
    }
    let whole = match fragment.first() {
        None => text.to_vec(),
        Some(&MARK) => [text, fragment].concat(),
        _ => [text, &[MARK], fragment].concat(),
    };
    create(&whole, flags, target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateUriFromMultiByteString(
    text: *const u8,
    _encoding: u32,
    _page: u32,
    flags: u32,
    _reserved: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: same as above. The code page is UTF-8.
    let text = unsafe { crate::words::from_narrow(text) };
    create(&text, flags, target)
}

/// An address relative to another.
fn combined(base: &[u16], relative: &[u16], flags: u32) -> Option<Vec<u16>> {
    let (base, relative) = (terminated(base), terminated(relative));
    let mut size = 0x4000;
    let mut target = alloc::vec![0u16; size as usize];
    // SAFETY: the available room is stated.
    unsafe {
        let place = target.as_mut_ptr();
        let (base, relative) = (base.as_ptr(), relative.as_ptr());
        let status = crate::address::UrlCombineW(base, relative, place, &mut size, flags);
        (status >= 0).then(|| units(target.as_ptr()).to_vec())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetCombineIUri(
    base: u64,
    relative: u64,
    flags: u32,
    target: *mut u64,
    _reserved: u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let (base, relative) = unsafe { (absolute(base), absolute(relative)) };
    match base
        .zip(relative)
        .and_then(|(base, relative)| combined(&base, &relative, flags))
    {
        Some(whole) => create(&whole, 0, target),
        None => E_INVALIDARG,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetCombineUrlEx(
    base: u64,
    relative: *const u16,
    flags: u32,
    target: *mut u64,
    _reserved: u64,
) -> i32 {
    // SAFETY: igual.
    let (base, relative) = unsafe { (absolute(base), units(relative)) };
    match base.and_then(|base| combined(&base, relative, flags)) {
        Some(whole) => create(&whole, 0, target),
        None => E_INVALIDARG,
    }
}

/// Copies a text, and says its length.
unsafe fn give(text: &[u16], target: *mut u16, room: u32, length: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let fits = !target.is_null() && text.len() < room as usize;
        if !length.is_null() {
            *length = text.len() as u32 + !fits as u32;
        }
        if !fits {
            return S_FALSE;
        }
        put(target, text);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetCombineUrl(
    base: *const u16,
    relative: *const u16,
    flags: u32,
    target: *mut u16,
    room: u32,
    length: *mut u32,
    _reserved: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match combined(units(base), units(relative), flags) {
            Some(whole) => give(&whole, target, room, length),
            None => E_FAIL,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetCompareUrl(a: *const u16, b: *const u16, _: u32) -> i32 {
    // SAFETY: igual.
    let (a, b) = unsafe { (canonical(units(a)), canonical(units(b))) };
    if a == b { S_OK } else { S_FALSE }
}

/// What is requested from an already parsed address, or `None` if it is not something known.
fn parsed(parts: &Parts, action: i32) -> Option<Vec<u16>> {
    match action {
        // The normal one, the displayed one, the security one and the unescaped one.
        1 | 3 => Some(parts.absolute.clone()),
        2 => parts.text(2),
        // Up to the host.
        4 | 17 => {
            let host = parts.authority()?;
            Some([&parts.scheme[..], &wide("://"), &host].concat())
        }
        5 => {
            let end = parts.absolute.len() - parts.fragment.as_ref().map_or(0, Vec::len);
            Some(parts.absolute[..end].to_vec())
        }
        6 | 16 => Some(parts.fragment.clone().unwrap_or_default()),
        9 => {
            let url = terminated(&parts.absolute);
            let mut path = [0u16; MAX_PATH];
            let mut size = path.len() as u32;
            // SAFETY: the available room is stated.
            unsafe {
                let place = path.as_mut_ptr();
                let status = crate::routes::PathCreateFromUrlW(url.as_ptr(), place, &mut size, 0);
                (status == S_OK).then(|| units(path.as_ptr()).to_vec())
            }
        }
        10 => Some(from_path(&parts.raw)),
        11 => crate::mime::of_extension(&parts.extension()?),
        12 | 14 => parts.host.clone(),
        13 => Some(parts.scheme.clone()),
        15 => parts.domain().or(parts.host.clone()),
        18 => Some(changed(&parts.raw, crate::escape::UrlEscapeW)),
        19 => {
            let unescape = |url, target, size, flags| {
                // SAFETY: without the option to do it in place, the first one does not change.
                unsafe { crate::address::UrlUnescapeW(url, target, size, flags) }
            };
            let mut url = terminated(&parts.raw);
            let mut size = url.len() as u32;
            let mut target = alloc::vec![0u16; url.len()];
            unescape(url.as_mut_ptr(), target.as_mut_ptr(), &mut size, 0);
            target.truncate(target.iter().position(|&c| c == 0)?);
            Some(target)
        }
        _ => None,
    }
}

type Change = unsafe extern "system" fn(*const u16, *mut u16, *mut u32, u32) -> i32;

fn changed(text: &[u16], change: Change) -> Vec<u16> {
    let text = terminated(text);
    // Each character can end up being nine.
    let mut size = text.len() as u32 * 9 + 1;
    let mut target = alloc::vec![0u16; size as usize];
    // SAFETY: the available room is stated.
    unsafe {
        change(text.as_ptr(), target.as_mut_ptr(), &mut size, 0);
        units(target.as_ptr()).to_vec()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetParseUrl(
    url: *const u16,
    action: i32,
    _flags: u32,
    target: *mut u16,
    room: u32,
    length: *mut u32,
    _reserved: u32,
) -> i32 {
    const FORGIVING: u32 = 1 | 4;
    if url.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(parts) = Parts::new(units(url), FORGIVING) else {
            return E_FAIL;
        };
        match parsed(&parts, action) {
            Some(text) => give(&text, target, room, length),
            None => DEFAULT_ACTION,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetParseIUri(
    uri: u64,
    action: i32,
    flags: u32,
    target: *mut u16,
    room: u32,
    length: *mut u32,
    _reserved: u64,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let Some(url) = absolute(uri) else {
            return E_INVALIDARG;
        };
        let url = terminated(&url);
        CoInternetParseUrl(url.as_ptr(), action, flags, target, room, length, 0)
    }
}

/// The same one: none contains another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetGetSecurityUrl(
    url: *const u16,
    target: *mut *mut u16,
    _action: i32,
    _reserved: u32,
) -> i32 {
    if url.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe { crate::SHStrDupW(url, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetGetSecurityUrlEx(
    uri: u64,
    target: *mut u64,
    _action: i32,
    _reserved: u64,
) -> i32 {
    if uri == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        add_reference(uri);
        *target = uri;
    }
    S_OK
}

/// Yes or no questions about a protocol.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInternetQueryInfo(
    url: *const u16,
    question: i32,
    _flags: u32,
    target: *mut u32,
    room: u32,
    length: *mut u32,
    _reserved: u32,
) -> i32 {
    const USES_NETWORK: i32 = 8;
    const USES_CACHE: i32 = 12;
    const IS_SECURE: i32 = 13;
    const IS_SAFE: i32 = 14;
    if url.is_null() || target.is_null() || room < 4 {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe {
        let url = units(url);
        let is = |start: &str| starts_with(url, start);
        let answer = match question {
            USES_NETWORK => is("http:") || is("https:") || is("ftp:"),
            IS_SECURE => is("https:"),
            IS_SAFE => is("http:") || is("https:"),
            // Nothing that is downloaded gets stored.
            USES_CACHE | 9 | 10 | 11 | 15 | 16 => false,
            _ => return DEFAULT_ACTION,
        };
        *target = answer as u32;
        if !length.is_null() {
            *length = 4;
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidURL(_context: u64, url: *const u16, _reserved: u32) -> i32 {
    if url.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    let url = unsafe { units(url) };
    let known = scheme_end(url).is_some_and(|end| {
        let is_it = |known: &(&str, u32, u32)| same(&url[..end], &wide(known.0));
        SCHEMES.iter().any(is_it)
    });
    if known { S_OK } else { S_FALSE }
}

// --- Opciones ---

/// Who the program claims to be, if it has changed it.
static OWN_AGENT: comun::user::Lock<Option<String>> = comun::user::Lock::new(None);
const USER_AGENT: u32 = 0x1000_0001;
const USER_AGENT_REFRESH: u32 = 0x1000_0002;

fn agent() -> String {
    OWN_AGENT.lock().clone().unwrap_or(AGENT.into())
}

/// Copies a text with its null. The size includes it.
unsafe fn give_agent(target: *mut u8, room: u32, needed: *mut u32) -> i32 {
    let text = agent() + "\0";
    // SAFETY: the caller guarantees it.
    unsafe {
        if !needed.is_null() {
            *needed = text.len() as u32;
        }
        if target.is_null() || (room as usize) < text.len() {
            return 0x8007_000E_u32 as i32;
        }
        target.copy_from(text.as_ptr(), text.len());
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ObtainUserAgentString(
    _option: u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    if size.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: igual.
    unsafe { give_agent(target, *size, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlMkGetSessionOption(
    option: u32,
    target: *mut u8,
    room: u32,
    needed: *mut u32,
    _reserved: u32,
) -> i32 {
    match option {
        // SAFETY: igual.
        USER_AGENT => unsafe { give_agent(target, room, needed) },
        _ => E_INVALIDARG,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlMkSetSessionOption(
    option: u32,
    data: *const u8,
    size: u32,
    _reserved: u32,
) -> i32 {
    match option {
        USER_AGENT if !data.is_null() => {
            // SAFETY: igual.
            let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
            let end = data
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(data.len());
            *OWN_AGENT.lock() = Some(String::from_utf8_lossy(&data[..end]).into_owned());
            S_OK
        }
        USER_AGENT_REFRESH => {
            *OWN_AGENT.lock() = None;
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

/// Who can install things: the user, for themselves.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IEInstallScope(target: *mut u32) -> i32 {
    // SAFETY: igual.
    unsafe {
        match target.is_null() {
            true => E_INVALIDARG,
            false => {
                *target = 1;
                S_OK
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareSecurityIds(
    a: *const u8,
    a_size: u32,
    b: *const u8,
    b_size: u32,
    _reserved: u32,
) -> i32 {
    // SAFETY: igual.
    let is_same = unsafe {
        let a = core::slice::from_raw_parts(a, a_size as usize);
        a == core::slice::from_raw_parts(b, b_size as usize)
    };
    if is_same { S_OK } else { S_FALSE }
}

// --- Abrir ---

/// With the appropriate program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn HlinkNavigateString(_from: u64, to: *const u16) -> i32 {
    const SHOW: i32 = 1;
    const LARGEST_ERROR: u64 = 32;
    if to.is_null() {
        return E_INVALIDARG;
    }
    let (open, none) = (terminated(&wide("open")), ptr::null());
    // SAFETY: igual.
    unsafe {
        match crate::execute::ShellExecuteW(0, open.as_ptr(), to, none, none, SHOW) {
            0..=LARGEST_ERROR => E_FAIL,
            _ => S_OK,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HlinkSimpleNavigateToString(
    to: *const u16,
    _location: *const u16,
    _frame: *const u16,
    from: u64,
    _context: u64,
    _callback: u64,
    _flags: u32,
    _reserved: u32,
) -> i32 {
    // SAFETY: igual.
    unsafe { HlinkNavigateString(from, to) }
}

// --- What a program and a download pass to each other ---

lazy! { c"combase.dll":
    fn CoTaskMemFree(block: u64) -> i32;
    fn ReleaseStgMedium(medium: *mut [u64; 3]) -> i32;
}

/// Another identical one, with its own copy or its reference.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyStgMedium(from: *const [u64; 3], to: *mut [u64; 3]) -> i32 {
    lazy! { c"combase.dll":
        fn OleDuplicateData(data: u64, format: u16, flags: u32) -> u64;
    }
    const BLOCK: u32 = 1;
    const NONE: u32 = 0;
    const STREAM: u32 = 4;
    const STORAGE: u32 = 8;
    if from.is_null() || to.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut copy = *from;
        match copy[0] as u32 {
            NONE => {}
            STREAM | STORAGE if copy[1] != 0 => add_reference(copy[1]),
            BLOCK => {
                copy[1] = OleDuplicateData(copy[1], 0, 0);
                if copy[1] == 0 {
                    return 0x8007_000E_u32 as i32;
                }
                // The copy is freed on its own, without the first one's object.
                copy[2] = 0;
            }
            _ => return 0x8004_0069_u32 as i32,
        }
        if copy[2] != 0 {
            add_reference(copy[2]);
        }
        *to = copy;
    }
    S_OK
}

/// `BINDINFO`.
#[repr(C)]
pub struct BindInfo {
    size: u32,
    extra: *mut u16,
    medium: [u64; 3],
    flags: u32,
    verb: u32,
    custom_verb: *mut u16,
    data_size: u32,
    options: u32,
    options_flags: u32,
    page: u32,
    security: [u64; 3],
    id: [u8; 16],
    object: u64,
    reserved: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyBindInfo(from: *const BindInfo, to: *mut BindInfo) -> i32 {
    // SAFETY: the caller guarantees it. Only the size it declares is written.
    unsafe {
        if from.is_null() || to.is_null() || (*from).size as usize != size_of::<BindInfo>() {
            return E_INVALIDARG;
        }
        let mut copy = ptr::read(from);
        (copy.extra, copy.custom_verb) = (ptr::null_mut(), ptr::null_mut());
        // Permissions are not inherited.
        copy.security = [0; 3];
        for (old, new) in [
            ((*from).extra, &mut copy.extra),
            ((*from).custom_verb, &mut copy.custom_verb),
        ] {
            if !old.is_null() && crate::SHStrDupW(old, new) < 0 {
                return E_FAIL;
            }
        }
        let status = CopyStgMedium(&(*from).medium, &mut copy.medium);
        if status != S_OK {
            return status;
        }
        if copy.object != 0 {
            add_reference(copy.object);
        }
        ptr::write(to, copy);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseBindInfo(info: *mut BindInfo) {
    // SAFETY: igual.
    unsafe {
        if info.is_null() || (*info).size as usize != size_of::<BindInfo>() {
            return;
        }
        let info = &mut *info;
        CoTaskMemFree(info.extra as u64);
        CoTaskMemFree(info.custom_verb as u64);
        ReleaseStgMedium(&mut info.medium);
        release(info.object);
        let size = info.size;
        *info = core::mem::zeroed();
        info.size = size;
    }
}
