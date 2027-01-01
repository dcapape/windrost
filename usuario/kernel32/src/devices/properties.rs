//! What can be asked of a device, in the two ways that there are: with the numbers of always, whose
//! values are those of the registry, and with the keys of `devpkey.h`.

use super::names::{Class, Guid};
use super::nodes::{self, Node, problem};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// `DEVPROPKEY`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Key {
    pub set: Guid,
    pub number: u32,
}

const fn key(set: Guid, number: u32) -> Key {
    Key { set, number }
}

pub enum Value {
    Text(String),
    Texts(Vec<String>),
    Number(u32),
    Id(Guid),
    Truth(bool),
    /// `FILETIME`.
    Time(i64),
}

fn wide_bytes(units: impl Iterator<Item = u16>) -> Vec<u8> {
    units.flat_map(u16::to_le_bytes).collect()
}

impl Value {
    /// Nothing if it is empty.
    fn text(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        (!text.is_empty()).then_some(Self::Text(text))
    }

    fn texts(texts: &[String]) -> Option<Self> {
        (!texts.is_empty()).then(|| Self::Texts(texts.to_vec()))
    }

    /// `REG_SZ` and the others.
    pub fn registry_kind(&self) -> u32 {
        match self {
            Self::Text(_) => 1,
            Self::Id(_) | Self::Truth(_) | Self::Time(_) => 3,
            Self::Number(_) => 4,
            Self::Texts(_) => 7,
        }
    }

    /// `DEVPROP_TYPE_STRING` and the others.
    pub fn property_kind(&self) -> u32 {
        match self {
            Self::Number(_) => 0x07,
            Self::Id(_) => 0x0D,
            Self::Time(_) => 0x10,
            Self::Truth(_) => 0x11,
            Self::Text(_) => 0x12,
            Self::Texts(_) => 0x2012,
        }
    }

    /// Everything in one, with a null after each text and another one at the end of a list.
    fn joined(&self) -> Option<String> {
        match self {
            Self::Text(text) => Some(format!("{text}\0")),
            Self::Texts(texts) => {
                let mut all: String = texts.iter().map(|text| format!("{text}\0")).collect();
                all.push('\0');
                Some(all)
            }
            _ => None,
        }
    }

    /// `is_wide`: its texts are in UTF-16.
    pub fn bytes(&self, is_wide: bool) -> Vec<u8> {
        match self {
            Self::Number(number) => number.to_le_bytes().to_vec(),
            Self::Time(time) => time.to_le_bytes().to_vec(),
            Self::Truth(value) => alloc::vec![if *value { 0xFF } else { 0 }],
            Self::Id(Guid(a, b, c, rest)) => {
                let mut bytes = a.to_le_bytes().to_vec();
                bytes.extend(b.to_le_bytes());
                bytes.extend(c.to_le_bytes());
                bytes.extend(rest);
                bytes
            }
            _ => {
                let text = self.joined().unwrap_or_default();
                match is_wide {
                    true => wide_bytes(text.encode_utf16()),
                    false => text.into_bytes(),
                }
            }
        }
    }
}

pub fn id_text(id: &Guid) -> String {
    let Guid(a, b, c, [d, e, f, g, h, i, j, k]) = id;
    format!("{{{a:08x}-{b:04x}-{c:04x}-{d:02x}{e:02x}-{f:02x}{g:02x}{h:02x}{i:02x}{j:02x}{k:02x}}}")
}

/// The bits of `CM_Get_DevNode_Status`.
pub fn status(node: &Node) -> u32 {
    const ROOT_ENUMERATED: u32 = 0x1;
    const DRIVER_LOADED: u32 = 0x2;
    const ENUMERATOR_LOADED: u32 = 0x4;
    const STARTED: u32 = 0x8;
    const HAS_PROBLEM: u32 = 0x400;
    const DISABLEABLE: u32 = 0x2000;
    if node.is_root() {
        return ROOT_ENUMERATED | DRIVER_LOADED | STARTED;
    }
    let own = if node.installed.is_some() || node.own.is_some() {
        DISABLEABLE
    } else {
        0
    };
    own | match node.problem {
        0 => DRIVER_LOADED | ENUMERATOR_LOADED | STARTED,
        problem::NO_DRIVER | problem::DISABLED => HAS_PROBLEM,
        _ => DRIVER_LOADED | ENUMERATOR_LOADED | HAS_PROBLEM,
    }
}

