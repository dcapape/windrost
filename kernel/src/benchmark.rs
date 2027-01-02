//! Performance measurements, for `cargo xtask measure`. Each one comes out on a line of the serial
//! port: `medida: nombre: valor unidad`.

use crate::fs::{self, OpenFile, OpenOptions};
use crate::println;
use crate::process;
use crate::scheduler::{self, NORMAL, spawn};
use crate::time::{self, UNITS_PER_SECOND};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use comun::nt::{file, integrity};
use core::hint::black_box;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const FILE_SIZE: u64 = 64 << 20;
/// What `NtReadFile` moves at once.
const CHUNK: usize = 64 << 10;
const MIB: u64 = 1 << 20;
const SPIN: u64 = 20_000_000;

pub fn run() {
    report("arranque", time::uptime() as u64 / 10_000, "ms");
    calculation();
    scheduler::on_first_processor(switches);
    scheduler::on_first_processor(among_sleepers);
    let rate = scheduler::on_first_processor(free_rate);
    disk(rate);
    // The same without DMA, on the same machine and at the same time: that is the best way to
    // compare them.
    fs::remount_without_dma().expect("no hay nada abierto");
    WITHOUT_DMA.store(true, Ordering::Relaxed);
    disk(rate);
    println!("[ok] medidas completadas");
}

static WITHOUT_DMA: AtomicBool = AtomicBool::new(false);

fn report(name: &str, value: u64, unit: &str) {
    let mode = match WITHOUT_DMA.load(Ordering::Relaxed) {
        true => " (sin DMA)",
        false => "",
    };
    println!("medida: {name}{mode}: {value} {unit}");
}

/// Units of 100 ns something takes.
fn timed(action: impl FnOnce()) -> u64 {
    let start = time::uptime();
    action();
    (time::uptime() - start).max(1) as u64
}

fn per_second(amount: u64, elapsed: u64) -> u64 {
    amount * UNITS_PER_SECOND as u64 / elapsed
}

fn open(name: &str, disposition: u32) -> OpenFile {
    let options = OpenOptions {
        access: file::GENERIC_READ | file::GENERIC_WRITE | file::DELETE,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition,
        options: 0,
        attributes: 0,
    };
    let path = alloc::format!(r"\??\C:\{name}");
    fs::open(&path, &options).expect("se puede abrir").0
}

