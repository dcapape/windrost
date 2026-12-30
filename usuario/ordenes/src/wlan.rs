//! The wifi networks, for `netsh wlan`, through `wlanapi.dll`.

use crate::network::function;
use crate::{Result, failure};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::{mem, slice};

pub type Guid = [u8; 16];

#[repr(C)]
#[derive(Clone, Copy)]
struct Interface {
    id: Guid,
    description: [u16; 256],
    state: u32,
}

/// `WLAN_AVAILABLE_NETWORK`, with the name of the network as its size and its bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Network {
    profile: [u16; 256],
    pub name_size: u32,
    pub name: [u8; 32],
    kind: u32,
    points: u32,
    pub can_connect: u32,
    pub why_not: u32,
    ways: [u32; 10],
    pub quality: u32,
    is_secure: u32,
    pub authentication: u32,
    pub cipher: u32,
    pub flags: u32,
    reserved: u32,
}

/// `WLAN_BSS_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub name_size: u32,
    pub name: [u8; 32],
    way_index: u32,
    pub mac: [u8; 6],
    kind: u32,
    pub way: u32,
    pub signal: i32,
    pub quality: u32,
    is_allowed: u8,
    interval: u16,
    time: u64,
    heard: u64,
    abilities: u16,
    pub frequency: u32,
    rates: [u32; 64],
    elements: [u32; 2],
}

/// `WLAN_CONNECTION_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Current {
    pub state: u32,
    pub mode: u32,
    pub profile: [u16; 256],
    pub name_size: u32,
    pub name: [u8; 32],
    kind: u32,
    pub mac: [u8; 6],
    pub way: u32,
    way_index: u32,
    pub quality: u32,
    rates: [u32; 2],
    is_secure: u32,
    is_company: u32,
    pub authentication: u32,
    pub cipher: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Profile {
    name: [u16; 256],
    flags: u32,
}

#[repr(C)]
struct Parameters {
    mode: u32,
    profile: *const u16,
    name: *const c_void,
    points: *const c_void,
    kind: u32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<Interface>() == 532 && size_of::<Network>() == 628);
    assert!(size_of::<Point>() == 360 && size_of::<Current>() == 604);
    assert!(size_of::<Parameters>() == 40);
};

