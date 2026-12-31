//! Tools that programs seldom ask for: the resources of a file one by one, the numbers that follow
//! a request between services, streams in memory, memory that is not erased, and who wants to know
//! when some memory goes away.

use crate::path::from_pointer;
use crate::sync::{CriticalSection, Lock};
use crate::syscalls::NtReadVirtualMemory;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, Status};
use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicI32, Ordering::AcqRel};

unsafe fn read<T: Copy>(at: u64) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

// --- Locks, by halves ---

/// Waits until the lock is free, and takes it. It does not note who has it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpWaitForCriticalSection(section: *mut CriticalSection) -> Status {
    unsafe { (*section).wait() };
    Status::SUCCESS
}

/// Lets the next one in.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlpUnWaitCriticalSection(section: *mut CriticalSection) -> Status {
    unsafe { (*section).let_in() };
    Status::SUCCESS
}

/// How many times it tries before waiting. Returns how many there were.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCriticalSectionSpinCount(
    section: *mut CriticalSection,
    count: u32,
) -> u32 {
    unsafe { (*section).set_spins(count) }
}

// --- The names of the property sets in a document, as [MS-OLEPS] says ---

const MARK: u16 = 5;
const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz012345";
/// The mark and as many letters as the bits need, five at a time.
const NAME_LETTERS: usize = 26;

type Guid = [u8; 16];

/// As it is written, in the order in which it goes in memory.
const fn guid(value: u128) -> Guid {
    let mut bytes = value.to_be_bytes();
    let order = [3, 2, 1, 0, 5, 4, 7, 6];
    let mut at = 0;
    while at < order.len() {
        bytes[at] = value.to_be_bytes()[order[at]];
        at += 1;
    }
    bytes
}

const NAMED: [(Guid, &str); 5] = [
    (
        guid(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9),
        "SummaryInformation",
    ),
    (
        guid(0xD5CDD502_2E9C_101B_9397_08002B2CF9AE),
        "DocumentSummaryInformation",
    ),
    (
        guid(0xD5CDD505_2E9C_101B_9397_08002B2CF9AE),
        "DocumentSummaryInformation",
    ),
    (guid(0x56616F00_C154_11CE_8553_00AA00A1F95B), "GlobalInfo"),
    (
        guid(0x56616400_C154_11CE_8553_00AA00A1F95B),
        "ImageContents",
    ),
];

/// Writes the name, with its null, and returns how many letters it has with it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGuidToPropertySetName(set: *const Guid, target: *mut u16) -> u32 {
    let set = unsafe { *set };
    let name: Vec<u16> = match NAMED.iter().find(|known| known.0 == set) {
        Some((_, name)) => name.encode_utf16().collect(),
        None => {
            let bits = u128::from_le_bytes(set);
            let letter = |at: usize| {
                let letter = LETTERS[(bits >> at & 31) as usize];
                // An uppercase one where a byte starts.
                u16::from(if at % 8 == 0 {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                })
            };
            (0..128).step_by(5).map(letter).collect()
        }
    };
    let whole = [&[MARK], name.as_slice(), &[0]].concat();
    unsafe { target.copy_from_nonoverlapping(whole.as_ptr(), whole.len()) };
    whole.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPropertySetNameToGuid(
    length: u32,
    name: *const u16,
    target: *mut Guid,
) -> Status {
    if name.is_null() || target.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let name = unsafe { core::slice::from_raw_parts(name, length as usize) };
    match set_of(name.strip_suffix(&[0]).unwrap_or(name)) {
        Some(set) => {
            unsafe { *target = set };
            Status::SUCCESS
        }
        None => Status::INVALID_PARAMETER,
    }
}

