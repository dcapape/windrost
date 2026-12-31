//! The time zone. It is in the registry, in the same key as in Windows (`TimeZoneInformation`), and
//! until someone changes it, it is that of the machine on which windrost was prepared: the first in
//! the list of zones (see `comun/src/zone.rs`).

use crate::file::{Handle, Request, open};
use crate::native::NtReadFile;
use crate::registry::{read_zone, save_zone};
use crate::time::now;
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{IoStatus, file};
use comun::user::Lock;
use comun::zone::{
    DynamicZone, Entry, FILE, Rule, SystemTime, UNITS_PER_MINUTE, ZoneInformation, entries,
    until_null,
};
use core::ptr;

/// Reads the beginning of the list of zones, as far as needed.
fn read_list<T>(enough: impl Fn(&str, bool) -> Option<T>) -> Option<T> {
    read_lines(FILE, enough)
}

/// Reads the beginning of a list, as far as needed. `enough` receives the lines that have been read
/// and whether they are all of them, and returns what it was looking for.
pub fn read_lines<T>(path: &str, enough: impl Fn(&str, bool) -> Option<T>) -> Option<T> {
    const STEP: usize = 16 << 10;
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let request = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    let (handle, _) = unsafe { open(path.as_ptr(), &request) }.ok()?;
    let mut data = Vec::new();
    loop {
        let start = data.len();
        data.resize(start + STEP, 0);
        let mut io = IoStatus::default();
        let none = ptr::null();
        // SAFETY: the pointers are valid during the call.
        let status = unsafe {
            let target = data.as_mut_ptr().add(start);
            NtReadFile(
                handle.0,
                0,
                0,
                0,
                &mut io,
                target,
                STEP as u32,
                &(start as i64),
                none,
            )
        };
        let count = if status.is_success() {
            io.information as usize
        } else {
            0
        };
        data.truncate(start + count);
        let last = count < STEP;
        // The last line may have been cut short.
        let end = data.iter().rposition(|&byte| byte == b'\n')? + 1;
        let text = str::from_utf8(&data[..end]).ok()?;
        if let Some(found) = enough(text, last) {
            return Some(found);
        }
        if last {
            return None;
        }
    }
}

/// Looks up a zone in the list by name, case-insensitively. For the last one read it is not known
/// whether lines are missing, unless everything is already there.
fn find<T>(key: &str, action: impl Fn(&Entry) -> T) -> Option<T> {
    read_list(|text, all| {
        let mut zones = entries(text).peekable();
        while let Some(entry) = zones.next() {
            if entry.key.eq_ignore_ascii_case(key) && (all || zones.peek().is_some()) {
                return Some(action(&entry));
            }
        }
        None
    })
}

fn this_year() -> u16 {
    SystemTime::from_units(now()).year
}

/// That of the machine that prepared windrost.
pub fn initial() -> Option<DynamicZone> {
    read_list(|text, all| {
        let mut zones = entries(text);
        let first = zones.next()?;
        (all || zones.next().is_some()).then(|| first.describe(&first.rule_in(this_year())))
    })
}

fn key_text(key: &[u16]) -> String {
    String::from_utf16_lossy(until_null(key))
}

/// The chosen zone and the rules of other years that this process has used.
struct Cache {
    zone: DynamicZone,
    /// It is signaled on any change to the registry.
    changed: Handle,
}

static CACHE: Lock<Option<Cache>> = Lock::new(None);

/// The chosen zone. It is only read again if something has changed in the registry.
pub fn current() -> DynamicZone {
    const WAIT_TIMEOUT: u32 = 258;
    let mut cache = CACHE.lock();
    if let Some(cache) = &*cache
        && crate::sync::WaitForSingleObject(cache.changed.0, 0) == WAIT_TIMEOUT
    {
        return cache.zone;
    }
    let Ok((mut zone, changed)) = read_zone() else {
        // Without a registry, whichever is known.
        let known = cache.as_ref().map(|cache| cache.zone);
        return known.or_else(initial).unwrap_or(UNIVERSAL);
    };
    // There are zones in which every year is different.
    if zone.fixed == 0 {
        let year = this_year();
        let rule = find(&key_text(&zone.key), |entry| {
            let own = entry.changes_with_years();
            own.then(|| entry.rule_in(year))
        });
        if let Some(rule) = rule.flatten() {
            zone.zone.set_rule(&rule);
        }
    }
    *cache = Some(Cache { zone, changed });
    zone
}

