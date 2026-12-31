//! `ktmw32`: transactions, which are those of `ntdll` with other names.
//!
//! The registry takes part in them. The disk does not: the functions of files that take one do not
//! make their changes outside of it, but say that they are not possible.

use crate::sync::{INFINITE, Security, descriptor, inherits, timeout, timeout_pointer};
use crate::text::wide;
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, check, error, fail};
use alloc::vec::Vec;
use comun::nt::{ObjectAttributes, Status, UnicodeString};
use core::ptr;

type Guid = [u8; 16];

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateTransaction(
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
    ) -> Status;
    fn NtOpenTransaction(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        id: *const Guid,
        manager: u64,
    ) -> Status;
    fn NtCommitTransaction(handle: u64, is_waiting: u8) -> Status;
    fn NtRollbackTransaction(handle: u64, is_waiting: u8) -> Status;
    fn NtQueryInformationTransaction(
        handle: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> Status;
    fn NtSetInformationTransaction(handle: u64, class: u32, source: *const u8, size: u32)
    -> Status;
    fn NtCreateTransactionManager(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        log: *const UnicodeString,
        options: u32,
        strength: u32,
    ) -> Status;
    fn NtOpenTransactionManager(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        log: *const UnicodeString,
        id: *const Guid,
        options: u32,
    ) -> Status;
    fn NtRenameTransactionManager(log: *const UnicodeString, id: *const Guid) -> Status;
    fn NtRollforwardTransactionManager(handle: u64, clock: *const i64) -> Status;
    fn NtRecoverTransactionManager(handle: u64) -> Status;
    fn NtQueryInformationTransactionManager(
        handle: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> Status;
    fn NtCreateResourceManager(
        handle: *mut u64,
        access: u32,
        manager: u64,
        id: *const Guid,
        attributes: *const ObjectAttributes,
        options: u32,
        description: *const UnicodeString,
    ) -> Status;
    fn NtOpenResourceManager(
        handle: *mut u64,
        access: u32,
        manager: u64,
        id: *const Guid,
        attributes: *const ObjectAttributes,
    ) -> Status;
    fn NtRecoverResourceManager(handle: u64) -> Status;
    fn NtGetNotificationResourceManager(
        handle: u64,
        target: *mut u8,
        size: u32,
        timeout: *const i64,
        needed: *mut u32,
        asynchronous: u32,
        context: u64,
    ) -> Status;
    fn NtSetInformationResourceManager(
        handle: u64,
        class: u32,
        source: *const [u64; 2],
        size: u32,
    ) -> Status;
    fn NtCreateEnlistment(
        handle: *mut u64,
        access: u32,
        manager: u64,
        transaction: u64,
        attributes: *const ObjectAttributes,
        options: u32,
        mask: u32,
        key: u64,
    ) -> Status;
    fn NtOpenEnlistment(
        handle: *mut u64,
        access: u32,
        manager: u64,
        id: *const Guid,
        attributes: *const ObjectAttributes,
    ) -> Status;
    fn NtQueryInformationEnlistment(
        handle: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> Status;
    fn NtSetInformationEnlistment(handle: u64, class: u32, source: *const u8, size: u32) -> Status;
    fn NtRecoverEnlistment(handle: u64, key: u64) -> Status;
}

/// The rights over what one has just created.
const TRANSACTION_ALL: u32 = 0x1F_003F;
const MANAGER_ALL: u32 = 0xF_003F;
const RESOURCE_MANAGER_ALL: u32 = 0x1F_007F;
const ENLISTMENT_ALL: u32 = 0xF_001F;

/// `OBJECT_ATTRIBUTES` without a name, with what `SECURITY_ATTRIBUTES` says.
unsafe fn attributes(security: *const Security) -> ObjectAttributes {
    const INHERIT: u32 = 2;
    // SAFETY: all zeros is an empty one.
    let mut attributes: ObjectAttributes = unsafe { core::mem::zeroed() };
    attributes.length = size_of::<ObjectAttributes>() as u32;
    unsafe {
        if inherits(security) {
            attributes.attributes = INHERIT;
        }
        attributes.security_descriptor = descriptor(security);
    }
    attributes
}

/// A text of the program, which can be missing.
unsafe fn text(text: *const u16) -> UnicodeString {
    let units = match text.is_null() {
        true => &[][..],
        false => unsafe { wide(text) },
    };
    let length = (units.len() * 2).min(0xFFFE) as u16;
    UnicodeString {
        length,
        maximum_length: length,
        buffer: units.as_ptr().cast_mut(),
    }
}

fn new_handle(status: Status, handle: u64) -> u64 {
    match check(status) {
        FALSE => INVALID_HANDLE,
        _ => handle,
    }
}

// --- Transactions ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTransaction(
    security: *const Security,
    id: *const Guid,
    options: u32,
    isolation: u32,
    isolation_flags: u32,
    ms: u32,
    description: *const u16,
) -> u64 {
    let mut handle = 0;
    let until = timeout(ms).filter(|_| ms != 0);
    unsafe {
        let (attributes, description) = (attributes(security), text(description));
        let status = NtCreateTransaction(
            &mut handle,
            TRANSACTION_ALL,
            &attributes,
            id,
            0,
            options,
            isolation,
            isolation_flags,
            timeout_pointer(&until),
            &description,
        );
        new_handle(status, handle)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTransaction(access: u32, id: *const Guid) -> u64 {
    let mut handle = 0;
    let status = unsafe { NtOpenTransaction(&mut handle, access, ptr::null(), id, 0) };
    new_handle(status, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn CommitTransaction(handle: u64) -> Bool {
    // SAFETY: they only take the handle, as the following ones.
    check(unsafe { NtCommitTransaction(handle, 1) })
}

#[unsafe(no_mangle)]
pub extern "system" fn RollbackTransaction(handle: u64) -> Bool {
    check(unsafe { NtRollbackTransaction(handle, 1) })
}

/// It answers that it has not finished, as Windows does.
fn pending(status: Status) -> Bool {
    const IO_PENDING: u32 = 997;
    match status.is_success() {
        true => fail(IO_PENDING),
        false => check(status),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CommitTransactionAsync(handle: u64) -> Bool {
    pending(unsafe { NtCommitTransaction(handle, 0) })
}

#[unsafe(no_mangle)]
pub extern "system" fn RollbackTransactionAsync(handle: u64) -> Bool {
    pending(unsafe { NtRollbackTransaction(handle, 0) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTransactionId(handle: u64, id: *mut Guid) -> Bool {
    const BASIC: u32 = 0;
    let mut answer = [0_u8; 24];
    let mut size = 0;
    unsafe {
        let target = answer.as_mut_ptr();
        let query = NtQueryInformationTransaction;
        let done = check(query(handle, BASIC, target, answer.len() as u32, &mut size));
        if done != FALSE {
            id.write_unaligned(*answer.first_chunk().unwrap_or(&[0; 16]));
        }
        done
    }
}

const PROPERTIES: u32 = 1;
/// The numbers that go before the description.
const HEADER: usize = 24;
const NAME_LIMIT: usize = 0x1_0000;

/// `size` is that of the description, in letters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTransactionInformation(
    handle: u64,
    outcome: *mut u32,
    isolation: *mut u32,
    isolation_flags: *mut u32,
    ms: *mut u32,
    size: u32,
    description: *mut u16,
) -> Bool {
    let mut answer = alloc::vec![0_u8; HEADER + NAME_LIMIT];
    let mut needed = 0;
    unsafe {
        let (target, room) = (answer.as_mut_ptr(), answer.len() as u32);
        let query = NtQueryInformationTransaction;
        if check(query(handle, PROPERTIES, target, room, &mut needed)) == FALSE {
            return FALSE;
        }
        let number = |at: usize| {
            answer[at..]
                .first_chunk()
                .map_or(0, |&n| u32::from_le_bytes(n))
        };
        for (target, at) in [(isolation, 0), (isolation_flags, 4), (ms, 8), (outcome, 16)] {
            if !target.is_null() {
                *target = number(at);
            }
        }
        if !description.is_null() && size > 0 {
            let units = crate::registry::units(&answer[HEADER..HEADER + number(20) as usize]);
            if units.len() >= size as usize {
                return fail(error::MORE_DATA);
            }
            description.copy_from_nonoverlapping(units.as_ptr(), units.len());
            *description.add(units.len()) = 0;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTransactionInformation(
    handle: u64,
    isolation: u32,
    isolation_flags: u32,
    ms: u32,
    description: *const u16,
) -> Bool {
    let units = match description.is_null() {
        true => &[][..],
        false => unsafe { wide(description) },
    };
    let ms = if ms == INFINITE { 0 } else { ms };
    let numbers = [isolation, isolation_flags, ms, 0, 0, units.len() as u32 * 2];
    let mut data: Vec<u8> = numbers.iter().flat_map(|one| one.to_le_bytes()).collect();
    data.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    unsafe {
        let set = NtSetInformationTransaction;
        check(set(handle, PROPERTIES, data.as_ptr(), data.len() as u32))
    }
}

// --- Those that manage them ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTransactionManager(
    security: *const Security,
    log: *const u16,
    options: u32,
    strength: u32,
) -> u64 {
    let mut handle = 0;
    unsafe {
        let (attributes, log) = (attributes(security), text(log));
        let (place, all) = (&mut handle, MANAGER_ALL);
        let status = NtCreateTransactionManager(place, all, &attributes, &log, options, strength);
        new_handle(status, handle)
    }
}

unsafe fn open_manager(log: *const u16, id: *const Guid, access: u32, options: u32) -> u64 {
    let mut handle = 0;
    unsafe {
        let log = text(log);
        let open = NtOpenTransactionManager;
        let status = open(&mut handle, access, ptr::null(), &log, id, options);
        new_handle(status, handle)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTransactionManager(
    log: *const u16,
    access: u32,
    options: u32,
) -> u64 {
    unsafe { open_manager(log, ptr::null(), access, options) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTransactionManagerById(
    id: *const Guid,
    access: u32,
    options: u32,
) -> u64 {
    unsafe { open_manager(ptr::null(), id, access, options) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RenameTransactionManager(log: *const u16, id: *const Guid) -> Bool {
    unsafe { check(NtRenameTransactionManager(&text(log), id)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RollforwardTransactionManager(
    handle: u64,
    clock: *const i64,
) -> Bool {
    check(unsafe { NtRollforwardTransactionManager(handle, clock) })
}

#[unsafe(no_mangle)]
pub extern "system" fn RecoverTransactionManager(handle: u64) -> Bool {
    check(unsafe { NtRecoverTransactionManager(handle) })
}

/// Its identifier and its clock.
fn manager_facts(handle: u64) -> Option<(Guid, i64)> {
    const BASIC: u32 = 0;
    let (mut answer, mut size) = ([0_u8; 24], 0);
    let target = answer.as_mut_ptr();
    // SAFETY: there is room for the answer.
    let status = unsafe {
        NtQueryInformationTransactionManager(handle, BASIC, target, answer.len() as u32, &mut size)
    };
    let (id, clock) = answer.split_first_chunk()?;
    let clock = i64::from_le_bytes(*clock.first_chunk()?);
    (check(status) != FALSE).then_some((*id, clock))
}

unsafe fn give<T>(value: Option<T>, target: *mut T) -> Bool {
    match value {
        Some(value) => {
            unsafe { target.write_unaligned(value) };
            TRUE
        }
        None => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTransactionManagerId(handle: u64, id: *mut Guid) -> Bool {
    unsafe { give(manager_facts(handle).map(|facts| facts.0), id) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentClockTransactionManager(
    handle: u64,
    clock: *mut i64,
) -> Bool {
    unsafe { give(manager_facts(handle).map(|facts| facts.1), clock) }
}

// --- Those that manage what changes ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateResourceManager(
    security: *const Security,
    id: *const Guid,
    options: u32,
    manager: u64,
    description: *const u16,
) -> u64 {
    let mut handle = 0;
    unsafe {
        let (attributes, description) = (attributes(security), text(description));
        let status = NtCreateResourceManager(
            &mut handle,
            RESOURCE_MANAGER_ALL,
            manager,
            id,
            &attributes,
            options,
            &description,
        );
        new_handle(status, handle)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenResourceManager(
    access: u32,
    manager: u64,
    id: *const Guid,
) -> u64 {
    let mut handle = 0;
    let status = unsafe { NtOpenResourceManager(&mut handle, access, manager, id, ptr::null()) };
    new_handle(status, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn RecoverResourceManager(handle: u64) -> Bool {
    check(unsafe { NtRecoverResourceManager(handle) })
}

/// Without anything in that time, it says so with `WAIT_TIMEOUT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNotificationResourceManager(
    handle: u64,
    target: *mut u8,
    size: u32,
    ms: u32,
    needed: *mut u32,
) -> Bool {
    const WAIT_TIMEOUT: u32 = 258;
    let until = timeout(ms);
    let next = NtGetNotificationResourceManager;
    match unsafe { next(handle, target, size, timeout_pointer(&until), needed, 0, 0) } {
        Status::TIMEOUT => fail(WAIT_TIMEOUT),
        status => check(status),
    }
}

/// Notices are left in a port with `SetResourceManagerCompletionPort`, and are read with the
/// previous one.
#[unsafe(no_mangle)]
pub extern "system" fn GetNotificationResourceManagerAsync(
    _handle: u64,
    _target: u64,
    _size: u32,
    _needed: u64,
    _overlapped: u64,
) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetResourceManagerCompletionPort(handle: u64, port: u64, key: u64) -> Bool {
    const COMPLETION: u32 = 1;
    let data = [port, key];
    // SAFETY: the data is valid during the call.
    check(unsafe { NtSetInformationResourceManager(handle, COMPLETION, &data, 16) })
}

// --- Those that take part ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnlistment(
    security: *const Security,
    manager: u64,
    transaction: u64,
    mask: u32,
    options: u32,
    key: u64,
) -> u64 {
    let mut handle = 0;
    unsafe {
        let attributes = attributes(security);
        let status = NtCreateEnlistment(
            &mut handle,
            ENLISTMENT_ALL,
            manager,
            transaction,
            &attributes,
            options,
            mask,
            key,
        );
        new_handle(status, handle)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenEnlistment(access: u32, manager: u64, id: *const Guid) -> u64 {
    let mut handle = 0;
    let status = unsafe { NtOpenEnlistment(&mut handle, access, manager, id, ptr::null()) };
    new_handle(status, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn RecoverEnlistment(handle: u64, key: u64) -> Bool {
    check(unsafe { NtRecoverEnlistment(handle, key) })
}

const RECOVERY: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnlistmentRecoveryInformation(
    handle: u64,
    size: u32,
    target: *mut u8,
    needed: *mut u32,
) -> Bool {
    check(unsafe { NtQueryInformationEnlistment(handle, RECOVERY, target, size, needed) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnlistmentRecoveryInformation(
    handle: u64,
    size: u32,
    source: *const u8,
) -> Bool {
    check(unsafe { NtSetInformationEnlistment(handle, RECOVERY, source, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnlistmentId(handle: u64, id: *mut Guid) -> Bool {
    const BASIC: u32 = 0;
    let (mut answer, mut size) = ([[0_u8; 16]; 3], 0);
    unsafe {
        let target = answer.as_mut_ptr().cast();
        let done = check(NtQueryInformationEnlistment(
            handle, BASIC, target, 48, &mut size,
        ));
        give((done != FALSE).then_some(answer[0]), id)
    }
}

macro_rules! answers_of_participants {
    ($($name:ident = $native:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(handle: u64, clock: *const i64) -> Bool {
            #[link(name = "ntdll")]
            unsafe extern "system" {
                fn $native(handle: u64, clock: *const i64) -> Status;
            }
            check(unsafe { $native(handle, clock) })
        }
    )* };
}

answers_of_participants! {
    PrePrepareEnlistment = NtPrePrepareEnlistment;
    PrepareEnlistment = NtPrepareEnlistment;
    CommitEnlistment = NtCommitEnlistment;
    RollbackEnlistment = NtRollbackEnlistment;
    PrePrepareComplete = NtPrePrepareComplete;
    PrepareComplete = NtPrepareComplete;
    CommitComplete = NtCommitComplete;
    RollbackComplete = NtRollbackComplete;
    ReadOnlyEnlistment = NtReadOnlyEnlistment;
    SinglePhaseReject = NtSinglePhaseReject;
}