fn set_of(name: &[u16]) -> Option<Guid> {
    let name = name.strip_prefix(&[MARK])?;
    let is_it = |text: &str| {
        let lower = |unit: u16| u8::try_from(unit).map_or(0, |unit| unit.to_ascii_lowercase());
        let letters = text.bytes().map(|letter| letter.to_ascii_lowercase());
        name.iter().map(|&unit| lower(unit)).eq(letters)
    };
    if let Some((set, _)) = NAMED.iter().find(|known| is_it(known.1)) {
        return Some(*set);
    }
    if name.len() != NAME_LETTERS {
        return None;
    }
    let mut bits = 0_u128;
    for (at, &unit) in name.iter().enumerate() {
        let letter = u8::try_from(unit).ok()?.to_ascii_lowercase();
        let value = LETTERS.iter().position(|&own| own == letter)? as u128;
        // Only three bits fit in the last one.
        if at == NAME_LETTERS - 1 && value > 7 {
            return None;
        }
        bits |= value << (at * 5);
    }
    Some(bits.to_le_bytes())
}

// --- Correlation vectors: github.com/microsoft/CorrelationVector ---

/// `CORRELATION_VECTOR`.
#[repr(C)]
pub struct CorrelationVector {
    version: u8,
    text: [u8; 129],
}

const SHORT: u8 = 1;
const LONG: u8 = 2;
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// It ends in this one when it can no longer change.
const CLOSED: u8 = b'!';

impl CorrelationVector {
    /// How many letters the first part has, and all of it.
    fn limits(&self) -> Option<(usize, usize)> {
        match self.version {
            SHORT => Some((16, 63)),
            LONG => Some((22, 127)),
            _ => None,
        }
    }

    fn length(&self) -> usize {
        let end = self.text.iter().position(|&letter| letter == 0);
        end.unwrap_or(self.text.len())
    }

    /// The base, and then numbers with a dot before each one.
    fn is_valid(&self) -> bool {
        let Some((base, most)) = self.limits() else {
            return false;
        };
        let text = &self.text[..self.length()];
        let text = text.strip_suffix(&[CLOSED]).unwrap_or(text);
        if text.len() > most || text.len() < base + 2 {
            return false;
        }
        let (start, rest) = text.split_at(base);
        let is_number = |part: &[u8]| {
            let digits = part.iter().all(u8::is_ascii_digit);
            let value = part.iter().fold(0_u64, |value, digit| {
                value.saturating_mul(10) + u64::from(digit.wrapping_sub(b'0'))
            });
            let has_zero = part.len() > 1 && part[0] == b'0';
            !part.is_empty() && digits && !has_zero && value <= u32::MAX as u64
        };
        start.iter().all(|letter| BASE64.contains(letter))
            && rest[0] == b'.'
            && rest[1..].split(|&letter| letter == b'.').all(is_number)
    }

    /// Puts something after what there is up to a point. If it does not fit, it is closed as it is.
    fn write(&mut self, at: usize, more: &[u8]) -> Status {
        let most = self.limits().map_or(0, |limits| limits.1);
        if at + more.len() > most {
            let end = self.length();
            self.text[end] = CLOSED;
            self.text[end + 1] = 0;
            return Status::BUFFER_OVERFLOW;
        }
        self.text[at..at + more.len()].copy_from_slice(more);
        self.text[at + more.len()] = 0;
        Status::SUCCESS
    }

    fn is_closed(&self) -> bool {
        self.text[..self.length()].last() == Some(&CLOSED)
    }
}

