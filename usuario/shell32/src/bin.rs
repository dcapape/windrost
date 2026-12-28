//! La papelera de reciclaje. En el disco es como la de Windows: en `$Recycle.Bin`, dentro de
//! una carpeta con el identificador del usuario, cada cosa borrada son dos archivos con el
//! mismo nombre al azar. `$R…` es la cosa, y `$I…` cuenta de dónde era, cuánto ocupa y cuándo
//! se borró.

use crate::operation::*;
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use core::ptr;

/// `CLSID_RecycleBin`, como elemento de una lista y como texto.
pub const ELEMENT: [u8; 20] = [
    20, 0, 0x1F, 0x78, 0x40, 0xF0, 0x5F, 0x64, 0x81, 0x50, 0x1B, 0x10, 0x9F, 0x08, 0x00, 0xAA,
    0x00, 0x2F, 0x95, 0x4E,
];
pub const PARSING_NAME: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
pub const NAME: &str = "Papelera de reciclaje";
pub const CLASS: u128 = 0x645FF040_5081_101B_9F08_00AA002F954E;
/// `FOLDERID_RecycleBinFolder` y `CSIDL_BITBUCKET`.
pub const KNOWN_ID: u128 = 0xB7534046_3ECB_4C18_BE4E_64CD4CB7D6AC;
pub const OLD_ID: i32 = 10;

const ROOT: &str = "$Recycle.Bin";
/// No cabe: hay que borrarlo del todo.
pub const TOO_BIG: u32 = 0x2000_0001;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn ConvertSidToStringSidW(id: u64, target: *mut *mut u16) -> i32;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetLogicalDrives() -> u32;
    fn GetSystemTimeAsFileTime(target: *mut u64);
    fn GetTokenInformation(
        token: u64,
        class: u32,
        target: *mut u64,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn LocalFree(block: u64) -> u64;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn QueryPerformanceCounter(target: *mut u64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
}

/// Una cosa borrada.
pub struct Deleted {
    /// Dónde está ahora.
    pub path: Vec<u16>,
    /// Dónde estaba.
    pub original: Vec<u16>,
    pub size: u64,
    /// Cuándo se borró.
    pub time: u64,
}

impl Deleted {
    pub fn name(&self) -> &[u16] {
        split(&self.original).1
    }

    /// La carpeta en la que estaba. La raíz de un disco lleva su barra.
    pub fn folder(&self) -> Vec<u16> {
        match split(&self.original).0 {
            drive @ [_, COLON] => within(drive, &[]),
            folder => folder.to_vec(),
        }
    }
}

/// El identificador del usuario, escrito.
fn user() -> Vec<u16> {
    const THIS_PROCESS: u64 = -4i64 as u64;
    const USER: u32 = 1;
    let mut data = [0u64; 32];
    let (mut needed, mut text) = (0, ptr::null_mut());
    // SAFETY: se dice cuánto cabe, y lo primero es un puntero al identificador.
    unsafe {
        let size = size_of_val(&data) as u32;
        GetTokenInformation(THIS_PROCESS, USER, data.as_mut_ptr(), size, &mut needed);
        if data[0] == 0 || ConvertSidToStringSidW(data[0], &mut text) == 0 {
            return wide("S-1-5-18");
        }
        let id = units(text).to_vec();
        LocalFree(text as u64);
        id
    }
}

/// Las dos carpetas de la papelera de un disco: la de todos y la del usuario.
fn folders(drive: u16) -> [Vec<u16>; 2] {
    let all = within(&[drive, COLON], &wide(ROOT));
    let own = within(&all, &user());
    [all, own]
}

/// La carpeta del disco en la que está todo, para mirar sus cambios.
pub fn whole() -> Vec<u16> {
    folders(b'C' as u16)[1].clone()
}

/// Lo que va detrás de la papelera en una ruta, si está en una.
fn inside(path: &[u16]) -> Option<&[u16]> {
    let rest = match path {
        [_, COLON, BACKSLASH, rest @ ..] => rest,
        _ => return None,
    };
    let root = wide(ROOT);
    let (start, rest) = rest.split_at_checked(root.len())?;
    let is_whole = matches!(rest, [] | [BACKSLASH, ..]);
    (is_whole && same(start, &root)).then(|| rest.strip_prefix(&[BACKSLASH]).unwrap_or(rest))
}

pub fn holds(path: &[u16]) -> bool {
    inside(path).is_some()
}

/// Dónde se apunta lo que se sabe de una cosa borrada, por la ruta de ella.
fn record_of(path: &[u16]) -> Option<Vec<u16>> {
    let mut parts = inside(path)?.split(|&c| c == BACKSLASH);
    let (_user, name) = (parts.next()?, parts.next()?);
    let is_direct = parts.next().is_none();
    if !is_direct || !starts_with(name, "$R") {
        return None;
    }
    let mut record = path.to_vec();
    let at = path.len() - name.len() + 1;
    record[at] = b'I' as u16;
    Some(record)
}

fn read(path: &[u16]) -> Option<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    /// Lo fijo y la ruta más larga.
    const MOST: usize = 28 + 2 * 32768;
    let path = terminated(path);
    // SAFETY: el texto acaba en nulo, y la lectura dice cuánto cabe.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let (mut data, mut count) = (alloc::vec![0; MOST], 0);
        let done = ReadFile(file, data.as_mut_ptr(), MOST as u32, &mut count, 0);
        CloseHandle(file);
        data.truncate(count as usize);
        (done != 0).then_some(data)
    }
}

