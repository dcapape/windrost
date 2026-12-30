//! The networks that are heard, and the current one.

use super::{
    INFRASTRUCTURE, Result, ask, bytes_of, check, code, give, information, list_of, units,
};
use crate::error;
use crate::interfaces::Guid;
use alloc::vec::Vec;
use comun::nt::{Status, WifiNetwork, wifi as nt};
use core::mem::offset_of;
use wifi::element::{self, kind as piece};
use wifi::security::{Kind, Method};
use wifi::service::{self, Known, Request};
use wifi::{Band, Channel, Mac};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtListWifi(networks: *mut WifiNetwork, most: u32, count: *mut u32) -> Status;
    fn NtQuerySystemTime(time: *mut i64) -> Status;
}

/// `DOT11_SSID`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    size: u32,
    bytes: [u8; 32],
}

impl Name {
    pub fn new(name: &[u8]) -> Self {
        let mut bytes = [0; 32];
        let size = name.len().min(bytes.len());
        bytes[..size].copy_from_slice(&name[..size]);
        Self {
            size: size as u32,
            bytes,
        }
    }

    pub unsafe fn read(from: *const Self) -> Result<Option<Self>> {
        if from.is_null() {
            return Ok(None);
        }
        // SAFETY: the caller guarantees it.
        let name = unsafe { from.read_unaligned() };
        match name.size as usize > name.bytes.len() {
            true => Err(error::INVALID_PARAMETER),
            false => Ok(Some(name)),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.size as usize]
    }
}

/// `DOT11_PHY_TYPE`: the way in which it transmits.
pub mod way {
    pub const OFDM: u32 = 4;
    pub const HIGH_RATE: u32 = 5;
    pub const ERP: u32 = 6;
    pub const HT: u32 = 7;
    pub const VHT: u32 = 8;
    pub const HE: u32 = 10;
    pub const EHT: u32 = 11;
}

fn all() -> Vec<WifiNetwork> {
    /// The kernel does not remember more.
    const MOST: usize = 256;
    let mut all = alloc::vec![WifiNetwork::default(); MOST];
    let mut count = 0;
    // SAFETY: that is how many fit.
    let status = unsafe { NtListWifi(all.as_mut_ptr(), MOST as u32, &mut count) };
    all.truncate(if status == Status::SUCCESS {
        count as usize
    } else {
        0
    });
    all
}

/// The one that it is in, or coming into.
pub fn current() -> Option<WifiNetwork> {
    let information = information();
    let is_in = information.state != nt::OUT;
    all()
        .into_iter()
        .find(|one| is_in && one.mac == information.network)
}

fn elements(network: &WifiNetwork) -> &[u8] {
    &network.elements[..(network.elements_size as usize).min(network.elements.len())]
}

fn name(network: &WifiNetwork) -> Name {
    Name {
        size: network.name_size.min(32),
        bytes: network.name,
    }
}

/// The most modern one that it says that it understands.
fn way(network: &WifiNetwork) -> u32 {
    const HT: u8 = 45;
    const VHT: u8 = 191;
    const EXTENDED: u8 = 255;
    let mut best = match network.band {
        0 => way::HIGH_RATE,
        _ => way::OFDM,
    };
    for one in element::read(elements(network)) {
        let found = match (one.kind, one.body.first()) {
            (HT, _) => way::HT,
            (VHT, _) => way::VHT,
            (EXTENDED, Some(35)) => way::HE,
            (EXTENDED, Some(108)) => way::EHT,
            // Any that the oldest ones do not have.
            (piece::RATES | piece::MORE_RATES, _) if network.band == 0 => {
                let old = [2, 4, 11, 22];
                match one.body.iter().all(|rate| old.contains(&(rate & 127))) {
                    true => continue,
                    false => way::ERP,
                }
            }
            _ => continue,
        };
        best = best.max(found);
    }
    best
}

/// From 0, with -100 dBm, to 100, with -50.
fn quality(signal: i32) -> u32 {
    (2 * (signal + 100)).clamp(0, 100) as u32
}