/// Starts one, with a given identifier or with a new one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCorrelationVector(
    vector: *mut CorrelationVector,
    version: i32,
    id: *const Guid,
) -> Status {
    if vector.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let version = match version {
        1 => SHORT,
        // Zero is the latest.
        0 | 2 => LONG,
        _ => return Status::INVALID_PARAMETER,
    };
    let bits = match unsafe { id.as_ref() } {
        Some(id) => u128::from_be_bytes(*id),
        None => {
            let half = || u128::from(comun::random::next());
            half() << 64 | half()
        }
    };
    let mut new = CorrelationVector {
        version,
        text: [0; 129],
    };
    let base = new.limits().map_or(0, |limits| limits.0);
    for at in 0..base {
        // The last one of the long version only has two bits.
        let shift = 128 - 6 * (at as i32 + 1);
        let value = match shift {
            0.. => bits >> shift,
            _ => bits << -shift,
        };
        new.text[at] = BASE64[(value & 63) as usize];
    }
    let status = new.write(base, b".0");
    unsafe { vector.write(new) };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidateCorrelationVector(
    vector: *const CorrelationVector,
) -> Status {
    match unsafe { vector.as_ref() } {
        Some(vector) if vector.is_valid() => Status::SUCCESS,
        _ => Status::INVALID_PARAMETER,
    }
}

/// For a request that comes from another one: `.0` at the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExtendCorrelationVector(vector: *mut CorrelationVector) -> Status {
    match unsafe { vector.as_mut() } {
        Some(vector) if vector.is_valid() => match vector.is_closed() {
            true => Status::BUFFER_OVERFLOW,
            false => vector.write(vector.length(), b".0"),
        },
        _ => Status::INVALID_PARAMETER,
    }
}

/// Adds one to the last number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIncrementCorrelationVector(
    vector: *mut CorrelationVector,
) -> Status {
    let Some(vector) = (unsafe { vector.as_mut() }).filter(|vector| vector.is_valid()) else {
        return Status::INVALID_PARAMETER;
    };
    if vector.is_closed() {
        return Status::BUFFER_OVERFLOW;
    }
    let text = &vector.text[..vector.length()];
    let start = text.iter().rposition(|&letter| letter == b'.').unwrap_or(0) + 1;
    let digits = text[start..].iter();
    let value = digits.fold(0_u32, |value, digit| value * 10 + u32::from(digit - b'0'));
    match value.checked_add(1) {
        Some(value) => vector.write(start, alloc::format!("{value}").as_bytes()),
        None => Status::BUFFER_OVERFLOW,
    }
}

// --- Memory that is not erased on shutdown ---

/// What has not been written to memory yet does not have to be: the program does it later.
const NO_DRAIN: u32 = 0x100;
const LINE: usize = 64;

