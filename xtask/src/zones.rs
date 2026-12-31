//! The list of windrost time zones. It comes from this Windows, which keeps it up to date, and
//! is not stored in the repository. The first is the one in use now, which will be windrost's
//! until another is chosen. `comun/src/zone.rs` explains the format.

use crate::Result;
use comun::zone::{DynamicZone, Rule, SystemTime, ZoneInformation, until_null};
use std::fmt::Write;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDynamicTimeZoneInformation(zone: *mut DynamicZone) -> u32;
    fn GetTimeZoneInformationForYear(
        year: u16,
        from: *const DynamicZone,
        to: *mut ZoneInformation,
    ) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn EnumDynamicTimeZoneInformation(index: u32, zone: *mut DynamicZone) -> u32;
    fn GetDynamicTimeZoneInformationEffectiveYears(
        zone: *const DynamicZone,
        first: *mut u32,
        last: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(
        key: isize,
        path: *const u16,
        options: u32,
        access: u32,
        new: *mut isize,
    ) -> u32;
    fn RegLoadMUIStringW(
        key: isize,
        name: *const u16,
        text: *mut u16,
        size: u32,
        needed: *mut u32,
        flags: u32,
        folder: *const u16,
    ) -> u32;
    fn RegCloseKey(key: isize) -> u32;
}

const EMPTY: DynamicZone = DynamicZone {
    zone: ZoneInformation::EMPTY,
    key: [0; 128],
    fixed: 0,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(until_null(units))
}

fn numbers(change: &SystemTime) -> String {
    format!(
        "{} {} {} {} {} {} {} {}",
        change.year,
        change.month,
        change.day_of_week,
        change.day,
        change.hour,
        change.minute,
        change.second,
        change.milliseconds
    )
}

fn describe_rule(rule: &Rule) -> String {
    let (standard, daylight) = (numbers(&rule.standard), numbers(&rule.daylight));
    let (bias, extra, summer) = (rule.bias, rule.standard_bias, rule.daylight_bias);
    format!("{bias} {standard} {extra} {daylight} {summer}")
}

/// How Windows describes a zone, in its language: "(UTC+01:00) Brussels, Copenhagen...".
fn display(key: &str) -> Result<String> {
    const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const READ: u32 = 0x2_0019;
    let path = format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones\{key}");
    let (mut opened, mut units, mut needed) = (0, [0; 512], 0);
    // SAFETY: the strings are null-terminated and the pointers are valid on each call.
    let error = unsafe {
        let error = RegOpenKeyExW(LOCAL_MACHINE, wide(&path).as_ptr(), 0, READ, &mut opened);
        if error != 0 {
            return Err(format!("zone {key} not found: error {error}").into());
        }
        let size = size_of_val(&units) as u32;
        let name = wide("MUI_Display");
        // The strings are in `tzres.dll`, which is looked for in this folder.
        let folder = wide(r"C:\Windows\System32");
        let text = units.as_mut_ptr();
        let error = RegLoadMUIStringW(
            opened,
            name.as_ptr(),
            text,
            size,
            &mut needed,
            0,
            folder.as_ptr(),
        );
        RegCloseKey(opened);
        error
    };
    if error != 0 {
        return Err(format!("cannot read zone {key}: error {error}").into());
    }
    Ok(text(&units))
}

fn describe(zone: &DynamicZone) -> Result<String> {
    let key = text(&zone.key);
    let mut lines = format!(
        "{key}\t{}\t{}\n",
        display(&key)?,
        describe_rule(&zone.zone.rule())
    );
    let (mut first, mut last) = (0, 0);
    // SAFETY: the pointer is valid during the call.
    let error = unsafe { GetDynamicTimeZoneInformationEffectiveYears(zone, &mut first, &mut last) };
    if error != 0 {
        // It has always had the same rule.
        return Ok(lines);
    }
    let mut before = String::new();
    for year in first..=last {
        let mut old = EMPTY.zone;
        // SAFETY: same as above.
        if unsafe { GetTimeZoneInformationForYear(year as u16, zone, &mut old) } == 0 {
            return Err(format!("cannot read zone {key} in {year}").into());
        }
        let rule = describe_rule(&old.rule());
        // The last year is also noted: after it, its rule applies.
        if rule != before || year == last {
            writeln!(lines, "\t{year}\t{rule}")?;
        }
        before = rule;
    }
    Ok(lines)
}

pub fn list() -> Result<String> {
    let mut current = EMPTY;
    // SAFETY: the pointer is valid during the call.
    if unsafe { GetDynamicTimeZoneInformation(&mut current) } == u32::MAX {
        return Err("cannot determine this machine's time zone".into());
    }
    let mut zones = Vec::new();
    let mut zone = EMPTY;
    // SAFETY: same as above.
    while unsafe { EnumDynamicTimeZoneInformation(zones.len() as u32, &mut zone) } == 0 {
        zones.push(zone);
    }
    // The first one, this machine's. The rest keep their order.
    let is_current = |zone: &DynamicZone| until_null(&zone.key) == until_null(&current.key);
    zones.sort_by_key(|zone| !is_current(zone));
    if !zones.first().is_some_and(is_current) {
        return Err("this machine's time zone is not in the Windows list".into());
    }
    zones.iter().map(describe).collect()
}
