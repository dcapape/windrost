//! The descriptor of a configuration: the interfaces that it has, with the other ways in which each one
//! can work, and which of them go together (Universal Serial Bus 2.0, chapter 9.6, and the
//! specification of the interface associations).

use alloc::vec::Vec;

const CONFIGURATION: u8 = 2;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const ASSOCIATION: u8 = 11;
/// What those of USB 3 add to an endpoint.
const COMPANION: u8 = 0x30;

/// How much the header of a configuration takes up.
const HEADER: usize = 9;

/// Each of the descriptors that there are in a row. It stops at the first one that makes no sense.
pub struct Descriptors<'a>(pub &'a [u8]);

impl<'a> Iterator for Descriptors<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let size = usize::from(*self.0.first()?);
        if size < 2 {
            return None;
        }
        let (one, rest) = self.0.split_at_checked(size)?;
        self.0 = rest;
        Some(one)
    }
}

/// How an endpoint moves its data.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Control = 0,
    Isochronous = 1,
    Bulk = 2,
    Interrupt = 3,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Point {
    /// Its number, with the direction in the highest bit.
    pub address: u8,
    pub way: Way,
    /// As it says it: with the packets of each moment in the upper bits.
    pub packet: u16,
    pub interval: u8,
    /// How many more packets go together, and how many more times in each moment.
    pub burst: u8,
    pub times: u8,
}

impl Point {
    pub fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }

    /// What it moves in each packet.
    pub fn size(&self) -> u16 {
        self.packet & 0x7FF
    }

    /// What it moves at most in each moment, if it is one of those that have them.
    pub fn load(&self) -> u32 {
        u32::from(self.size()) * (u32::from(self.burst) + 1) * (u32::from(self.times) + 1)
    }
}

/// One of the ways in which an interface can work.
#[derive(Clone, PartialEq, Debug)]
pub struct Setting {
    pub interface: u8,
    pub number: u8,
    pub class: [u8; 3],
    pub points: Vec<Point>,
}

/// All of them, in the order of the descriptor.
pub fn settings(configuration: &[u8]) -> Vec<Setting> {
    let mut all: Vec<Setting> = Vec::new();
    for one in Descriptors(configuration) {
        match *one {
            [_, INTERFACE, interface, number, _, a, b, c, ..] => all.push(Setting {
                interface,
                number,
                class: [a, b, c],
                points: Vec::new(),
            }),
            [_, COMPANION, burst, attributes, ..] => {
                let point = all.last_mut().and_then(|last| last.points.last_mut());
                if let Some(point) = point {
                    point.burst = burst & 0xF;
                    if point.way == Way::Isochronous {
                        point.times = attributes & 3;
                    }
                }
            }
            [_, ENDPOINT, address, way, low, high, interval, ..] => {
                let Some(last) = all.last_mut() else {
                    continue;
                };
                last.points.push(Point {
                    address,
                    way: match way & 3 {
                        0 => Way::Control,
                        1 => Way::Isochronous,
                        2 => Way::Bulk,
                        _ => Way::Interrupt,
                    },
                    packet: u16::from_le_bytes([low, high]),
                    interval,
                    // Before USB 3, it is in the same number.
                    burst: high >> 3 & 3,
                    times: 0,
                });
            }
            _ => {}
        }
    }
    all
}

/// Interfaces that do something together. Almost always it is only one.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Function {
    pub first: u8,
    pub count: u8,
    pub class: [u8; 3],
}

impl Function {
    pub fn has(&self, interface: u8) -> bool {
        interface
            .checked_sub(self.first)
            .is_some_and(|at| at < self.count)
    }
}

/// What a device with several interfaces is made of, in the order of the descriptor.
pub fn functions(configuration: &[u8]) -> Vec<Function> {
    let mut all: Vec<Function> = Vec::new();
    for one in Descriptors(configuration) {
        let new = match *one {
            [_, ASSOCIATION, first, count, a, b, c, ..] if count > 0 => Function {
                first,
                count,
                class: [a, b, c],
            },
            [_, INTERFACE, number, _, _, a, b, c, ..] => Function {
                first: number,
                count: 1,
                class: [a, b, c],
            },
            _ => continue,
        };
        // Those of an association come after it.
        if !all.iter().any(|known| known.has(new.first)) {
            all.push(new);
        }
    }
    all
}

/// The configuration as the driver of one of its functions sees it: without the others.
pub fn part(configuration: &[u8], function: &Function) -> Vec<u8> {
    let (Some(header), Some(rest)) = (configuration.get(..HEADER), configuration.get(HEADER..))
    else {
        return Vec::new();
    };
    let mut all = Vec::from(header);
    let mut count = 0;
    let mut is_own = false;
    for one in Descriptors(rest) {
        match *one {
            [_, INTERFACE, number, other, ..] => {
                is_own = function.has(number);
                count += u8::from(is_own && other == 0);
            }
            [_, ASSOCIATION, first, ..] => is_own = function.has(first),
            _ => {}
        }
        if is_own {
            all.extend(one);
        }
    }
    [all[2], all[3]] = (all.len() as u16).to_le_bytes();
    all[4] = count;
    all
}

/// Whether it starts as one, and says how much it takes up.
pub fn size(configuration: &[u8]) -> Option<usize> {
    match *configuration {
        [size, CONFIGURATION, low, high, ..] if usize::from(size) >= HEADER => {
            Some(u16::from_le_bytes([low, high]).into())
        }
        _ => None,
    }
}
