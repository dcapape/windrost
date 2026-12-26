//! Diario del disco. Un cambio en una carpeta o en la tabla de grupos toca varios
//! sectores, y un corte entre dos los dejaría a medias. Aquí se juntan en memoria y se
//! guardan de una vez: primero apuntados en el diario y después en su sitio. Si se corta
//! antes de acabar el diario, no ha cambiado nada; si es después, se repite al montar.
//!
//! El contenido de los archivos no pasa por el diario, pero siempre llega al disco antes
//! que las carpetas que lo nombran. El diario va en el hueco que hay entre la tabla de
//! particiones y la primera, que en los discos de mi-os no usa nadie:
//!
//! | Sectores | Contenido |
//! |---|---|
//! | 1 | marca, número de orden, cuántos sectores hay y suma de comprobación |
//! | siguientes | dónde va cada uno, con cuatro bytes por número |
//! | siguientes | su contenido |

use super::ata::{Disk, SECTOR};
use super::fat::{put32, u32_at};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::nt::Status;

type Result<T = ()> = core::result::Result<T, Status>;
type Sector = [u8; SECTOR];

pub const HEADER: u32 = 1;
const MAGIC: &[u8; 8] = b"MIOSDIAR";
const PER_TABLE_SECTOR: usize = SECTOR / 4;
/// Los que caben en el hueco, de 2047 sectores.
const MAX_SECTORS: usize = 2000;
/// A partir de aquí conviene guardar. Deja sitio de sobra para acabar una operación.
const MANY_SECTORS: usize = 512;
/// Primer sector de las particiones que crea mi-os.
pub const RESERVED: u32 = 2048;

/// La tabla de grupos y sus copias.
#[derive(Clone, Copy)]
pub struct Tables {
    pub start: u32,
    pub sectors: u32,
    pub count: u32,
}

pub struct Journal {
    disk: Disk,
    tables: Tables,
    /// El disco tiene el hueco y es de mi-os. Si no, se guarda sin diario.
    enabled: bool,
    /// Sectores cambiados que aún no están en el disco.
    pending: BTreeMap<u32, Box<Sector>>,
    /// Se ha escrito algo que puede seguir en la caché del disco.
    unflushed: bool,
    /// El diario tiene un cambio que se repetiría al montar.
    in_use: bool,
    sequence: u64,
}

/// FNV-1a, de ocho en ocho bytes. Detecta un diario a medio escribir.
fn checksum(data: &[u8]) -> u64 {
    data.as_chunks()
        .0
        .iter()
        .fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
            let mixed = (hash ^ u64::from_le_bytes(word)).wrapping_mul(0x0000_0100_0000_01B3);
            // Sin esto, los bits altos de cada palabra apenas contarían.
            mixed ^ mixed >> 32
        })
}

fn u64_at(data: &[u8], at: usize) -> u64 {
    (u32_at(data, at + 4) as u64) << 32 | u32_at(data, at) as u64
}

