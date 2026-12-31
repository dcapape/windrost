//! Named objects that are opened without creating them, Internet addresses in written form and
//! other functions that only change the way of calling something that already exists.

use crate::syscalls::{NtCancelIoFileEx, NtOpenNamedObject, NtResetEvent};
use alloc::format;
use alloc::string::String;
use comun::nt::{IoStatus, ObjectAttributes, Status, object};
use core::net::{Ipv4Addr, Ipv6Addr};
use core::ptr;

macro_rules! open {
    ($($name:ident: $kind:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: *mut u64,
            access: u32,
            attributes: *const ObjectAttributes,
        ) -> Status {
            unsafe { NtOpenNamedObject(handle, access, attributes, $kind) }
        }
    )* };
}

open! {
    NtOpenEvent: object::EVENT;
    NtOpenMutant: object::MUTANT;
    NtOpenSemaphore: object::SEMAPHORE;
    NtOpenSection: object::SECTION;
    NtOpenTimer: object::TIMER;
    NtOpenJobObject: object::JOB;
    NtOpenIoCompletion: object::IO_COMPLETION;
}

/// Like `NtResetEvent`, without saying what state it was in.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtClearEvent(event: u64) -> Status {
    unsafe { NtResetEvent(event, ptr::null_mut()) }
}

/// What is pending in a file. Having nothing is not an error.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCancelIoFile(file: u64, io: *mut IoStatus) -> Status {
    match unsafe { NtCancelIoFileEx(file, ptr::null(), io) } {
        Status::NOT_FOUND => Status::SUCCESS,
        status => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFillMemory(target: *mut u8, size: usize, value: u8) {
    unsafe { target.write_bytes(value, size) };
}

/// A `SID` with its numbers as separate arguments.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeSidEx(
    sid: *mut u8,
    authority: *const [u8; 6],
    count: u8,
    n1: u32,
    n2: u32,
    n3: u32,
    n4: u32,
    n5: u32,
    n6: u32,
    n7: u32,
    n8: u32,
    n9: u32,
    n10: u32,
    n11: u32,
    n12: u32,
    n13: u32,
    n14: u32,
    n15: u32,
) -> Status {
    // Those that have not been passed are leftovers on the stack, and are not copied.
    let numbers = [
        n1, n2, n3, n4, n5, n6, n7, n8, n9, n10, n11, n12, n13, n14, n15,
    ];
    let Some(numbers) = numbers.get(..count as usize) else {
        return Status::INVALID_PARAMETER;
    };
    unsafe {
        sid.cast::<[u8; 2]>().write([1, count]);
        sid.add(2).cast::<[u8; 6]>().write(*authority);
        let target = sid.add(8).cast::<u32>();
        for (at, number) in numbers.iter().enumerate() {
            target.add(at).write_unaligned(*number);
        }
    }
    Status::SUCCESS
}

/// The same as `EtwTraceMessageVa`, with the pieces as arguments: they are on the stack, after the
/// four that go in registers.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn EtwTraceMessage(session: u64, flags: u32, who: u64, number: u16) -> u32 {
    core::arch::naked_asm!(
        "lea rax, [rsp + 0x28]",
        "sub rsp, 0x38",
        "mov [rsp + 0x20], rax",
        "call {list}",
        "add rsp, 0x38",
        "ret",
        list = sym crate::rest::EtwTraceMessageVa,
    )
}

/// An event of the old ones, as `TraceEvent` takes it. Programs do not call this one, and what else
/// can be done with it is not documented.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtTraceEvent(
    session: u64,
    _flags: u32,
    size: u32,
    event: *const u16,
) -> Status {
    /// Of `EVENT_TRACE_HEADER`.
    const HEADER: u32 = 48;
    if event.is_null() {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it, with the size.
    let is_event = size >= HEADER && u32::from(unsafe { event.read_unaligned() }) == size;
    if !is_event {
        return Status::NOT_SUPPORTED;
    }
    match unsafe { crate::more::EtwLogTraceEvent(session, event as u64) } {
        0 => Status::SUCCESS,
        6 => Status::INVALID_HANDLE,
        234 => Status::BUFFER_OVERFLOW,
        _ => Status::INVALID_PARAMETER,
    }
}

/// The only operation whose form is known without having to look inside Windows is creating the
/// identifier of an activity. The sessions are handled with the functions of `advapi32`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtTraceControl(
    code: u32,
    _given: *const u8,
    _given_size: u32,
    target: *mut [u8; 16],
    room: u32,
    written: *mut u32,
) -> Status {
    const CREATE_ACTIVITY: u32 = 12;
    if code != CREATE_ACTIVITY {
        return Status::NOT_SUPPORTED;
    }
    if target.is_null() || room != 16 {
        return Status::INVALID_PARAMETER;
    }
    let mut id = [0; 16];
    comun::random::fill(&mut id);
    // SAFETY: the caller guarantees it, with the size.
    unsafe {
        target.write_unaligned(id);
        if !written.is_null() {
            written.write(16);
        }
    }
    Status::SUCCESS
}

