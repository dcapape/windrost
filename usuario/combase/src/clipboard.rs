//! The OLE clipboard, on top of that of `user32`.
//!
//! In Windows, `OleSetClipboard` leaves the data in the program's object and asks for them when
//! someone pastes them. The windrost clipboard only stores data, so they are all copied right away.
//! Only those that can be given as a block of memory or an `IStream` get through.

use crate::lazy::lazy;
use crate::medium::*;
use crate::object::{Object, Table, add_reference, interface, method, query, release};
use crate::{CO_E_NOTINITIALIZED, CoTaskMemFree, E_INVALIDARG, S_FALSE, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const CLIPBRD_E_CANT_OPEN: i32 = 0x8004_01D0_u32 as i32;
const CLIPBRD_E_CANT_EMPTY: i32 = 0x8004_01D1_u32 as i32;
const CLIPBRD_E_CANT_SET: i32 = 0x8004_01D2_u32 as i32;
const DATA_S_SAMEFORMATETC: i32 = 0x0004_0130;
const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
const DV_E_TYMED: i32 = 0x8004_0069_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: i32 = 0x8004_0003_u32 as i32;
/// `DATADIR_GET`.
const READ: u32 = 1;

lazy! { c"user32.dll":
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn EnumClipboardFormats(format: u32) -> u32;
    fn GetClipboardData(format: u32) -> u64;
    fn GetClipboardSequenceNumber() -> u32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn OpenClipboard(window: u64) -> i32;
    fn SetClipboardData(format: u32, block: u64) -> u64;
}

struct Current {
    /// The object that this program has put, or zero.
    object: u64,
    /// What number the clipboard was at when it was put.
    sequence: u32,
}

static CURRENT: Lock<Current> = Lock::new(Current {
    object: 0,
    sequence: 0,
});

/// Changes the current object and releases the previous one, once without the lock.
unsafe fn replace(object: u64) {
    let old = {
        let mut current = CURRENT.lock();
        current.sequence = unsafe { GetClipboardSequenceNumber() };
        core::mem::replace(&mut current.object, object)
    };
    unsafe { release(old) };
}

/// Everything left in an `IStream`, as a block.
pub unsafe fn read_stream(stream: u64) -> u64 {
    type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
    type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
    let mut data = Vec::new();
    unsafe {
        method::<Seek>(stream, 5)(stream, 0, 0, core::ptr::null_mut());
        loop {
            let (mut part, mut done) = ([0; 4096], 0);
            let status =
                method::<Read>(stream, 3)(stream, part.as_mut_ptr(), part.len() as u32, &mut done);
            data.extend(&part[..part.len().min(done as usize)]);
            if status < 0 {
                return 0;
            }
            if done == 0 {
                return new_block(&data);
            }
        }
    }
}

/// Asks the object for one of its formats and copies it into a block of its own, or returns zero.
unsafe fn render(object: u64, format: &Format) -> u64 {
    type GetData = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    let mut format = *format;
    format.medium &= MEMORY | STREAM;
    let mut medium = Medium::default();
    unsafe {
        if method::<GetData>(object, 3)(object, &format, &mut medium) < 0 {
            return 0;
        }
        let block = match medium.kind {
            _ if medium.value == 0 => 0,
            MEMORY => copy_block(medium.value),
            STREAM => read_stream(medium.value),
            _ => 0,
        };
        ReleaseStgMedium(&mut medium);
        block
    }
}

/// The formats that an object offers and can be stored.
pub unsafe fn offered(object: u64) -> Vec<Format> {
    type List = unsafe extern "system" fn(u64, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, u32, *mut Format, *mut u32) -> i32;
    let mut formats = Vec::new();
    unsafe {
        let mut list = 0;
        if method::<List>(object, 8)(object, READ, &mut list) != S_OK || list == 0 {
            return formats;
        }
        let (mut format, mut count) = (Format::new(0), 0);
        while method::<Next>(list, 3)(list, 1, &mut format, &mut count) == S_OK {
            // Which device it is for is not kept.
            CoTaskMemFree(format.device as *mut u8);
            format.device = 0;
            if format.aspect == Format::CONTENT && format.medium & (MEMORY | STREAM) != 0 {
                formats.push(format);
            }
        }
        release(list);
    }
    formats
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSetClipboard(object: u64) -> i32 {
    if state() == 0 {
        return CO_E_NOTINITIALIZED;
    }
    unsafe {
        // Before opening it: the program may use the clipboard to answer.
        let mut blocks = Vec::new();
        let formats = if object == 0 {
            Vec::new()
        } else {
            offered(object)
        };
        for format in &formats {
            let block = render(object, format);
            if block != 0 {
                blocks.push((format.format, block));
            }
        }
        let discard = |blocks: &[(u16, u64)]| blocks.iter().for_each(|&(_, b)| free_block(b));
        if !formats.is_empty() && blocks.is_empty() {
            return CLIPBRD_E_CANT_SET;
        }
        if OpenClipboard(0) == 0 {
            discard(&blocks);
            return CLIPBRD_E_CANT_OPEN;
        }
        if EmptyClipboard() == 0 {
            CloseClipboard();
            discard(&blocks);
            return CLIPBRD_E_CANT_EMPTY;
        }
        let mut result = S_OK;
        for (format, block) in blocks {
            // If it accepts it, the block now belongs to the clipboard.
            if SetClipboardData(format as u32, block) == 0 {
                free_block(block);
                result = CLIPBRD_E_CANT_SET;
            }
        }
        CloseClipboard();
        if object != 0 {
            add_reference(object);
        }
        replace(object);
        result
    }
}

/// The data are already copied: it only remains to release the object.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleFlushClipboard() -> i32 {
    if state() == 0 {
        return CO_E_NOTINITIALIZED;
    }
    unsafe { replace(0) };
    S_OK
}

/// Is what this program put with that object still in the clipboard?
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleIsCurrentClipboard(object: u64) -> i32 {
    let current = CURRENT.lock();
    let same = object != 0 && object == current.object;
    let unchanged = same && unsafe { GetClipboardSequenceNumber() } == current.sequence;
    if unchanged { S_OK } else { S_FALSE }
}

// --- Leer: `IDataObject` ---

const DATA_OBJECT: u128 = interface(0x10E);

static DATA_TABLE: Table<12> = Table([
    data_query as *const (),
    Object::<()>::add_reference as *const (),
    Object::<()>::release as *const (),
    data_get as *const (),
    data_get_here as *const (),
    data_has as *const (),
    data_canonical as *const (),
    data_set as *const (),
    data_list as *const (),
    data_watch as *const (),
    data_unwatch as *const (),
    data_watchers as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleGetClipboard(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    if state() == 0 {
        unsafe { *target = 0 };
        return CO_E_NOTINITIALIZED;
    }
    unsafe { *target = Object::create(&DATA_TABLE, ()) };
    S_OK
}

unsafe extern "system" fn data_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_OBJECT]) }
}