/// Lo que se sabe de algo que está directamente en la papelera.
pub fn about(path: &[u16]) -> Option<Deleted> {
    const OLD: u64 = 1;
    const NEW: u64 = 2;
    let data = read(&record_of(path)?)?;
    let number = |at: usize| Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?));
    // Con la versión 2 va delante cuánto mide la ruta.
    let text = match number(0)? {
        OLD => data.get(24..)?,
        NEW => data.get(28..)?,
        _ => return None,
    };
    let units = text.as_chunks::<2>().0.iter();
    let units = units.map(|&unit| u16::from_le_bytes(unit));
    let original: Vec<u16> = units.take_while(|&c| c != 0).collect();
    (!original.is_empty()).then_some(Deleted {
        path: path.to_vec(),
        original,
        size: number(8)?,
        time: number(16)?,
    })
}

/// El nombre con el que se enseña una cosa: si está en la papelera, el que tenía.
pub fn shown_name(path: &[u16]) -> Vec<u16> {
    match about(path) {
        Some(deleted) => deleted.name().to_vec(),
        None => split(path).1.to_vec(),
    }
}

/// Lo que hay en la papelera de un disco, o en todas.
pub fn list(drive: Option<u16>) -> Vec<Deleted> {
    let drives = match drive {
        Some(drive) => alloc::vec![drive],
        None => {
            // SAFETY: solo devuelve un número.
            let present = unsafe { GetLogicalDrives() };
            let letters = (0..26u16).filter(|at| present >> at & 1 != 0);
            letters.map(|at| b'A' as u16 + at).collect()
        }
    };
    let mut all = Vec::new();
    for drive in drives {
        let [_, own] = folders(drive);
        let names = children(&own).unwrap_or_default();
        all.extend(
            names
                .iter()
                .filter_map(|(name, _)| about(&within(&own, name))),
        );
    }
    all
}

/// Lo que ocupa algo, con todo lo que tenga dentro.
fn size_of_all(path: &[u16]) -> u64 {
    let Some(found) = crate::items::find(path) else {
        return 0;
    };
    match found.attributes & (DIRECTORY | REPARSE) {
        DIRECTORY => {
            let inside = children(path).unwrap_or_default();
            let sizes = inside
                .iter()
                .map(|(name, _)| size_of_all(&within(path, name)));
            sizes.sum()
        }
        _ => (found.size[0] as u64) << 32 | found.size[1] as u64,
    }
}

/// Cuánto cabe en la papelera de un disco: la décima parte de él.
fn capacity(drive: u16) -> u64 {
    let root = [drive, COLON, BACKSLASH, 0];
    let (mut total, none) = (0, ptr::null_mut());
    // SAFETY: el texto acaba en nulo.
    unsafe { GetDiskFreeSpaceExW(root.as_ptr(), none, &mut total, none) };
    total / 10
}

