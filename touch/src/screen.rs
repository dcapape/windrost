//! Finds a touch screen in what a HID device says of itself, and reads its reports.
//!
//! There are two kinds: those that say where each finger is, with a collection for each one, and the
//! old ones, which only know of one.

use crate::{Finger, WHOLE};
use alloc::vec;
use alloc::vec::Vec;
use usb::hid::{Device, Field, Kind};

const DESKTOP: u16 = 0x01;
const BUTTON: u16 = 0x09;
const DIGITIZER: u16 = 0x0D;

const TOUCH_SCREEN: u16 = 0x04;
const SETTINGS: u16 = 0x0E;
const FINGER: u16 = 0x22;
const IS_TOUCHING: u16 = 0x42;
const IS_FINGER: u16 = 0x47;
const NUMBER: u16 = 0x51;
const MODE: u16 = 0x52;
const COUNT: u16 = 0x54;
const MOST: u16 = 0x55;
const X: u16 = 0x30;
const Y: u16 = 0x31;

/// A number inside a report.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Value {
    bit: usize,
    size: usize,
    logical: (i32, i32),
}

impl Value {
    /// `report` has its number in front, which is not counted.
    fn read(self, report: &[u8]) -> i32 {
        let bits = (0..self.size).fold(0u32, |value, bit| {
            let at = self.bit + bit;
            let byte = report.get(1 + at / 8).copied().unwrap_or(0);
            value | u32::from(byte >> (at % 8) & 1) << bit
        });
        match self.logical.0 < 0 {
            true => (bits << (32 - self.size)) as i32 >> (32 - self.size),
            false => bits as i32,
        }
    }

    /// Which part of the whole it is. `None` if it is out of what it says that it can be, which is how
    /// some say that there is nothing.
    fn part(self, report: &[u8]) -> Option<i32> {
        let (least, most) = (i64::from(self.logical.0), i64::from(self.logical.1));
        let value = i64::from(self.read(report));
        let range = most - least;
        // To the nearest one, as in `Finger::on`.
        (least..=most)
            .contains(&value)
            .then(|| (((value - least) * i64::from(WHOLE - 1) + range / 2) / range) as i32)
    }
}

/// What a report says of a finger.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    is_touching: Value,
    /// If not, it is a palm.
    is_finger: Option<Value>,
    number: Option<Value>,
    x: Value,
    y: Value,
}

/// A report that is given to the device or asked of it, with its number in front.
pub type Report = Vec<u8>;

pub struct Screen {
    report: u8,
    /// Those that fit in a report. With more, they come in several.
    places: Vec<Place>,
    count: Option<Value>,
    size: usize,
    /// What it has to be told so that it gives the fingers, and not a mouse.
    pub order: Option<Report>,
    /// What it has to be asked before it starts: some do not say anything until then.
    pub question: Option<Report>,
    /// What there is of those that do not fit in a report.
    fingers: Vec<Finger>,
    missing: usize,
}

/// The first number with that meaning.
fn find(all: &[&Field], page: u16, usage: u16) -> Option<Value> {
    let field = all
        .iter()
        .find(|one| one.page == page && one.has(usage) && one.is_variable())?;
    let size = usize::from(field.size);
    let which = usize::from(usage - field.usages.first);
    ((1..=32).contains(&size) && which < usize::from(field.count)).then(|| Value {
        bit: field.bit + which * size,
        size,
        logical: field.logical,
    })
}

/// The same, if it is a place on the glass.
fn find_side(all: &[&Field], usage: u16) -> Option<Value> {
    let absolute: Vec<&Field> = all
        .iter()
        .copied()
        .filter(|one| one.is_absolute())
        .collect();
    find(&absolute, DESKTOP, usage).filter(|one| one.logical.0 < one.logical.1)
}

impl Place {
    fn find(all: &[&Field]) -> Option<Self> {
        let touching = find(all, DIGITIZER, IS_TOUCHING);
        Some(Self {
            is_touching: touching.or_else(|| find(all, BUTTON, 1))?,
            is_finger: find(all, DIGITIZER, IS_FINGER),
            number: find(all, DIGITIZER, NUMBER),
            x: find_side(all, X)?,
            y: find_side(all, Y)?,
        })
    }
}

/// Whether a collection is that one or is inside it.
fn is_inside(device: &Device, mut inner: u16, outer: u16) -> bool {
    loop {
        if inner == outer {
            return true;
        }
        match device.collections.get(usize::from(inner)) {
            // The first one is its own parent.
            Some(one) if one.parent != inner => inner = one.parent,
            _ => return false,
        }
    }
}

