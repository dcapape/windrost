//! Whose the connections are and how hard the disk works.

use crate::{check, sleep, wide};
use std::io::Write;
use std::net::{Shutdown, SocketAddrV4, TcpStream, UdpSocket};
use std::{env, fs, ptr};

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        target: *mut u32,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        target: *mut u32,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

/// `PDH_FMT_COUNTERVALUE_ITEM` with a number with decimals.
#[repr(C)]
#[derive(Clone, Copy)]
struct Item {
    name: *const u16,
    status: u32,
    value: f64,
}

#[link(name = "pdh", kind = "raw-dylib")]
unsafe extern "system" {
    fn PdhAddEnglishCounterW(
        query: usize,
        path: *const u16,
        data: usize,
        counter: *mut usize,
    ) -> u32;
    fn PdhCloseQuery(query: usize) -> u32;
    fn PdhCollectQueryData(query: usize) -> u32;
    fn PdhGetFormattedCounterArrayW(
        counter: usize,
        format: u32,
        size: *mut u32,
        count: *mut u32,
        items: *mut Item,
    ) -> u32;
    fn PdhOpenQueryW(source: usize, data: usize, query: *mut usize) -> u32;
}

const IPV4: u32 = 2;
const IPV6: u32 = 23;
/// The classes with the owner: `TCP_TABLE_OWNER_PID_ALL` and `UDP_TABLE_OWNER_PID`.
const TCP_OWNERS: u32 = 5;
const UDP_OWNERS: u32 = 1;

type Table = unsafe extern "system" fn(*mut u32, *mut u32, i32, u32, u32, u32) -> u32;

/// The rows of a table, with that many numbers each.
fn table(get: Table, family: u32, class: u32, columns: usize) -> Vec<Vec<u32>> {
    const TOO_SMALL: u32 = 122;
    let (mut size, mut data) = (0, Vec::new());
    // SAFETY: the available room is stated.
    while unsafe { get(data.as_mut_ptr(), &mut size, 1, family, class, 0) } == TOO_SMALL {
        data.resize(size as usize / 4, 0u32);
    }
    let rows = data.first().map_or(0, |&count| count as usize);
    data.get(1..)
        .unwrap_or(&[])
        .chunks(columns)
        .take(rows)
        .map(<[u32]>::to_vec)
        .collect()
}

fn port(value: u32) -> u16 {
    u16::from_be(value as u16)
}

fn connections(server: Option<SocketAddrV4>) {
    let own = std::process::id();
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    let local = socket.local_addr().unwrap().port();
    let owner = || {
        let rows = table(GetExtendedUdpTable, IPV4, UDP_OWNERS, 3);
        rows.iter()
            .find(|row| port(row[1]) == local)
            .map(|row| row[2])
    };
    check("dueño del puerto UDP", owner() == Some(own));
    drop(socket);
    check("puerto cerrado", owner().is_none());
    println!(
        "con IPv6: {}",
        table(GetExtendedTcpTable, IPV6, TCP_OWNERS, 14).len()
    );

    let Some(server) = server else {
        println!("sin servidor");
        return;
    };
    let mut stream = TcpStream::connect(server).unwrap();
    let local = stream.local_addr().unwrap().port();
    let state = || {
        let rows = table(GetExtendedTcpTable, IPV4, TCP_OWNERS, 6);
        let found = rows.into_iter().find(|row| port(row[2]) == local)?;
        let peer = u32::from_ne_bytes(server.ip().octets());
        let same = found[3] == peer && port(found[4]) == server.port();
        Some((found[0], found[5] == own, same))
    };
    println!("conexión: {:?}", state());
    // After the goodbye it is no longer established.
    let _ = stream.write_all(b"\n");
    let _ = stream.shutdown(Shutdown::Write);
    check("despedida", state().is_none_or(|(state, ..)| state != 5));
}

fn disk() {
    const DOUBLE: u32 = 0x200;
    const NAMES: [&str; 4] = [
        "Disk Write Bytes/sec",
        "Disk Read Bytes/sec",
        "% Idle Time",
        "Avg. Disk sec/Transfer",
    ];
    let mut query = 0;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        PdhOpenQueryW(0, 0, &mut query);
        let counters = NAMES.map(|name| {
            let (path, mut counter) = (wide(&format!("\\PhysicalDisk(*)\\{name}")), 0);
            println!(
                "{name}: {:#x}",
                PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter)
            );
            counter
        });
        let read = |counter: usize| {
            let (mut size, mut count) = (0, 0);
            PdhGetFormattedCounterArrayW(counter, DOUBLE, &mut size, &mut count, ptr::null_mut());
            let room = (size as usize).div_ceil(size_of::<Item>());
            let mut items: Vec<Item> = Vec::with_capacity(room);
            PdhGetFormattedCounterArrayW(
                counter,
                DOUBLE,
                &mut size,
                &mut count,
                items.as_mut_ptr(),
            );
            items.set_len(count as usize);
            let name = |item: &Item| {
                let length = (0..).take_while(|&at| *item.name.add(at) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(item.name, length))
            };
            items
                .iter()
                .map(|item| (name(item), item.status, item.value))
                .collect::<Vec<_>>()
        };
        PdhCollectQueryData(query);
        let path = env::temp_dir().join("vigilancia-disco.bin");
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(&vec![7; 4 << 20]).unwrap();
        file.sync_all().unwrap();
        sleep(100);
        PdhCollectQueryData(query);
        let values = counters.map(read);
        let names: Vec<&str> = values[0].iter().map(|(name, ..)| name.as_str()).collect();
        println!("discos: {names:?}");
        let total = |at: usize| values[at].last().map_or(-1.0, |&(_, _, value)| value);
        check("se ve lo escrito", total(0) > 100_000.0);
        check("tiempo libre", (0.0..100.0).contains(&total(2)));
        check("lo que tarda", total(3) > 0.0 && total(3) < 1.0);
        println!(
            "(escribe {:.0} B/s, libre {:.1} %, {:.6} s)",
            total(0),
            total(2),
            total(3)
        );
        drop(file);
        let _ = fs::remove_file(path);

        // Left alone, it is almost always idle.
        sleep(1500);
        PdhCollectQueryData(query);
        sleep(1500);
        PdhCollectQueryData(query);
        let idle = read(counters[2])
            .last()
            .map_or(-1.0, |&(_, _, value)| value);
        check("en reposo", idle > 60.0);
        PdhCloseQuery(query);
    }
}

