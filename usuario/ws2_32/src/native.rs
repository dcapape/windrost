//! What is used from `ntdll.dll` and `kernel32.dll`.

pub use comun::nt::CompletionPacket;
use comun::nt::{
    AfdPollInfo, Arrival, ClientId, Endpoint, IoStatus, NetworkInformation, ObjectAttributes,
    SocketInformation, SocketRequest, Status, Teb,
};
use core::arch::asm;
use core::ffi::c_char;
use core::mem::offset_of;

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn RtlGetLastWin32Error() -> u32;
    pub fn RtlSetLastWin32Error(error: u32);
    pub fn NtClose(handle: u64) -> Status;
    pub fn NtDuplicateObject(
        process: u64,
        source: u64,
        target_process: u64,
        target: *mut u64,
        access: u32,
        attributes: u32,
        options: u32,
    ) -> Status;
    pub fn NtOpenProcess(
        process: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        who: *const ClientId,
    ) -> Status;
    pub fn NtDelayExecution(alertable: u8, interval: *const i64) -> Status;
    pub fn NtQuerySystemTime(time: *mut i64) -> Status;

    pub fn NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64) -> Status;
    pub fn NtCreateSocket(socket: *mut u64, kind: u32, inherit: u32) -> Status;
    pub fn NtBindSocket(socket: u64, local: *const Endpoint) -> Status;
    pub fn NtConnectSocket(socket: u64, to: *const Endpoint, timeout: *const i64) -> Status;
    pub fn NtSendSocket(
        socket: u64,
        data: *const u8,
        size: u32,
        to: *const Endpoint,
        sent: *mut u32,
        timeout: *const i64,
    ) -> Status;
    pub fn NtReceiveSocket(
        socket: u64,
        data: *mut u8,
        size: u32,
        options: u32,
        from: *mut Arrival,
        received: *mut u32,
        timeout: *const i64,
    ) -> Status;
    pub fn NtFinishSocket(socket: u64) -> Status;
    pub fn NtQuerySocket(socket: u64, information: *mut SocketInformation) -> Status;
    pub fn NtSetSocket(socket: u64, option: u32, value: u64) -> Status;
    pub fn NtListenSocket(socket: u64, most: u32) -> Status;
    pub fn NtAcceptSocket(
        socket: u64,
        accepted: *mut u64,
        inherit: u32,
        peer: *mut Endpoint,
        timeout: *const i64,
    ) -> Status;
    pub fn NtStartSocket(
        socket: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        kind: u32,
        request: *const SocketRequest,
    ) -> Status;

    pub fn NtCreateFile(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        allocation: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: *const u8,
        extended_length: u32,
    ) -> Status;
    pub fn NtDeviceIoControlFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        code: u32,
        input: *const AfdPollInfo,
        input_size: u32,
        output: *mut AfdPollInfo,
        output_size: u32,
    ) -> Status;
    pub fn NtCancelIoFileEx(file: u64, operation: *const IoStatus, io: *mut IoStatus) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn CreateEventW(security: u64, manual: i32, signaled: i32, name: u64) -> u64;
    pub fn CreateIoCompletionPort(file: u64, port: u64, key: u64, threads: u32) -> u64;
    pub fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    pub fn GetOverlappedResult(
        file: u64,
        operation: *const IoStatus,
        done: *mut u32,
        wait: i32,
    ) -> i32;
    pub fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    pub fn MiosAskNames(
        question: *const u8,
        length: usize,
        target: *mut u8,
        room: usize,
        size: *mut usize,
    ) -> i32;
    pub fn LocalFree(block: *mut u8) -> *mut u8;
    pub fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    pub fn GetQueuedCompletionStatusEx(
        port: u64,
        packets: *mut CompletionPacket,
        count: u32,
        removed: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
    pub fn LoadLibraryA(name: *const c_char) -> u64;
    pub fn ResetEvent(event: u64) -> i32;
    pub fn SetEvent(event: u64) -> i32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsGetValue(index: u32) -> u64;
    pub fn TlsSetValue(index: u32, value: u64) -> i32;
    pub fn WaitForMultipleObjectsEx(
        count: u32,
        handles: *const u64,
        all: i32,
        ms: u32,
        alertable: i32,
    ) -> u32;
}

/// Relative timeout for the kernel calls, which count in units of 100 ns.
pub fn milliseconds(count: u32) -> i64 {
    -(count as i64 * 10_000)
}

/// Handle of this process.
pub fn process_id() -> u32 {
    let id: u64;
    // SAFETY: GS always points to the thread environment block.
    unsafe {
        asm!("mov {}, gs:[{}]", out(reg) id, const offset_of!(Teb, process_id),
            options(nostack, readonly, preserves_flags));
    }
    id as u32
}
