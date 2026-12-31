//! The event log of before Windows Vista, which most programs still use. `services.exe` has the
//! events (see `usuario/services/src/events.rs`); how one goes there and comes back is that of
//! `usuario/ordenes/src/events`. The copies are `.evt` files, whose format is documented.

use crate::descriptor::parse_sid;
use crate::file::{CreateFileW, Handle};
use crate::overlapped::{ReadFile, WriteFile};
use crate::process::DuplicateHandle;
use crate::security::ConvertSidToStringSidW;
use crate::service::{self, Parts, Reader, Result};
use crate::services::{is_this, to_ansi};
use crate::sync::SetEvent;
use crate::system::COMPUTER;
use crate::text::{pointer, to_wide, wide};
use crate::thread::{CreateThread, GetCurrentThreadId};
use crate::{Bool, FALSE, GetLastError, INVALID_HANDLE, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::CURRENT_PROCESS;
use comun::service::operation;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

const NO_SERVER: u32 = 1722;
const CHANNEL_NOT_FOUND: u32 = 15007;
const END_OF_LOG: u32 = 38;
const LOG_CORRUPT: u32 = 1500;
const CLASSIC: u64 = 0x80_0000_0000_0000;
const AUDIT_SUCCESS: u64 = 0x20_0000_0000_0000;
const AUDIT_FAILURE: u64 = 0x10_0000_0000_0000;

/// What `EVENTLOGRECORD` starts with, and its mark: `LfLe`.
const HEAD: usize = 56;
const MARK: u32 = 0x654C_664C;
const FILE_HEAD: usize = 48;
const END_SIZE: usize = 40;

fn ask(what: u64, parts: Parts) -> Result<Vec<u8>> {
    let request = Parts::default().number(what);
    service::ask(keeper::MANAGER, Parts([request.0, parts.0].concat()))
}

fn answer(result: Result) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Several of them, one after another.
fn bytes(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|one| one.to_le_bytes()).collect()
}

fn number_at(data: &[u8], at: usize) -> u32 {
    let found = data.get(at..).and_then(|rest| rest.first_chunk());
    found.map_or(0, |four| u32::from_le_bytes(*four))
}

// --- One event ---

struct Event {
    record: u64,
    time: u64,
    channel: Vec<u16>,
    source: Vec<u16>,
    computer: Vec<u16>,
    user: Vec<u16>,
    numbers: [u64; 10],
    texts: Vec<Vec<u16>>,
    binary: Vec<u8>,
}

impl Event {
    fn write(&self) -> Vec<u8> {
        let parts = Parts::default().number(self.record).number(self.time);
        let parts = parts.text(&self.channel).text(&self.source).text(&[]);
        let parts = parts.text(&self.computer).text(&self.user);
        let numbers = self.numbers.iter().flat_map(|one| one.to_le_bytes());
        let parts = parts.put(&numbers.collect::<Vec<u8>>());
        let parts = self
            .texts
            .iter()
            .fold(parts, |parts, text| parts.text(&[]).text(text));
        parts.put(&self.binary).0
    }

    fn read(data: &[u8]) -> Result<Self> {
        let mut reader = Reader(data);
        let (record, time) = (reader.number()?, reader.number()?);
        let (channel, source) = (reader.text()?, reader.text()?);
        reader.text()?;
        let (computer, user) = (reader.text()?, reader.text()?);
        let mut numbers = [0; 10];
        for (number, eight) in numbers.iter_mut().zip(reader.take()?.as_chunks().0) {
            *number = u64::from_le_bytes(*eight);
        }
        let texts = (0..numbers[9]).map(|_| {
            reader.take()?;
            reader.text()
        });
        Ok(Self {
            record,
            time,
            channel,
            source,
            computer,
            user,
            numbers,
            texts: texts.collect::<Result<_>>()?,
            binary: reader.take()?.to_vec(),
        })
    }