unsafe extern "system" fn data_has(_: u64, format: *const Format) -> i32 {
    let format = unsafe { &*format };
    if format.aspect != Format::CONTENT
        || unsafe { IsClipboardFormatAvailable(format.format as u32) } == 0
    {
        DV_E_FORMATETC
    } else if format.medium & MEMORY == 0 {
        DV_E_TYMED
    } else {
        S_OK
    }
}

unsafe extern "system" fn data_get(this: u64, format: *const Format, medium: *mut Medium) -> i32 {
    unsafe {
        *medium = Medium::default();
        let status = data_has(this, format);
        if status != S_OK {
            return status;
        }
        if OpenClipboard(0) == 0 {
            return CLIPBRD_E_CANT_OPEN;
        }
        // The one it returns belongs to the clipboard.
        let block = GetClipboardData((*format).format as u32);
        let copy = if block == 0 { 0 } else { copy_block(block) };
        CloseClipboard();
        if copy == 0 {
            return DV_E_FORMATETC;
        }
        *medium = Medium {
            kind: MEMORY,
            value: copy,
            owner: 0,
        };
    }
    S_OK
}

extern "system" fn data_get_here(_: u64, _: *const Format, _: *mut Medium) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn data_canonical(_: u64, from: *const Format, into: *mut Format) -> i32 {
    unsafe {
        *into = *from;
        (*into).device = 0;
    }
    DATA_S_SAMEFORMATETC
}

