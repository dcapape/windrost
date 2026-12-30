//! The cookies that servers send. Those with an expiration date are kept in a file of the user, which
//! all programs share, and the others last as long as the program.

use super::dates;
use crate::operation::{create_folders, split};
use crate::text::{terminated, units, wide};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CreateMutexW(security: u64, owned: i32, name: *const u16) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn ReleaseMutex(mutex: u64) -> i32;
    fn WaitForSingleObject(handle: u64, time: u32) -> u32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

struct Cookie {
    jar: u64,
    name: String,
    value: String,
    domain: String,
    /// Also valid for the servers inside the domain.
    inside: bool,
    path: String,
    secure: bool,
    only_http: bool,
    /// In `FILETIME` units.
    expires: Option<u64>,
    /// The same, although no two are equal: the oldest ones go first.
    created: u64,
}

/// The jar of `wininet`. Each session of `winhttp` has its own.
pub const COMMON: u64 = 0;

static JAR: Lock<Vec<Cookie>> = Lock::new(Vec::new());

/// A file is not read if it is larger than this: it is not ours.
const LARGEST: u64 = 4 << 20;

/// Where they are kept.
fn file_path() -> Vec<u16> {
    /// `CSIDL_LOCAL_APPDATA`.
    const LOCAL_DATA: i32 = 0x1C;
    let mut folder = [0u16; crate::text::MAX_PATH];
    // SAFETY: the path fits.
    unsafe {
        crate::SHGetFolderPathW(0, LOCAL_DATA, 0, 0, folder.as_mut_ptr());
        let folder = units(folder.as_ptr());
        [folder, &wide(r"\Microsoft\Windows\INetCookies\cookies.txt")].concat()
    }
}

/// While it lives, no other program changes the file.
struct Turn(u64);