/// Si algo puede ir a la papelera en lugar de borrarse del todo.
pub fn accepts(path: &[u16]) -> bool {
    match path {
        [drive, COLON, BACKSLASH, _, ..] => !holds(path) && size_of_all(path) <= capacity(*drive),
        _ => false,
    }
}

/// Seis letras y cifras al azar, y la extensión.
fn random_name(extension: &[u16]) -> Vec<u16> {
    let mut seed = 0;
    // SAFETY: el puntero es válido.
    unsafe { QueryPerformanceCounter(&mut seed) };
    let mut name = Vec::new();
    for _ in 0..6 {
        // Una vuelta de `splitmix64`.
        seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (seed ^ seed >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        let at = (mixed ^ mixed >> 31) % 36;
        name.push(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"[at as usize] as u16);
    }
    name.extend(extension);
    name
}

fn write_record(path: &[u16], original: &[u16], size: u64) -> Done {
    const WRITE: u32 = 0x4000_0000;
    const ONLY_NEW: u32 = 1;
    const VERSION: u64 = 2;
    let mut now = 0;
    // SAFETY: el puntero es válido.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let mut data: Vec<u8> = [VERSION, size, now].map(u64::to_le_bytes).concat();
    data.extend((original.len() as u32 + 1).to_le_bytes());
    data.extend(original.iter().chain([&0]).flat_map(|c| c.to_le_bytes()));
    let (path, mut written) = (terminated(path), 0);
    // SAFETY: el texto acaba en nulo, y se dice cuánto se escribe.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, 0, ONLY_NEW, 0, 0);
        if file == u64::MAX {
            return Err(last_error());
        }
        let done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut written, 0);
        let error = last_error();
        CloseHandle(file);
        if done == 0 || written as usize != data.len() {
            DeleteFileW(path.as_ptr());
            return Err(if done == 0 { error } else { DISK_FULL });
        }
    }
    Ok(())
}

/// Makes the folders of the bin of a drive, if they are not there, and gives the one of the user.
pub fn create(drive: u16) -> Done<Vec<u16>> {
    const HIDDEN: u32 = 2;
    const SYSTEM: u32 = 4;
    let [all, own] = folders(drive);
    for folder in [&all, &own] {
        if attributes(folder).is_none() {
            create_folder(folder)?;
            let folder = terminated(folder);
            // SAFETY: the text ends in a null. If it cannot be done, the folder is only visible.
            unsafe { SetFileAttributesW(folder.as_ptr(), HIDDEN | SYSTEM) };
        }
    }
    Ok(own)
}

/// Lleva algo a la papelera y devuelve dónde ha quedado. Si con ello se pasa de lo que cabe,
/// se pierde lo más antiguo.
pub fn put(path: &[u16]) -> Done<Vec<u16>> {
    let &[drive, COLON, BACKSLASH, _, ..] = path else {
        return Err(TOO_BIG);
    };
    let (size, most) = (size_of_all(path), capacity(drive));
    if holds(path) || size > most {
        return Err(TOO_BIG);
    }
    let own = create(drive)?;
    let extension = &path[crate::paths::extension_start(path)..];
    let named = |mark: &str, name: &[u16]| within(&own, &[&wide(mark)[..], name].concat());
    let (record, target) = loop {
        let name = random_name(extension);
        let (record, target) = (named("$I", &name), named("$R", &name));
        if attributes(&record).is_none() && attributes(&target).is_none() {
            break (record, target);
        }
    };
    write_record(&record, path, size)?;
    let (from, to) = (terminated(path), terminated(&target));
    // SAFETY: los textos acaban en nulo.
    unsafe {
        if MoveFileExW(from.as_ptr(), to.as_ptr(), 0) == 0 {
            let error = last_error();
            DeleteFileW(terminated(&record).as_ptr());
            return Err(error);
        }
    }
    let mut kept = list(Some(drive));
    kept.sort_by_key(|deleted| core::cmp::Reverse(deleted.time));
    let mut total = size;
    for deleted in kept.iter().filter(|one| !same(&one.path, &target)) {
        total += deleted.size;
        if total > most {
            // Si no se puede borrar, sigue ahí para la próxima vez.
            let _ = destroy(deleted);
        }
    }
    Ok(target)
}

