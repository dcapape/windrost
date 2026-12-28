//! Listas de identificadores (`ITEMIDLIST`): la forma en que el explorador nombra las
//! cosas, elemento a elemento, desde el escritorio.
//!
//! Lo que lleva dentro cada elemento es asunto de quien lo crea. Como en Windows, una ruta
//! empieza por «Este equipo»; detrás van la unidad y cada nombre, con `MARK` delante.

use crate::text::*;
use crate::{
    E_INVALIDARG, E_OUTOFMEMORY, FILE_NOT_FOUND, FOLDERS, S_OK, bin, info, object, paths, place,
};
use alloc::string::String;
use alloc::vec::Vec;
use core::{ptr, slice};

/// «Este equipo», como la describe la documentación de los accesos directos: el tamaño,
/// el tipo, su orden y su identificador.
pub const COMPUTER: [u8; 20] = [
    20, 0, 0x1F, 0x50, 0xE0, 0x4F, 0xD0, 0x20, 0xEA, 0x3A, 0x69, 0x10, 0xA2, 0xD8, 0x08, 0x00,
    0x2B, 0x30, 0x30, 0x9D,
];
pub const COMPUTER_NAME: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
/// Lo que lleva cada nombre delante, para no leer uno hecho por otro.
const MARK: [u8; 4] = *b"mios";
/// Los atributos, las tres fechas y el tamaño de un archivo, o ceros si no existe.
pub fn about(path: &[u16]) -> (u32, [u32; 6], u32) {
    match find(path) {
        Some(found) => (found.attributes, found.times, found.size[1]),
        None => (0, [0; 6], 0),
    }
}

/// Lo que dice el disco de un archivo.
pub fn find(path: &[u16]) -> Option<Found> {
    let mut found = Found::new();
    // SAFETY: el texto acaba en nulo y `found` tiene el tamaño de la estructura.
    unsafe {
        let search = FindFirstFileW(terminated(path).as_ptr(), &mut found);
        if search == u64::MAX {
            return None;
        }
        FindClose(search);
    }
    Some(found)
}

/// El tamaño y la marca.
const HEADER: usize = 6;
/// `CSIDL_DESKTOP` y `CSIDL_DRIVES`: no son carpetas del disco.
const OLD_DESKTOP: i32 = 0;
const OLD_COMPUTER: i32 = 0x11;
const DESKTOP: u128 = 0xB4BFCC3A_DB2C_424C_B029_7FE99A87C641;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn GetFileAttributesW(path: *const u16) -> u32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
}

/// `WIN32_FIND_DATAW`.
#[repr(C)]
pub struct Found {
    pub attributes: u32,
    pub times: [u32; 6],
    pub size: [u32; 2],
    pub reserved: [u32; 2],
    pub name: [u16; 260],
    pub short_name: [u16; 14],
}

impl Found {
    pub const fn new() -> Self {
        Self {
            attributes: 0,
            times: [0; 6],
            size: [0; 2],
            reserved: [0; 2],
            name: [0; 260],
            short_name: [0; 14],
        }
    }

    pub fn name(&self) -> &[u16] {
        let end = self.name.iter().position(|&c| c == 0);
        &self.name[..end.unwrap_or(self.name.len())]
    }
}

comun::numbered! {
    ILFindLastID: ILFindLastID = 16;
    ILClone: ILClone = 18;
    ILIsEqual: ILIsEqual = 21;
    ILIsParent: ILIsParent = 23;
    ILCombine: ILCombine = 25;
    ILGetSize: ILGetSize = 152;
    ILFree: ILFree = 155;
    SHSimpleIDListFromPath: SHSimpleIDListFromPath = 162;
}

/// Tamaño del primer elemento de una lista, o cero al final.
unsafe fn first_size(list: *const u8) -> usize {
    unsafe { list.cast::<u16>().read_unaligned() as usize }
}

/// Los elementos, sin los dos ceros del final.
pub unsafe fn content<'a>(list: *const u8) -> &'a [u8] {
    if list.is_null() {
        return &[];
    }
    let mut size = 0;
    unsafe {
        loop {
            match first_size(list.add(size)) {
                0 => return slice::from_raw_parts(list, size),
                next => size += next,
            }
        }
    }
}

