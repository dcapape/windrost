//! What an HID device says of its reports: which ones there are, and what each bit is for. Based on
//! the public specification (Device Class Definition for Human Interface Devices, version 1.11).

use alloc::vec::Vec;

/// The kinds of reports, with the numbers that `HidP_Input` and the others have.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Input = 0,
    Output = 1,
    Feature = 2,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Input, Self::Output, Self::Feature];
}

/// Usages, pins or texts, from the first one to the last one.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Range {
    pub first: u16,
    pub last: u16,
}

impl Range {
    fn one(value: u16) -> Self {
        Self {
            first: value,
            last: value,
        }
    }

    pub fn is_range(self) -> bool {
        self.first != self.last
    }
}

/// Some bits of a report, with the same meaning.
#[derive(Clone, PartialEq, Debug)]
pub struct Field {
    pub kind: Kind,
    /// Zero if the reports have no number.
    pub report: u8,
    pub page: u16,
    pub usages: Range,
    pub designators: Range,
    pub strings: Range,
    /// Which of the collections has it.
    pub collection: u16,
    /// What the item says of itself: whether it is constant, relative…
    pub flags: u16,
    /// From the start of the report, after its number.
    pub bit: usize,
    /// The bits of each value, and how many there are.
    pub size: u16,
    pub count: u16,
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    pub unit: u32,
    pub exponent: u32,
}

impl Field {
    const CONSTANT: u16 = 1;
    const VARIABLE: u16 = 2;
    const RELATIVE: u16 = 4;
    const NULL: u16 = 0x40;

    /// Each value is that of a usage. If not, it says which one of them.
    pub fn is_variable(&self) -> bool {
        self.flags & Self::VARIABLE != 0
    }

    pub fn is_absolute(&self) -> bool {
        self.flags & Self::RELATIVE == 0
    }

    pub fn has_null(&self) -> bool {
        self.flags & Self::NULL != 0
    }

    /// Only on or off.
    pub fn is_button(&self) -> bool {
        self.size == 1 || !self.is_variable()
    }

    pub fn has(&self, usage: u16) -> bool {
        (self.usages.first..=self.usages.last).contains(&usage)
    }
}

/// `HIDP_LINK_COLLECTION_NODE`, more or less.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Collection {
    pub page: u16,
    pub usage: u16,
    /// Physical, application, logical…
    pub kind: u8,
    pub parent: u16,
}

/// One of the outermost collections: each one is like a device of its own.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Device {
    /// The first one is itself.
    pub collections: Vec<Collection>,
    pub fields: Vec<Field>,
    /// The reports that there are: their number and how many bits they have.
    pub reports: Vec<(Kind, u8, usize)>,
}

impl Device {
    /// How much the longest report of a kind takes up, with the byte of its number. Zero if there are
    /// none.
    pub fn length(&self, kind: Kind) -> usize {
        let own = self.reports.iter().filter(|one| one.0 == kind);
        own.map(|one| one.2.div_ceil(8) + 1).max().unwrap_or(0)
    }

    /// How much one takes up, in the same way.
    pub fn length_of(&self, kind: Kind, report: u8) -> Option<usize> {
        let mut own = self.reports.iter();
        let found = own.find(|one| (one.0, one.1) == (kind, report));
        found.map(|one| one.2.div_ceil(8) + 1)
    }

    /// Whether its reports start with their number.
    pub fn is_numbered(&self) -> bool {
        self.reports.iter().any(|one| one.1 != 0)
    }

    /// Those with something to say, in order.
    pub fn used(&self, kind: Kind) -> impl Iterator<Item = &Field> {
        let own = self.fields.iter().filter(move |one| one.kind == kind);
        own.filter(|one| one.flags & Field::CONSTANT == 0 && one.usages.last != 0)
    }
}

/// What lasts until it is said otherwise.
#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    logical: (i32, i32),
    /// To know what it is when the least is not negative.
    logical_top: u32,
    physical: (i32, i32),
    exponent: u32,
    unit: u32,
    size: u32,
    report: u8,
    count: u32,
}

/// What is only for the next item.
#[derive(Clone, Default)]
struct Locals {
    usages: Vec<(u16, Range)>,
    usage_first: Option<(u16, u16)>,
    designators: Range,
    strings: Range,
}

/// More makes no sense, and would take up all the memory.
const MOST_BITS: usize = 8 * 65_536;
const MOST_FIELDS: usize = 4096;
const DEEPEST: usize = 64;

