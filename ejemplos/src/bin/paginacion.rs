//! Uses more memory than there is: what does not fit goes to the page file, and comes back the same.

use std::process::{Command, exit};
use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::{env, fs, thread};

const COMMIT: u32 = 0x3000;
const RELEASE: u32 = 0x8000;
const READ_ONLY: u32 = 2;
const READ_WRITE: u32 = 4;
const PAGE: usize = 4096;
const THREADS: usize = 4;
const MIB: usize = 1 << 20;
const PERFORMANCE: u32 = 2;

unsafe extern "system" {
    fn VirtualAlloc(address: usize, size: usize, kind: u32, protection: u32) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, kind: u32) -> i32;
    fn VirtualProtect(address: *mut u8, size: usize, protection: u32, old: &mut u32) -> i32;
    fn GlobalMemoryStatusEx(status: *mut [u64; 8]) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, data: *mut u32, size: u32, needed: *mut u32) -> i32;
}

struct Memory {
    total: usize,
    free: usize,
    /// What programs can request in all.
    limit: usize,
}

fn memory() -> Memory {
    let mut status = [0; 8];
    status[0] = size_of_val(&status) as u64;
    // SAFETY: it is a `MEMORYSTATUSEX`, with its size.
    assert!(unsafe { GlobalMemoryStatusEx(&mut status) } != 0);
    Memory {
        total: status[1] as usize,
        free: status[2] as usize,
        limit: status[3] as usize,
    }
}

/// Pages that have come from the file and that have gone to it.
fn traffic() -> (u32, u32) {
    let mut data = [0_u32; 86];
    let size = size_of_val(&data) as u32;
    // SAFETY: that size is given.
    let status = unsafe { NtQuerySystemInformation(PERFORMANCE, data.as_mut_ptr(), size, &mut 0) };
    assert!(status >= 0, "NtQuerySystemInformation: {status:#x}");
    // After four times of 8 bytes, three counts and the four of the memory.
    (data[20], data[24])
}

