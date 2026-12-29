//! The proxy: another server through which the connections go. It is that of the user, which is
//! where Windows keeps it, or one the program names. Those that are found by running a script are
//! not supported.

use super::{Result, error};
use crate::text::{terminated, units, wide};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

/// How connections are made.
#[derive(Clone, Default, PartialEq)]
pub enum Choice {
    /// As the user has said.
    #[default]
    User,
    Direct,
    Named(Named),
}

/// The two texts, as they are written in Windows.
#[derive(Clone, Default, PartialEq)]
pub struct Named {
    /// `servidor:puerto`, or one for each kind: `http=uno:80;https=otro:81`.
    pub servers: String,
    /// Those that are reached without it: `*.casa;10.*;<local>`.
    pub bypass: String,
}

impl Named {
    /// The one used for that kind of connection: the server and its port.
    fn server(&self, secure: bool) -> Option<(String, u16)> {
        const PORT: u16 = 80;
        let wanted = if secure { "https" } else { "http" };
        let mut all = self.servers.split([';', ' ']).filter(|one| !one.is_empty());
        let server = all.find_map(|one| match one.split_once('=') {
            Some((kind, server)) => kind.eq_ignore_ascii_case(wanted).then_some(server),
            None => Some(one),
        })?;
        let server = server.split_once("://").map_or(server, |(_, rest)| rest);
        let server = server.trim_end_matches('/');
        // Those of version 6 have more of them, but inside brackets.
        let (host, port) = match server.rsplit_once(':') {
            Some((host, port)) if !port.ends_with(']') => (host, port.parse().ok()?),
            _ => (server, PORT),
        };
        (!host.is_empty()).then(|| (host.into(), port))
    }

    /// Is that server reached without it?
    fn is_bypassed(&self, secure: bool, host: &str, port: u16) -> bool {
        let host = host.to_ascii_lowercase();
        let mut is_loopback = matches!(&host[..], "localhost" | "[::1]" | "::1")
            || host.starts_with("127.") && host.bytes().all(|c| matches!(c, b'0'..=b'9' | b'.'));
        for one in self.bypass.split([';', ' ', ',']) {
            let one = one.trim().to_ascii_lowercase();
            match &one[..] {
                "" => continue,
                "<-loopback>" => {
                    is_loopback = false;
                    continue;
                }
                "<local>" if !host.contains(['.', ':']) => return true,
                _ => {}
            }
            let (scheme, one) = one.split_once("://").unwrap_or(("", &one));
            let own = if secure { "https" } else { "http" };
            if !scheme.is_empty() && scheme != own {
                continue;
            }
            let (one, wanted) = match one.rsplit_once(':') {
                Some((one, wanted)) if wanted.parse::<u16>().is_ok() && !one.ends_with(':') => {
                    (one, wanted.parse::<u16>().ok())
                }
                _ => (one, None),
            };
            if wanted.is_none_or(|wanted| wanted == port) && is_like(one, &host) {
                return true;
            }
        }
        is_loopback
    }
}

/// `*` is any text.
fn is_like(pattern: &str, text: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(text) = text.strip_prefix(start) else {
        return false;
    };
    let mut ends = (0..=text.len()).filter(|&at| text.is_char_boundary(at));
    ends.any(|at| is_like(rest, &text[at..]))
}

impl Choice {
    /// What the functions that open a session are given.
    ///
    /// # Safety
    ///
    /// The texts end in a null or are null pointers.
    pub unsafe fn from_wide(
        access: u32,
        servers: *const u16,
        bypass: *const u16,
        default: Self,
    ) -> Result<Self> {
        // SAFETY: the caller guarantees it.
        let text = |text| String::from_utf16_lossy(unsafe { units(text) });
        Self::new(access, text(servers), text(bypass), default)
    }