/// Reads the descriptor of the reports. `None` if it is wrong.
pub fn parse(mut data: &[u8]) -> Option<Vec<Device>> {
    const LONG: u8 = 0xFE;
    let mut devices: Vec<Device> = Vec::new();
    let mut open: Vec<u16> = Vec::new();
    let (mut globals, mut kept) = (Globals::default(), Vec::new());
    let mut locals = Locals::default();
    // The reports are shared by all of them: a number is not repeated.
    let mut sizes: Vec<(Kind, u8, usize)> = Vec::new();
    while let Some((&head, rest)) = data.split_first() {
        if head == LONG {
            let &size = rest.first()?;
            data = rest.get(2 + usize::from(size)..)?;
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(head & 3)];
        let (value, rest) = rest.split_at_checked(size)?;
        data = rest;
        let mut bytes = [0; 4];
        bytes[..size].copy_from_slice(value);
        let number = u32::from_le_bytes(bytes);
        let signed = match size {
            1 => i32::from(number as i8),
            2 => i32::from(number as i16),
            _ => number as i32,
        };
        // A usage of four bytes also says its page.
        let usage = match size {
            4 => ((number >> 16) as u16, number as u16),
            _ => (globals.page, number as u16),
        };
        match head & 0xFC {
            // Input, output and feature.
            tag @ (0x80 | 0x90 | 0xB0) => {
                let kind = match tag {
                    0x80 => Kind::Input,
                    0x90 => Kind::Output,
                    _ => Kind::Feature,
                };
                let device = devices.last_mut().filter(|_| !open.is_empty())?;
                let collection = *open.last()?;
                let key = (kind, globals.report);
                let bits = globals.size as usize * globals.count as usize;
                if globals.size > 0xFFFF || globals.count > 0xFFFF || bits > MOST_BITS {
                    return None;
                }
                let at = match sizes.iter().position(|one| (one.0, one.1) == key) {
                    Some(at) => at,
                    None => {
                        sizes.push((kind, globals.report, 0));
                        sizes.len() - 1
                    }
                };
                let start = sizes[at].2;
                sizes[at].2 += bits;
                if sizes[at].2 > MOST_BITS {
                    return None;
                }
                match device.reports.iter_mut().find(|one| (one.0, one.1) == key) {
                    Some(known) => known.2 = sizes[at].2,
                    None => device.reports.push(sizes[at]),
                }
                let like = Field {
                    kind,
                    report: globals.report,
                    page: globals.page,
                    usages: Range::default(),
                    designators: locals.designators,
                    strings: locals.strings,
                    collection,
                    flags: number as u16,
                    bit: start,
                    size: globals.size as u16,
                    count: globals.count as u16,
                    logical: globals.logical,
                    physical: globals.physical,
                    unit: globals.unit,
                    exponent: globals.exponent,
                };
                add_fields(&mut device.fields, like, &locals.usages);
                if device.fields.len() > MOST_FIELDS {
                    return None;
                }
                locals = Locals::default();
            }
            0xA0 => {
                if open.len() == DEEPEST {
                    return None;
                }
                let (page, usages) = locals.usages.first().copied().unwrap_or_default();
                if open.is_empty() {
                    devices.push(Device::default());
                }
                let device = devices.last_mut()?;
                if device.collections.len() > MOST_FIELDS {
                    return None;
                }
                let number = device.collections.len() as u16;
                device.collections.push(Collection {
                    page,
                    usage: usages.first,
                    kind: value.first().copied().unwrap_or(0),
                    parent: open.last().copied().unwrap_or(0),
                });
                open.push(number);
                locals = Locals::default();
            }
            0xC0 => {
                open.pop()?;
                locals = Locals::default();
            }
            0x04 => globals.page = number as u16,
            0x14 => globals.logical.0 = signed,
            0x24 => {
                globals.logical.1 = signed;
                globals.logical_top = number;
            }
            0x34 => globals.physical.0 = signed,
            0x44 => {
                globals.physical.1 = match globals.physical.0 >= 0 && size < 4 {
                    true => number as i32,
                    false => signed,
                }
            }
            0x54 => globals.exponent = number,
            0x64 => globals.unit = number,
            0x74 => globals.size = number,
            0x84 => {
                globals.report = number as u8;
                if number == 0 || number > 0xFF {
                    return None;
                }
            }
            0x94 => globals.count = number,
            0xA4 if kept.len() < DEEPEST => kept.push(globals),
            0xB4 => globals = kept.pop()?,
            0x08 => locals.usages.push((usage.0, Range::one(usage.1))),
            0x18 => locals.usage_first = Some(usage),
            0x28 => {
                let (page, first) = locals.usage_first.take()?;
                if usage.1 < first {
                    return None;
                }
                let last = usage.1;
                locals.usages.push((page, Range { first, last }));
            }
            0x38 => locals.designators = Range::one(number as u16),
            0x48 => locals.designators.first = number as u16,
            0x58 => locals.designators.last = number as u16,
            0x78 => locals.strings = Range::one(number as u16),
            0x88 => locals.strings.first = number as u16,
            0x98 => locals.strings.last = number as u16,
            _ => {}
        }
        // Without a sign, 255 fits in one byte: many devices write it like that.
        if matches!(head & 0xFC, 0x14 | 0x24) && globals.logical.0 >= 0 && globals.logical.1 < 0 {
            globals.logical.1 = globals.logical_top as i32;
        }
    }
    (open.is_empty() && !devices.is_empty()).then_some(devices)
}

