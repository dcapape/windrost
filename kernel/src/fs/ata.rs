//! Disco IDE principal. Los datos los mueve el controlador (ver `dma.rs`), que avisa al
//! acabar, y entretanto trabajan otros hilos.
//!
//! Si el controlador no sabe, o falla, se usa el modo PIO: la CPU mueve los datos y espera
//! al disco. Es sencillo y no necesita interrupciones. Cada espera cuesta mucho más que
//! mover un sector, sobre todo en una máquina virtual, así que se mueven muchos por
//! espera.

use super::dma::{Dma, Outcome};
use crate::arch::port::{inb, outb};
use crate::{println, scheduler, time};
use comun::nt::{DiskInformation, Status};
use core::arch::asm;
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed};

pub const SECTOR: usize = 512;

const DATA: u16 = 0x1F0;
const SECTOR_COUNT: u16 = 0x1F2;
const LBA_LOW: u16 = 0x1F3;
const DRIVE: u16 = 0x1F6;
const COMMAND: u16 = 0x1F7;
const CONTROL: u16 = 0x3F6;

const READ: u8 = 0x20;
const WRITE: u8 = 0x30;
const READ_MULTIPLE: u8 = 0xC4;
const WRITE_MULTIPLE: u8 = 0xC5;
const SET_MULTIPLE: u8 = 0xC6;
const READ_DMA: u8 = 0xC8;
const WRITE_DMA: u8 = 0xCA;
const FLUSH: u8 = 0xE7;
const IDENTIFY: u8 = 0xEC;

const BUSY: u8 = 0x80;
const FAULT: u8 = 0x20;
const DATA_READY: u8 = 0x08;
const ERROR: u8 = 0x01;

/// Bits del registro de control.
const NO_INTERRUPTS: u8 = 1 << 1;
const RESET: u8 = 1 << 2;

pub const MAX_SECTORS: usize = 256;
pub const TIMEOUT_TICKS: u64 = 5 * scheduler::TICKS_PER_SECOND;

type Result<T = ()> = core::result::Result<T, Status>;

/// Lo que ha trabajado el disco desde el arranque.
#[derive(Default)]
pub struct Usage {
    size: AtomicU64,
    reads: AtomicU64,
    writes: AtomicU64,
    read_bytes: AtomicU64,
    write_bytes: AtomicU64,
    read_time: AtomicI64,
    write_time: AtomicI64,
}

pub static USAGE: Usage = Usage {
    size: AtomicU64::new(0),
    reads: AtomicU64::new(0),
    writes: AtomicU64::new(0),
    read_bytes: AtomicU64::new(0),
    write_bytes: AtomicU64::new(0),
    read_time: AtomicI64::new(0),
    write_time: AtomicI64::new(0),
};

impl Usage {
    pub fn information(&self) -> DiskInformation {
        let elapsed = time::uptime();
        let (read_time, write_time) = (self.read_time.load(Relaxed), self.write_time.load(Relaxed));
        DiskInformation {
            size: self.size.load(Relaxed),
            reads: self.reads.load(Relaxed),
            writes: self.writes.load(Relaxed),
            read_bytes: self.read_bytes.load(Relaxed),
            write_bytes: self.write_bytes.load(Relaxed),
            read_time,
            write_time,
            // Solo atiende una petición cada vez.
            idle_time: (elapsed - read_time - write_time).max(0),
            elapsed,
        }
    }

    fn add_read(&self, bytes: usize, start: i64) {
        self.reads.fetch_add(1, Relaxed);
        self.read_bytes.fetch_add(bytes as u64, Relaxed);
        self.read_time.fetch_add(time::uptime() - start, Relaxed);
    }

    fn add_write(&self, bytes: usize, start: i64) {
        self.writes.fetch_add(1, Relaxed);
        self.write_bytes.fetch_add(bytes as u64, Relaxed);
        self.write_time.fetch_add(time::uptime() - start, Relaxed);
    }
}

pub struct Disk {
    pub sectors: u32,
    /// Sectores que mueve de una vez, sin que haya que esperarlo entre medias.
    block: usize,
    /// `None` si los datos los mueve la CPU.
    dma: Option<Dma>,
}

fn wait(required: u8) -> Result {
    if failed(wait_idle(required)?) {
        return Err(Status::IO_DEVICE_ERROR);
    }
    Ok(())
}

/// Si ese estado dice que la orden ha fallado.
pub fn failed(status: u8) -> bool {
    status & (ERROR | FAULT) != 0
}

/// El estado del disco. Al leerlo se da por enterado de la interrupción.
pub fn acknowledge() -> u8 {
    // SAFETY: leer el registro de estado no afecta a la transferencia.
    unsafe { inb(COMMAND) }
}

