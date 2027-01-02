//! Where the touchpad, the touch screen and the amplifiers are, according to the tables of the firmware. Their code is not run: the devices
//! are looked for in it, and the constants that they have inside.

use crate::pair;
use alloc::vec::Vec;

/// Where the controller of a bus is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seat {
    /// Its registers are at that physical address, as in the AMD processors.
    Memory(u64),
    /// It is a PCI device of the first bus, as in those of Intel: its number and its function.
    Pci(u8, u8),
}

/// What is known of one of these devices before talking to it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Place {
    pub controller: Seat,
    /// One laptop may come with those of several makers, and only the code knows which one it has.
    pub addresses: Vec<u8>,
    /// The registers where its description may be.
    pub descriptions: Vec<u16>,
    pub signal: Option<Signal>,
}

/// The pin with which it says that it has something to tell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Signal {
    /// The physical address of the register of that pin.
    pub register: u64,
    pub is_active_low: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Missing {
    Touchpad,
    /// There is one, but its controller is not of the kind that is understood.
    Controller,
}

/// HID over I2C.
const PROTOCOL: &[u8] = b"PNP0C50\0";
/// How Windows also calls it.
const ITS_OTHER_NAME: &[u8] = b"ACPI0C50\0";
/// The I2C and the pins of the AMD processors.
const CONTROLLER: &[u8] = b"AMDI0010\0";
const PINS: &[u8] = b"AMDI0030\0";

const DEVICE: &[u8] = &[0x5B, 0x82];
const METHOD: &[u8] = &[0x14];

/// Looks for it in the tables with code: `DSDT` and `SSDT`.
pub fn find(tables: &[&[u8]]) -> Result<Place, Missing> {
    let mut devices = devices(tables);
    let panel = devices.find(|(name, body)| is_touchpad(name) && contains(body, PROTOCOL));
    let (_, panel) = panel.ok_or(Missing::Touchpad)?;
    place(tables, panel).ok_or(Missing::Controller)
}

/// The others with the same protocol: touch screens, above all. Only themselves know what they are. The
/// second number is how many there are in controllers that are not understood.
pub fn others(tables: &[&[u8]]) -> (Vec<Place>, usize) {
    let speaks = |body: &[u8]| contains(body, PROTOCOL) || contains(body, ITS_OTHER_NAME);
    let all = devices(tables).filter(|(name, body)| {
        // What they hang from has them inside.
        let is_inner = || packages(&body[4..], DEVICE).all(|(_, inner)| !speaks(inner));
        !is_touchpad(name) && speaks(body) && is_inner()
    });
    let (mut places, mut unknown) = (Vec::new(), 0);
    for (_, body) in all {
        match place(tables, body) {
            Some(place) if !places.contains(&place) => places.push(place),
            Some(_) => {}
            None => unknown += 1,
        }
    }
    (places, unknown)
}

fn place(tables: &[&[u8]], body: &[u8]) -> Option<Place> {
    let (controller, addresses) = bus(tables, body)?;
    let signal = pin(body).and_then(|(number, is_active_low, source)| {
        Some(Signal {
            register: memory(tables, PINS, source)? + u64::from(number) * 4,
            is_active_low,
        })
    });
    Some(Place {
        controller,
        addresses,
        descriptions: descriptions(body),
        signal,
    })
}

/// The controller and the addresses of the amplifiers of the loudspeakers, if there are any of those
/// that are known: the TAS2563 of Texas Instruments, which the tables call like this.
pub fn amplifiers(tables: &[&[u8]]) -> Option<(Seat, Vec<u8>)> {
    const KIND: &[u8] = b"INT8866\0";
    let (_, body) = devices(tables).find(|(_, body)| contains(body, KIND))?;
    bus(tables, body)
}

fn devices<'a>(tables: &'a [&'a [u8]]) -> impl Iterator<Item = ([u8; 4], &'a [u8])> {
    tables.iter().flat_map(|code| packages(code, DEVICE))
}

/// The memory of a device that is known by what it is and by how the others call it.
fn memory(tables: &[&[u8]], kind: &[u8], source: [u8; 4]) -> Option<u64> {
    let mut all = devices(tables).filter(|(name, body)| *name == source && contains(body, kind));
    all.find_map(|(_, body)| fixed_memory(body))
}

/// Where the controller with that name is.
fn seat(tables: &[&[u8]], source: [u8; 4]) -> Option<Seat> {
    if let Some(place) = memory(tables, CONTROLLER, source) {
        return Some(Seat::Memory(place));
    }
    let mut all = devices(tables).filter(|(name, _)| *name == source);
    all.find_map(|(_, body)| pci_place(body))
}

/// What a PCI device says of where it is: `Name (_ADR, 0x00150001)`. Those of the system are never the
/// first one of the bus, which is what those that are somewhere else seem to be.
fn pci_place(body: &[u8]) -> Option<Seat> {
    const NAME: &[u8] = b"\x08_ADR\x0C";
    // Not that of something that is inside it.
    let inner = (4..body.len()).find(|&at| body[at..].starts_with(DEVICE));
    let own = &body[..inner.unwrap_or(body.len())];
    let at = own.windows(NAME.len()).position(|window| window == NAME)?;
    let address = u32::from_le_bytes(*own.get(at + NAME.len()..)?.first_chunk()?);
    let (device, function) = (address >> 16, address & 0xFFFF);
    let is_possible = (1..32).contains(&device) && function < 8;
    is_possible.then_some(Seat::Pci(device as u8, function as u8))
}

