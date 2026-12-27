//! DMA del controlador IDE: mueve los datos entre el disco y la memoria por su cuenta y
//! avisa con una interrupción (especificación «Programming Interface for Bus Master IDE
//! Controller», revisión 1.0).
//!
//! Los datos pasan por un búfer propio. Copiarlos cuesta poco comparado con el disco, y a
//! cambio valen los búferes de cualquier sitio, el controlador solo ve direcciones que
//! entiende y, si se atasca, no puede escribir en memoria que ya sea de otro.

use super::ata::{MAX_SECTORS, SECTOR, TIMEOUT_TICKS, acknowledge, failed};
use crate::arch::pci::{self, Device};
use crate::arch::port::{inb, outb, outl};
use crate::arch::{cpu, processor};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use crate::time;
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU16, AtomicU32, AtomicUsize, Ordering};

const PAGE: usize = PAGE_SIZE as usize;
const PAGES: usize = MAX_SECTORS * SECTOR / PAGE;

// Registros del canal principal, desde su primer puerto.
const COMMAND: u16 = 0;
const STATUS: u16 = 2;
const TABLE: u16 = 4;

const START: u8 = 1;
/// El sentido, visto desde el controlador: escribe en la memoria.
const TO_MEMORY: u8 = 1 << 3;

const ACTIVE: u8 = 1;
const ERROR: u8 = 1 << 1;
const INTERRUPT: u8 = 1 << 2;
/// Que las dos unidades del canal saben hacer DMA. Es solo una nota del firmware.
const CAPABLE: u8 = 0b11 << 5;

/// Una entrada de la tabla: dirección física, bytes y si es la última.
type Entry = [u32; 2];
const LAST: u32 = 1 << 31;

/// Hasta cuántos bytes es pequeña una petición.
const SMALL: usize = 8192;

/// Primer puerto del controlador, o cero si no se usa.
static PORTS: AtomicU16 = AtomicU16::new(0);
/// Lo que dijeron el controlador y el disco en la última interrupción, o cero si se
/// está esperando.
static ANSWER: AtomicU32 = AtomicU32::new(0);
const ANSWERED: u32 = 1 << 16;
/// Lo toma quien lee la respuesta: si dos procesadores la leyeran a la vez, el segundo
/// podría darla por buena para la petición siguiente.
static ANSWERING: SpinLock<()> = SpinLock::new(());
/// Procesador desde el que se ha hecho la petición.
static ASKED_FROM: AtomicUsize = AtomicUsize::new(0);

pub struct Dma {
    ports: u16,
    /// Páginas del búfer, y la de la tabla que las enumera.
    buffer: Vec<u64>,
    table: u64,
}

pub enum Outcome {
    Done,
    /// El disco no ha podido con esos sectores.
    Refused,
    /// El controlador ha fallado o no contesta.
    Broken,
}

/// El controlador IDE, si sabe hacer DMA y el canal principal usa los puertos y la
/// interrupción de siempre.
fn controller() -> Option<(Device, u16)> {
    const IDE: u16 = 0x0101;
    const NATIVE_PORTS: u8 = 1;
    const BUS_MASTER: u8 = 1 << 7;
    let device = pci::devices().find(|device| device.class().0 == IDE)?;
    let (_, interface) = device.class();
    if interface & NATIVE_PORTS != 0 || interface & BUS_MASTER == 0 {
        return None;
    }
    Some((device, device.ports(4)?))
}

fn direction(to_disk: bool) -> u8 {
    if to_disk { 0 } else { TO_MEMORY }
}

/// Si el disco puede acabar una orden en cualquier momento y este procesador va a tener
/// algo que hacer: atender la interrupción o seguir con el hilo que espera.
pub fn is_busy() -> bool {
    let index = processor::index();
    PORTS.load(Ordering::Relaxed) != 0
        && ANSWER.load(Ordering::Relaxed) == 0
        && (index == 0 || index == ASKED_FROM.load(Ordering::Relaxed))
}

impl Dma {
    pub fn new() -> Option<Self> {
        let (device, ports) = controller()?;
        // La tabla y el búfer van en páginas sueltas: así ninguna entrada cruza un límite
        // de 64 KiB, que es lo que pide el controlador.
        let mut pages = Vec::new();
        for _ in 0..=PAGES {
            pages.push(frames::allocate().ok()?);
        }
        // Sus direcciones son de 32 bits.
        if pages.iter().any(|page| page + PAGE_SIZE > 1 << 32) {
            // SAFETY: nadie más las usa.
            pages.iter().for_each(|&page| unsafe { frames::free(page) });
            return None;
        }
        let table = pages.pop()?;
        device.enable_ports();
        PORTS.store(ports, Ordering::Relaxed);
        Some(Self {
            ports,
            buffer: pages,
            table,
        })
    }

    /// Deja listo el controlador para mover esos bytes en cuanto el disco los pida.
    pub fn prepare(&self, length: usize, to_disk: bool) {
        assert!((1..=PAGES * PAGE).contains(&length));
        let count = length.div_ceil(PAGE);
        for (index, &page) in self.buffer[..count].iter().enumerate() {
            let size = (length - index * PAGE).min(PAGE) as u32;
            let last = if index == count - 1 { LAST } else { 0 };
            let entry: Entry = [page as u32, size | last];
            // SAFETY: la tabla es nuestra y caben de sobra.
            unsafe {
                phys_to_virt::<Entry>(self.table)
                    .add(index)
                    .write_volatile(entry)
            };
        }
        // SAFETY: el controlador está parado.
        unsafe {
            outb(self.ports + COMMAND, direction(to_disk));
            outl(self.ports + TABLE, self.table as u32);
        }
        self.expect();
    }