/// Como `wait`, pero devuelve el estado aunque la orden haya fallado.
fn wait_idle(required: u8) -> Result<u8> {
    // Tras una orden, el disco puede tardar 400 ns en actualizar su estado.
    for _ in 0..4 {
        // SAFETY: leer el registro de estado no afecta a la transferencia.
        unsafe { inb(CONTROL) };
    }
    poll(required)
}

fn poll(required: u8) -> Result<u8> {
    let start = scheduler::ticks();
    // SAFETY: igual que arriba.
    unsafe {
        loop {
            let status = inb(COMMAND);
            if status & BUSY == 0 && (failed(status) || status & required == required) {
                return Ok(status);
            }
            if scheduler::ticks() - start > TIMEOUT_TICKS {
                return Err(Status::IO_DEVICE_ERROR);
            }
            core::hint::spin_loop();
        }
    }
}

fn read_block(buffer: &mut [[u8; SECTOR]]) {
    // SAFETY: el disco tiene listos esos sectores.
    unsafe {
        asm!("rep insw", in("dx") DATA, inout("rdi") buffer.as_mut_ptr() => _,
            inout("rcx") buffer.len() * SECTOR / 2 => _, options(nostack, preserves_flags))
    };
}

fn write_block(buffer: &[[u8; SECTOR]]) {
    // SAFETY: el disco espera esos sectores.
    unsafe {
        asm!("rep outsw", in("dx") DATA, inout("rsi") buffer.as_ptr() => _,
            inout("rcx") buffer.len() * SECTOR / 2 => _, options(nostack, preserves_flags))
    };
}

impl Disk {
    /// Busca un disco duro en el canal principal.
    pub fn detect() -> Option<Self> {
        // SAFETY: son los puertos fijos del canal principal.
        unsafe {
            outb(CONTROL, NO_INTERRUPTS);
            outb(DRIVE, 0xE0);
            if inb(COMMAND) == 0xFF {
                return None; // no hay controlador
            }
            wait(0).ok()?;
            for port in SECTOR_COUNT..DRIVE {
                outb(port, 0);
            }
            outb(COMMAND, IDENTIFY);
            // Una unidad de CD rechaza la orden; una que no existe da cero.
            if inb(COMMAND) == 0 {
                return None;
            }
        }
        wait(DATA_READY).ok()?;
        let mut data = [[0; SECTOR]];
        read_block(&mut data);
        let [data] = data;
        let sectors = u32::from_le_bytes([data[120], data[121], data[122], data[123]]);
        if sectors == 0 {
            return None;
        }
        USAGE.size.store(sectors as u64 * SECTOR as u64, Relaxed);
        let mut disk = Self {
            sectors,
            block: 1,
            dma: None,
        };
        disk.enlarge_block(data[94]);
        // Qué modos de DMA tiene elegidos el firmware: los de varias palabras y los
        // Ultra. Cada uno es un bit.
        if data[127] & 0b111 != 0 || data[177] != 0 {
            disk.start_dma();
        }
        Some(disk)
    }

    /// Pasa a DMA, si al probarlo se lee lo mismo que con la CPU.
    fn start_dma(&mut self) {
        let (mut expected, mut found) = ([0; SECTOR], [0; SECTOR]);
        if self.read(0, &mut expected).is_err() {
            return;
        }
        self.dma = Dma::new();
        if self.dma.is_none() {
            return;
        }
        // SAFETY: el disco está libre y hay quien atienda sus interrupciones.
        unsafe { outb(CONTROL, 0) };
        if self.read(0, &mut found).is_err() || found != expected {
            self.stop_dma();
        }
        if self.dma.is_some() {
            println!("Disco: con DMA");
        }
    }

    /// Vuelve al modo PIO para siempre, y deja el disco como recién encendido.
    pub fn stop_dma(&mut self) {
        let Some(dma) = self.dma.take() else { return };
        dma.abandon();
        println!("Disco: sin DMA");
        // SAFETY: es la secuencia de reinicio, y nadie espera nada del disco.
        unsafe {
            outb(CONTROL, NO_INTERRUPTS | RESET);
            scheduler::sleep_ms(1);
            outb(CONTROL, NO_INTERRUPTS);
        }
        scheduler::sleep_ms(2);
        let block = core::mem::replace(&mut self.block, 1);
        self.enlarge_block(block as u8);
    }

    /// Hace que el disco deje de avisar, como si se estropeara: la siguiente petición debe
    /// darse cuenta y seguir sin DMA. Para las pruebas.
    pub fn silence(&mut self) {
        // SAFETY: el disco está libre.
        unsafe { outb(CONTROL, NO_INTERRUPTS) };
    }

