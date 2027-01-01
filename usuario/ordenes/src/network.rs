//! The network card, for `netsh.exe` and `ipconfig.exe`: what the system knows of it, and changing
//! what has been chosen. There is only one.

use crate::{Result, failure};
use comun::nt::{NetworkInformation, NetworkSettings, Status};
use std::ffi::{CStr, c_char, c_void};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(library: usize, name: *const c_char) -> *const c_void;
    fn LoadLibraryA(name: *const c_char) -> usize;
}

/// The name it has until someone gives it another one.
const NAME: &str = "Ethernet";
const WIRELESS_NAME: &str = "Wi-Fi";
/// What `iphlpapi.dll` says when no DHCP server answers.
const TIMEOUT: u32 = 121;

/// Most of the functions that are searched this way are only in windrost.
pub fn function(library: &CStr, name: &CStr) -> Result<*const c_void> {
    // SAFETY: the texts end in a null.
    let found = unsafe { GetProcAddress(LoadLibraryA(library.as_ptr()), name.as_ptr()) };
    match found.is_null() {
        true => Err(failure(1, "Esto solo funciona en windrost.")),
        false => Ok(found),
    }
}

/// `None` if there is no card.
pub fn information() -> Result<Option<NetworkInformation>> {
    type Query = extern "system" fn(*mut NetworkInformation, *const i64) -> Status;
    let query = function(c"ntdll.dll", c"NtQueryNetwork")?;
    // SAFETY: it is the signature that `ntdll.dll` gives it.
    let query: Query = unsafe { std::mem::transmute(query) };
    let mut found = NetworkInformation::default();
    // With an address or without it, what there is at this moment.
    let status = query(&mut found, &0);
    let is_there = [Status::SUCCESS, Status::TIMEOUT].contains(&status);
    Ok(is_there.then_some(found))
}

/// The card, which has to be there.
pub fn card() -> Result<NetworkInformation> {
    information()?.ok_or_else(|| failure(1, "No hay ninguna tarjeta de red."))
}

fn finish(status: u32) -> Result {
    match status {
        0 => Ok(()),
        TIMEOUT => Err(failure(1, "No ha contestado ningún servidor DHCP.")),
        error => Err(failure(1, io::Error::from_raw_os_error(error as i32))),
    }
}

/// Uses some settings from now on, and also after restarting.
pub fn set(settings: &NetworkSettings) -> Result {
    crate::elevation::need()?;
    let set = function(c"iphlpapi.dll", c"MiosSetNetwork")?;
    // SAFETY: it is the signature that `iphlpapi.dll` gives it.
    let set: extern "system" fn(*const NetworkSettings) -> u32 =
        unsafe { std::mem::transmute(set) };
    finish(set(settings))
}

/// Of which kind the network is, from now on and every time the card is in it.
pub fn set_category(is_private: bool) -> Result {
    crate::elevation::need()?;
    let set = function(c"iphlpapi.dll", c"MiosSetCategory")?;
    // SAFETY: same as above.
    let set: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(set) };
    finish(set(is_private.into()))
}

/// Uses the saved ones.
pub fn load() -> Result {
    let load = function(c"iphlpapi.dll", c"MiosLoadNetwork")?;
    // SAFETY: same as above.
    let load: extern "system" fn() -> u32 = unsafe { std::mem::transmute(load) };
    finish(load())
}

/// Asks the DHCP server again, or gives the address back.
pub fn renew(is_release: bool) -> Result {
    crate::elevation::need()?;
    let name = if is_release {
        c"IpReleaseAddress"
    } else {
        c"IpRenewAddress"
    };
    let ask = function(c"iphlpapi.dll", name)?;
    // `IP_ADAPTER_INDEX_MAP`: the number and the name.
    let mut map = [0u32; 65];
    map[0] = comun::nt::network::CARD;
    // SAFETY: same as above.
    let ask: extern "system" fn(*const u32) -> u32 = unsafe { std::mem::transmute(ask) };
    finish(ask(map.as_ptr()))
}

/// Forgets the answers of the name servers.
pub fn forget_names() -> Result {
    let forget = function(c"dnsapi.dll", c"DnsFlushResolverCache")?;
    // SAFETY: same as above.
    let forget: extern "system" fn() -> i32 = unsafe { std::mem::transmute(forget) };
    match forget() {
        0 => Err(io::Error::last_os_error().into()),
        _ => Ok(()),
    }
}

pub fn is_wireless(found: &NetworkInformation) -> bool {
    found.flags & comun::nt::network::IS_WIRELESS != 0
}

/// Whether it is in no network.
pub fn is_down(found: &NetworkInformation) -> bool {
    found.flags & comun::nt::network::IS_DOWN != 0
}

/// How the user calls the card.
pub fn name(found: &NetworkInformation) -> String {
    let settings = &found.settings;
    let end = settings.name.iter().position(|&unit| unit == 0);
    match end.unwrap_or(settings.name.len()) {
        0 if is_wireless(found) => WIRELESS_NAME.into(),
        0 => NAME.into(),
        end => String::from_utf16_lossy(&settings.name[..end]),
    }
}

/// Another name. The empty one is that of the start.
pub fn set_name(settings: &mut NetworkSettings, name: &str) -> Result {
    let units: Vec<u16> = name.encode_utf16().collect();
    let is_bad = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
    if units.len() >= settings.name.len() || name.contains(is_bad) {
        return Err(failure(1, format!("«{name}» no vale como nombre.")));
    }
    settings.name = [0; 40];
    settings.name[..units.len()].copy_from_slice(&units);
    Ok(())
}

/// Those that are not zero, in writing.
pub fn short(all: &[[u8; 4]]) -> Vec<String> {
    let all = all.iter().filter(|one| **one != [0; 4]);
    all.map(|&one| Ipv4Addr::from(one).to_string()).collect()
}

pub fn long(all: &[[u8; 16]]) -> Vec<String> {
    let all = all.iter().filter(|one| **one != [0; 16]);
    all.map(|&one| Ipv6Addr::from(one).to_string()).collect()
}
