//! The performance counters of `pdh.dll`: only those of the processor, the memory, the system queue
//! and the disk, the only one that accepts wildcards. A program opens a query, adds counters to it
//! and collects them every so often; the percentages are those of the time between the last two
//! collections.

use crate::processes::{all, ask_system, processor_times, total_times};
use crate::text::wide;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    DiskInformation, ProcessorPerformanceInformation, SystemPerformanceInformation, system,
};

const SUCCESS: u32 = 0;
const NO_INSTANCE: u32 = 0x8000_07D1;
const MORE_DATA: u32 = 0x8000_07D2;
const NO_DATA: u32 = 0x8000_07D5;
const NO_OBJECT: u32 = 0xC000_0BB8;
const NO_COUNTER: u32 = 0xC000_0BB9;
const INVALID_ARGUMENT: u32 = 0xC000_0BBD;
const INVALID_PATH: u32 = 0xC000_0BC0;
const INVALID_DATA: u32 = 0xC000_0BC6;

/// Of which processor, or of all of them.
type Which = Option<usize>;

/// What is counted of a disk, always between the last two times.
#[derive(Clone, Copy)]
enum Disk {
    /// Fraction of the time that it was working on them, or the opposite.
    Busy,
    Idle,
    /// Bytes or requests per second.
    Rate(fn(&DiskInformation) -> u64),
    /// Seconds taken by each request of those counted.
    Delay(fn(&DiskInformation) -> i64, fn(&DiskInformation) -> u64),
    /// Simultaneous requests, on average.
    Queue,
}

#[derive(Clone, Copy)]
enum Kind {
    Disk(Disk),
    Idle(Which),
    Busy(Which),
    User(Which),
    Privileged(Which),
    /// Threads that could run and are waiting for their turn.
    Queue,
    AvailableBytes,
    /// There is no paging file: always zero.
    Paging,
}

/// The query owns its counters, which hold its address.
pub struct Query {
    counters: Vec<*mut Counter>,
    /// The last two times, the second being the most recent.
    times: [Vec<ProcessorPerformanceInformation>; 2],
    disk: [Option<DiskInformation>; 2],
}

pub struct Counter {
    query: *mut Query,
    kind: Kind,
}

/// The instances of a disk. The first is the only one, and the second the sum of all.
const DISKS: [&str; 2] = ["0 C:", "_Total"];

fn parse_disk(instance: &str, counter: &str) -> Result<Disk, u32> {
    let known = |name: &&str| instance == "*" || name.eq_ignore_ascii_case(instance);
    if !DISKS.iter().any(known) && instance != "c:" {
        return Err(NO_INSTANCE);
    }
    let bytes = |disk: &DiskInformation| disk.read_bytes + disk.write_bytes;
    let requests = |disk: &DiskInformation| disk.reads + disk.writes;
    let time = |disk: &DiskInformation| disk.read_time + disk.write_time;
    Ok(match counter {
        "% disk time" => Disk::Busy,
        "% idle time" => Disk::Idle,
        "disk bytes/sec" => Disk::Rate(bytes),
        "disk read bytes/sec" => Disk::Rate(|disk| disk.read_bytes),
        "disk write bytes/sec" => Disk::Rate(|disk| disk.write_bytes),
        "disk transfers/sec" => Disk::Rate(requests),
        "disk reads/sec" => Disk::Rate(|disk| disk.reads),
        "disk writes/sec" => Disk::Rate(|disk| disk.writes),
        "avg. disk sec/transfer" => Disk::Delay(time, requests),
        "avg. disk sec/read" => Disk::Delay(|disk| disk.read_time, |disk| disk.reads),
        "avg. disk sec/write" => Disk::Delay(|disk| disk.write_time, |disk| disk.writes),
        "avg. disk queue length" | "current disk queue length" => Disk::Queue,
        _ => return Err(NO_COUNTER),
    })
}