    /// `EVENTLOGRECORD`, with its texts of one byte or of two.
    fn record(&self, is_ansi: bool) -> Vec<u8> {
        let text = |text: &[u16]| -> Vec<u8> {
            match is_ansi {
                true => [to_ansi(text), alloc::vec![0]].concat(),
                false => text
                    .iter()
                    .chain(&[0])
                    .flat_map(|one| one.to_le_bytes())
                    .collect(),
            }
        };
        let align = |data: &mut Vec<u8>| data.resize(data.len().next_multiple_of(4), 0);
        let [id, qualifiers, _, level, task, _, keywords, ..] = self.numbers;
        let kind = match level {
            1 | 2 => 1,
            3 => 2,
            _ if keywords & AUDIT_FAILURE != 0 => 16,
            _ if keywords & AUDIT_SUCCESS != 0 => 8,
            0 => 0,
            _ => 4,
        };
        let sid = match self.user.is_empty() {
            true => Vec::new(),
            false => parse_sid(&String::from_utf16_lossy(&self.user)).unwrap_or_default(),
        };
        const EPOCH: u64 = 11_644_473_600;
        let seconds = (self.time / 10_000_000).saturating_sub(EPOCH) as u32;
        let mut data = alloc::vec![0; HEAD];
        data.extend(text(&self.source));
        data.extend(text(&self.computer));
        align(&mut data);
        let sid_at = data.len();
        data.extend(&sid);
        let texts_at = data.len();
        self.texts.iter().for_each(|one| data.extend(text(one)));
        let binary_at = data.len();
        data.extend(&self.binary);
        align(&mut data);
        let size = data.len() as u32 + 4;
        data.extend(size.to_le_bytes());
        let head = [
            size,
            MARK,
            self.record as u32,
            seconds,
            seconds,
            (qualifiers as u32) << 16 | id as u32,
            kind | (self.texts.len() as u32) << 16,
            task as u32,
            0,
            texts_at as u32,
            sid.len() as u32,
            sid_at as u32,
            self.binary.len() as u32,
            binary_at as u32,
        ];
        data[..HEAD].copy_from_slice(&bytes(&head));
        data
    }
}

/// One of a copy, whose texts are always of two bytes, as `is_ansi` wants them.
fn convert(record: &[u8], is_ansi: bool) -> Vec<u8> {
    if !is_ansi {
        return record.to_vec();
    }
    // The texts end in a null.
    let text = |at: &mut usize| -> Vec<u16> {
        let rest = record.get(*at..).unwrap_or_default().as_chunks().0.iter();
        let found: Vec<u16> = rest
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        *at += (found.len() + 1) * 2;
        found
    };
    let (mut at, mut texts_at) = (HEAD, number_at(record, 36) as usize);
    let (source, computer) = (text(&mut at), text(&mut at));
    let slice = |at: usize, size: usize| -> Vec<u8> {
        let (at, size) = (number_at(record, at), number_at(record, size));
        let found = record.get(at as usize..at as usize + size as usize);
        found.unwrap_or_default().to_vec()
    };
    let (user, kinds) = (slice(44, 40), number_at(record, 24));
    let id = number_at(record, 20);
    let (level, keywords) = match kinds as u16 {
        1 => (2, 0),
        2 => (3, 0),
        4 => (4, 0),
        8 => (0, AUDIT_SUCCESS),
        16 => (0, AUDIT_FAILURE),
        _ => (0, 0),
    };
    const EPOCH: u64 = 11_644_473_600;
    let task = number_at(record, 28) as u16;
    let event = Event {
        record: number_at(record, 8) as u64,
        time: (number_at(record, 12) as u64 + EPOCH) * 10_000_000,
        channel: Vec::new(),
        source,
        computer,
        user: sid_text(&user),
        numbers: [
            (id & 0xFFFF) as u64,
            (id >> 16) as u64,
            0,
            level,
            task as u64,
            0,
            keywords,
            0,
            0,
            0,
        ],
        texts: (0..kinds >> 16).map(|_| text(&mut texts_at)).collect(),
        binary: slice(52, 48),
    };
    event.record(true)
}

fn sid_text(sid: &[u8]) -> Vec<u16> {
    let is_whole = sid.len() >= 8 && sid.len() == 8 + 4 * sid[1] as usize;
    let mut text = ptr::null_mut();
    // SAFETY: it has all that it says. The text ends in a null, and is released.
    unsafe {
        if !is_whole || ConvertSidToStringSidW(sid.as_ptr(), &mut text) == FALSE {
            return Vec::new();
        }
        let found = wide(text).to_vec();
        crate::memory::LocalFree(text.cast());
        found
    }
}

