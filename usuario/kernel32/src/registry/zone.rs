//! The time zone as Windows stores it, in `HKEY_LOCAL_MACHINE\SYSTEM\
//! CurrentControlSet\Control\TimeZoneInformation`.

use super::store::{change, with};
use super::tree::{Change, TIME_ZONE, Tree, Value};
use super::{BINARY, DWORD, Result, SZ, to_bytes, units};
use crate::file::Handle;
use crate::time;
use alloc::vec::Vec;
use comun::zone::{DynamicZone, SystemTime, ZoneInformation, until_null};

/// A clock change, with the fields in the order of `TIME_FIELDS`.
fn put_change(change: &SystemTime) -> Vec<u8> {
    let fields = [
        change.year,
        change.month,
        change.day,
        change.hour,
        change.minute,
        change.second,
        change.milliseconds,
        change.day_of_week,
    ];
    to_bytes(&fields)
}

fn parse_change(data: &[u8]) -> Option<SystemTime> {
    let [
        year,
        month,
        day,
        hour,
        minute,
        second,
        milliseconds,
        day_of_week,
    ] = *units(data).first_chunk()?;
    Some(SystemTime {
        year,
        month,
        day_of_week,
        day,
        hour,
        minute,
        second,
        milliseconds,
    })
}

/// The changes that set a zone in the registry.
pub fn changes(zone: &DynamicZone) -> Vec<Change> {
    let set = |name: &str, kind: u32, data: Vec<u8>| {
        let name = name.encode_utf16().collect();
        Change::Set(TIME_ZONE, Value::new(name, kind, data))
    };
    let number = |name, value: i32| set(name, DWORD, value.to_le_bytes().to_vec());
    let text = |name, value: &[u16]| {
        let value = [until_null(value), &[0]].concat();
        set(name, SZ, to_bytes(&value))
    };
    let information = &zone.zone;
    alloc::vec![
        number("Bias", information.bias),
        number("DaylightBias", information.daylight_bias),
        text("DaylightName", &information.daylight_name),
        set("DaylightStart", BINARY, put_change(&information.daylight)),
        number("DynamicDaylightTimeDisabled", zone.fixed as i32),
        number("StandardBias", information.standard_bias),
        text("StandardName", &information.standard_name),
        set("StandardStart", BINARY, put_change(&information.standard)),
        text("TimeZoneKeyName", &zone.key),
    ]
}

/// Whatever is missing stays at zero, as if there were no clock changes.
fn parse(tree: &Tree) -> DynamicZone {
    let value = |name: &str| {
        let name: Vec<u16> = name.encode_utf16().collect();
        tree.get(TIME_ZONE)?.value(&name)
    };
    let number = |name| {
        let data = value(name).and_then(|value| value.data.first_chunk());
        data.map_or(0, |data| i32::from_le_bytes(*data))
    };
    let change = |name| {
        let change = value(name).and_then(|value| parse_change(&value.data));
        change.unwrap_or_default()
    };
    fn text<const N: usize>(value: Option<&Value>) -> [u16; N] {
        let mut result = [0; N];
        let text = value.map(|value| units(&value.data)).unwrap_or_default();
        let text = until_null(&text);
        let count = text.len().min(N - 1);
        result[..count].copy_from_slice(&text[..count]);
        result
    }
    DynamicZone {
        zone: ZoneInformation {
            bias: number("Bias"),
            standard_name: text(value("StandardName")),
            standard: change("StandardStart"),
            standard_bias: number("StandardBias"),
            daylight_name: text(value("DaylightName")),
            daylight: change("DaylightStart"),
            daylight_bias: number("DaylightBias"),
        },
        key: text(value("TimeZoneKeyName")),
        fixed: (number("DynamicDaylightTimeDisabled") != 0) as u8,
    }
}

/// The chosen zone and an event that signals the next change to the registry.
pub fn read_zone() -> Result<(DynamicZone, Handle)> {
    with(|store| {
        Ok((
            parse(&store.tree),
            store.next_change(super::tree::Part::Machine)?,
        ))
    })
}

pub fn save_zone(zone: &DynamicZone) -> Result {
    change(|store| {
        let mut changes = changes(zone);
        changes.push(Change::Touch(TIME_ZONE, time::now()));
        store.commit(changes)
    })
}
