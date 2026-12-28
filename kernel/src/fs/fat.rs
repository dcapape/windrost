//! Volumen FAT32 con nombres largos, según la especificación de Microsoft
//! («FAT: General Overview of On-Disk Format»).

use super::ata::{Disk, SECTOR};
use super::journal::{self, Journal, Tables};
use crate::time::{self, Date};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

type Result<T = ()> = core::result::Result<T, Status>;

pub const READ_ONLY: u8 = 0x01;
const VOLUME_LABEL: u8 = 0x08;
pub const DIRECTORY: u8 = 0x10;
pub const ARCHIVE: u8 = 0x20;
/// Un enlace: su contenido dice a dónde lleva. FAT no los tiene; es un bit que no usa, y otro
/// sistema vería un archivo corriente.
pub const LINK: u8 = 0x40;
/// El enlace es a una carpeta. Es el otro bit que FAT no usa, y también se guarda como un
/// archivo: así, quien no lo entienda no entra en él.
pub const FOLDER_LINK: u8 = 0x80;
const LONG_NAME: u8 = 0x0F;

const ENTRY: usize = 32;
const DELETED: u8 = 0xE5;
const END_OF_CHAIN: u32 = 0x0FFF_FFFF;
const FIRST_CLUSTER: u32 = 2;
/// Con menos grupos, el formato dice que el volumen es FAT12 o FAT16.
const MIN_CLUSTERS: u32 = 65_525;
/// Caracteres de un nombre largo que caben en cada entrada.
const LONG_CHARS: usize = 13;
/// Dónde van esos caracteres dentro de la entrada.
const LONG_OFFSETS: [usize; LONG_CHARS] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
const MAX_NAME: usize = 255;
/// Grupos a partir de los que se cuenta el espacio libre antes de reservar.
const COUNT_FIRST: usize = 2048;
const MAX_DIRECTORY: usize = 65_536 * ENTRY;
/// Grupos que se sueltan antes de mirar si conviene guardar.
const FREE_STEP: usize = 256;
/// Quién le dio formato: va en el sector de arranque.
const MAKER: &[u8; 8] = b"MI-OS   ";

/// Dónde está la entrada de un archivo: el primer grupo de su carpeta y la
/// posición. Lo identifica mientras exista.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Location {
    directory: u32,
    index: u32,
}

impl Location {
    pub fn number(self) -> u64 {
        (self.directory as u64) << 32 | self.index as u64
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub attributes: u8,
    pub size: u32,
    pub created: i64,
    pub modified: i64,
    pub location: Location,
    /// Primer grupo de datos; cero si está vacío.
    first: u32,
    /// Entradas de nombre largo que lo preceden.
    long_entries: u32,
}

impl Entry {
    pub fn is_directory(&self) -> bool {
        self.attributes & DIRECTORY != 0
    }

    pub fn is_link(&self) -> bool {
        self.attributes & LINK != 0
    }

    /// ¿Lo ven los programas como una carpeta? También los enlaces a ellas.
    pub fn is_folder(&self) -> bool {
        self.attributes & (DIRECTORY | FOLDER_LINK) != 0
    }

    /// Lo que tendría dentro un enlace a una carpeta, si se mira como una.
    pub fn dots(&self) -> Vec<Self> {
        let dot = |name: &str| Self {
            name: name.into(),
            attributes: DIRECTORY,
            ..self.clone()
        };
        [".", ".."].map(dot).into()
    }

    /// Lo que se dice que ocupa: de un enlace, nada.
    pub fn length(&self) -> u32 {
        if self.is_link() { 0 } else { self.size }
    }
}

/// Trozo contiguo de un archivo en el disco.
struct Segment {
    sector: u32,
    /// Bytes que se saltan al principio del primer sector.
    skip: usize,
    length: usize,
}

/// Todos los grupos de un archivo.
struct Chain {
    clusters: Arc<Vec<u32>>,
    /// El menor y el mayor.
    limits: (u32, u32),
}

impl Chain {
    fn new(clusters: Arc<Vec<u32>>) -> Self {
        let limits = clusters
            .iter()
            .fold((u32::MAX, 0), |(low, high), &cluster| {
                (low.min(cluster), high.max(cluster))
            });
        Self { clusters, limits }
    }