/// Algo ha salido de la papelera, o se ha borrado: sobra lo que se sabía de ello.
pub fn forget(path: &[u16]) {
    if attributes(path).is_none()
        && let Some(record) = record_of(path)
    {
        // SAFETY: el texto acaba en nulo.
        unsafe { DeleteFileW(terminated(&record).as_ptr()) };
    }
}

/// Borra del todo.
fn destroy(deleted: &Deleted) -> Done {
    if let Some(found) = attributes(&deleted.path) {
        remove(&deleted.path, found)?;
    }
    forget(&deleted.path);
    Ok(())
}

/// Lo devuelve a donde estaba.
pub fn restore(window: u64, path: &[u16]) -> Done {
    let deleted = about(path).ok_or(FILE_NOT_FOUND)?;
    let (folder, name) = (deleted.folder(), deleted.name());
    create_folders(&folder)?;
    let mut operation = Operation::new(window, 0);
    operation.relocate(path, &folder, name, numbered_name)?;
    Ok(())
}

// --- Las funciones ---

/// `SHQUERYRBINFO`.
#[repr(C)]
pub struct Info {
    size: u32,
    bytes: i64,
    items: i64,
}

/// El disco de una ruta, o todos si no se da.
unsafe fn asked(root: *const u16) -> Result<Option<u16>, i32> {
    match unsafe { units(root) } {
        [] => Ok(None),
        &[letter, COLON, ..] if is_letter(letter) => Ok(Some(letter & !0x20)),
        _ => Err(E_INVALIDARG),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryRecycleBinW(root: *const u16, info: *mut Info) -> i32 {
    unsafe {
        if info.is_null() || (*info).size as usize != size_of::<Info>() {
            return E_INVALIDARG;
        }
        let drive = match asked(root) {
            Ok(drive) => drive,
            Err(status) => return status,
        };
        let all = list(drive);
        (*info).bytes = all.iter().map(|deleted| deleted.size as i64).sum();
        (*info).items = all.len() as i64;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryRecycleBinA(root: *const u8, info: *mut Info) -> i32 {
    let root = unsafe { crate::words::from_narrow(root) };
    let root = terminated(&root);
    unsafe { SHQueryRecycleBinW(root.as_ptr(), info) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEmptyRecycleBinW(window: u64, root: *const u16, how: u32) -> i32 {
    const NO_QUESTION: u32 = 1;
    let all = match unsafe { asked(root) } {
        Ok(drive) => list(drive),
        Err(status) => return status,
    };
    // Windows contesta lo mismo si ya estaba vacía.
    if all.is_empty() {
        return E_UNEXPECTED;
    }
    empty(window, &all, how & NO_QUESTION == 0)
}

const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEmptyRecycleBinA(window: u64, root: *const u8, how: u32) -> i32 {
    let root = unsafe { crate::words::from_narrow(root) };
    let root = terminated(&root);
    unsafe { SHEmptyRecycleBinW(window, root.as_ptr(), how) }
}

/// La vacía, preguntando antes si se pide.
pub fn empty(window: u64, all: &[Deleted], asks: bool) -> i32 {
    let mut operation = Operation::new(window, 0);
    let paths: Vec<&[u16]> = all.iter().map(|one| &one.path[..]).collect();
    if asks && !paths.is_empty() && !operation.may_delete(&paths) {
        return (0x8007_0000 | CANCELLED) as i32;
    }
    let results = all.iter().map(destroy);
    // Se borra lo que se pueda, aunque algo falle.
    match results.fold(None, |first, result| first.or(result.err())) {
        None => S_OK,
        Some(0) => E_FAIL,
        Some(error) => (0x8007_0000 | error) as i32,
    }
}

/// Quien enseña la papelera mira el disco: no hay que avisar a nadie.
#[unsafe(no_mangle)]
pub extern "system" fn SHUpdateRecycleBinIcon() {}

/// Si un texto nombra la papelera.
pub fn is_named(name: &[u16]) -> bool {
    let names = [PARSING_NAME, "shell:RecycleBinFolder"].map(wide);
    names.iter().any(|known| same(known, name))
}