/// An empty report of that kind, with its number.
fn empty(device: &Device, kind: Kind, report: u8) -> Option<Report> {
    let mut data = vec![0; device.length_of(kind, report)?];
    *data.first_mut()? = report;
    Some(data)
}

impl Screen {
    /// The touch screen that the collection `which` of a device is, if it is one. `all` are all of them.
    pub fn find(all: &[Device], which: usize) -> Option<Self> {
        let device = all.get(which)?;
        let whole = device.collections.first()?;
        if (whole.page, whole.usage) != (DIGITIZER, TOUCH_SCREEN) {
            return None;
        }
        let input: Vec<&Field> = device.used(Kind::Input).collect();
        let fingers = device.collections.iter().enumerate();
        let fingers = fingers.filter(|(_, one)| (one.page, one.usage) == (DIGITIZER, FINGER));
        let mut found: Vec<(u8, Place)> = Vec::new();
        for (number, _) in fingers {
            let own = input.iter().copied();
            let own = own.filter(|one| is_inside(device, one.collection, number as u16));
            let own: Vec<&Field> = own.collect();
            if let (Some(place), Some(first)) = (Place::find(&own), own.first()) {
                found.push((first.report, place));
            }
        }
        if found.is_empty() {
            // One that only knows of a finger.
            let first = input
                .iter()
                .find(|one| one.page == DESKTOP && one.has(X) && one.is_absolute())?;
            let own = input.iter().copied();
            let own: Vec<&Field> = own.filter(|one| one.report == first.report).collect();
            found.push((first.report, Place::find(&own)?));
        }
        let report = found[0].0;
        let places = found.iter().filter(|one| one.0 == report);
        let general: Vec<&Field> = input
            .iter()
            .copied()
            .filter(|one| one.report == report)
            .collect();
        let features: Vec<&Field> = device.used(Kind::Feature).collect();
        let most = features
            .iter()
            .find(|one| one.page == DIGITIZER && one.has(MOST));
        Some(Self {
            report,
            places: places.map(|one| one.1).collect(),
            count: find(&general, DIGITIZER, COUNT),
            size: device.length_of(Kind::Input, report)?,
            order: order(all),
            question: most.and_then(|one| empty(device, Kind::Feature, one.report)),
            fingers: Vec::new(),
            missing: 0,
        })
    }

    /// The fingers that are on the glass, in parts of `WHOLE`, once all of them have come.
    pub fn read(&mut self, report: &[u8]) -> Option<Vec<Finger>> {
        if report.len() < self.size || report.first() != Some(&self.report) {
            return None;
        }
        let count = self.count.map(|value| value.read(report).max(0) as usize);
        match count {
            // In the ones after the first one it is zero.
            Some(0) if self.missing > 0 => {}
            _ => {
                self.fingers.clear();
                self.missing = count.unwrap_or(self.places.len());
            }
        }
        let here = self.missing.min(self.places.len());
        self.missing -= here;
        for (which, place) in self.places[..here].iter().enumerate() {
            let is_set = |value: Value| value.read(report) != 0;
            if !is_set(place.is_touching) || !place.is_finger.is_none_or(is_set) {
                continue;
            }
            let number = place.number.map(|value| value.read(report) as u32);
            let number = number.unwrap_or(which as u32);
            let (Some(x), Some(y)) = (place.x.part(report), place.y.part(report)) else {
                continue;
            };
            // Some repeat the first one to fill the report.
            if self.fingers.iter().all(|one| one.number != number) {
                self.fingers.push(Finger { number, x, y });
            }
        }
        (self.missing == 0).then(|| core::mem::take(&mut self.fingers))
    }
}

/// What puts it in the mode of several fingers, if it has others. It is in a collection of its own.
fn order(all: &[Device]) -> Option<Report> {
    const FINGERS: u32 = 2;
    let is_settings = |one: &&Device| {
        let first = one.collections.first();
        first.is_some_and(|first| (first.page, first.usage) == (DIGITIZER, SETTINGS))
    };
    let device = all.iter().find(is_settings)?;
    let features: Vec<&Field> = device.used(Kind::Feature).collect();
    let mode = find(&features, DIGITIZER, MODE)?;
    let owner = features
        .iter()
        .find(|one| one.page == DIGITIZER && one.has(MODE))?;
    let mut data = empty(device, Kind::Feature, owner.report)?;
    for bit in 0..mode.size {
        let at = mode.bit + bit;
        *data.get_mut(1 + at / 8)? |= ((FINGERS >> bit & 1) as u8) << (at % 8);
    }
    Some(data)
}
