//! What a MediaTek adapter needs before it is a radio like any other: its firmware, each time it is
//! turned on. The orders go inside a vendor command, and the answers are asked for through the
//! control endpoint instead of arriving as events.
//!
//! Adapted from the `btmtk` driver of Linux, copyright (c) 2021 MediaTek Inc., under the ISC license
//! that is in `LICENSE-mediatek`. What changes: it does not depend on how the adapter is reached, and
//! it only knows the models of the MT79xx family that take their firmware in this way.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// How the adapter is reached.
pub trait Bus {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    fn sleep(&mut self, milliseconds: u64);
    /// The little that it needs between two questions: half a millisecond.
    fn rest(&mut self);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure<E> {
    Bus(E),
    /// A model that is not known, or whose firmware is loaded in another way.
    Model(u32),
    /// The file is not a firmware, or is cut.
    File,
    /// It does not answer.
    Silent,
    /// It answers something that does not fit.
    Nonsense,
    /// It has not wanted the firmware.
    Refused,
}

impl<E> From<E> for Failure<E> {
    fn from(error: E) -> Self {
        Self::Bus(error)
    }
}

type Result<T, E> = core::result::Result<T, Failure<E>>;

/// Whether an adapter of the standard class has one of these chips inside. Those that carry another
/// brand are known by their number.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const MEDIATEK: u16 = 0x0E8D;
    const OTHERS: [(u16, &[u16]); 7] = [
        (0x043E, &[0x3109, 0x310C]),
        (
            0x0489,
            &[
                0xE0C8, 0xE0CD, 0xE0D8, 0xE0D9, 0xE0E0, 0xE0E2, 0xE0E4, 0xE0F1, 0xE0F2, 0xE0F5,
                0xE0F6, 0xE0FA, 0xE102, 0xE10F, 0xE110, 0xE111, 0xE113, 0xE116, 0xE118, 0xE11D,
                0xE11E, 0xE124, 0xE134, 0xE135, 0xE139, 0xE13A, 0xE14E, 0xE14F, 0xE150, 0xE151,
                0xE152, 0xE153, 0xE156, 0xE158, 0xE170, 0xE174,
            ],
        ),
        (0x04CA, &[0x3801, 0x3802, 0x3804, 0x3807, 0x38E4]),
        (
            0x13D3,
            &[
                0x3560, 0x3563, 0x3564, 0x3567, 0x3568, 0x3576, 0x3578, 0x3579, 0x3580, 0x3583,
                0x3584, 0x3585, 0x3588, 0x3594, 0x3596, 0x3602, 0x3603, 0x3604, 0x3605, 0x3606,
                0x3607, 0x3608, 0x3609, 0x3610, 0x3613, 0x3614, 0x3615, 0x3620, 0x3621, 0x3622,
                0x3625, 0x3627, 0x3628, 0x3630, 0x3631, 0x3633,
            ],
        ),
        (0x2C7C, &[0x7009]),
        (0x35F5, &[0x7922]),
        (MEDIATEK, &[]),
    ];
    let mut others = OTHERS.iter();
    vendor == MEDIATEK || others.any(|(other, all)| *other == vendor && all.contains(&product))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chip {
    pub model: u32,
    version: u32,
    /// The small one of the two that call themselves MT7961, which is the MT7920.
    is_small: bool,
}

impl Chip {
    pub fn find<B: Bus>(bus: &mut B) -> Result<Self, B::Error> {
        const MODEL: u32 = 0x7001_0200;
        const VERSION: u32 = 0x8002_1004;
        const FLAVOR: u32 = 0x7001_0020;
        let model = read(bus, MODEL)?;
        if ![0x7902, 0x7922, 0x7925, 0x7961].contains(&model) {
            return Err(Failure::Model(model));
        }
        Ok(Self {
            model,
            version: read(bus, VERSION)?,
            is_small: read(bus, FLAVOR)? & 0x80 != 0,
        })
    }