/// Universal time, for when there is nowhere to get another from.
const UNIVERSAL: DynamicZone = DynamicZone {
    zone: ZoneInformation::EMPTY,
    key: [0; 128],
    fixed: 0,
};

/// What a zone is or was like in a year. `None` if it is not in the list.
fn in_year(zone: &DynamicZone, year: u16) -> Option<DynamicZone> {
    find(&key_text(&zone.key), |entry| {
        let rule = if zone.fixed != 0 {
            entry.rule
        } else {
            entry.rule_in(year)
        };
        entry.describe(&rule)
    })
}

/// Rule of the chosen zone in a year.
fn current_rule(year: u16) -> Rule {
    /// The last one looked up: whoever shows many dates usually repeats the year.
    static LAST: Lock<Option<([u16; 128], u16, Rule)>> = Lock::new(None);
    let zone = current();
    if zone.fixed != 0 || zone.key[0] == 0 || year == this_year() {
        return zone.zone.rule();
    }
    let mut last = LAST.lock();
    if let Some((key, known, rule)) = &*last
        && (*key, *known) == (zone.key, year)
    {
        return *rule;
    }
    let found = find(&key_text(&zone.key), |entry| {
        // If it is the same every year, what the registry says prevails.
        entry.changes_with_years().then(|| entry.rule_in(year))
    });
    let rule = found.flatten().unwrap_or(zone.zone.rule());
    *last = Some((zone.key, year, rule));
    rule
}

/// Minutes to add now to local time to get universal time, and whether it is summer.
fn now_bias(rule: &Rule) -> (i64, bool) {
    let daylight = rule.is_daylight(now()).unwrap_or(false);
    (rule.bias_in(daylight), daylight)
}

/// The current local time.
pub fn local_now() -> i64 {
    now() - now_bias(&current().zone.rule()).0 * UNITS_PER_MINUTE
}

// --- Which zone there is ---

/// What the functions that report the zone return.
fn state(zone: &ZoneInformation) -> u32 {
    const UNKNOWN: u32 = 0;
    const STANDARD: u32 = 1;
    const DAYLIGHT: u32 = 2;
    let rule = zone.rule();
    match now_bias(&rule).1 {
        _ if !rule.has_daylight() => UNKNOWN,
        false => STANDARD,
        true => DAYLIGHT,
    }
}

