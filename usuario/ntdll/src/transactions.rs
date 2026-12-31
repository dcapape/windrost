//! Transactions of the kernel (KTM). There are no log files: transaction managers are volatile, and
//! nothing is left to recover when the computer is turned off.

use crate::path::units;
use crate::syscalls::NtTransactionControl;
use alloc::vec::Vec;
use comun::nt::{ObjectAttributes, Status, UnicodeString, object, rights};
use comun::transaction::{Facts, Guid, New, Notice, action, operation, point, status, text};
use core::ptr;

/// Of the options, whether it is kept nowhere.
const VOLATILE: u32 = 1;

// The operations of the kernel.

fn act(handle: u64, what: u32, value: u64) -> Status {
    // SAFETY: it takes no pointers.
    unsafe { NtTransactionControl(operation::ACT, handle, what as u64, value, 0, 0) }
}

fn facts(handle: u64) -> Result<Facts, Status> {
    let mut facts = Facts::default();
    let place = &raw mut facts as u64;
    // SAFETY: there is room for the answer.
    let status = unsafe { NtTransactionControl(operation::QUERY, handle, place, 0, 0, 0) };
    status.ok().map(|_| facts)
}

fn read(handle: u64, which: u32) -> Result<Vec<u8>, Status> {
    let mut data: Vec<u8> = Vec::new();
    loop {
        let mut needed = 0_u32;
        let (at, room) = (data.as_mut_ptr() as u64, data.len() as u64);
        let needed_at = &raw mut needed as u64;
        // SAFETY: there is as much room as it is told.
        let status = unsafe {
            NtTransactionControl(operation::READ, handle, which as u64, at, room, needed_at)
        };
        match status {
            Status::INFO_LENGTH_MISMATCH => data.resize(needed as usize, 0),
            Status::SUCCESS => {
                data.truncate(needed as usize);
                return Ok(data);
            }
            other => return Err(other),
        }
    }
}

fn write(handle: u64, which: u32, data: &[u8]) -> Status {
    let (at, size) = (data.as_ptr() as u64, data.len() as u64);
    // SAFETY: the data is valid during the call.
    unsafe { NtTransactionControl(operation::WRITE, handle, which as u64, at, size, 0) }
}

unsafe fn text_bytes(text: *const UnicodeString) -> Vec<u8> {
    let text = unsafe { text.as_ref() }.map_or(&[][..], units);
    text.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

/// Creates one, with its description.
unsafe fn create(handle: *mut u64, new: New, description: *const UnicodeString) -> Status {
    if handle.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let place = &raw const new as u64;
        let status = NtTransactionControl(operation::CREATE, handle as u64, place, 0, 0, 0);
        let description = text_bytes(description);
        if status == Status::SUCCESS && !description.is_empty() {
            let own = New {
                access: rights::GENERIC_ALL,
                attributes: 0,
                ..new
            };
            return describe(*handle, own, &description, status);
        }
        status
    }
}

/// Whoever creates it may not have asked for the right to change it.
unsafe fn describe(handle: u64, own: New, description: &[u8], status: Status) -> Status {
    let Ok(facts) = facts(handle) else {
        write(handle, text::DESCRIPTION, description);
        return status;
    };
    let own = New {
        id: facts.id,
        ..own
    };
    let mut other = 0_u64;
    let (at, place) = (&raw mut other as u64, &raw const own as u64);
    unsafe {
        if NtTransactionControl(operation::OPEN, at, place, 0, 0, 0) == Status::SUCCESS {
            write(other, text::DESCRIPTION, description);
            crate::syscalls::NtClose(other);
        }
    }
    status
}

unsafe fn open(handle: *mut u64, new: New) -> Status {
    let place = &raw const new as u64;
    unsafe { NtTransactionControl(operation::OPEN, handle as u64, place, 0, 0, 0) }
}

unsafe fn id_at(id: *const Guid) -> Guid {
    match id.is_null() {
        true => Guid::default(),
        false => unsafe { id.read_unaligned() },
    }
}

