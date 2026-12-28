//! Many threads and processes at once with the Rust standard library: locks, heap, memory, files,
//! child processes and sharing among processors. Everything it checks must hold on Windows too.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::hint::black_box;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Barrier, Condvar, Mutex, RwLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const THREADS: usize = 12;
const CURRENT_PROCESS: u64 = u64::MAX;
const CURRENT_THREAD: u64 = u64::MAX - 1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessorNumber() -> u32;
    fn GetLastError() -> u32;
    fn GetProcessAffinityMask(process: u64, own: *mut u64, system: *mut u64) -> i32;
    fn GetProcessTimes(p: u64, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    fn SetProcessAffinityMask(process: u64, mask: u64) -> i32;
    fn SetThreadAffinityMask(thread: u64, mask: u64) -> u64;
    fn VirtualAlloc(address: usize, size: usize, kind: u32, protection: u32) -> *mut u8;
    fn VirtualFree(address: *mut u8, size: usize, kind: u32) -> i32;
    fn VirtualProtect(address: *mut u8, size: usize, protection: u32, old: *mut u32) -> i32;
}

/// Random numbers, always the same ones.
struct Random(u64);

impl Random {
    fn next(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

/// Launches threads that receive their number and waits for them to finish.
fn together(count: usize, work: impl Fn(usize) + Sync) {
    let work = &work;
    thread::scope(|scope| {
        for index in 0..count {
            scope.spawn(move || work(index));
        }
    });
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [mask, _, _] = &arguments[..] {
        assert_eq!(affinity().0.to_string(), *mask);
        return;
    }
    if let [number, rest @ ..] = &arguments[..] {
        println!("hijo {number}");
        if !rest.is_empty() {
            keep_creating();
        }
        std::process::exit(number.parse().unwrap());
    }
    let tests: [(&str, fn()); 10] = [
        ("procesadores", processors),
        ("tiempo de CPU", cpu_time),
        ("cerrojos", locks),
        ("avisos", queues),
        ("montón", heap),
        ("memoria", memory),
        ("hilos efímeros", brief_threads),
        ("archivos", files),
        ("procesos", processes),
        ("salir con prisa", hasty_exits),
    ];
    for (name, test) in tests {
        test();
        println!("{name}: bien");
    }
}

fn affinity() -> (u64, u64) {
    let (mut own, mut system) = (0, 0);
    // SAFETY: the pointers are valid during the call.
    assert!(unsafe { GetProcessAffinityMask(CURRENT_PROCESS, &mut own, &mut system) } != 0);
    (own, system)
}

fn processors() {
    let count = thread::available_parallelism().unwrap().get();
    let (own, system) = affinity();
    assert_eq!(own, system);
    assert_eq!(own.count_ones() as usize, count);
    // SAFETY: none has requirements.
    unsafe {
        for index in (0..64).filter(|index| own >> index & 1 != 0) {
            assert!(SetThreadAffinityMask(CURRENT_THREAD, 1 << index) != 0);
            for _ in 0..1000 {
                assert_eq!(GetCurrentProcessorNumber(), index);
            }
            thread::yield_now();
            assert_eq!(GetCurrentProcessorNumber(), index);
            assert_eq!(SetThreadAffinityMask(CURRENT_THREAD, own), 1 << index);
        }
        const INVALID_PARAMETER: u32 = 87;
        assert_eq!(SetThreadAffinityMask(CURRENT_THREAD, 0), 0);
        assert_eq!(GetLastError(), INVALID_PARAMETER);
        // What is set for the process applies to all its threads, including new ones.
        assert!(SetProcessAffinityMask(CURRENT_PROCESS, 1) != 0);
        assert_eq!(affinity(), (1, system));
        assert_eq!(GetCurrentProcessorNumber(), 0);
        together(4, |_| assert_eq!(GetCurrentProcessorNumber(), 0));
        // And the programs it opens.
        let program = std::env::current_exe().unwrap();
        let status = Command::new(program).args(["1", "as", "child"]).status();
        assert!(status.unwrap().success());
        assert!(SetProcessAffinityMask(CURRENT_PROCESS, system) != 0);
    }
    assert_eq!(affinity(), (system, system));
}

/// 100 ns units that the process has spent.
fn spent() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    let times = [&mut created, &mut exited, &mut kernel, &mut user].map(|t| &raw mut *t);
    let [created, exited, kernel_at, user_at] = times;
    // SAFETY: the pointers are valid during the call.
    unsafe { GetProcessTimes(CURRENT_PROCESS, created, exited, kernel_at, user_at) };
    kernel + user
}

/// If several processors work at once, the process spends more time than goes by.
fn cpu_time() {
    let count = thread::available_parallelism().unwrap().get().min(4);
    let (before, start) = (spent(), Instant::now());
    together(count, |_| {
        while start.elapsed() < Duration::from_millis(400) {
            black_box(0);
        }
    });
    let wall = start.elapsed().as_nanos() as u64 / 100;
    let spent = spent() - before;
    let most = wall * count as u64;
    assert!(spent <= most + 500_000, "ha gastado {spent} de {most}");
    if count > 1 {
        assert!(spent > wall, "solo ha gastado {spent} en {wall}");
    }
}

fn locks() {
    const ROUNDS: u64 = 20_000;
    let (pair, table) = (Mutex::new((0, 0)), RwLock::new([0; 16]));
    together(THREADS, |index| {
        let mut random = Random(index as u64 + 1);
        for _ in 0..ROUNDS {
            {
                let mut pair = pair.lock().unwrap();
                assert_eq!(pair.0, pair.1);
                pair.0 += 1;
                if random.next(256) == 0 {
                    thread::yield_now();
                }
                pair.1 += 1;
            }
            match random.next(8) {
                0 => table
                    .write()
                    .unwrap()
                    .iter_mut()
                    .for_each(|value| *value += 1),
                _ => {
                    let table = table.read().unwrap();
                    assert!(table.iter().all(|value| *value == table[0]));
                }
            }
        }
    });
    let total = THREADS as u64 * ROUNDS;
    assert_eq!(*pair.lock().unwrap(), (total, total));
}

fn queues() {
    const ITEMS: u64 = 20_000;
    const ROOM: usize = 8;
    let queue = Mutex::new(VecDeque::new());
    let (filled, emptied) = (Condvar::new(), Condvar::new());
    let sum = AtomicU64::new(0);
    // Half of them put numbers in and the other half take them out.
    together(THREADS, |index| {
        for item in 1..=ITEMS / 10 {
            if index % 2 == 0 {
                let queue = queue.lock().unwrap();
                let full = |queue: &mut VecDeque<u64>| queue.len() == ROOM;
                emptied.wait_while(queue, full).unwrap().push_back(item);
                filled.notify_one();
            } else {
                let queue = queue.lock().unwrap();
                let empty = |queue: &mut VecDeque<u64>| queue.is_empty();
                let item = filled.wait_while(queue, empty).unwrap().pop_front();
                emptied.notify_one();
                sum.fetch_add(item.unwrap(), Ordering::Relaxed);
            }
        }
    });
    let each = ITEMS / 10;
    assert_eq!(sum.into_inner(), THREADS as u64 / 2 * each * (each + 1) / 2);

    // A ring: each thread waits for the previous one.
    let (senders, receivers): (Vec<_>, Vec<_>) = (0..THREADS).map(|_| mpsc::channel()).unzip();
    let receivers = Mutex::new(receivers.into_iter().map(Some).collect::<Vec<_>>());
    senders[0].send(0_u64).unwrap();
    let senders = Mutex::new(senders);
    together(THREADS, |index| {
        let receiver = receivers.lock().unwrap()[index].take().unwrap();
        let next = senders.lock().unwrap()[(index + 1) % THREADS].clone();
        for round in 0..500 {
            let value = receiver.recv().unwrap();
            assert_eq!(value, round * THREADS as u64 + index as u64);
            next.send(value + 1).unwrap();
        }
        if index == 0 {
            receiver.recv().unwrap();
        }
    });
}

/// Blocks of all sizes, often freed by a different thread from the one that requests them.
fn heap() {
    let shared: Vec<Mutex<Vec<u8>>> = (0..64).map(|_| Mutex::new(Vec::new())).collect();
    together(THREADS, |index| {
        let mut random = Random(index as u64 + 100);
        for round in 0..10_000 {
            let size = match random.next(50) {
                0 => random.next(300_000),
                _ => random.next(700),
            };
            let block = vec![round as u8; size as usize];
            let place = &shared[random.next(64) as usize];
            let old = std::mem::replace(&mut *place.lock().unwrap(), block);
            assert!(old.iter().all(|byte| *byte == old[0]), "montón pisado");
        }
    });
}

/// Each thread requests, protects and frees pages: other processors must not remember them.
fn memory() {
    const COMMIT: u32 = 0x3000;
    const RELEASE: u32 = 0x8000;
    const READ_ONLY: u32 = 2;
    const READ_WRITE: u32 = 4;
    const PAGE: usize = 4096;
    let step = Barrier::new(THREADS);
    let places = [const { AtomicU64::new(0) }; THREADS];
    together(THREADS, |index| {
        let mut random = Random(index as u64 + 7);
        for round in 0..150_u64 {
            let pages = 1 + random.next(40) as usize;
            // SAFETY: each region is written only by whoever requested it, and is freed when the
            // others have already read it.
            unsafe {
                let base = VirtualAlloc(0, pages * PAGE, COMMIT, READ_WRITE);
                assert!(!base.is_null());
                for page in 0..pages {
                    let at = base.add(page * PAGE).cast::<u64>();
                    assert_eq!(at.read_volatile(), 0, "memoria sin limpiar");
                    at.write_volatile(round * 1000 + index as u64);
                }
                let mut old = 0;
                assert!(VirtualProtect(base, pages * PAGE, READ_ONLY, &mut old) != 0);
                assert_eq!(old, READ_WRITE);
                places[index].store(base as u64, Ordering::Release);
                step.wait();
                let other = (index + 1) % THREADS;
                let found = places[other].load(Ordering::Acquire) as *const u64;
                assert_eq!(found.read_volatile(), round * 1000 + other as u64);
                step.wait();
                assert!(VirtualFree(base, 0, RELEASE) != 0);
            }
        }
    });
}

/// Uses up stack, which grows as it is used.
fn deep(level: u64) -> u64 {
    let block = black_box([level; 100]);
    match level {
        0 => 0,
        _ => deep(level - 1) + block[level as usize % 100] - level + 1,
    }
}

fn brief_threads() {
    together(6, |index| {
        for round in 0..40 {
            let text = format!("{index}-{round}");
            let expected = text.clone();
            let work = move || (deep(200), text);
            assert_eq!(thread::spawn(work).join().unwrap(), (200, expected));
        }
    });
}

fn files() {
    let folder = std::env::temp_dir().join(format!("esfuerzo-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    together(6, |index| {
        let mut random = Random(index as u64 + 50);
        for round in 0..15 {
            let path = folder.join(format!("{index}-{}.dat", round % 4));
            let data = vec![(index * 16 + round) as u8; random.next(60_000) as usize];
            fs::write(&path, &data).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_len(data.len() as u64).unwrap();
            drop(file);
            let found = fs::read(&path).unwrap();
            if found != data {
                let at = found.iter().zip(&data).position(|(a, b)| a != b);
                let value = at.map(|at| (at, found[at], data[at]));
                let lengths = (found.len(), data.len());
                panic!("{} vuelta {round}: {lengths:?} {value:?}", path.display());
            }
            if round % 3 == 0 {
                fs::remove_file(&path).unwrap();
            }
        }
    });
    fs::remove_dir_all(&folder).unwrap();
}

fn processes() {
    let program = std::env::current_exe().unwrap();
    together(4, |index| {
        for round in 0..4 {
            let number = (10 * index + round + 1).to_string();
            let output = Command::new(&program).arg(&number).output().unwrap();
            assert_eq!(output.stdout, format!("hijo {number}\n").into_bytes());
            assert_eq!(output.status.code().unwrap().to_string(), number);
        }
    });
}

/// Leaves several threads creating others non-stop.
fn keep_creating() {
    let started = Barrier::new(5);
    let started: &'static Barrier = Box::leak(Box::new(started));
    for _ in 0..4 {
        thread::spawn(|| {
            started.wait();
            // When the program is ending, it may no longer be possible.
            while let Ok(other) = thread::Builder::new().spawn(|| black_box(deep(3))) {
                let _ = other.join();
            }
        });
    }
    started.wait();
    thread::sleep(Duration::from_millis(1));
}

/// A program can end while its threads are creating others.
fn hasty_exits() {
    let program = std::env::current_exe().unwrap();
    together(3, |index| {
        for round in 0..30 {
            let number = (100 * index + round + 1).to_string();
            let output = Command::new(&program).args([&number, "create"]).output();
            let output = output.unwrap();
            let errors = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                output.status.code().unwrap().to_string(),
                number,
                "{errors}"
            );
        }
    });
}
