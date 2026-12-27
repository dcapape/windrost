//! El registro en el disco, y cómo lo comparten los procesos.
//!
//! Es un diario: `C:\Windows\System32\config\registro.0` empieza con una copia de todo
//! y sigue con los cambios, uno detrás de otro. Cada proceso tiene el registro entero en
//! memoria y, antes de cada operación, lee los cambios que hayan añadido los demás. Un
//! mutex con nombre hace que solo haya uno mirando o escribiendo.
//!
//! ```text
//! cabecera   «mi-os registro 2», generación (8 bytes), suma (8 bytes)
//! bloque     tamaño (4 bytes), suma (8 bytes), cambios (ver `tree.rs`)
//! bloque     …
//! ceros      hasta el final del archivo: sitio para los siguientes
//! ```
//!
//! Los cambios de una operación van en un solo bloque, así que se hacen todos o ninguno.
//! La suma de cada bloque parte de la del anterior: uno a medias, o los restos de otro
//! más viejo, no cuadran, y ahí se da por terminado el diario. Por eso una escritura
//! cortada solo pierde lo que se estaba escribiendo.
//!
//! Cada bloque empieza diciendo la fecha, el programa y el usuario de sus cambios, y así se
//! sabe quién creó y quién cambió cada clave y cada valor. Lo apunta el propio proceso, que
//! es el que escribe el archivo: sirve para orientarse, no como prueba contra un programa
//! que mienta. La versión 1 no lo tenía; se lee igual, y con la primera escritura pasa a
//! ser de la 2.
//!
//! El núcleo asegura en el disco lo escrito cada segundo, y en orden: las carpetas y los
//! tamaños nunca llegan antes que el contenido. Un corte de corriente puede perder ese
//! último segundo, salvo lo que se asegure con `RegFlushKey`.
//!
//! Cuando el diario crece demasiado se empieza otro, con una copia al día, en
//! `registro.1`, y al siguiente se vuelve a `registro.0`. El viejo se borra después de
//! escribir entero el nuevo, así que siempre hay uno que vale. Si quedan los dos, vale el que esté bien y tenga la
//! generación más alta.
//!
//! Sin archivos, el registro solo tiene lo de fábrica: las claves fijas, la zona horaria y el
//! paquete de Visual C++.
//! El primero lo crea la primera escritura.

use super::tree::{Change, Tree, VISUAL_C, Value, decode};
use super::{SZ, to_bytes, zone};
use crate::file::{
    CreateDirectoryW, DeleteFileW, FlushFileBuffers, Handle, Request, open, query, set,
};
use crate::module::program_path;
use crate::native::RtlNtStatusToDosError;
use crate::overlapped::{Overlapped, ReadFile, WriteFile};
use crate::security::USER_TEXT;
use crate::sync::{
    CreateEventW, CreateMutexW, INFINITE, OpenEventW, ReleaseMutex, ResetEvent, SetEvent,
    WaitForSingleObject,
};
use crate::{FALSE, GetLastError, SetLastError, TRUE, time};
use alloc::vec::Vec;
use comun::date::UNITS_PER_SECOND;
use comun::nt::{FileStandardInformation, Status, file};
use comun::user::Lock;
use core::ptr;

const FOLDER: &str = r"C:\Windows\System32\config";
const FILES: [&str; 2] = [
    r"C:\Windows\System32\config\registro.0",
    r"C:\Windows\System32\config\registro.1",
];
const MUTEX: &str = "mi-os.registro";

const MAGIC: &[u8; 16] = b"mi-os registro 2";
/// Sin autores. No se le puede añadir nada: el mi-os que lo escribió no lo entendería.
const OLD_MAGIC: &[u8; 16] = b"mi-os registro 1";
const HEADER: usize = 32;
/// Lo que va delante de los cambios de un bloque.
const PREFIX: usize = 12;
/// El archivo crece de esto en esto: casi ninguna escritura tiene que tocar la tabla
/// de archivos del disco.
const STEP: usize = 64 << 10;
/// Cuánto se lee de una vez al buscar cambios de otros.
const PEEK: usize = 4096;

