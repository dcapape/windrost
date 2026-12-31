//! `tdh.dll`: what the events of a trace have inside. It is known from three places: the classes of
//! the kernel (`comun::mof`), the events of TraceLogging, that say it themselves, and the manifests
//! that the program loads.
//!
//! No manifest is registered in the system, nor are the messages of WPP decoded. `docs/ntdll.md`
//! tells the rest.

// What has to be valid is what Windows says of each one.
#![allow(non_snake_case, clippy::missing_safety_doc)]

mod classes;
mod format;
mod logging;
mod manifest;
mod schema;
mod values;

use comun::mof::{class, input};
use comun::trace::{SYSTEM_CONTROL, extra, header_flag};
use format::Map;
use manifest::Provider;
use schema::{Block, Descriptor, Schema, source};
use std::sync::{Mutex, MutexGuard, PoisonError};
use values::Wanted;

type Guid = comun::trace::Guid;
type Answer<T = ()> = Result<T, u32>;

const FILE_NOT_FOUND: u32 = 2;
const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const NOT_FOUND: u32 = 1168;
const XML_PARSE_ERROR: u32 = 1465;
const EMPTY: u32 = 4306;
const INVALID_EVENT_DATA: u32 = 15005;

fn code(result: Answer) -> u32 {
    result.err().unwrap_or(0)
}

