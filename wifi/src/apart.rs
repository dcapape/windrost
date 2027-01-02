//! What goes between the kernel and the drivers of the cards, which are files of their own (`.sys`) and
//! may be of another version of windrost: that is why everything here has a fixed form.
//!
//! The kernel gives a table of functions, `Host`. A driver reaches its card with them, starts it and
//! offers it with `Offer`. From then on, the kernel tells it the `Action`s of the station, and it answers
//! with `Report`s, both written here one byte after another.
//!
//! If something here changes, `VERSION` has to change too: the kernel does not give the table to those
//! of another one.

use crate::security::{Kind, Method, Skills};
use crate::station::{Action, Heard, Key, KeyKind, Network};
use crate::wire::Report;
use crate::{Band, Channel, Mac};
use alloc::vec::Vec;
use core::ffi::c_void;

pub const VERSION: u32 = 1;

/// What a function that answers with bytes gives them to. They are only there until it returns.
pub type Give = unsafe extern "win64" fn(target: *mut c_void, data: *const u8, size: usize);

/// For `Give`: adds them to the `Vec<u8>` that `target` is.
///
/// # Safety
/// `target` has to be one, and the data has to be there.
pub unsafe extern "win64" fn collect(target: *mut c_void, data: *const u8, size: usize) {
    // SAFETY: whoever calls says so.
    unsafe {
        let target = &mut *target.cast::<Vec<u8>>();
        target.extend_from_slice(core::slice::from_raw_parts(data, size));
    }
}

/// What the functions that can fail return.
pub mod code {
    pub const DONE: u32 = 0;
    /// There is nothing yet.
    pub const NOTHING: u32 = 1;
    /// It has been unplugged.
    pub const GONE: u32 = 2;
    pub const SILENT: u32 = 3;
    pub const NONSENSE: u32 = 4;
    pub const NO_MEMORY: u32 = 5;
    /// The device has refused it. What the controller says is added to it.
    pub const REFUSED: u32 = 0x100;
}

/// What the kernel does to a PCI card that needs it, for `Host::prepare`.
pub mod need {
    /// Its connection must not sleep.
    pub const LINK_AWAKE: u32 = 1;
    /// Of the old bus: how long it can have it for.
    pub const TURNS: u32 = 2;
    /// To wait longer for the memory.
    pub const PATIENCE: u32 = 4;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct About {
    pub is_usb: u8,
    pub is_express: u8,
    pub tells_latency: u8,
    pub bus: u8,
    pub vendor: u16,
    pub product: u16,
    /// Of whoever has made the board.
    pub board_maker: u16,
    pub board_model: u16,
}

/// What a PCI card needs.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wanted {
    /// That it shares with the computer, in a row and among the first four gigabytes.
    pub memory: usize,
    pub registers: u64,
    /// The window in which they are.
    pub window: u8,
    /// Another one, which is wanted whole. `NO_WINDOW` if none is.
    pub second: u8,
}

pub const NO_WINDOW: u8 = 0xFF;

/// Where it is.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Opened {
    pub registers: u64,
    pub second: u64,
    pub second_size: u64,
    pub memory: u64,
    /// The same, as the card sees it.
    pub address: u64,
}

/// An endpoint of a USB one.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct End {
    /// With the direction in the highest bit.
    pub address: u8,
    /// How many transfers wait for what it says. Zero: as many as usual.
    pub waiting: u32,
}

/// The card, as the kernel uses it. It always calls its functions from the same thread, one at a time.
#[repr(C)]
pub struct Offer {
    pub size: u32,
    pub mac: Mac,
    pub is_slow: u8,
    /// `write_skills`.
    pub skills: u8,
    pub name: *const u8,
    pub name_size: usize,
    /// `write_abilities`.
    pub abilities: *const u8,
    pub abilities_size: usize,
    pub context: *mut c_void,
    /// Gives each report on its own.
    pub receive: unsafe extern "win64" fn(*mut c_void, target: *mut c_void, give: Give),
    pub perform: unsafe extern "win64" fn(*mut c_void, action: *const u8, size: usize),
    pub is_gone: unsafe extern "win64" fn(*mut c_void) -> u8,
}