fn mark(seed: u64, page: usize) -> u64 {
    (seed << 40 | page as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// Fills and checks `size` bytes among several threads. Returns the pages that were wrong.
fn use_up(size: usize, seed: u64) -> u32 {
    let pages = size / PAGE / THREADS;
    let wrong = AtomicU32::new(0);
    let full = Barrier::new(THREADS);
    let (counter, stop) = (AtomicU32::new(0), AtomicBool::new(false));
    thread::scope(|scope| {
        // Someone waits all the time for something that is in a page that may go.
        let waiter = scope.spawn(|| {
            while !stop.load(Ordering::Acquire) {
                let seen = counter.load(Ordering::Acquire);
                atomic_wait(&counter, seen, &stop);
            }
        });
        let workers = (0..THREADS).map(|index| {
            let (wrong, counter, full) = (&wrong, &counter, &full);
            scope.spawn(move || {
                let seed = seed * 100 + index as u64;
                // SAFETY: only this thread uses it, within its size.
                unsafe {
                    let base = VirtualAlloc(0, pages * PAGE, COMMIT, READ_WRITE);
                    assert!(!base.is_null(), "no da {} MiB", pages * PAGE / MIB);
                    let at =
                        |page: usize, word: usize| base.add(page * PAGE).cast::<u64>().add(word);
                    for page in 0..pages {
                        if at(page, 9).read_volatile() != 0 {
                            wrong.fetch_add(1, Ordering::Relaxed);
                        }
                        at(page, 0).write_volatile(mark(seed, page));
                        at(page, 511).write_volatile(!mark(seed, page));
                    }
                    // Nobody finishes before all of them have everything.
                    full.wait();
                    // Those that are away also change their permissions.
                    let mut old = 0;
                    assert!(VirtualProtect(base, pages * PAGE, READ_ONLY, &mut old) != 0);
                    assert_eq!(old, READ_WRITE);
                    assert!(VirtualProtect(base, pages * PAGE, READ_WRITE, &mut old) != 0);
                    assert_eq!(old, READ_ONLY);
                    for page in 0..pages {
                        let expected = mark(seed, page);
                        if (at(page, 0).read_volatile(), at(page, 511).read_volatile())
                            != (expected, !expected)
                        {
                            wrong.fetch_add(1, Ordering::Relaxed);
                        }
                        if page % 1000 == 0 {
                            counter.fetch_add(1, Ordering::Release);
                            wake(counter);
                        }
                    }
                    assert!(VirtualFree(base, 0, RELEASE) != 0);
                }
            })
        });
        let workers: Vec<_> = workers.collect();
        workers
            .into_iter()
            .for_each(|worker| worker.join().unwrap());
        stop.store(true, Ordering::Release);
        counter.fetch_add(1, Ordering::Release);
        wake(&counter);
        waiter.join().unwrap();
    });
    wrong.into_inner()
}

#[link(name = "api-ms-win-core-synch-l1-2-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitOnAddress(address: *const u32, compare: *const u32, size: usize, ms: u32) -> i32;
    fn WakeByAddressAll(address: *const u32);
}

fn atomic_wait(value: &AtomicU32, seen: u32, stop: &AtomicBool) {
    if !stop.load(Ordering::Acquire) {
        // SAFETY: both live as long as the call.
        unsafe { WaitOnAddress(value.as_ptr(), &seen, 4, 1000) };
    }
}

fn wake(value: &AtomicU32) {
    // SAFETY: it only uses the address.
    unsafe { WakeByAddressAll(value.as_ptr()) };
}

/// Asks for the page file as any program would.
fn listed() -> Vec<(String, u64)> {
    #[repr(C)]
    struct PageFile {
        size: [u32; 2],
        total: u64,
        others: [u64; 2],
    }
    type Visitor = extern "system" fn(*mut Vec<(String, u64)>, &PageFile, *const u16) -> i32;
    #[link(name = "psapi", kind = "raw-dylib")]
    unsafe extern "system" {
        fn EnumPageFilesW(visit: Visitor, context: *mut Vec<(String, u64)>) -> i32;
    }
    extern "system" fn visit(
        all: *mut Vec<(String, u64)>,
        file: &PageFile,
        name: *const u16,
    ) -> i32 {
        // SAFETY: the name ends in a null.
        let units = (0..).map(|at| unsafe { *name.add(at) });
        let name: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        // SAFETY: it is the list below, which nobody else uses in the meantime.
        unsafe { &mut *all }.push((String::from_utf16_lossy(&name), file.total * 4096 >> 20));
        1
    }
    let mut all = Vec::new();
    // SAFETY: it is only used during the call.
    assert!(unsafe { EnumPageFilesW(visit, &mut all) } != 0);
    all
}

fn main() {
    if env::args().nth(1).as_deref() == Some("como") {
        let memory = memory();
        let most = memory.limit.saturating_sub(2 * memory.total) / MIB;
        println!("archivos: {:?}, como mucho {most} MiB", listed());
        println!(
            "está en el disco: {}",
            fs::exists(r"C:\pagefile.sys").unwrap()
        );
        return;
    }
    if let Some(size) = env::args().nth(1) {
        // One of the two that are in each other's way.
        let mut parts = size.split(',').map(|part| part.parse::<usize>().unwrap());
        let (size, seed) = (parts.next().unwrap(), parts.next().unwrap());
        exit(use_up(size, seed as u64).min(100) as i32);
    }
    let before = memory();
    let file = before.limit.saturating_sub(2 * before.total);
    println!("hay archivo de paginación: {}", file > 0);
    let opened = fs::File::open(r"C:\pagefile.sys").map_err(|error| error.raw_os_error());
    println!("no se puede abrir: {}", opened.err() == Some(Some(32)));

    let size = before.free + file / 2;
    println!("no cabe en la memoria: {}", size > before.free);
    let (back, away) = traffic();
    println!("páginas mal: {}", use_up(size, 1));
    let (back, away) = (traffic().0 - back, traffic().1 - away);
    eprintln!(
        "{} MiB en {} MiB: {away} páginas han ido y {back} han vuelto",
        size / MIB,
        before.free / MIB
    );
    println!("han ido al disco y han vuelto: {}", back > 0 && away > 0);

    let program = env::current_exe().unwrap();
    let children = [2, 3].map(|seed| {
        let size = format!("{},{seed}", size / 2);
        Command::new(&program).arg(size).spawn().unwrap()
    });
    let ended = children.map(|mut child| child.wait().unwrap().code());
    println!("dos programas a la vez: {ended:?}");
    // The program and the thread that gets ahead may still have some there.
    let left = memory().free;
    println!("se recupera: {}", left + 32 * MIB > before.free);
}