/// The way of coming in and of encrypting (`DOT11_AUTH_ALGORITHM` and `DOT11_CIPHER_ALGORITHM`).
fn security(network: &WifiNetwork) -> (u32, u32) {
    const NONE: u32 = 0;
    const TKIP: u32 = 2;
    const CCMP: u32 = 4;
    const WEP: u32 = 257;
    match network.kind {
        nt::IS_OPEN => (1, NONE),
        nt::IS_PASSWORD | nt::IS_PASSWORD_SHA256 => (7, CCMP),
        nt::IS_SAE => (9, CCMP),
        nt::IS_ENHANCED => (10, CCMP),
        nt::IS_OLD => {
            const VENDOR: u8 = 221;
            const FIRST_WPA: [u8; 4] = [0x00, 0x50, 0xF2, 1];
            let mut all = element::read(elements(network));
            let is_wpa = all.any(|one| one.kind == VENDOR && one.body.starts_with(&FIRST_WPA));
            if is_wpa { (4, TKIP) } else { (1, WEP) }
        }
        _ => (6, CCMP),
    }
}

/// If it has a way of coming in that is understood here.
fn kind(network: &WifiNetwork) -> Option<Kind> {
    match network.kind {
        nt::IS_OPEN => Some(Kind::Open),
        nt::IS_PASSWORD => Some(Kind::Password(Method::Password)),
        nt::IS_PASSWORD_SHA256 => Some(Kind::Password(Method::PasswordSha256)),
        nt::IS_SAE => Some(Kind::Password(Method::Sae)),
        _ => None,
    }
}

fn is_for(profile: &Known, network: &WifiNetwork) -> bool {
    let is_accepted = kind(network).is_some_and(|kind| profile.security.accepts(kind));
    profile.network == name(network).bytes() && is_accepted
}

// --- The current one ---

/// `WLAN_CONNECTION_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attributes {
    state: u32,
    mode: u32,
    profile: [u16; 256],
    name: Name,
    kind: u32,
    point: Mac,
    gap: [u8; 2],
    way: u32,
    way_index: u32,
    quality: u32,
    receive_rate: u32,
    transmit_rate: u32,
    is_secure: u32,
    is_company: u32,
    authentication: u32,
    cipher: u32,
}

const _: () = {
    assert!(size_of::<Attributes>() == 604 && offset_of!(Attributes, way) == 568);
    assert!(offset_of!(Attributes, is_secure) == 588);
};

impl Attributes {
    pub fn new(state: u32, status: &service::Status, network: &WifiNetwork) -> Self {
        let (authentication, cipher) = security(network);
        Self {
            state,
            mode: status.mode,
            profile: units(&status.profile),
            name: name(network),
            kind: INFRASTRUCTURE,
            point: network.mac,
            gap: [0; 2],
            way: way(network),
            way_index: 0,
            quality: quality(network.signal),
            // Not known: the card does not say them yet.
            receive_rate: 0,
            transmit_rate: 0,
            is_secure: (network.kind != nt::IS_OPEN).into(),
            is_company: 0,
            authentication,
            cipher,
        }
    }
}

// --- The list to choose from ---

/// `WLAN_AVAILABLE_NETWORK`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Available {
    profile: [u16; 256],
    name: Name,
    kind: u32,
    points: u32,
    can_connect: u32,
    why_not: u32,
    ways_count: u32,
    ways: [u32; 8],
    has_more_ways: u32,
    quality: u32,
    is_secure: u32,
    authentication: u32,
    cipher: u32,
    flags: u32,
    reserved: u32,
}

const _: () = assert!(size_of::<Available>() == 628 && offset_of!(Available, flags) == 620);

impl Available {
    const CONNECTED: u32 = 1;
    const HAS_PROFILE: u32 = 2;