/// What the kernel does for the drivers. `device` is always the object of the bus that `AddDevice`
/// receives. They can all wait, so none can be called with a high priority.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    pub version: u32,
    pub size: u32,
    /// A line for the console, in UTF-8.
    pub say: unsafe extern "win64" fn(*const u8, usize),
    /// In milliseconds.
    pub now: unsafe extern "win64" fn() -> u64,
    pub rest: unsafe extern "win64" fn(waited: u64),
    pub sleep: unsafe extern "win64" fn(u64),
    pub fill: unsafe extern "win64" fn(*mut u8, usize),
    /// A file of firmware, already open: the folder of its maker and its name. Zero if it is missing.
    pub read: unsafe extern "win64" fn(
        folder: *const u8,
        folder_size: usize,
        name: *const u8,
        name_size: usize,
        target: *mut c_void,
        give: Give,
    ) -> u8,
    /// What the computer is, in this order and with a null after each: what it calls the board of a card
    /// of Qualcomm; its maker and its product; and the maker, the name and the number of its board.
    pub computer: unsafe extern "win64" fn(target: *mut c_void, give: Give),
    /// Zero if it is no longer there.
    pub about: unsafe extern "win64" fn(device: *mut c_void, *mut About) -> u8,

    pub open_pci: unsafe extern "win64" fn(device: *mut c_void, *const Wanted, *mut Opened) -> u32,
    /// The card no longer reaches the memory, which is given back.
    pub close_pci: unsafe extern "win64" fn(device: *mut c_void, *const Opened),
    pub configuration: unsafe extern "win64" fn(device: *mut c_void, at: u8) -> u32,
    pub set_configuration: unsafe extern "win64" fn(device: *mut c_void, at: u8, value: u32),
    /// `need`, several at once.
    pub prepare: unsafe extern "win64" fn(device: *mut c_void, what: u32),

    /// The descriptor of its configuration.
    pub describe: unsafe extern "win64" fn(device: *mut c_void, target: *mut c_void, give: Give),
    /// Starts to listen to some endpoints, in that order: first those of input. It gives a handle.
    pub open_usb: unsafe extern "win64" fn(
        device: *mut c_void,
        ends: *const End,
        count: usize,
        handle: *mut *mut c_void,
    ) -> u32,
    /// It no longer uses the handle.
    pub close_usb: unsafe extern "win64" fn(handle: *mut c_void),
    /// Through the control endpoint. `size` comes back as what has been moved.
    pub ask: unsafe extern "win64" fn(
        handle: *mut c_void,
        request: *const [u8; 8],
        data: *mut u8,
        size: *mut usize,
        patience: u64,
    ) -> u32,
    /// The number is that among those of output.
    pub send: unsafe extern "win64" fn(
        handle: *mut c_void,
        output: usize,
        data: *const u8,
        size: usize,
    ) -> u32,
    /// The next thing that has arrived, and through which one of those of input.
    pub take: unsafe extern "win64" fn(
        handle: *mut c_void,
        input: *mut usize,
        target: *mut c_void,
        give: Give,
    ) -> u32,

    /// Whether there is already a card in use. There is only one.
    pub is_taken: unsafe extern "win64" fn() -> u8,
    /// Starts to use a card. Null if there is already another one, or no memory for it.
    pub attach: unsafe extern "win64" fn(*const Offer) -> *mut c_void,
    /// When it returns, the kernel no longer calls its functions.
    pub detach: unsafe extern "win64" fn(*mut c_void),
    /// Nothing can be done with that device, and the user has to know it.
    pub fail: unsafe extern "win64" fn(device: *mut c_void),
}

// How they are written.

struct Writer(Vec<u8>);

impl Writer {
    fn number(&mut self, value: u64, bytes: usize) -> &mut Self {
        self.0.extend(&value.to_le_bytes()[..bytes]);
        self
    }

    fn bytes(&mut self, data: &[u8]) -> &mut Self {
        self.number(data.len() as u64, 4);
        self.0.extend(data);
        self
    }

