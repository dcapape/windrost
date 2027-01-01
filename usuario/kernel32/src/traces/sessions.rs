//! The sessions that collect events: they are started, asked about and stopped, and told which
//! programs they listen to.

use super::*;
use crate::services::to_ansi;
use crate::text::{to_wide, wide};
use comun::etl::Zone;
use comun::trace::{Enable, Settings, TEXT, control, mode, question};

const BAD_PATHNAME: u32 = 161;

/// `EVENT_TRACE_PROPERTIES`
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Properties {
    node: Node,
    /// In KB.
    block_size: u32,
    least: u32,
    most: u32,
    max_file: u32,
    mode: u32,
    flush_timer: u32,
    enable_flags: u32,
    age_limit: i32,
    blocks: u32,
    free_blocks: u32,
    lost_events: u32,
    written_blocks: u32,
    lost_blocks: u32,
    lost_real_time: u32,
    thread: u64,
    /// Where the texts are, from the beginning. Zero if there are none.
    file_at: u32,
    name_at: u32,
}

const SIZE: usize = size_of::<Properties>();

/// A text of the program. In the functions that end in `A`, each letter takes a byte.
pub unsafe fn text_at(address: u64, is_wide: bool) -> Vec<u16> {
    if address == 0 {
        return Vec::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        match is_wide {
            true => wide(address as *const u16).to_vec(),
            false => {
                let mut text = to_wide(address as *const u8);
                text.pop();
                text
            }
        }
    }
}

/// The path of a file as the kernel wants it.
fn native(path: &[u16]) -> Result<Vec<u16>, u32> {
    match path {
        [] => Ok(Vec::new()),
        path => crate::link::to_nt(path).map_err(error_of),
    }
}

/// And back.
fn shown(path: &[u16]) -> &[u16] {
    let start: [u16; 4] = [b'\\', b'?', b'?', b'\\'].map(u16::from);
    path.strip_prefix(&start).unwrap_or(path)
}

struct Asked {
    settings: Settings,
    name: Vec<u16>,
    file: Vec<u16>,
}

impl Asked {
    fn new(settings: Settings, name: &[u16], file: &[u16]) -> Result<Self, u32> {
        if name.len() > TEXT || file.len() > TEXT {
            return Err(BAD_PATHNAME);
        }
        let mut one = Self {
            settings,
            name: name.to_vec(),
            file: file.to_vec(),
        };
        one.settings.name_length = name.len() as u32;
        one.settings.file_length = file.len() as u32;
        // The answer comes in the same place.
        one.name.resize(TEXT, 0);
        one.file.resize(TEXT, 0);
        one.settings.name = one.name.as_mut_ptr() as u64;
        one.settings.file = one.file.as_mut_ptr() as u64;
        Ok(one)
    }

    fn name(&self) -> &[u16] {
        &self.name[..self.settings.name_length as usize]
    }

    fn file(&self) -> &[u16] {
        shown(&self.file[..self.settings.file_length as usize])
    }

    fn control(&mut self, what: u32) -> u32 {
        let place = room_of(&mut self.settings);
        // SAFETY: there is room for the texts.
        error_of(unsafe { NtTrace(operation::CONTROL, what.into(), place, 0, 0, 0) })
    }
}

fn settings_of(new: &Properties) -> Settings {
    Settings {
        mode: new.mode,
        guid: new.node.guid,
        block_size: new.block_size.saturating_mul(1 << 10),
        least: new.least,
        most: new.most,
        max_file: new.max_file,
        flush_timer: new.flush_timer,
        clock: new.node.clock,
        enable_flags: new.enable_flags,
        ..Settings::default()
    }
}