    fn has(&self, cluster: u32) -> bool {
        // Al alargar o borrar un archivo, es el último.
        self.clusters.last() == Some(&cluster)
            || (self.limits.0..=self.limits.1).contains(&cluster)
                && self.clusters.contains(&cluster)
    }
}

pub struct Volume {
    journal: Journal,
    sectors_per_cluster: u32,
    fat_start: u32,
    data_start: u32,
    cluster_count: u32,
    root: u32,
    /// Último sector leído de la tabla, y su número.
    fat_cache: (u32, [u8; SECTOR]),
    /// La caché tiene cambios que aún no están en el disco.
    fat_dirty: bool,
    /// Los grupos de los últimos archivos que se han usado; el último, al final. Sin esto, cada
    /// lectura pequeña recorrería la tabla desde el principio. Son varios porque un programa
    /// que arranca lee a la vez de todas sus DLL.
    chains: Vec<Chain>,
    /// Por dónde empezar a buscar grupos libres.
    next_free: u32,
    /// Grupos que se han soltado y aún no se ha guardado: principio y final de cada
    /// tramo. No se pueden volver a usar, porque un corte se los devolvería a su dueño.
    released: BTreeMap<u32, u32>,
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub(super) fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn put16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

pub(super) fn put32(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn encode_time(units: i64) -> (u16, u16) {
    let d = Date::from_units(units);
    let date = (d.year - 1980).clamp(0, 127) << 9 | d.month << 5 | d.day;
    let time = d.hour << 11 | d.minute << 5 | (d.second / 2);
    (date as u16, time as u16)
}

fn decode_time(date: u16, time: u16) -> i64 {
    let (date, time) = (date as i64, time as i64);
    Date {
        year: 1980 + (date >> 9),
        month: (date >> 5 & 0xF).clamp(1, 12),
        day: (date & 0x1F).max(1),
        hour: time >> 11,
        minute: time >> 5 & 0x3F,
        second: (time & 0x1F) * 2,
    }
    .to_units()
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.encode_utf16().count() <= MAX_NAME
        && !name.ends_with([' ', '.'])
        && !name.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c))
}

/// Compara sin distinguir mayúsculas, como Windows.
fn same_name(a: &str, b: &str) -> bool {
    let upper = |s: &str| s.chars().flat_map(char::to_uppercase).collect::<String>();
    a.eq_ignore_ascii_case(b) || upper(a) == upper(b)
}

/// Suma que une un nombre largo con su entrada corta.
fn short_checksum(short: &[u8]) -> u8 {
    short[..11]
        .iter()
        .fold(0u8, |sum, &c| sum.rotate_right(1).wrapping_add(c))
}

fn is_short_char(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"$%'-_@~`!(){}^#&".contains(&c)
}

/// Nombre 8.3 exacto, si el nombre ya tiene esa forma.
fn exact_short_name(name: &str) -> Option<[u8; 11]> {
    let (base, extension) = name.split_once('.').unwrap_or((name, ""));
    let fits = |part: &str, max| part.len() <= max && part.bytes().all(is_short_char);
    if base.is_empty() || !fits(base, 8) || !fits(extension, 3) {
        return None;
    }
    if extension.is_empty() && name.contains('.') {
        return None;
    }
    let mut short = [b' '; 11];
    short[..base.len()].copy_from_slice(base.as_bytes());
    short[8..8 + extension.len()].copy_from_slice(extension.as_bytes());
    Some(short)
}

/// Nombre 8.3 inventado (`NOMBRE~1.EXT`) que no esté en uso.
fn make_short_name(name: &str, used: &[[u8; 11]]) -> Result<[u8; 11]> {
    let clean = |part: &str, max| -> Vec<u8> {
        part.chars()
            .filter(|c| !matches!(c, ' ' | '.'))
            .map(|c| c.to_ascii_uppercase())
            .map(|c| {
                if c.is_ascii() && is_short_char(c as u8) {
                    c as u8
                } else {
                    b'_'
                }
            })
            .take(max)
            .collect()
    };
    let (base, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let (base, extension) = (clean(base, 8), clean(extension, 3));
    for number in 1..1_000_000 {
        let tail = alloc::format!("~{number}");
        let kept = base.len().min(8 - tail.len());
        let mut short = [b' '; 11];
        short[..kept].copy_from_slice(&base[..kept]);
        short[kept..kept + tail.len()].copy_from_slice(tail.as_bytes());
        short[8..8 + extension.len()].copy_from_slice(&extension);
        if !used.contains(&short) {
            return Ok(short);
        }
    }
    Err(Status::DISK_FULL)
}

fn decode_short_name(raw: &[u8]) -> String {
    let part = |bytes: &[u8]| -> String {
        let text = bytes.trim_ascii_end();
        text.iter()
            .map(|&c| if c.is_ascii() { c as char } else { '_' })
            .collect()
    };
    let (mut base, mut extension) = (part(&raw[..8]), part(&raw[8..11]));
    // Windows marca aquí los nombres cortos escritos en minúsculas.
    if raw[12] & 0x08 != 0 {
        base.make_ascii_lowercase();
    }
    if raw[12] & 0x10 != 0 {
        extension.make_ascii_lowercase();
    }
    if !extension.is_empty() {
        base.push('.');
        base += &extension;
    }
    base
}

impl Volume {
    /// Abre el volumen del disco. Si el disco está en blanco, le da formato.
    pub fn mount(mut disk: Disk) -> Result<Self> {
        let mut sector = [0; SECTOR];
        disk.read(0, &mut sector)?;
        if sector.iter().all(|&byte| byte == 0) {
            format(&mut disk)?;
            disk.read(0, &mut sector)?;
        }
        if sector[510..] != [0x55, 0xAA] {
            return Err(Status::FILE_CORRUPT);
        }
        // Primera partición FAT32 de la tabla.
        let start = (0..4)
            .map(|i| &sector[446 + 16 * i..][..16])
            .find(|partition| matches!(partition[4], 0x0B | 0x0C))
            .map(|partition| u32_at(partition, 8))
            .ok_or(Status::FILE_CORRUPT)?;

        let mut boot = [0; SECTOR];
        disk.read(start, &mut boot)?;
        let sectors_per_cluster = boot[13] as u32;
        let reserved = u16_at(&boot, 14) as u32;
        let fat_count = boot[16] as u32;
        let total = u32_at(&boot, 32);
        let fat_sectors = u32_at(&boot, 36);
        let root = u32_at(&boot, 44);
        let overhead = fat_sectors
            .checked_mul(fat_count)
            .and_then(|sectors| sectors.checked_add(reserved));
        let data = overhead.and_then(|sectors| total.checked_sub(sectors));
        let valid = boot[510..] == [0x55, 0xAA]
            && u16_at(&boot, 11) as usize == SECTOR
            && sectors_per_cluster.is_power_of_two()
            && fat_count > 0
            && u16_at(&boot, 22) == 0
            && start
                .checked_add(total)
                .is_some_and(|end| end <= disk.sectors);
        let (true, Some(overhead), Some(data)) = (valid, overhead, data) else {
            return Err(Status::FILE_CORRUPT);
        };
        let cluster_count = data / sectors_per_cluster;
        let described = fat_sectors as u64 * (SECTOR as u64 / 4);
        if cluster_count < MIN_CLUSTERS || described < cluster_count as u64 + 2 {
            return Err(Status::FILE_CORRUPT);
        }

        let tables = Tables {
            start: start + reserved,
            sectors: fat_sectors,
            count: fat_count,
        };
        // En un disco de otro, delante de la partición puede haber algo suyo.
        let own = boot[3..11] == *MAKER && start >= journal::RESERVED;
        let mut volume = Self {
            journal: Journal::open(disk, tables, own)?,
            sectors_per_cluster,
            fat_start: tables.start,
            data_start: start + overhead,
            cluster_count,
            root,
            fat_cache: (0, [0; SECTOR]),
            fat_dirty: false,
            chains: Vec::new(),
            next_free: FIRST_CLUSTER,
            released: BTreeMap::new(),
        };
        volume.check_cluster(root)?;
        volume.load_fat(root)?;
        Ok(volume)
    }

    /// Guarda todos los cambios de una vez. Cuando vuelve, ya no se pierden.
    pub fn flush(&mut self) -> Result {
        self.sync_fat();
        self.journal.commit()?;
        self.released.clear();
        Ok(())
    }

    /// Guarda lo que haya cambiado desde la última vez. Hay que llamarla cada poco.
    pub fn tick(&mut self) -> Result {
        self.sync_fat();
        self.journal.tick()?;
        self.released.clear();
        Ok(())
    }

    /// Guarda todo y deja el disco como lo espera cualquier otro sistema.
    pub fn finish(&mut self) -> Result {
        self.flush()?;
        self.journal.finish()
    }

    /// Guarda si se han juntado muchos cambios. Solo entre una operación y otra, o en un
    /// punto en el que un corte no dejaría nada a medias.
    fn flush_if_many(&mut self) -> Result {
        if self.journal.has_many() {
            self.flush()?;
        }
        Ok(())
    }

    /// Hace una operación y, si no encuentra sitio pero guardando se consigue más, la
    /// repite.
    fn with_room<T>(&mut self, mut action: impl FnMut(&mut Self) -> Result<T>) -> Result<T> {
        let result = action(self);
        if matches!(result, Err(Status::DISK_FULL)) && !self.released.is_empty() {
            self.flush()?;
            return action(self);
        }
        result
    }

    /// Deja de usar el volumen y devuelve el disco.
    pub fn unmount(mut self) -> Result<Disk> {
        self.finish()?;
        Ok(self.journal.into_disk())
    }

    /// Grupos que tiene y sectores de cada uno.
    pub fn geometry(&self) -> (u32, u32) {
        (self.cluster_count, self.sectors_per_cluster)
    }

    pub fn capacity(&self) -> u64 {
        self.cluster_count as u64 * self.cluster_size() as u64
    }

    /// La carpeta raíz no tiene entrada en ninguna otra.
    pub fn root(&self) -> Entry {
        Entry {
            name: String::new(),
            attributes: DIRECTORY,
            size: 0,
            created: 0,
            modified: 0,
            location: Location {
                directory: 0,
                index: 0,
            },
            first: self.root,
            long_entries: 0,
        }
    }

    pub fn is_root(entry: &Entry) -> bool {
        entry.location.directory == 0
    }

    fn cluster_size(&self) -> usize {
        self.sectors_per_cluster as usize * SECTOR
    }

    fn sector_of(&self, cluster: u32) -> u32 {
        self.data_start + (cluster - FIRST_CLUSTER) * self.sectors_per_cluster
    }

    // --- Tabla de grupos ---

    fn check_cluster(&self, cluster: u32) -> Result<u32> {
        let valid = FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count;
        if valid.contains(&cluster) {
            Ok(cluster)
        } else {
            Err(Status::FILE_CORRUPT)
        }
    }

    /// Trae a la caché el sector de la tabla que describe un grupo y devuelve la
    /// posición de su entrada.
    fn load_fat(&mut self, cluster: u32) -> Result<usize> {
        let sector = self.fat_start + cluster / (SECTOR as u32 / 4);
        if self.fat_cache.0 != sector {
            self.sync_fat();
            // Mientras se lee, la caché no vale para ningún sector.
            self.fat_cache.0 = 0;
            self.journal.read(sector, &mut self.fat_cache.1)?;
            self.fat_cache.0 = sector;
        }
        Ok(cluster as usize % (SECTOR / 4) * 4)
    }

    fn fat(&mut self, cluster: u32) -> Result<u32> {
        let at = self.load_fat(cluster)?;
        Ok(u32_at(&self.fat_cache.1, at) & 0x0FFF_FFFF)
    }

    fn set_fat(&mut self, cluster: u32, value: u32) -> Result {
        let at = self.load_fat(cluster)?;
        // Los cuatro bits altos están reservados y hay que conservarlos.
        let old = u32_at(&self.fat_cache.1, at);
        put32(&mut self.fat_cache.1, at, old & 0xF000_0000 | value);
        self.fat_dirty = true;
        // Uno libre no es de ningún archivo.
        if old & 0x0FFF_FFFF != 0 {
            self.chains.retain(|chain| !chain.has(cluster));
        }
        Ok(())
    }

    /// Pasa los cambios de la caché a los que hay que guardar.
    fn sync_fat(&mut self) {
        if self.fat_dirty {
            self.journal.change(self.fat_cache.0, &self.fat_cache.1);
            self.fat_dirty = false;
        }
    }

    /// Grupo siguiente de un archivo, o `None` si es el último.
    fn next(&mut self, cluster: u32) -> Result<Option<u32>> {
        match self.fat(cluster)? {
            0x0FFF_FFF8.. => Ok(None),
            next => self.check_cluster(next).map(Some),
        }
    }

    /// Todos los grupos de un archivo.
    fn chain(&mut self, first: u32) -> Result<Vec<u32>> {
        let mut clusters = Vec::new();
        let mut current = match first {
            0 => None,
            first => Some(self.check_cluster(first)?),
        };
        while let Some(cluster) = current {
            // Si hay más que en el volumen, la cadena se muerde la cola.
            if clusters.len() >= self.cluster_count as usize {
                return Err(Status::FILE_CORRUPT);
            }
            clusters.push(cluster);
            current = self.next(cluster)?;
        }
        Ok(clusters)
    }

    /// Lo mismo, sin volver a recorrerla si es de los últimos que se han usado.
    fn known_chain(&mut self, first: u32) -> Result<Arc<Vec<u32>>> {
        let mut chains = self.chains.iter();
        if let Some(at) = chains.rposition(|chain| chain.clusters.first() == Some(&first)) {
            self.chains[at..].rotate_left(1);
            return Ok(self.chains[self.chains.len() - 1].clusters.clone());
        }
        let clusters = Arc::new(self.chain(first)?);
        self.remember(&clusters);
        Ok(clusters)
    }

    /// Recuerda los grupos de un archivo, y olvida los que llevan más tiempo sin usarse.
    fn remember(&mut self, clusters: &Arc<Vec<u32>>) {
        const FILES: usize = 32;
        /// Entre todos, salvo que el último ya tenga más: es 1 MB.
        const CLUSTERS: usize = 256 << 10;
        let Some(first) = clusters.first() else {
            return;
        };
        self.chains
            .retain(|chain| chain.clusters.first() != Some(first));
        self.chains.push(Chain::new(clusters.clone()));
        let mut total = 0;
        let kept = self.chains.iter().rev().take(FILES).take_while(|chain| {
            total += chain.clusters.len();
            total <= CLUSTERS
        });
        let kept = kept.count().max(1);
        self.chains.drain(..self.chains.len() - kept);
    }

    /// Reserva un grupo y lo engancha detrás de `previous`.
    fn allocate(&mut self, previous: Option<u32>) -> Result<u32> {
        for i in 0..self.cluster_count {
            let offset = (self.next_free - FIRST_CLUSTER + i) % self.cluster_count;
            let cluster = FIRST_CLUSTER + offset;
            if self.fat(cluster)? == 0 && !self.is_released(cluster) {
                self.set_fat(cluster, END_OF_CHAIN)?;
                if let Some(previous) = previous {
                    self.set_fat(previous, cluster)?;
                }
                self.next_free = cluster;
                return Ok(cluster);
            }
        }
        Err(Status::DISK_FULL)
    }

    fn allocate_zeroed(&mut self, previous: Option<u32>) -> Result<u32> {
        let cluster = self.allocate(previous)?;
        let zeros = alloc::vec![0; self.cluster_size()];
        self.journal.write(self.sector_of(cluster), &zeros)?;
        Ok(cluster)
    }

    fn is_released(&self, cluster: u32) -> bool {
        let before = self.released.range(..=cluster).next_back();
        before.is_some_and(|(_, &end)| cluster < end)
    }

    fn free(&mut self, cluster: u32) -> Result {
        self.set_fat(cluster, 0)?;
        self.next_free = self.next_free.min(cluster);
        match self.released.range_mut(..=cluster).next_back() {
            Some((_, end)) if *end == cluster => *end += 1,
            _ => {
                self.released.insert(cluster, cluster + 1);
            }
        }
        Ok(())
    }

    /// Libera los grupos de algo que ya no está en ninguna carpeta. Si son muchos se
    /// guarda por el camino, y un corte solo dejaría ocupados los que falten.
    fn free_chain(&mut self, first: u32) -> Result {
        let mut chain = self.chain(first)?;
        while !chain.is_empty() {
            self.free_last(&mut chain, 0)?;
            self.flush_if_many()?;
        }
        Ok(())
    }

    /// Libera unos cuantos de los últimos grupos, sin pasar de `keep`.
    fn free_last(&mut self, chain: &mut Vec<u32>, keep: usize) -> Result {
        let end = keep.max(chain.len().saturating_sub(FREE_STEP));
        for cluster in chain.drain(end..) {
            self.free(cluster)?;
        }
        match chain.last() {
            Some(&last) => self.set_fat(last, END_OF_CHAIN),
            None => Ok(()),
        }
    }

    /// Grupos libres; recorre toda la tabla.
    pub fn free_clusters(&mut self) -> Result<u32> {
        let mut free = 0;
        for cluster in FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count {
            free += (self.fat(cluster)? == 0) as u32;
        }
        Ok(free)
    }

    // --- Contenido de los archivos ---

    /// Traduce un rango de un archivo a trozos contiguos del disco.
    fn segments(&self, chain: &[u32], offset: usize, length: usize) -> Result<Vec<Segment>> {
        let cluster_size = self.cluster_size();
        let mut segments: Vec<Segment> = Vec::new();
        let (mut at, end) = (offset, offset + length);
        while at < end {
            let cluster = *chain.get(at / cluster_size).ok_or(Status::FILE_CORRUPT)?;
            let inside = at % cluster_size;
            let count = (cluster_size - inside).min(end - at);
            let sector = self.sector_of(cluster) + (inside / SECTOR) as u32;
            let skip = inside % SECTOR;
            match segments.last_mut() {
                Some(last)
                    if (last.skip + last.length).is_multiple_of(SECTOR)
                        && last.sector + ((last.skip + last.length) / SECTOR) as u32 == sector =>
                {
                    last.length += count;
                }
                _ => segments.push(Segment {
                    sector,
                    skip,
                    length: count,
                }),
            }
            at += count;
        }
        Ok(segments)
    }

    fn read_range(&mut self, chain: &[u32], offset: usize, mut buffer: &mut [u8]) -> Result {
        for segment in self.segments(chain, offset, buffer.len())? {
            let (part, rest) = buffer.split_at_mut(segment.length);
            buffer = rest;
            self.read_segment(&segment, part)?;
        }
        Ok(())
    }

    fn read_segment(&mut self, segment: &Segment, part: &mut [u8]) -> Result {
        /// Lo que se puede leer de más para no pedir los bordes aparte: cada orden al disco
        /// cuesta casi lo mismo, mueva un sector o cien.
        const TOGETHER: usize = 256 << 10;
        let end = segment.skip + part.len();
        let aligned = segment.skip == 0 && end.is_multiple_of(SECTOR);
        if !aligned && (SECTOR + 1..=TOGETHER).contains(&end) {
            let mut whole = alloc::vec![0; end.next_multiple_of(SECTOR)];
            self.journal.read(segment.sector, &mut whole)?;
            part.copy_from_slice(&whole[segment.skip..end]);
            return Ok(());
        }
        let mut sector = [0; SECTOR];
        let (mut number, mut part) = (segment.sector, part);
        if segment.skip != 0 {
            let (head, rest) = part.split_at_mut(part.len().min(SECTOR - segment.skip));
            self.journal.read(number, &mut sector)?;
            head.copy_from_slice(&sector[segment.skip..segment.skip + head.len()]);
            (number, part) = (number + 1, rest);
        }
        let whole = part.len() / SECTOR * SECTOR;
        let (middle, tail) = part.split_at_mut(whole);
        self.journal.read(number, middle)?;
        if !tail.is_empty() {
            self.journal
                .read(number + (whole / SECTOR) as u32, &mut sector)?;
            tail.copy_from_slice(&sector[..tail.len()]);
        }
        Ok(())
    }

    fn write_range(&mut self, chain: &[u32], offset: usize, mut data: &[u8]) -> Result {
        for segment in self.segments(chain, offset, data.len())? {
            let (part, rest) = data.split_at(segment.length);
            data = rest;
            self.write_segment(&segment, part)?;
        }
        Ok(())
    }

    fn write_segment(&mut self, segment: &Segment, part: &[u8]) -> Result {
        let mut sector = [0; SECTOR];
        let (mut number, mut part) = (segment.sector, part);
        if segment.skip != 0 {
            let (head, rest) = part.split_at(part.len().min(SECTOR - segment.skip));
            self.journal.read(number, &mut sector)?;
            sector[segment.skip..segment.skip + head.len()].copy_from_slice(head);
            self.journal.write(number, &sector)?;
            (number, part) = (number + 1, rest);
        }
        let whole = part.len() / SECTOR * SECTOR;
        let (middle, tail) = part.split_at(whole);
        self.journal.write(number, middle)?;
        if !tail.is_empty() {
            let last = number + (whole / SECTOR) as u32;
            self.journal.read(last, &mut sector)?;
            sector[..tail.len()].copy_from_slice(tail);
            self.journal.write(last, &sector)?;
        }
        Ok(())
    }

    /// Como `write_range`, para el contenido de las carpetas: se guarda con lo demás.
    fn change_range(&mut self, chain: &[u32], offset: usize, mut data: &[u8]) -> Result {
        for segment in self.segments(chain, offset, data.len())? {
            let (mut number, mut skip) = (segment.sector, segment.skip);
            let (mut part, rest) = data.split_at(segment.length);
            data = rest;
            while !part.is_empty() {
                let (piece, rest) = part.split_at(part.len().min(SECTOR - skip));
                let mut sector = [0; SECTOR];
                self.journal.read(number, &mut sector)?;
                sector[skip..skip + piece.len()].copy_from_slice(piece);
                self.journal.change(number, &sector);
                (number, skip, part) = (number + 1, 0, rest);
            }
        }
        Ok(())
    }

    /// Lee desde `offset` y devuelve cuántos bytes había.
    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let available = (entry.size as u64).saturating_sub(offset);
        let count = available.min(buffer.len() as u64) as usize;
        if count > 0 {
            let chain = self.known_chain(entry.first)?;
            self.read_range(&chain, offset as usize, &mut buffer[..count])?;
        }
        Ok(count)
    }

    /// Escribe en `offset`, alargando el archivo si hace falta.
    pub fn write(&mut self, entry: &mut Entry, offset: u64, data: &[u8]) -> Result {
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or(Status::DISK_FULL)?;
        if data.is_empty() {
            return Ok(());
        }
        if end > entry.size as u64 {
            self.with_room(|volume| volume.resize(entry, end, offset))?;
        }
        let chain = self.known_chain(entry.first)?;
        self.write_range(&chain, offset as usize, data)?;
        entry.modified = time::now();
        self.update(entry)
    }

    /// Cambia el tamaño. Lo que crezca queda a cero.
    pub fn set_size(&mut self, entry: &mut Entry, size: u64) -> Result {
        self.with_room(|volume| volume.resize(entry, size, size))?;
        self.flush_if_many()
    }

    /// Al crecer, llena de ceros solo hasta `zero_until`, que es desde donde quien llama
    /// va a escribir.
    fn resize(&mut self, entry: &mut Entry, size: u64, zero_until: u64) -> Result {
        let new_size = u32::try_from(size).map_err(|_| Status::DISK_FULL)?;
        let mut chain = Arc::unwrap_or_clone(self.known_chain(entry.first)?);
        let old_clusters = chain.len();
        let wanted = (new_size as usize).div_ceil(self.cluster_size());
        // Para lo grande se mira antes si cabe: reservar cuesta mucho más que contar.
        let growth = wanted.saturating_sub(old_clusters);
        if growth > COUNT_FIRST && growth > self.free_clusters()? as usize {
            return Err(Status::DISK_FULL);
        }
        while chain.len() < wanted {
            match self.allocate(chain.last().copied()) {
                Ok(cluster) => chain.push(cluster),
                Err(error) => {
                    // Si no cabe, se queda como estaba.
                    self.cut_chain(entry, &mut chain, old_clusters)?;
                    return Err(error);
                }
            }
            if self.journal.has_many() {
                // Tras un corte le sobrarían grupos, pero no se perderían.
                entry.first = chain[0];
                self.store(entry)?;
                self.flush()?;
            }
        }
        self.cut_chain(entry, &mut chain, wanted)?;
        entry.first = if wanted == 0 { 0 } else { chain[0] };
        let chain = Arc::new(chain);
        self.remember(&chain);

        let mut at = entry.size as u64;
        let zero_end = zero_until.min(size);
        let zeros = [0; 4096];
        while at < zero_end {
            let count = (zero_end - at).min(zeros.len() as u64) as usize;
            self.write_range(&chain, at as usize, &zeros[..count])?;
            at += count as u64;
        }
        entry.size = new_size;
        entry.modified = time::now();
        self.store(entry)
    }

    /// Libera los grupos de un archivo a partir de `keep`, de atrás adelante: si hay que
    /// guardar por el camino, el archivo solo es más corto.
    fn cut_chain(&mut self, entry: &mut Entry, chain: &mut Vec<u32>, keep: usize) -> Result {
        while chain.len() > keep {
            self.free_last(chain, keep)?;
            entry.first = chain.first().copied().unwrap_or(0);
            let room = chain.len() * self.cluster_size();
            entry.size = entry.size.min(room.try_into().unwrap_or(u32::MAX));
            self.store(entry)?;
            self.flush_if_many()?;
        }
        Ok(())
    }

    // --- Carpetas ---

    fn read_directory(&mut self, first: u32) -> Result<(Vec<u32>, Vec<u8>)> {
        let chain = self.chain(first)?;
        let size = chain.len() * self.cluster_size();
        if size > MAX_DIRECTORY {
            return Err(Status::FILE_CORRUPT);
        }
        let mut data = alloc::vec![0; size];
        self.read_range(&chain, 0, &mut data)?;
        Ok((chain, data))
    }

    /// Contenido de una carpeta, con `.` y `..` si los tiene.
    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        let (_, data) = self.read_directory(directory.first)?;
        let mut entries = Vec::new();
        // Nombre largo que se está reuniendo, de la última parte a la primera.
        let mut long: Vec<u16> = Vec::new();
        let (mut expected, mut checksum, mut count) = (0, 0, 0);
        for (index, raw) in data.as_chunks::<ENTRY>().0.iter().enumerate() {
            if raw[0] == 0 {
                break;
            }
            if raw[0] == DELETED {
                expected = 0;
                long.clear();
                continue;
            }
            if raw[11] == LONG_NAME {
                let order = raw[0] & 0x3F;
                if raw[0] & 0x40 != 0 {
                    long.clear();
                    (expected, checksum, count) = (order, raw[13], order as u32);
                }
                if order == 0 || order != expected || raw[13] != checksum {
                    expected = 0;
                    long.clear();
                    continue;
                }
                let part = LONG_OFFSETS.map(|at| u16_at(raw, at));
                long.splice(0..0, part);
                expected -= 1;
                // Cero indica que solo falta la entrada corta.
                continue;
            }
            let complete = !long.is_empty() && expected == 0 && short_checksum(raw) == checksum;
            let name = if complete {
                let end = long.iter().position(|&c| c == 0).unwrap_or(long.len());
                String::from_utf16_lossy(&long[..end])
            } else {
                decode_short_name(raw)
            };
            let long_entries = if complete { count } else { 0 };
            long.clear();
            if raw[11] & VOLUME_LABEL != 0 {
                continue;
            }
            entries.push(Entry {
                name,
                attributes: raw[11],
                size: u32_at(raw, 28),
                created: decode_time(u16_at(raw, 16), u16_at(raw, 14)),
                modified: decode_time(u16_at(raw, 24), u16_at(raw, 22)),
                location: Location {
                    directory: directory.first,
                    index: index as u32,
                },
                first: (u16_at(raw, 20) as u32) << 16 | u16_at(raw, 26) as u32,
                long_entries,
            });
        }
        Ok(entries)
    }

    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        let entries = self.list(directory)?;
        Ok(entries
            .into_iter()
            .find(|entry| same_name(&entry.name, name)))
    }

    /// Crea un archivo o una carpeta. El nombre no debe existir ya.
    pub fn create(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        let entry = self.with_room(|volume| volume.add(parent, name, attributes))?;
        self.flush_if_many()?;
        Ok(entry)
    }

    fn add(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        if !is_valid_name(name) {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        let now = time::now();
        let mut entry = Entry {
            name: name.into(),
            attributes,
            size: 0,
            created: now,
            modified: now,
            location: parent.location,
            first: 0,
            long_entries: 0,
        };
        if attributes & DIRECTORY != 0 {
            entry.first = self.allocate_zeroed(None)?;
            let dots = Self::dots(&entry, parent);
            self.change_range(&[entry.first], 0, &dots)?;
        }
        let first = entry.first;
        let result = self.link(parent, entry);
        if result.is_err() {
            self.free_chain(first)?;
        }
        result
    }

    /// Las dos primeras entradas de una carpeta: ella misma y la superior.
    fn dots(entry: &Entry, parent: &Entry) -> [u8; ENTRY * 2] {
        // Para «..», la carpeta raíz se indica con un cero.
        let parent_cluster = if Self::is_root(parent) {
            0
        } else {
            parent.first
        };
        let mut dots = [0; ENTRY * 2];
        for (raw, (name, cluster)) in dots.as_chunks_mut::<ENTRY>().0.iter_mut().zip([
            (b".          ", entry.first),
            (b"..         ", parent_cluster),
        ]) {
            raw[..11].copy_from_slice(name);
            let entry = Entry {
                attributes: DIRECTORY,
                size: 0,
                first: cluster,
                ..entry.clone()
            };
            encode_entry(raw, &entry);
        }
        dots
    }

    /// Cambia un archivo de nombre o de carpeta. El nombre nuevo no debe existir,
    /// salvo que sea el suyo con otras mayúsculas o el de `replaced`, que se borra. Tras
    /// un corte está el de antes o el nuevo, enteros: nunca ninguno.
    pub fn rename(
        &mut self,
        entry: &Entry,
        parent: &Entry,
        name: &str,
        replaced: Option<&Entry>,
    ) -> Result<Entry> {
        let mut replaced = replaced.cloned();
        let renamed = self.with_room(|volume| {
            if let Some(replaced) = &replaced {
                volume.unlink(replaced)?;
            }
            let renamed = volume.relocate(entry, parent, name);
            if renamed.is_err()
                && let Some(replaced) = &mut replaced
            {
                // Se queda como estaba: cabe en el hueco que acaba de dejar.
                *replaced = volume.link(parent, replaced.clone())?;
            }
            renamed
        })?;
        if let Some(replaced) = replaced {
            self.free_chain(replaced.first)?;
        }
        self.flush_if_many()?;
        Ok(renamed)
    }

    fn relocate(&mut self, entry: &Entry, parent: &Entry, name: &str) -> Result<Entry> {
        if !is_valid_name(name) {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        // Primero se crea la entrada nueva: si algo falla, no se pierde nada.
        let renamed = Entry {
            name: name.into(),
            ..entry.clone()
        };
        let renamed = self.link(parent, renamed)?;
        if entry.is_directory() && entry.location.directory != parent.first {
            let dots = Self::dots(&renamed, parent);
            self.change_range(&[entry.first], 0, &dots)?;
        }
        self.unlink(entry)?;
        Ok(renamed)
    }

    /// Apunta en una carpeta un archivo que ya tiene sus datos.
    fn link(&mut self, parent: &Entry, mut entry: Entry) -> Result<Entry> {
        let name = entry.name.as_str();
        let (mut chain, mut data) = self.read_directory(parent.first)?;
        let used: Vec<[u8; 11]> = data
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .take_while(|raw| raw[0] != 0)
            .filter(|raw| raw[0] != DELETED && raw[11] != LONG_NAME)
            .filter_map(|raw| raw[..11].try_into().ok())
            .collect();

        let exact = exact_short_name(name).filter(|short| !used.contains(short));
        let (short, long): (_, Vec<u16>) = match exact {
            Some(short) => (short, Vec::new()),
            None => (make_short_name(name, &used)?, name.encode_utf16().collect()),
        };
        let long_entries = long.len().div_ceil(LONG_CHARS);
        let needed = long_entries + 1;

        // Primer tramo libre en el que quepan todas las entradas seguidas.
        let is_free = |raw: &[u8]| raw[0] == 0 || raw[0] == DELETED;
        let mut run = 0;
        let mut start = None;
        for (index, raw) in data.as_chunks::<ENTRY>().0.iter().enumerate() {
            run = if is_free(raw) { run + 1 } else { 0 };
            if run == needed {
                start = Some(index + 1 - needed);
                break;
            }
        }
        let start = start.unwrap_or(data.len() / ENTRY - run);
        while data.len() < (start + needed) * ENTRY {
            if data.len() + self.cluster_size() > MAX_DIRECTORY {
                return Err(Status::DISK_FULL);
            }
            let last = chain.last().copied();
            chain.push(self.allocate_zeroed(last)?);
            data.resize(data.len() + self.cluster_size(), 0);
        }

        entry.location = Location {
            directory: parent.first,
            index: (start + long_entries) as u32,
        };
        entry.long_entries = long_entries as u32;

        let mut raw = alloc::vec![0; needed * ENTRY];
        let checksum = short_checksum(&short);
        for (position, raw) in raw
            .as_chunks_mut::<ENTRY>()
            .0
            .iter_mut()
            .take(long_entries)
            .enumerate()
        {
            // Se guardan al revés, y la primera lleva una marca.
            let order = long_entries - position;
            raw[0] = order as u8 | if position == 0 { 0x40 } else { 0 };
            raw[11] = LONG_NAME;
            raw[13] = checksum;
            let part = &long[(order - 1) * LONG_CHARS..];
            for (i, at) in LONG_OFFSETS.into_iter().enumerate() {
                // Tras el nombre va un nulo, y el resto se rellena con unos.
                let c = part.get(i).copied();
                put16(
                    raw,
                    at,
                    c.unwrap_or(if i == part.len() { 0 } else { 0xFFFF }),
                );
            }
        }
        let last = &mut raw[long_entries * ENTRY..];
        last[..11].copy_from_slice(&short);
        encode_entry(last, &entry);
        self.change_range(&chain, start * ENTRY, &raw)?;
        Ok(entry)
    }

    /// Cambia los datos de una entrada, salvo el nombre.
    pub fn update(&mut self, entry: &Entry) -> Result {
        self.store(entry)?;
        self.flush_if_many()
    }

    /// Convierte un archivo o una carpeta, que tienen que estar vacíos, en un enlace.
    pub fn set_link(&mut self, entry: &mut Entry, data: &[u8]) -> Result {
        let mut link = Entry {
            attributes: entry.attributes & !DIRECTORY | LINK,
            first: 0,
            size: 0,
            ..entry.clone()
        };
        if entry.is_directory() {
            link.attributes |= FOLDER_LINK;
        }
        if let Err(error) = self.write(&mut link, 0, data) {
            // Se queda como estaba, sin lo que se haya reservado.
            self.store(entry)?;
            self.free_chain(link.first)?;
            return Err(error);
        }
        // Los puntos de la carpeta ya no son de nadie.
        self.free_chain(entry.first)?;
        *entry = link;
        self.flush_if_many()
    }

    fn store(&mut self, entry: &Entry) -> Result {
        if Self::is_root(entry) {
            return Ok(());
        }
        let chain = self.chain(entry.location.directory)?;
        let at = entry.location.index as usize * ENTRY;
        let mut raw = [0; ENTRY];
        self.read_range(&chain, at, &mut raw)?;
        encode_entry(&mut raw, entry);
        self.change_range(&chain, at, &raw)
    }

    /// Borra un archivo, o una carpeta que ya esté vacía.
    pub fn remove(&mut self, entry: &Entry) -> Result {
        let mut entry = entry.clone();
        if !entry.is_directory() {
            let mut chain = self.chain(entry.first)?;
            self.cut_chain(&mut entry, &mut chain, 0)?;
        }
        self.unlink(&entry)?;
        self.free_chain(entry.first)?;
        self.flush_if_many()
    }

    /// Quita un archivo de su carpeta, sin tocar sus datos.
    fn unlink(&mut self, entry: &Entry) -> Result {
        let chain = self.chain(entry.location.directory)?;
        let last = entry.location.index;
        for index in last - entry.long_entries..=last {
            self.change_range(&chain, index as usize * ENTRY, &[DELETED])?;
        }
        Ok(())
    }

    pub fn is_empty(&mut self, directory: &Entry) -> Result<bool> {
        let entries = self.list(directory)?;
        Ok(entries
            .iter()
            .all(|e| matches!(e.name.as_str(), "." | "..")))
    }

    // --- Comprobación ---

    /// Recorre todo el volumen y dice qué tiene mal. Lista vacía: nada.
    pub fn check(&mut self) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let mut used = alloc::vec![false; (FIRST_CLUSTER + self.cluster_count) as usize];
        // Cada carpeta, con el primer grupo de la que la contiene.
        let mut folders = alloc::vec![(String::from("C:"), self.root(), 0)];
        while let Some((path, folder, parent)) = folders.pop() {
            let mut names: Vec<String> = Vec::new();
            self.check_chain(&path, folder.first, &mut used, &mut problems)?;
            let Ok(entries) = self.list(&folder) else {
                problems.push(alloc::format!("{path}: no se puede leer"));
                continue;
            };
            for entry in entries {
                let path = alloc::format!("{path}\\{}", entry.name);
                let own = match entry.name.as_str() {
                    "." => Some(folder.first),
                    ".." => Some(parent),
                    _ => None,
                };
                if let Some(expected) = own {
                    if entry.first != expected {
                        problems.push(alloc::format!("{path}: lleva a otro sitio"));
                    }
                    continue;
                }
                if names.iter().any(|name| same_name(name, &entry.name)) {
                    problems.push(alloc::format!("{path}: está dos veces"));
                }
                names.push(entry.name.clone());
                if entry.is_directory() {
                    let parent = if Self::is_root(&folder) {
                        0
                    } else {
                        folder.first
                    };
                    folders.push((path, entry, parent));
                    continue;
                }
                let clusters = self.check_chain(&path, entry.first, &mut used, &mut problems)?;
                if clusters * self.cluster_size() < entry.size as usize {
                    problems.push(alloc::format!("{path}: le faltan datos"));
                }
            }
        }
        let mut lost = 0;
        for cluster in FIRST_CLUSTER..FIRST_CLUSTER + self.cluster_count {
            lost += (self.fat(cluster)? != 0 && !used[cluster as usize]) as u32;
        }
        if lost > 0 {
            problems.push(alloc::format!("{lost} grupos ocupados que no son de nadie"));
        }
        Ok(problems)
    }

    /// Apunta como usados los grupos de un archivo y devuelve cuántos son.
    fn check_chain(
        &mut self,
        path: &str,
        first: u32,
        used: &mut [bool],
        problems: &mut Vec<String>,
    ) -> Result<usize> {
        let Ok(chain) = self.chain(first) else {
            problems.push(alloc::format!("{path}: no se sabe dónde están sus datos"));
            return Ok(0);
        };
        for &cluster in &chain {
            if core::mem::replace(&mut used[cluster as usize], true) {
                problems.push(alloc::format!("{path}: comparte datos con otro"));
                break;
            }
        }
        Ok(chain.len())
    }
}