    fn channel(&mut self, channel: Channel) -> &mut Self {
        self.0.extend([channel.band as u8, channel.number]);
        self
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, size: usize) -> Option<&[u8]> {
        let (one, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(one)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.array().map(|[one]| one)
    }

    fn flag(&mut self) -> Option<bool> {
        self.byte().map(|one| one != 0)
    }

    fn half(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn bytes(&mut self) -> Option<Vec<u8>> {
        let size = self.array().map(u32::from_le_bytes)? as usize;
        self.take(size).map(Vec::from)
    }

    fn band(&mut self) -> Option<Band> {
        [Band::Two, Band::Five, Band::Six]
            .get(usize::from(self.byte()?))
            .copied()
    }

    fn channel(&mut self) -> Option<Channel> {
        Some(Channel {
            band: self.band()?,
            number: self.byte()?,
        })
    }
}

/// By the place that they have here.
const KINDS: [Kind; 8] = [
    Kind::Open,
    Kind::Password(Method::Password),
    Kind::Password(Method::PasswordSha256),
    Kind::Password(Method::Sae),
    Kind::Enhanced,
    Kind::Company,
    Kind::Old,
    Kind::Unknown,
];

const KEYS: [KeyKind; 3] = [KeyKind::Pairwise, KeyKind::Group, KeyKind::Management];

fn place<T: PartialEq>(all: &[T], one: &T) -> u64 {
    let place = all.iter().position(|other| other == one);
    place.expect("they are all there") as u64
}

pub fn write_action(action: &Action) -> Vec<u8> {
    let mut to = Writer(Vec::new());
    match action {
        Action::Scan(name) => {
            to.number(0, 1).bytes(name);
        }
        Action::Join(network) => {
            to.number(1, 1);
            to.0.extend(network.mac);
            to.bytes(&network.name)
                .channel(network.channel)
                .number(u64::from(network.signal as u8), 1)
                .number(place(&KINDS, &network.kind), 1)
                .number(network.abilities.into(), 2)
                .number(network.interval.into(), 2)
                .bytes(&network.elements)
                .number(network.seen, 8);
        }
        Action::Send {
            frame,
            is_protected,
        } => {
            to.number(2, 1)
                .number((*is_protected).into(), 1)
                .bytes(frame);
        }
        Action::Enter {
            number,
            elements,
            has_priorities,
        } => {
            to.number(3, 1)
                .number((*number).into(), 2)
                .number((*has_priorities).into(), 1)
                .bytes(elements);
        }
        Action::Install(key) => {
            to.number(4, 1)
                .number(place(&KEYS, &key.kind), 1)
                .number(key.number.into(), 1)
                .number(key.signing.is_some().into(), 1);
            to.0.extend(key.key);
            to.0.extend(key.signing.unwrap_or_default());
            to.0.extend(key.sequence);
        }
        Action::Leave => {
            to.number(5, 1);
        }
    }
    to.0
}

pub fn read_action(data: &[u8]) -> Option<Action> {
    let mut from = Reader(data);
    let action = match from.byte()? {
        0 => Action::Scan(from.bytes()?),
        1 => Action::Join(Network {
            mac: from.array()?,
            name: from.bytes()?,
            channel: from.channel()?,
            signal: from.byte()? as i8,
            kind: *KINDS.get(usize::from(from.byte()?))?,
            abilities: from.half()?,
            interval: from.half()?,
            elements: from.bytes()?,
            seen: from.array().map(u64::from_le_bytes)?,
        }),
        2 => Action::Send {
            is_protected: from.flag()?,
            frame: from.bytes()?,
        },
        3 => Action::Enter {
            number: from.half()?,
            has_priorities: from.flag()?,
            elements: from.bytes()?,
        },
        4 => {
            let kind = *KEYS.get(usize::from(from.byte()?))?;
            let number = from.byte()?;
            let is_signed = from.flag()?;
            Action::Install(Key {
                kind,
                number,
                key: from.array()?,
                signing: from.array().map(|one| is_signed.then_some(one))?,
                sequence: from.array()?,
            })
        }
        5 => Action::Leave,
        _ => return None,
    };
    from.0.is_empty().then_some(action)
}

pub fn write_report(report: &Report) -> Vec<u8> {
    let mut to = Writer(Vec::new());
    match report {
        Report::Hello(mac) => {
            to.number(0, 1);
            to.0.extend(mac);
        }
        Report::Frame(frame, heard) => {
            to.0.reserve(frame.len() + 16);
            to.number(1, 1)
                .channel(heard.channel)
                .number(u64::from(heard.signal as u8), 1)
                .number(heard.was_protected.into(), 1)
                .bytes(frame);
        }
        Report::Scanned => {
            to.number(2, 1);
        }
        Report::Lost => {
            to.number(3, 1);
        }
    }
    to.0
}

pub fn read_report(data: &[u8]) -> Option<Report> {
    let mut from = Reader(data);
    let report = match from.byte()? {
        0 => Report::Hello(from.array()?),
        1 => {
            let heard = Heard {
                channel: from.channel()?,
                signal: from.byte()? as i8,
                was_protected: from.flag()?,
            };
            Report::Frame(from.bytes()?, heard)
        }
        2 => Report::Scanned,
        3 => Report::Lost,
        _ => return None,
    };
    from.0.is_empty().then_some(report)
}

pub fn write_skills(skills: Skills) -> u8 {
    u8::from(skills.has_proof) | u8::from(skills.doubts_proof) << 1 | u8::from(skills.protects) << 2
}

pub fn read_skills(bits: u8) -> Skills {
    Skills {
        has_proof: bits & 1 != 0,
        doubts_proof: bits & 2 != 0,
        protects: bits & 4 != 0,
    }
}

pub fn write_abilities(all: &[(Band, Vec<u8>)]) -> Vec<u8> {
    let mut to = Writer(Vec::new());
    for (band, elements) in all {
        to.number(*band as u64, 1).bytes(elements);
    }
    to.0
}

pub fn read_abilities(data: &[u8]) -> Option<Vec<(Band, Vec<u8>)>> {
    let mut from = Reader(data);
    let mut all = Vec::new();
    while !from.0.is_empty() {
        all.push((from.band()?, from.bytes()?));
    }
    Some(all)
}
