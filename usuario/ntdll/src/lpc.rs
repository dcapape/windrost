//! Ports: programs that send each other messages. LPC, and ALPC, which came later and does the same
//! with other functions.

use crate::rest::AlpcGetMessageAttribute;
use crate::syscalls::{NtControlPort, NtCreateExtra};
use comun::lpc::{Accept, Connect, Exchange, Header, Known, Piece, View, kind, operation};
use comun::nt::{ObjectAttributes, Status, UnicodeString, object};
use core::ptr;

const LARGEST: u32 = 0xFFFF;

fn control<T>(operation: u32, port: u64, place: &mut T) -> Status {
    // SAFETY: each operation has its structure, which is valid during the call.
    unsafe { NtControlPort(operation, port, &raw mut *place as u64) }
}

/// `PORT_VIEW`: part of a section of this program, and where it is in this one and in the other.
#[repr(C)]
pub struct PortView {
    length: u32,
    section: u64,
    offset: u32,
    size: u64,
    base: u64,
    other_base: u64,
}

/// `REMOTE_PORT_VIEW`: what the other one shows.
#[repr(C)]
pub struct RemoteView {
    length: u32,
    size: u64,
    base: u64,
}

unsafe fn view_of(view: *const PortView) -> Result<View, Status> {
    if view.is_null() {
        return Ok(View::default());
    }
    let view = unsafe { &*view };
    if view.length as usize != size_of::<PortView>() {
        return Err(Status::INVALID_PARAMETER);
    }
    Ok(View {
        section: view.section,
        offset: view.offset as u64,
        size: view.size,
        ..View::default()
    })
}

unsafe fn give_views(own: *mut PortView, other: *mut RemoteView, of_own: &View, of_other: &View) {
    unsafe {
        if !own.is_null() {
            (*own).size = of_own.size;
            (*own).base = of_own.base;
            (*own).other_base = of_own.other_base;
        }
        if !other.is_null() {
            (*other).size = of_other.size;
            (*other).base = of_other.base;
        }
    }
}

