//! What programs see of the cache of the disk and of the memory that is left and, with `restart`, whether
//! `SysMain` brings what was used before restarting. Only for windrost.

#![allow(non_snake_case)]

use std::fs;
use std::io::Read;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

const MARK: &str = r"C:\Temp\file-cache";
const USED: &str = r"C:\Temp\usada.dll";
const UNUSED: &str = r"C:\Temp\sin usar.dll";
const LIST: &str = r"C:\Windows\Prefetch\programs.txt";

/// `PERFORMANCE_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Performance {
    size: u32,
    commit: [u64; 3],
    total: u64,
    available: u64,
    cache: u64,
    rest: [u64; 4],
    counts: [u32; 3],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileMappingW(
        file: usize,
        security: usize,
        protection: u32,
        high: u32,
        low: u32,
        name: usize,
    ) -> usize;
    fn CreateMemoryResourceNotification(kind: u32) -> usize;
    fn GetCurrentProcess() -> usize;
    fn GetSystemFileCacheSize(least: *mut usize, most: *mut usize, flags: *mut u32) -> i32;
    fn K32GetPerformanceInfo(target: *mut Performance, size: u32) -> i32;
    fn LoadLibraryW(path: *const u16) -> usize;
    fn MapViewOfFile(mapping: usize, access: u32, high: u32, low: u32, size: usize) -> *const u8;
    fn PrefetchVirtualMemory(
        process: usize,
        count: usize,
        ranges: *const [usize; 2],
        flags: u32,
    ) -> i32;
    fn QueryMemoryResourceNotification(event: usize, is_so: *mut i32) -> i32;
    fn SetSystemFileCacheSize(least: usize, most: usize, flags: u32) -> i32;
    fn VirtualAlloc(address: usize, size: usize, kind: u32, protection: u32) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, kind: u32) -> i32;
    fn WaitForSingleObject(object: usize, ms: u32) -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, target: *mut u64, size: u32, needed: *mut u32) -> i32;
    fn RtlAdjustPrivilege(privilege: u32, enable: u8, thread: u8, before: *mut u8) -> i32;
}

/// Requests that the disk has been given to read.
fn reads() -> u64 {
    const DISK: u32 = 1000;
    let (mut answer, mut needed) = ([0; 9], 0);
    // SAFETY: it has that size.
    let status = unsafe { NtQuerySystemInformation(DISK, answer.as_mut_ptr(), 72, &mut needed) };
    assert!(status >= 0, "{status:#x}");
    answer[1]
}

fn performance() -> Performance {
    let mut answer = Performance::default();
    let size = size_of::<Performance>() as u32;
    // SAFETY: it has that size.
    assert!(unsafe { K32GetPerformanceInfo(&mut answer, size) } != 0);
    answer
}

/// Requests that it takes to read a file whole.
fn cost(path: &str) -> u64 {
    let before = reads();
    let mut file = fs::File::open(path).unwrap();
    let mut room = vec![0; 64 << 10];
    while file.read(&mut room).unwrap() > 0 {}
    reads() - before
}