/// `SYSTEM_PROCESS_ID_INFORMATION`.
#[repr(C)]
struct ImageName {
    process: usize,
    length: u16,
    maximum: u16,
    buffer: *mut u16,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(
        class: u32,
        data: *mut ImageName,
        size: u32,
        written: *mut u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(status: *mut [u64; 8]) -> i32;
    fn K32GetPerformanceInfo(target: *mut [u64; 13], size: u32) -> i32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, size: u32) -> u32;
}

/// The path of a program without opening it, with the name the kernel gives the drive.
fn image_name() {
    const PROCESS_ID: u32 = 88;
    let mut text = [0u16; 300];
    let mut data = ImageName {
        process: std::process::id() as usize,
        length: 0,
        maximum: 0,
        buffer: text.as_mut_ptr(),
    };
    let size = size_of::<ImageName>() as u32;
    let (drive, mut device) = (wide("C:"), [0u16; 100]);
    // SAFETY: the pointers are valid during the calls, with the room there is in each.
    unsafe {
        let status = NtQuerySystemInformation(PROCESS_ID, &mut data, size, ptr::null_mut());
        println!("ruta sin sitio: {status:#x}");
        let status = NtQuerySystemInformation(PROCESS_ID, &mut data, size, ptr::null_mut());
        let length = QueryDosDeviceW(drive.as_ptr(), device.as_mut_ptr(), 100) as usize;
        let device = String::from_utf16_lossy(&device[..length - 2]);
        let path = String::from_utf16_lossy(&text[..data.length as usize / 2]);
        let own = env::current_exe().unwrap().to_string_lossy().into_owned();
        println!("ruta: {status:#x}");
        check(
            "la de este programa",
            path.replace(&device, "C:").eq_ignore_ascii_case(&own),
        );
        data.process = 3;
        let status = NtQuerySystemInformation(PROCESS_ID, &mut data, size, ptr::null_mut());
        println!("de nadie: {status:#x}");
    }
}

/// The memory there is and what remains: all must report that of the machine, not what can be
/// requested, which is more.
fn memory() {
    const BASIC: u32 = 0;
    const TOUCHED: usize = 32 << 20;
    let ask = || {
        let (mut status, mut counts) = ([64u64, 0, 0, 0, 0, 0, 0, 0], [0u64; 13]);
        // SAFETY: each one has the stated size.
        unsafe {
            GlobalMemoryStatusEx(&mut status);
            K32GetPerformanceInfo(&mut counts, size_of_val(&counts) as u32);
        }
        (status, counts)
    };
    let mut basic = [0u32; 16];
    // SAFETY: same as above.
    unsafe {
        let size = size_of_val(&basic) as u32;
        NtQuerySystemInformation(BASIC, (&raw mut basic).cast(), size, ptr::null_mut());
    }
    let real = basic[3] as u64 * 4096;
    let (status, counts) = ask();
    let [load, total, free, limit, ..] = status;
    let percent = (total - free) * 100 / total;
    println!("memoria: {} de {} MB", free >> 20, total >> 20);
    check("memoria que hay", total == real && counts[4] * 4096 == real);
    check(
        "lo que se puede pedir",
        limit >= total && counts[2] * 4096 == limit,
    );
    check(
        "memoria que queda",
        free < total && (load >> 32).abs_diff(percent) <= 1,
    );
    let kernel = counts[9] * 4096;
    check("la del núcleo", kernel > 0 && kernel < total - free);

    let block = std::hint::black_box(vec![1u8; TOUCHED]);
    let used = free.saturating_sub(ask().0[2]) as usize;
    check(
        "la que se usa",
        (TOUCHED * 9 / 10..TOUCHED * 2).contains(&used),
    );
    drop(block);
}

pub fn run(server: Option<SocketAddrV4>) {
    image_name();
    memory();
    connections(server);
    disk();
}