extern "system" fn data_set(_: u64, _: *const Format, _: *const Medium, _: i32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn data_list(_: u64, direction: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    if direction != READ {
        return E_NOTIMPL;
    }
    let mut formats = Vec::new();
    unsafe {
        if OpenClipboard(0) == 0 {
            return CLIPBRD_E_CANT_OPEN;
        }
        let mut last = 0;
        loop {
            last = EnumClipboardFormats(last);
            if last == 0 {
                break;
            }
            formats.push(Format::new(last as u16));
        }
        CloseClipboard();
        *target = list_formats(formats, 0);
    }
    S_OK
}

extern "system" fn data_watch(_: u64, _: *const Format, _: u32, _: u64, _: *mut u32) -> i32 {
    OLE_E_ADVISENOTSUPPORTED
}

extern "system" fn data_unwatch(_: u64, _: u32) -> i32 {
    OLE_E_ADVISENOTSUPPORTED
}

unsafe extern "system" fn data_watchers(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    OLE_E_ADVISENOTSUPPORTED
}

// --- `IEnumFORMATETC` ---

const FORMAT_LIST: u128 = interface(0x103);

struct List {
    formats: Vec<Format>,
    at: AtomicUsize,
}

static LIST_TABLE: Table<7> = Table([
    list_query as *const (),
    Object::<List>::add_reference as *const (),
    Object::<List>::release as *const (),
    list_next as *const (),
    list_skip as *const (),
    list_reset as *const (),
    list_clone as *const (),
]);

fn list_formats(formats: Vec<Format>, at: usize) -> u64 {
    let at = AtomicUsize::new(at);
    Object::create(&LIST_TABLE, List { formats, at })
}

/// The list of the formats that a program gives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFormatEnumerator(
    count: u32,
    formats: *const Format,
    target: *mut u64,
) -> i32 {
    if target.is_null() || formats.is_null() && count != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let formats = match count {
            0 => Vec::new(),
            _ => core::slice::from_raw_parts(formats, count as usize).to_vec(),
        };
        *target = list_formats(formats, 0);
    }
    S_OK
}

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[FORMAT_LIST]) }
}

unsafe extern "system" fn list_next(
    this: u64,
    count: u32,
    target: *mut Format,
    done: *mut u32,
) -> i32 {
    unsafe {
        let list = &Object::<List>::at(this).data;
        let at = list.at.load(Relaxed);
        let left = &list.formats[at..];
        let copied = left.len().min(count as usize);
        target.copy_from_nonoverlapping(left.as_ptr(), copied);
        list.at.store(at + copied, Relaxed);
        if !done.is_null() {
            *done = copied as u32;
        }
        if copied == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
}

unsafe extern "system" fn list_skip(this: u64, count: u32) -> i32 {
    let list = unsafe { &Object::<List>::at(this).data };
    let wanted = list.at.load(Relaxed) + count as usize;
    list.at.store(wanted.min(list.formats.len()), Relaxed);
    if wanted <= list.formats.len() {
        S_OK
    } else {
        S_FALSE
    }
}

unsafe extern "system" fn list_reset(this: u64) -> i32 {
    unsafe { &Object::<List>::at(this).data }
        .at
        .store(0, Relaxed);
    S_OK
}

unsafe extern "system" fn list_clone(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let list = &Object::<List>::at(this).data;
        *target = list_formats(list.formats.clone(), list.at.load(Relaxed));
    }
    S_OK
}