/// Gives an answer that may not fit: what fits of it, as Windows does with descriptions.
unsafe fn give(
    answer: &[u8],
    least: usize,
    target: *mut u8,
    room: u32,
    needed: *mut u32,
) -> Status {
    let room = room as usize;
    unsafe {
        if !needed.is_null() {
            *needed = answer.len() as u32;
        }
        if room < least || target.is_null() {
            return Status::BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(answer.as_ptr(), answer.len().min(room));
    }
    match room < answer.len() {
        true => Status::BUFFER_OVERFLOW,
        false => Status::SUCCESS,
    }
}

// --- Waiting until it is done ---

/// Commits one that has already been asked to, writing the changes in the registry if it is this
/// thread that has to do it. `None` if the time runs out first.
fn finish(handle: u64, is_waiting: bool) -> Option<Status> {
    let mut answer = None;
    let now = 0_i64;
    let until = if is_waiting {
        ptr::null()
    } else {
        &raw const now
    };
    loop {
        let mut at = 0_u32;
        let place = &raw mut at as u64;
        // SAFETY: the pointers are valid during the call.
        let status =
            unsafe { NtTransactionControl(operation::WAIT, handle, until as u64, place, 0, 0) };
        match status {
            Status::SUCCESS => {}
            Status::TIMEOUT => return None,
            other => return Some(other),
        }
        match at {
            point::WRITING => {
                // SAFETY: it only takes the handle.
                let error = unsafe { kernel32!("MiosWriteTransaction" as fn(u64) -> u32)(handle) };
                if error != 0 {
                    answer = Some(crate::bridge::status_of(error));
                }
                act(handle, action::WRITTEN, (error == 0) as u64);
            }
            point::COMMITTED => return Some(Status::SUCCESS),
            _ => return Some(answer.unwrap_or(status::ALREADY_ABORTED)),
        }
    }
}

unsafe extern "system" fn finish_later(handle: u64) -> u32 {
    finish(handle, true);
    // SAFETY: it was duplicated for this.
    unsafe { crate::syscalls::NtClose(handle) };
    0
}

/// The same for whoever does not wait: another thread does it if it is needed.
fn finish_apart(handle: u64) {
    if facts(handle).is_ok_and(|facts| facts.changes == 0) || finish(handle, false).is_some() {
        return;
    }
    const CURRENT: u64 = u64::MAX;
    const SAME_ACCESS: u32 = 2;
    const LONG: u32 = 0x10;
    let mut own = 0;
    // SAFETY: the function closes the handle that it is given.
    unsafe {
        let duplicate = crate::syscalls::NtDuplicateObject;
        if duplicate(CURRENT, handle, CURRENT, &mut own, 0, 0, SAME_ACCESS).is_success() {
            let queue = kernel32!("QueueUserWorkItem" as fn(u64, u64, u32) -> i32);
            queue(finish_later as *const () as u64, own, LONG);
        }
    }
}

fn commit(handle: u64, is_waiting: bool) -> Status {
    match act(handle, action::COMMIT, 0) {
        Status::SUCCESS if is_waiting => finish(handle, true).unwrap_or(Status::TIMEOUT),
        Status::SUCCESS => {
            finish_apart(handle);
            Status(0x103) // STATUS_PENDING
        }
        other => other,
    }
}

fn roll_back(handle: u64, is_waiting: bool) -> Status {
    match act(handle, action::ROLLBACK, 0) {
        Status::SUCCESS if is_waiting => match finish(handle, true) {
            Some(status::ALREADY_ABORTED) => Status::SUCCESS,
            other => other.unwrap_or(Status::TIMEOUT),
        },
        Status::SUCCESS => Status(0x103),
        other => other,
    }
}

// --- Transactions ---

/// In milliseconds, from an interval or a date.
unsafe fn milliseconds(timeout: *const i64) -> u64 {
    const UNITS_PER_MS: u64 = 10_000;
    let Some(&timeout) = (unsafe { timeout.as_ref() }) else {
        return 0;
    };
    let units = match timeout {
        i64::MIN | i64::MAX | 0 => return 0,
        ..0 => timeout.unsigned_abs(),
        _ => {
            let mut now = 0;
            // SAFETY: there is room for the time.
            unsafe { crate::syscalls::NtQuerySystemTime(&mut now) };
            timeout.saturating_sub(now).max(1) as u64
        }
    };
    units.div_ceil(UNITS_PER_MS)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateTransaction(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    id: *const Guid,
    manager: u64,
    options: u32,
    isolation: u32,
    isolation_flags: u32,
    timeout: *const i64,
    description: *const UnicodeString,
) -> Status {
    const DO_NOT_PROMOTE: u32 = 1;
    if options & !DO_NOT_PROMOTE != 0 {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let new = New {
            kind: object::TRANSACTION,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            parent: manager,
            isolation: [isolation, isolation_flags],
            timeout: milliseconds(timeout),
            ..New::default()
        };
        create(handle, new, description)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenTransaction(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    id: *const Guid,
    manager: u64,
) -> Status {
    unsafe {
        let new = New {
            kind: object::TRANSACTION,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            parent: manager,
            ..New::default()
        };
        open(handle, new)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCommitTransaction(handle: u64, is_waiting: u8) -> Status {
    commit(handle, is_waiting != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRollbackTransaction(handle: u64, is_waiting: u8) -> Status {
    roll_back(handle, is_waiting != 0)
}

/// `TRANSACTION_OUTCOME`
fn outcome(at: u32) -> u32 {
    match at {
        point::COMMITTED => 2,
        point::ROLLING_BACK | point::ROLLED_BACK => 3,
        _ => 1,
    }
}

fn numbers(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|one| one.to_le_bytes()).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationTransaction(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const PROPERTIES: u32 = 1;
    const ENLISTMENTS: u32 = 2;
    const SUPERIOR: u32 = 3;
    let answer = || {
        let facts = facts(handle)?;
        Ok(match class {
            BASIC => {
                let state = match facts.point {
                    point::COMMITTING => 3,
                    _ => 1,
                };
                let answer = [&facts.id[..], &numbers(&[state, outcome(facts.point)])].concat();
                (answer, 24)
            }
            PROPERTIES => {
                let description = read(handle, text::DESCRIPTION)?;
                let timeout = facts.timeout;
                let first = [
                    facts.isolation[0],
                    facts.isolation[1],
                    timeout as u32,
                    (timeout >> 32) as u32,
                    outcome(facts.point),
                    description.len() as u32,
                ];
                ([numbers(&first), description].concat(), 24)
            }
            ENLISTMENTS => {
                let all = read(handle, text::ENLISTMENTS)?;
                let count = (all.len() / size_of::<[Guid; 2]>()) as u32;
                ([numbers(&[count]), all].concat(), 4)
            }
            SUPERIOR => {
                let mut superior = read(handle, text::SUPERIOR)?;
                superior.resize(size_of::<[Guid; 2]>(), 0);
                (superior, 32)
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        })
    };
    match answer() {
        Ok((answer, least)) => unsafe { give(&answer, least, target, size, needed) },
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationTransaction(
    handle: u64,
    class: u32,
    source: *const u8,
    size: u32,
) -> Status {
    const PROPERTIES: u32 = 1;
    const HEADER: usize = 24;
    if class != PROPERTIES {
        return Status::INVALID_INFO_CLASS;
    }
    if source.is_null() || (size as usize) < HEADER {
        return Status::INFO_LENGTH_MISMATCH;
    }
    // SAFETY: the caller guarantees the size.
    let data = unsafe { core::slice::from_raw_parts(source, size as usize) };
    let long = |at: usize| {
        data[at..]
            .first_chunk()
            .map_or(0, |&all| u64::from_le_bytes(all))
    };
    let length = (long(16) >> 32) as usize;
    let Some(description) = data[HEADER..].get(..length) else {
        return Status::INVALID_PARAMETER;
    };
    let changed = act(handle, action::SET_ISOLATION, long(0));
    if !changed.is_success() {
        return changed;
    }
    let changed = act(handle, action::SET_TIMEOUT, long(8));
    match changed.is_success() {
        true => write(handle, text::DESCRIPTION, description),
        false => changed,
    }
}

/// `KTMOBJECT_CURSOR`: the last one that has been said, how many are said now and which ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtEnumerateTransactionObject(
    root: u64,
    kind: u32,
    cursor: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const HEADER: usize = 20;
    const ONE: usize = size_of::<Guid>();
    const NO_MORE_ENTRIES: Status = Status(0x8000_001A);
    let kind = match kind {
        0 => object::TRANSACTION,
        1 => object::TRANSACTION_MANAGER,
        2 => object::RESOURCE_MANAGER,
        3 => object::ENLISTMENT,
        _ => return Status::INVALID_PARAMETER,
    };
    if cursor.is_null() || (size as usize) < HEADER + ONE {
        return Status::INFO_LENGTH_MISMATCH;
    }
    let mut all: Vec<Guid> = Vec::new();
    loop {
        let mut count = 0_u32;
        let (at, room) = (all.as_mut_ptr() as u64, all.len() as u64);
        let count_at = &raw mut count as u64;
        // SAFETY: there is as much room as it is told.
        let status =
            unsafe { NtTransactionControl(operation::LIST, root, kind as u64, at, room, count_at) };
        if !status.is_success() {
            return status;
        }
        let fits = count as usize <= all.len();
        all.resize(count as usize, Guid::default());
        if fits {
            break;
        }
    }
    unsafe {
        let last = cursor.cast::<Guid>().read_unaligned();
        let start = match last == Guid::default() {
            true => 0,
            false => all
                .iter()
                .position(|one| *one == last)
                .map_or(all.len(), |at| at + 1),
        };
        let given = &all[start..];
        let given = &given[..given.len().min((size as usize - HEADER) / ONE)];
        cursor
            .add(ONE)
            .cast::<u32>()
            .write_unaligned(given.len() as u32);
        if !needed.is_null() {
            *needed = (HEADER + given.len() * ONE) as u32;
        }
        let Some(last) = given.last() else {
            return NO_MORE_ENTRIES;
        };
        cursor.cast::<Guid>().write_unaligned(*last);
        let ids = cursor.add(HEADER).cast::<Guid>();
        ids.copy_from_nonoverlapping(given.as_ptr(), given.len());
    }
    Status::SUCCESS
}

// --- Those that take part ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateEnlistment(
    handle: *mut u64,
    access: u32,
    manager: u64,
    transaction: u64,
    attributes: *const ObjectAttributes,
    options: u32,
    mask: u32,
    key: u64,
) -> Status {
    const SUPERIOR: u32 = 1;
    const KNOWN: u32 = 0x3FFF_FFFF;
    if options & !SUPERIOR != 0 || mask == 0 || mask & !KNOWN != 0 {
        return Status::INVALID_PARAMETER;
    }
    let new = New {
        kind: object::ENLISTMENT,
        access,
        attributes: attributes as u64,
        parent: manager,
        transaction,
        mask,
        is_superior: options & SUPERIOR,
        key,
        ..New::default()
    };
    unsafe { create(handle, new, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenEnlistment(
    handle: *mut u64,
    access: u32,
    manager: u64,
    id: *const Guid,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe {
        let new = New {
            kind: object::ENLISTMENT,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            parent: manager,
            ..New::default()
        };
        open(handle, new)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationEnlistment(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const RECOVERY: u32 = 1;
    let answer = match class {
        BASIC => facts(handle).map(|all| ([all.id, all.transaction, all.manager].concat(), 48)),
        RECOVERY => read(handle, text::RECOVERY).map(|all| {
            let size = all.len();
            (all, size)
        }),
        _ => return Status::INVALID_INFO_CLASS,
    };
    match answer {
        Ok((answer, least)) => unsafe { give(&answer, least, target, size, needed) },
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationEnlistment(
    handle: u64,
    class: u32,
    source: *const u8,
    size: u32,
) -> Status {
    const RECOVERY: u32 = 1;
    if class != RECOVERY {
        return Status::INVALID_INFO_CLASS;
    }
    if source.is_null() && size != 0 {
        return Status::INVALID_PARAMETER;
    }
    let data = match size {
        0 => &[][..],
        // SAFETY: the caller guarantees the size.
        _ => unsafe { core::slice::from_raw_parts(source, size as usize) },
    };
    write(handle, text::RECOVERY, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRecoverEnlistment(handle: u64, key: u64) -> Status {
    act(handle, action::RECOVER, key)
}

/// What a participant says, or what the one that leads asks for. The clock of whoever calls is not
/// needed: there is a single one.
macro_rules! answers_of_participants {
    ($($name:ident = $action:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(handle: u64, _clock: *const i64) -> Status {
            act(handle, action::$action, 0)
        }
    )* };
}

answers_of_participants! {
    NtPrePrepareEnlistment = PRE_PREPARE;
    NtPrepareEnlistment = PREPARE;
    NtRollbackEnlistment = REFUSE;
    NtPrePrepareComplete = PRE_PREPARED;
    NtCommitComplete = COMMITTED;
    NtRollbackComplete = ROLLED_BACK;
    NtReadOnlyEnlistment = READ_ONLY;
    NtSinglePhaseReject = NO_SINGLE_PHASE;
}

/// These two may be the last thing that was missing to write the changes in the registry, and
/// nobody may be waiting to do it.
#[unsafe(no_mangle)]
pub extern "system" fn NtPrepareComplete(handle: u64, _clock: *const i64) -> Status {
    let status = act(handle, action::PREPARED, 0);
    if status.is_success() {
        finish(handle, false);
    }
    status
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCommitEnlistment(handle: u64, _clock: *const i64) -> Status {
    let status = act(handle, action::COMMIT_ALL, 0);
    if status.is_success() {
        finish(handle, false);
    }
    status
}

// --- Those that manage what changes ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateResourceManager(
    handle: *mut u64,
    access: u32,
    manager: u64,
    id: *const Guid,
    attributes: *const ObjectAttributes,
    options: u32,
    description: *const UnicodeString,
) -> Status {
    const COMMUNICATION: u32 = 2;
    if options & !(VOLATILE | COMMUNICATION) != 0 {
        return Status::INVALID_PARAMETER;
    }
    if options & VOLATILE == 0 {
        return status::VOLATILE;
    }
    unsafe {
        let new = New {
            kind: object::RESOURCE_MANAGER,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            parent: manager,
            ..New::default()
        };
        create(handle, new, description)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenResourceManager(
    handle: *mut u64,
    access: u32,
    manager: u64,
    id: *const Guid,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe {
        let new = New {
            kind: object::RESOURCE_MANAGER,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            parent: manager,
            ..New::default()
        };
        open(handle, new)
    }
}

/// `TRANSACTION_NOTIFICATION`: the key, what is asked, the clock and no more data.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtGetNotificationResourceManager(
    handle: u64,
    target: *mut [u64; 4],
    size: u32,
    timeout: *const i64,
    needed: *mut u32,
    asynchronous: u32,
    _context: u64,
) -> Status {
    const SIZE: u32 = 32;
    if asynchronous != 0 {
        return Status::NOT_SUPPORTED;
    }
    unsafe {
        if !needed.is_null() {
            *needed = SIZE;
        }
        if size < SIZE || target.is_null() {
            return Status::BUFFER_TOO_SMALL;
        }
        let mut next = Notice::default();
        let (place, timeout) = (&raw mut next as u64, timeout as u64);
        let wait = operation::NEXT_NOTICE;
        let status = NtTransactionControl(wait, handle, place, timeout, 0, 0);
        if status == Status::SUCCESS {
            target.write_unaligned([next.key, next.what as u64, next.clock, 0]);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationResourceManager(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    if class != BASIC {
        return Status::INVALID_INFO_CLASS;
    }
    let answer = facts(handle).and_then(|facts| {
        let description = read(handle, text::DESCRIPTION)?;
        let length = (description.len() as u32).to_le_bytes();
        Ok([&facts.id[..], &length, &description].concat())
    });
    match answer {
        Ok(answer) => unsafe { give(&answer, 20, target, size, needed) },
        Err(status) => status,
    }
}

/// `RESOURCEMANAGER_COMPLETION_INFORMATION`: where notices are left, and with which key.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationResourceManager(
    handle: u64,
    class: u32,
    source: *const [u64; 2],
    size: u32,
) -> Status {
    const COMPLETION: u32 = 1;
    if class != COMPLETION {
        return Status::INVALID_INFO_CLASS;
    }
    if source.is_null() || (size as usize) < size_of::<[u64; 2]>() {
        return Status::INFO_LENGTH_MISMATCH;
    }
    unsafe {
        let [port, key] = source.read_unaligned();
        NtTransactionControl(operation::SET_PORT, handle, port, key, 0, 0)
    }
}

/// Notes how others can be told of the transactions that go through that protocol.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRegisterProtocolAddressInformation(
    handle: u64,
    protocol: *const Guid,
    size: u32,
    source: *const u8,
    _options: u32,
) -> Status {
    if protocol.is_null() || source.is_null() && size != 0 {
        return Status::INVALID_PARAMETER;
    }
    let mut data = unsafe { protocol.read_unaligned() }.to_vec();
    if size != 0 {
        // SAFETY: the caller guarantees the size.
        data.extend(unsafe { core::slice::from_raw_parts(source, size as usize) });
    }
    write(handle, text::PROTOCOL, &data)
}

/// Whether it is one of those, for what has nothing else to do.
fn check(handle: u64, kind: u32, done: Status) -> Status {
    let mut count = 0_u32;
    // SAFETY: there is room for the count, and none for identifiers.
    let status = unsafe {
        let place = &raw mut count as u64;
        NtTransactionControl(operation::LIST, handle, kind as u64, 0, 0, place)
    };
    match status {
        Status::SUCCESS if handle != 0 => done,
        Status::SUCCESS => Status::INVALID_HANDLE,
        other => other,
    }
}

/// Transactions are not sent to other computers, so none has been asked for.
#[unsafe(no_mangle)]
pub extern "system" fn NtPropagationComplete(
    handle: u64,
    _request: u32,
    _size: u32,
    _data: u64,
) -> Status {
    check(handle, object::ENLISTMENT, status::NOT_REQUESTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtPropagationFailed(handle: u64, _request: u32, _why: Status) -> Status {
    check(handle, object::ENLISTMENT, status::NOT_REQUESTED)
}

/// With nothing kept, there is nothing to recover.
#[unsafe(no_mangle)]
pub extern "system" fn NtRecoverResourceManager(handle: u64) -> Status {
    check(handle, object::ENLISTMENT, Status::SUCCESS)
}

// --- Those that manage transactions ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateTransactionManager(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    log: *const UnicodeString,
    options: u32,
    _strength: u32,
) -> Status {
    let has_log = unsafe { log.as_ref() }.is_some_and(|log| log.length != 0);
    match (options & VOLATILE != 0, has_log) {
        (true, false) => {}
        // Without log files, it cannot be kept.
        (false, true) => return Status::NOT_SUPPORTED,
        _ => return Status::INVALID_PARAMETER,
    }
    let new = New {
        kind: object::TRANSACTION_MANAGER,
        access,
        attributes: attributes as u64,
        ..New::default()
    };
    unsafe { create(handle, new, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenTransactionManager(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    log: *const UnicodeString,
    id: *const Guid,
    _options: u32,
) -> Status {
    if unsafe { log.as_ref() }.is_some_and(|log| log.length != 0) {
        return status::MANAGER_NOT_FOUND;
    }
    unsafe {
        let new = New {
            kind: object::TRANSACTION_MANAGER,
            access,
            attributes: attributes as u64,
            id: id_at(id),
            ..New::default()
        };
        open(handle, new)
    }
}

/// It changes where its log file is, and there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRenameTransactionManager(
    _log: *const UnicodeString,
    id: *const Guid,
) -> Status {
    let mut handle = 0;
    let new = New {
        kind: object::TRANSACTION_MANAGER,
        access: 1,
        id: unsafe { id_at(id) },
        ..New::default()
    };
    unsafe {
        let status = open(&mut handle, new);
        if !status.is_success() {
            return status;
        }
        crate::syscalls::NtClose(handle);
    }
    status::VOLATILE
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRollforwardTransactionManager(handle: u64, _clock: *const i64) -> Status {
    check(handle, object::TRANSACTION, status::VOLATILE)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRecoverTransactionManager(handle: u64) -> Status {
    check(handle, object::TRANSACTION, Status::SUCCESS)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationTransactionManager(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const LOG: u32 = 1;
    const LOG_PATH: u32 = 2;
    const RECOVERY: u32 = 4;
    let facts = match facts(handle) {
        Ok(facts) => facts,
        Err(status) => return status,
    };
    let answer = match class {
        BASIC => [&facts.id[..], &facts.clock.to_le_bytes()].concat(),
        LOG | LOG_PATH | RECOVERY => return status::VOLATILE,
        _ => return Status::INVALID_INFO_CLASS,
    };
    unsafe { give(&answer, answer.len(), target, size, needed) }
}

/// There is no class that can be changed.
#[unsafe(no_mangle)]
pub extern "system" fn NtSetInformationTransactionManager(
    handle: u64,
    _class: u32,
    _source: u64,
    _size: u32,
) -> Status {
    check(handle, object::TRANSACTION, Status::INVALID_INFO_CLASS)
}

// --- In the registry ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateRegistryTransaction(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    options: u32,
) -> Status {
    if options != 0 {
        return Status::INVALID_PARAMETER;
    }
    let new = New {
        kind: object::REGISTRY_TRANSACTION,
        access,
        attributes: attributes as u64,
        ..New::default()
    };
    unsafe { create(handle, new, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenRegistryTransaction(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    let new = New {
        kind: object::REGISTRY_TRANSACTION,
        access,
        attributes: attributes as u64,
        ..New::default()
    };
    unsafe { open(handle, new) }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCommitRegistryTransaction(handle: u64, flags: u32) -> Status {
    match flags {
        0 => commit(handle, true),
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRollbackRegistryTransaction(handle: u64, flags: u32) -> Status {
    match flags {
        0 => roll_back(handle, true),
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateKeyTransacted(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    _index: u32,
    class: *const UnicodeString,
    options: u32,
    transaction: u64,
    result: *mut u32,
) -> Status {
    unsafe {
        let (root, path) = match crate::bridge::locate(attributes) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let create = kernel32!(
            "RegCreateKeyTransactedW"
                as fn(
                    u64,
                    *const u16,
                    u32,
                    *const u16,
                    u32,
                    u32,
                    *const u64,
                    *mut u64,
                    *mut u32,
                    u64,
                    u64,
                ) -> u32
        );
        let class = crate::bridge::terminated(class);
        // `SECURITY_ATTRIBUTES`, with the descriptor for the new one.
        let security = [24, (*attributes).security_descriptor, 0];
        crate::bridge::status_of(create(
            root,
            path.as_ptr(),
            0,
            class.as_ptr(),
            options,
            access,
            security.as_ptr(),
            key,
            result,
            transaction,
            0,
        ))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenKeyTransactedEx(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    options: u32,
    transaction: u64,
) -> Status {
    unsafe {
        let (root, path) = match crate::bridge::locate(attributes) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let open = kernel32!(
            "RegOpenKeyTransactedW" as fn(u64, *const u16, u32, u32, *mut u64, u64, u64) -> u32
        );
        crate::bridge::status_of(open(
            root,
            path.as_ptr(),
            options,
            access,
            key,
            transaction,
            0,
        ))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenKeyTransacted(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    transaction: u64,
) -> Status {
    unsafe { NtOpenKeyTransactedEx(key, access, attributes, 0, transaction) }
}

// --- The one of the thread ---

/// `CurrentTransactionHandle`, in the block of each thread.
fn current() -> *mut u64 {
    const PLACE: usize = 0x17B8;
    // SAFETY: the kernel gives each thread the whole block.
    unsafe { crate::teb().cast::<u8>().add(PLACE).cast() }
}

/// With one, files can only be opened to read them: the disk has no transactions, and the kernel does
/// not let anyone believe that a change is part of one.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetCurrentTransaction() -> u64 {
    // SAFETY: it belongs to this thread.
    unsafe { *current() }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetCurrentTransaction(transaction: u64) -> u8 {
    // SAFETY: it belongs to this thread.
    unsafe { *current() = transaction };
    1
}