impl Turn {
    fn take() -> Self {
        const FOREVER: u32 = u32::MAX;
        let name = terminated(&wide(comun::keeper::COOKIES_MUTEX));
        // SAFETY: the name ends in a null.
        unsafe {
            let mutex = CreateMutexW(0, 0, name.as_ptr());
            if mutex != 0 {
                WaitForSingleObject(mutex, FOREVER);
            }
            Self(mutex)
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: the mutex is ours.
        unsafe {
            if self.0 != 0 {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }
}

const NO_FILE: u64 = u64::MAX;

fn read_file() -> Option<String> {
    const READ: u32 = 0x8000_0000;
    const SHARED: u32 = 7;
    const EXISTING: u32 = 3;
    let path = terminated(&file_path());
    // SAFETY: the path ends in a null, and the buffer has the size that is said.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARED, 0, EXISTING, 0, 0);
        if file == NO_FILE {
            return None;
        }
        let (mut size, mut read) = (0, 0);
        let mut data = Vec::new();
        let mut is_whole = GetFileSizeEx(file, &mut size) != 0 && size <= LARGEST;
        if is_whole {
            data.resize(size as usize, 0);
            is_whole = ReadFile(file, data.as_mut_ptr(), size as u32, &mut read, 0) != 0
                && read as u64 == size;
        }
        CloseHandle(file);
        is_whole.then(|| String::from_utf8(data).ok()).flatten()
    }
}

/// Writes them all in another file that then takes the place of the old one: a power cut does not
/// leave half of them.
fn write_file(text: &str) {
    const WRITE: u32 = 0x4000_0000;
    const ALWAYS: u32 = 2;
    /// Replace the old one, and wait until it is on the disk.
    const REPLACE: u32 = 1 | 8;
    let path = file_path();
    if create_folders(split(&path).0).is_err() {
        return;
    }
    let new = terminated(&[&path[..], &wide(".new")].concat());
    let path = terminated(&path);
    // SAFETY: the paths end in a null.
    unsafe {
        let file = CreateFileW(new.as_ptr(), WRITE, 0, 0, ALWAYS, 0, 0);
        if file == NO_FILE {
            return;
        }
        let mut done = 0;
        let size = text.len() as u32;
        let is_done = WriteFile(file, text.as_ptr(), size, &mut done, 0) != 0 && done == size;
        CloseHandle(file);
        if is_done {
            MoveFileExW(new.as_ptr(), path.as_ptr(), REPLACE);
        }
    }
}

impl Cookie {
    /// A line of the file, with tabs between its fields, if it is one of those saved.
    fn line(&self) -> Option<String> {
        let expires = self.expires.filter(|_| self.jar == COMMON)?;
        let (inside, secure, hidden) = (self.inside as u8, self.secure as u8, self.only_http as u8);
        Some(alloc::format!(
            "{}\t{inside}\t{}\t{secure}\t{hidden}\t{expires}\t{}\t{}\t{}\n",
            self.domain,
            self.path,
            self.created,
            self.name,
            self.value
        ))
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        let mut next = || fields.next();
        Some(Self {
            jar: COMMON,
            domain: next()?.into(),
            inside: next()? == "1",
            path: next()?.into(),
            secure: next()? == "1",
            only_http: next()? == "1",
            expires: Some(next()?.parse().ok()?),
            created: next()?.parse().ok()?,
            name: next()?.into(),
            value: next()?.into(),
        })
    }
}

/// Takes the saved ones from the file, where another program may have changed them.
fn refresh(all: &mut Vec<Cookie>) {
    if let Some(text) = read_file() {
        all.retain(|cookie| cookie.jar != COMMON || cookie.expires.is_none());
        all.extend(text.lines().filter_map(Cookie::from_line));
    }
}

fn in_domain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn in_path(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || folder.ends_with('/') || rest.starts_with('/'))
}

/// Records one, written as in the `Set-Cookie` header (RFC 6265).
pub fn store(jar: u64, host: &str, path: &str, text: &str) -> bool {
    let mut parts = text.split(';');
    let first = parts.next().unwrap_or("");
    let (name, value) = first.split_once('=').unwrap_or(("", first));
    let (name, value) = (name.trim(), value.trim());
    // With control characters it could pass for several in the file.
    if name.is_empty() && value.is_empty() || text.contains(|c: char| c.is_ascii_control()) {
        return false;
    }
    let host = host.to_ascii_lowercase();
    let folder = path.rfind('/').unwrap_or(0);
    let now = dates::now();
    let mut cookie = Cookie {
        jar,
        name: name.into(),
        value: value.into(),
        domain: host.clone(),
        inside: false,
        path: if folder == 0 {
            "/".into()
        } else {
            path[..folder].into()
        },
        secure: false,
        only_http: false,
        expires: None,
        created: 0,
    };
    let mut has_age = false;
    for part in parts {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "domain" if !value.is_empty() => {
                let domain = value.trim_start_matches('.').to_ascii_lowercase();
                // Nobody sets them for others, nor for a whole `.com`.
                if !in_domain(&host, &domain) || !domain.contains('.') && domain != host {
                    return false;
                }
                (cookie.domain, cookie.inside) = (domain, true);
            }
            "path" if value.starts_with('/') => cookie.path = value.into(),
            "secure" => cookie.secure = true,
            "httponly" => cookie.only_http = true,
            "max-age" => {
                if let Ok(seconds) = value.parse::<i64>() {
                    has_age = true;
                    let units = seconds.max(0) as u64;
                    cookie.expires = Some(now.saturating_add(units.saturating_mul(10_000_000)));
                }
            }
            "expires" if !has_age => cookie.expires = dates::parse(value),
            _ => {}
        }
    }
    // Those of a `winhttp` session are never saved.
    let is_saved = jar == COMMON;
    let _turn = is_saved.then(Turn::take);
    let mut all = JAR.lock();
    if is_saved {
        refresh(&mut all);
    }
    let last = all.iter().map(|old| old.created).max().unwrap_or(0);
    cookie.created = now.max(last + 1);
    let mut has_changed = false;
    all.retain(|old| {
        let is_same = old.jar == jar
            && old.name == cookie.name
            && old.domain == cookie.domain
            && old.path == cookie.path;
        let stays = !is_same && old.expires.is_none_or(|end| end > now);
        has_changed |= !stays && old.expires.is_some();
        if is_same {
            cookie.created = old.created;
        }
        stays
    });
    if cookie.expires.is_none_or(|end| end > now) {
        has_changed |= cookie.expires.is_some();
        all.push(cookie);
    }
    if is_saved && has_changed {
        let lines: Vec<String> = all.iter().filter_map(Cookie::line).collect();
        write_file(&lines.concat());
    }
    true
}

/// Those that go to that address, as in the `Cookie` header. Programs are not shown the ones that
/// are HTTP only.
pub fn matching(
    jar: u64,
    host: &str,
    path: &str,
    secure: bool,
    for_program: bool,
) -> Option<String> {
    let host = host.to_ascii_lowercase();
    let now = dates::now();
    let mut all = JAR.lock();
    if jar == COMMON {
        refresh(&mut all);
    }
    let mut found: Vec<&Cookie> = all
        .iter()
        .filter(|cookie| {
            let same_place = match cookie.inside {
                true => in_domain(&host, &cookie.domain),
                false => host == cookie.domain,
            };
            cookie.jar == jar
                && same_place
                && in_path(path, &cookie.path)
                && (secure || !cookie.secure)
                && !(for_program && cookie.only_http)
                && cookie.expires.is_none_or(|end| end > now)
        })
        .collect();
    // Those with more specific folders first.
    found.sort_by_key(|cookie| (core::cmp::Reverse(cookie.path.len()), cookie.created));
    let texts: Vec<String> = found
        .iter()
        .map(|cookie| match cookie.name.is_empty() {
            true => cookie.value.to_string(),
            false => alloc::format!("{}={}", cookie.name, cookie.value),
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("; "))
}

/// Its session has been closed.
pub fn empty(jar: u64) {
    JAR.lock().retain(|cookie| cookie.jar != jar);
}
