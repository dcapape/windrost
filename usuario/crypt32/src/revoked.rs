//! Whether whoever issued a certificate has withdrawn it. It is looked up in the list that the
//! certificate itself points to (its CRL), which is downloaded once and kept until it expires.
//!
//! Lists are only believed if they are signed by whoever issued the certificate, so it does not
//! matter that they arrive unencrypted or that another program can touch the stored ones. The
//! other way of asking, OCSP, is not used.

use crate::bcrypt::Pair;
use crate::certificate::Data;
use crate::der::{self, Reader};
use crate::signed::Algorithm;
use crate::{GetSystemTimeAsFileTime, file, hash, keys};
use alloc::string::String;
use alloc::vec::Vec;
use comun::date::UNITS_PER_SECOND;
use comun::user::Lock;
use core::ptr;
use webpki::BorrowedCertRevocationList;

crate::lazy::lazy! { c"winhttp.dll":
    fn WinHttpCloseHandle(handle: u64) -> i32;
    fn WinHttpConnect(session: u64, server: *const u16, port: u16, reserved: u32) -> u64;
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> u64;
    fn WinHttpOpenRequest(connection: u64, verb: *const u16, path: *const u16, version: *const u16, referrer: *const u16, types: u64, flags: u32) -> u64;
    fn WinHttpQueryHeaders(request: u64, what: u32, name: *const u16, target: *mut u32, size: *mut u32, index: u64) -> i32;
    fn WinHttpReadData(request: u64, target: *mut u8, size: u32, read: *mut u32) -> i32;
    fn WinHttpReceiveResponse(request: u64, reserved: u64) -> i32;
    fn WinHttpSendRequest(request: u64, headers: *const u16, length: u32, data: u64, size: u32, total: u32, context: u64) -> i32;
    fn WinHttpSetTimeouts(session: u64, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetTickCount64() -> u64;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}

/// The longest list that is accepted.
const LONGEST: usize = 32 << 20;

/// What has been found out, and what `CertVerifyRevocation` says in each case.
#[derive(Clone, Copy, PartialEq)]
pub enum Answer {
    Good,
    /// Since when, in Windows units, and why (`CRL_REASON_*`).
    Revoked(i64, u32),
    /// The certificate does not say where to ask, or what is there is not valid for it.
    Unknown,
    /// It says where, but it could not be fetched.
    Offline,
}

/// How to look it up.
#[derive(Clone, Copy)]
pub struct Search {
    /// Without using the network.
    pub only_stored: bool,
    /// When to stop, in `GetTickCount64`.
    until: u64,
}

impl Search {
    /// `timeout`, in milliseconds; zero is the usual one.
    pub fn new(only_stored: bool, timeout: u32) -> Self {
        const USUAL: u32 = 15_000;
        let timeout = if timeout == 0 { USUAL } else { timeout };
        // SAFETY: it only reads the clock.
        let until = unsafe { GetTickCount64() } + timeout as u64;
        Self { only_stored, until }
    }

    fn left(&self) -> u64 {
        // SAFETY: same as above.
        self.until.saturating_sub(unsafe { GetTickCount64() })
    }
}

fn now() -> i64 {
    let mut now = 0;
    // SAFETY: it writes a number.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    now as i64
}

fn with_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The addresses in a `DistributionPointName`, which come with the full name.
fn addresses(name: &[u8]) -> Vec<&[u8]> {
    const FULL_NAME: u8 = der::CONTEXT_WRAPPER;
    const ADDRESS: u8 = der::CONTEXT | 6;
    let full = Reader(name).optional(FULL_NAME);
    let names = der::elements(full.map_or(&[], |full| full.content));
    names
        .filter(|name| name.tag == ADDRESS)
        .map(|name| name.content)
        .collect()
}

/// Where a certificate says its list is.
fn points(certificate: &Data) -> Vec<&[u8]> {
    const POINTS: &str = "2.5.29.31";
    const NAME: u8 = der::CONTEXT_WRAPPER;
    let list = certificate.extension(POINTS);
    let list = list.and_then(|list| Reader(list).expect(der::SEQUENCE));
    let mut found = Vec::new();
    for point in der::elements(list.map_or(&[], |list| list.content)) {
        let mut fields = Reader(point.content);
        // What may follow says that the list is only for some reasons or is another authority's.
        if let Some(name) = fields.optional(NAME)
            && fields.0.is_empty()
        {
            found.extend(addresses(name.content));
        }
    }
    found
}

/// Whether the list covers the certificate. `webpki` has already rejected those of a single
/// reason, those of several authorities and those that only have the changes.
fn covers(list: &[u8], certificate: &Data, is_authority: bool) -> bool {
    const NAME: u8 = der::CONTEXT_WRAPPER;
    const ONLY_FINAL: u8 = der::CONTEXT | 1;
    const ONLY_AUTHORITIES: u8 = der::CONTEXT | 2;
    let Some(fields) = Reader(list).expect(der::SEQUENCE) else {
        return false;
    };
    let mut is_same = true;
    for field in der::elements(fields.content) {
        let is_set = field.content != [0];
        match field.tag {
            NAME => {
                let own = points(certificate);
                let named = addresses(field.content);
                is_same = named.iter().any(|name| own.contains(name));
            }
            ONLY_FINAL if is_set && is_authority => return false,
            ONLY_AUTHORITIES if is_set && !is_authority => return false,
            _ => {}
        }
    }
    is_same
}

/// When the list was made and until when it is valid. Before them there are the version, the
/// algorithm and the issuer.
fn validity(list: &[u8]) -> Option<(Algorithm<'_>, &[u8], i64, i64)> {
    let mut outer = Reader(Reader(list).expect(der::SEQUENCE)?.content);
    let mut body = Reader(outer.expect(der::SEQUENCE)?.content);
    body.expect(der::INTEGER)?;
    let algorithm = Algorithm::parse(body.expect(der::SEQUENCE)?.content)?;
    let issuer = body.expect(der::SEQUENCE)?.whole;
    let (from, to) = (der::time(body.next()?)?, der::time(body.next()?)?);
    Some((algorithm, issuer, from, to))
}

/// It is still valid: a new one does not have to be looked for.
fn is_current(list: &[u8]) -> bool {
    /// For clocks that do not agree.
    const MARGIN: i64 = 5 * 60 * UNITS_PER_SECOND;
    let now = now();
    validity(list).is_some_and(|(.., from, to)| from - MARGIN <= now && now < to)
}

fn trimmed(mut number: &[u8]) -> &[u8] {
    while let [0, rest @ ..] = number {
        number = rest;
    }
    number
}

/// What a list says, or nothing if it is not valid for this certificate.
fn read(list: &[u8], certificate: &Data, issuer: &Pair, is_authority: bool) -> Option<Answer> {
    const TO_1970: i64 = 11_644_473_600;
    let parsed = BorrowedCertRevocationList::from_der(list).ok()?;
    let (algorithm, name, ..) = validity(list)?;
    if name != certificate.issuer() || !is_current(list) {
        return None;
    }
    // `webpki` has checked that this algorithm is the one of the signature.
    if keys::is_weak(algorithm.id) || keys::verify_encoded(list, issuer).is_err() {
        return None;
    }
    let scope = webpki::CertRevocationList::from(parsed);
    if let Some(scope) = scope.issuing_distribution_point()
        && !covers(scope, certificate, is_authority)
    {
        return None;
    }
    let webpki::CertRevocationList::Borrowed(parsed) = &scope else {
        return None;
    };
    let serial = certificate.serial();
    for entry in parsed {
        // An entry that is not understood could be the one being looked for.
        let entry = entry.ok()?;
        if trimmed(entry.serial_number) == trimmed(&serial) {
            // The key may have been stolen before it was known.
            let since = entry.invalidity_date.unwrap_or(entry.revocation_date);
            let since = since.min(entry.revocation_date).as_secs() as i64 + TO_1970;
            let reason = entry.reason_code.map_or(0, |reason| reason as u32);
            return Some(Answer::Revoked(since * UNITS_PER_SECOND, reason));
        }
    }
    Some(Answer::Good)
}

/// Whether an authority says that it signs lists. If it does not say what it is for, it does.
pub fn signs_lists(authority: &Data) -> bool {
    const KEY_USAGE: &str = "2.5.29.15";
    const SIGN_LISTS: u8 = 0x02;
    let Some(usage) = authority.extension(KEY_USAGE) else {
        return true;
    };
    let bits = Reader(usage).expect(der::BIT_STRING);
    bits.is_some_and(|bits| {
        bits.content
            .get(1)
            .is_some_and(|byte| byte & SIGN_LISTS != 0)
    })
}

/// Asks about a certificate, with the key of whoever issued it.
pub fn ask(certificate: &Data, issuer: &Pair, is_authority: bool, search: &Search) -> Answer {
    let mut worst = Answer::Unknown;
    for address in points(certificate) {
        let Some(address) = Address::parse(address) else {
            continue;
        };
        let answer = |list: Vec<u8>| read(&list, certificate, issuer, is_authority);
        if let Some(answer) = address.stored().and_then(answer) {
            return answer;
        }
        match address.fetch(search) {
            Some(list) => {
                if let Some(answer) = read(&list, certificate, issuer, is_authority) {
                    address.store(&list);
                    return answer;
                }
            }
            None => worst = Answer::Offline,
        }
    }
    worst
}

/// `http://host:port/path`. Asking over an encrypted connection would mean checking another
/// certificate, and they are signed anyway.
struct Address<'a> {
    whole: &'a str,
    host: &'a str,
    port: u16,
    path: &'a str,
}