    pub fn new(access: u32, servers: String, bypass: String, default: Self) -> Result<Self> {
        match access {
            access::DEFAULT => Ok(default),
            access::DIRECT => Ok(Self::Direct),
            access::NAMED if servers.trim().is_empty() => Err(error::INVALID_PARAMETER),
            access::NAMED => Ok(Self::Named(Named { servers, bypass })),
            access::AUTOMATIC => Ok(Self::User),
            _ => Err(error::INVALID_PARAMETER),
        }
    }

    /// The names, if any is used.
    pub fn named(&self) -> Option<Named> {
        match self {
            Self::Direct => None,
            Self::Named(named) => Some(named.clone()),
            Self::User => {
                let of_process = PROCESS.lock().clone();
                match of_process {
                    Some(choice) => choice.named(),
                    None => Settings::read().named(),
                }
            }
        }
    }

    /// Whom to connect to in order to reach that server, if it is not the server itself.
    pub fn way(&self, secure: bool, host: &str, port: u16) -> Option<(String, u16)> {
        let named = self.named()?;
        let server = named.server(secure)?;
        (!named.is_bypassed(secure, host, port)).then_some(server)
    }
}

/// The ways of opening a session (`INTERNET_OPEN_TYPE_*`).
pub mod access {
    pub const DEFAULT: u32 = 0;
    pub const DIRECT: u32 = 1;
    pub const NAMED: u32 = 3;
    /// In `winhttp`, that of the user. In `wininet`, without running a script to find it.
    pub const AUTOMATIC: u32 = 4;
}

/// What the program has asked for all its sessions. It is never `User`.
static PROCESS: Lock<Option<Choice>> = Lock::new(None);

pub fn set_for_process(choice: Choice) {
    *PROCESS.lock() = (choice != Choice::User).then_some(choice);
}

/// What the user has chosen.
#[derive(Default)]
pub struct Settings {
    pub is_on: bool,
    pub names: Named,
    /// Where the script that chooses one is. It is kept, but not used.
    pub script: String,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
}

const USER: u64 = 0xFFFF_FFFF_8000_0001;
const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

fn value(name: &str, flags: u32) -> Vec<u8> {
    let (path, name) = (terminated(&wide(PATH)), terminated(&wide(name)));
    let mut data = Vec::new();
    // First how much it measures, and then the value.
    for _ in 0..2 {
        let mut size = data.len() as u32;
        // SAFETY: the texts end in a null and the size of the room is given.
        let status = unsafe {
            let target: *mut u8 = match data.is_empty() {
                true => ptr::null_mut(),
                false => data.as_mut_ptr(),
            };
            let (path, name) = (path.as_ptr(), name.as_ptr());
            RegGetValueW(
                USER,
                path,
                name,
                flags,
                ptr::null_mut(),
                target.cast(),
                &mut size,
            )
        };
        if status != 0 {
            return Vec::new();
        }
        data.resize(size as usize, 0);
    }
    data
}

impl Settings {
    pub fn read() -> Self {
        const TEXT: u32 = 2;
        const NUMBER: u32 = 0x10;
        let text = |name| {
            let data = value(name, TEXT);
            let units = data
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
            let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            String::from_utf16_lossy(&units)
        };
        Self {
            is_on: value("ProxyEnable", NUMBER).iter().any(|&byte| byte != 0),
            names: Named {
                servers: text("ProxyServer"),
                bypass: text("ProxyOverride"),
            },
            script: text("AutoConfigURL"),
        }
    }

    fn named(&self) -> Option<Named> {
        let is_on = self.is_on && !self.names.servers.trim().is_empty();
        is_on.then(|| self.names.clone())
    }