/// `CM_DEVCAP_…`: what can be done with it.
fn abilities(node: &Node) -> u32 {
    const REMOVABLE: u32 = 0x4;
    const UNIQUE: u32 = 0x10;
    const SURPRISE: u32 = 0x80;
    let is_plugged = node.bus_name() == "USB" && !node.id.starts_with(r"USB\ROOT_HUB");
    let has_serial = is_plugged && !node.id.contains("\\5&");
    let removable = if is_plugged { REMOVABLE | SURPRISE } else { 0 };
    removable | if has_serial { UNIQUE } else { 0 }
}

/// Its key in the registry of Windows: the class and a number.
fn driver_key(node: &Node) -> Option<Value> {
    if let Some(installed) = &node.installed {
        return Value::text(&installed.key);
    }
    let class = node.class?;
    let all = nodes::all();
    let mut same = all
        .iter()
        .filter(|(_, one)| one.class == Some(class) && one.installed.is_none());
    let at = same.position(|(_, one)| one.id == node.id)?;
    Value::text(format!("{}\\{at:04}", id_text(&class.id)))
}

/// `SPDRP_…`, which in `cfgmgr32` are one more.
pub fn by_number(node: &Node, number: u32) -> Option<Value> {
    // That of the root is only its place.
    if node.is_root() {
        return None;
    }
    match number {
        0x00 => Value::text(&node.description),
        0x01 => Value::texts(&node.hardware),
        0x02 => Value::texts(&node.compatible),
        0x04 => Value::text(&node.service),
        0x07 => Value::text(node.class?.name),
        0x08 => Value::text(id_text(&node.class?.id)),
        0x09 => driver_key(node),
        0x0A => Some(Value::Number((node.problem == problem::DISABLED).into())),
        0x0B => Value::text(&node.maker),
        0x0C => Value::text(&node.name),
        0x0D => Value::text(&node.location),
        0x0F => Some(Value::Number(abilities(node))),
        0x15 => node.bus.map(Value::Number),
        0x16 => Value::text(node.bus_name()),
        0x1C => node.address.map(Value::Number),
        // `InstallStateInstalled` and `InstallStateNeedsReinstall`.
        0x22 => Some(Value::Number((node.problem == problem::NO_DRIVER).into())),
        0x23 => Value::texts(core::slice::from_ref(&node.path)).filter(|_| !node.path.is_empty()),
        _ => None,
    }
}

