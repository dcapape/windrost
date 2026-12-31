//! The finger mode of the touchpads that Windows calls precision ones: where each finger is, instead of
//! the movement of a mouse.

use crate::fingers::Finger;
use crate::report::{BUTTONS, Description, Field, Found, Way, X, Y, usage};
use alloc::vec;
use alloc::vec::Vec;

const DIGITIZER: u32 = 0x0D;
const TOUCHPAD: u32 = usage(DIGITIZER, 0x05);
const SETTINGS: u32 = usage(DIGITIZER, 0x0E);
const FINGER: u32 = usage(DIGITIZER, 0x22);
const IS_TOUCHING: u32 = usage(DIGITIZER, 0x42);
const IS_FINGER: u32 = usage(DIGITIZER, 0x47);
const NUMBER: u32 = usage(DIGITIZER, 0x51);
const MODE: u32 = usage(DIGITIZER, 0x52);
const COUNT: u32 = usage(DIGITIZER, 0x54);
/// Whether it tells about the fingers, and about the button.
const SWITCHES: [u32; 2] = [usage(DIGITIZER, 0x57), usage(DIGITIZER, 0x58)];

#[derive(Clone, Debug)]
struct Place {
    is_touching: Field,
    /// If not, it is a palm.
    is_finger: Option<Field>,
    number: Option<Field>,
    x: Field,
    y: Field,
}

pub struct Touch {
    id: Option<u8>,
    /// Those that fit in a report. With more, they come in several.
    places: Vec<Place>,
    count: Option<Field>,
    buttons: [Option<Field>; 3],
    /// The largest numbers, and what the first one measures, in thousandths of a millimetre.
    most: (u32, u32),
    width: u32,
    size: usize,
    /// What it has to be told for it to work like this: the number of each report and what it has.
    pub orders: Vec<(Option<u8>, Vec<u8>)>,
    /// What there is still of those that do not fit in a report.
    fingers: Vec<Finger>,
    missing: usize,
}

/// What there is on it at once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub fingers: Vec<Finger>,
    pub buttons: u8,
}

impl Touch {
    pub(crate) fn find(description: &Description) -> Option<Self> {
        let orders = orders(description)?;
        let mut all = description.applications(TOUCHPAD);
        all.find_map(|found| Self::from(description, &found, &orders))
    }

    fn from(
        description: &Description,
        found: &[Found],
        orders: &[(Option<u8>, Vec<u8>)],
    ) -> Option<Self> {
        let is_x = |one: &&Found| {
            let is_in_finger = description.usage_of(one.group) == FINGER;
            one.way == Way::Input && one.what == X && !one.is_relative && is_in_finger
        };
        let first = found.iter().find(is_x)?;
        let id = first.report;
        let same = |one: &&Found| one.way == Way::Input && one.report == id;
        let of = |group: usize, what: u32| {
            let mut all = found.iter().filter(same);
            all.find(|one| one.group == group && one.what == what)
        };
        let field = |group: usize, what: u32| of(group, what).map(|one| one.field);
        let place = |x: &Found| {
            Some(Place {
                is_touching: field(x.group, IS_TOUCHING)?,
                is_finger: field(x.group, IS_FINGER),
                number: field(x.group, NUMBER),
                x: x.field,
                y: field(x.group, Y)?,
            })
        };
        let places: Vec<Place> = found
            .iter()
            .filter(same)
            .filter(is_x)
            .filter_map(place)
            .collect();
        let most = (first.most, of(first.group, Y)?.most);
        if places.is_empty() || most.0 == 0 || most.1 == 0 {
            return None;
        }
        let general = |what: u32| {
            let mut all = found.iter().filter(same);
            all.find(|one| one.what == what).map(|one| one.field)
        };
        /// Those that do not say it, or say something that cannot be.
        const USUAL: u32 = 100_000;
        let width = first
            .length
            .filter(|length| (20_000..=400_000).contains(length));
        Some(Self {
            id,
            places,
            count: general(COUNT),
            buttons: BUTTONS.map(general),
            most,
            width: width.unwrap_or(USUAL),
            size: description.size(Way::Input, id),
            orders: orders.to_vec(),
            fingers: Vec::new(),
            missing: 0,
        })
    }

    /// How many bytes a report takes up.
    pub fn size(&self) -> usize {
        self.size + usize::from(self.id.is_some())
    }

    /// Its width and its height, in thousandths of a millimetre.
    pub fn area(&self) -> (i32, i32) {
        let (width, height) = (self.width, self.distance(self.most.1));
        (width as i32, height)
    }

    /// If its button is the whole touchpad, it only has one.
    pub fn has_right_button(&self) -> bool {
        self.buttons[1].is_some()
    }

    fn distance(&self, value: u32) -> i32 {
        // Both sides are counted alike.
        let all = value as u64 * self.width as u64 / self.most.0 as u64;
        all.min(1 << 20) as i32
    }

    /// Whether a report is one of these.
    pub fn is_its(&self, report: &[u8]) -> bool {
        report.len() >= self.size() && (self.id.is_none() || report.first() == self.id.as_ref())
    }

    /// What there is on it, once all of it has come.
    pub fn read(&mut self, report: &[u8]) -> Option<Frame> {
        if !self.is_its(report) {
            return None;
        }
        let report = &report[usize::from(self.id.is_some())..];
        let count = self.count.map(|field| field.read(report) as usize);
        // In the ones after the first one it is zero.
        match count {
            Some(0) if self.missing > 0 => {}
            _ => {
                self.fingers.clear();
                self.missing = count.unwrap_or(self.places.len());
            }
        }
        let here = self.missing.min(self.places.len());
        self.missing -= here;
        for (which, place) in self.places[..here].iter().enumerate() {
            let is_set = |field: Field| field.read(report) != 0;
            if is_set(place.is_touching) && place.is_finger.is_none_or(is_set) {
                let number = place.number.map(|field| field.read(report));
                self.fingers.push(Finger {
                    number: number.unwrap_or(which as u32),
                    x: self.distance(place.x.read(report)),
                    y: self.distance(place.y.read(report)),
                });
            }
        }
        if self.missing > 0 {
            return None;
        }
        let buttons = self.buttons.iter().enumerate();
        let buttons = buttons.fold(0, |all, (which, field)| {
            let is_down = field.is_some_and(|field| field.read(report) != 0);
            all | u8::from(is_down) << which
        });
        Some(Frame {
            fingers: core::mem::take(&mut self.fingers),
            buttons,
        })
    }
}

/// What puts it in this mode. None, if it cannot be.
fn orders(description: &Description) -> Option<Vec<(Option<u8>, Vec<u8>)>> {
    const FINGERS: u32 = 3;
    let settings = description.applications(SETTINGS).flatten();
    let settings = settings.filter(|one| one.way == Way::Feature);
    let mut orders: Vec<(Option<u8>, Vec<u8>)> = Vec::new();
    let mut has_mode = false;
    for one in settings {
        let value = match one.what {
            MODE => FINGERS,
            what if SWITCHES.contains(&what) => 1,
            _ => continue,
        };
        has_mode |= one.what == MODE;
        let index = orders.iter().position(|(report, _)| *report == one.report);
        let index = index.unwrap_or_else(|| {
            let size = description.size(Way::Feature, one.report);
            orders.push((one.report, vec![0; size]));
            orders.len() - 1
        });
        let data = &mut orders[index].1;
        for bit in 0..one.field.size {
            let at = one.field.at + bit;
            data[at / 8] |= ((value >> bit & 1) as u8) << (at % 8);
        }
    }
    has_mode.then_some(orders)
}
