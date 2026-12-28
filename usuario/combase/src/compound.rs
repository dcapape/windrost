//! El formato de los documentos compuestos, el de los `.doc` antiguos y los `.msi`: un
//! archivo con carpetas y archivos dentro. Está descrito en [MS-CFB], de Microsoft.
//!
//! Se lee entero a la memoria y se escribe entero, sin huecos.

use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::cmp::Ordering;
use core::sync::atomic::AtomicBool;

pub const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// Con el nulo, lo que cabe en un nombre.
pub const NAME_ROOM: usize = 32;

const HEADER: usize = 512;
const ENTRY: usize = 128;
const MINI: usize = 64;
/// Lo que mide menos que esto va en trozos pequeños.
const CUTOFF: usize = 4096;
/// Cuántos trozos de la tabla caben en la cabecera.
const IN_HEADER: usize = 109;

const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;
const TABLE: u32 = 0xFFFF_FFFD;
const TABLE_OF_TABLES: u32 = 0xFFFF_FFFC;
const NOTHING: u32 = 0xFFFF_FFFF;

const STORAGE: u8 = 1;
const STREAM: u8 = 2;
const ROOT: u8 = 5;

#[derive(Clone, Default)]
pub struct About {
    pub name: Vec<u16>,
    pub class: [u8; 16],
    pub state: u32,
    /// Cuándo se hizo y cuándo se cambió.
    pub times: [u64; 2],
}

/// Una carpeta o un archivo de dentro.
pub struct Entry {
    pub is_storage: bool,
    pub about: Lock<About>,
    pub data: Lock<Vec<u8>>,
    pub children: Lock<Vec<Arc<Entry>>>,
    /// Alguien lo tiene abierto.
    pub is_open: AtomicBool,
    /// Se ha borrado.
    pub is_gone: AtomicBool,
}

impl Entry {
    pub fn new(is_storage: bool, about: About, data: Vec<u8>) -> Self {
        Self {
            is_storage,
            about: Lock::new(about),
            data: Lock::new(data),
            children: Lock::new(Vec::new()),
            is_open: AtomicBool::new(false),
            is_gone: AtomicBool::new(false),
        }
    }

    /// Una copia que no comparte nada.
    pub fn copy(&self) -> Self {
        let about = self.about.lock().clone();
        let data = self.data.lock().clone();
        let copy = Self::new(self.is_storage, about, data);
        *copy.children.lock() = self.copies();
        copy
    }

    fn copies(&self) -> Vec<Arc<Self>> {
        let children = self.children.lock();
        children
            .iter()
            .map(|child| Arc::new(child.copy()))
            .collect()
    }

    /// Pasa a tener lo mismo que otra, menos el nombre.
    pub fn assign(&self, other: &Self) {
        let children = other.copies();
        let about = other.about.lock().clone();
        let mut own = self.about.lock();
        let name = core::mem::take(&mut own.name);
        *own = About { name, ..about };
        drop(own);
        *self.children.lock() = children;
    }

    pub fn find(&self, name: &[u16]) -> Option<Arc<Self>> {
        let children = self.children.lock();
        let found = children
            .iter()
            .find(|child| same(&child.about.lock().name, name));
        found.cloned()
    }
}

fn upper(unit: u16) -> u16 {
    let Some(c) = char::from_u32(unit as u32) else {
        return unit;
    };
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(c), None) => u16::try_from(c as u32).unwrap_or(unit),
        _ => unit,
    }
}

/// El orden del formato: primero los cortos, y luego por las letras en mayúsculas.
fn order(one: &[u16], other: &[u16]) -> Ordering {
    let letters = |name: &[u16]| name.iter().map(|&unit| upper(unit)).collect::<Vec<_>>();
    let by_length = one.len().cmp(&other.len());
    by_length.then_with(|| letters(one).cmp(&letters(other)))
}

pub fn same(one: &[u16], other: &[u16]) -> bool {
    order(one, other) == Ordering::Equal
}

// Leer.

fn long(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn huge(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

struct Reader<'a> {
    data: &'a [u8],
    side: usize,
    table: Vec<u32>,
}

impl Reader<'_> {
    /// Un trozo. El último del archivo puede venir cortado.
    fn sector(&self, number: u32) -> Option<&[u8]> {
        let start = (number as usize).checked_add(1)?.checked_mul(self.side)?;
        let end = (start + self.side).min(self.data.len());
        self.data.get(start..end)
    }

    /// Los trozos que siguen a uno, uno detrás de otro.
    fn chain(&self, first: u32) -> Option<Vec<u8>> {
        let mut found = Vec::new();
        for number in follow(&self.table, first)? {
            let end = found.len() + self.side;
            found.extend_from_slice(self.sector(number)?);
            found.resize(end, 0);
        }
        Some(found)
    }
}