/// Writes something if it fits, and says how much it takes up.
///
/// # Safety
///
/// `target` has to have the room that `size` says.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Answer {
    if size.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it, and the size is checked.
    unsafe {
        let room = size.read_unaligned();
        size.write_unaligned(data.len() as u32);
        if target.is_null() || (room as usize) < data.len() {
            return Err(INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Ok(())
}

/// # Safety
///
/// It has to end in a null.
unsafe fn text(text: *const u16) -> Answer<String> {
    if text.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let size = (0..)
            .take_while(|&at| text.add(at).read_unaligned() != 0)
            .count();
        let units: Vec<u16> = (0..size).map(|at| text.add(at).read_unaligned()).collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

// --- The manifests ---

struct Loaded {
    path: String,
    providers: Vec<Provider>,
}

/// Those that the program has loaded. The last ones win.
static LOADED: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());

fn loaded() -> MutexGuard<'static, Vec<Loaded>> {
    LOADED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with_provider<T>(guid: &Guid, action: impl FnOnce(&Provider) -> Answer<T>) -> Answer<T> {
    let loaded = loaded();
    let mut all = loaded.iter().rev().flat_map(|one| &one.providers);
    all.find(|one| one.guid == *guid)
        .ok_or(NOT_FOUND)
        .and_then(action)
}

/// The path, whole and in lower case, and what it has.
unsafe fn file_of(path: *const u16) -> Answer<(String, Vec<u8>)> {
    const LONGEST: usize = 260;
    let path = unsafe { text(path)? };
    if path.is_empty() || path.encode_utf16().count() >= LONGEST {
        return Err(INVALID_PARAMETER);
    }
    let data = std::fs::read(&path).map_err(|error| match error.raw_os_error() {
        // The folder is not there either.
        Some(3) | None => FILE_NOT_FOUND,
        Some(error) => error as u32,
    })?;
    let whole = std::path::absolute(&path).map_err(|_| INVALID_PARAMETER)?;
    Ok((whole.to_string_lossy().to_lowercase(), data))
}

fn decode(data: &[u8]) -> String {
    let wide = |bytes: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = data[2..]
            .as_chunks()
            .0
            .iter()
            .map(|one| bytes(*one))
            .collect();
        String::from_utf16_lossy(&units)
    };
    match data {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhLoadManifest(path: *const u16) -> u32 {
    code(unsafe { file_of(path) }.and_then(|(path, data)| {
        let providers = manifest::parse(&decode(&data)).ok_or(XML_PARSE_ERROR)?;
        let mut loaded = loaded();
        loaded.retain(|one| one.path != path);
        loaded.push(Loaded { path, providers });
        Ok(())
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhUnloadManifest(path: *const u16) -> u32 {
    code(unsafe { file_of(path) }.map(|(path, _)| {
        loaded().retain(|one| one.path != path);
    }))
}

// --- The event ---

/// `EVENT_RECORD`
#[repr(C)]
pub struct Record {
    size: u16,
    kind: u16,
    flags: u16,
    property: u16,
    thread: u32,
    process: u32,
    time: i64,
    provider: Guid,
    descriptor: Descriptor,
    times: u64,
    activity: Guid,
    processor: u16,
    session: u16,
    extra_count: u16,
    data_size: u16,
    extras: *const Extra,
    data: *const u8,
    context: u64,
}

/// `EVENT_HEADER_EXTENDED_DATA_ITEM`
#[repr(C)]
pub struct Extra {
    unused: u16,
    kind: u16,
    is_followed: u16,
    size: u16,
    at: *const u8,
}

const _: () = assert!(size_of::<Record>() == 112 && size_of::<Extra>() == 16);

/// `TDH_CONTEXT`
#[repr(C)]
pub struct Context {
    value: u64,
    kind: u32,
    size: u32,
}

impl Record {
    /// # Safety
    ///
    /// It has to be as an `EVENT_RECORD` is, here and in the rest.
    unsafe fn extra(&self, kind: u16) -> Option<&[u8]> {
        if self.extras.is_null() {
            return None;
        }
        // SAFETY: the caller guarantees it.
        unsafe {
            let all = std::slice::from_raw_parts(self.extras, self.extra_count.into());
            let one = all
                .iter()
                .find(|one| one.kind == kind && !one.at.is_null())?;
            Some(std::slice::from_raw_parts(one.at, one.size.into()))
        }
    }

    unsafe fn data(&self) -> &[u8] {
        match self.data.is_null() {
            true => &[],
            // SAFETY: the caller guarantees it.
            false => unsafe { std::slice::from_raw_parts(self.data, self.data_size.into()) },
        }
    }

    unsafe fn schema(&self) -> Answer<Schema> {
        if self.flags & header_flag::MESSAGE != 0 {
            // Those of WPP.
            return Err(NOT_FOUND);
        }
        if self.flags & header_flag::CLASSIC != 0 || self.provider == class::EVENT_TRACE {
            return classes::schema(&self.provider, self.descriptor).ok_or(NOT_FOUND);
        }
        // SAFETY: the caller guarantees it.
        let (event, traits) = unsafe {
            (
                self.extra(extra::EVENT_SCHEMA),
                self.extra(extra::PROVIDER_TRAITS),
            )
        };
        if let Some(event) = event {
            let schema = logging::schema(self.provider, self.descriptor, event, traits);
            return schema.ok_or(NOT_FOUND);
        }
        with_provider(&self.provider, |one| {
            one.schema(self.descriptor).ok_or(NOT_FOUND)
        })
    }
}

/// The size of a pointer in the event. The program may say it.
unsafe fn pointer_of(record: &Record, contexts: &[Context]) -> usize {
    const POINTER_SIZE: u32 = 3;
    const IS_32_BIT: u16 = 0x20;
    let told = contexts.iter().find(|one| one.kind == POINTER_SIZE);
    match told {
        Some(one) if one.value == 4 => 4,
        Some(_) => 8,
        None if record.flags & IS_32_BIT != 0 => 4,
        None => 8,
    }
}

unsafe fn contexts_of<'a>(count: u32, all: *const Context) -> Answer<&'a [Context]> {
    match (count, all.is_null()) {
        (0, _) => Ok(&[]),
        (_, true) => Err(INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        _ => Ok(unsafe { std::slice::from_raw_parts(all, count as usize) }),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhGetEventInformation(
    record: *const Record,
    context_count: u32,
    contexts: *const Context,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let Some(record) = (unsafe { record.as_ref() }) else {
        return INVALID_PARAMETER;
    };
    code(unsafe {
        contexts_of(context_count, contexts)
            .and_then(|_| record.schema())
            .and_then(|schema| give(&schema.write(), target, size))
    })
}

/// `PROPERTY_DATA_DESCRIPTOR`
#[repr(C)]
pub struct Asked {
    /// An address.
    name: u64,
    index: u32,
    unused: u32,
}

/// What a property has, in the event.
unsafe fn property<'a>(
    record: *const Record,
    (context_count, contexts): (u32, *const Context),
    (count, asked): (u32, *const Asked),
) -> Answer<&'a [u8]> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let record = record.as_ref::<'a>().ok_or(INVALID_PARAMETER)?;
        let contexts = contexts_of(context_count, contexts)?;
        if count == 0 || asked.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let wanted: Vec<Wanted> = std::slice::from_raw_parts(asked, count as usize)
            .iter()
            .map(|one| {
                Ok(Wanted {
                    name: text(one.name as *const u16)?,
                    index: (one.index != u32::MAX).then_some(one.index as usize),
                })
            })
            .collect::<Answer<_>>()?;
        let (schema, data) = (record.schema()?, record.data());
        let found = values::find(&schema, data, pointer_of(record, contexts), &wanted);
        let (start, end) = found.map_err(|()| INVALID_EVENT_DATA)?.ok_or(NOT_FOUND)?;
        Ok(&data[start..end])
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhGetPropertySize(
    record: *const Record,
    context_count: u32,
    contexts: *const Context,
    count: u32,
    asked: *const Asked,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return INVALID_PARAMETER;
    }
    code(unsafe {
        property(record, (context_count, contexts), (count, asked))
            .map(|data| size.write_unaligned(data.len() as u32))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhGetProperty(
    record: *const Record,
    context_count: u32,
    contexts: *const Context,
    count: u32,
    asked: *const Asked,
    room: u32,
    target: *mut u8,
) -> u32 {
    let mut size = room;
    code(unsafe {
        property(record, (context_count, contexts), (count, asked))
            .and_then(|data| give(data, target, &mut size))
    })
}

// --- The maps ---

/// `EVENT_MAP_INFO`
fn write_map(name: &str, map: &Map) -> Vec<u8> {
    const VALUES: u32 = 1;
    const BITS: u32 = 2;
    let mut block = Block::default();
    block
        .text(Some(name))
        .number(if map.is_bits { BITS } else { VALUES })
        .number(map.entries.len() as u32)
        // The values are numbers.
        .number(0);
    for (value, text) in &map.entries {
        block.text(Some(text)).number(*value);
    }
    block.finish()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhGetEventMapInformation(
    record: *const Record,
    name: *const u16,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let Some(record) = (unsafe { record.as_ref() }) else {
        return INVALID_PARAMETER;
    };
    code(unsafe { text(name) }.and_then(|name| {
        let data = with_provider(&record.provider, |one| {
            let map = one.map(&name).ok_or(NOT_FOUND)?;
            Ok(write_map(&name, map))
        })?;
        unsafe { give(&data, target, size) }
    }))
}

/// One that the program gives, as `TdhGetEventMapInformation` has written it.
unsafe fn read_map(map: *const u8) -> Option<Map> {
    const IS_BITS: u32 = 2 | 16 | 32;
    const IS_TEXT: u32 = 1;
    // Neither those of patterns nor those of texts are for numbers.
    const PATTERN: u32 = 4;
    if map.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees that it is right.
    unsafe {
        let number = |at: usize| map.add(at).cast::<u32>().read_unaligned();
        let (flags, count, kind) = (number(4), number(8), number(12));
        if flags & PATTERN != 0 || kind == IS_TEXT {
            return None;
        }
        let entry = |index: usize| {
            let place = 16 + 8 * index;
            let name = text(map.add(number(place) as usize).cast()).ok()?;
            Some((number(place + 4), name))
        };
        Some(Map {
            is_bits: flags & IS_BITS != 0,
            entries: (0..count as usize).filter_map(entry).collect(),
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhFormatProperty(
    _information: *const u8,
    map: *const u8,
    pointer: u32,
    input: u16,
    output: u16,
    length: u16,
    data_size: u16,
    data: *const u8,
    size: *mut u32,
    target: *mut u16,
    used: *mut u16,
) -> u32 {
    if !matches!(pointer, 4 | 8) || used.is_null() || data.is_null() && data_size != 0 {
        return INVALID_PARAMETER;
    }
    let pointer = pointer as usize;
    let data = match data_size {
        0 => &[][..],
        // SAFETY: the caller guarantees it.
        _ => unsafe { std::slice::from_raw_parts(data, data_size.into()) },
    };
    // An address without its length: it is known how much it takes up.
    let is_known = matches!(input, input::NONE..=input::HEX64 | 22 | 23 | 25 | 300..=310);
    if !is_known {
        return INVALID_PARAMETER;
    }
    code((|| {
        let own = values::size_of(input, output, length.into(), data, pointer);
        let own = own.ok_or(INVALID_EVENT_DATA)?;
        let map = unsafe { read_map(map) };
        let shown = format::show(input, output, &data[..own], pointer, map.as_ref());
        let shown = shown.ok_or(INVALID_EVENT_DATA)?;
        let units = shown.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
        let units: Vec<u8> = units.collect();
        // SAFETY: the caller guarantees that there is room.
        unsafe {
            give(&units, target.cast(), size)?;
            used.write_unaligned(own as u16);
        }
        Ok(())
    })())
}

// --- The providers ---

/// `PROVIDER_ENUMERATION_INFO`
fn providers(wanted: Option<u32>) -> Vec<u8> {
    let loaded = loaded();
    let own = loaded.iter().flat_map(|one| &one.providers);
    let own = own.map(|one| (one.guid, source::MANIFEST, &one.name[..]));
    let mut all = vec![(SYSTEM_CONTROL, source::CLASS, classes::PROVIDER)];
    all.extend(own);
    all.retain(|one| wanted.is_none_or(|wanted| one.1 == wanted));
    let mut block = Block::default();
    block.number(all.len() as u32).number(0);
    for (guid, source, name) in all {
        block.bytes(&guid).number(source).text(Some(name));
    }
    block.finish()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhEnumerateProviders(target: *mut u8, size: *mut u32) -> u32 {
    code(unsafe { give(&providers(None), target, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhEnumerateProvidersForDecodingSource(
    kind: u32,
    target: *mut u8,
    room: u32,
    needed: *mut u32,
) -> u32 {
    if kind >= source::MOST || needed.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        needed.write_unaligned(room);
        code(give(&providers(Some(kind)), target, needed))
    }
}

/// `PROVIDER_FIELD_INFOARRAY`
unsafe fn fields(
    guid: *const Guid,
    kind: u32,
    is_wanted: impl Fn(u64) -> bool,
    (target, size): (*mut u8, *mut u32),
) -> Answer {
    const KEYWORD: u32 = 0;
    const MOST: u32 = 4;
    let guid = unsafe { guid.as_ref() }.ok_or(INVALID_PARAMETER)?;
    if kind > MOST {
        return Err(NOT_SUPPORTED);
    }
    let mut all: Vec<(String, Option<String>, u64)> = match (*guid == SYSTEM_CONTROL, kind) {
        (true, KEYWORD) => {
            let flags = classes::FLAGS.iter();
            flags.map(|one| (one.1.into(), None, one.0)).collect()
        }
        (true, _) => return Err(NOT_FOUND),
        _ => with_provider(guid, |one| {
            let all = one.fields(kind).ok_or(NOT_SUPPORTED)?.into_iter();
            Ok(all.map(|one| (one.name, one.message, one.value)).collect())
        })?,
    };
    all.retain(|one| is_wanted(one.2));
    if all.is_empty() {
        return Err(NOT_FOUND);
    }
    let mut block = Block::default();
    block.number(all.len() as u32).number(kind);
    for (name, message, value) in &all {
        block
            .text(Some(name))
            .text(message.as_deref())
            .bytes(&value.to_le_bytes());
    }
    unsafe { give(&block.finish(), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhEnumerateProviderFieldInformation(
    guid: *const Guid,
    kind: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    code(unsafe { fields(guid, kind, |_| true, (target, size)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhQueryProviderFieldInformation(
    guid: *const Guid,
    value: u64,
    kind: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let is_wanted = |own: u64| match kind {
        0 => own & value != 0,
        _ => own == value,
    };
    code(unsafe { fields(guid, kind, is_wanted, (target, size)) })
}

/// `PROVIDER_EVENT_INFO`
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhEnumerateManifestProviderEvents(
    guid: *const Guid,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let Some(guid) = (unsafe { guid.as_ref() }) else {
        return INVALID_PARAMETER;
    };
    let data = with_provider(guid, |one| {
        let all: Vec<_> = one.descriptors().collect();
        if all.is_empty() {
            return Err(EMPTY);
        }
        let mut block = Block::default();
        block.number(all.len() as u32).number(0);
        for one in all {
            block.descriptor(one);
        }
        Ok(block.finish())
    });
    code(data.and_then(|data| unsafe { give(&data, target, size) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhGetManifestEventInformation(
    guid: *const Guid,
    descriptor: *const Descriptor,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let (Some(guid), Some(descriptor)) = (unsafe { (guid.as_ref(), descriptor.as_ref()) }) else {
        return INVALID_PARAMETER;
    };
    let schema = with_provider(guid, |one| one.schema(*descriptor).ok_or(NOT_FOUND));
    code(schema.and_then(|schema| unsafe { give(&schema.write(), target, size) }))
}

/// The filters of a manifest are not read.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TdhEnumerateProviderFilters(
    guid: *const Guid,
    _context_count: u32,
    _contexts: *const Context,
    count: *mut u32,
    _target: *mut *mut u8,
    size: *mut u32,
) -> u32 {
    let Some(guid) = (unsafe { guid.as_ref() }) else {
        return INVALID_PARAMETER;
    };
    if count.is_null() || size.is_null() {
        return INVALID_PARAMETER;
    }
    code(with_provider(guid, |one| match one.has_filters {
        true => Err(NOT_SUPPORTED),
        false => Err(NOT_FOUND),
    }))
}

// --- What there is not ---

/// The manifests that `mc.exe` has compiled, the messages of WPP and the filters by what the events
/// have inside.
macro_rules! not_supported {
    ($($name:ident($($argument:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($($argument: $kind),*) -> u32 {
            NOT_SUPPORTED
        }
    )* };
}

not_supported! {
    TdhLoadManifestFromBinary(_path: *const u16);
    TdhLoadManifestFromMemory(_data: *const u8, _size: u32);
    TdhUnloadManifestFromMemory(_data: *const u8, _size: u32);
    TdhOpenDecodingHandle(_handle: *mut usize);
    TdhSetDecodingParameter(_handle: usize, _context: *const Context);
    TdhGetDecodingParameter(_handle: usize, _context: *mut Context);
    TdhGetWppProperty(
        _handle: usize,
        _record: *const Record,
        _name: *const u16,
        _size: *mut u32,
        _target: *mut u8
    );
    TdhGetWppMessage(_handle: usize, _record: *const Record, _size: *mut u32, _target: *mut u8);
    TdhCloseDecodingHandle(_handle: usize);
    TdhCreatePayloadFilter(
        _provider: *const Guid,
        _event: *const Descriptor,
        _is_any: u8,
        _count: u32,
        _predicates: *const u8,
        _filter: *mut usize
    );
    TdhDeletePayloadFilter(_filter: *mut usize);
    TdhAggregatePayloadFilters(
        _count: u32,
        _filters: *const usize,
        _flags: *const u8,
        _descriptor: *mut u8
    );
    TdhCleanupPayloadEventFilterDescriptor(_descriptor: *mut u8);
}