    fn save(&self) -> Result {
        const TEXT: u32 = 1;
        const NUMBER: u32 = 4;
        let path = terminated(&wide(PATH));
        let save = |name: &str, kind, data: &[u8]| {
            let name = terminated(&wide(name));
            // SAFETY: the texts end in a null, and the size is that of the data.
            let status = unsafe {
                let (path, name) = (path.as_ptr(), name.as_ptr());
                RegSetKeyValueW(USER, path, name, kind, data.as_ptr(), data.len() as u32)
            };
            if status == 0 { Ok(()) } else { Err(status) }
        };
        let text = |text: &str| -> Vec<u8> {
            let units = terminated(&wide(text)).into_iter();
            units.flat_map(u16::to_le_bytes).collect()
        };
        save("ProxyServer", TEXT, &text(&self.names.servers))?;
        save("ProxyOverride", TEXT, &text(&self.names.bypass))?;
        save("AutoConfigURL", TEXT, &text(&self.script))?;
        save("ProxyEnable", NUMBER, &(self.is_on as u32).to_le_bytes())
    }
}

// --- The structures of the programs ---

/// `INTERNET_PROXY_INFO` and `WINHTTP_PROXY_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    access: u32,
    servers: u64,
    bypass: u64,
}

pub const INFO: u32 = size_of::<Info>() as u32;

/// With one or two bytes per character.
pub fn encode(text: &str, is_wide: bool) -> Vec<u8> {
    match is_wide {
        true => {
            let units = terminated(&wide(text)).into_iter();
            units.flat_map(u16::to_le_bytes).collect()
        }
        false => text.bytes().chain([0]).collect(),
    }
}

unsafe fn decode(text: u64, is_wide: bool) -> String {
    // SAFETY: the caller guarantees that it ends in a null, or that it is a null pointer.
    unsafe {
        match is_wide {
            _ if text == 0 => String::new(),
            true => String::from_utf16_lossy(units(text as *const u16)),
            false => {
                let text = core::ffi::CStr::from_ptr(text as *const _);
                String::from_utf8_lossy(text.to_bytes()).into_owned()
            }
        }
    }
}

/// A copy the program frees with `GlobalFree`. A null pointer if there is no text.
pub fn copy(text: &str, is_wide: bool) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let data = encode(text, is_wide);
    // SAFETY: that size is what has been asked for.
    unsafe {
        let block = GlobalAlloc(0, data.len());
        if block != 0 {
            (block as *mut u8).copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block
    }
}

/// # Safety
///
/// `data` is an `Info` with its texts, if it has that size.
pub unsafe fn from_info(
    data: *const u8,
    size: u32,
    is_wide: bool,
    default: Choice,
) -> Result<Choice> {
    if data.is_null() || size < INFO {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let info = data.cast::<Info>().read_unaligned();
        let (servers, bypass) = match info.access {
            access::NAMED => (decode(info.servers, is_wide), decode(info.bypass, is_wide)),
            _ => Default::default(),
        };
        Choice::new(info.access, servers, bypass, default)
    }
}

/// The structure, with each text where `place` puts it.
pub fn to_info(choice: &Choice, mut place: impl FnMut(&str) -> u64) -> Info {
    match choice.named() {
        None => Info {
            access: access::DIRECT,
            servers: 0,
            bypass: 0,
        },
        Some(named) => Info {
            access: access::NAMED,
            servers: place(&named.servers),
            bypass: place(&named.bypass),
        },
    }
}

