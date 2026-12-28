//! Medidas de rendimiento, para `cargo xtask measure`. Cada una sale en una línea del
//! puerto serie: `medida: nombre: valor unidad`.

use crate::fs::{self, OpenFile, OpenOptions};
use crate::println;
use crate::process;
use crate::scheduler::{self, NORMAL, spawn};
use crate::time::{self, UNITS_PER_SECOND};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use comun::nt::file;
use core::hint::black_box;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const FILE_SIZE: u64 = 64 << 20;
/// Lo que mueve de una vez `NtReadFile`.
const CHUNK: usize = 64 << 10;
const MIB: u64 = 1 << 20;
const SPIN: u64 = 20_000_000;

pub fn run() {
    report("arranque", time::uptime() as u64 / 10_000, "ms");
    calculation();
    scheduler::on_first_processor(switches);
    let rate = scheduler::on_first_processor(free_rate);
    disk(rate);
    // Lo mismo sin DMA, en la misma máquina y a la misma hora: es como mejor se comparan.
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

/// Unidades de 100 ns que tarda algo.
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

/// Cuenta mientras nadie más quiera la CPU: es lo que le sobra al sistema.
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

/// Cuánto cuenta por segundo un hilo de fondo con la CPU para él solo.
fn free_rate() -> u64 {
    let background = Background::start();
    scheduler::sleep_ms(20);
    let before = background.count.load(Ordering::Relaxed);
    let elapsed = timed(|| scheduler::sleep_ms(500));
    per_second(background.count.load(Ordering::Relaxed) - before, elapsed)
}

/// Hace algo con el disco y dice a qué velocidad y cuánta CPU ha dejado libre. Con varias,
/// cuánta de la única en la que corre.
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
    with_background("lectura seguida", FILE_SIZE, rate, || {
        for offset in offsets() {
            opened.read(offset, &mut buffer).expect("se lee");
        }
    });
    // Repartidas por todo el archivo, sin repetir ninguna.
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

/// Lo mismo con un hilo y con ocho a la vez: con varias CPU debería cundir más.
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

/// Abrir un programa: leerlo del disco, cargarlo y que escriba en la consola.
fn programs() {
    const TIMES: u64 = 20;
    let elapsed = timed(|| {
        for _ in 0..TIMES {
            process::run(r"C:\Pruebas\hola.exe", "", false).expect("está instalado");
        }
    });
    report("abrir hola.exe", elapsed / TIMES / 10, "us");
}