const NAME: Key = key(
    Guid(
        0xB725_F130,
        0x47EF,
        0x101A,
        [0xA5, 0xF1, 0x02, 0x60, 0x8C, 0x9E, 0xEB, 0xAC],
    ),
    10,
);
const OF_DEVICE: Guid = Guid(
    0xA45C_254E,
    0xDF1C,
    0x4EFD,
    [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
);
const OF_STATE: Guid = Guid(
    0x4340_A6C5,
    0x93FA,
    0x4706,
    [0x97, 0x2C, 0x7B, 0x64, 0x80, 0x08, 0xA5, 0xA7],
);
const OF_PRESENCE: Guid = Guid(
    0x540B_947E,
    0x8B40,
    0x45BC,
    [0xA8, 0xA2, 0x6A, 0x0B, 0x89, 0x4C, 0xBD, 0xA2],
);
const OF_DRIVER: Guid = Guid(
    0xA8B8_65DD,
    0x2E3D,
    0x4094,
    [0xAD, 0x97, 0xE5, 0x93, 0xA7, 0x0C, 0x75, 0xD6],
);
pub const INSTANCE: Key = key(
    Guid(
        0x78C3_4FC8,
        0x104A,
        0x4ACA,
        [0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57],
    ),
    256,
);

/// The number of always that each one of `OF_DEVICE` has.
const SAME: [(u32, u32); 17] = [
    (2, 0x00),
    (3, 0x01),
    (4, 0x02),
    (6, 0x04),
    (9, 0x07),
    (10, 0x08),
    (11, 0x09),
    (12, 0x0A),
    (13, 0x0B),
    (14, 0x0C),
    (15, 0x0D),
    (17, 0x0F),
    (23, 0x15),
    (24, 0x16),
    (30, 0x1C),
    (36, 0x22),
    (37, 0x23),
];

/// Those that a device has, and who gives each one.
pub fn by_key(node: &Node, asked: &Key) -> Option<Value> {
    if *asked == INSTANCE {
        return Value::text(&node.id);
    }
    if *asked == NAME {
        return Value::text(node.shown());
    }
    let ids = |mut nodes: Vec<(u32, alloc::sync::Arc<Node>)>| {
        nodes.retain(|(_, one)| one.id != node.id);
        let ids: Vec<String> = nodes.into_iter().map(|(_, one)| one.id.clone()).collect();
        Value::texts(&ids)
    };
    let has_driver = node.class.is_some() && !node.service.is_empty();
    match (asked.set, asked.number) {
        (OF_DEVICE, 10) => Some(Value::Id(node.class?.id)),
        (OF_DEVICE, number) => {
            let (_, same) = SAME.iter().find(|one| one.0 == number)?;
            by_number(node, *same)
        }
        (OF_STATE, 2) => Some(Value::Number(status(node))),
        (OF_STATE, 3) => Some(Value::Number(node.problem)),
        (OF_STATE, 7 | 9) => ids(nodes::children(&node.id)),
        (OF_STATE, 8) => Value::text(&node.parent),
        (OF_STATE, 10) if !node.is_root() => ids(nodes::children(&node.parent)),
        (OF_PRESENCE, 4) => Value::text(&node.reported),
        (OF_PRESENCE, 5) => Some(Value::Truth(true)),
        (OF_PRESENCE, 6) => Some(Value::Truth(node.problem != 0)),
        (OF_DRIVER, number) if node.installed.is_some() => {
            let own = node.installed.as_ref()?;
            match number {
                2 => (own.date != 0).then_some(Value::Time(own.date)),
                3 => Value::text(&own.version),
                4 => Value::text(&node.description),
                5 => Value::text(&own.inf),
                6 => Value::text(&own.section),
                7 => Value::text(&own.extension),
                8 => Value::text(&own.matching),
                9 => Value::text(&own.provider),
                _ => None,
            }
        }
        // The drivers are part of the kernel, with its version. They have no date and no `.inf`.
        (OF_DRIVER, 3) if has_driver => Value::text(env!("CARGO_PKG_VERSION")),
        (OF_DRIVER, 4) if has_driver => Value::text(&node.description),
        (OF_DRIVER, 9) if has_driver => Value::text("windrost"),
        _ => None,
    }
}

/// All those that `by_key` could give.
pub fn keys(node: &Node) -> Vec<Key> {
    let of = |set: Guid, numbers: &[u32]| -> Vec<Key> {
        numbers.iter().map(|&number| key(set, number)).collect()
    };
    let mut all = alloc::vec![NAME, INSTANCE];
    all.extend(SAME.iter().map(|&(number, _)| key(OF_DEVICE, number)));
    all.extend(of(OF_STATE, &[2, 3, 7, 8, 9, 10]));
    all.extend(of(OF_PRESENCE, &[4, 5, 6]));
    all.extend(of(OF_DRIVER, &[2, 3, 4, 5, 6, 7, 8, 9]));
    all.retain(|key| by_key(node, key).is_some());
    all
}

/// What a class says of itself.
pub fn of_class(class: &Class, asked: &Key) -> Option<Value> {
    const OF_CLASS: Guid = Guid(
        0x259A_BFFC,
        0x50A7,
        0x47CE,
        [0xAF, 0x08, 0x68, 0xC9, 0xA7, 0xD7, 0x33, 0x66],
    );
    let words = || match crate::ui_languages::is_spanish() {
        true => class.words.0.to_string(),
        false => class.words.1.to_string(),
    };
    match (asked.set, asked.number) {
        _ if *asked == NAME => Value::text(words()),
        (OF_CLASS, 2) => Value::text(words()),
        (OF_CLASS, 3) => Value::text(class.name),
        _ => None,
    }
}
