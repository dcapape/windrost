//! Los contadores de rendimiento de `pdh.dll`: solo los del procesador, la memoria y la
//! cola del sistema, sin comodines. Un programa abre una consulta, le añade contadores
//! y los recoge cada cierto tiempo; los porcentajes son los del tiempo entre las dos
//! últimas veces.

use crate::processes::{all, ask_system, processor_times, total_times};
use crate::text::wide;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{ProcessorPerformanceInformation, SystemPerformanceInformation, system};

const SUCCESS: u32 = 0;
const NO_INSTANCE: u32 = 0x8000_07D1;
const MORE_DATA: u32 = 0x8000_07D2;
const NO_DATA: u32 = 0x8000_07D5;
const NO_OBJECT: u32 = 0xC000_0BB8;
const NO_COUNTER: u32 = 0xC000_0BB9;
const INVALID_ARGUMENT: u32 = 0xC000_0BBD;
const INVALID_PATH: u32 = 0xC000_0BC0;
const INVALID_DATA: u32 = 0xC000_0BC6;

/// De qué procesador, o de todos.
type Which = Option<usize>;

#[derive(Clone, Copy)]
enum Kind {
    Idle(Which),
    Busy(Which),
    User(Which),
    Privileged(Which),
    /// Hilos que podrían correr y esperan su turno.
    Queue,
    AvailableBytes,
    /// No hay archivo de paginación: siempre cero.
    Paging,
}

/// La consulta es dueña de sus contadores, que llevan su dirección.
pub struct Query {
    counters: Vec<*mut Counter>,
    /// Las dos últimas veces, la más reciente la segunda.
    times: [Vec<ProcessorPerformanceInformation>; 2],
}

pub struct Counter {
    query: *mut Query,
    kind: Kind,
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
            // Solo hay un grupo de procesadores, el cero.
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
        "system" if counter == "processor queue length" => Ok(Kind::Queue),
        "memory" if counter == "available bytes" => Ok(Kind::AvailableBytes),
        "paging file" if counter == "% usage" => Ok(Kind::Paging),
        "system" | "memory" | "paging file" => Err(NO_COUNTER),
        _ => Err(NO_OBJECT),
    }
}

impl Counter {
    fn value(&self) -> Option<f64> {
        const READY: u32 = 1;
        // SAFETY: la consulta vive más que sus contadores.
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

/// Los nombres traducidos no se conocen: solo valen en inglés.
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
    SUCCESS
}

/// `PDH_FMT_COUNTERVALUE`.
#[repr(C)]
pub struct Value {
    status: u32,
    bits: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhGetFormattedCounterValue(
    counter: *const Counter,
    format: u32,
    kind: *mut u32,
    target: *mut Value,
) -> u32 {
    const LONG: u32 = 0x100;
    const DOUBLE: u32 = 0x200;
    const LARGE: u32 = 0x400;
    const RAW_COUNT: u32 = 0x0001_0000;
    let value = unsafe { (*counter).value() };
    let bits = |value: f64| match format & (LONG | DOUBLE | LARGE) {
        LONG => Some(value as i32 as u32 as u64),
        DOUBLE => Some(value.to_bits()),
        LARGE => Some(value as i64 as u64),
        _ => None,
    };
    let (status, bits) = match value {
        None => (INVALID_DATA, 0),
        Some(value) => match bits(value) {
            Some(bits) => (SUCCESS, bits),
            None => return INVALID_ARGUMENT,
        },
    };
    unsafe {
        if !kind.is_null() {
            *kind = RAW_COUNT;
        }
        *target = Value { status, bits };
    }
    status
}

/// Es para los contadores con comodines, que no hay.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhGetFormattedCounterArrayW(
    _counter: *const Counter,
    _format: u32,
    size: *mut u32,
    count: *mut u32,
    _items: u64,
) -> u32 {
    unsafe { (*size, *count) = (0, 0) };
    NO_DATA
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
    let names: Vec<u16> = "Processor\0Processor Information\0System\0Memory\0Paging File\0\0"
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
