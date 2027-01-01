//! What confined programs reach in a public network and in a private one. The names are asked for by
//! `services.exe`, and they get them with any capability of the network.

use crate::{check, wide};
use std::ffi::c_void;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::Duration;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn InitializeProcThreadAttributeList(
        list: *mut u64,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut u64,
        flags: u32,
        what: usize,
        value: *const c_void,
        size: usize,
        previous: *mut c_void,
        returned: *mut usize,
    ) -> i32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process: *const c_void,
        thread: *const c_void,
        inherit: i32,
        flags: u32,
        variables: *const c_void,
        folder: *const u16,
        startup: *const u64,
        started: *mut [u64; 3],
    ) -> i32;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

#[link(name = "dnsapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DnsQuery_W(
        name: *const u16,
        kind: u16,
        options: u32,
        servers: *const c_void,
        records: *mut *mut c_void,
        reserved: *mut c_void,
    ) -> u32;
}

/// An identifier like those of the packages.
const PACKAGE: [u32; 10] = [0x801, 0xF00_0000, 2, 11, 12, 13, 14, 15, 16, 17];
const INTERNET: u32 = 1;
const INTERNET_SERVER: u32 = 2;
const PRIVATE_NETWORK: u32 = 3;

// What a confined program says, in the code with which it ends.
const HAS_NAMES: u32 = 1;
/// Going to the router is not forbidden, whether it answers or not.
const REACHES_ROUTER: u32 = 2;
const REACHES_INTERNET: u32 = 4;
/// There are no names, with the errors of Windows.
const LACKS_NAMES: u32 = 8;
/// It has ended by itself, and not for another reason.
const DONE: u32 = 0x40;

const NAME: &str = "example.org:443";

/// What the program that `inside` opens does. `internet`: an address of a server.
pub fn child(internet: &str) -> u32 {
    const FORBIDDEN: i32 = 10013;
    let goes = |to: SocketAddr| {
        let outcome = TcpStream::connect_timeout(&to, Duration::from_secs(5));
        outcome.err().and_then(|error| error.raw_os_error()) != Some(FORBIDDEN)
    };
    let mut found = DONE;
    const HOST_NOT_FOUND: i32 = 11001;
    const ACCESS_DENIED: u32 = 5;
    let outcome = NAME.to_socket_addrs().map(|all| all.count() > 0);
    let outcome = outcome.map_err(|error| error.raw_os_error());
    let name = wide("example.org");
    let mut records = null_mut();
    // SAFETY: the text ends in a null, and what it gives is freed when this ends.
    let status = unsafe { DnsQuery_W(name.as_ptr(), 1, 0, null(), &mut records, null_mut()) };
    found |= match (outcome, status) {
        (Ok(true), 0) => HAS_NAMES,
        (Err(Some(HOST_NOT_FOUND)), ACCESS_DENIED) => LACKS_NAMES,
        _ => 0,
    };
    if goes((Ipv4Addr::new(10, 0, 2, 2), 9).into()) {
        found |= REACHES_ROUTER;
    }
    if internet.parse().is_ok_and(goes) {
        found |= REACHES_INTERNET;
    }
    found
}

/// Opens this program confined, and returns what it says.
fn inside(capabilities: &[u32], internet: SocketAddr) -> u32 {
    const EXTENDED: u32 = 0x8_0000;
    const CONFINEMENT: usize = 0x2_0009;
    const ENABLED: u64 = 4;
    let own: Vec<[u32; 4]> = capabilities
        .iter()
        .map(|&one| [0x201, 0xF00_0000, 3, one])
        .collect();
    let own: Vec<[u64; 2]> = own
        .iter()
        .map(|one| [one.as_ptr() as u64, ENABLED])
        .collect();
    let wanted = [
        PACKAGE.as_ptr() as u64,
        own.as_ptr() as u64,
        own.len() as u64,
    ];
    let program = std::env::current_exe().unwrap();
    let mut line = wide(&format!("network_settings.exe confined {internet}"));
    let mut list = [0_u64; 16];
    let mut size = size_of_val(&list);
    let mut started = [0_u64; 3];
    let mut code = 0;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        InitializeProcThreadAttributeList(list.as_mut_ptr(), 1, 0, &mut size);
        let value = wanted.as_ptr().cast();
        let (none, nothing) = (null_mut(), null_mut());
        UpdateProcThreadAttribute(list.as_mut_ptr(), 0, CONFINEMENT, value, 24, none, nothing);
        let mut startup = [0_u64; 14];
        (startup[0], startup[13]) = (112, list.as_ptr() as u64);
        let is_started = CreateProcessW(
            wide(program.to_str().unwrap()).as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED,
            null(),
            wide(r"C:\Windows\System32").as_ptr(),
            startup.as_ptr(),
            &mut started,
        );
        if is_started == 0 {
            println!("no se abre: {}", std::io::Error::last_os_error());
            return 0;
        }
        WaitForSingleObject(started[0], 60_000);
        GetExitCodeProcess(started[0], &mut code);
        CloseHandle(started[0]);
        CloseHandle(started[1]);
    }
    code
}

/// What `netsh` says that the network is, after changing it.
fn change(category: &str) -> String {
    let wanted = format!("category={category}");
    let set = ["interface", "set", "interface", "name=Ethernet", &wanted];
    let status = Command::new("netsh").args(set).status().unwrap();
    check("netsh cambia el tipo de red", status.success(), true);
    let shown = Command::new("netsh")
        .args(["interface", "show", "category"])
        .output();
    String::from_utf8_lossy(&shown.unwrap().stdout)
        .trim()
        .into()
}

pub fn run() {
    let internet = NAME.to_socket_addrs().ok();
    let internet = internet.and_then(|all| all.into_iter().find(SocketAddr::is_ipv4));
    let Some(internet) = internet else {
        return check("hay nombres sin confinar", false, true);
    };
    let all = [
        ("nada", &[][..]),
        ("internet", &[INTERNET]),
        ("servidor", &[INTERNET_SERVER]),
        ("red privada", &[PRIVATE_NETWORK]),
    ];
    let (outside, near) = (HAS_NAMES | REACHES_INTERNET, HAS_NAMES | REACHES_ROUTER);
    let everything = outside | near;
    for (category, shown, expected) in [
        ("private", "privada", [LACKS_NAMES, outside, outside, near]),
        (
            "public",
            "pública",
            [LACKS_NAMES, everything, everything, HAS_NAMES],
        ),
    ] {
        check(
            "tipo de red",
            change(category),
            format!("Ethernet: red {shown}"),
        );
        for ((name, capabilities), expected) in all.iter().zip(expected) {
            let what = format!("confinado con {name}, en red {shown}");
            check(&what, inside(capabilities, internet), DONE | expected);
        }
    }
}