// --- Direcciones ---

/// `[dirección%ámbito]:puerto`, with whatever is needed.
fn show_ipv6(address: Ipv6Addr, scope: u32, port: u16) -> String {
    let scope = match scope {
        0 => String::new(),
        scope => format!("%{scope}"),
    };
    match port {
        0 => format!("{address}{scope}"),
        port => format!("[{address}{scope}]:{port}"),
    }
}

fn show_ipv4(address: Ipv4Addr, port: u16) -> String {
    match port {
        0 => format!("{address}"),
        port => format!("{address}:{port}"),
    }
}

/// Copies a text with its null. The size goes in and out through `size`, and includes it.
unsafe fn give<T: From<u8>>(text: &str, target: *mut T, size: *mut u32) -> Status {
    if size.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let room = size.replace(text.len() as u32 + 1);
        if target.is_null() || room as usize <= text.len() {
            return Status::INVALID_PARAMETER;
        }
        put(text, target);
    }
    Status::SUCCESS
}

/// Copies it without checking the space. Returns where the null ended up.
pub unsafe fn put<T: From<u8>>(text: &str, target: *mut T) -> *mut T {
    for (at, byte) in text.bytes().chain([0]).enumerate() {
        unsafe { target.add(at).write(byte.into()) };
    }
    target.wrapping_add(text.len())
}

macro_rules! addresses {
    ($($unit:ty: $ipv4:ident $ipv4_port:ident $ipv6:ident $ipv6_port:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv4(address: *const [u8; 4], target: *mut $unit) -> *mut $unit {
            unsafe { put(&show_ipv4(Ipv4Addr::from(*address), 0), target) }
        }

        /// The port is in network order.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv4_port(
            address: *const [u8; 4],
            port: u16,
            target: *mut $unit,
            size: *mut u32,
        ) -> Status {
            unsafe { give(&show_ipv4(Ipv4Addr::from(*address), port.swap_bytes()), target, size) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv6(address: *const [u8; 16], target: *mut $unit) -> *mut $unit {
            unsafe { put(&show_ipv6(Ipv6Addr::from(*address), 0, 0), target) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv6_port(
            address: *const [u8; 16],
            scope: u32,
            port: u16,
            target: *mut $unit,
            size: *mut u32,
        ) -> Status {
            unsafe {
                give(&show_ipv6(Ipv6Addr::from(*address), scope, port.swap_bytes()), target, size)
            }
        }
    )* };
}

addresses! {
    u8: RtlIpv4AddressToStringA RtlIpv4AddressToStringExA RtlIpv6AddressToStringA
        RtlIpv6AddressToStringExA;
    u16: RtlIpv4AddressToStringW RtlIpv4AddressToStringExW RtlIpv6AddressToStringW
        RtlIpv6AddressToStringExW;
}

// --- Manifests: there is no context other than that of the program itself ---

#[unsafe(no_mangle)]
pub extern "system" fn RtlActivateActivationContextUnsafeFast(frame: u64, _context: u64) -> u64 {
    frame
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeactivateActivationContextUnsafeFast(frame: u64) -> u64 {
    frame
}

/// Which context is set, and its options: the default one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryInformationActiveActivationContext(
    class: u32,
    target: *mut u64,
    size: usize,
    returned: *mut usize,
) -> Status {
    const BASIC: u32 = 1;
    const NEEDED: usize = 16;
    if class != BASIC {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !returned.is_null() {
            *returned = NEEDED;
        }
        if target.is_null() || size < NEEDED {
            return Status(0xC000_0023);
        }
        target.cast::<[u64; 2]>().write_unaligned([0; 2]);
    }
    Status::SUCCESS
}
