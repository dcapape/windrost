//! What a camera says of itself, by the public specification of the USB Implementers Forum (Universal
//! Serial Bus Device Class Definition for Video Devices, 1.1 and 1.5).

use crate::shared::{FORMATS, Format, MJPG, NV12, YUY2};

const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const OF_CLASS: u8 = 0x24;
const COMPANION: u8 = 0x30;

const VIDEO: u8 = 0x0E;
const CONTROL: u8 = 1;
const STREAMING: u8 = 2;

pub const SET_CURRENT: u8 = 0x01;
pub const GET_CURRENT: u8 = 0x81;
/// What is being agreed, and what has been.
pub const PROBE: u16 = 0x0100;
pub const COMMIT: u16 = 0x0200;

/// How the camera calls each of its formats.
#[derive(Clone, Copy)]
pub struct Name {
    pub format: u8,
    pub frame: u8,
}

/// One of the ways in which the interface of the images can work.
#[derive(Clone, Copy)]
pub struct Setting {
    pub number: u8,
    pub endpoint: u8,
    /// What fits at each moment, and how often there is one: as a power of two.
    pub load: u32,
    pub moment: u8,
}

const SETTINGS: usize = 32;

pub struct Camera {
    pub version: u16,
    /// The interface of the images.
    pub interface: u8,
    pub formats: [Format; FORMATS],
    pub names: [Name; FORMATS],
    pub count: usize,
    settings: [Option<Setting>; SETTINGS],
}

fn short(data: &[u8], at: usize) -> u32 {
    let byte = |at: usize| u32::from(data.get(at).copied().unwrap_or(0));
    byte(at) | byte(at + 1) << 8
}

fn long(data: &[u8], at: usize) -> u32 {
    short(data, at) | short(data, at + 2) << 16
}

/// Those that programs know, by the GUID that the camera gives.
fn kind_of(guid: &[u8]) -> Option<u32> {
    const REST: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
    let kind = long(guid, 0);
    (guid.get(4..16)? == REST && [YUY2, NV12].contains(&kind)).then_some(kind)
}

impl Camera {
    /// From the descriptor of the configuration. Only its first interface of images counts.
    pub fn read(configuration: &[u8]) -> Self {
        const HEADER: u8 = 1;
        const RAW: u8 = 4;
        const RAW_FRAME: u8 = 5;
        const JPEG: u8 = 6;
        const JPEG_FRAME: u8 = 7;
        const NO_FORMAT: Format = Format {
            kind: 0,
            width: 0,
            height: 0,
            interval: 0,
        };
        let mut own = Self {
            version: 0x100,
            interface: 0,
            formats: [NO_FORMAT; FORMATS],
            names: [Name {
                format: 0,
                frame: 0,
            }; FORMATS],
            count: 0,
            settings: [None; SETTINGS],
        };
        let (mut subclass, mut setting, mut is_own) = (0, 0, false);
        let mut streaming = None;
        let (mut format, mut kind) = (0, None);
        let mut ways = 0;
        let mut rest = configuration;
        while let Some(&size) = rest.first() {
            let size = usize::from(size);
            if size < 2 || size > rest.len() {
                break;
            }
            let (one, next) = rest.split_at(size);
            rest = next;
            match (one[1], one.get(2).copied().unwrap_or(0)) {
                (INTERFACE, number) if size >= 9 => {
                    subclass = if one[5] == VIDEO { one[6] } else { 0 };
                    setting = one[3];
                    is_own = subclass == STREAMING && *streaming.get_or_insert(number) == number;
                    if is_own {
                        own.interface = number;
                    }
                }
                (OF_CLASS, HEADER) if subclass == CONTROL => own.version = short(one, 3) as u16,
                (OF_CLASS, RAW) if is_own => {
                    format = one.get(3).copied().unwrap_or(0);
                    kind = one.get(5..21).and_then(kind_of);
                }
                (OF_CLASS, JPEG) if is_own => {
                    format = one.get(3).copied().unwrap_or(0);
                    kind = Some(MJPG);
                }
                (OF_CLASS, RAW_FRAME | JPEG_FRAME) if is_own && size >= 26 => {
                    if let Some(kind) = kind {
                        own.add(format, kind, one);
                    }
                }
                // Those of others, which are not understood: what follows is theirs.
                (OF_CLASS, 0x10 | 0x0A | 0x0C | 0x12 | 0x14 | 0x16) if is_own => kind = None,
                (ENDPOINT, address) if is_own && size >= 7 && ways < SETTINGS => {
                    const STEADY: u8 = 1;
                    let packet = short(one, 4);
                    if one[3] & 3 == STEADY && address & 0x80 != 0 {
                        own.settings[ways] = Some(Setting {
                            number: setting,
                            endpoint: address,
                            load: (packet & 0x7FF) * ((packet >> 11 & 3) + 1),
                            moment: one[6].clamp(1, 16) - 1,
                        });
                        ways += 1;
                    }
                }
                (COMPANION, _) if is_own && size >= 6 && ways > 0 => {
                    if let Some(last) = &mut own.settings[ways - 1]
                        && last.number == setting
                    {
                        last.load = short(one, 4);
                    }
                }
                _ => {}
            }
        }
        own
    }

    /// A size, with each of its speeds.
    fn add(&mut self, format: u8, kind: u32, one: &[u8]) {
        /// Of the sizes that are not in a list.
        const USUAL: [u32; 4] = [166_666, 333_333, 666_666, 1_000_000];
        let (width, height) = (short(one, 5), short(one, 7));
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return;
        }
        let mut put = |interval: u32| {
            if interval > 0 && self.count < FORMATS {
                self.formats[self.count] = Format {
                    kind,
                    width,
                    height,
                    interval,
                };
                self.names[self.count] = Name {
                    format,
                    frame: one[3],
                };
                self.count += 1;
            }
        };
        match usize::from(one[25]) {
            0 => {
                let (least, most, usual) = (long(one, 26), long(one, 30), long(one, 21));
                put(usual);
                for interval in USUAL {
                    if (least..=most).contains(&interval) && interval != usual {
                        put(interval);
                    }
                }
            }
            count => {
                for at in 0..count.min((one.len() - 26) / 4) {
                    put(long(one, 26 + at * 4));
                }
            }
        }
    }

    /// The one that takes up the least of the bus and is enough, or else the one with the most room.
    pub fn setting_for(&self, load: u32) -> Option<Setting> {
        // In what is moved in the same time.
        let speed = |one: &Setting| (u64::from(one.load) << 16) >> one.moment;
        let all = || self.settings.iter().flatten().filter(|one| one.load > 0);
        all()
            .filter(|one| one.load >= load)
            .min_by_key(|one| speed(one))
            .or(all().max_by_key(|one| speed(one)))
            .copied()
    }

    /// How much is said when agreeing on something, which depends on its version.
    pub fn size_of_probe(&self) -> usize {
        match self.version {
            ..0x110 => 26,
            ..0x150 => 34,
            _ => 48,
        }
    }
}