/// Interpreta `\Objeto(caso)\Contador`.
fn parse(path: &str) -> Result<Kind, u32> {
    let path = path.to_ascii_lowercase();
    let path = path.strip_prefix('\\').ok_or(INVALID_PATH)?;
    let (object, counter) = path.split_once('\\').ok_or(INVALID_PATH)?;
    let (object, instance) = match object.split_once('(') {
        Some((object, rest)) => (object, rest.strip_suffix(')').ok_or(INVALID_PATH)?),
        None => (object, ""),
    };
    match object {
        "processor" | "processor information" => {
            // There is only one processor group, zero.
            let which = match instance.strip_prefix("0,").unwrap_or(instance) {
                "_total" => None,
                number => {
                    let number: usize = number.parse().map_err(|_| NO_INSTANCE)?;
                    let count = processor_times().map_or(0, |times| times.len());
                    if number >= count {
                        return Err(NO_INSTANCE);
                    }
                    Some(number)
                }
            };
            match counter {
                "% idle time" => Ok(Kind::Idle(which)),
                "% processor time" => Ok(Kind::Busy(which)),
                "% user time" => Ok(Kind::User(which)),
                "% privileged time" => Ok(Kind::Privileged(which)),
                _ => Err(NO_COUNTER),
            }
        }
        "physicaldisk" | "logicaldisk" => parse_disk(instance, counter).map(Kind::Disk),
        "system" if counter == "processor queue length" => Ok(Kind::Queue),
        "memory" if counter == "available bytes" => Ok(Kind::AvailableBytes),
        "paging file" if counter == "% usage" => Ok(Kind::Paging),
        "system" | "memory" | "paging file" => Err(NO_COUNTER),
        _ => Err(NO_OBJECT),
    }
}

fn disk_value(kind: Disk, before: &DiskInformation, now: &DiskInformation) -> Option<f64> {
    const UNITS_PER_SECOND: f64 = 1e7;
    let elapsed = (now.elapsed - before.elapsed) as f64;
    if elapsed <= 0.0 {
        return None;
    }
    let idle = ((now.idle_time - before.idle_time) as f64 / elapsed).clamp(0.0, 1.0);
    Some(match kind {
        Disk::Idle => idle * 100.0,
        Disk::Busy => (1.0 - idle) * 100.0,
        Disk::Queue => 1.0 - idle,
        Disk::Rate(get) => (get(now) - get(before)) as f64 * UNITS_PER_SECOND / elapsed,
        Disk::Delay(time, count) => match count(now) - count(before) {
            0 => 0.0,
            count => (time(now) - time(before)) as f64 / UNITS_PER_SECOND / count as f64,
        },
    })
}

