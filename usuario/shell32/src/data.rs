//! Archivos como datos (`IDataObject`): lo que se lleva al portapapeles, se arrastra o se le
//! da a un programa para que lo abra. El programa puede añadirle formatos suyos.

use crate::lazy::lazy;
use crate::object::{Object, Table, interface, method, query};
use crate::text::{terminated, wide};
use crate::{E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, S_OK, dropped};
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;

lazy! { c"user32.dll":
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

/// `FORMATETC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format {
    format: u16,
    device: u64,
    aspect: u32,
    index: i32,
    medium: u32,
}

impl Format {
    const CONTENT: u32 = 1;

    /// El contenido entero, en un bloque de memoria.
    fn new(format: u16) -> Self {
        Self {
            format,
            device: 0,
            aspect: Self::CONTENT,
            index: -1,
            medium: MEMORY,
        }
    }
}

/// `STGMEDIUM`.
#[repr(C)]
#[derive(Default)]
struct Medium {
    kind: u32,
    value: u64,
    owner: u64,
}

/// `TYMED_HGLOBAL`, el único sitio en el que se dan.
const MEMORY: u32 = 1;

pub const DATA_OBJECT: u128 = interface(0x10E);
/// `CF_HDROP`.
const FILES: u16 = 15;
const READ: u32 = 1;
const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
const DV_E_TYMED: i32 = 0x8004_0069_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *const u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CreateFormatEnumerator(count: u32, formats: *const Format, target: *mut u64) -> i32;
    fn ReleaseStgMedium(medium: *mut Medium);
}

/// Cada formato con su contenido.
type Data = Object<Lock<Vec<(u16, Vec<u8>)>>>;

static TABLE: Table<12> = Table([
    data_query as *const (),
    Data::add_reference as *const (),
    Data::release as *const (),
    get as *const (),
    get_here as *const (),
    has as *const (),
    canonical as *const (),
    set as *const (),
    list as *const (),
    watch as *const (),
    unwatch as *const (),
    watchers as *const (),
]);

/// Un objeto con esos archivos.
pub fn of_files(paths: &[Vec<u16>]) -> u64 {
    Data::create(&TABLE, Lock::new([(FILES, dropped::block(paths))].into()))
}

/// Lo mismo, diciendo si se quiere copiar o mover.
pub fn of_files_for(paths: &[Vec<u16>], effect: u32) -> u64 {
    let effect = (effect_format(), effect.to_le_bytes().to_vec());
    let files = (FILES, dropped::block(paths));
    Data::create(&TABLE, Lock::new([files, effect].into()))
}

fn effect_format() -> u16 {
    let name = terminated(&wide("Preferred DropEffect"));
    // SAFETY: el texto acaba en nulo.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) as u16 }
}

/// Si lo que lleva un objeto se quería copiar o mover.
pub unsafe fn number_in(object: u64) -> Option<u32> {
    type Get = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    let mut medium = Medium::default();
    unsafe {
        let format = Format::new(effect_format());
        if method::<Get>(object, 3)(object, &format, &mut medium) != S_OK {
            return None;
        }
        let start = GlobalLock(medium.value).cast::<u32>();
        let has_it = !start.is_null() && GlobalSize(medium.value) >= size_of::<u32>();
        let number = has_it.then(|| start.read_unaligned());
        GlobalUnlock(medium.value);
        ReleaseStgMedium(&mut medium);
        number
    }
}

/// Las rutas que lleva un objeto, que puede ser del programa.
pub unsafe fn files_in(object: u64) -> Vec<Vec<u16>> {
    type Get = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    let mut medium = Medium::default();
    unsafe {
        let status = method::<Get>(object, 3)(object, &Format::new(FILES), &mut medium);
        if status != S_OK {
            return Vec::new();
        }
        let files = dropped::all(medium.value);
        ReleaseStgMedium(&mut medium);
        files
    }
}

unsafe extern "system" fn data_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_OBJECT]) }
}

unsafe extern "system" fn has(this: u64, format: *const Format) -> i32 {
    let format = unsafe { &*format };
    let data = unsafe { Data::at(this) }.data.lock();
    let is_known = data.iter().any(|(known, _)| *known == format.format);
    if format.aspect != Format::CONTENT || !is_known {
        DV_E_FORMATETC
    } else if format.medium & MEMORY == 0 {
        DV_E_TYMED
    } else {
        S_OK
    }
}

unsafe extern "system" fn get(this: u64, format: *const Format, target: *mut Medium) -> i32 {
    const MOVABLE: u32 = 2;
    unsafe {
        *target = Medium::default();
        let status = has(this, format);
        if status != S_OK {
            return status;
        }
        let data = Data::at(this).data.lock();
        let found = data.iter().find(|(known, _)| *known == (*format).format);
        let Some((_, content)) = found else {
            return DV_E_FORMATETC;
        };
        let block = GlobalAlloc(MOVABLE, content.len());
        if block == 0 {
            return E_OUTOFMEMORY;
        }
        let start = GlobalLock(block).cast_mut();
        start.copy_from_nonoverlapping(content.as_ptr(), content.len());
        GlobalUnlock(block);
        *target = Medium {
            kind: MEMORY,
            value: block,
            owner: 0,
        };
    }
    S_OK
}

extern "system" fn get_here(_: u64, _: *const Format, _: *mut Medium) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn canonical(_: u64, from: *const Format, into: *mut Format) -> i32 {
    const SAME: i32 = 0x0004_0130;
    unsafe {
        *into = *from;
        (*into).device = 0;
    }
    SAME
}

/// Con `give`, los datos pasan a ser del objeto, que aquí los copia y los suelta.
unsafe extern "system" fn set(
    this: u64,
    format: *const Format,
    from: *mut Medium,
    give: i32,
) -> i32 {
    if format.is_null() || from.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if (*from).kind != MEMORY {
            return DV_E_TYMED;
        }
        let start = GlobalLock((*from).value);
        if start.is_null() {
            return E_INVALIDARG;
        }
        let content = slice::from_raw_parts(start, GlobalSize((*from).value)).to_vec();
        GlobalUnlock((*from).value);
        let format = (*format).format;
        let mut data = Data::at(this).data.lock();
        data.retain(|(known, _)| *known != format);
        data.push((format, content));
        drop(data);
        if give != 0 {
            ReleaseStgMedium(from);
        }
    }
    S_OK
}

unsafe extern "system" fn list(this: u64, direction: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    if direction != READ {
        return E_NOTIMPL;
    }
    let data = unsafe { Data::at(this) }.data.lock();
    let formats: Vec<Format> = data.iter().map(|(known, _)| Format::new(*known)).collect();
    drop(data);
    unsafe { CreateFormatEnumerator(formats.len() as u32, formats.as_ptr(), target) }
}

const NO_NOTICES: i32 = 0x8004_0003_u32 as i32;

extern "system" fn watch(_: u64, _: *const Format, _: u32, _: u64, _: *mut u32) -> i32 {
    NO_NOTICES
}

extern "system" fn unwatch(_: u64, _: u32) -> i32 {
    NO_NOTICES
}

unsafe extern "system" fn watchers(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    NO_NOTICES
}