/// Reparte en elementos lo que da `content`.
pub fn elements(mut content: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let size = u16::from_le_bytes(*content.first_chunk()?) as usize;
        let (first, rest) = content.split_at(size.clamp(2, content.len()));
        content = rest;
        Some(first)
    })
}

/// Lista para el programa, que la suelta con `ILFree`. Nula si no hay memoria.
fn allocated_list(parts: [&[u8]; 2]) -> *mut u8 {
    let content = parts.concat();
    // SAFETY: se reserva justo lo que se escribe.
    unsafe {
        let block = CoTaskMemAlloc(content.len() + 2);
        if !block.is_null() {
            block.copy_from_nonoverlapping(content.as_ptr(), content.len());
            block.add(content.len()).cast::<u16>().write_unaligned(0);
        }
        block
    }
}

pub unsafe fn give(target: *mut *mut u8, content: &[u8]) -> i32 {
    unsafe {
        *target = allocated_list([content, &[]]);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}

fn add_name(list: &mut Vec<u8>, name: &[u16]) {
    list.extend(((HEADER + name.len() * 2) as u16).to_le_bytes());
    list.extend(MARK);
    list.extend(name.iter().flat_map(|c| c.to_le_bytes()));
}

/// Un elemento suelto, con un nombre.
pub fn element(name: &[u16]) -> Vec<u8> {
    let mut element = Vec::new();
    add_name(&mut element, name);
    element
}

/// Enseña todo lo que hay en una carpeta, también `.` y `..`.
pub fn look(folder: &[u16], mut show: impl FnMut(&Found)) -> Result<(), i32> {
    let folder = folder.strip_suffix(&[BACKSLASH]).unwrap_or(folder);
    let pattern = [folder, &[BACKSLASH, b'*' as u16, 0]].concat();
    let mut found = Found::new();
    // SAFETY: el texto acaba en nulo y `found` tiene el tamaño de la estructura.
    unsafe {
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == u64::MAX {
            return Err(FILE_NOT_FOUND);
        }
        loop {
            show(&found);
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    Ok(())
}

/// El nombre que lleva un elemento, si es de los de aquí.
pub fn name_of(element: &[u8]) -> Option<Vec<u16>> {
    let name = element.get(2..)?.strip_prefix(&MARK)?;
    let units = name.as_chunks::<2>().0.iter();
    Some(units.map(|&unit| u16::from_le_bytes(unit)).collect())
}

/// La unidad y los nombres de una ruta.
fn pieces(path: &[u16]) -> Option<(Vec<u16>, impl Iterator<Item = &[u16]>)> {
    let [letter, COLON, BACKSLASH, rest @ ..] = path else {
        return None;
    };
    let drive = is_letter(*letter).then(|| [*letter & !0x20, COLON, BACKSLASH].to_vec())?;
    let names = rest.split(|&c| c == BACKSLASH);
    Some((drive, names.filter(|name| !name.is_empty())))
}

/// Lista de una ruta que puede no existir, con los nombres como vienen.
pub unsafe extern "system" fn SHSimpleIDListFromPath(path: *const u16) -> *mut u8 {
    match simple(unsafe { units(path) }) {
        Some(list) => allocated_list([&list, &[]]),
        None => ptr::null_mut(),
    }
}

/// Lo mismo, sin los dos ceros del final.
pub fn simple(path: &[u16]) -> Option<Vec<u8>> {
    let path = paths::canonical(path);
    let (drive, names) = pieces(&path)?;
    let mut list = COMPUTER.to_vec();
    add_name(&mut list, &drive);
    names.for_each(|name| add_name(&mut list, name));
    Some(list)
}

/// Lista de una ruta que existe, con sus nombres escritos como en el disco.
pub fn from_path(path: &[u16]) -> Result<Vec<u8>, i32> {
    let forbidden = |&c: &u16| u8::try_from(c).is_ok_and(|c| b"/*?\"<>|".contains(&c));
    if path.iter().any(forbidden) {
        return Err(E_INVALIDARG);
    }
    let path = paths::canonical(path);
    let Some((mut known, names)) = pieces(&path) else {
        return Err(FILE_NOT_FOUND);
    };
    // SAFETY: el texto acaba en nulo.
    if unsafe { GetFileAttributesW(terminated(&known).as_ptr()) } == u32::MAX {
        return Err(FILE_NOT_FOUND);
    }
    let mut list = COMPUTER.to_vec();
    add_name(&mut list, &known);
    for name in names {
        if known.last() != Some(&BACKSLASH) {
            known.push(BACKSLASH);
        }
        known.extend(name);
        let mut found = Found::new();
        // SAFETY: el texto acaba en nulo y `found` tiene el tamaño de la estructura.
        unsafe {
            let search = FindFirstFileW(terminated(&known).as_ptr(), &mut found);
            if search == u64::MAX {
                return Err(FILE_NOT_FOUND);
            }
            FindClose(search);
        }
        add_name(&mut list, found.name());
    }
    Ok(list)
}

/// Qué nombra una lista.
pub enum Place {
    Desktop,
    Computer,
    /// La papelera. Lo que hay en ella son rutas, aunque se enseñe con el nombre que tenía.
    Bin,
    Path(Vec<u16>),
}

pub unsafe fn resolve(list: *const u8) -> Option<Place> {
    if list.is_null() {
        return None;
    }
    let mut elements = elements(unsafe { content(list) }).peekable();
    let (mut path, mut in_bin) = (Vec::new(), false);
    match elements.peek() {
        None => return Some(Place::Desktop),
        Some(&first) if first == COMPUTER => _ = elements.next(),
        // Cada elemento de la papelera lleva su ruta entera.
        Some(&first) if first == bin::ELEMENT => (_, in_bin) = (elements.next(), true),
        // Lo que hay en la carpeta del escritorio está directamente en él.
        Some(_) => path = desktop(),
    }
    for element in elements {
        if path.last().is_some_and(|&c| c != BACKSLASH) {
            path.push(BACKSLASH);
        }
        path.extend(name_of(element)?);
    }
    Some(match path.is_empty() {
        true if in_bin => Place::Bin,
        true => Place::Computer,
        false => Place::Path(path),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHParseDisplayName(
    name: *const u16,
    _context: u64,
    target: *mut *mut u8,
    wanted: u32,
    attributes: *mut u32,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        if name.is_null() {
            return E_INVALIDARG;
        }
        let name = units(name);
        let list = match name {
            [] => Ok(COMPUTER.to_vec()),
            _ if same(name, &wide(COMPUTER_NAME)) => Ok(COMPUTER.to_vec()),
            _ if bin::is_named(name) => Ok(bin::ELEMENT.to_vec()),
            _ => from_path(name),
        };
        let list = match list {
            Ok(list) => list,
            Err(status) => return status,
        };
        let status = give(target, &list);
        if !attributes.is_null() && status == S_OK {
            let place = resolve(*target).unwrap_or(Place::Desktop);
            *attributes = info::shell_attributes(&place) & wanted;
        }
        status
    }
}

/// En `target` tienen que caber 260 caracteres.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPathFromIDListW(list: *const u8, target: *mut u16) -> i32 {
    if target.is_null() {
        return 0;
    }
    let path = match unsafe { resolve(list) } {
        Some(Place::Path(path)) => path,
        Some(Place::Desktop) => desktop(),
        Some(Place::Computer | Place::Bin) | None => Vec::new(),
    };
    let fits = !path.is_empty() && path.len() < MAX_PATH;
    unsafe { put(target, if fits { &path } else { &[] }) };
    fits as i32
}

/// Ruta de la carpeta del escritorio.
pub fn desktop() -> Vec<u16> {
    let folder = FOLDERS.iter().find(|folder| folder.id == DESKTOP);
    let mut path = folder.map_or(Vec::new(), |folder| place(folder, true));
    path.pop(); // el nulo
    path
}

/// Lista de una de las carpetas del usuario o del sistema.
unsafe fn give_folder(target: *mut *mut u8, folder: &crate::Folder) -> i32 {
    let mut path = place(folder, true);
    path.pop();
    match from_path(&path) {
        Ok(list) => unsafe { give(target, &list) },
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderLocation(
    _window: u64,
    old: i32,
    target: *mut *mut u8,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        match old & 0xFF {
            OLD_DESKTOP => give(target, &[]),
            OLD_COMPUTER => give(target, &COMPUTER),
            bin::OLD_ID => give(target, &bin::ELEMENT),
            old => match FOLDERS.iter().find(|folder| folder.old == old) {
                Some(folder) => give_folder(target, folder),
                None => E_INVALIDARG,
            },
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetKnownFolderIDList(
    id: *const u8,
    _flags: u32,
    _token: u64,
    target: *mut *mut u8,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let id = object::guid(id);
        match id {
            DESKTOP => return give(target, &[]),
            bin::KNOWN_ID => return give(target, &bin::ELEMENT),
            _ => {}
        }
        match FOLDERS.iter().find(|folder| folder.id == id) {
            Some(folder) => give_folder(target, folder),
            None => FILE_NOT_FOUND,
        }
    }
}

// --- Trabajar con las listas ---

pub unsafe extern "system" fn ILGetSize(list: *const u8) -> u32 {
    if list.is_null() {
        return 0;
    }
    unsafe { content(list).len() as u32 + 2 }
}

unsafe extern "system" fn ILClone(list: *const u8) -> *mut u8 {
    if list.is_null() {
        return ptr::null_mut();
    }
    allocated_list([unsafe { content(list) }, &[]])
}

unsafe extern "system" fn ILCombine(first: *const u8, second: *const u8) -> *mut u8 {
    if first.is_null() && second.is_null() {
        return ptr::null_mut();
    }
    unsafe { allocated_list([content(first), content(second)]) }
}

unsafe extern "system" fn ILFindLastID(list: *const u8) -> *const u8 {
    if list.is_null() {
        return list;
    }
    let content = unsafe { content(list) };
    let last = elements(content).last().map_or(0, <[u8]>::len);
    list.wrapping_add(content.len() - last)
}

unsafe extern "system" fn ILFree(list: *mut u8) {
    unsafe { CoTaskMemFree(list) };
}

unsafe extern "system" fn ILIsEqual(a: *const u8, b: *const u8) -> i32 {
    if a.is_null() || b.is_null() {
        return (a == b) as i32;
    }
    unsafe { (content(a) == content(b)) as i32 }
}

/// Con `immediate`, solo si no hay otra carpeta por medio.
unsafe extern "system" fn ILIsParent(parent: *const u8, child: *const u8, immediate: i32) -> i32 {
    if parent.is_null() || child.is_null() {
        return 0;
    }
    let (parent, child) = unsafe { (content(parent), content(child)) };
    let Some(rest) = child.strip_prefix(parent) else {
        return 0;
    };
    (immediate == 0 || elements(rest).count() == 1) as i32
}

// --- `STRRET` ---

/// Un texto que devuelve `IShellFolder`, en una de sus tres formas.
#[repr(C)]
pub struct StrRet {
    kind: u32,
    value: Value,
}

#[repr(C)]
#[derive(Clone, Copy)]
union Value {
    text: *mut u16,
    offset: u32,
    narrow: [u8; 260],
}

impl StrRet {
    pub const fn empty() -> Self {
        Self {
            kind: 0,
            value: Value { narrow: [0; 260] },
        }
    }

    /// Con el texto, que suelta quien lo recibe. Nada si no hay memoria.
    pub fn new(text: &[u16]) -> Option<Self> {
        let text = allocated(text);
        (!text.is_null()).then_some(Self {
            kind: 0,
            value: Value { text },
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRetToStrW(
    value: *mut StrRet,
    item: *const u8,
    target: *mut *mut u16,
) -> i32 {
    const WIDE: u32 = 0;
    const OFFSET: u32 = 1;
    const NARROW: u32 = 2;
    if value.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        let narrow = |start: *const u8| {
            let length = (0..260).take_while(|&at| *start.add(at) != 0).count();
            let bytes = slice::from_raw_parts(start, length);
            wide(&String::from_utf8_lossy(bytes))
        };
        let text = match (*value).kind {
            WIDE => {
                // Ya lo ha reservado quien lo devuelve: solo cambia de manos.
                let text = (*value).value.text;
                (*value).value.text = ptr::null_mut();
                *target = text;
                return if text.is_null() { E_OUTOFMEMORY } else { S_OK };
            }
            OFFSET if !item.is_null() => narrow(item.add((*value).value.offset as usize)),
            NARROW => narrow((&raw const (*value).value.narrow).cast()),
            _ => return E_INVALIDARG,
        };
        *target = allocated(&text);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}