unsafe fn create(port: *mut u64, attributes: *const ObjectAttributes, largest: u32) -> Status {
    const EVERYTHING: u32 = 0x1F_0001;
    let data = largest.to_le_bytes();
    unsafe {
        let size = data.len() as u32;
        NtCreateExtra(
            port,
            EVERYTHING,
            attributes,
            object::PORT,
            data.as_ptr(),
            size,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreatePort(
    port: *mut u64,
    attributes: *const ObjectAttributes,
    _largest_connection: u32,
    largest: u32,
    _pool: *const u32,
) -> Status {
    if largest > LARGEST || (largest as usize) < Header::SIZE {
        return Status::INVALID_PARAMETER;
    }
    unsafe { create(port, attributes, largest) }
}

/// Who has to have a port, from an identifier. Those of people start in the same way.
unsafe fn server_of(sid: *const u8) -> Result<u32, Status> {
    const WRONG_SERVER: Status = Status(0xC000_02A0);
    const SYSTEM: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
    if sid.is_null() {
        return Ok(Connect::ANYONE);
    }
    if unsafe { sid.cast::<[u8; 12]>().read() } == SYSTEM {
        return Ok(Connect::SYSTEM);
    }
    let own = crate::bridge::own_user()?;
    // SAFETY: the caller guarantees that it is an identifier, which says how long it is.
    let wanted = unsafe { core::slice::from_raw_parts(sid, 8 + 4 * *sid.add(1) as usize) };
    match own == wanted {
        true => Ok(Connect::USER),
        false => Err(WRONG_SERVER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSecureConnectPort(
    port: *mut u64,
    name: *const UnicodeString,
    _quality: *const u8,
    own_view: *mut PortView,
    server: *const u8,
    other_view: *mut RemoteView,
    largest: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> Status {
    let has_data = !data.is_null() && !size.is_null();
    let length = if has_data { unsafe { *size } } else { 0 };
    let place = if has_data { data as u64 } else { 0 };
    unsafe {
        let (view, server) = match (view_of(own_view), server_of(server)) {
            (Ok(view), Ok(server)) => (view, server),
            (Err(status), _) | (_, Err(status)) => return status,
        };
        let mut wanted = Connect {
            name: name as u64,
            data: place,
            size: length,
            room: length,
            timeout: 0,
            view,
            other_view: View::default(),
            largest: 0,
            server,
            context: 0,
        };
        let status = NtControlPort(operation::CONNECT, port as u64, &raw mut wanted as u64);
        if has_data {
            *size = wanted.size.min(length);
        }
        if status.is_success() {
            give_views(own_view, other_view, &wanted.view, &wanted.other_view);
            if !largest.is_null() {
                *largest = wanted.largest;
            }
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtConnectPort(
    port: *mut u64,
    name: *const UnicodeString,
    quality: *const u8,
    own_view: *mut PortView,
    other_view: *mut RemoteView,
    largest: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> Status {
    unsafe {
        NtSecureConnectPort(
            port,
            name,
            quality,
            own_view,
            ptr::null(),
            other_view,
            largest,
            data,
            size,
        )
    }
}

unsafe fn accept(
    port: *mut u64,
    context: u64,
    request: *const Header,
    accepts: bool,
    view: View,
    largest: u32,
    is_complete: bool,
) -> (Status, Accept) {
    // SAFETY: the caller guarantees it.
    let header = unsafe { &*request };
    let mut answer = Accept {
        id: header.id,
        is_accepted: accepts as u8,
        is_complete: is_complete as u8,
        fill: 0,
        context,
        data: request.wrapping_add(1) as u64,
        size: header.data as u32,
        largest,
        view,
        other_view: View::default(),
    };
    let status = control(operation::ACCEPT, port as u64, &mut answer);
    (status, answer)
}

/// What the message says after its header is what the client gets.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAcceptConnectPort(
    port: *mut u64,
    context: u64,
    request: *const Header,
    accepts: u8,
    own_view: *mut PortView,
    other_view: *mut RemoteView,
) -> Status {
    unsafe {
        let view = match view_of(own_view) {
            Ok(view) => view,
            Err(status) => return status,
        };
        let accepts = accepts != 0;
        let (status, answer) = accept(port, context, request, accepts, view, 0, false);
        if status.is_success() && accepts {
            give_views(own_view, other_view, &answer.view, &answer.other_view);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCompleteConnectPort(port: u64) -> Status {
    // SAFETY: it uses no memory.
    unsafe { NtControlPort(operation::COMPLETE, port, 0) }
}

/// The messages have the size that the port says, so they fit.
fn exchange(flags: u32, sent: *const Header, received: *mut Header) -> Exchange {
    Exchange {
        flags,
        room: LARGEST,
        sent: sent as u64,
        received: received as u64,
        ..Exchange::default()
    }
}

/// Waits only for requests to connect.
#[unsafe(no_mangle)]
pub extern "system" fn NtListenPort(port: u64, message: *mut Header) -> Status {
    loop {
        let mut wanted = exchange(Exchange::RECEIVE, ptr::null(), message);
        let status = control(operation::EXCHANGE, port, &mut wanted);
        // SAFETY: the kernel has just written it.
        let is_it = || unsafe { (*message).kind } & kind::MASK == kind::CONNECTION;
        if status != Status::SUCCESS || is_it() {
            return status;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRequestPort(port: u64, message: *const Header) -> Status {
    let mut wanted = exchange(Exchange::DATAGRAM, message, ptr::null_mut());
    control(operation::EXCHANGE, port, &mut wanted)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRequestWaitReplyPort(
    port: u64,
    message: *const Header,
    answer: *mut Header,
) -> Status {
    let mut wanted = exchange(Exchange::REQUEST, message, answer);
    control(operation::EXCHANGE, port, &mut wanted)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtReplyPort(port: u64, answer: *const Header) -> Status {
    let mut wanted = exchange(Exchange::REPLY, answer, ptr::null_mut());
    control(operation::EXCHANGE, port, &mut wanted)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtReplyWaitReceivePortEx(
    port: u64,
    context: *mut u64,
    answer: *const Header,
    message: *mut Header,
    timeout: *const i64,
) -> Status {
    let flags = Exchange::REPLY | Exchange::RECEIVE;
    let mut wanted = exchange(flags, answer, message);
    wanted.timeout = timeout as u64;
    let status = control(operation::EXCHANGE, port, &mut wanted);
    if status == Status::SUCCESS && !context.is_null() {
        unsafe { *context = wanted.context };
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtReplyWaitReceivePort(
    port: u64,
    context: *mut u64,
    answer: *const Header,
    message: *mut Header,
) -> Status {
    unsafe { NtReplyWaitReceivePortEx(port, context, answer, message, ptr::null()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtImpersonateClientOfPort(
    port: u64,
    message: *const Header,
) -> Status {
    unsafe { NtControlPort(operation::IMPERSONATE, port, (*message).id as u64) }
}

/// This thread will tell the port when it ends.
#[unsafe(no_mangle)]
pub extern "system" fn NtRegisterThreadTerminatePort(port: u64) -> Status {
    // SAFETY: it uses no memory.
    unsafe { NtControlPort(operation::TELL_END, port, 0) }
}

unsafe fn copy_piece(
    port: u64,
    message: *const Header,
    index: u32,
    own: u64,
    size: u64,
    copied: *mut u64,
    is_write: bool,
) -> Status {
    let mut piece = Piece {
        // SAFETY: the caller guarantees it.
        id: unsafe { (*message).id },
        is_write: is_write as u32,
        index,
        fill: 0,
        own,
        size,
    };
    let status = control(operation::COPY, port, &mut piece);
    if !copied.is_null() {
        unsafe { *copied = if status.is_success() { piece.size } else { 0 } };
    }
    status
}

/// Memory of whoever sent the message, which says in it which pieces can be touched.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtReadRequestData(
    port: u64,
    message: *const Header,
    index: u32,
    target: *mut u8,
    size: u64,
    copied: *mut u64,
) -> Status {
    unsafe { copy_piece(port, message, index, target as u64, size, copied, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWriteRequestData(
    port: u64,
    message: *const Header,
    index: u32,
    source: *const u8,
    size: u64,
    copied: *mut u64,
) -> Status {
    unsafe { copy_piece(port, message, index, source as u64, size, copied, true) }
}

// --- ALPC ---

/// `ALPC_PORT_ATTRIBUTES`, up to what is used.
#[repr(C)]
pub struct PortAttributes {
    flags: u32,
    quality: [u32; 3],
    largest: u64,
}

const REPLY_MESSAGE: u32 = 1;
const RELEASE_MESSAGE: u32 = 0x1_0000;
const SYNC_REQUEST: u32 = 0x2_0000;
/// Of what can travel with a message, only this can be asked for: who it is for.
const CONTEXT_ATTRIBUTE: u32 = 0x2000_0000;

unsafe fn largest_of(attributes: *const PortAttributes) -> u32 {
    match attributes.is_null() {
        true => LARGEST,
        // SAFETY: the caller guarantees it.
        false => match unsafe { (*attributes).largest } {
            0 => LARGEST,
            largest => largest.min(LARGEST as u64) as u32,
        },
    }
}

/// Sections and handles do not travel in the attributes.
unsafe fn carries_more(attributes: *const u32) -> bool {
    !attributes.is_null() && unsafe { *attributes.add(1) } & !CONTEXT_ATTRIBUTE != 0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcCreatePort(
    port: *mut u64,
    attributes: *const ObjectAttributes,
    options: *const PortAttributes,
) -> Status {
    unsafe { create(port, attributes, largest_of(options)) }
}

/// It always waits for the answer, which is only certain to be what is wanted if it is asked for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcConnectPort(
    port: *mut u64,
    name: *const UnicodeString,
    _attributes: *const ObjectAttributes,
    _options: *const PortAttributes,
    flags: u32,
    server: *const u8,
    message: *mut Header,
    room: *mut u64,
    sent_attributes: *mut u32,
    received_attributes: *mut u32,
    timeout: *const i64,
) -> Status {
    unsafe {
        if flags & SYNC_REQUEST == 0 || carries_more(sent_attributes) {
            return Status::NOT_SUPPORTED;
        }
        let server = match server_of(server) {
            Ok(server) => server,
            Err(status) => return status,
        };
        let has_message = !message.is_null();
        let size = if has_message { (*message).data } else { 0 };
        let whole = match (has_message, room.is_null()) {
            (false, _) => Header::SIZE as u64,
            (true, true) => size as u64 + Header::SIZE as u64,
            (true, false) => *room,
        };
        if whole < size as u64 + Header::SIZE as u64 {
            return Status::BUFFER_TOO_SMALL;
        }
        let most = (whole - Header::SIZE as u64).min(LARGEST as u64) as u32;
        let mut wanted = Connect {
            name: name as u64,
            data: message.wrapping_add(1) as u64,
            size: size as u32,
            room: most,
            timeout: timeout as u64,
            view: View::default(),
            other_view: View::default(),
            largest: 0,
            server,
            context: 0,
        };
        let status = NtControlPort(operation::CONNECT, port as u64, &raw mut wanted as u64);
        if has_message && status == Status::SUCCESS {
            (*message).data = wanted.size.min(most) as u16;
            (*message).total = (*message).data + Header::SIZE as u16;
            if !room.is_null() {
                *room = (*message).total as u64;
            }
        }
        if !received_attributes.is_null() {
            *received_attributes.add(1) = 0;
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcAcceptConnectPort(
    port: *mut u64,
    _listener: u64,
    _flags: u32,
    _attributes: *const ObjectAttributes,
    options: *const PortAttributes,
    context: u64,
    request: *const Header,
    sent_attributes: *const u32,
    accepts: u8,
) -> Status {
    unsafe {
        if carries_more(sent_attributes) {
            return Status::NOT_SUPPORTED;
        }
        let largest = if options.is_null() {
            0
        } else {
            largest_of(options)
        };
        let nothing = View::default();
        accept(port, context, request, accepts != 0, nothing, largest, true).0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtAlpcDisconnectPort(port: u64, _flags: u32) -> Status {
    // SAFETY: it uses no memory.
    unsafe { NtControlPort(operation::DISCONNECT, port, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcImpersonateClientOfPort(
    port: u64,
    message: *const Header,
    _flags: u64,
) -> Status {
    unsafe { NtImpersonateClientOfPort(port, message) }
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
    #[repr(C)]
    struct Context {
        port: u64,
        message: u64,
        sequence: u32,
        id: u32,
        callback: u32,
    }
    unsafe {
        if carries_more(sent_attributes) {
            return Status::NOT_SUPPORTED;
        }
        if flags & SYNC_REQUEST != 0 && (sent.is_null() || received.is_null()) {
            return Status::INVALID_PARAMETER;
        }
        let mut wanted = Exchange {
            room: if room.is_null() {
                LARGEST
            } else {
                (*room).min(LARGEST as u64) as u32
            },
            sent: sent as u64,
            received: received as u64,
            timeout: timeout as u64,
            ..Exchange::default()
        };
        if !sent.is_null() {
            // The answer to a message has its number.
            wanted.flags = if flags & REPLY_MESSAGE != 0 || (*sent).id != 0 {
                Exchange::REPLY
            } else if flags & SYNC_REQUEST != 0 {
                Exchange::REQUEST
            } else if flags & RELEASE_MESSAGE != 0 {
                Exchange::DATAGRAM
            } else {
                Exchange::ASYNC
            };
        }
        if !received.is_null() && flags & SYNC_REQUEST == 0 {
            wanted.flags |= Exchange::RECEIVE;
        }
        if wanted.flags == 0 {
            return Status::INVALID_PARAMETER;
        }
        let status = control(operation::EXCHANGE, port, &mut wanted);
        if received.is_null() {
            return status;
        }
        if !room.is_null() && matches!(status, Status::SUCCESS | Status::BUFFER_TOO_SMALL) {
            *room = wanted.room as u64;
        }
        if !received_attributes.is_null() {
            let place = AlpcGetMessageAttribute(received_attributes, CONTEXT_ATTRIBUTE);
            *received_attributes.add(1) = 0;
            if status == Status::SUCCESS && !place.is_null() {
                *received_attributes.add(1) = CONTEXT_ATTRIBUTE;
                place.cast::<Context>().write(Context {
                    port: wanted.context,
                    message: 0,
                    sequence: wanted.sequence,
                    id: (*received).id,
                    callback: 0,
                });
            }
        }
        status
    }
}

/// `AlpcBasicInformation`: its options, how many messages have gone through it and its context.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlpcQueryInformation(
    port: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    let mut known = Known::default();
    let status = control(operation::QUERY, port, &mut known);
    if !status.is_success() {
        return status;
    }
    if class != BASIC {
        return Status::INVALID_INFO_CLASS;
    }
    let answer = [(known.sequence as u64) << 32, known.context];
    unsafe {
        if !needed.is_null() {
            *needed = size_of_val(&answer) as u32;
        }
        if (size as usize) < size_of_val(&answer) {
            return Status::INFO_LENGTH_MISMATCH;
        }
        target.cast::<[u64; 2]>().write_unaligned(answer);
    }
    Status::SUCCESS
}

// --- What is prepared for `csrss` ---

/// `CSR_CAPTURE_BUFFER`: copies of what a message points to, and which of its pointers they are.
#[repr(C)]
pub struct CaptureBuffer {
    size: u32,
    previous: u64,
    count: u32,
    end: u64,
}

fn whole_unit(size: u32) -> u32 {
    size.next_multiple_of(4)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrAllocateCaptureBuffer(
    pointers: u32,
    size: u32,
) -> *mut CaptureBuffer {
    const HEADER: usize = size_of::<CaptureBuffer>();
    let list = pointers as usize * 8;
    // Each piece may need up to a whole unit more.
    let whole = HEADER + list + size as usize + pointers as usize * 4;
    let Ok(whole) = u32::try_from(whole.next_multiple_of(8)) else {
        return ptr::null_mut();
    };
    let buffer = crate::heap::allocate(whole as usize).cast::<CaptureBuffer>();
    if !buffer.is_null() {
        unsafe {
            buffer.cast::<u8>().write_bytes(0, whole as usize);
            (*buffer).size = whole;
            (*buffer).end = buffer as u64 + (HEADER + list) as u64;
        }
    }
    buffer
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrFreeCaptureBuffer(buffer: *mut CaptureBuffer) {
    unsafe { crate::heap::RtlFreeHeap(crate::heap::handle(), 0, buffer.cast()) };
}

/// Where there is room for a piece. Without a size, the pointer is zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrAllocateMessagePointer(
    buffer: *mut CaptureBuffer,
    size: u32,
    pointer: *mut u64,
) -> u32 {
    unsafe {
        let list = buffer.add(1).cast::<u64>();
        let place = list.add((*buffer).count as usize);
        (*buffer).count += 1;
        if size == 0 {
            (*pointer, *place) = (0, 0);
            return 0;
        }
        let size = whole_unit(size);
        *pointer = (*buffer).end;
        *place = pointer as u64;
        (*buffer).end += size as u64;
        size
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrCaptureMessageBuffer(
    buffer: *mut CaptureBuffer,
    source: *const u8,
    size: u32,
    pointer: *mut u64,
) {
    unsafe {
        CsrAllocateMessagePointer(buffer, size, pointer);
        if !source.is_null() && size != 0 {
            (*pointer as *mut u8).copy_from_nonoverlapping(source, size as usize);
        }
    }
}

/// A `STRING`, with a zero after it if there is room.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrCaptureMessageString(
    buffer: *mut CaptureBuffer,
    text: *const u8,
    length: u32,
    room: u32,
    target: *mut UnicodeString,
) {
    unsafe {
        let mut pointer = 0;
        let length = if text.is_null() { 0 } else { length.min(room) };
        CsrAllocateMessagePointer(buffer, room, &mut pointer);
        (*target).length = length as u16;
        (*target).maximum_length = room as u16;
        (*target).buffer = pointer as *mut u16;
        // What was noted down was the pointer of here.
        if pointer != 0 {
            let list = buffer.add(1).cast::<u64>();
            let place = list.add((*buffer).count as usize - 1);
            *place = &raw mut (*target).buffer as u64;
            let copy = pointer as *mut u8;
            copy.copy_from_nonoverlapping(text, length as usize);
            if length < room {
                copy.add(length as usize).write(0);
            }
        }
    }
}

/// Milliseconds as an interval of NT. Forever is no interval.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrCaptureTimeout(ms: u32, target: *mut i64) -> *mut i64 {
    const UNITS_PER_MS: i64 = 10_000;
    if ms == u32::MAX {
        return ptr::null_mut();
    }
    unsafe { *target = -(ms as i64 * UNITS_PER_MS) };
    target
}