fn put64(data: &mut [u8], at: usize, value: u64) {
    data[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// Dónde está la suma en la cabecera. Mientras se calcula vale cero.
const CHECKSUM: usize = 24;

impl Journal {
    /// Si quedó un cambio a medias, lo termina.
    pub fn open(disk: Disk, tables: Tables, enabled: bool) -> Result<Self> {
        let mut journal = Self {
            disk,
            tables,
            enabled,
            pending: BTreeMap::new(),
            unflushed: false,
            in_use: false,
            sequence: 0,
        };
        if enabled && let Some(sectors) = journal.load()? {
            journal.pending = sectors;
            journal.apply()?;
            journal.in_use = true;
            journal.clear()?;
        }
        Ok(journal)
    }

    /// El cambio apuntado en el diario, si está entero.
    fn load(&mut self) -> Result<Option<BTreeMap<u32, Box<Sector>>>> {
        let mut header = [0; SECTOR];
        self.disk.read(HEADER, &mut header)?;
        let count = u32_at(&header, 16) as usize;
        if header[..8] != *MAGIC || !(1..=MAX_SECTORS).contains(&count) {
            return Ok(None);
        }
        self.sequence = u64_at(&header, 8);
        let table_sectors = count.div_ceil(PER_TABLE_SECTOR);
        let mut data = alloc::vec![0; (1 + table_sectors + count) * SECTOR];
        self.disk.read(HEADER, &mut data)?;
        let expected = u64_at(&data, CHECKSUM);
        put64(&mut data, CHECKSUM, 0);
        if checksum(&data) != expected {
            return Ok(None);
        }
        let (table, contents) = data[SECTOR..].split_at(table_sectors * SECTOR);
        let numbers = (0..count).map(|i| u32_at(table, i * 4));
        let sectors: BTreeMap<_, _> = numbers
            .zip(contents.as_chunks().0.iter().map(|data| Box::new(*data)))
            .collect();
        // Nada puede caer fuera del volumen.
        let valid = sectors
            .keys()
            .all(|n| (self.tables.start..self.disk.sectors).contains(n));
        Ok(valid.then_some(sectors))
    }

    /// Lee sectores enteros, con los cambios que haya pendientes.
    pub fn read(&mut self, sector: u32, buffer: &mut [u8]) -> Result {
        let count = buffer.len() / SECTOR;
        // Lo más normal al trabajar con carpetas es pedir uno que acaba de cambiar.
        if count == 1
            && let Some(changed) = self.pending.get(&sector)
        {
            buffer.copy_from_slice(&changed[..]);
            return Ok(());
        }
        self.disk.read(sector, buffer)?;
        for (number, changed) in self.pending.range(sector..sector + count as u32) {
            let at = (number - sector) as usize * SECTOR;
            buffer[at..at + SECTOR].copy_from_slice(&changed[..]);
        }
        Ok(())
    }

    /// Escribe directamente contenido de archivos, o grupos que aún no son de nadie.
    pub fn write(&mut self, sector: u32, data: &[u8]) -> Result {
        self.unflushed = true;
        self.disk.write(sector, data)
    }

    /// Cambia un sector de una carpeta o de la tabla de grupos.
    pub fn change(&mut self, sector: u32, data: &Sector) {
        self.pending.insert(sector, Box::new(*data));
    }

    pub fn has_many(&self) -> bool {
        self.pending.len() >= MANY_SECTORS
    }

    /// Guarda todos los cambios de una vez. Cuando vuelve, ya no se pierden.
    pub fn commit(&mut self) -> Result {
        if self.pending.is_empty() {
            return self.sync();
        }
        if !self.enabled || self.pending.len() > MAX_SECTORS {
            // El último cambio del diario no puede volver a aplicarse después de este.
            self.clear()?;
            self.sync()?;
            self.apply()?;
            return self.sync();
        }
        // Antes que el diario tienen que estar los datos que nombra, y en su sitio el
        // cambio anterior, que se va a borrar de él.
        self.sync()?;
        let log = self.encode();
        self.in_use = true;
        self.write(HEADER, &log)?;
        self.sync()?;
        self.apply()
    }

    /// El cambio pendiente, como se guarda en el diario.
    fn encode(&mut self) -> Vec<u8> {
        self.sequence += 1;
        let count = self.pending.len();
        let table_sectors = count.div_ceil(PER_TABLE_SECTOR);
        let mut log = alloc::vec![0; (1 + table_sectors + count) * SECTOR];
        log[..8].copy_from_slice(MAGIC);
        put64(&mut log, 8, self.sequence);
        put32(&mut log, 16, count as u32);
        let (table, contents) = log[SECTOR..].split_at_mut(table_sectors * SECTOR);
        let places = contents.as_chunks_mut().0;
        for (i, ((&number, data), place)) in self.pending.iter().zip(places).enumerate() {
            put32(table, i * 4, number);
            *place = **data;
        }
        let sum = checksum(&log);
        put64(&mut log, CHECKSUM, sum);
        log
    }

    /// Lleva cada cambio a su sitio, y los de la tabla de grupos también a sus copias.
    fn apply(&mut self) -> Result {
        let Tables {
            start,
            sectors,
            count,
        } = self.tables;
        let mut run: (u32, Vec<u8>) = (0, Vec::new());
        let mut runs = Vec::new();
        for (&number, data) in &self.pending {
            // Seguidos van en una sola orden, que es lo que cuesta.
            let follows = run.0 + (run.1.len() / SECTOR) as u32 == number;
            if !follows || number == start + sectors {
                runs.push(core::mem::replace(&mut run, (number, Vec::new())));
            }
            run.1.extend_from_slice(&data[..]);
        }
        runs.push(run);
        for (number, data) in runs.iter().filter(|(_, data)| !data.is_empty()) {
            let copies = if (start..start + sectors).contains(number) {
                count
            } else {
                1
            };
            for copy in 0..copies {
                self.write(number + copy * sectors, data)?;
            }
        }
        self.pending.clear();
        Ok(())
    }

    /// Espera a que lo escrito esté de verdad en el disco.
    fn sync(&mut self) -> Result {
        if self.unflushed {
            self.disk.flush()?;
            self.unflushed = false;
        }
        Ok(())
    }

    /// Vacía el diario cuando su cambio ya está en su sitio. Así, si otro sistema toca el
    /// disco, al volver no se le pisa nada.
    fn clear(&mut self) -> Result {
        if self.in_use {
            self.sync()?;
            self.write(HEADER, &[0; SECTOR])?;
            self.in_use = false;
        }
        Ok(())
    }

    /// Guarda lo pendiente y deja el diario vacío.
    pub fn finish(&mut self) -> Result {
        self.commit()?;
        self.clear()?;
        self.sync()
    }

    /// Lo que se hace cada cierto tiempo: guardar o, si no hay nada, vaciar el diario.
    pub fn tick(&mut self) -> Result {
        if self.pending.is_empty() {
            self.finish()
        } else {
            self.commit()
        }
    }

    pub fn into_disk(self) -> Disk {
        self.disk
    }
}
