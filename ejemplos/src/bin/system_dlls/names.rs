//! `rpcrt4`: the identifiers and the texts of the addresses. `wsock32`: the old sockets.

use crate::{check, read, wide};
use std::ffi::CStr;
use std::ptr::{null, null_mut};

#[link(name = "rpcrt4", kind = "raw-dylib")]
unsafe extern "system" {
    fn UuidCreate(target: *mut [u8; 16]) -> i32;
    fn UuidToStringW(id: *const [u8; 16], target: *mut *mut u16) -> i32;
    fn UuidFromStringW(text: *const u16, target: *mut [u8; 16]) -> i32;
    fn UuidCompare(one: *const [u8; 16], other: *const [u8; 16], status: *mut i32) -> i32;
    fn RpcStringFreeW(text: *mut *mut u16) -> i32;
    fn RpcStringBindingComposeW(
        id: *const u16,
        protocol: *const u16,
        machine: *const u16,
        endpoint: *const u16,
        options: *const u16,
        target: *mut *mut u16,
    ) -> i32;
    fn RpcStringBindingParseW(
        text: *const u16,
        id: *mut *mut u16,
        protocol: *mut *mut u16,
        machine: *mut *mut u16,
        endpoint: *mut *mut u16,
        options: *mut *mut u16,
    ) -> i32;
    fn RpcBindingFromStringBindingW(text: *const u16, target: *mut u64) -> i32;
    fn RpcBindingFree(handle: *mut u64) -> i32;
}

#[link(name = "wsock32", kind = "raw-dylib")]
unsafe extern "system" {
    /// The only one that `ws2_32` does not have, which the standard library uses.
    fn WSARecvEx(socket: u64, data: *mut u8, size: i32, flags: *mut i32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> u64;
    /// A name, or a number.
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
}

type Startup = unsafe extern "system" fn(u16, *mut [u8; 512]) -> i32;
type Simple = unsafe extern "system" fn() -> i32;
type Order = unsafe extern "system" fn(u16) -> u16;
type Address = unsafe extern "system" fn(*const u8) -> u32;
type Open = unsafe extern "system" fn(i32, i32, i32) -> u64;
type Close = unsafe extern "system" fn(u64) -> i32;
type Set = unsafe extern "system" fn(u64, i32, i32, *const i32, i32) -> i32;
type Get = unsafe extern "system" fn(u64, i32, i32, *mut i32, *mut i32) -> i32;

/// The functions of `wsock32` itself: the linker would take those of `ws2_32`. It ends the program
/// if one is missing, or if its number is not the one of Windows.
unsafe fn old<T>(name: &CStr, number: usize) -> T {
    unsafe {
        let library = GetModuleHandleW(wide("wsock32.dll").as_ptr());
        let found = GetProcAddress(library, name.as_ptr().cast());
        let numbered = GetProcAddress(library, number as *const u8);
        assert!(found != 0 && found == numbered, "{name:?}");
        std::mem::transmute_copy(&found)
    }
}

pub unsafe fn run() {
    unsafe {
        identifiers();
        bindings();
        sockets();
    }
}

unsafe fn identifiers() {
    const BAD_TEXT: i32 = 1705;
    unsafe {
        let (mut one, mut other) = ([0; 16], [0; 16]);
        let made = (UuidCreate(&mut one), UuidCreate(&mut other));
        check("identificadores", made, (0, 0));
        check("distintos", one == other, false);
        check("al azar", (one[7] >> 4, one[8] >> 6), (4, 2));
        let mut text = null_mut();
        UuidToStringW(&one, &mut text);
        check("como texto", read(text).len(), 36);
        let mut again = [0; 16];
        let status = UuidFromStringW(text, &mut again);
        check("y de vuelta", (status, again), (0, one));
        RpcStringFreeW(&mut text);
        check("soltado", text.is_null(), true);
        let known = wide("00000001-0203-0405-0607-08090a0b0c0d");
        UuidFromStringW(known.as_ptr(), &mut again);
        let bytes = [1, 0, 0, 0, 3, 2, 5, 4, 6, 7, 8, 9, 10, 11, 12, 13];
        check("uno conocido", again, bytes);
        let status = UuidFromStringW(wide("no lo es").as_ptr(), &mut again);
        check("uno que no lo es", status, BAD_TEXT);
        check("orden", UuidCompare(&[0; 16], &bytes, &mut 0), -1);
    }
}

unsafe fn bindings() {
    unsafe {
        let mut text = null_mut();
        let status = RpcStringBindingComposeW(
            null(),
            wide("ncacn_ip_tcp").as_ptr(),
            wide("servidor").as_ptr(),
            wide("135").as_ptr(),
            null(),
            &mut text,
        );
        let expected = (0, "ncacn_ip_tcp:servidor[135]".to_string());
        check("dirección RPC", (status, read(text)), expected);
        let mut parts = [null_mut(); 3];
        let [protocol, machine, endpoint] = &mut parts;
        RpcStringBindingParseW(text, null_mut(), protocol, machine, endpoint, null_mut());
        let read = parts.map(|part| read(part));
        check(
            "sus partes",
            read,
            ["ncacn_ip_tcp", "servidor", "135"].map(String::from),
        );
        for part in &mut parts {
            RpcStringFreeW(part);
        }
        let mut handle = 0;
        let status = RpcBindingFromStringBindingW(text, &mut handle);
        check("preparada", (status, handle != 0), (0, true));
        check("soltada", (RpcBindingFree(&mut handle), handle), (0, 0));
        RpcStringFreeW(&mut text);
    }
}

unsafe fn sockets() {
    const INTERNET: i32 = 2;
    const DATAGRAMS: i32 = 2;
    /// `IP_TTL`, which here is another number than in `ws2_32`.
    const LIFE: i32 = 7;
    const NOT_A_SOCKET: i32 = 10038;
    unsafe {
        let start: Startup = old(c"WSAStartup", 115);
        let end: Simple = old(c"WSACleanup", 116);
        let last_error: Simple = old(c"WSAGetLastError", 111);
        let htons: Order = old(c"htons", 9);
        let inet_addr: Address = old(c"inet_addr", 10);
        let socket: Open = old(c"socket", 23);
        let closesocket: Close = old(c"closesocket", 3);
        let setsockopt: Set = old(c"setsockopt", 21);
        let getsockopt: Get = old(c"getsockopt", 7);
        check("Winsock 1.1", start(0x101, &mut [0; 512]), 0);
        check("orden de la red", htons(0x1234), 0x3412);
        let address = inet_addr(c"127.0.0.1".as_ptr().cast());
        check("dirección", address, 0x0100_007F);
        let own = socket(INTERNET, DATAGRAMS, 0);
        let set = setsockopt(own, 0, LIFE, &33, 4);
        let (mut value, mut size) = (0, 4);
        let get = getsockopt(own, 0, LIFE, &mut value, &mut size);
        check("vida de los paquetes", (set, get, value), (0, 0, 33));
        check("cerrado", closesocket(own), 0);
        let status = (closesocket(own), last_error());
        check("ya cerrado", status, (-1, NOT_A_SOCKET));
        let status = (WSARecvEx(own, null_mut(), 0, &mut 0), last_error());
        check("leer de uno cerrado", status, (-1, NOT_A_SOCKET));
        end();
    }
}