impl<'a> Address<'a> {
    fn parse(address: &'a [u8]) -> Option<Self> {
        const SCHEME: &str = "http://";
        const WEB: u16 = 80;
        let whole = core::str::from_utf8(address).ok()?;
        if !whole.bytes().all(|byte| byte.is_ascii_graphic()) {
            return None;
        }
        let start = whole.get(..SCHEME.len())?;
        let rest = &whole[SCHEME.len()..];
        if !start.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let (place, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match place.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (place, WEB),
        };
        (!host.is_empty()).then_some(Self {
            whole,
            host,
            port,
            path: if path.is_empty() { "/" } else { path },
        })
    }

    /// Its name on the disk. The first time, the folder is created.
    fn place(&self) -> Option<String> {
        const VARIABLE: &str = "USERPROFILE";
        const FOLDERS: [&str; 5] = [
            "AppData",
            "LocalLow",
            "Microsoft",
            "CryptnetUrlCache",
            "Content",
        ];
        let mut folder = [0u16; 260];
        // SAFETY: what is stated fits.
        let length = unsafe {
            let (name, size) = (with_nul(VARIABLE), folder.len() as u32);
            GetEnvironmentVariableW(name.as_ptr(), folder.as_mut_ptr(), size) as usize
        };
        if length == 0 || length >= folder.len() {
            return None;
        }
        let mut path = String::from_utf16_lossy(&folder[..length]);
        for part in FOLDERS {
            path = alloc::format!("{path}\\{part}");
            // SAFETY: the text ends in a null. If it already exists, so much the better.
            unsafe { CreateDirectoryW(with_nul(&path).as_ptr(), 0) };
        }
        path.push('\\');
        for byte in &hash::of(hash::SHA256, &[self.whole.as_bytes()])[..16] {
            path.push_str(&alloc::format!("{byte:02X}"));
        }
        Some(path)
    }