    /// Mueve sectores entre el disco y el búfer del controlador. Devuelve si lo ha hecho:
    /// si no, le toca a la CPU.
    fn transfer(&mut self, command: u8, sector: u32, count: usize) -> Result<bool> {
        let Some(dma) = &self.dma else {
            return Ok(false);
        };
        let to_disk = command == WRITE_DMA;
        dma.prepare(count * SECTOR, to_disk);
        self.start(command, sector, count)?;
        match dma.run(count * SECTOR, to_disk) {
            Outcome::Done => return Ok(true),
            // Puede que a la segunda salga; si no, la CPU dirá qué error es.
            Outcome::Refused => {}
            Outcome::Broken => self.stop_dma(),
        }
        Ok(false)
    }

    /// Pide al disco que mueva varios sectores de una vez: lo que más tarda es
    /// preguntarle si está listo. Si no sabe, se queda en uno.
    fn enlarge_block(&mut self, sectors: u8) {
        if sectors < 2 || wait(0).is_err() {
            return;
        }
        // SAFETY: el disco está libre y admite ese número de sectores.
        unsafe {
            outb(SECTOR_COUNT, sectors);
            outb(COMMAND, SET_MULTIPLE);
        }
        if wait(0).is_ok() {
            self.block = sectors as usize;
        }
    }

    fn start(&self, command: u8, sector: u32, count: usize) -> Result {
        let end = sector as u64 + count as u64;
        if end > self.sectors as u64 {
            return Err(Status::IO_DEVICE_ERROR);
        }
        // El error de la orden anterior sigue apuntado hasta que se da otra.
        poll(0)?;
        // SAFETY: el disco está libre y el rango existe.
        unsafe {
            outb(DRIVE, 0xE0 | (sector >> 24) as u8 & 0xF);
            outb(SECTOR_COUNT, count as u8); // 256 se escribe como cero
            for (port, shift) in (LBA_LOW..).zip([0, 8, 16]) {
                outb(port, (sector >> shift) as u8);
            }
            outb(COMMAND, command);
        }
        Ok(())
    }

    /// Lee sectores enteros.
    pub fn read(&mut self, mut sector: u32, buffer: &mut [u8]) -> Result {
        for chunk in buffer.as_chunks_mut().0.chunks_mut(MAX_SECTORS) {
            let start = time::uptime();
            let moved = self.transfer(READ_DMA, sector, chunk.len())?;
            match &self.dma {
                Some(dma) if moved => dma.copy_to(chunk.as_flattened_mut()),
                _ => self.receive(sector, chunk)?,
            }
            USAGE.add_read(chunk.len() * SECTOR, start);
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    /// Lee sectores con la CPU.
    fn receive(&self, sector: u32, chunk: &mut [[u8; SECTOR]]) -> Result {
        let command = if self.block > 1 { READ_MULTIPLE } else { READ };
        self.start(command, sector, chunk.len())?;
        for block in chunk.chunks_mut(self.block) {
            wait(DATA_READY)?;
            read_block(block);
        }
        Ok(())
    }

    /// Escribe sectores enteros.
    pub fn write(&mut self, mut sector: u32, data: &[u8]) -> Result {
        for chunk in data.as_chunks().0.chunks(MAX_SECTORS) {
            let start = time::uptime();
            if let Some(dma) = &self.dma {
                dma.fill(chunk.as_flattened());
            }
            if !self.transfer(WRITE_DMA, sector, chunk.len())? {
                self.send(sector, chunk)?;
            }
            USAGE.add_write(chunk.len() * SECTOR, start);
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    /// Escribe sectores con la CPU.
    fn send(&self, sector: u32, chunk: &[[u8; SECTOR]]) -> Result {
        let command = if self.block > 1 {
            WRITE_MULTIPLE
        } else {
            WRITE
        };
        self.start(command, sector, chunk.len())?;
        for block in chunk.chunks(self.block) {
            wait(DATA_READY)?;
            write_block(block);
        }
        wait(0)
    }

    /// Espera a que lo escrito esté en el disco y no solo en su caché.
    pub fn flush(&mut self) -> Result {
        let start = time::uptime();
        wait(0)?;
        if let Some(dma) = &self.dma {
            dma.expect();
        }
        // SAFETY: el disco está libre.
        unsafe { outb(COMMAND, FLUSH) };
        if let Some(dma) = &self.dma {
            // Es lo que más tarda. Si no avisa, se le pregunta abajo.
            dma.wait();
        }
        wait(0)?;
        // No escribe nada más, pero lo tiene ocupado.
        USAGE.write_time.fetch_add(time::uptime() - start, Relaxed);
        Ok(())
    }
}