/// Rellena todos los campos de una entrada menos el nombre.
fn encode_entry(raw: &mut [u8], entry: &Entry) {
    let (created, modified) = (encode_time(entry.created), encode_time(entry.modified));
    raw[11] = entry.attributes;
    put16(raw, 14, created.1);
    put16(raw, 16, created.0);
    put16(raw, 18, modified.0); // último acceso
    put16(raw, 20, (entry.first >> 16) as u16);
    put16(raw, 22, modified.1);
    put16(raw, 24, modified.0);
    put16(raw, 26, entry.first as u16);
    put32(raw, 28, entry.size);
}

/// Crea una partición FAT32 que ocupa todo el disco.
fn format(disk: &mut Disk) -> Result {
    const START: u32 = journal::RESERVED;
    const RESERVED: u32 = 32;
    const FATS: u32 = 2;
    const INFO_SECTOR: u32 = 1;
    const BACKUP_SECTOR: u32 = 6;

    let total = disk.sectors.checked_sub(START).ok_or(Status::DISK_FULL)?;
    // Tamaños de grupo recomendados por Microsoft.
    let sectors_per_cluster = match total {
        0..=532_480 => 1,
        532_481..=16_777_216 => 8,
        16_777_217..=33_554_432 => 16,
        33_554_433..=67_108_864 => 32,
        _ => 64,
    };
    let per_fat_sector = (256 * sectors_per_cluster + FATS) / 2;
    let fat_sectors = total.saturating_sub(RESERVED).div_ceil(per_fat_sector);
    let used = RESERVED + FATS * fat_sectors;
    let clusters = total.saturating_sub(used) / sectors_per_cluster;
    if clusters < MIN_CLUSTERS {
        return Err(Status::DISK_FULL);
    }

    // La tabla de particiones va al final: si algo falla antes, el disco sigue
    // en blanco y se puede volver a intentar.
    let mut boot = [0; SECTOR];
    boot[..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    boot[3..11].copy_from_slice(MAKER);
    put16(&mut boot, 11, SECTOR as u16);
    boot[13] = sectors_per_cluster as u8;
    put16(&mut boot, 14, RESERVED as u16);
    boot[16] = FATS as u8;
    boot[21] = 0xF8; // disco fijo
    put16(&mut boot, 24, 63);
    put16(&mut boot, 26, 255);
    put32(&mut boot, 28, START);
    put32(&mut boot, 32, total);
    put32(&mut boot, 36, fat_sectors);
    put32(&mut boot, 44, FIRST_CLUSTER); // carpeta raíz
    put16(&mut boot, 48, INFO_SECTOR as u16);
    put16(&mut boot, 50, BACKUP_SECTOR as u16);
    boot[64] = 0x80;
    boot[66] = 0x29;
    put32(
        &mut boot,
        67,
        time::now() as u32 ^ (time::now() >> 32) as u32,
    );
    boot[71..82].copy_from_slice(b"NO NAME    ");
    boot[82..90].copy_from_slice(b"FAT32   ");
    boot[510..].copy_from_slice(&[0x55, 0xAA]);

    let mut info = [0; SECTOR];
    put32(&mut info, 0, 0x4161_5252);
    put32(&mut info, 484, 0x6141_7272);
    put32(&mut info, 488, u32::MAX); // espacio libre sin calcular
    put32(&mut info, 492, u32::MAX);
    put32(&mut info, 508, 0xAA55_0000);

    let zeros = alloc::vec![0; 128 * SECTOR];
    disk.write(journal::HEADER, &zeros[..SECTOR])?;
    let (mut at, end) = (START, START + used + sectors_per_cluster);
    while at < end {
        let count = (end - at).min(128);
        disk.write(at, &zeros[..count as usize * SECTOR])?;
        at += count;
    }
    for copy in [0, BACKUP_SECTOR] {
        disk.write(START + copy, &boot)?;
        disk.write(START + copy + INFO_SECTOR, &info)?;
    }
    let mut fat = [0; SECTOR];
    put32(&mut fat, 0, 0x0FFF_FFF8);
    put32(&mut fat, 4, END_OF_CHAIN);
    put32(&mut fat, 8, END_OF_CHAIN); // carpeta raíz, de un grupo
    for copy in 0..FATS {
        disk.write(START + RESERVED + copy * fat_sectors, &fat)?;
    }

    let mut table = [0; SECTOR];
    let partition = &mut table[446..462];
    partition[1..4].fill(0xFF); // sin dirección CHS: se usa la LBA
    partition[4] = 0x0C; // FAT32
    partition[5..8].fill(0xFF);
    put32(partition, 8, START);
    put32(partition, 12, total);
    table[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.write(0, &table)?;
    disk.flush()
}