    fn stored(&self) -> Option<Vec<u8>> {
        let place = with_nul(&self.place()?);
        // SAFETY: the text ends in a null.
        unsafe { file::read(place.as_ptr()) }.filter(|list| list.len() <= LONGEST)
    }

    /// If it cannot be stored, it will be downloaded again.
    fn store(&self, list: &[u8]) {
        const REPLACE: u32 = 1;
        let Some(place) = self.place() else {
            return;
        };
        // It is given its name at the end, so that nobody reads half a list. SAFETY: the texts end
        // in a null.
        unsafe {
            let new = with_nul(&alloc::format!("{place}-{}", GetCurrentThreadId()));
            if file::write(&new, list).is_err()
                || MoveFileExW(new.as_ptr(), with_nul(&place).as_ptr(), REPLACE) == 0
            {
                DeleteFileW(new.as_ptr());
            }
        }
    }

    /// Downloads it, unless it has just failed.
    fn fetch(&self, search: &Search) -> Option<Vec<u8>> {
        /// How long to go without asking somewhere that does not answer.
        const REST: u64 = 60_000;
        static FAILED: Lock<Vec<(Vec<u8>, u64)>> = Lock::new(Vec::new());
        if search.only_stored || search.left() == 0 {
            return None;
        }
        let name = hash::of(hash::SHA256, &[self.whole.as_bytes()]);
        // SAFETY: it only reads the clock.
        let now = unsafe { GetTickCount64() };
        {
            let mut failed = FAILED.lock();
            failed.retain(|(_, when)| now < when + REST);
            if failed.iter().any(|(other, _)| *other == name) {
                return None;
            }
        }
        let found = self.download(search);
        if found.is_none() {
            FAILED.lock().push((name, now));
        }
        found
    }

