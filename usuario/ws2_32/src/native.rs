//! Lo que se usa de `ntdll.dll`.

use comun::nt::{Endpoint, NetworkInformation, SocketInformation, Status};

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn RtlGetLastWin32Error() -> u32;
    pub fn RtlSetLastWin32Error(error: u32);
    pub fn NtClose(handle: u64) -> Status;
    pub fn NtDelayExecution(alertable: u8, interval: *const i64) -> Status;
    pub fn NtQuerySystemTime(time: *mut i64) -> Status;

    pub fn NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64) -> Status;
    pub fn NtCreateSocket(socket: *mut u64, kind: u32, inherit: u32) -> Status;
    pub fn NtBindSocket(socket: u64, port: u16) -> Status;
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
        from: *mut Endpoint,
        received: *mut u32,
        timeout: *const i64,
    ) -> Status;
    pub fn NtFinishSocket(socket: u64) -> Status;
    pub fn NtQuerySocket(socket: u64, information: *mut SocketInformation) -> Status;
}

/// Plazo relativo para las llamadas del núcleo, que cuentan en unidades de 100 ns.
pub fn milliseconds(count: u32) -> i64 {
    -(count as i64 * 10_000)
}