/// No memory of here is of that kind: a program that is told so uses a file.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNonVolatileToken(
    _start: u64,
    _size: usize,
    token: *mut u64,
) -> Status {
    if !token.is_null() {
        unsafe { *token = 0 };
    }
    Status::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlFreeNonVolatileToken(_token: u64) -> Status {
    Status::INVALID_PARAMETER
}

/// Takes it out of the caches of the processor.
unsafe fn flush(start: usize, size: usize, flags: u32) {
    for line in (start & !(LINE - 1)..start + size).step_by(LINE) {
        // SAFETY: the caller guarantees that the memory is there. Every x64 has the instruction.
        unsafe { asm!("clflush [{}]", in(reg) line, options(nostack, preserves_flags)) };
    }
    if flags & NO_DRAIN == 0 {
        drain();
    }
}

fn drain() {
    // SAFETY: it only waits for the writes.
    unsafe { asm!("sfence", options(nostack, preserves_flags)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlushNonVolatileMemory(
    _token: u64,
    start: usize,
    size: usize,
    flags: u32,
) -> Status {
    unsafe { flush(start, size, flags) };
    Status::SUCCESS
}

/// `NV_MEMORY_RANGE`: where each one starts and its size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlushNonVolatileMemoryRanges(
    _token: u64,
    ranges: *const [usize; 2],
    count: usize,
    flags: u32,
) -> Status {
    for at in 0..count {
        unsafe {
            let [start, size] = *ranges.add(at);
            flush(start, size, NO_DRAIN);
        }
    }
    if flags & NO_DRAIN == 0 {
        drain();
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDrainNonVolatileFlush(_token: u64) -> Status {
    drain();
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWriteNonVolatileMemory(
    _token: u64,
    target: *mut u8,
    source: *const u8,
    size: usize,
    flags: u32,
) -> Status {
    unsafe {
        target.copy_from_nonoverlapping(source, size);
        flush(target as usize, size, flags);
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFillNonVolatileMemory(
    _token: u64,
    target: *mut u8,
    size: usize,
    value: u8,
    flags: u32,
) -> Status {
    unsafe {
        target.write_bytes(value, size);
        flush(target as usize, size, flags);
    }
    Status::SUCCESS
}

// --- Those who keep memory for a device ---

type Release = unsafe extern "system" fn(u64, usize) -> u8;

static KEEPERS: Lock<Vec<Release>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn RtlRegisterSecureMemoryCacheCallback(callback: Option<Release>) -> Status {
    let Some(callback) = callback else {
        return Status::INVALID_PARAMETER;
    };
    KEEPERS.lock().push(callback);
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeregisterSecureMemoryCacheCallback(callback: Option<Release>) -> Status {
    let mut keepers = KEEPERS.lock();
    let same = |one: &Release| Some(*one as usize) == callback.map(|one| one as usize);
    match keepers.iter().position(same) {
        Some(at) => {
            keepers.remove(at);
            Status::SUCCESS
        }
        None => Status::INVALID_PARAMETER,
    }
}

/// Asks them to release some memory. Whether one of them had it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlushSecureMemoryCache(start: u64, size: usize) -> u8 {
    let keepers = KEEPERS.lock().clone();
    let release = |keeper: Release| unsafe { keeper(start, size) } != 0;
    keepers.into_iter().any(release) as u8
}

// --- Streams in memory: an `IStream` that only reads ---

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const INVALID_FUNCTION: i32 = 0x8003_0001_u32 as i32;
const ACCESS_DENIED: i32 = 0x8003_0005_u32 as i32;

/// The functions, in the order of `IStream`.
#[repr(C)]
pub struct StreamTable {
    query: unsafe extern "system" fn(*mut MemoryStream, *const Guid, *mut u64) -> i32,
    add: unsafe extern "system" fn(*mut MemoryStream) -> u32,
    release: unsafe extern "system" fn(*mut MemoryStream) -> u32,
    read: unsafe extern "system" fn(*mut MemoryStream, *mut u8, u32, *mut u32) -> i32,
    write: unsafe extern "system" fn(*mut MemoryStream, *const u8, u32, *mut u32) -> i32,
    seek: unsafe extern "system" fn(*mut MemoryStream, i64, u32, *mut u64) -> i32,
    resize: unsafe extern "system" fn(*mut MemoryStream, u64) -> i32,
    copy: unsafe extern "system" fn(*mut MemoryStream, u64, u64, *mut u64, *mut u64) -> i32,
    commit: unsafe extern "system" fn(*mut MemoryStream, u32) -> i32,
    revert: unsafe extern "system" fn(*mut MemoryStream) -> i32,
    lock: unsafe extern "system" fn(*mut MemoryStream, u64, u64, u32) -> i32,
    unlock: unsafe extern "system" fn(*mut MemoryStream, u64, u64, u32) -> i32,
    describe: unsafe extern "system" fn(*mut MemoryStream, *mut StreamState, u32) -> i32,
    clone: unsafe extern "system" fn(*mut MemoryStream, *mut u64) -> i32,
}

type Finish = unsafe extern "system" fn(*mut MemoryStream);

/// `RTL_MEMORY_STREAM`. The program fills in where its data starts and ends, and what to do at the
/// end.
#[repr(C)]
pub struct MemoryStream {
    table: *const StreamTable,
    references: AtomicI32,
    reserved: u32,
    current: u64,
    start: u64,
    end: u64,
    finish: Option<Finish>,
    /// Whose memory it is, in those of another process.
    process: u64,
}

/// `STATSTG`.
#[repr(C)]
pub struct StreamState {
    name: u64,
    kind: u32,
    size: u64,
    times: [u64; 3],
    mode: u32,
    locks: u32,
    class: Guid,
    bits: u32,
    reserved: u32,
}

static OWN: StreamTable = StreamTable {
    query: RtlQueryInterfaceMemoryStream,
    add: RtlAddRefMemoryStream,
    release: RtlReleaseMemoryStream,
    read: RtlReadMemoryStream,
    write: RtlWriteMemoryStream,
    seek: RtlSeekMemoryStream,
    resize: RtlSetMemoryStreamSize,
    copy: RtlCopyMemoryStreamTo,
    commit: RtlCommitMemoryStream,
    revert: RtlRevertMemoryStream,
    lock: RtlLockMemoryStreamRegion,
    unlock: RtlUnlockMemoryStreamRegion,
    describe: RtlStatMemoryStream,
    clone: RtlCloneMemoryStream,
};

static ELSEWHERE: StreamTable = StreamTable {
    read: RtlReadOutOfProcessMemoryStream,
    ..OWN
};

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitMemoryStream(stream: *mut MemoryStream) {
    unsafe {
        stream.write_bytes(0, 1);
        (*stream).table = &OWN;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitOutOfProcessMemoryStream(stream: *mut MemoryStream) {
    unsafe {
        stream.write_bytes(0, 1);
        (*stream).table = &ELSEWHERE;
        (*stream).process = CURRENT_PROCESS;
        (*stream).finish = Some(RtlFinalReleaseOutOfProcessMemoryStream);
    }
}

/// The process belongs to whoever opened it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFinalReleaseOutOfProcessMemoryStream(_stream: *mut MemoryStream) {}

/// `IUnknown`, `ISequentialStream` and `IStream`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryInterfaceMemoryStream(
    stream: *mut MemoryStream,
    wanted: *const Guid,
    target: *mut u64,
) -> i32 {
    const KNOWN: [Guid; 3] = [
        guid(0x00000000_0000_0000_C000_000000000046),
        guid(0x0C733A30_2A1C_11CE_ADE5_00AA0044773D),
        guid(0x0000000C_0000_0000_C000_000000000046),
    ];
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        if !KNOWN.contains(&*wanted) {
            *target = 0;
            return E_NOINTERFACE;
        }
        RtlAddRefMemoryStream(stream);
        *target = stream as u64;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddRefMemoryStream(stream: *mut MemoryStream) -> u32 {
    unsafe { (*stream).references.fetch_add(1, AcqRel) as u32 + 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleaseMemoryStream(stream: *mut MemoryStream) -> u32 {
    unsafe {
        let left = (*stream).references.fetch_sub(1, AcqRel) - 1;
        if left == 0
            && let Some(finish) = (*stream).finish
        {
            finish(stream);
        }
        left as u32
    }
}

/// Copies what is left, up to a size.
unsafe fn read_from(stream: *mut MemoryStream, target: *mut u8, size: u32, done: *mut u32) -> i32 {
    unsafe {
        let stream = &mut *stream;
        let count = stream.end.saturating_sub(stream.current).min(size as u64);
        let mut copied = 0;
        let status = match ptr::eq(stream.table, &ELSEWHERE) {
            true => NtReadVirtualMemory(stream.process, stream.current, target, count, &mut copied),
            false => {
                target.copy_from_nonoverlapping(stream.current as *const u8, count as usize);
                copied = count;
                Status::SUCCESS
            }
        };
        stream.current += copied;
        if !done.is_null() {
            *done = copied as u32;
        }
        match status {
            Status::SUCCESS if count < size as u64 => S_FALSE,
            Status::SUCCESS => S_OK,
            // As `HRESULT_FROM_NT`.
            Status(number) => (number | 0x1000_0000) as i32,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReadMemoryStream(
    stream: *mut MemoryStream,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    unsafe { read_from(stream, target, size, done) }
}

/// With a table of its own, so that nobody mistakes the memory of one process for that of another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReadOutOfProcessMemoryStream(
    stream: *mut MemoryStream,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    unsafe { read_from(stream, target, size, done) }
}

/// They are only for reading.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWriteMemoryStream(
    _stream: *mut MemoryStream,
    _source: *const u8,
    _size: u32,
    done: *mut u32,
) -> i32 {
    if !done.is_null() {
        unsafe { *done = 0 };
    }
    ACCESS_DENIED
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSeekMemoryStream(
    stream: *mut MemoryStream,
    distance: i64,
    from: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let stream = &mut *stream;
        let base = match from {
            0 => stream.start,
            1 => stream.current,
            2 => stream.end,
            _ => return INVALID_FUNCTION,
        };
        let place = base.checked_add_signed(distance);
        let Some(place) = place.filter(|at| (stream.start..=stream.end).contains(at)) else {
            return INVALID_FUNCTION;
        };
        stream.current = place;
        if !target.is_null() {
            *target = place - stream.start;
        }
    }
    S_OK
}

/// Its data cannot be any other size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetMemoryStreamSize(
    _stream: *mut MemoryStream,
    _size: u64,
) -> i32 {
    E_NOTIMPL
}

/// Copies to another `IStream`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyMemoryStreamTo(
    stream: *mut MemoryStream,
    other: u64,
    size: u64,
    taken: *mut u64,
    given: *mut u64,
) -> i32 {
    /// Where it writes, in the table of any stream.
    const WRITE: u64 = 4 * 8;
    type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
    let mut piece = [0_u8; 1024];
    let (mut read_all, mut written_all, mut result) = (0, 0, S_OK);
    unsafe {
        let write: Write = core::mem::transmute(read::<u64>(read::<u64>(other) + WRITE));
        while read_all < size {
            let room = (size - read_all).min(piece.len() as u64) as u32;
            let (mut count, mut written) = (0, 0);
            result = ((*(*stream).table).read)(stream, piece.as_mut_ptr(), room, &mut count);
            read_all += count as u64;
            if result < 0 || count == 0 {
                break;
            }
            result = write(other, piece.as_ptr(), count, &mut written);
            written_all += written as u64;
            if result < 0 || written < count {
                break;
            }
        }
        if !taken.is_null() {
            *taken = read_all;
        }
        if !given.is_null() {
            *given = written_all;
        }
    }
    result.min(S_OK)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyOutOfProcessMemoryStreamTo(
    stream: *mut MemoryStream,
    other: u64,
    size: u64,
    taken: *mut u64,
    given: *mut u64,
) -> i32 {
    unsafe { RtlCopyMemoryStreamTo(stream, other, size, taken, given) }
}

/// There is nothing to keep, nor to undo: it is never written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCommitMemoryStream(
    _stream: *mut MemoryStream,
    _flags: u32,
) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRevertMemoryStream(_stream: *mut MemoryStream) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLockMemoryStreamRegion(
    _stream: *mut MemoryStream,
    _start: u64,
    _size: u64,
    _kind: u32,
) -> i32 {
    INVALID_FUNCTION
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnlockMemoryStreamRegion(
    _stream: *mut MemoryStream,
    _start: u64,
    _size: u64,
    _kind: u32,
) -> i32 {
    INVALID_FUNCTION
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlStatMemoryStream(
    stream: *mut MemoryStream,
    target: *mut StreamState,
    _flags: u32,
) -> i32 {
    /// `STGTY_STREAM`.
    const STREAM: u32 = 2;
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        target.write_bytes(0, 1);
        (*target).kind = STREAM;
        (*target).size = (*stream).end - (*stream).start;
    }
    S_OK
}

/// The program made the block of memory, so nobody knows how to make another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCloneMemoryStream(
    _stream: *mut MemoryStream,
    target: *mut u64,
) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

// --- Resources ---

const TYPE_NOT_FOUND: Status = Status(0xC000_008A);
const NAME_NOT_FOUND: Status = Status(0xC000_008B);
const LANGUAGE_NOT_FOUND: Status = Status(0xC000_0204);
const NO_RESOURCES: Status = Status(0xC000_0089);

/// `LDR_ENUM_RESOURCE_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Resource {
    /// The type, the name and the language: a number, or the address of a text with its length
    /// before it.
    path: [u64; 3],
    data: u64,
    size: u32,
    reserved: u32,
}

/// Whether a number or a text is the one asked for. `label` is as in a `Resource`.
unsafe fn is_wanted(label: u64, wanted: u64) -> bool {
    let is_text = |value: u64| value >> 16 != 0;
    match (is_text(label), is_text(wanted)) {
        (false, false) => label == wanted,
        (true, true) => unsafe {
            let length = read::<u16>(label) as usize;
            let wanted = from_pointer(wanted as *const u16);
            let unit = |at: usize| read::<u16>(label + 2 + at as u64 * 2);
            let same =
                |at: usize| crate::strings::upper(unit(at)) == crate::strings::upper(wanted[at]);
            length == wanted.len() && (0..length).all(same)
        },
        // "#12" is another way of saying the number 12.
        (false, true) => {
            let digits = unsafe { from_pointer(wanted as *const u16) };
            digits.strip_prefix(&[b'#' as u16]).is_some_and(|digits| {
                let add = |all: u64, &digit: &u16| {
                    all.saturating_mul(10)
                        .saturating_add((digit as u64).wrapping_sub(48))
                };
                digits.iter().fold(0, add) == label
            })
        }
        _ => false,
    }
}

/// Every resource of a file. The first ones of `wanted` have to match.
unsafe fn resources(base: u64, wanted: &[u64]) -> Result<Vec<Resource>, Status> {
    const RESOURCES: u16 = 2;
    const HEADER: u64 = 16;
    const HIGH: u32 = 1 << 31;
    let mut size = 0;
    let root = unsafe { crate::image::RtlImageDirectoryEntryToData(base, 1, RESOURCES, &mut size) };
    if root == 0 {
        return Err(NO_RESOURCES);
    }
    let base = base & !3;
    let mut folders = alloc::vec![([0_u64; 3], root)];
    for level in 0..3 {
        let mut next = Vec::new();
        for (path, folder) in folders {
            unsafe {
                let count = read::<u16>(folder + 12) as u64 + read::<u16>(folder + 14) as u64;
                for index in 0..count {
                    let [name, target] = read::<[u32; 2]>(folder + HEADER + index * 8);
                    let label = match name & HIGH {
                        0 => name as u64,
                        _ => root + (name & !HIGH) as u64,
                    };
                    if wanted
                        .get(level)
                        .is_some_and(|&wanted| !is_wanted(label, wanted))
                    {
                        continue;
                    }
                    let mut path: [u64; 3] = path;
                    path[level] = label;
                    next.push((path, root + (target & !HIGH) as u64));
                }
            }
        }
        if next.is_empty() {
            return Err([TYPE_NOT_FOUND, NAME_NOT_FOUND, LANGUAGE_NOT_FOUND][level]);
        }
        folders = next;
    }
    let describe = |(path, entry): ([u64; 3], u64)| {
        let [data, size] = unsafe { read::<[u32; 2]>(entry) };
        Resource {
            path,
            data: base + data as u64,
            size,
            reserved: 0,
        }
    };
    Ok(folders.into_iter().map(describe).collect())
}

/// Those that have the first `level` things of `wanted`. With a small room, only how many there are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrEnumResources(
    base: u64,
    wanted: *const u64,
    level: u32,
    count: *mut u32,
    target: *mut Resource,
) -> Status {
    if level > 3 || count.is_null() || (level > 0 && wanted.is_null()) {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let wanted = match level {
            0 => &[],
            level => core::slice::from_raw_parts(wanted, level as usize),
        };
        let found = match resources(base, wanted) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let room = core::mem::replace(&mut *count, found.len() as u32);
        if target.is_null() || (room as usize) < found.len() {
            return Status::INFO_LENGTH_MISMATCH;
        }
        target.copy_from_nonoverlapping(found.as_ptr(), found.len());
    }
    Status::SUCCESS
}

/// The data of a resource, with its type, its name and, if it is given, its language, which may be a
/// number or a name such as `es-ES`. Also in the files with the texts of another one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrResSearchResource(
    base: u64,
    wanted: *const u64,
    count: u32,
    _flags: u32,
    data: *mut u64,
    size: *mut usize,
    language: *mut u16,
    language_length: *mut u32,
) -> Status {
    if !(2..=3).contains(&count) || wanted.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let [kind, name] = *wanted.cast::<[u64; 2]>();
        let asked = match count {
            3 => *wanted.add(2),
            _ => 0,
        };
        let asked = match asked >> 16 {
            0 => asked,
            _ => {
                let mut number = 0;
                let status = crate::more::RtlLocaleNameToLcid(asked as *const u16, &mut number, 0);
                if !status.is_success() {
                    return status;
                }
                number as u64
            }
        };
        let file = clean(base);
        let look = |base: u64| match asked {
            0 => resources(base, &[kind, name]),
            asked => resources(base, &[kind, name, asked]),
        };
        let mut found = look(file);
        for index in 0.. {
            let texts = texts_of(file, index);
            if texts == 0 {
                break;
            }
            if let Ok(better) = look(texts) {
                found = Ok(better);
                break;
            }
        }
        let found = match found {
            Ok(found) => found[0],
            Err(status) => return status,
        };
        if !data.is_null() {
            *data = found.data;
        }
        if !size.is_null() {
            *size = found.size as usize;
        }
        if language_length.is_null() {
            return Status::SUCCESS;
        }
        const LONGEST: usize = 85;
        let mut text = [0_u16; LONGEST];
        let name_of = kernel32!("LCIDToLocaleName" as fn(u32, *mut u16, i32, u32) -> i32);
        let length = match found.path[2] {
            // It is of no language.
            0 => 1,
            number => name_of(number as u32, text.as_mut_ptr(), LONGEST as i32, 0).max(1),
        };
        let room = core::mem::replace(&mut *language_length, length as u32);
        if language.is_null() || room < length as u32 {
            return Status(0xC000_0023);
        }
        language.copy_from_nonoverlapping(text.as_ptr(), length as usize);
    }
    Status::SUCCESS
}

/// The lowest bits say how a file is loaded.
fn clean(base: u64) -> u64 {
    base & !3
}

/// The files with the texts of a module, in the order of the languages of the user. Zero after the
/// last one.
fn texts_of(module: u64, index: u32) -> u64 {
    unsafe { kernel32!("WindrostTextsOf" as fn(u64, u32) -> u64)(module, index) }
}

/// The first of the files with the texts of a module.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LdrLoadAlternateResourceModule(
    module: u64,
    texts: *mut u64,
    offset: *mut u64,
    _flags: u32,
) -> Status {
    /// `STATUS_MUI_FILE_NOT_FOUND`.
    const NO_TEXTS: Status = Status(0xC00B_0001);
    let found = texts_of(clean(module), 0);
    unsafe {
        if !texts.is_null() {
            *texts = found;
        }
        if !offset.is_null() {
            *offset = 0;
        }
    }
    match found {
        0 => NO_TEXTS,
        _ => Status::SUCCESS,
    }
}

fn forget(module: u64) -> u8 {
    unsafe { kernel32!("WindrostForgetTexts" as fn(u64) -> i32)(module) as u8 }
}

/// They are loaded again when they are needed.
#[unsafe(no_mangle)]
pub extern "system" fn LdrUnloadAlternateResourceModule(module: u64) -> u8 {
    match clean(module) {
        0 => 0,
        module => forget(module),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrFlushAlternateResourceModules() -> u8 {
    forget(0);
    1
}