    fn download(&self, search: &Search) -> Option<Vec<u8>> {
        /// With the proxy the user has chosen.
        const USUAL_PROXY: u32 = 0;
        const STATUS_AS_NUMBER: u32 = 19 | 0x2000_0000;
        const FOUND: u32 = 200;
        const PIECE: usize = 64 * 1024;
        /// Closes what it holds.
        struct Handle(u64);
        impl Drop for Handle {
            fn drop(&mut self) {
                if self.0 != 0 {
                    // SAFETY: it is open.
                    unsafe { WinHttpCloseHandle(self.0) };
                }
            }
        }
        let open = |handle: u64| (handle != 0).then_some(Handle(handle));
        let null = ptr::null();
        let agent = with_nul("Microsoft-CryptoAPI/10.0");
        let (host, path) = (with_nul(self.host), with_nul(self.path));
        let wait = search.left().min(i32::MAX as u64) as i32;
        // SAFETY: the texts end in a null and last until the end, and the sizes are those of each
        // thing.
        unsafe {
            let session = open(WinHttpOpen(agent.as_ptr(), USUAL_PROXY, null, null, 0))?;
            WinHttpSetTimeouts(session.0, wait, wait, wait, wait);
            let connection = open(WinHttpConnect(session.0, host.as_ptr(), self.port, 0))?;
            let request = WinHttpOpenRequest(connection.0, null, path.as_ptr(), null, null, 0, 0);
            let request = open(request)?;
            if WinHttpSendRequest(request.0, null, 0, 0, 0, 0, 0) == 0
                || WinHttpReceiveResponse(request.0, 0) == 0
            {
                return None;
            }
            let (mut status, mut size) = (0u32, 4u32);
            let what = STATUS_AS_NUMBER;
            if WinHttpQueryHeaders(request.0, what, null, &mut status, &mut size, 0) == 0
                || status != FOUND
            {
                return None;
            }
            let mut list = Vec::new();
            loop {
                let start = list.len();
                list.resize(start + PIECE, 0u8);
                let mut read = 0;
                let target = list.as_mut_ptr().add(start);
                if WinHttpReadData(request.0, target, PIECE as u32, &mut read) == 0 {
                    return None;
                }
                list.truncate(start + read as usize);
                if read == 0 {
                    return Some(list);
                }
                if list.len() > LONGEST || search.left() == 0 {
                    return None;
                }
            }
        }
    }
}