// --- Handles ---

enum Kind {
    /// To write, with the name of the program that does.
    Source(Vec<u16>),
    /// To read, with the name of the log.
    Log(Vec<u16>),
    /// A copy, with its events.
    Copy(Vec<Vec<u8>>),
}

struct Open {
    kind: Kind,
    /// The number of the next one, for whoever reads in order.
    next: AtomicU64,
    /// Whether it is read forwards or backwards: once it starts, it goes on.
    has_started: AtomicU64,
}

static OPEN: Lock<Vec<(u64, Arc<Open>)>> = Lock::new(Vec::new());

fn keep(kind: Kind) -> u64 {
    // They look like those of the system, and are not mistaken for any of them.
    static NEXT: AtomicU64 = AtomicU64::new(0x5D00_0000);
    let handle = NEXT.fetch_add(16, SeqCst);
    let open = Open {
        kind,
        next: AtomicU64::new(0),
        has_started: AtomicU64::new(0),
    };
    OPEN.lock().push((handle, Arc::new(open)));
    handle
}

fn find(handle: u64) -> Result<Arc<Open>> {
    let open = OPEN.lock();
    let found = open.iter().find(|(own, _)| *own == handle);
    found
        .map(|(_, open)| open.clone())
        .ok_or(error::INVALID_HANDLE)
}

fn opened_or_zero(result: Result<Kind>) -> u64 {
    result.map_or_else(|error| fail(error) as u64, keep)
}

fn close(handle: u64) -> Bool {
    let mut open = OPEN.lock();
    match open.iter().position(|(own, _)| *own == handle) {
        Some(at) => {
            open.swap_remove(at);
            TRUE
        }
        None => fail(error::INVALID_HANDLE),
    }
}

impl Open {
    /// The number of the first one, and how many there are.
    fn range(&self) -> Result<(u64, u64)> {
        match &self.kind {
            Kind::Source(_) => Err(error::INVALID_HANDLE),
            Kind::Copy(all) => {
                let first = all.first().map_or(0, |one| number_at(one, 8) as u64);
                Ok((first, all.len() as u64))
            }
            Kind::Log(name) => {
                let found = info(name)?;
                Ok((found[1], found[0]))
            }
        }
    }

    /// From that number on, or backwards, until there are `most` bytes. The first one that does not
    /// fit comes too.
    fn records(
        &self,
        from: u64,
        is_backwards: bool,
        is_ansi: bool,
        most: usize,
    ) -> Result<Vec<(u64, Vec<u8>)>> {
        /// Those that are asked for at once.
        const SOME: usize = 256;
        let mut found = Vec::new();
        let mut size = 0;
        match &self.kind {
            Kind::Source(_) => return Err(error::INVALID_HANDLE),
            Kind::Copy(all) => {
                let own = |one: &&Vec<u8>| {
                    let number = number_at(one, 8) as u64;
                    if is_backwards {
                        number <= from
                    } else {
                        number >= from
                    }
                };
                let mut all: Vec<&Vec<u8>> = all.iter().filter(own).collect();
                if is_backwards {
                    all.reverse();
                }
                for one in all {
                    let record = convert(one, is_ansi);
                    size += record.len();
                    found.push((number_at(one, 8) as u64, record));
                    if size > most {
                        break;
                    }
                }
            }
            Kind::Log(name) => {
                let some = (most / HEAD + 1).min(SOME) as u64;
                let parts = Parts::default().text(name).number(from).number(some);
                let events = ask(operation::READ_EVENTS, parts.number(is_backwards as u64))?;
                let mut events = Reader(&events);
                while !events.0.is_empty() && size <= most {
                    let event = Event::read(events.take()?)?;
                    let record = event.record(is_ansi);
                    size += record.len();
                    found.push((event.record, record));
                }
            }
        }
        Ok(found)
    }
}

/// How a log is: how many it has, the number of the oldest one, its size and the most that it can
/// have.
fn info(name: &[u16]) -> Result<[u64; 4]> {
    let answer = ask(operation::CHANNEL, Parts::default().text(name))?;
    let mut answer = Reader(&answer);
    let mut found = [0; 4];
    for number in &mut found {
        *number = answer.number()?;
    }
    Ok(found)
}