const FAILED: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformation(target: *mut ZoneInformation) -> u32 {
    if target.is_null() {
        fail(error::INVALID_PARAMETER);
        return FAILED;
    }
    let zone = current().zone;
    unsafe { target.write_unaligned(zone) };
    state(&zone)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDynamicTimeZoneInformation(target: *mut DynamicZone) -> u32 {
    if target.is_null() {
        fail(error::INVALID_PARAMETER);
        return FAILED;
    }
    let zone = current();
    unsafe { target.write_unaligned(zone) };
    state(&zone.zone)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformationForYear(
    year: u16,
    zone: *const DynamicZone,
    target: *mut ZoneInformation,
) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let found = if zone.is_null() {
        let mut zone = current().zone;
        zone.set_rule(&current_rule(year));
        Some(zone)
    } else {
        in_year(&unsafe { zone.read_unaligned() }, year).map(|zone| zone.zone)
    };
    let Some(found) = found else {
        return fail(error::FILE_NOT_FOUND);
    };
    unsafe { target.write_unaligned(found) };
    TRUE
}

/// All the zones by name. In the list, the first one is not in its place.
fn in_order(text: &str) -> Vec<DynamicZone> {
    let mut zones: Vec<Entry> = entries(text).collect();
    zones.sort_by_cached_key(|entry| entry.key.to_ascii_lowercase());
    let zones = zones.iter().map(|entry| entry.describe(&entry.rule));
    zones.collect()
}

/// The `advapi32` functions return the error.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDynamicTimeZoneInformation(
    index: u32,
    target: *mut DynamicZone,
) -> u32 {
    const NO_MORE_ITEMS: u32 = 259;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // Whoever asks for one asks for them all, one by one: they are kept until the end.
    static ALL: Lock<Option<Vec<DynamicZone>>> = Lock::new(None);
    let mut all = ALL.lock();
    let zones = match all.take() {
        Some(zones) if index != 0 => Some(zones),
        _ => read_list(|text, is_whole| is_whole.then(|| in_order(text))),
    };
    let found = zones
        .as_ref()
        .and_then(|zones| zones.get(index as usize).copied());
    if found.is_some() {
        *all = zones;
    }
    drop(all);
    let Some(zone) = found else {
        return NO_MORE_ITEMS;
    };
    unsafe { target.write_unaligned(zone) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDynamicTimeZoneInformationEffectiveYears(
    zone: *const DynamicZone,
    first: *mut u32,
    last: *mut u32,
) -> u32 {
    if zone.is_null() || first.is_null() || last.is_null() {
        return error::INVALID_PARAMETER;
    }
    let key = key_text(&unsafe { zone.read_unaligned() }.key);
    let Some((from, to)) = find(&key, |entry| entry.years()).flatten() else {
        return error::FILE_NOT_FOUND;
    };
    unsafe { (*first, *last) = (from as u32, to as u32) };
    0
}

// --- Elegirla ---

fn choose(zone: &DynamicZone) -> Bool {
    // A badly written rule would leave all programs without the time.
    if zone.zone.rule().changes(this_year() as i64).is_err() {
        return fail(error::INVALID_PARAMETER);
    }
    match save_zone(zone) {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDynamicTimeZoneInformation(zone: *const DynamicZone) -> Bool {
    if zone.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    choose(&unsafe { zone.read_unaligned() })
}

/// The old one does not give the name of the zone, so there is no way to know what it was like in
/// other years.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTimeZoneInformation(zone: *const ZoneInformation) -> Bool {
    if zone.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    choose(&DynamicZone {
        zone: unsafe { zone.read_unaligned() },
        ..UNIVERSAL
    })
}

// --- Conversiones ---

type Conversion = fn(&Rule, i64) -> Result<i64, comun::zone::Invalid>;

unsafe fn convert(
    source: *const SystemTime,
    target: *mut SystemTime,
    rule: impl FnOnce(u16) -> Option<Rule>,
    action: Conversion,
) -> Bool {
    if source.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let source = unsafe { source.read_unaligned() };
    let Some(units) = source.to_units() else {
        return fail(error::INVALID_PARAMETER);
    };
    let Some(rule) = rule(source.year) else {
        return fail(error::FILE_NOT_FOUND);
    };
    match action(&rule, units) {
        Ok(units) if units >= 0 => {
            unsafe { target.write_unaligned(SystemTime::from_units(units)) };
            TRUE
        }
        _ => fail(error::INVALID_PARAMETER),
    }
}

/// Rule of the requested zone, or of the chosen one if none is requested.
unsafe fn given(zone: *const ZoneInformation) -> impl FnOnce(u16) -> Option<Rule> {
    move |year| {
        Some(if zone.is_null() {
            current_rule(year)
        } else {
            // SAFETY: the caller of `given` guarantees it.
            unsafe { zone.read_unaligned() }.rule()
        })
    }
}

unsafe fn given_dynamic(zone: *const DynamicZone) -> impl FnOnce(u16) -> Option<Rule> {
    move |year| {
        if zone.is_null() {
            return Some(current_rule(year));
        }
        // SAFETY: same as in `given`.
        let zone = unsafe { zone.read_unaligned() };
        if zone.key[0] == 0 || zone.fixed != 0 {
            return Some(zone.zone.rule());
        }
        in_year(&zone, year).map(|zone| zone.zone.rule())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToTzSpecificLocalTime(
    zone: *const ZoneInformation,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { convert(source, target, given(zone), Rule::to_local) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TzSpecificLocalTimeToSystemTime(
    zone: *const ZoneInformation,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { convert(source, target, given(zone), Rule::to_universal) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToTzSpecificLocalTimeEx(
    zone: *const DynamicZone,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { convert(source, target, given_dynamic(zone), Rule::to_local) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TzSpecificLocalTimeToSystemTimeEx(
    zone: *const DynamicZone,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { convert(source, target, given_dynamic(zone), Rule::to_universal) }
}

/// These two use the current difference, even if the date is from another time of the year.
fn shift(source: *const i64, target: *mut i64, sign: i64) -> Bool {
    if source.is_null() || target.is_null() {
        return FALSE;
    }
    let bias = now_bias(&current().zone.rule()).0 * UNITS_PER_MINUTE;
    // SAFETY: the pointers belong to the caller; a `FILETIME` may not be aligned.
    unsafe {
        let time = source.read_unaligned();
        target.write_unaligned(time.wrapping_add(sign * bias));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToLocalFileTime(
    source: *const i64,
    target: *mut i64,
) -> Bool {
    shift(source, target, -1)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalFileTimeToFileTime(
    source: *const i64,
    target: *mut i64,
) -> Bool {
    shift(source, target, 1)
}