/// Fills in what the program has given. The texts only if it says where.
unsafe fn give(target: *mut Properties, answer: &Asked, is_wide: bool) -> u32 {
    let facts = &answer.settings;
    // SAFETY: the caller guarantees it, with the size that it says it has.
    unsafe {
        let own = &mut *target;
        own.node.guid = facts.guid;
        own.node.session = facts.id.into();
        own.node.time = facts.started;
        own.node.clock = facts.clock;
        own.block_size = facts.block_size >> 10;
        own.least = facts.least;
        own.most = facts.most;
        own.max_file = facts.max_file;
        own.mode = facts.mode;
        own.flush_timer = facts.flush_timer;
        own.enable_flags = facts.enable_flags;
        own.blocks = facts.blocks;
        own.free_blocks = facts.free_blocks;
        own.lost_events = facts.lost_events;
        own.written_blocks = facts.written_blocks;
        own.lost_blocks = facts.lost_blocks;
        own.lost_real_time = facts.lost_real_time;
        let (size, file_at, name_at) = (own.node.size, own.file_at, own.name_at);
        let mut result = 0;
        for (at, other, text) in [
            (name_at, file_at, answer.name()),
            (file_at, name_at, answer.file()),
        ] {
            if at < SIZE as u32 || at >= size {
                continue;
            }
            // Up to the other text, or up to the end.
            let end = match other > at {
                true => other.min(size),
                false => size,
            };
            let bytes: Vec<u8> = match is_wide {
                true => {
                    let units = text.iter().chain(&[0]);
                    units.flat_map(|unit| unit.to_le_bytes()).collect()
                }
                false => to_ansi(text).into_iter().chain([0]).collect(),
            };
            if bytes.len() > (end - at) as usize {
                result = error::MORE_DATA;
                continue;
            }
            let to = target.cast::<u8>().add(at as usize);
            to.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        }
        result
    }
}