/// Un error de Win32.
type Result<T = ()> = core::result::Result<T, u32>;

/// Punto del diario hasta el que se ha leído.
#[derive(Clone, Copy, Default)]
struct Position {
    /// Cuál de los dos archivos.
    file: usize,
    /// Cero si no hay ninguno.
    generation: u64,
    end: usize,
    /// La del último bloque.
    sum: u64,
    /// Tamaño de la copia con la que empieza el archivo.
    base: usize,
    /// Es de la versión 1.
    old: bool,
}

pub struct Store {
    pub tree: Tree,
    position: Position,
    /// Si no, hay que leerlo todo.
    loaded: bool,
    mutex: u64,
}

static STORE: Lock<Store> = Lock::new(Store {
    tree: Tree::empty(),
    position: Position {
        file: 0,
        generation: 0,
        end: 0,
        sum: 0,
        base: 0,
        old: false,
    },
    loaded: false,
    mutex: 0,
});

/// FNV-1a de 64 bits, a partir de otra suma.
pub fn sum(start: u64, data: &[u8]) -> u64 {
    data.iter().fold(start, |sum, &byte| {
        (sum ^ byte as u64).wrapping_mul(0x0100_0000_01B3)
    })
}

pub const SUM_START: u64 = 0xCBF2_9CE4_8422_2325;

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Segundo en el que se encendió el equipo.
fn boot() -> i64 {
    (time::now() - time::uptime() + UNITS_PER_SECOND / 2) / UNITS_PER_SECOND
}

fn to_error(status: Status) -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { RtlNtStatusToDosError(status) }
}

fn last_error<T>(ok: i32, value: T) -> Result<T> {
    if ok == FALSE {
        return Err(GetLastError());
    }
    Ok(value)
}

/// Abre uno de los dos archivos para leerlo. `None` si no existe.
fn open_file(index: usize) -> Result<Option<Handle>> {
    let request = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: la ruta acaba en nulo.
    match unsafe { open(terminated(FILES[index]).as_ptr(), &request) } {
        Ok((handle, _)) => Ok(Some(handle)),
        Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => Ok(None),
        // Cualquier otro error no quiere decir que el registro esté vacío.
        Err(status) => Err(to_error(status)),
    }
}