pub fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// The name of a network, which could be any bytes.
pub fn network_name(size: u32, bytes: &[u8; 32]) -> String {
    String::from_utf8_lossy(&bytes[..(size as usize).min(32)]).into_owned()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Calls a function of `wlanapi.dll`.
macro_rules! call {
    ($name:literal: fn($($argument:expr => $kind:ty),*) -> $result:ty) => {{
        let found = function(c"wlanapi.dll", $name)?;
        // SAFETY: it is the signature that Microsoft documents.
        let found: extern "system" fn($($kind),*) -> $result = unsafe { mem::transmute(found) };
        found($($argument),*)
    }};
}

/// What goes wrong, and why, if it is about a profile.
fn finish(error: u32) -> Result {
    let text = match error {
        0 => return Ok(()),
        183 => "Ya hay un perfil con ese nombre.".into(),
        1062 => "No hay ninguna tarjeta wifi, o no está en marcha su servicio.".into(),
        1168 => "No existe ese perfil.".into(),
        1206 => "El perfil no es válido.".into(),
        5023 => "La tarjeta wifi está apagada, o no está conectada.".into(),
        error => std::io::Error::from_raw_os_error(error as i32).to_string(),
    };
    Err(failure(1, text))
}

pub fn reason(code: u32) -> Result<String> {
    let mut units = [0u16; 256];
    let size = units.len() as u32;
    call!(c"WlanReasonCodeToString": fn(
        code => u32, size => u32, units.as_mut_ptr() => *mut u16, 0 => usize
    ) -> u32);
    Ok(text(&units))
}

/// A block that `wlanapi.dll` has given.
struct Block(*mut u8);

impl Block {
    /// The lists have how many there are, and the elements in their second eight bytes.
    fn list<T: Copy>(&self) -> Vec<T> {
        // SAFETY: only the lists of the functions that give them are read this way.
        unsafe {
            let count = self.0.cast::<u32>().read_unaligned() as usize;
            let first = self.0.add(8).cast::<T>();
            (0..count)
                .map(|at| first.add(at).read_unaligned())
                .collect()
        }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let free = || -> Result {
            call!(c"WlanFreeMemory": fn(self.0 => *mut u8) -> ());
            Ok(())
        };
        // Without the function there would be no block either.
        _ = free();
    }
}

/// The only card, open.
pub struct Card {
    pub handle: usize,
    pub id: Guid,
    pub description: String,
    pub state: u32,
}

impl Card {
    pub fn open() -> Result<Self> {
        // It would change the wifi of a real Windows.
        function(c"ntdll.dll", c"NtQueryWifi")?;
        let (mut version, mut handle, mut block) = (0, 0, null_mut());
        finish(call!(c"WlanOpenHandle": fn(
            2 => u32, 0 => usize, &mut version => *mut u32, &mut handle => *mut usize
        ) -> u32))?;
        finish(call!(c"WlanEnumInterfaces": fn(
            handle => usize, 0 => usize, &mut block => *mut *mut u8
        ) -> u32))?;
        let all = Block(block).list::<Interface>();
        let first = all
            .first()
            .ok_or_else(|| failure(1, "No hay ninguna tarjeta wifi."))?;
        Ok(Self {
            handle,
            id: first.id,
            description: text(&first.description),
            state: first.state,
        })
    }

    fn query(&self, what: u32) -> Result<(Block, usize)> {
        let (mut size, mut block) = (0, null_mut());
        finish(call!(c"WlanQueryInterface": fn(
            self.handle => usize, &self.id => *const Guid, what => u32, 0 => usize,
            &mut size => *mut u32, &mut block => *mut *mut u8, null_mut() => *mut u32
        ) -> u32))?;
        Ok((Block(block), size as usize))
    }

    /// `None` if it is in no network.
    pub fn current(&self) -> Result<Option<Current>> {
        const CONNECTION: u32 = 7;
        const DISCONNECTED: u32 = 4;
        if self.state == DISCONNECTED {
            return Ok(None);
        }
        // It may have just left.
        let Ok((block, size)) = self.query(CONNECTION) else {
            return Ok(None);
        };
        // SAFETY: the size is checked.
        Ok((size == size_of::<Current>())
            .then(|| unsafe { block.0.cast::<Current>().read_unaligned() }))
    }

    pub fn is_on(&self) -> Result<bool> {
        const RADIO: u32 = 4;
        const ON: u32 = 1;
        let (block, size) = self.query(RADIO)?;
        // SAFETY: the size is that of the block.
        let numbers = unsafe { slice::from_raw_parts(block.0.cast::<u32>(), size / 4) };
        Ok(numbers.get(2) == Some(&ON))
    }

    pub fn networks(&self) -> Result<Vec<Network>> {
        let mut block = null_mut();
        finish(call!(c"WlanGetAvailableNetworkList": fn(
            self.handle => usize, &self.id => *const Guid, 0 => u32, 0 => usize,
            &mut block => *mut *mut u8
        ) -> u32))?;
        Ok(Block(block).list())
    }

    pub fn points(&self) -> Result<Vec<Point>> {
        let mut block = null_mut();
        finish(call!(c"WlanGetNetworkBssList": fn(
            self.handle => usize, &self.id => *const Guid, 0 => usize, 3 => u32, 0 => i32,
            0 => usize, &mut block => *mut *mut u8
        ) -> u32))?;
        let block = Block(block);
        // SAFETY: here, the first number is the size of everything.
        let count = unsafe { block.0.cast::<u32>().add(1).read_unaligned() } as usize;
        // SAFETY: and the second one, how many there are.
        let read = |at| unsafe { block.0.add(8).cast::<Point>().add(at).read_unaligned() };
        Ok((0..count).map(read).collect())
    }

    pub fn scan(&self) -> Result {
        finish(call!(c"WlanScan": fn(
            self.handle => usize, &self.id => *const Guid, 0 => usize, 0 => usize, 0 => usize
        ) -> u32))
    }

    pub fn profiles(&self) -> Result<Vec<String>> {
        let mut block = null_mut();
        finish(call!(c"WlanGetProfileList": fn(
            self.handle => usize, &self.id => *const Guid, 0 => usize, &mut block => *mut *mut u8
        ) -> u32))?;
        let all = Block(block).list::<Profile>();
        Ok(all.iter().map(|one| text(&one.name)).collect())
    }

    /// Its XML.
    pub fn profile(&self, name: &str, is_plain: bool) -> Result<String> {
        const PLAIN: u32 = 4;
        let mut flags = if is_plain { PLAIN } else { 0 };
        let mut xml: *mut u16 = null_mut();
        let name = wide(name);
        finish(call!(c"WlanGetProfile": fn(
            self.handle => usize, &self.id => *const Guid, name.as_ptr() => *const u16, 0 => usize,
            &mut xml => *mut *mut u16, &mut flags => *mut u32, null_mut() => *mut u32
        ) -> u32))?;
        let block = Block(xml.cast());
        // SAFETY: it ends in a null.
        unsafe {
            let units = block.0.cast::<u16>();
            let size = (0..).take_while(|&at| *units.add(at) != 0).count();
            Ok(String::from_utf16_lossy(slice::from_raw_parts(units, size)))
        }
    }

    pub fn set_profile(&self, xml: &str) -> Result {
        const BAD_PROFILE: u32 = 1206;
        let (xml, mut why) = (wide(xml), 0);
        let error = call!(c"WlanSetProfile": fn(
            self.handle => usize, &self.id => *const Guid, 0 => u32, xml.as_ptr() => *const u16,
            null() => *const u16, 1 => i32, 0 => usize, &mut why => *mut u32
        ) -> u32);
        match error {
            BAD_PROFILE => Err(failure(1, reason(why)?)),
            error => finish(error),
        }
    }

    pub fn delete_profile(&self, name: &str) -> Result {
        let name = wide(name);
        finish(call!(c"WlanDeleteProfile": fn(
            self.handle => usize, &self.id => *const Guid, name.as_ptr() => *const u16, 0 => usize
        ) -> u32))
    }

    pub fn place_profile(&self, name: &str, position: u32) -> Result {
        let name = wide(name);
        finish(call!(c"WlanSetProfilePosition": fn(
            self.handle => usize, &self.id => *const Guid, name.as_ptr() => *const u16,
            position => u32, 0 => usize
        ) -> u32))
    }

    pub fn connect(&self, profile: &str) -> Result {
        let profile = wide(profile);
        let parameters = Parameters {
            mode: 0,
            profile: profile.as_ptr(),
            name: null(),
            points: null(),
            kind: 1,
            flags: 0,
        };
        finish(call!(c"WlanConnect": fn(
            self.handle => usize, &self.id => *const Guid, &parameters => *const Parameters,
            0 => usize
        ) -> u32))
    }

    pub fn disconnect(&self) -> Result {
        finish(call!(c"WlanDisconnect": fn(
            self.handle => usize, &self.id => *const Guid, 0 => usize
        ) -> u32))
    }

    pub fn set_automatic(&self, is_automatic: bool) -> Result {
        const AUTOMATIC: u32 = 1;
        let value = i32::from(is_automatic);
        finish(call!(c"WlanSetInterface": fn(
            self.handle => usize, &self.id => *const Guid, AUTOMATIC => u32, 4 => u32,
            &value => *const i32, 0 => usize
        ) -> u32))
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        let close = || -> Result<u32> {
            Ok(call!(c"WlanCloseHandle": fn(self.handle => usize, 0 => usize) -> u32))
        };
        _ = close();
    }
}