unsafe fn start(handle: *mut u64, name: u64, target: *mut Properties, is_wide: bool) -> u32 {
    /// The one that Windows keeps going on its own.
    const CIRCULAR: &str = "Circular Kernel Context Logger";
    if handle.is_null() || name == 0 {
        return error::INVALID_PARAMETER;
    }
    let Some(new) = (unsafe { target.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    let size = new.node.size;
    if (size as usize) < SIZE {
        return error::BAD_LENGTH;
    }
    let is_inside = |at: u32| at == 0 || (SIZE as u32..size).contains(&at);
    if !is_inside(new.name_at) || !is_inside(new.file_at) {
        return error::INVALID_PARAMETER;
    }
    let name = unsafe { text_at(name, is_wide) };
    if CIRCULAR.encode_utf16().eq(name.iter().copied()) {
        return error::ALREADY_EXISTS;
    }
    let file = match new.file_at {
        0 => Vec::new(),
        at => unsafe { text_at(target as u64 + u64::from(at), is_wide) },
    };
    if file.is_empty() && new.mode & (mode::REAL_TIME | mode::BUFFERING) == 0 {
        return BAD_PATHNAME;
    }
    let mut zone: Zone = [0; _];
    // SAFETY: there is room for it.
    unsafe { crate::zone::GetTimeZoneInformation((&raw mut zone).cast()) };
    let settings = Settings {
        zone: address(&zone),
        ..settings_of(new)
    };
    let asked = native(&file).and_then(|file| Asked::new(settings, &name, &file));
    let mut asked = match asked {
        Ok(asked) => asked,
        Err(error) => return error,
    };
    let place = room_of(&mut asked.settings);
    // SAFETY: there is room for the answer.
    match error_of(unsafe { NtTrace(operation::START, place, 0, 0, 0, 0) }) {
        0 => {}
        error => return error,
    }
    unsafe {
        handle.write_unaligned(asked.settings.id.into());
        give(target, &asked, is_wide)
    }
}

unsafe fn ask(handle: u64, name: u64, target: *mut Properties, what: u32, is_wide: bool) -> u32 {
    let Some(new) = (unsafe { target.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    if (new.node.size as usize) < SIZE {
        return error::BAD_LENGTH;
    }
    if handle == 0 && name == 0 {
        return error::INVALID_PARAMETER;
    }
    let mut settings = settings_of(new);
    if name == 0 {
        settings.id = match session_of(handle) {
            Some(id) => id as u32,
            None => return error::INVALID_HANDLE,
        };
    }
    let name = unsafe { text_at(name, is_wide) };
    // The file only matters when it can change, or when what is kept goes to it.
    let takes_file = [control::UPDATE, control::FLUSH].contains(&what);
    let file = match new.file_at {
        at if takes_file && (SIZE as u32..new.node.size).contains(&at) => unsafe {
            text_at(target as u64 + u64::from(at), is_wide)
        },
        _ => Vec::new(),
    };
    let asked = native(&file).and_then(|file| Asked::new(settings, &name, &file));
    let mut asked = match asked {
        Ok(asked) => asked,
        Err(error) => return error,
    };
    match asked.control(what) {
        0 => unsafe { give(target, &asked, is_wide) },
        error => error,
    }
}

fn all_sessions() -> Result<Vec<u32>, u32> {
    let (mut all, mut count) = ([0_u32; 64], 0_u32);
    let (to, room, count_at) = (room_of(&mut all), all.len() as u64, room_of(&mut count));
    // SAFETY: there is room for as many as it is told.
    match error_of(unsafe { NtTrace(operation::LIST, to, room, count_at, 0, 0) }) {
        0 => Ok(all[..(count as usize).min(all.len())].to_vec()),
        error => Err(error),
    }
}

unsafe fn ask_all(
    targets: *const *mut Properties,
    room: u32,
    count: *mut u32,
    is_wide: bool,
) -> u32 {
    if targets.is_null() || count.is_null() || room == 0 {
        return error::INVALID_PARAMETER;
    }
    let all = match all_sessions() {
        Ok(all) => all,
        Err(error) => return error,
    };
    // SAFETY: the caller guarantees that there are that many.
    unsafe {
        count.write(all.len() as u32);
        for (index, &id) in all.iter().take(room as usize).enumerate() {
            let target = *targets.add(index);
            match ask(id.into(), 0, target, control::QUERY, is_wide) {
                0 | error::MORE_DATA => {}
                error => return error,
            }
        }
    }
    match all.len() > room as usize {
        true => error::MORE_DATA,
        false => 0,
    }
}

macro_rules! both {
    ($($start:ident $control:ident $list:ident $is_wide:literal
        { $($name:ident = $what:ident)* })*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $start(
            handle: *mut u64,
            name: u64,
            properties: *mut Properties,
        ) -> u32 {
            unsafe { start(handle, name, properties, $is_wide) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $control(
            handle: u64,
            name: u64,
            properties: *mut Properties,
            what: u32,
        ) -> u32 {
            unsafe { ask(handle, name, properties, what, $is_wide) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $list(
            properties: *const *mut Properties,
            room: u32,
            count: *mut u32,
        ) -> u32 {
            unsafe { ask_all(properties, room, count, $is_wide) }
        }

        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: u64,
            name: u64,
            properties: *mut Properties,
        ) -> u32 {
            unsafe { ask(handle, name, properties, control::$what, $is_wide) }
        })*
    )* };
}

both! {
    StartTraceW ControlTraceW QueryAllTracesW true {
        QueryTraceW = QUERY StopTraceW = STOP UpdateTraceW = UPDATE FlushTraceW = FLUSH
    }
    StartTraceA ControlTraceA QueryAllTracesA false {
        QueryTraceA = QUERY StopTraceA = STOP UpdateTraceA = UPDATE FlushTraceA = FLUSH
    }
}

// --- What each session listens to ---

/// `ENABLE_TRACE_PARAMETERS`
#[repr(C)]
pub struct Parameters {
    version: u32,
    properties: u32,
    flags: u32,
    source: Guid,
    filters: *const Filter,
    /// Only since the second version.
    filter_count: u32,
}

/// `EVENT_FILTER_DESCRIPTOR`
#[repr(C)]
pub struct Filter {
    at: u64,
    size: u32,
    kind: u32,
}

/// Adds what a filter says. Those that the provider understands go to it as they are.
unsafe fn add_filter(new: &mut Enable, filter: &Filter, events: &mut Vec<u16>) -> Result<(), u32> {
    const FROM_THE_SYSTEM: u32 = 0x8000_0000;
    const PROCESSES: u32 = 0x8000_0004;
    const EVENTS: u32 = 0x8000_0200;
    match filter.kind {
        PROCESSES => {
            new.processes = filter.at;
            new.process_count = filter.size / 4;
        }
        EVENTS => {
            // Whether they are those that enter or those that do not, how many, and which ones.
            if filter.size < 4 {
                return Err(error::INVALID_PARAMETER);
            }
            // SAFETY: the caller guarantees it, with the size.
            unsafe {
                let start = filter.at as *const u8;
                let count = start.add(2).cast::<u16>().read_unaligned();
                if filter.size < 4 + 2 * u32::from(count) {
                    return Err(error::INVALID_PARAMETER);
                }
                new.events_in = start.read().into();
                let first = start.add(4).cast::<u16>();
                events.extend((0..count.into()).map(|at| first.add(at).read_unaligned()));
            }
        }
        kind if kind <= FROM_THE_SYSTEM => {
            new.filter = filter.at;
            new.filter_size = filter.size;
            new.filter_type = kind;
        }
        _ => return Err(error::NOT_SUPPORTED),
    }
    Ok(())
}

unsafe fn enable(
    session: u64,
    mut new: Enable,
    wait_ms: u32,
    filters: *const Filter,
    count: u32,
) -> u32 {
    /// `MAX_EVENT_FILTERS_COUNT`
    const MOST: u32 = 13;
    let Some(session) = session_of(session) else {
        return error::INVALID_PARAMETER;
    };
    if count > MOST {
        return error::INVALID_PARAMETER;
    }
    let mut events = Vec::new();
    for index in 0..count as usize {
        // SAFETY: the caller guarantees that there are that many.
        let added = unsafe { add_filter(&mut new, &*filters.add(index), &mut events) };
        if let Err(error) = added {
            return error;
        }
    }
    (new.events, new.event_count) = (events.as_ptr() as u64, events.len() as u32);
    // SAFETY: what it points to is valid during the call.
    let status = unsafe { NtTrace(operation::ENABLE, session, address(&new), 0, 0, 0) };
    if status != Status::SUCCESS || wait_ms == 0 {
        return error_of(status);
    }
    let guid = address(&new.provider);
    match unsafe { NtTrace(operation::WAIT_TOLD, guid, wait_ms.into(), 0, 0, 0) } {
        Status::TIMEOUT => error::TIMEOUT,
        other => error_of(other),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnableTraceEx2(
    session: u64,
    provider: *const Guid,
    code: u32,
    level: u8,
    any: u64,
    all: u64,
    timeout: u32,
    parameters: *const Parameters,
) -> u32 {
    let Some(provider) = (unsafe { provider.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    let mut new = Enable {
        provider: *provider,
        code,
        level: level.into(),
        any,
        all,
        ..Enable::default()
    };
    let (mut filters, mut count) = (core::ptr::null(), 0);
    if let Some(parameters) = unsafe { parameters.as_ref() } {
        new.properties = parameters.properties;
        filters = parameters.filters;
        count = match (filters.is_null(), parameters.version) {
            (true, _) => 0,
            (false, 1) => 1,
            (false, 2) => parameters.filter_count,
            _ => return error::INVALID_PARAMETER,
        };
    }
    unsafe { enable(session, new, timeout, filters, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnableTraceEx(
    provider: *const Guid,
    _source: *const Guid,
    session: u64,
    is_on: u32,
    level: u8,
    any: u64,
    all: u64,
    properties: u32,
    filter: *const Filter,
) -> u32 {
    let Some(provider) = (unsafe { provider.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    let new = Enable {
        provider: *provider,
        code: is_on,
        level: level.into(),
        any,
        all,
        properties,
        ..Enable::default()
    };
    unsafe { enable(session, new, 0, filter, (!filter.is_null()).into()) }
}

/// The old form, for the old providers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnableTrace(
    is_on: u32,
    flags: u32,
    level: u32,
    provider: *const Guid,
    session: u64,
) -> u32 {
    let Some(provider) = (unsafe { provider.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    let new = Enable {
        provider: *provider,
        code: (is_on != 0).into(),
        level,
        any: flags.into(),
        is_classic: 1,
        ..Enable::default()
    };
    unsafe { enable(session, new, 0, core::ptr::null(), 0) }
}

// --- Which providers there are ---

fn ask_providers(what: u32, guid: *const Guid) -> Result<Vec<u8>, u32> {
    let mut data: Vec<u8> = Vec::new();
    loop {
        let mut needed = 0_u32;
        let (to, room) = (data.as_mut_ptr() as u64, data.len() as u64);
        // SAFETY: there is as much room as it is told.
        let status = unsafe {
            let needed = room_of(&mut needed);
            NtTrace(
                operation::PROVIDERS,
                what.into(),
                guid as u64,
                to,
                room,
                needed,
            )
        };
        match status {
            Status::INFO_LENGTH_MISMATCH => data.resize(needed as usize, 0),
            Status::SUCCESS => {
                data.truncate(needed as usize);
                return Ok(data);
            }
            other => return Err(error_of(other)),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateTraceGuidsEx(
    class: u32,
    given: *const Guid,
    given_size: u32,
    target: *mut u8,
    room: u32,
    needed: *mut u32,
) -> u32 {
    const LIST: u32 = 0;
    const INFO: u32 = 1;
    let answer = match class {
        LIST => ask_providers(question::LIST, core::ptr::null()),
        INFO if given.is_null() || (given_size as usize) < size_of::<Guid>() => {
            return error::INVALID_PARAMETER;
        }
        INFO => ask_providers(question::INFO, given),
        _ => return error::NOT_SUPPORTED,
    };
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => return error,
    };
    // SAFETY: the caller guarantees it, with the size.
    unsafe {
        if !needed.is_null() {
            needed.write(answer.len() as u32);
        }
        if (room as usize) < answer.len() {
            return error::INSUFFICIENT_BUFFER;
        }
        target.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
    }
    0
}

/// `TRACE_GUID_PROPERTIES`
#[repr(C)]
pub struct OldFacts {
    guid: Guid,
    kind: u32,
    session: u32,
    level: u32,
    flags: u32,
    is_on: u8,
}

/// The old form: those that are registered, each one with a session at most.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateTraceGuids(
    targets: *const *mut OldFacts,
    room: u32,
    count: *mut u32,
) -> u32 {
    if targets.is_null() || count.is_null() || room == 0 {
        return error::INVALID_PARAMETER;
    }
    let all = match ask_providers(question::LIST, core::ptr::null()) {
        Ok(all) => all,
        Err(error) => return error,
    };
    let (guids, _) = all.as_chunks::<16>();
    // SAFETY: the caller guarantees that there are that many.
    unsafe {
        count.write(guids.len() as u32);
        for (index, guid) in guids.iter().take(room as usize).enumerate() {
            let info = ask_providers(question::INFO, guid).unwrap_or_default();
            let number = |at: usize| {
                let bytes = info.get(at..at + 4);
                bytes.map_or(0, |bytes| {
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                })
            };
            // The first program, and the first session that listens to it.
            let is_on = number(8 + 4) != 0;
            let first = 8 + 16;
            let target = &mut **targets.add(index);
            target.guid = *guid;
            target.kind = 0;
            target.is_on = is_on.into();
            (target.level, target.session, target.flags) = match is_on {
                true => (
                    number(first + 4) & 0xFF,
                    number(first + 4) >> 16,
                    number(first + 16),
                ),
                false => (0, 0, 0),
            };
        }
    }
    match guids.len() > room as usize {
        true => error::MORE_DATA,
        false => 0,
    }
}