/// Gives each value its usage. The last one is that of all those left.
fn add_fields(fields: &mut Vec<Field>, like: Field, usages: &[(u16, Range)]) {
    if usages.is_empty() || !like.is_variable() {
        // Of a list, any of them: each one with the same bits.
        for &(page, usages) in usages {
            fields.push(Field {
                page,
                usages,
                ..like.clone()
            });
        }
        if usages.is_empty() {
            fields.push(like);
        }
        return;
    }
    let (mut left, mut bit) = (like.count, like.bit);
    for &(page, mut usages) in usages {
        if left == 0 {
            return;
        }
        let many = usages.last - usages.first;
        let count = many.saturating_add(1).min(left);
        if usages.is_range() {
            usages.last = usages.first + (count - 1);
        }
        fields.push(Field {
            page,
            usages,
            bit,
            count,
            ..like.clone()
        });
        left -= count;
        bit += usize::from(count) * usize::from(like.size);
    }
    if left > 0
        && let Some(last) = fields.last_mut()
        && !last.usages.is_range()
    {
        last.count += left;
    }
}

/// Reads some bits of a report, from the byte after its number.
pub fn read(data: &[u8], bit: usize, size: usize) -> Option<u32> {
    let mut value = 0;
    for at in 0..size.min(32) {
        let place = bit + at;
        let byte = data.get(place / 8)?;
        value |= u32::from(byte >> (place % 8) & 1) << at;
    }
    Some(value)
}

pub fn write(data: &mut [u8], bit: usize, size: usize, value: u32) -> Option<()> {
    for at in 0..size {
        let place = bit + at;
        let is_set = at < 32 && value >> at & 1 != 0;
        let byte = data.get_mut(place / 8)?;
        *byte = *byte & !(1 << (place % 8)) | (is_set as u8) << (place % 8);
    }
    Some(())
}

/// The value with its sign, if it can be negative.
pub fn signed(value: u32, size: u16, logical: (i32, i32)) -> i32 {
    let is_whole = !(1..32).contains(&size);
    match logical.0 < 0 && !is_whole {
        true => (value << (32 - size)) as i32 >> (32 - size),
        false => value as i32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gamepad: sixteen buttons, a hat and four axes; what it is told, and its settings.
    const PAD: &[u8] = &[
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x10, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x10, 0x81, 0x02, 0x05, 0x01, 0x09, 0x39, 0x25, 0x07,
        0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x81, 0x03, 0xA1, 0x00, 0x09, 0x30, 0x09, 0x31, 0x09,
        0x32, 0x09, 0x35, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, 0xC0, 0x85, 0x02,
        0x06, 0x00, 0xFF, 0x09, 0x01, 0x95, 0x03, 0x91, 0x02, 0x85, 0x03, 0x09, 0x02, 0x95, 0x08,
        0xB1, 0x02, 0xC0,
    ];

    #[test]
    fn gamepad() {
        let all = parse(PAD).unwrap();
        let [pad] = &all[..] else { panic!("one") };
        assert_eq!((pad.collections[0].page, pad.collections[0].usage), (1, 5));
        assert_eq!((pad.collections.len(), pad.collections[1].parent), (2, 0));
        assert!(pad.is_numbered());
        assert_eq!(Kind::ALL.map(|kind| pad.length(kind)), [8, 4, 9]);
        assert_eq!(pad.length_of(Kind::Output, 1), None);
        let input: Vec<_> = pad.used(Kind::Input).collect();
        // The buttons, the hat and the axes: not what only fills.
        assert_eq!(input.len(), 6);
        assert_eq!(input[0].usages, Range { first: 1, last: 16 });
        assert!(input[0].is_button() && !input[1].is_button() && input[1].has_null());
        let axes: Vec<_> = input[2..].iter().map(|one| one.usages.first).collect();
        assert_eq!(axes, [0x30, 0x31, 0x32, 0x35]);
        let places: Vec<_> = input.iter().map(|one| one.bit).collect();
        assert_eq!(places, [0, 16, 24, 32, 40, 48]);
        assert_eq!((input[2].logical, input[2].collection), ((0, 255), 1));
        // A usage is that of all those left.
        assert_eq!(pad.used(Kind::Feature).next().unwrap().count, 8);
    }

    #[test]
    fn wrong_ones() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&PAD[..PAD.len() - 1]), None);
        for size in 0..PAD.len() {
            _ = parse(&PAD[..size]);
        }
        // An end without a start, and something outside of everything.
        assert_eq!(parse(&[0xC0]), None);
        assert_eq!(parse(&[0x75, 0x08, 0x95, 0x01, 0x81, 0x02]), None);
        // Four thousand million values.
        let huge = [
            0xA1, 0x01, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x02,
            0xC0,
        ];
        assert_eq!(parse(&huge), None);
    }

    #[test]
    fn bits() {
        let mut data = [0; 3];
        write(&mut data, 6, 9, 0x155).unwrap();
        assert_eq!(read(&data, 6, 9), Some(0x155));
        assert_eq!(data, [0x40, 0x55, 0]);
        assert_eq!(write(&mut data, 20, 8, 1), None);
        assert_eq!(read(&data, 24, 1), None);
        assert_eq!(signed(0xFF, 8, (-127, 127)), -1);
        assert_eq!(signed(0xFF, 8, (0, 255)), 255);
    }
}