impl Counter {
    fn value(&self) -> Option<f64> {
        const READY: u32 = 1;
        // SAFETY: the query outlives its counters.
        let times = unsafe { &(*self.query).times };
        let share = |which: Which, get: fn(&ProcessorPerformanceInformation) -> i64| {
            let pick = |times: &[ProcessorPerformanceInformation]| match which {
                _ if times.is_empty() => None,
                Some(index) => times.get(index).copied(),
                None => Some(total_times(times)),
            };
            let (before, now) = (pick(&times[0])?, pick(&times[1])?);
            let whole = |t: &ProcessorPerformanceInformation| t.kernel_time + t.user_time;
            let elapsed = whole(&now) - whole(&before);
            let part = get(&now) - get(&before);
            (elapsed > 0).then_some(part as f64 * 100.0 / elapsed as f64)
        };
        match self.kind {
            Kind::Disk(kind) => {
                // SAFETY: same as above.
                let [before, now] = unsafe { (*self.query).disk };
                disk_value(kind, &before?, &now?)
            }
            Kind::Idle(which) => share(which, |t| t.idle_time),
            Kind::Busy(which) => share(which, |t| t.idle_time).map(|idle| 100.0 - idle),
            Kind::User(which) => share(which, |t| t.user_time),
            Kind::Privileged(which) => share(which, |t| t.kernel_time - t.idle_time),
            Kind::Queue => {
                let processes = all().ok()?;
                let threads = processes.iter().filter(|p| p.information.id != 0);
                let threads = threads.flat_map(|p| &p.threads);
                Some(threads.filter(|t| t.state == READY).count() as f64)
            }
            Kind::AvailableBytes => {
                let memory = ask_system::<SystemPerformanceInformation>(system::PERFORMANCE);
                Some(memory.ok()?.available_pages as f64 * 4096.0)
            }
            Kind::Paging => Some(0.0),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhOpenQueryW(_file: u64, _user: u64, query: *mut *mut Query) -> u32 {
    if query.is_null() {
        return INVALID_ARGUMENT;
    }
    let new = Box::new(Query {
        counters: Vec::new(),
        times: [const { Vec::new() }; 2],
        disk: [None; 2],
    });
    unsafe { *query = Box::into_raw(new) };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhCloseQuery(query: *mut Query) -> u32 {
    unsafe {
        let query = Box::from_raw(query);
        for &counter in &query.counters {
            drop(Box::from_raw(counter));
        }
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhAddEnglishCounterW(
    query: *mut Query,
    path: *const u16,
    _user: u64,
    target: *mut *mut Counter,
) -> u32 {
    let kind = match parse(&String::from_utf16_lossy(unsafe { wide(path) })) {
        Ok(kind) => kind,
        Err(error) => return error,
    };
    let counter = Box::into_raw(Box::new(Counter { query, kind }));
    unsafe {
        (*query).counters.push(counter);
        *target = counter;
    }
    SUCCESS
}

/// Translated names are not known: only the English ones are valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhAddCounterW(
    query: *mut Query,
    path: *const u16,
    user: u64,
    target: *mut *mut Counter,
) -> u32 {
    unsafe { PdhAddEnglishCounterW(query, path, user, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhRemoveCounter(counter: *mut Counter) -> u32 {
    unsafe {
        let counters = &mut (*(*counter).query).counters;
        counters.retain(|&other| other != counter);
        drop(Box::from_raw(counter));
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhCollectQueryData(query: *mut Query) -> u32 {
    let query = unsafe { &mut *query };
    if query.counters.is_empty() {
        return NO_DATA;
    }
    query.times.swap(0, 1);
    query.times[1] = processor_times().unwrap_or_default();
    query.disk = [query.disk[1], ask_system(system::DISK).ok()];
    SUCCESS
}

/// Collecting the data every so often from another thread, and notifying, is not possible.
#[unsafe(no_mangle)]
pub extern "system" fn PdhCollectQueryDataEx(_query: u64, _seconds: u32, _event: u64) -> u32 {
    const NOT_IMPLEMENTED: u32 = 0xC000_0BD3;
    NOT_IMPLEMENTED
}

/// `PDH_FMT_COUNTERVALUE`.
#[repr(C)]
pub struct Value {
    status: u32,
    bits: u64,
}

impl Counter {
    /// The current value in one of the three formats. If there is none yet, it says so inside.
    fn formatted(&self, format: u32) -> Result<Value, u32> {
        const LONG: u32 = 0x100;
        const DOUBLE: u32 = 0x200;
        const LARGE: u32 = 0x400;
        let value = self.value();
        let number = value.unwrap_or(0.0);
        let bits = match format & (LONG | DOUBLE | LARGE) {
            LONG => number as i32 as u32 as u64,
            DOUBLE => number.to_bits(),
            LARGE => number as i64 as u64,
            _ => return Err(INVALID_ARGUMENT),
        };
        let status = if value.is_some() {
            SUCCESS
        } else {
            INVALID_DATA
        };
        Ok(Value { status, bits })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhGetFormattedCounterValue(
    counter: *const Counter,
    format: u32,
    kind: *mut u32,
    target: *mut Value,
) -> u32 {
    const RAW_COUNT: u32 = 0x0001_0000;
    let value = match unsafe { (*counter).formatted(format) } {
        Ok(value) => value,
        Err(error) => return error,
    };
    let status = value.status;
    unsafe {
        if !kind.is_null() {
            *kind = RAW_COUNT;
        }
        *target = value;
    }
    status
}

/// `PDH_FMT_COUNTERVALUE_ITEM`.
#[repr(C)]
pub struct Item {
    name: *mut u16,
    value: Value,
}

/// All the instances of a counter with wildcards, which only the disk has. The names go after the
/// values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhGetFormattedCounterArrayW(
    counter: *const Counter,
    format: u32,
    size: *mut u32,
    count: *mut u32,
    items: *mut Item,
) -> u32 {
    if !matches!(unsafe { &(*counter).kind }, Kind::Disk(_)) {
        unsafe { (*size, *count) = (0, 0) };
        return NO_DATA;
    }
    let names: usize = DISKS.iter().map(|name| name.len() + 1).sum();
    let needed = (DISKS.len() * size_of::<Item>() + names * 2) as u32;
    unsafe {
        let room = size.replace(needed);
        *count = DISKS.len() as u32;
        if items.is_null() || room < needed {
            return MORE_DATA;
        }
        let mut name_at = items.add(DISKS.len()).cast::<u16>();
        for (index, name) in DISKS.iter().enumerate() {
            let value = match (*counter).formatted(format) {
                Ok(value) => value,
                Err(error) => return error,
            };
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            name_at.copy_from_nonoverlapping(name.as_ptr(), name.len());
            items.add(index).write(Item {
                name: name_at,
                value,
            });
            name_at = name_at.add(name.len());
        }
    }
    SUCCESS
}

/// The same, with the names in single-byte letters: they take half the space, and are changed in
/// place.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhGetFormattedCounterArrayA(
    counter: *const Counter,
    format: u32,
    size: *mut u32,
    count: *mut u32,
    items: *mut Item,
) -> u32 {
    // SAFETY: guaranteed by the caller. The names are made of ordinary letters.
    unsafe {
        let status = PdhGetFormattedCounterArrayW(counter, format, size, count, items);
        if status != SUCCESS {
            return status;
        }
        for index in 0..*count as usize {
            let name = (*items.add(index)).name;
            for at in 0.. {
                let unit = name.add(at).read();
                name.cast::<u8>().add(at).write(unit as u8);
                if unit == 0 {
                    break;
                }
            }
        }
        SUCCESS
    }
}

/// The counters of an object and its instances. In single-byte letters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhEnumObjectItemsA(
    _source: *const u8,
    _machine: *const u8,
    object: *const u8,
    counters: *mut u8,
    counters_size: *mut u32,
    instances: *mut u8,
    instances_size: *mut u32,
    _detail: u32,
    _flags: u32,
) -> u32 {
    const DISK: &[&str] = &["% Disk Time", "% Idle Time"];
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = crate::text::to_wide(object);
        let name = String::from_utf16_lossy(name.strip_suffix(&[0]).unwrap_or(&name));
        let (names, cases): (&[&str], Vec<String>) = match &*name.to_ascii_lowercase() {
            "processor" | "processor information" => {
                let count = processor_times().map_or(0, |times| times.len());
                let own = (0..count).map(|at| alloc::format!("{at}"));
                let all = own.chain(["_Total".into()]).collect();
                (
                    &[
                        "% Processor Time",
                        "% Idle Time",
                        "% User Time",
                        "% Privileged Time",
                    ],
                    all,
                )
            }
            "system" => (&["Processor Queue Length"], Vec::new()),
            "memory" => (&["Available Bytes"], Vec::new()),
            "paging file" => (&["% Usage"], ["_Total".into()].into()),
            "physicaldisk" | "logicaldisk" => {
                (DISK, DISKS.iter().map(|&name| name.into()).collect())
            }
            _ => return NO_OBJECT,
        };
        let names: Vec<String> = names.iter().map(|&name| name.into()).collect();
        let first = give_list(&names, counters, counters_size);
        let second = give_list(&cases, instances, instances_size);
        first.max(second)
    }
}

/// Several consecutive texts, and an empty one at the end.
unsafe fn give_list(texts: &[String], target: *mut u8, size: *mut u32) -> u32 {
    let mut list = Vec::new();
    for text in texts {
        list.extend(text.bytes().chain([0]));
    }
    list.push(0);
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = size.replace(list.len() as u32);
        if target.is_null() || (room as usize) < list.len() {
            return MORE_DATA;
        }
        target.copy_from_nonoverlapping(list.as_ptr(), list.len());
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhEnumObjectsW(
    _source: u64,
    _machine: u64,
    list: *mut u16,
    size: *mut u32,
    _detail: u32,
    _refresh: i32,
) -> u32 {
    let names: Vec<u16> = "Processor\0Processor Information\0System\0Memory\0Paging File\0\
        PhysicalDisk\0LogicalDisk\0\0"
        .encode_utf16()
        .collect();
    unsafe {
        let room = size.replace(names.len() as u32);
        if list.is_null() || (room as usize) < names.len() {
            return MORE_DATA;
        }
        list.copy_from_nonoverlapping(names.as_ptr(), names.len());
    }
    SUCCESS
}