/// Gives the structure with its texts right after it.
///
/// # Safety
///
/// There is as much room in `target` as `size` says.
pub unsafe fn give_info(choice: &Choice, target: *mut u8, size: *mut u32, is_wide: bool) -> Result {
    let mut data = alloc::vec![0; INFO as usize];
    let info = to_info(choice, |text| {
        let at = data.len();
        data.extend(encode(text, is_wide));
        // They have to be aligned.
        data.resize(data.len().next_multiple_of(2), 0);
        target as u64 + at as u64
    });
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = core::mem::replace(&mut *size, data.len() as u32);
        if target.is_null() || (room as usize) < data.len() {
            return Err(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        target.cast::<Info>().write_unaligned(info);
    }
    Ok(())
}

// --- One by one ---

/// `INTERNET_PER_CONN_OPTION_LIST`.
#[repr(C)]
pub struct List {
    size: u32,
    connection: u64,
    count: u32,
    error: u32,
    all: *mut One,
}

/// `INTERNET_PER_CONN_OPTION`.
#[repr(C)]
#[derive(Clone, Copy)]
struct One {
    what: u32,
    value: u64,
}

/// `INTERNET_PER_CONN_*`, and what the first one is made of.
mod one {
    pub const FLAGS: u32 = 1;
    pub const SERVERS: u32 = 2;
    pub const BYPASS: u32 = 3;
    pub const SCRIPT: u32 = 4;
    pub const FLAGS_SHOWN: u32 = 10;

    pub const DIRECT: u64 = 1;
    pub const PROXY: u64 = 2;
    pub const BY_SCRIPT: u64 = 4;
}

/// # Safety
///
/// It is a `List` with as many elements as it says.
unsafe fn elements(source: *const u8) -> Result<Vec<(*mut One, One)>> {
    if source.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let list = source.cast::<List>().read_unaligned();
        if list.all.is_null() {
            return Err(error::INVALID_PARAMETER);
        }
        let all = (0..list.count as usize).map(|at| list.all.add(at));
        Ok(all.map(|one| (one, one.read_unaligned())).collect())
    }
}

/// Fills in what is asked for. Without a session it is about the user.
///
/// # Safety
///
/// It is a `List` with as many elements as it says.
pub unsafe fn query_list(source: *const u8, choice: Option<&Choice>, is_wide: bool) -> Result {
    let settings = match choice {
        None | Some(Choice::User) => Settings::read(),
        Some(choice) => {
            let names = choice.named();
            Settings {
                is_on: names.is_some(),
                names: names.unwrap_or_default(),
                script: String::new(),
            }
        }
    };
    // SAFETY: the caller guarantees it.
    for (place, asked) in unsafe { elements(source)? } {
        let flag = |is_on: bool, flag: u64| if is_on { flag } else { 0 };
        let value = match asked.what {
            one::FLAGS | one::FLAGS_SHOWN => {
                one::DIRECT
                    | flag(settings.is_on, one::PROXY)
                    | flag(!settings.script.is_empty(), one::BY_SCRIPT)
            }
            one::SERVERS => copy(&settings.names.servers, is_wide),
            one::BYPASS => copy(&settings.names.bypass, is_wide),
            one::SCRIPT => copy(&settings.script, is_wide),
            // The rest are about finding one automatically.
            _ => 0,
        };
        // SAFETY: same as above.
        unsafe { (&raw mut (*place).value).write_unaligned(value) };
    }
    Ok(())
}

/// Changes what is given. For a session, says what it has to use; without one, it is kept for the
/// user.
///
/// # Safety
///
/// It is a `List` with as many elements as it says, and their texts end in a null.
pub unsafe fn set_list(
    source: *const u8,
    choice: Option<&Choice>,
    is_wide: bool,
) -> Result<Option<Choice>> {
    let mut settings = match choice {
        None => Settings::read(),
        Some(_) => Settings::default(),
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        for (_, given) in elements(source)? {
            match given.what {
                one::FLAGS | one::FLAGS_SHOWN => {
                    // Only the low half is of this value.
                    settings.is_on = given.value & one::PROXY != 0;
                    if given.value & one::BY_SCRIPT == 0 {
                        settings.script.clear();
                    }
                }
                one::SERVERS => settings.names.servers = decode(given.value, is_wide),
                one::BYPASS => settings.names.bypass = decode(given.value, is_wide),
                one::SCRIPT => settings.script = decode(given.value, is_wide),
                _ => {}
            }
        }
    }
    if choice.is_none() {
        settings.save()?;
        return Ok(None);
    }
    Ok(Some(settings.named().map_or(Choice::Direct, Choice::Named)))
}
