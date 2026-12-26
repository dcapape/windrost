//! Disco IDE principal, en modo PIO: la CPU mueve los datos y espera al disco. Es
//! sencillo y no necesita interrupciones. Cada espera cuesta mucho más que mover un
//! sector, sobre todo en una máquina virtual, así que se mueven muchos por espera.

use crate::arch::port::{inb, outb};
use crate::scheduler;
use comun::nt::Status;
use core::arch::asm;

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
const FLUSH: u8 = 0xE7;
const IDENTIFY: u8 = 0xEC;

const BUSY: u8 = 0x80;
const FAULT: u8 = 0x20;
const DATA_READY: u8 = 0x08;
const ERROR: u8 = 0x01;

const MAX_SECTORS: usize = 256;
const TIMEOUT_TICKS: u64 = 5 * scheduler::TICKS_PER_SECOND;

type Result<T = ()> = core::result::Result<T, Status>;

pub struct Disk {
    pub sectors: u32,
    /// Sectores que mueve de una vez, sin que haya que esperarlo entre medias.
    block: usize,
}

fn wait(required: u8) -> Result {
    let status = wait_idle(required)?;
    if status & (ERROR | FAULT) != 0 {
        return Err(Status::IO_DEVICE_ERROR);
    }
    Ok(())
}

/// Como `wait`, pero devuelve el estado aunque la orden haya fallado.
fn wait_idle(required: u8) -> Result<u8> {
    let start = scheduler::ticks();
    // SAFETY: leer el registro de estado no afecta a la transferencia.
    unsafe {
        // El disco puede tardar 400 ns en actualizar su estado.
        for _ in 0..4 {
            inb(CONTROL);
        }
        loop {
            let status = inb(COMMAND);
            let failed = status & (ERROR | FAULT) != 0;
            if status & BUSY == 0 && (failed || status & required == required) {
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
            outb(CONTROL, 0b10); // sin interrupciones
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
        let mut disk = Self { sectors, block: 1 };
        disk.enlarge_block(data[94]);
        (sectors > 0).then_some(disk)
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
        wait_idle(0)?;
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
            let command = if self.block > 1 { READ_MULTIPLE } else { READ };
            self.start(command, sector, chunk.len())?;
            for block in chunk.chunks_mut(self.block) {
                wait(DATA_READY)?;
                read_block(block);
            }
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    /// Escribe sectores enteros.
    pub fn write(&mut self, mut sector: u32, data: &[u8]) -> Result {
        for chunk in data.as_chunks().0.chunks(MAX_SECTORS) {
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
            wait(0)?;
            sector += chunk.len() as u32;
        }
        Ok(())
    }

    /// Espera a que lo escrito esté en el disco y no solo en su caché.
    pub fn flush(&mut self) -> Result {
        wait(0)?;
        // SAFETY: el disco está libre.
        unsafe { outb(COMMAND, FLUSH) };
        wait(0)
    }
}