    /// The file with its firmware, as it is called in linux-firmware.
    pub fn file(&self) -> String {
        let (model, version) = (self.model, (self.version & 0xFF) + 1);
        let small = if model == 0x7961 && self.is_small {
            "a"
        } else {
            ""
        };
        format!("BT_RAM_CODE_MT{model:04x}_1{small}_{version:x}_hdr.bin")
    }
}

/// Leaves it as if it had just been given power, without firmware. After that it has to be met again
/// from the start, as if it had been plugged in.
pub fn reset<B: Bus>(bus: &mut B, chip: Chip) -> Result<(), B::Error> {
    const SUBSYSTEM: u32 = 0x7000_2610;
    const NEWER_SUBSYSTEM: u32 = 0x7002_8610;
    const WATCHDOG: u32 = 0x7400_03A0;
    const INTERRUPTS: [u32; 2] = [0x7400_0024, 0x7400_0308];
    const STATE: u32 = 0x7000_2510;
    const IS_DONE: u32 = 0x100;
    let clear = |bus: &mut B| -> Result<(), B::Error> {
        for register in INTERRUPTS {
            write(bus, register, 0xFF)?;
            peek(bus, register)?;
        }
        Ok(())
    };
    match chip.model {
        0x7922 => {
            let value = peek(bus, SUBSYSTEM)?;
            write(bus, SUBSYSTEM, value | 0x2020)?;
            write(bus, ENDPOINTS, RESET_BOTH)?;
            let value = peek(bus, SUBSYSTEM)?;
            write(bus, SUBSYSTEM, value | 1)?;
            bus.sleep(100);
        }
        0x7925 => {
            let value = peek(bus, NEWER_SUBSYSTEM)?;
            write(bus, NEWER_SUBSYSTEM, value | 1 << 5)?;
            let value = peek(bus, NEWER_SUBSYSTEM)?;
            write(bus, NEWER_SUBSYSTEM, value & 0xFFFF_00FF | 1 << 13)?;
            write(bus, ENDPOINTS, RESET_BOTH)?;
            let value = peek(bus, NEWER_SUBSYSTEM)?;
            write(bus, NEWER_SUBSYSTEM, value | 1)?;
            clear(bus)?;
            bus.sleep(100);
        }
        _ => {
            write(bus, ENDPOINTS, RESET_BOTH)?;
            peek(bus, WATCHDOG)?;
            write(bus, SUBSYSTEM, 1)?;
            clear(bus)?;
            bus.sleep(20);
            write(bus, SUBSYSTEM, 0)?;
            peek(bus, SUBSYSTEM)?;
        }
    }
    let mut tries = 0;
    while peek(bus, STATE)? & IS_DONE == 0 {
        if tries == 50 {
            return Err(Failure::Silent);
        }
        tries += 1;
        bus.sleep(20);
    }
    if chip.model == 0x7922 {
        write(bus, INTERRUPTS[0], 0xFF)?;
    }
    Ok(())
}

const ENDPOINTS: u32 = 0x7401_1890;
const RESET_BOTH: u32 = 0x0001_0001;

/// Reads one of its registers.
fn read<B: Bus>(bus: &mut B, register: u32) -> Result<u32, B::Error> {
    ask_register(bus, [0xC0, 0x63], register)
}

/// Reads one of those of its USB side, which answer even if the rest does not.
fn peek<B: Bus>(bus: &mut B, register: u32) -> Result<u32, B::Error> {
    ask_register(bus, [0xDE, 0x01], register)
}

fn ask_register<B: Bus>(bus: &mut B, how: [u8; 2], register: u32) -> Result<u32, B::Error> {
    let ([kind, request], [a, b, c, d]) = (how, register.to_le_bytes());
    let mut value = [0; 4];
    match bus.control([kind, request, c, d, a, b, 4, 0], &mut value)? {
        4 => Ok(u32::from_le_bytes(value)),
        _ => Err(Failure::Nonsense),
    }
}

/// Writes one of those.
fn write<B: Bus>(bus: &mut B, register: u32, value: u32) -> Result<(), B::Error> {
    let [a, b, c, d] = register.to_le_bytes();
    bus.control([0x5E, 0x02, c, d, a, b, 4, 0], &mut value.to_le_bytes())?;
    Ok(())
}

mod order {
    pub const DOWNLOAD: u8 = 0x01;
    pub const FUNCTION: u8 = 0x06;
}

/// What it says of a section of the firmware.
#[derive(PartialEq)]
enum State {
    Missing,
    Busy,
    Loaded,
}

/// Gives it an order and waits for its answer. Returns the byte that says how it has gone.
fn ask<B: Bus>(bus: &mut B, order: u8, flag: u8, data: &[u8]) -> Result<u8, B::Error> {
    const COMMAND: [u8; 2] = 0xFC6Fu16.to_le_bytes();
    const EVENT: u8 = 0xE4;
    /// Five seconds at least.
    const TRIES: u32 = 10_000;
    let size = 5 + data.len();
    let mut message = Vec::with_capacity(3 + size);
    message.extend(COMMAND);
    message.push(u8::try_from(size).map_err(|_| Failure::Nonsense)?);
    message.extend([1, order]);
    message.extend((data.len() as u16 + 1).to_le_bytes());
    message.push(flag);
    message.extend(data);
    let [low, high] = (message.len() as u16).to_le_bytes();
    bus.control([0x20, 0, 0, 0, 0, 0, low, high], &mut message)?;
    for _ in 0..TRIES {
        let mut answer = [0; 64];
        match bus.control([0xC0, 1, 48, 0, 0, 0, 64, 0], &mut answer)? {
            0 => bus.rest(),
            size => {
                return match answer[..size] {
                    [EVENT, _, _, about, _, _, state, ..] if about == order => Ok(state),
                    _ => Err(Failure::Nonsense),
                };
            }
        }
    }
    Err(Failure::Silent)
}

fn download<B: Bus>(bus: &mut B, flag: u8, data: &[u8]) -> Result<State, B::Error> {
    Ok(match ask(bus, order::DOWNLOAD, flag, data)? {
        2 => State::Loaded,
        1 => State::Busy,
        _ => State::Missing,
    })
}

/// A part of the firmware, and what the adapter has to be told about it.
struct Section<'a> {
    about: &'a [u8],
    data: &'a [u8],
}

