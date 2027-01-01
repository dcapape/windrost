//! The new functions of ports. Besides text, messages carry handles, memory and credentials: see
//! `comun::lpc::attribute`.

use crate::lpc::{LARGEST, NtImpersonateClientOfPort, accept, control, create, server_of};
use crate::rest::AlpcGetHeaderSize;
use crate::syscalls::*;
use alloc::vec::Vec;
use comun::lpc::attribute::{Context, Security, View as Seen};
use comun::lpc::{
    Accept, Associate, Claim, Connect, Exchange, Header, Known, MessageKnown, Options, Section,
    Sender, kind, operation,
};
use comun::nt::{ClientId, ObjectAttributes, SESSION, Status, UnicodeString};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

const REPLY_MESSAGE: u32 = 1;
const RELEASE_MESSAGE: u32 = 0x1_0000;
/// Also to connect.
const SYNC_REQUEST: u32 = 0x2_0000;
const WAIT_ALERTABLE: u32 = 0x20_0000;
const DISCONNECTED: Status = Status(0xC000_0037);

/// Zeros are the ones that the kernel chooses.
unsafe fn known(options: *const Options) -> Option<Options> {
    // SAFETY: the caller guarantees it.
    let options = unsafe { options.as_ref() }?;
    Some(Options {
        flags: options.flags & !Options::IS_OLD,
        ..*options
    })
}

fn place_of(options: &Option<Options>) -> u64 {
    options.as_ref().map_or(0, |one| ptr::from_ref(one) as u64)
}

/// The operations that only need a number.
fn short(operation: u32, port: u64, number: u64) -> Status {
    // SAFETY: it uses no memory.
    unsafe { NtControlPort(operation, port, number) }
}

#[unsafe(no_mangle)]
pub extern "system" fn AlpcMaxAllowedMessageLength() -> u32 {
    LARGEST
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCreatePort(
    port: *mut u64,
    attributes: *const ObjectAttributes,
    options: *const Options,
) -> Status {
    unsafe { create(port, attributes, &known(options).unwrap_or_default()) }
}

unsafe fn connect(
    port: *mut u64,
    mut wanted: Connect,
    options: *const Options,
    flags: u32,
    message: *mut Header,
    room: *mut u64,
) -> Status {
    const HEADER: u64 = Header::SIZE as u64;
    unsafe {
        let options = known(options);
        let has_message = !message.is_null();
        let size = if has_message { (*message).data } else { 0 };
        let whole = match (has_message, room.is_null()) {
            (false, _) => HEADER,
            (true, true) => size as u64 + HEADER,
            (true, false) => *room,
        };
        if whole < size as u64 + HEADER {
            return Status::BUFFER_TOO_SMALL;
        }
        let most = (whole - HEADER).min(LARGEST as u64) as u32;
        let is_asynchronous = flags & SYNC_REQUEST == 0;
        wanted.options = place_of(&options);
        wanted.data = message.wrapping_add(1) as u64;
        (wanted.size, wanted.room) = (size as u32, most);
        wanted.is_asynchronous = is_asynchronous as u32;
        let status = NtControlPort(operation::CONNECT, port as u64, &raw mut wanted as u64);
        if has_message && status == Status::SUCCESS && !is_asynchronous {
            (*message).data = wanted.size.min(most) as u16;
            (*message).total = (*message).data + Header::SIZE as u16;
            ((*message).kind, (*message).id) = (kind::CONNECTION_REPLY, wanted.id);
            if !room.is_null() {
                *room = (*message).total as u64;
            }
        }
        status
    }
}

/// Without `SYNC_REQUEST`, the answer is a message for the port that it gives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcConnectPort(
    port: *mut u64,
    name: *const UnicodeString,
    _attributes: *const ObjectAttributes,
    options: *const Options,
    flags: u32,
    server: *const u8,
    message: *mut Header,
    room: *mut u64,
    sent_attributes: *mut u32,
    received_attributes: *mut u32,
    timeout: *const i64,
) -> Status {
    unsafe {
        let server = match server_of(server) {
            Ok(server) => server,
            Err(status) => return status,
        };
        let wanted = Connect {
            name: name as u64,
            sent: sent_attributes as u64,
            received: received_attributes as u64,
            timeout: timeout as u64,
            server,
            ..Connect::default()
        };
        connect(port, wanted, options, flags, message, room)
    }
}