fn open_to_write(index: usize, disposition: u32) -> Result<Handle> {
    let request = Request {
        access: file::GENERIC_WRITE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: file::SHARE_READ,
        disposition,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: la ruta acaba en nulo.
    let opened = unsafe { open(terminated(FILES[index]).as_ptr(), &request) };
    opened.map(|(handle, _)| handle).map_err(to_error)
}

/// Si no se puede no pasa nada: tiene una generación más baja que el que vale.
fn delete(index: usize) {
    // SAFETY: la ruta acaba en nulo.
    unsafe { DeleteFileW(terminated(FILES[index]).as_ptr()) };
}

fn file_size(handle: &Handle) -> Result<usize> {
    let information = query::<FileStandardInformation>(handle.0, file::STANDARD_INFORMATION);
    Ok(information.map_err(to_error)?.end_of_file as usize)
}

/// Lee lo que haya, que puede ser menos de lo que se pide.
fn read(handle: &Handle, offset: usize, count: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(count)
        .map_err(|_| crate::error::NOT_ENOUGH_MEMORY)?;
    data.resize(count, 0);
    let mut done = 0;
    // SAFETY: los punteros son válidos durante la llamada.
    let ok = unsafe {
        let at = &mut Overlapped::at(offset as i64);
        ReadFile(handle.0, data.as_mut_ptr(), count as u32, &mut done, at)
    };
    const HANDLE_EOF: u32 = 38;
    if ok == FALSE && GetLastError() != HANDLE_EOF {
        return Err(GetLastError());
    }
    data.truncate(done as usize);
    Ok(data)
}

fn write(handle: &Handle, offset: usize, data: &[u8]) -> Result {
    let mut done = 0;
    // SAFETY: los punteros son válidos durante la llamada.
    let ok = unsafe {
        let at = &mut Overlapped::at(offset as i64);
        WriteFile(handle.0, data.as_ptr(), data.len() as u32, &mut done, at)
    };
    last_error(ok, ())
}

/// Añade un bloque a `target` y devuelve su suma.
fn put_block(target: &mut Vec<u8>, before: u64, changes: &[Change]) -> u64 {
    let start = target.len();
    target.extend([0; PREFIX]);
    for change in changes {
        change.encode(target);
    }
    let size = (target.len() - start - PREFIX) as u32;
    let after = sum(sum(before, &size.to_le_bytes()), &target[start + PREFIX..]);
    target[start..start + 4].copy_from_slice(&size.to_le_bytes());
    target[start + 4..start + PREFIX].copy_from_slice(&after.to_le_bytes());
    after
}

fn header(magic: &[u8; 16], generation: u64) -> Vec<u8> {
    let mut header = magic.to_vec();
    header.extend(generation.to_le_bytes());
    let check = sum(SUM_START, &header);
    header.extend(check.to_le_bytes());
    header
}

/// Generación y suma de una cabecera, si está bien, y si es de la versión 1.
fn parse_header(data: &[u8]) -> Option<(u64, u64, bool)> {
    let generation = u64::from_le_bytes(data.get(16..24)?.try_into().ok()?);
    let check = u64::from_le_bytes(data.get(24..HEADER)?.try_into().ok()?);
    let matches = |magic| data[..HEADER] == header(magic, generation);
    let old = matches(OLD_MAGIC);
    (old || matches(MAGIC)).then_some((generation, check, old))
}

/// Tamaño entero del bloque con el que empiezan estos datos, si es que lo hay.
fn block_size(data: &[u8]) -> Option<usize> {
    let size = u32::from_le_bytes(*data.first_chunk()?);
    (size != 0).then_some(size as usize + PREFIX)
}

/// El primer bloque de estos datos y su suma, si cuadra con la del anterior.
fn parse_block(data: &[u8], before: u64) -> Option<(Vec<Change>, u64)> {
    let block = data.get(..block_size(data)?)?;
    let check = u64::from_le_bytes(block[4..PREFIX].try_into().ok()?);
    let body = &block[PREFIX..];
    if sum(sum(before, &block[..4]), body) != check {
        return None;
    }
    Some((decode(body)?, check))
}

/// El registro tal como es antes de que nadie lo cambie.
fn factory() -> Tree {
    let mut tree = Tree::new();
    if let Some(zone) = crate::zone::initial() {
        for change in zone::changes(&zone) {
            tree.apply(change);
        }
    }
    for (name, text) in [
        ("DisplayName", "Visual C++ v14 (incluido en mi-os)"),
        // Más alta que las de verdad: no hay nada que poner al día.
        ("DisplayVersion", "14.99.0.0"),
        ("Publisher", "mi-os"),
    ] {
        let (name, data) = (name.encode_utf16().collect(), terminated(text));
        let value = Value::new(name, SZ, to_bytes(&data));
        tree.apply(Change::Set(VISUAL_C, value));
    }
    tree.finish_factory();
    tree
}

/// Lee de principio a fin uno de los archivos. `None` si no existe o si no llegó a
/// escribirse entera la copia con la que empieza.
fn load(index: usize) -> Result<Option<(Tree, Position)>> {
    let Some(handle) = open_file(index)? else {
        return Ok(None);
    };
    let data = read(&handle, 0, file_size(&handle)?)?;
    let Some((generation, mut check, old)) = parse_header(&data) else {
        return Ok(None);
    };
    let (mut tree, mut end, mut base) = (factory(), HEADER, 0);
    while let Some((changes, after)) = parse_block(&data[end..], check) {
        changes.into_iter().for_each(|change| tree.apply(change));
        end += block_size(&data[end..]).unwrap_or(0);
        check = after;
        if base == 0 {
            base = end;
        }
    }
    let position = Position {
        file: index,
        generation,
        end,
        sum: check,
        base,
        old,
    };
    Ok((base != 0).then_some((tree, position)))
}

impl Position {
    /// Nombre del suceso por el que esperan los que quieren saber de cambios a partir de
    /// este punto.
    fn event(&self) -> Vec<u16> {
        let name = alloc::format!("mi-os.registro.{:x}.{:x}", self.generation, self.end);
        terminated(&name)
    }
}

impl Store {
    /// Pone al día la memoria con lo que hayan escrito otros procesos.
    fn refresh(&mut self) -> Result {
        if self.loaded && self.read_new()? {
            return Ok(());
        }
        self.loaded = false;
        let best = match (load(0)?, load(1)?) {
            (Some(a), Some(b)) => {
                let (best, old) = if a.1.generation > b.1.generation {
                    (a, b)
                } else {
                    (b, a)
                };
                // Lo dejó quien no llegó a terminar de cambiar de archivo. Otros procesos
                // pueden estar leyéndolo todavía: así se enteran de que ya no vale.
                delete(old.1.file);
                Some(best)
            }
            (a, b) => a.or(b),
        };
        (self.tree, self.position) = best.unwrap_or_else(|| (factory(), Position::default()));
        if self.tree.boot != boot() {
            self.tree.remove_volatile();
        }
        self.loaded = true;
        Ok(())
    }

    /// Lee los bloques nuevos. Devuelve si el archivo sigue siendo el mismo.
    fn read_new(&mut self) -> Result<bool> {
        if self.position.generation == 0 {
            return Ok(open_file(0)?.is_none() && open_file(1)?.is_none());
        }
        let Some(handle) = open_file(self.position.file)? else {
            return Ok(false);
        };
        let found = parse_header(&read(&handle, 0, HEADER)?);
        if found.is_none_or(|(generation, ..)| generation != self.position.generation) {
            return Ok(false);
        }
        let mut data = read(&handle, self.position.end, PEEK)?;
        let mut at = 0;
        loop {
            // Lo leído puede acabar en medio del siguiente, y hasta en medio de su tamaño.
            let needed = block_size(&data[at..]).unwrap_or(PREFIX);
            if data.len() - at < needed {
                let count = needed.max(PEEK);
                if self.position.end + needed > file_size(&handle)? {
                    return Ok(true);
                }
                data = read(&handle, self.position.end, count)?;
                at = 0;
                if data.len() < needed {
                    return Ok(true);
                }
                // Si antes no se veía el tamaño, `needed` no era el del bloque.
                continue;
            }
            let Some((changes, check)) = parse_block(&data[at..], self.position.sum) else {
                return Ok(true);
            };
            for change in changes {
                self.tree.apply(change);
            }
            at += needed;
            self.position.end += needed;
            self.position.sum = check;
        }
    }

    /// Hace unos cambios y los guarda. Si no se pueden guardar, no se hacen.
    pub fn commit(&mut self, changes: Vec<Change>) -> Result {
        let mut all = Vec::new();
        if self.tree.boot != boot() {
            all.push(Change::Boot(boot()));
        }
        let user: Vec<u16> = USER_TEXT.encode_utf16().collect();
        all.extend(self.tree.sign(time::now(), program_path(), &user));
        all.extend(changes);
        // Se avisa antes de escribir: quien despierte no podrá mirar hasta que se suelte
        // el mutex, y así un corte entre medias no deja a nadie sin aviso.
        // SAFETY: el nombre acaba en nulo.
        let event = unsafe { OpenEventW(0, FALSE, self.position.event().as_ptr()) };
        if event != 0 {
            SetEvent(event);
        }
        let result = self.save(all);
        if result.is_err() {
            // En memoria puede haber quedado algo que no está en el disco.
            self.loaded = false;
            if event != 0 {
                ResetEvent(event);
            }
        }
        if event != 0 {
            drop(Handle(event));
        }
        result
    }

    fn save(&mut self, changes: Vec<Change>) -> Result {
        let mut block = Vec::new();
        let check = put_block(&mut block, self.position.sum, &changes);
        for change in changes {
            self.tree.apply(change);
        }
        let end = self.position.end + block.len();
        let position = &self.position;
        if position.generation == 0 || position.old || end > 2 * position.base + STEP {
            return self.start_file();
        }
        let handle = open_to_write(self.position.file, file::OPEN)?;
        if end > file_size(&handle)? {
            let size = end.next_multiple_of(STEP) as i64;
            set(handle.0, file::END_OF_FILE_INFORMATION, size).map_err(to_error)?;
        }
        write(&handle, self.position.end, &block)?;
        (self.position.end, self.position.sum) = (end, check);
        Ok(())
    }

    /// Empieza otro archivo con una copia de lo que hay en memoria.
    fn start_file(&mut self) -> Result {
        // La hora evita repetir generación si alguien borra los archivos.
        let generation = (self.position.generation + 1).max(time::now() as u64);
        let first = self.position.generation == 0;
        let index = if first { 0 } else { 1 - self.position.file };
        let mut data = header(MAGIC, generation);
        let (_, check, _) = parse_header(&data).unwrap_or_default();
        self.tree.forget_names();
        let check = put_block(&mut data, check, &self.tree.snapshot());
        let end = data.len();
        data.resize((end + 1).next_multiple_of(STEP), 0);
        if first {
            // Si ya existe, da igual.
            // SAFETY: la ruta acaba en nulo.
            unsafe { CreateDirectoryW(terminated(FOLDER).as_ptr(), 0) };
        }
        let handle = open_to_write(index, file::OVERWRITE_IF)?;
        write(&handle, 0, &data)?;
        drop(handle);
        // El núcleo no asegura este borrado antes que lo que se acaba de escribir.
        delete(1 - index);
        self.position = Position {
            file: index,
            generation,
            end,
            sum: check,
            base: end,
            old: false,
        };
        Ok(())
    }

    /// Espera a que todo lo escrito esté en el disco.
    pub fn flush(&self) -> Result {
        if self.position.generation == 0 {
            return Ok(());
        }
        let handle = open_to_write(self.position.file, file::OPEN)?;
        last_error(FlushFileBuffers(handle.0), ())
    }

    /// Suceso que se activa con el siguiente cambio, sea de lo que sea.
    pub fn next_change(&self) -> Result<Handle> {
        // SAFETY: el nombre acaba en nulo.
        let event =
            unsafe { CreateEventW(ptr::null(), TRUE, FALSE, self.position.event().as_ptr()) };
        last_error((event != 0) as i32, Handle(event))
    }
}

/// Lo que devuelve la espera por un mutex de un proceso que terminó sin soltarlo.
const WAIT_ABANDONED: u32 = 0x80;
const WAIT_FAILED: u32 = u32::MAX;

/// Usa el registro, ya al día y sin que ningún otro hilo ni proceso pueda tocarlo.
pub fn with<T>(action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    let mut store = STORE.lock();
    // Estas funciones devuelven el error, y no cambian el de `GetLastError`.
    let before = GetLastError();
    let result = locked(&mut store, action);
    SetLastError(before);
    result
}

fn locked<T>(store: &mut Store, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    if store.mutex == 0 {
        // SAFETY: el nombre acaba en nulo.
        store.mutex = unsafe { CreateMutexW(ptr::null(), FALSE, terminated(MUTEX).as_ptr()) };
    }
    match WaitForSingleObject(store.mutex, INFINITE) {
        WAIT_FAILED => return Err(GetLastError()),
        // Pudo dejar un archivo nuevo a medio estrenar.
        WAIT_ABANDONED => store.loaded = false,
        _ => {}
    }
    let result = store.refresh().and_then(|()| action(store));
    ReleaseMutex(store.mutex);
    result
}