/// The controller that a device is in, and its addresses there.
fn bus(tables: &[&[u8]], body: &[u8]) -> Option<(Seat, Vec<u8>)> {
    let mut addresses = Vec::new();
    let mut controller = None;
    for (address, source) in connections(body) {
        let Some(place) = seat(tables, source) else {
            continue;
        };
        if *controller.get_or_insert(place) == place && !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    Some((controller?, addresses))
}

/// The touch screens and others use the same protocol. These are the names that the makers give to the
/// touchpads: `TPD0`, `TPDD`, `TPAD`, `ETPD`…
fn is_touchpad(name: &[u8; 4]) -> bool {
    name.starts_with(b"TPD") || name == b"TPAD" || name == b"ETPD"
}

fn contains(data: &[u8], what: &[u8]) -> bool {
    data.windows(what.len()).any(|window| window == what)
}

/// What there is between an operator that is followed by its length and by a name, and its end.
fn packages<'a>(code: &'a [u8], operator: &'a [u8]) -> impl Iterator<Item = ([u8; 4], &'a [u8])> {
    let places = (0..code.len()).filter(move |&at| code[at..].starts_with(operator));
    places.filter_map(move |at| {
        let code = &code[at + operator.len()..];
        // The two high bits of the first byte tell how many more there are. With more, that one only
        // has the four low bits.
        let first = *code.first()?;
        let more = usize::from(first >> 6);
        let bytes = code.get(1..1 + more)?;
        let low = usize::from(first & if more == 0 { 0x3F } else { 0x0F });
        let length = bytes
            .iter()
            .rev()
            .fold(0, |n, &byte| n << 8 | usize::from(byte))
            << 4
            | low;
        let body = code.get(1 + more..length)?;
        let start = body.iter().take_while(|byte| b"\\^".contains(byte)).count();
        let name = body[start..].first_chunk()?;
        let is_name = |byte: &u8| matches!(byte, b'A'..=b'Z' | b'0'..=b'9' | b'_');
        name.iter().all(is_name).then_some((*name, body))
    })
}

/// The resources of a device: those that start with a byte and say how long they are.
fn resources(body: &[u8], kind: u8) -> impl Iterator<Item = &[u8]> {
    let places = (0..body.len()).filter(move |&at| body[at] == kind);
    places.filter_map(move |at| {
        let length = usize::from(pair(body.get(at..at + 3)?, 1));
        body.get(at..at + 3 + length)
    })
}

/// The last name of the path that is there.
fn source(resource: &[u8], at: usize) -> Option<[u8; 4]> {
    let path = resource.get(at..)?;
    let end = path.iter().position(|&byte| byte == 0)?;
    path[..end].last_chunk().copied()
}

/// The addresses in the I2C buses, and the bus of each one.
fn connections(body: &[u8]) -> impl Iterator<Item = (u8, [u8; 4])> {
    const KIND: u8 = 0x8E;
    const I2C: u8 = 1;
    const TEN_BITS: u8 = 1;
    resources(body, KIND).filter_map(|one| {
        if one.len() < 18 || one[5] != I2C || one[7] & TEN_BITS != 0 {
            return None;
        }
        let address = u8::try_from(pair(one, 16))
            .ok()
            .filter(|&a| (8..0x78).contains(&a))?;
        Some((address, source(one, 12 + usize::from(pair(one, 10)))?))
    })
}

/// The pin of its interrupt, whether it is active when it is low, and whose it is.
fn pin(body: &[u8]) -> Option<(u16, bool, [u8; 4])> {
    const KIND: u8 = 0x8C;
    const INTERRUPT: u8 = 0;
    resources(body, KIND).find_map(|one| {
        if one.len() < 23 || one[4] != INTERRUPT {
            return None;
        }
        let at = usize::from(pair(one, 14));
        let number = pair(one.get(at..at + 2)?, 0);
        let is_active_low = one[7] >> 1 & 0b11 == 1;
        Some((
            number,
            is_active_low,
            source(one, usize::from(pair(one, 17)))?,
        ))
    })
}

fn fixed_memory(body: &[u8]) -> Option<u64> {
    const KIND: u8 = 0x86;
    const LENGTH: usize = 9;
    let mut all = resources(body, KIND).filter(|one| one.len() == 3 + LENGTH);
    all.find_map(|one| {
        let address = u32::from_le_bytes(*one[4..].first_chunk()?);
        (address != 0).then_some(address.into())
    })
}

/// The numbers that the function which gives the register may return, and those that nearly all have.
fn descriptions(body: &[u8]) -> Vec<u16> {
    /// 3CDFF6F7-4267-4555-AD05-B30A3D8938DE.
    const FUNCTION: [u8; 16] = [
        0xF7, 0xF6, 0xDF, 0x3C, 0x67, 0x42, 0x55, 0x45, 0xAD, 0x05, 0xB3, 0x0A, 0x3D, 0x89, 0x38,
        0xDE,
    ];
    const RETURN: u8 = 0xA4;
    const USUAL: [u16; 2] = [0x20, 1];
    let mut all = Vec::new();
    let mut methods = packages(body, METHOD);
    let method = methods.find(|(name, body)| name == b"_DSM" && contains(body, &FUNCTION));
    let returned = method.into_iter().flat_map(|(_, code)| {
        code.windows(4).filter_map(|window| match *window {
            [RETURN, 0x01, ..] => Some(1),
            [RETURN, 0x0A, byte, _] => Some(byte.into()),
            [RETURN, 0x0B, low, high] => Some(u16::from_le_bytes([low, high])),
            _ => None,
        })
    });
    for one in returned.chain(USUAL) {
        if one != 0 && !all.contains(&one) {
            all.push(one);
        }
    }
    all
}