/// What the server has to be is said with a security descriptor, which is not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcConnectPortEx(
    port: *mut u64,
    attributes: *const ObjectAttributes,
    _own_attributes: *const ObjectAttributes,
    options: *const Options,
    flags: u32,
    server: *const u8,
    message: *mut Header,
    room: *mut u64,
    sent_attributes: *mut u32,
    received_attributes: *mut u32,
    timeout: *const i64,
) -> Status {
    if !server.is_null() {
        return Status::NOT_SUPPORTED;
    }
    let wanted = Connect {
        attributes: attributes as u64,
        sent: sent_attributes as u64,
        received: received_attributes as u64,
        timeout: timeout as u64,
        server: Connect::ANYONE,
        ..Connect::default()
    };
    unsafe { connect(port, wanted, options, flags, message, room) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcAcceptConnectPort(
    port: *mut u64,
    _listener: u64,
    _flags: u32,
    _attributes: *const ObjectAttributes,
    options: *const Options,
    context: u64,
    request: *const Header,
    sent_attributes: *const u32,
    accepts: u8,
) -> Status {
    unsafe {
        let options = known(options);
        let rest = Accept {
            is_complete: 1,
            options: place_of(&options),
            sent: sent_attributes as u64,
            ..Accept::default()
        };
        accept(port, context, request, accepts != 0, rest).0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDisconnectPort(port: u64, flags: u32) -> Status {
    match flags {
        0 | 1 => short(operation::DISCONNECT, port, 0),
        _ => Status::INVALID_PARAMETER,
    }
}

/// Sends, receives or both, in that order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcSendWaitReceivePort(
    port: u64,
    flags: u32,
    sent: *const Header,
    sent_attributes: *const u32,
    received: *mut Header,
    room: *mut u64,
    received_attributes: *mut u32,
    timeout: *const i64,
) -> Status {
    let has = |flag: u32| flags & flag != 0;
    unsafe {
        if has(SYNC_REQUEST) && (sent.is_null() || received.is_null()) {
            return Status::INVALID_PARAMETER;
        }
        let mut wanted = Exchange {
            room: match room.is_null() {
                true => LARGEST,
                false => (*room).min(LARGEST as u64) as u32,
            },
            sent: sent as u64,
            received: received as u64,
            timeout: timeout as u64,
            sent_attributes: sent_attributes as u64,
            received_attributes: received_attributes as u64,
            ..Exchange::default()
        };
        if !sent.is_null() {
            // The answer to a message has its number.
            wanted.flags = if has(REPLY_MESSAGE) || (*sent).id != 0 {
                Exchange::REPLY
            } else if has(SYNC_REQUEST) {
                Exchange::REQUEST
            } else if has(RELEASE_MESSAGE) {
                Exchange::DATAGRAM
            } else {
                Exchange::ASYNC
            };
        }
        if !received.is_null() && !has(SYNC_REQUEST) {
            wanted.flags |= Exchange::RECEIVE;
        }
        if wanted.flags == 0 {
            return Status::INVALID_PARAMETER;
        }
        wanted.flags |= Exchange::IS_NEW;
        if has(WAIT_ALERTABLE) {
            wanted.flags |= Exchange::IS_ALERTABLE;
        }
        if !received_attributes.is_null() {
            *received_attributes.add(1) = 0;
        }
        let status = control(operation::EXCHANGE, port, &mut wanted);
        let is_known = matches!(status, Status::SUCCESS | Status::BUFFER_TOO_SMALL);
        if !received.is_null() && !room.is_null() && is_known {
            *room = wanted.room as u64;
        }
        status
    }
}

/// Takes back something that has been sent. Its number is in the context attribute with which it
/// was sent.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCancelMessage(
    port: u64,
    flags: u32,
    context: *const Context,
) -> Status {
    /// Trying, not looking at the rest of the context, and also those already received.
    const KNOWN: u32 = 0x1_0009;
    if flags & !KNOWN != 0 || context.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let id = unsafe { (*context).id };
    short(operation::CANCEL, port, id.into())
}

// --- On whose behalf ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcImpersonateClientOfPort(
    port: u64,
    message: *const Header,
    flags: u64,
) -> Status {
    /// It fails if it is not allowed, as always.
    const REQUIRE: u64 = 2;
    match flags & !REQUIRE {
        0 => unsafe { NtImpersonateClientOfPort(port, message) },
        _ => Status::NOT_SUPPORTED,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcImpersonateClientContainerOfPort(
    _port: u64,
    _message: *const Header,
    _flags: u32,
) -> Status {
    Status::NOT_SUPPORTED
}

unsafe fn open_sender(
    target: *mut u64,
    port: u64,
    message: *const Header,
    is_thread: bool,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe {
        let mut sender = Sender {
            id: (*message).id,
            is_thread: is_thread as u32,
            access,
            attributes: attributes.as_ref().map_or(0, |one| one.attributes),
            handle: 0,
        };
        let status = control(operation::OPEN_SENDER, port, &mut sender);
        if status.is_success() {
            *target = sender.handle;
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcOpenSenderProcess(
    process: *mut u64,
    port: u64,
    message: *const Header,
    _flags: u32,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe { open_sender(process, port, message, false, access, attributes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcOpenSenderThread(
    thread: *mut u64,
    port: u64,
    message: *const Header,
    _flags: u32,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe { open_sender(thread, port, message, true, access, attributes) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCreateSecurityContext(
    port: u64,
    flags: u32,
    security: *mut Security,
) -> Status {
    match flags {
        0 => unsafe { NtControlPort(operation::CREATE_SECURITY, port, security as u64) },
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDeleteSecurityContext(port: u64, _flags: u32, id: u64) -> Status {
    short(operation::DELETE_SECURITY, port, id)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcRevokeSecurityContext(port: u64, _flags: u32, id: u64) -> Status {
    short(operation::REVOKE_SECURITY, port, id)
}

// --- Shared memory ---

/// `size` is what is wanted, and `actual` what there is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCreatePortSection(
    port: u64,
    flags: u32,
    section: u64,
    size: u64,
    id: *mut u64,
    actual: *mut u64,
) -> Status {
    const IS_SECURE: u32 = 0x4_0000;
    if flags & !IS_SECURE != 0 {
        return Status::INVALID_PARAMETER;
    }
    let mut wanted = Section {
        handle: section,
        is_secure: (flags & IS_SECURE != 0) as u32,
        size,
        ..Section::default()
    };
    let status = control(operation::CREATE_SECTION, port, &mut wanted);
    if status.is_success() {
        unsafe {
            *id = wanted.id;
            if !actual.is_null() {
                *actual = wanted.size;
            }
        }
    }
    status
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDeletePortSection(port: u64, _flags: u32, id: u64) -> Status {
    short(operation::DELETE_SECTION, port, id)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCreateSectionView(
    port: u64,
    flags: u32,
    view: *mut Seen,
) -> Status {
    match flags {
        0 => unsafe { NtControlPort(operation::CREATE_VIEW, port, view as u64) },
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDeleteSectionView(port: u64, _flags: u32, base: u64) -> Status {
    short(operation::DELETE_VIEW, port, base)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcCreateResourceReserve(
    _port: u64,
    _flags: u32,
    _size: u64,
    _id: *mut u32,
) -> Status {
    Status::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDeleteResourceReserve(_port: u64, _flags: u32, _id: u32) -> Status {
    Status::NOT_SUPPORTED
}

// --- What there is to know ---

unsafe fn give(answer: &[u8], target: *mut u8, size: u32, needed: *mut u32) -> Status {
    unsafe {
        if !needed.is_null() {
            *needed = answer.len() as u32;
        }
        if (size as usize) < answer.len() {
            return Status::INFO_LENGTH_MISMATCH;
        }
        target.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
    }
    Status::SUCCESS
}

/// The identifier of the user of a process, whose handle it closes.
fn user_of(process: u64) -> Result<Vec<u8>, Status> {
    let user = crate::bridge::user_of(process);
    // SAFETY: nobody else has the handle.
    unsafe { NtClose(process) };
    user
}

const QUERY_LIMITED: u32 = 0x1000;

/// `AlpcBasicInformation`, `AlpcConnectedSIDInformation` and `AlpcServerSessionInformation`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcQueryInformation(
    port: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const OTHER_USER: u32 = 3;
    const OTHER_SESSION: u32 = 12;
    let mut known = Known::default();
    let status = control(operation::QUERY, port, &mut known);
    if !status.is_success() {
        return status;
    }
    if matches!(class, OTHER_USER | OTHER_SESSION) && known.other == 0 {
        return DISCONNECTED;
    }
    let answer = match class {
        BASIC => {
            let start = known.flags as u64 | (known.sequence as u64) << 32;
            let words = [start, known.context];
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        }
        OTHER_USER => {
            let mut process = 0;
            // SAFETY: with zeros it is one without a name.
            let mut attributes: ObjectAttributes = unsafe { core::mem::zeroed() };
            attributes.length = size_of::<ObjectAttributes>() as u32;
            let who = ClientId {
                process: known.other.into(),
                thread: 0,
            };
            let status = unsafe { NtOpenProcess(&mut process, QUERY_LIMITED, &attributes, &who) };
            match status.ok().and_then(|_| user_of(process)) {
                Ok(user) => user,
                Err(status) => return status,
            }
        }
        OTHER_SESSION => {
            let words = [SESSION, known.other];
            words.iter().flat_map(|word| word.to_le_bytes()).collect()
        }
        _ => return Status::INVALID_INFO_CLASS,
    };
    unsafe { give(&answer, target, size, needed) }
}

/// `AlpcMessageSidInformation`, `AlpcMessageTokenModifiedIdInformation` and
/// `AlpcMessageHandleInformation`, which gives a new handle each time.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcQueryInformationMessage(
    port: u64,
    message: *const Header,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const USER: u32 = 0;
    const MODIFIED: u32 = 1;
    const HANDLE: u32 = 3;
    // SAFETY: the caller guarantees it.
    let id = unsafe { (*message).id };
    match class {
        USER => {
            let mut process = 0;
            let from = ptr::null();
            let target_of = &raw mut process;
            let status =
                unsafe { open_sender(target_of, port, message, false, QUERY_LIMITED, from) };
            match status.ok().and_then(|_| user_of(process)) {
                Ok(user) => unsafe { give(&user, target, size, needed) },
                Err(status) => status,
            }
        }
        MODIFIED => {
            let mut known = MessageKnown {
                id,
                ..MessageKnown::default()
            };
            match control(operation::QUERY_MESSAGE, port, &mut known) {
                Status::SUCCESS => unsafe {
                    give(&known.modified.to_le_bytes(), target, size, needed)
                },
                status => status,
            }
        }
        HANDLE => {
            const SIZE: usize = size_of::<[u32; 5]>();
            if !needed.is_null() {
                unsafe { *needed = SIZE as u32 };
            }
            if (size as usize) < SIZE {
                return Status::INFO_LENGTH_MISMATCH;
            }
            let place = target.cast::<[u32; 5]>();
            let mut claim = Claim {
                id,
                index: unsafe { place.read_unaligned() }[0],
                ..Claim::default()
            };
            let status = control(operation::CLAIM, port, &mut claim);
            if status.is_success() {
                let Claim {
                    index,
                    flags,
                    handle,
                    kind,
                    access,
                    ..
                } = claim;
                unsafe { place.write_unaligned([index, flags, handle, kind, access]) };
            }
            status
        }
        _ => Status::INVALID_INFO_CLASS,
    }
}

/// `ALPC_PORT_COMPLETION_LIST_INFORMATION`
#[repr(C)]
#[derive(Clone, Copy)]
struct ListWanted {
    buffer: *mut List,
    size: u32,
    threads: u32,
    attributes: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcSetInformation(
    port: u64,
    class: u32,
    source: *const u8,
    size: u32,
) -> Status {
    const OPTIONS: u32 = 1;
    const COMPLETION_PORT: u32 = 2;
    const REGISTER_LIST: u32 = 6;
    const UNREGISTER_LIST: u32 = 7;
    const ADJUST_LIST: u32 = 8;
    const RUNDOWN_LIST: u32 = 10;
    let expected = match class {
        OPTIONS => size_of::<Options>(),
        COMPLETION_PORT => size_of::<Associate>(),
        REGISTER_LIST => size_of::<ListWanted>(),
        ADJUST_LIST => size_of::<u32>(),
        UNREGISTER_LIST | RUNDOWN_LIST => 0,
        _ => return Status::INVALID_INFO_CLASS,
    };
    if size as usize != expected {
        return Status::INFO_LENGTH_MISMATCH;
    }
    unsafe {
        match class {
            OPTIONS => {
                let mut options = known(source.cast()).unwrap_or_default();
                control(operation::SET_OPTIONS, port, &mut options)
            }
            COMPLETION_PORT => NtControlPort(operation::ASSOCIATE, port, source as u64),
            REGISTER_LIST => {
                let wanted = source.cast::<ListWanted>().read_unaligned();
                let (buffer, size) = (wanted.buffer, wanted.size);
                AlpcRegisterCompletionList(port, buffer, size, wanted.threads, wanted.attributes)
            }
            UNREGISTER_LIST => AlpcUnregisterCompletionList(port),
            ADJUST_LIST => {
                let count = source.cast::<u32>().read_unaligned();
                AlpcAdjustCompletionListConcurrencyCount(port, count)
            }
            _ => AlpcRundownCompletionList(port),
        }
    }
}

// --- Lists of messages that have arrived ---

/// In Windows the kernel leaves the messages in the memory that the program gives for it. Here
/// they are asked for when the program wants one, and only this is in that memory.
#[repr(C)]
pub struct List {
    magic: u64,
    port: u64,
    attributes: u32,
    threads: AtomicU32,
    /// Those that the program has not given back.
    taken: AtomicU32,
    last_id: AtomicU32,
    last_callback: AtomicU32,
}

const MAGIC: u64 = u64::from_le_bytes(*b"ListALPC");

/// What each port has.
static LISTS: crate::sync::Lock<Vec<(u64, usize)>> = crate::sync::Lock::new(Vec::new());

fn list_of(port: u64) -> Result<*mut List, Status> {
    let lists = LISTS.lock();
    let found = lists.iter().find(|one| one.0 == port);
    found
        .map(|one| one.1 as *mut List)
        .ok_or(Status::INVALID_PARAMETER)
}

/// The program is told of what arrives through its completion port.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcRegisterCompletionList(
    port: u64,
    buffer: *mut List,
    size: u32,
    _threads: u32,
    attributes: u32,
) -> Status {
    if buffer.is_null() || (size as usize) < size_of::<List>() {
        return Status::BUFFER_TOO_SMALL;
    }
    let mut known = Known::default();
    let status = control(operation::QUERY, port, &mut known);
    if !status.is_success() {
        return status;
    }
    let mut lists = LISTS.lock();
    if lists.iter().any(|one| one.0 == port) {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        buffer.write(List {
            magic: MAGIC,
            port,
            attributes,
            threads: AtomicU32::new(0),
            taken: AtomicU32::new(0),
            last_id: AtomicU32::new(0),
            last_callback: AtomicU32::new(0),
        })
    };
    lists.push((port, buffer as usize));
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcUnregisterCompletionList(port: u64) -> Status {
    match list_of(port) {
        Ok(list) => {
            LISTS.lock().retain(|one| one.0 != port);
            unsafe { (*list).magic = 0 };
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Nothing arrives at the list by itself, so there is nothing to wait for.
#[unsafe(no_mangle)]
pub extern "system" fn AlpcRundownCompletionList(port: u64) -> Status {
    list_of(port).map_or_else(|status| status, |_| Status::SUCCESS)
}

/// How many threads run at once is up to the completion port.
#[unsafe(no_mangle)]
pub extern "system" fn AlpcAdjustCompletionListConcurrencyCount(port: u64, _count: u32) -> Status {
    list_of(port).map_or_else(|status| status, |_| Status::SUCCESS)
}

unsafe fn valid<'a>(list: *const List) -> Option<&'a List> {
    // SAFETY: the caller guarantees that it can be read.
    unsafe { list.as_ref() }.filter(|list| list.magic == MAGIC)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcRegisterCompletionListWorkerThread(list: *const List) -> u8 {
    let list = unsafe { valid(list) };
    list.map(|list| list.threads.fetch_add(1, SeqCst)).is_some() as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcUnregisterCompletionListWorkerThread(list: *const List) -> u8 {
    let Some(list) = (unsafe { valid(list) }) else {
        return 0;
    };
    let less = |count: u32| count.checked_sub(1);
    list.threads.try_update(SeqCst, SeqCst, less).is_ok() as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcGetCompletionListLastMessageInformation(
    list: *const List,
    id: *mut u32,
    callback: *mut u32,
) {
    if let Some(list) = unsafe { valid(list) } {
        unsafe {
            *id = list.last_id.load(SeqCst);
            *callback = list.last_callback.load(SeqCst);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcGetOutstandingCompletionListMessageCount(
    list: *const List,
) -> u32 {
    unsafe { valid(list) }.map_or(0, |list| list.taken.load(SeqCst))
}

/// The attributes go before the message, in the same block.
fn room_before(list: &List) -> usize {
    match list.attributes {
        0 => 0,
        flags => (AlpcGetHeaderSize(flags) as usize).next_multiple_of(16),
    }
}

/// The next one that has arrived, or nothing. It does not wait.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcGetMessageFromCompletionList(
    list: *const List,
    attributes: *mut *mut u32,
) -> *mut Header {
    let Some(list) = (unsafe { valid(list) }) else {
        return ptr::null_mut();
    };
    let before = room_before(list);
    let mut room = 256_u64;
    loop {
        unsafe {
            let block = crate::heap::allocate(before + room as usize);
            if block.is_null() {
                return ptr::null_mut();
            }
            let message = block.add(before).cast::<Header>();
            let place = match before {
                0 => ptr::null_mut(),
                _ => block.cast::<u32>(),
            };
            if !place.is_null() {
                place.write(list.attributes);
                place.add(1).write(0);
            }
            let (now, nothing) = (0_i64, ptr::null());
            let status = NtAlpcSendWaitReceivePort(
                list.port,
                0,
                nothing,
                ptr::null(),
                message,
                &mut room,
                place,
                &now,
            );
            if status == Status::SUCCESS {
                list.taken.fetch_add(1, SeqCst);
                list.last_id.store((*message).id, SeqCst);
                list.last_callback.store((*message).view as u32, SeqCst);
                if !attributes.is_null() {
                    *attributes = place;
                }
                return message;
            }
            crate::heap::RtlFreeHeap(crate::heap::handle(), 0, block.cast());
            // It says how much it needs. Another thread may take that one meanwhile.
            if status != Status::BUFFER_TOO_SMALL {
                return ptr::null_mut();
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcFreeCompletionListMessage(
    list: *const List,
    message: *mut Header,
) {
    if let Some(list) = unsafe { valid(list) }
        && !message.is_null()
    {
        let block = message.cast::<u8>().wrapping_sub(room_before(list));
        // SAFETY: the caller guarantees that it is one of this list.
        unsafe { crate::heap::RtlFreeHeap(crate::heap::handle(), 0, block.cast()) };
        list.taken.fetch_sub(1, SeqCst);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AlpcGetCompletionListMessageAttributes(
    list: *const List,
    message: *mut Header,
) -> *mut u32 {
    match unsafe { valid(list) } {
        Some(list) if list.attributes != 0 => {
            message.cast::<u8>().wrapping_sub(room_before(list)).cast()
        }
        _ => ptr::null_mut(),
    }
}