fn look() {
    const MIB: usize = 1 << 20;
    const INCREASE_QUOTA: u32 = 5;
    fs::create_dir_all(r"C:\Temp").unwrap();
    let data: Vec<u8> = (0..8 * MIB).map(|at| (at / 13) as u8).collect();
    fs::write(r"C:\Temp\datos.bin", &data).unwrap();
    let before = performance();
    println!("en la caché: {}", before.cache >= 2048);
    println!("cuenta como libre: {}", before.available > before.cache);
    println!("sin el disco: {}", cost(r"C:\Temp\datos.bin") < 8);
    // SAFETY: the pointers are valid, and the sizes are theirs.
    unsafe {
        RtlAdjustPrivilege(INCREASE_QUOTA, 1, 0, &mut 0);
        let (mut least, mut most, mut flags) = (0, 0, 0);
        GetSystemFileCacheSize(&mut least, &mut most, &mut flags);
        println!("tamaños: {} {} {flags}", least, most > 100 * MIB);
        let emptied = SetSystemFileCacheSize(usize::MAX, usize::MAX, 0);
        println!("vaciar: {emptied} {}", performance().cache < before.cache);
        println!("del disco: {}", cost(r"C:\Temp\datos.bin") >= 8);
        let limited = SetSystemFileCacheSize(0, 2 * MIB, 1);
        cost(r"C:\Temp\datos.bin");
        println!("límite: {limited} {}", performance().cache <= 512);
        println!("sin límite: {}", SetSystemFileCacheSize(0, most, 0));

        // Of a file that is mapped, what is asked for comes before it is touched.
        SetSystemFileCacheSize(usize::MAX, usize::MAX, 0);
        let file = fs::File::open(r"C:\Temp\datos.bin").unwrap();
        let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&file) as usize;
        let mapping = CreateFileMappingW(handle, 0, 2, 0, 0, 0);
        let view = MapViewOfFile(mapping, 4, 0, 0, 0);
        let range = [view as usize, data.len()];
        let worked = PrefetchVirtualMemory(GetCurrentProcess(), 1, &range, 0);
        let before = reads();
        let is_same = std::slice::from_raw_parts(view, data.len()) == data;
        println!(
            "por adelantado: {worked} {is_same} {}",
            reads() - before < 8
        );

        // The memory runs out, and comes back.
        let events = [0, 1].map(|kind| CreateMemoryResourceNotification(kind));
        let state = || {
            events.map(|event| {
                let mut is_so = -1;
                QueryMemoryResourceNotification(event, &mut is_so);
                is_so
            })
        };
        println!("memoria de sobra: {:?}", state());
        let size = performance().available as usize * 4096;
        let taken = VirtualAlloc(0, size, 0x3000, 4);
        for at in (0..size).step_by(4096) {
            taken.add(at).write_volatile(1);
            // Before the page file makes room.
            if at % MIB == 0 && WaitForSingleObject(events[0], 0) == 0 {
                break;
            }
        }
        println!("falta: {}", WaitForSingleObject(events[0], 5000));
        println!("y la caché la ha dejado: {}", performance().cache < 2048);
        VirtualFree(taken, 0, 0x8000);
        println!("vuelve: {}", WaitForSingleObject(events[1], 5000));
        println!("otra vez: {:?}", state());
    }
    fs::remove_file(r"C:\Temp\datos.bin").unwrap();
}

fn power(how: &str) {
    let program = r"C:\Windows\System32\shutdown.exe";
    Command::new(program)
        .args([how, "/t", "0"])
        .status()
        .unwrap();
    sleep(Duration::from_secs(60));
}

fn before_restarting() {
    fs::create_dir_all(r"C:\Temp").unwrap();
    for copy in [USED, UNUSED] {
        fs::copy(r"C:\Windows\System32\d2d1.dll", copy).unwrap();
    }
    let path: Vec<u16> = USED.encode_utf16().chain([0]).collect();
    // SAFETY: the text ends in a null.
    println!("cargada: {}", unsafe { LoadLibraryW(path.as_ptr()) } != 0);
    let start = Instant::now();
    let is_noted = || {
        let list = fs::read_to_string(LIST).unwrap_or_default();
        list.to_ascii_lowercase()
            .contains(&USED.to_ascii_lowercase())
    };
    while !is_noted() && start.elapsed() < Duration::from_secs(90) {
        sleep(Duration::from_secs(2));
    }
    println!("apuntada: {}", is_noted());
    fs::write(MARK, "").unwrap();
    sleep(Duration::from_secs(2));
    power("/r");
}

fn after_restarting() {
    // It waits for a while before it starts.
    for _ in 0..6 {
        sleep(Duration::from_secs(10));
        println!("esperando");
    }
    let costs = [USED, UNUSED].map(cost);
    println!("lecturas: {costs:?}");
    println!("la usada ya estaba: {}", costs[0] == 0 && costs[1] > 0);
    power("/s");
}

/// With only some programs, the services are not open until somebody asks them something, and they are the
/// ones that note down what is used.
fn open_services() {
    let asked = std::process::Command::new("sc").arg("query").output();
    println!(
        "servicios: {}",
        asked.is_ok_and(|asked| asked.status.success())
    );
}

fn main() {
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    if std::env::args().nth(1).as_deref() == Some("restart") {
        open_services();
    }
    match std::env::args().nth(1).as_deref() {
        Some("restart") if fs::exists(MARK).unwrap() => after_restarting(),
        Some("restart") => before_restarting(),
        _ => look(),
    }
}