/// Los números de una cadena, o nada si da vueltas o se sale.
fn follow(table: &[u32], first: u32) -> Option<Vec<u32>> {
    let mut found = Vec::new();
    let mut next = first;
    while next != END {
        if found.len() > table.len() {
            return None;
        }
        found.push(next);
        next = *table.get(next as usize)?;
    }
    Some(found)
}

fn numbers(data: &[u8]) -> impl Iterator<Item = u32> + '_ {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|&bytes| u32::from_le_bytes(bytes))
}

/// Lee un documento entero. Nada si está mal hecho.
pub fn read(data: &[u8]) -> Option<Entry> {
    if data.get(..8)? != SIGNATURE {
        return None;
    }
    let shifts = long(data, 30)?;
    let (shift, mini_shift) = (shifts & 0xFFFF, shifts >> 16);
    if !matches!(shift, 9 | 12) || mini_shift != 6 {
        return None;
    }
    let mut reader = Reader {
        data,
        side: 1 << shift,
        table: Vec::new(),
    };
    // Dónde está la tabla: el principio va en la cabecera, y el resto en una cadena propia.
    let mut places: Vec<u32> = numbers(data.get(76..HEADER)?).collect();
    let mut next = long(data, 68)?;
    let most = data.len() / reader.side;
    let mut seen = 0;
    while next < TABLE_OF_TABLES {
        seen += 1;
        if seen > most {
            return None;
        }
        let mut part: Vec<u32> = numbers(reader.sector(next)?).collect();
        next = part.pop()?;
        places.extend(part);
    }
    let mut table = Vec::new();
    for place in places.into_iter().filter(|&place| place != FREE) {
        table.extend(numbers(reader.sector(place)?));
    }
    reader.table = table;

    let entries = reader.chain(long(data, 48)?)?;
    let cutoff = long(data, 56)? as u64;
    let root = entries.get(..ENTRY)?;
    let mini_data = match long(root, 116)? {
        END | FREE => Vec::new(),
        first => reader.chain(first)?,
    };
    let mini_table: Vec<u32> = match long(data, 60)? {
        END | FREE => Vec::new(),
        first => numbers(&reader.chain(first)?).collect(),
    };
    let content = |entry: &[u8]| -> Option<Vec<u8>> {
        let mut size = huge(entry, 120)?;
        if shift == 9 {
            // En los de trozos de 512 la parte alta puede traer cualquier cosa.
            size &= 0xFFFF_FFFF;
        }
        let first = long(entry, 116)?;
        if size == 0 {
            return Some(Vec::new());
        }
        let mut found = Vec::new();
        if size < cutoff {
            for number in follow(&mini_table, first)? {
                let start = number as usize * MINI;
                found.extend_from_slice(mini_data.get(start..start + MINI)?);
            }
        } else {
            found = reader.chain(first)?;
        }
        if (found.len() as u64) < size {
            return None;
        }
        found.truncate(size as usize);
        Some(found)
    };
    let mut budget = entries.len() / ENTRY;
    build(&entries, 0, &content, &mut budget, 0)
}

type Content<'a> = &'a dyn Fn(&[u8]) -> Option<Vec<u8>>;