// --- Writing ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterEventSourceW(machine: *const u16, source: *const u16) -> u64 {
    let (machine, source) = unsafe { (wide(machine), wide(source)) };
    opened_or_zero(match () {
        _ if !is_this(machine) => Err(NO_SERVER),
        _ if source.is_empty() => Err(error::INVALID_PARAMETER),
        // That one is only for the system.
        _ if String::from_utf16_lossy(source).eq_ignore_ascii_case("Security") => {
            Err(error::ACCESS_DENIED)
        }
        _ => Ok(Kind::Source(source.to_vec())),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterEventSourceA(machine: *const u8, source: *const u8) -> u64 {
    unsafe {
        let (machine, source) = (to_wide(machine), to_wide(source));
        RegisterEventSourceW(pointer(&machine), pointer(&source))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DeregisterEventSource(log: u64) -> Bool {
    close(log)
}

/// What the two of them have in common: the texts are already read.
unsafe fn report(
    log: u64,
    (kind, category, id): (u16, u16, u32),
    user: *const u8,
    texts: Vec<Vec<u16>>,
    data: &[u8],
) -> Result {
    let open = find(log)?;
    // One opened to read can also write, as if it were the source of that name.
    let source = match &open.kind {
        Kind::Source(name) | Kind::Log(name) => name,
        Kind::Copy(_) => return Err(error::INVALID_HANDLE),
    };
    let (level, own) = match kind {
        0 | 4 => (4, 0),
        1 => (2, 0),
        2 => (3, 0),
        8 => (0, AUDIT_SUCCESS),
        16 => (0, AUDIT_FAILURE),
        _ => return Err(error::INVALID_PARAMETER),
    };
    let user = match user.is_null() {
        true => Vec::new(),
        // SAFETY: the caller guarantees that it is one, which says how many numbers it has.
        false => {
            sid_text(unsafe { core::slice::from_raw_parts(user, 8 + 4 * *user.add(1) as usize) })
        }
    };
    let event = Event {
        record: 0,
        time: 0,
        channel: Vec::new(),
        source: source.clone(),
        computer: units(COMPUTER),
        user,
        numbers: [
            (id & 0xFFFF) as u64,
            (id >> 16) as u64,
            0,
            level,
            category as u64,
            0,
            CLASSIC | own,
            0,
            GetCurrentThreadId() as u64,
            texts.len() as u64,
        ],
        texts,
        binary: data.to_vec(),
    };
    let parts = Parts::default().text(&[]).put(&event.write());
    ask(operation::WRITE_EVENT, parts).map(drop)
}

/// One of the security log, which is only for those that can audit (see `audit.rs`).
pub fn audit(id: u16, is_success: bool, texts: Vec<Vec<u16>>) -> Result {
    const INFORMATION: u64 = 4;
    let own = if is_success {
        AUDIT_SUCCESS
    } else {
        AUDIT_FAILURE
    };
    let count = texts.len() as u64;
    let thread = GetCurrentThreadId() as u64;
    let event = Event {
        record: 0,
        time: 0,
        channel: Vec::new(),
        source: units("Microsoft-Windows-Security-Auditing"),
        computer: units(COMPUTER),
        // Whoever it is, the service writes it.
        user: units("S-1-0-0"),
        numbers: [id as u64, 0, 0, INFORMATION, 0, 0, own, 0, thread, count],
        texts,
        binary: Vec::new(),
    };
    let parts = Parts::default()
        .text(&units("Security"))
        .put(&event.write());
    ask(operation::WRITE_EVENT, parts).map(drop)
}

/// Those of a list of pointers.
unsafe fn texts_of<T>(
    texts: *const *const T,
    count: u16,
    read: impl Fn(*const T) -> Vec<u16>,
) -> Vec<Vec<u16>> {
    match texts.is_null() {
        true => Vec::new(),
        // SAFETY: the caller guarantees that there are as many as it says.
        false => (0..count as usize)
            .map(|at| read(unsafe { *texts.add(at) }))
            .collect(),
    }
}

unsafe fn data_of<'a>(data: *const u8, size: u32) -> &'a [u8] {
    match data.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { core::slice::from_raw_parts(data, size as usize) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReportEventW(
    log: u64,
    kind: u16,
    category: u16,
    id: u32,
    user: *const u8,
    count: u16,
    size: u32,
    texts: *const *const u16,
    data: *const u8,
) -> Bool {
    // SAFETY: the caller guarantees all of them.
    answer(unsafe {
        let texts = texts_of(texts, count, |text| wide(text).to_vec());
        report(log, (kind, category, id), user, texts, data_of(data, size))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReportEventA(
    log: u64,
    kind: u16,
    category: u16,
    id: u32,
    user: *const u8,
    count: u16,
    size: u32,
    texts: *const *const u8,
    data: *const u8,
) -> Bool {
    // SAFETY: the same.
    answer(unsafe {
        let texts = texts_of(texts, count, |text| {
            let text = to_wide(text);
            wide(pointer(&text)).to_vec()
        });
        report(log, (kind, category, id), user, texts, data_of(data, size))
    })
}

// --- Reading ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenEventLogW(machine: *const u16, name: *const u16) -> u64 {
    let (machine, name) = unsafe { (wide(machine), wide(name)) };
    opened_or_zero(match () {
        _ if !is_this(machine) => Err(NO_SERVER),
        _ if name.is_empty() => Err(error::INVALID_PARAMETER),
        _ => match info(name) {
            Ok(_) => Ok(Kind::Log(name.to_vec())),
            // As Windows does with one that it does not know.
            Err(CHANNEL_NOT_FOUND) => Ok(Kind::Log(units("Application"))),
            Err(error) => Err(error),
        },
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenEventLogA(machine: *const u8, name: *const u8) -> u64 {
    unsafe {
        let (machine, name) = (to_wide(machine), to_wide(name));
        OpenEventLogW(pointer(&machine), pointer(&name))
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseEventLog(log: u64) -> Bool {
    close(log)
}

unsafe fn read(
    log: u64,
    flags: u32,
    from: u32,
    target: *mut u8,
    room: u32,
    done: *mut u32,
    needed: *mut u32,
    is_ansi: bool,
) -> Result {
    const SEQUENTIAL: u32 = 1;
    const SEEK: u32 = 2;
    const FORWARDS: u32 = 4;
    const BACKWARDS: u32 = 8;
    if done.is_null() || needed.is_null() || target.is_null() && room > 0 {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: they are not null, and the caller guarantees the rest.
    unsafe { (*done, *needed) = (0, 0) };
    let is_backwards = match flags & (FORWARDS | BACKWARDS) {
        FORWARDS => false,
        BACKWARDS => true,
        _ => return Err(error::INVALID_PARAMETER),
    };
    let open = find(log)?;
    let (first, count) = open.range()?;
    let end = first + count;
    let start = match flags & (SEQUENTIAL | SEEK) {
        SEEK if (first..end).contains(&(from as u64)) => from as u64,
        SEEK => return Err(error::INVALID_PARAMETER),
        SEQUENTIAL if open.has_started.load(SeqCst) != 0 => open.next.load(SeqCst),
        SEQUENTIAL if is_backwards => end.wrapping_sub(1),
        SEQUENTIAL => first,
        _ => return Err(error::INVALID_PARAMETER),
    };
    // Below the first one there is nothing: the numbers start at one.
    if count == 0 || start == 0 || is_backwards && start < first || !is_backwards && start >= end {
        return Err(END_OF_LOG);
    }
    let mut used = 0;
    for (number, record) in open.records(start, is_backwards, is_ansi, room as usize)? {
        if used + record.len() > room as usize {
            if used == 0 {
                unsafe { *needed = record.len() as u32 };
                return Err(error::INSUFFICIENT_BUFFER);
            }
            break;
        }
        // SAFETY: it has just been checked that it fits.
        unsafe { ptr::copy_nonoverlapping(record.as_ptr(), target.add(used), record.len()) };
        used += record.len();
        let next = if is_backwards { number - 1 } else { number + 1 };
        open.next.store(next, SeqCst);
        open.has_started.store(1, SeqCst);
    }
    if used == 0 {
        return Err(END_OF_LOG);
    }
    unsafe { *done = used as u32 };
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadEventLogW(
    log: u64,
    flags: u32,
    from: u32,
    target: *mut u8,
    room: u32,
    done: *mut u32,
    needed: *mut u32,
) -> Bool {
    answer(unsafe { read(log, flags, from, target, room, done, needed, false) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadEventLogA(
    log: u64,
    flags: u32,
    from: u32,
    target: *mut u8,
    room: u32,
    done: *mut u32,
    needed: *mut u32,
) -> Bool {
    answer(unsafe { read(log, flags, from, target, room, done, needed, true) })
}

unsafe fn put(target: *mut u32, value: Result<u64>) -> Bool {
    answer(match target.is_null() {
        true => Err(error::INVALID_PARAMETER),
        // SAFETY: the caller guarantees it.
        false => value.map(|value| unsafe { *target = value as u32 }),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberOfEventLogRecords(log: u64, count: *mut u32) -> Bool {
    let range = find(log).and_then(|open| open.range());
    unsafe { put(count, range.map(|range| range.1)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOldestEventLogRecord(log: u64, oldest: *mut u32) -> Bool {
    let range = find(log).and_then(|open| open.range());
    unsafe { put(oldest, range.map(|range| range.0)) }
}

/// Whether it is full, which it never is: the oldest ones go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEventLogInformation(
    log: u64,
    class: u32,
    target: *mut u32,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const INVALID_LEVEL: u32 = 124;
    if class != 0 {
        return fail(INVALID_LEVEL);
    }
    if !needed.is_null() {
        unsafe { *needed = 4 };
    }
    if size < 4 {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    let open = find(log).and_then(|open| open.range());
    unsafe { put(target, open.map(|_| 0)) }
}

/// Tells an event of the system when there is something new.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyChangeEventLog(log: u64, event: u64) -> Bool {
    /// What the thread needs: the copy of the event, and the name of the log.
    type Watched = (Handle, Vec<u16>);
    unsafe extern "system" fn watch(watched: *mut Watched) -> u32 {
        // SAFETY: it is the one that is left below for this.
        let (event, name) = *unsafe { Box::from_raw(watched) };
        let wait = |known: u64| {
            let parts = Parts::default().text(&name).number(known);
            Reader(&ask(operation::WAIT_EVENTS, parts)?).number()
        };
        let Ok(mut known) = wait(0) else { return 0 };
        loop {
            match wait(known) {
                Ok(now) if now != known => known = now,
                Ok(_) => continue,
                Err(_) => return 0,
            }
            if SetEvent(event.0) == FALSE {
                return 0;
            }
        }
    }
    answer((|| {
        let open = find(log)?;
        let Kind::Log(name) = &open.kind else {
            return Err(error::INVALID_HANDLE);
        };
        const SAME_ACCESS: u32 = 2;
        let mut copy = 0;
        // SAFETY: the pointers are valid during the calls. The thread keeps the copy.
        unsafe {
            let own = CURRENT_PROCESS;
            if DuplicateHandle(own, event, own, &mut copy, 0, FALSE, SAME_ACCESS) == FALSE {
                return Err(GetLastError());
            }
            let start = watch as *const () as u64;
            let watched: *mut Watched = Box::into_raw(Box::new((Handle(copy), name.clone())));
            match CreateThread(ptr::null(), 0, start, watched as u64, 0, ptr::null_mut()) {
                0 => {
                    drop(Box::from_raw(watched));
                    Err(GetLastError())
                }
                thread => {
                    drop(Handle(thread));
                    Ok(())
                }
            }
        }
    })())
}

// --- Copies ---

fn open_file(path: &[u16], access: u32, how: u32) -> Result<Handle> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: it ends in a null.
    match unsafe { CreateFileW(path.as_ptr(), access, 1, ptr::null(), how, 0x80, 0) } {
        INVALID_HANDLE => Err(GetLastError()),
        file => Ok(Handle(file)),
    }
}

/// All of them, in a file that cannot be there yet.
fn save(log: u64, path: &[u16]) -> Result {
    const WRITE: u32 = 0x4000_0000;
    const NEW: u32 = 1;
    if path.is_empty() {
        return Err(error::INVALID_PARAMETER);
    }
    let open = find(log)?;
    let (first, count) = open.range()?;
    let mut data = alloc::vec![0; FILE_HEAD];
    let mut next = first;
    while count > 0 && next < first + count {
        let some = open.records(next, false, false, 1 << 20)?;
        let Some(last) = some.last() else { break };
        next = last.0 + 1;
        some.iter().for_each(|one| data.extend(&one.1));
    }
    let end = data.len() as u32;
    let (size, start) = (FILE_HEAD as u32, FILE_HEAD as u32);
    let (newest, oldest) = (next as u32, first as u32);
    let most = (end + END_SIZE as u32).next_multiple_of(1 << 16);
    let head = [
        size, MARK, 1, 1, start, end, newest, oldest, most, 0, 0, size,
    ];
    data[..FILE_HEAD].copy_from_slice(&bytes(&head));
    let size = END_SIZE as u32;
    data.extend(bytes(&[
        size,
        0x1111_1111,
        0x2222_2222,
        0x3333_3333,
        0x4444_4444,
        start,
        end,
        newest,
        oldest,
        size,
    ]));
    let file = open_file(path, WRITE, NEW)?;
    let mut rest = &data[..];
    while !rest.is_empty() {
        let mut done = 0;
        let size = rest.len().min(1 << 20) as u32;
        // SAFETY: what there is is stated.
        if unsafe { WriteFile(file.0, rest.as_ptr(), size, &mut done, ptr::null_mut()) } == FALSE {
            return Err(GetLastError());
        }
        rest = &rest[done as usize..];
    }
    Ok(())
}

fn load(path: &[u16]) -> Result<Kind> {
    const READ: u32 = 0x8000_0000;
    const EXISTING: u32 = 3;
    let file = open_file(path, READ, EXISTING)?;
    let mut data = Vec::new();
    loop {
        const STEP: usize = 1 << 20;
        let (start, mut done) = (data.len(), 0);
        data.resize(start + STEP, 0);
        let target = data[start..].as_mut_ptr();
        // SAFETY: what fits is stated.
        let read = unsafe { ReadFile(file.0, target, STEP as u32, &mut done, ptr::null_mut()) };
        data.truncate(start + done as usize);
        match (read, done) {
            (FALSE, _) => return Err(GetLastError()),
            (_, 0) => break,
            _ => {}
        }
    }
    let is_one = data.len() >= FILE_HEAD && number_at(&data, 4) == MARK;
    if !is_one || number_at(&data, 0) != FILE_HEAD as u32 {
        return Err(LOG_CORRUPT);
    }
    let (mut at, end) = (number_at(&data, 16) as usize, number_at(&data, 20) as usize);
    // One that was full goes on from the end to the start, and that is not looked at.
    let mut all = Vec::new();
    while at < end {
        let size = number_at(&data, at) as usize;
        let one = data.get(at..at.saturating_add(size)).ok_or(LOG_CORRUPT)?;
        if size < HEAD || number_at(one, 4) != MARK {
            return Err(LOG_CORRUPT);
        }
        all.push(one.to_vec());
        at += size;
    }
    Ok(Kind::Copy(all))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BackupEventLogW(log: u64, path: *const u16) -> Bool {
    answer(save(log, unsafe { wide(path) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BackupEventLogA(log: u64, path: *const u8) -> Bool {
    let path = unsafe { to_wide(path) };
    unsafe { BackupEventLogW(log, pointer(&path)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenBackupEventLogW(machine: *const u16, path: *const u16) -> u64 {
    let (machine, path) = unsafe { (wide(machine), wide(path)) };
    opened_or_zero(match is_this(machine) {
        true => load(path),
        false => Err(NO_SERVER),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenBackupEventLogA(machine: *const u8, path: *const u8) -> u64 {
    unsafe {
        let (machine, path) = (to_wide(machine), to_wide(path));
        OpenBackupEventLogW(pointer(&machine), pointer(&path))
    }
}

/// With a path, only if the copy could be made.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ClearEventLogW(log: u64, path: *const u16) -> Bool {
    let path = unsafe { wide(path) };
    answer(find(log).and_then(|open| {
        let Kind::Log(name) = &open.kind else {
            return Err(error::INVALID_HANDLE);
        };
        if !path.is_empty() {
            save(log, path)?;
        }
        ask(operation::CLEAR_EVENTS, Parts::default().text(name)).map(drop)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ClearEventLogA(log: u64, path: *const u8) -> Bool {
    let path = unsafe { to_wide(path) };
    unsafe { ClearEventLogW(log, pointer(&path)) }
}