/// The file starts with a header, a summary and a list of sections.
fn sections(file: &[u8]) -> Option<Vec<Section<'_>>> {
    const HEADER: usize = 32;
    const SUMMARY: usize = 64;
    const ENTRY: usize = 64;
    let number = |place: &[u8], at: usize| {
        let bytes = place.get(at..at + 4)?.try_into().ok()?;
        usize::try_from(u32::from_le_bytes(bytes)).ok()
    };
    let count = number(file, HEADER + 12)?;
    let list = file.get(HEADER + SUMMARY..)?;
    let list = list.get(..count.checked_mul(ENTRY)?)?;
    let mut all = Vec::with_capacity(count);
    for entry in list.chunks_exact(ENTRY) {
        let (start, size) = (number(entry, 4)?, number(entry, 16)?);
        // An empty one may say that it starts anywhere.
        let place = match size {
            0 => 0..0,
            _ => start..start.checked_add(size)?,
        };
        all.push(Section {
            about: &entry[12..],
            data: file.get(place)?,
        });
    }
    (!all.is_empty()).then_some(all)
}

/// Loads the firmware, unless it is there already, and leaves the adapter ready to be a radio.
/// Returns whether anything had to be loaded.
pub fn prepare<B: Bus>(bus: &mut B, file: &[u8]) -> Result<bool, B::Error> {
    let sections = sections(file).ok_or(Failure::File)?;
    let mut is_new = false;
    for section in sections.iter().filter(|section| !section.data.is_empty()) {
        is_new |= load(bus, section)?;
    }
    // Until what has been loaded starts.
    bus.sleep(100);
    write(bus, ENDPOINTS, RESET_BOTH)?;
    ask(bus, order::FUNCTION, 0, &[1])?;
    Ok(is_new)
}

fn load<B: Bus>(bus: &mut B, section: &Section) -> Result<bool, B::Error> {
    const FIRST: u8 = 1;
    const NEXT: u8 = 2;
    const LAST: u8 = 3;
    /// What fits in an order.
    const PIECE: usize = 250;
    const PATIENCE: u32 = 20;
    let mut about = Vec::with_capacity(1 + section.about.len());
    about.push(0);
    about.extend(section.about);
    let mut tries = 0;
    loop {
        match download(bus, 0, &about)? {
            State::Missing => break,
            State::Loaded => return Ok(false),
            // The other half of the chip, that of the wifi, may be loading its own.
            State::Busy if tries < PATIENCE => {
                tries += 1;
                bus.sleep(100);
            }
            State::Busy => return Err(Failure::Refused),
        }
    }
    let count = section.data.len().div_ceil(PIECE);
    for (at, piece) in section.data.chunks(PIECE).enumerate() {
        let flag = match at {
            0 => FIRST,
            at if at + 1 == count => LAST,
            _ => NEXT,
        };
        if download(bus, flag, piece)? == State::Busy {
            return Err(Failure::Refused);
        }
    }
    Ok(true)
}