/// Hace una carpeta con lo que lleva dentro. `budget` es cuántas entradas quedan, para no
/// dar vueltas en un archivo mal hecho.
fn build(
    entries: &[u8],
    at: usize,
    content: Content,
    budget: &mut usize,
    depth: usize,
) -> Option<Entry> {
    const DEEPEST: usize = 64;
    *budget = budget.checked_sub(1)?;
    if depth > DEEPEST {
        return None;
    }
    let start = at.checked_mul(ENTRY)?;
    let raw = entries.get(start..start + ENTRY)?;
    let is_storage = matches!(raw[66], STORAGE | ROOT);
    let length = (u16::from_le_bytes([raw[64], raw[65]]) as usize / 2).clamp(1, NAME_ROOM) - 1;
    let units = raw[..64].as_chunks::<2>().0.iter();
    let about = About {
        name: units
            .take(length)
            .map(|&unit| u16::from_le_bytes(unit))
            .collect(),
        class: *raw[80..].first_chunk()?,
        state: long(raw, 96)?,
        times: [huge(raw, 100)?, huge(raw, 108)?],
    };
    let data = match is_storage {
        true => Vec::new(),
        false => content(raw)?,
    };
    let entry = Entry::new(is_storage, about, data);
    if is_storage {
        // Los de una carpeta forman un árbol, y se recorren todos.
        let mut children = Vec::new();
        let mut pending = Vec::from([long(raw, 76)?]);
        while let Some(at) = pending.pop() {
            if at == NOTHING {
                continue;
            }
            let start = (at as usize).checked_mul(ENTRY)?;
            let raw = entries.get(start..start + ENTRY)?;
            pending.extend([long(raw, 68)?, long(raw, 72)?]);
            let child = build(entries, at as usize, content, budget, depth + 1)?;
            children.push(Arc::new(child));
        }
        children.sort_by(|one, other| order(&one.about.lock().name, &other.about.lock().name));
        *entry.children.lock() = children;
    }
    Some(entry)
}

// Escribir.

/// Lo que se va juntando para el archivo.
#[derive(Default)]
struct Writer {
    entries: Vec<[u8; ENTRY]>,
    sectors: Vec<u8>,
    table: Vec<u32>,
    mini_data: Vec<u8>,
    mini_table: Vec<u32>,
}

/// Añade datos en trozos seguidos. Devuelve el primero.
fn append(target: &mut Vec<u8>, table: &mut Vec<u32>, data: &[u8], side: usize) -> u32 {
    if data.is_empty() {
        return END;
    }
    let first = table.len() as u32;
    target.extend_from_slice(data);
    target.resize(target.len().next_multiple_of(side), 0);
    let count = data.len().div_ceil(side) as u32;
    table.extend((1..count).map(|at| first + at));
    table.push(END);
    first
}

impl Writer {
    fn add(&mut self, entry: &Entry, kind: u8) -> usize {
        let about = entry.about.lock().clone();
        let mut raw = [0; ENTRY];
        let name = &about.name[..about.name.len().min(NAME_ROOM - 1)];
        for (target, unit) in raw.as_chunks_mut::<2>().0.iter_mut().zip(name) {
            *target = unit.to_le_bytes();
        }
        raw[64] = (name.len() as u8 + 1) * 2;
        raw[66] = kind;
        raw[67] = 1; // negro
        for link in [68, 72, 76] {
            raw[link..link + 4].copy_from_slice(&NOTHING.to_le_bytes());
        }
        raw[80..96].copy_from_slice(&about.class);
        raw[96..100].copy_from_slice(&about.state.to_le_bytes());
        // Los archivos no llevan fechas.
        if kind != STREAM {
            raw[100..108].copy_from_slice(&about.times[0].to_le_bytes());
            raw[108..116].copy_from_slice(&about.times[1].to_le_bytes());
        }
        if kind == STREAM {
            let data = entry.data.lock();
            let first = match data.len() < CUTOFF {
                true => append(&mut self.mini_data, &mut self.mini_table, &data, MINI),
                false => append(&mut self.sectors, &mut self.table, &data, HEADER),
            };
            raw[116..120].copy_from_slice(&first.to_le_bytes());
            raw[120..128].copy_from_slice(&(data.len() as u64).to_le_bytes());
        }
        let at = self.entries.len();
        self.entries.push(raw);
        at
    }

