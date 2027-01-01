//! The networks this computer has been in, and which of them are private. They are kept in the
//! registry where Windows keeps them and in the same way, and told from each other by the physical
//! address of the router and, if it is a wireless one, by the name. The kernel only knows the one it
//! is in, and takes it for a public one until something here says otherwise: `services.exe` watches
//! it, as the network list service does in Windows.

use crate::settings::{MACHINE, NUMBER, TEXT, ask, read, read_number, wide, write, write_text};
use crate::{error, network_now, wlan};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::nt::{Category, NetworkInformation, network};
use comun::random;
use core::ffi::c_void;
use core::ptr;

const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\NetworkList\Profiles";
/// What each network is recognized by.
const SIGNATURES: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\NetworkList\Signatures\Unmanaged";
/// All those of the networks recognized by their router start like this.
const SIGNATURE: &str = "010103000F0000F0080000000F0000F0";
/// And this is their number.
const BY_ROUTER: u32 = 8;

const BINARY: u32 = 3;
// `NameType`.
const WIRED: u32 = 6;
const WIRELESS: u32 = 71;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, new: *mut u64) -> u32;
    fn RegEnumKeyExW(
        key: u64,
        index: u32,
        name: *mut u16,
        length: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_length: *mut u32,
        written: *mut i64,
    ) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn CreateMutexW(security: *const c_void, is_mine: i32, name: *const u16) -> u64;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn ReleaseMutex(mutex: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn GetLocalTime(time: *mut [u8; 16]);
    fn GetSystemDefaultUILanguage() -> u16;
    fn Sleep(ms: u32);
}

/// What tells a network from the others.
#[derive(Clone, PartialEq)]
struct Place {
    router: [u8; 6],
    /// Of a wireless one.
    name: Option<String>,
}

impl Place {
    /// `None` until its router answers.
    fn of(found: &NetworkInformation) -> Option<Self> {
        let is_wireless = found.flags & network::IS_WIRELESS != 0;
        let name = || {
            let network = wlan::networks::current()?;
            let size = (network.name_size as usize).min(network.name.len());
            Some(String::from_utf8_lossy(&network.name[..size]).into_owned())
        };
        (found.router != [0; 6]).then(|| Self {
            router: found.router,
            name: is_wireless.then(name).flatten(),
        })
    }
}