/// Counts while nobody else wants the CPU: it is what the system has to spare.
struct Background {
    count: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Background {
    fn start() -> Self {
        let (count, stop) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (counter, stopped) = (count.clone(), stop.clone());
        spawn("de fondo", 1, move || {
            while !stopped.load(Ordering::Relaxed) {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        })
        .expect("hay memoria");
        Self { count, stop }
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How much a background thread counts per second with the CPU to itself.
fn free_rate() -> u64 {
    let background = Background::start();
    scheduler::sleep_ms(20);
    let before = background.count.load(Ordering::Relaxed);
    let elapsed = timed(|| scheduler::sleep_ms(500));
    per_second(background.count.load(Ordering::Relaxed) - before, elapsed)
}

/// Does something with the disk and says at what speed and how much CPU it has left free. With
/// several, how much of the only one it runs on.
fn with_background(name: &str, amount: u64, rate: u64, action: impl FnOnce()) {
    let (elapsed, counted) = scheduler::on_first_processor(|| {
        let background = Background::start();
        let before = background.count.load(Ordering::Relaxed);
        let elapsed = timed(action);
        (elapsed, background.count.load(Ordering::Relaxed) - before)
    });
    report(name, per_second(amount, elapsed) / MIB, "MiB/s");
    let free = per_second(counted, elapsed) * 100 / rate;
    report(&alloc::format!("CPU libre, {name}"), free, "%");
}

fn disk(rate: u64) {
    sequential(rate);
    small_files();
    flushes();
    programs();
}

fn sequential(rate: u64) {
    let mut buffer: Vec<u8> = (0..CHUNK).map(|i| (i * 7 / 3) as u8).collect();
    let opened = open("medidas.dat", file::OVERWRITE_IF);
    let offsets = || (0..FILE_SIZE).step_by(CHUNK);
    with_background("escritura seguida", FILE_SIZE, rate, || {
        for offset in offsets() {
            opened.write(Some(offset), &buffer).expect("cabe");
        }
        opened.flush().expect("se guarda");
    });
    // Otherwise it would be the memory that is measured.
    fs::cache::give_back(usize::MAX);
    with_background("lectura seguida", FILE_SIZE, rate, || {
        for offset in offsets() {
            opened.read(offset, &mut buffer).expect("se lee");
        }
    });
    with_background("lectura repetida", FILE_SIZE, rate, || {
        for offset in offsets() {
            opened.read(offset, &mut buffer).expect("se lee");
        }
    });
    fs::cache::give_back(usize::MAX);
    // Spread over the whole file, without repeating any.
    const READS: u64 = 4000;
    let mut small = vec![0; 4096];
    let elapsed = timed(|| {
        for index in 0..READS {
            let page = index * 7919 % (FILE_SIZE / 4096);
            opened.read(page * 4096, &mut small).expect("se lee");
        }
    });
    report(
        "lecturas sueltas de 4 KiB",
        per_second(READS, elapsed),
        "/s",
    );
    // Several threads, as when several programs start at once.
    const THREADS: u64 = 8;
    let opened = Arc::new(opened);
    fs::cache::give_back(usize::MAX);
    let elapsed = timed(|| {
        let reader = |thread: u64| {
            let opened = opened.clone();
            let read = move || {
                let mut small = vec![0; 4096];
                for index in (thread..READS).step_by(THREADS as usize) {
                    let page = index * 7919 % (FILE_SIZE / 4096);
                    opened.read(page * 4096, &mut small).expect("se lee");
                }
            };
            spawn("lector", NORMAL, read).expect("hay memoria")
        };
        let threads: Vec<_> = (0..THREADS).map(reader).collect();
        threads.into_iter().for_each(scheduler::join);
    });
    report(
        "lecturas sueltas de 4 KiB, 8 hilos",
        per_second(READS, elapsed),
        "/s",
    );
    opened.set_delete(true).expect("se borra");
}

fn small_files() {
    const FILES: u64 = 300;
    let data = [0x5A; 3000];
    let elapsed = timed(|| {
        for index in 0..FILES {
            let opened = open(&alloc::format!("medida {index}.dat"), file::OVERWRITE_IF);
            opened.write(Some(0), &data).expect("cabe");
        }
        for index in 0..FILES {
            let opened = open(&alloc::format!("medida {index}.dat"), file::OPEN);
            opened.set_delete(true).expect("se borra");
        }
        fs::flush().expect("se guarda");
    });
    report("archivos pequeños", per_second(FILES, elapsed), "/s");
}

fn flushes() {
    const FLUSHES: u64 = 100;
    let opened = open("medidas.dat", file::OVERWRITE_IF);
    let elapsed = timed(|| {
        for index in 0..FLUSHES {
            opened.write(Some(index * 512), &[1; 512]).expect("cabe");
            opened.flush().expect("se guarda");
        }
    });
    report("escribir y asegurar", elapsed / FLUSHES / 10, "us");
    opened.set_delete(true).expect("se borra");
}

fn spin(rounds: u64) {
    let mut value = 1_u64;
    for _ in 0..rounds {
        value = black_box(value.wrapping_mul(6_364_136_223_846_793_005) + 1);
    }
}

/// The same with one thread and with eight at once: with several CPUs it should get more done.
fn calculation() {
    for (name, threads) in [("cálculo, 1 hilo", 1), ("cálculo, 8 hilos", 8)] {
        let elapsed = timed(|| {
            let ids: Vec<_> = (0..threads)
                .map(|_| spawn("calcula", NORMAL, || spin(SPIN)).expect("hay memoria"))
                .collect();
            ids.into_iter().for_each(scheduler::join);
        });
        report(name, elapsed / 10_000, "ms");
    }
}

/// The same with many threads asleep, as in a desktop with several programs open: they should not
/// matter. Each round is two notifications and two switches.
fn among_sleepers() {
    const SLEEPERS: usize = 500;
    const ROUNDS: usize = 20_000;
    static ASLEEP: AtomicBool = AtomicBool::new(true);
    static TURN: AtomicUsize = AtomicUsize::new(0);
    let wait_for = |parity: usize| {
        scheduler::block_while(&raw const TURN as usize, || {
            TURN.load(Ordering::SeqCst) % 2 != parity
        });
    };
    let pass = || {
        TURN.fetch_add(1, Ordering::SeqCst);
        scheduler::wake(&raw const TURN as usize);
    };
    let round = move |parity| {
        for _ in 0..ROUNDS {
            while TURN.load(Ordering::SeqCst) % 2 != parity {
                wait_for(parity);
            }
            pass();
        }
    };
    let measure = |name: &str| {
        let elapsed = timed(|| {
            let other = spawn("medida", NORMAL, move || round(1)).unwrap();
            round(0);
            scheduler::join(other);
        });
        report(name, per_second(2 * ROUNDS as u64, elapsed), "avisos/s");
    };
    measure("avisos entre dos hilos");
    let sleep = |place: usize| {
        while ASLEEP.load(Ordering::SeqCst) {
            // Each one in its own place, some of them with a limit.
            let until = (place % 2 == 0).then(|| scheduler::deadline(3_600_000));
            let key = scheduler::WaitFor::Key(&raw const ASLEEP as usize + place * 64);
            scheduler::block(key, until, || ASLEEP.load(Ordering::SeqCst));
        }
    };
    let start = |place| spawn("dormido", NORMAL, move || sleep(place)).unwrap();
    let sleepers: Vec<_> = (0..SLEEPERS).map(start).collect();
    scheduler::sleep_ms(200);
    measure("avisos con 500 hilos dormidos");
    ASLEEP.store(false, Ordering::SeqCst);
    for (place, sleeper) in sleepers.into_iter().enumerate() {
        scheduler::wake(&raw const ASLEEP as usize + place * 64);
        scheduler::join(sleeper);
    }
}

fn switches() {
    const ROUNDS: u64 = 50_000;
    let elapsed = timed(|| {
        let yields = || (0..ROUNDS).for_each(|_| scheduler::yield_now());
        let other = spawn("cede", NORMAL, yields).expect("hay memoria");
        yields();
        scheduler::join(other);
    });
    report("cambio de hilo", elapsed * 100 / (2 * ROUNDS), "ns");
}

/// Opening a program: reading it from disk, loading it and having it write to the console.
fn programs() {
    const TIMES: u64 = 20;
    let elapsed = timed(|| {
        for _ in 0..TIMES {
            process::run(r"C:\Pruebas\hola.exe", "", false, integrity::HIGH)
                .expect("está instalado");
        }
    });
    report("abrir hola.exe", elapsed / TIMES / 10, "us");
}