    fn link(&mut self, at: usize, place: usize, value: u32) {
        self.entries[at][place..place + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Añade lo que hay en una carpeta, que ya está en `at`.
    fn add_children(&mut self, entry: &Entry, at: usize) {
        let mut children = entry.children.lock().clone();
        children.sort_by(|one, other| order(&one.about.lock().name, &other.about.lock().name));
        let mut places = Vec::new();
        for child in &children {
            let kind = if child.is_storage { STORAGE } else { STREAM };
            let place = self.add(child, kind);
            places.push(place);
            if child.is_storage {
                self.add_children(child, place);
            }
        }
        // El árbol es rojo y negro: solo son rojos los del último piso, si no está lleno.
        let is_full = (children.len() + 1).is_power_of_two();
        let floors = children.len().checked_ilog2().unwrap_or(0);
        let red = if is_full { u32::MAX } else { floors };
        let first = self.arrange(&places, 0, red);
        self.link(at, 76, first);
    }

    /// Hace un árbol con el del medio arriba. Devuelve cuál es.
    fn arrange(&mut self, places: &[usize], floor: u32, red: u32) -> u32 {
        if places.is_empty() {
            return NOTHING;
        }
        let middle = places.len() / 2;
        let at = places[middle];
        if floor == red {
            self.entries[at][67] = 0;
        }
        let left = self.arrange(&places[..middle], floor + 1, red);
        let right = self.arrange(&places[middle + 1..], floor + 1, red);
        self.link(at, 68, left);
        self.link(at, 72, right);
        at as u32
    }
}

/// El documento entero, con trozos de 512 bytes, que es lo que leen todos los programas.
pub fn write(root: &Entry) -> Vec<u8> {
    const PER_SECTOR: usize = HEADER / 4;
    let mut writer = Writer::default();
    let at = writer.add(root, ROOT);
    let name: Vec<u8> = "Root Entry\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    writer.entries[at][..64].fill(0);
    writer.entries[at][..name.len()].copy_from_slice(&name);
    writer.entries[at][64] = name.len() as u8;
    writer.add_children(root, at);

    let mini_data = core::mem::take(&mut writer.mini_data);
    let first = append(&mut writer.sectors, &mut writer.table, &mini_data, HEADER);
    writer.link(at, 116, first);
    writer.link(at, 120, mini_data.len() as u32);
    let mut mini_table = core::mem::take(&mut writer.mini_table);
    mini_table.resize(mini_table.len().next_multiple_of(PER_SECTOR), FREE);
    let bytes: Vec<u8> = mini_table
        .iter()
        .flat_map(|next| next.to_le_bytes())
        .collect();
    let mini_first = append(&mut writer.sectors, &mut writer.table, &bytes, HEADER);
    let mini_count = bytes.len() / HEADER;

    // Las entradas que sobran en el último trozo van vacías.
    let mut entries = writer.entries.concat();
    let mut empty = [0; ENTRY];
    empty[68..80].fill(0xFF);
    while !entries.len().is_multiple_of(HEADER) {
        entries.extend(empty);
    }
    let entries_first = append(&mut writer.sectors, &mut writer.table, &entries, HEADER);

    // La tabla se describe también a sí misma.
    let used = writer.table.len();
    let (mut tables, mut lists) = (0usize, 0usize);
    loop {
        let needed = (used + tables + lists).div_ceil(PER_SECTOR);
        let needed_lists = needed.saturating_sub(IN_HEADER).div_ceil(PER_SECTOR - 1);
        if (needed, needed_lists) == (tables, lists) {
            break;
        }
        (tables, lists) = (needed, needed_lists);
    }
    let mut table = core::mem::take(&mut writer.table);
    table.resize(used + tables, TABLE);
    table.resize(used + tables + lists, TABLE_OF_TABLES);
    table.resize(tables * PER_SECTOR, FREE);
    let places: Vec<u32> = (used..used + tables).map(|at| at as u32).collect();
    let (in_header, others) = places.split_at(tables.min(IN_HEADER));

    let mut data = Vec::with_capacity(HEADER + writer.sectors.len() + (tables + lists) * HEADER);
    data.extend(SIGNATURE);
    data.extend([0; 16]);
    for value in [0x3Eu16, 3, 0xFFFE, 9, 6, 0, 0, 0] {
        data.extend(value.to_le_bytes());
    }
    let first_list = if lists == 0 {
        END
    } else {
        (used + tables) as u32
    };
    for value in [
        0,
        tables as u32,
        entries_first,
        0,
        CUTOFF as u32,
        mini_first,
        mini_count as u32,
        first_list,
        lists as u32,
    ] {
        data.extend(value.to_le_bytes());
    }
    data.extend(in_header.iter().flat_map(|place| place.to_le_bytes()));
    data.resize(HEADER, 0xFF);
    data.extend(&writer.sectors);
    data.extend(table.iter().flat_map(|next| next.to_le_bytes()));
    for (at, part) in others.chunks(PER_SECTOR - 1).enumerate() {
        let end = data.len() + HEADER - 4;
        data.extend(part.iter().flat_map(|place| place.to_le_bytes()));
        data.resize(end, 0xFF);
        let next = if at + 1 == lists {
            END
        } else {
            first_list + at as u32 + 1
        };
        data.extend(next.to_le_bytes());
    }
    data
}