/// The names of the keys inside another.
fn keys(path: &str) -> Vec<String> {
    const READ: u32 = 0x2_0019;
    let path = wide(path);
    let mut all = Vec::new();
    let mut key = 0;
    // SAFETY: the texts end in a null, the size of the room is given and the key is closed.
    unsafe {
        if RegOpenKeyExW(MACHINE, path.as_ptr(), 0, READ, &mut key) != 0 {
            return all;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let none = ptr::null_mut;
            let place = name.as_mut_ptr();
            let status = RegEnumKeyExW(
                key,
                index,
                place,
                &mut length,
                none(),
                ptr::null_mut(),
                none(),
                ptr::null_mut(),
            );
            if status != 0 {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        RegCloseKey(key);
    }
    all
}

fn read_router(path: &str) -> Option<[u8; 6]> {
    const ONLY_BINARY: u32 = 0x8;
    let (path, name) = (wide(path), wide("DefaultGatewayMac"));
    let (mut router, mut size) = ([0; 6], 6);
    // SAFETY: the texts end in a null and the size of the room is given.
    let status = unsafe {
        RegGetValueW(
            MACHINE,
            path.as_ptr(),
            name.as_ptr(),
            ONLY_BINARY,
            ptr::null_mut(),
            router.as_mut_ptr(),
            &mut size,
        )
    };
    (status == 0 && size == 6).then_some(router)
}

/// The key of the profile of a network where it has already been.
fn find(place: &Place) -> Option<String> {
    keys(SIGNATURES).into_iter().find_map(|name| {
        let signature = format!(r"{SIGNATURES}\{name}");
        if read_router(&signature)? != place.router {
            return None;
        }
        let profile = format!(r"{PROFILES}\{}", read(&signature, "ProfileGuid")?);
        let is_wireless = read_number(&profile, "NameType")? == WIRELESS;
        let is_it = match &place.name {
            Some(name) => is_wireless && read(&signature, "FirstNetwork").as_ref() == Some(name),
            None => !is_wireless,
        };
        is_it.then_some(profile)
    })
}

/// `Red`, `Red 2`… The ones of a cable have no name of their own.
fn free_name() -> String {
    const SPANISH: u16 = 0x0A;
    // SAFETY: it has no requirements.
    let name = match unsafe { GetSystemDefaultUILanguage() } & 0x3FF {
        SPANISH => "Red",
        _ => "Network",
    };
    let used: Vec<String> = keys(PROFILES)
        .iter()
        .filter_map(|key| read(&format!(r"{PROFILES}\{key}"), "ProfileName"))
        .collect();
    let mut all = (1..).map(|number| match number {
        1 => name.to_string(),
        _ => format!("{name} {number}"),
    });
    let free = all.find(|name| !used.contains(name));
    free.unwrap_or_default()
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn note_date(profile: &str, name: &str) -> u32 {
    let mut now = [0; 16];
    // SAFETY: it is a `SYSTEMTIME`, of eight numbers of 16 bits.
    unsafe { GetLocalTime(&mut now) };
    write(profile, name, BINARY, &now)
}

/// Keeps a network where it had never been, which is a public one. Returns the key of its profile.
fn add(place: &Place) -> Result<String, u32> {
    let mut numbers = [0; 48];
    random::fill(&mut numbers);
    let (guid, signature) = numbers.split_at(16);
    let guid = hexadecimal(guid);
    let guid = format!(
        "{{{}-{}-4{}-A{}-{}}}",
        &guid[..8],
        &guid[8..12],
        &guid[13..16],
        &guid[17..20],
        &guid[20..]
    );
    let profile = format!(r"{PROFILES}\{guid}");
    let signature = format!(r"{SIGNATURES}\{SIGNATURE}{}", hexadecimal(signature));
    let name = place.name.clone().unwrap_or_else(free_name);
    let kind = match place.name {
        Some(_) => WIRELESS,
        None => WIRED,
    };
    let number =
        |path: &str, name: &str, value: u32| write(path, name, NUMBER, &value.to_le_bytes());
    // The router, the last thing: without it the rest is not looked at.
    let all = [
        write_text(&profile, "ProfileName", TEXT, &name),
        write_text(&profile, "Description", TEXT, &name),
        number(&profile, "Managed", 0),
        number(&profile, "Category", 0),
        note_date(&profile, "DateCreated"),
        number(&profile, "NameType", kind),
        note_date(&profile, "DateLastConnected"),
        write_text(&signature, "ProfileGuid", TEXT, &guid),
        write_text(&signature, "Description", TEXT, &name),
        number(&signature, "Source", BY_ROUTER),
        write_text(&signature, "DnsSuffix", TEXT, "<none>"),
        write_text(&signature, "FirstNetwork", TEXT, &name),
        write(&signature, "DefaultGatewayMac", BINARY, &place.router),
    ];
    match all.into_iter().find(|status| *status != 0) {
        Some(status) => Err(status),
        None => Ok(profile),
    }
}

/// Only one program at a time looks for a network and adds it: otherwise it could be kept twice.
fn alone<T>(work: impl FnOnce() -> T) -> T {
    /// Not even if someone keeps it on purpose.
    const PATIENCE: u32 = 2000;
    const TIMEOUT: u32 = 258;
    let name = wide(r"Global\MiosNetworks");
    // SAFETY: the name ends in a null, and the handle is closed at the end.
    unsafe {
        let mutex = CreateMutexW(ptr::null(), 0, name.as_ptr());
        let is_mine = mutex != 0 && WaitForSingleObject(mutex, PATIENCE) != TIMEOUT;
        let result = work();
        if is_mine {
            ReleaseMutex(mutex);
        }
        if mutex != 0 {
            CloseHandle(mutex);
        }
        result
    }
}

fn tell(router: [u8; 6], is_private: bool) -> u32 {
    let category = Category {
        router,
        is_private: is_private.into(),
    };
    ask(network::SET_CATEGORY, (&raw const category).cast())
}

fn is_out(found: &NetworkInformation) -> bool {
    let has_address = found.address != [0; 4] || found.long.addresses[0].length != 0;
    found.settings.is_off != 0 || found.flags & network::IS_DOWN != 0 || !has_address
}

/// Only in windrost: tells the kernel of which kind each network is as soon as it is in it, and keeps
/// the new ones. It does not return: it is for `services.exe`.
#[unsafe(no_mangle)]
pub extern "system" fn MiosWatchNetworks() {
    const TURN: u32 = 500;
    /// A new one is kept if it lasts for this many turns: while the addresses are still arriving, the
    /// router may be another one.
    const TURNS: u32 = 6;
    let mut last = None;
    let mut turns = 0;
    loop {
        // SAFETY: it has no requirements.
        unsafe { Sleep(TURN) };
        let Some(found) = network_now() else { continue };
        if found.flags & network::IS_RECOGNIZED != 0 {
            last = None;
            continue;
        }
        let now = Place::of(&found);
        turns = if now == last { turns + 1 } else { 0 };
        last = now;
        let Some(place) = &last else { continue };
        let profile = alone(|| match find(place) {
            None if turns >= TURNS => add(place).ok(),
            found => found,
        });
        if let Some(profile) = profile {
            tell(place.router, read_number(&profile, "Category") == Some(1));
            note_date(&profile, "DateLastConnected");
        }
    }
}

/// Only in windrost: 1 if the network is a private one, 0 if it is a public one and 2 if it is in none.
#[unsafe(no_mangle)]
pub extern "system" fn MiosGetCategory() -> u32 {
    match network_now() {
        Some(found) if !is_out(&found) => (found.flags & network::IS_PRIVATE != 0).into(),
        _ => 2,
    }
}

/// Only in windrost: says of which kind the network is, from now on and every time it is in it. One
/// without a router cannot be recognized later: there it only lasts until it leaves it.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetCategory(is_private: u32) -> u32 {
    const TURN: u32 = 50;
    const TURNS: u32 = 3000 / TURN;
    let mut found = None;
    for _ in 0..TURNS {
        found = network_now();
        let Some(now) = &found else { break };
        let has_router = now.gateway != [0; 4] || now.long.gateway != [0; 16];
        if !is_out(now) && (now.router != [0; 6] || !has_router) {
            break;
        }
        // SAFETY: it has no requirements.
        unsafe { Sleep(TURN) };
    }
    let Some(found) = found.filter(|found| !is_out(found)) else {
        return error::NETWORK_UNREACHABLE;
    };
    let is_private = is_private != 0;
    if let Some(place) = Place::of(&found) {
        let status = alone(|| match find(&place).map_or_else(|| add(&place), Ok) {
            Ok(profile) => {
                let value = u32::from(is_private).to_le_bytes();
                write(&profile, "Category", NUMBER, &value)
            }
            Err(status) => status,
        });
        if status != 0 {
            return status;
        }
    }
    tell(found.router, is_private)
}