    fn new(network: &WifiNetwork, profiles: &[Known]) -> Self {
        const NOT_COMPATIBLE: u32 = 131_073;
        let profile = profiles.iter().find(|one| is_for(one, network));
        let (authentication, cipher) = security(network);
        let can_connect = kind(network).is_some();
        Self {
            profile: units(profile.map_or("", |one| &one.name)),
            name: name(network),
            kind: INFRASTRUCTURE,
            points: 0,
            can_connect: can_connect.into(),
            why_not: if can_connect { 0 } else { NOT_COMPATIBLE },
            ways_count: 0,
            ways: [0; 8],
            has_more_ways: 0,
            quality: 0,
            is_secure: (network.kind != nt::IS_OPEN).into(),
            authentication,
            cipher,
            flags: if profile.is_some() {
                Self::HAS_PROFILE
            } else {
                0
            },
            reserved: 0,
        }
    }

    /// Another access point of the same network.
    fn add(&mut self, network: &WifiNetwork, is_current: bool) {
        self.points += 1;
        self.quality = self.quality.max(quality(network.signal));
        if is_current {
            self.flags |= Self::CONNECTED;
        }
        let count = self.ways_count as usize;
        let way = way(network);
        if !self.ways[..count].contains(&way) && count < self.ways.len() {
            self.ways[count] = way;
            self.ways_count += 1;
        }
    }
}

fn available() -> Result<Vec<Available>> {
    let profiles = ask(&Request::Profiles).map_err(|refusal| refusal.error)?;
    let profiles = service::read_known(&profiles).ok_or(error::SERVICE_NOT_ACTIVE)?;
    let information = information();
    let current = (information.state == nt::CONNECTED).then_some(information.network);
    let mut found: Vec<Available> = Vec::new();
    for network in &all() {
        let (own_name, own_security) = (name(network), security(network));
        let is_same = |one: &Available| {
            one.name == own_name && (one.authentication, one.cipher) == own_security
        };
        let place = found.iter().position(is_same).unwrap_or_else(|| {
            found.push(Available::new(network, &profiles));
            found.len() - 1
        });
        found[place].add(network, current == Some(network.mac));
    }
    // The one in use, those that are known and the ones that are best heard.
    found.sort_by_key(|one| {
        let is = |flag| one.flags & flag == 0;
        let first = (is(Available::CONNECTED), is(Available::HAS_PROFILE));
        (first, u32::MAX - one.quality)
    });
    Ok(found)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetAvailableNetworkList(
    handle: u64,
    card: *const Guid,
    _flags: u32,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved)
            .and_then(|()| available())
            .and_then(|all| give(&list_of(&all), target))
    })
}

/// `WLAN_AVAILABLE_NETWORK_V2`: the same, and what the networks of public places say.
#[repr(C)]
#[derive(Clone, Copy)]
struct Available2 {
    /// Without its last field.
    start: [u8; size_of::<Available>() - 4],
    options: u8,
    group: Mac,
    gap: u8,
    venue: [u8; 4],
    reserved: u32,
}

const _: () = assert!(size_of::<Available2>() == 640);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetAvailableNetworkList2(
    handle: u64,
    card: *const Guid,
    _flags: u32,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    let more = |one: &Available| {
        let mut start = [0; size_of::<Available>() - 4];
        let size = start.len();
        start.copy_from_slice(&bytes_of(one)[..size]);
        Available2 {
            start,
            options: 0,
            group: [0; 6],
            gap: 0,
            venue: [0; 4],
            reserved: 0,
        }
    };
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved)
            .and_then(|()| available())
            .and_then(|all| {
                let all: Vec<Available2> = all.iter().map(more).collect();
                give(&list_of(&all), target)
            })
    })
}

// --- Each access point ---

/// `WLAN_BSS_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    name: Name,
    way_index: u32,
    mac: Mac,
    gap: [u8; 2],
    kind: u32,
    way: u32,
    signal: i32,
    quality: u32,
    is_allowed: u8,
    gap2: u8,
    interval: u16,
    gap3: u32,
    time: u64,
    heard: u64,
    abilities: u16,
    gap4: u16,
    frequency: u32,
    rates_size: u32,
    rates: [u16; 126],
    /// From the start of this entry.
    elements: u32,
    elements_size: u32,
}