    /// Olvida las interrupciones anteriores: la próxima será la de la orden siguiente.
    pub fn expect(&self) {
        // SAFETY: igual que en `prepare`. Los avisos se borran escribiendo unos.
        unsafe {
            outb(self.ports + STATUS, CAPABLE | ERROR | INTERRUPT);
        }
        ASKED_FROM.store(processor::index(), Ordering::Relaxed);
        ANSWER.store(0, Ordering::Release);
    }

    /// Mueve lo preparado. El disco ya tiene la orden.
    pub fn run(&self, length: usize, to_disk: bool) -> Outcome {
        // SAFETY: la tabla y el búfer son válidos mientras exista `self`, y no se
        // liberan nunca.
        unsafe {
            outb(self.ports + COMMAND, direction(to_disk) | START);
            if length <= SMALL {
                self.insist();
            }
            let answer = self.wait();
            outb(self.ports + COMMAND, direction(to_disk));
            match answer {
                Some((controller, _)) if controller & (ACTIVE | ERROR) != 0 => Outcome::Broken,
                Some((_, disk)) if failed(disk) => Outcome::Refused,
                Some(_) => Outcome::Done,
                None => Outcome::Broken,
            }
        }
    }

    /// Pregunta un momento al controlador, sin esperar a la interrupción. Lo pequeño suele
    /// durar menos que dejar la CPU y recuperarla.
    fn insist(&self) {
        const PATIENCE: i64 = 1000; // 100 µs
        let start = time::uptime();
        while ANSWER.load(Ordering::Acquire) == 0 && time::uptime() - start < PATIENCE {
            interrupt();
        }
    }

    /// Espera a que el disco acabe la orden, sin gastar CPU. Devuelve el estado del
    /// controlador y el del disco, o `None` si se cansa.
    pub fn wait(&self) -> Option<(u8, u8)> {
        let until = scheduler::ticks() + TIMEOUT_TICKS;
        let key = &raw const ANSWER as usize;
        loop {
            let late = scheduler::ticks() > until;
            if late || !cpu::interrupts_enabled() {
                // Sin interrupciones no va a avisar nadie: se mira aquí.
                interrupt();
                spin_loop();
            }
            let answer = ANSWER.load(Ordering::Acquire);
            if answer & ANSWERED != 0 {
                return Some(((answer >> 8) as u8, answer as u8));
            }
            if late {
                return None;
            }
            if cpu::interrupts_enabled() {
                let waiting = || ANSWER.load(Ordering::Acquire) == 0;
                scheduler::block(WaitFor::Key(key), Some(until + 1), waiting);
            }
        }
    }

    /// Las partes del búfer que ocupan esos bytes.
    fn pieces(&self, length: usize) -> impl Iterator<Item = (*mut u8, usize)> {
        let sizes = (0..length)
            .step_by(PAGE)
            .map(move |at| (length - at).min(PAGE));
        self.buffer
            .iter()
            .map(|&page| phys_to_virt(page))
            .zip(sizes)
    }

    pub fn fill(&self, data: &[u8]) {
        for (index, (page, size)) in self.pieces(data.len()).enumerate() {
            let from = &data[index * PAGE..][..size];
            // SAFETY: la página es nuestra y el controlador está parado.
            unsafe { page.copy_from_nonoverlapping(from.as_ptr(), size) };
        }
    }

    pub fn copy_to(&self, data: &mut [u8]) {
        for (index, (page, size)) in self.pieces(data.len()).enumerate() {
            let to = &mut data[index * PAGE..][..size];
            // SAFETY: igual que en `fill`.
            unsafe { page.copy_to_nonoverlapping(to.as_mut_ptr(), size) };
        }
    }

    /// Deja de usarlo. La memoria no se recupera: puede que aún la esté tocando.
    pub fn abandon(self) {
        PORTS.store(0, Ordering::Relaxed);
        // SAFETY: parar el controlador es siempre válido.
        unsafe { outb(self.ports + COMMAND, 0) };
    }
}

/// El disco ha acabado una orden. Lo llama la interrupción.
pub fn interrupt() {
    let ports = PORTS.load(Ordering::Relaxed);
    if ports == 0 {
        return;
    }
    let answering = ANSWERING.lock();
    // SAFETY: son los puertos del controlador. Al leer el estado del disco deja de
    // pedir atención, y el aviso del controlador se borra escribiéndolo.
    let (controller, disk) = unsafe {
        let controller = inb(ports + STATUS);
        if controller & INTERRUPT == 0 {
            return;
        }
        let disk = acknowledge();
        outb(ports + STATUS, controller);
        (controller, disk)
    };
    let answer = ANSWERED | (controller as u32) << 8 | disk as u32;
    ANSWER.store(answer, Ordering::Release);
    drop(answering);
    scheduler::wake(&raw const ANSWER as usize);
}