const _: () = {
    assert!(size_of::<Point>() == 360 && offset_of!(Point, time) == 72);
    assert!(offset_of!(Point, frequency) == 92 && offset_of!(Point, elements) == 352);
};

impl Point {
    fn new(network: &WifiNetwork, now: i64) -> Self {
        /// In units of the clock.
        const MILLISECOND: i64 = 10_000;
        let mut rates = [0; 126];
        let mut size = 0;
        for one in element::read(elements(network)) {
            if ![piece::RATES, piece::MORE_RATES].contains(&one.kind) {
                continue;
            }
            for &rate in one.body {
                if size < rates.len() {
                    // The high bit says that whoever comes in has to understand it.
                    rates[size] = u16::from(rate & 127) | u16::from(rate & 128) << 8;
                    size += 1;
                }
            }
        }
        let bands = [Band::Two, Band::Five, Band::Six];
        let band = bands.get(usize::from(network.band)).copied();
        let channel = band.map(|band| Channel {
            band,
            number: network.channel,
        });
        let frequency = channel.and_then(Channel::frequency).unwrap_or_default();
        Self {
            name: name(network),
            way_index: 0,
            mac: network.mac,
            gap: [0; 2],
            kind: INFRASTRUCTURE,
            way: way(network),
            signal: network.signal,
            quality: quality(network.signal),
            is_allowed: 1,
            gap2: 0,
            interval: network.interval,
            gap3: 0,
            time: 0,
            heard: (now - i64::from(network.age) * MILLISECOND) as u64,
            abilities: network.abilities,
            gap4: 0,
            frequency: u32::from(frequency) * 1000,
            rates_size: size as u32 * 2,
            rates,
            elements: 0,
            elements_size: elements(network).len() as u32,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetNetworkBssList(
    handle: u64,
    card: *const Guid,
    wanted: *const Name,
    kind: u32,
    is_secure: i32,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    const HEADER: usize = 8;
    const ANY: u32 = 3;
    let build = |wanted: Option<Name>| {
        let mut all = all();
        if let Some(wanted) = wanted {
            let is_right = |one: &WifiNetwork| {
                name(one) == wanted && (one.kind != nt::IS_OPEN) == (is_secure != 0)
            };
            all.retain(is_right);
        }
        let mut now = 0;
        // SAFETY: the pointer is valid during the call.
        unsafe { NtQuerySystemTime(&mut now) };
        let mut points: Vec<Point> = all.iter().map(|one| Point::new(one, now)).collect();
        // The elements of all of them go at the end.
        let mut place = points.len() * size_of::<Point>();
        for (index, point) in points.iter_mut().enumerate() {
            point.elements = (place - index * size_of::<Point>()) as u32;
            place += point.elements_size as usize;
        }
        let size = (HEADER + place) as u32;
        let mut bytes = Vec::with_capacity(size as usize);
        bytes.extend(size.to_le_bytes());
        bytes.extend((points.len() as u32).to_le_bytes());
        points.iter().for_each(|one| bytes.extend(bytes_of(one)));
        all.iter().for_each(|one| bytes.extend(elements(one)));
        bytes
    };
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let wanted = Name::read(wanted)?;
            if wanted.is_some() && ![INFRASTRUCTURE, ANY].contains(&kind) {
                return Err(error::NOT_SUPPORTED);
            }
            give(&build(wanted), target)
        })
    })
}

/// The first one of a `DOT11_BSSID_LIST`: it only comes in through one.
pub unsafe fn first_point(list: *const u8) -> Option<Mac> {
    const COUNT: usize = 4;
    const FIRST: usize = 12;
    if list.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees it, and says how many there are.
    unsafe {
        let count = list.add(COUNT).cast::<u32>().read_unaligned();
        (count > 0).then(|| list.add(FIRST).cast::<Mac>().read_unaligned())
    }
}
