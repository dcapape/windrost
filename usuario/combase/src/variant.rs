//! `PROPVARIANT`: a value with its type, like `VARIANT`, but also with simple lists, blocks of
//! bytes and ordinary texts.

use crate::lazy::lazy;
use crate::medium::new_block;
use crate::object::{add_reference, release};
use crate::{CoTaskMemAlloc, CoTaskMemFree, S_OK};
use core::ptr;

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const BAD_KIND: i32 = 0x8003_0057_u32 as i32;

const SIZE: usize = 24;

const BSTR: u16 = 8;
const DISPATCH: u16 = 9;
const VARIANT: u16 = 12;
const UNKNOWN: u16 = 13;
const TEXT: u16 = 30;
const WIDE_TEXT: u16 = 31;
const BLOB: u16 = 65;
const STREAM: u16 = 66;
const STORAGE: u16 = 67;
const STREAM_OBJECT: u16 = 68;
const STORAGE_OBJECT: u16 = 69;
const BLOB_OBJECT: u16 = 70;
const CLIPBOARD: u16 = 71;
const CLASS: u16 = 72;
const VECTOR: u16 = 0x1000;
const ARRAY: u16 = 0x2000;
const BY_REFERENCE: u16 = 0x4000;

lazy! { c"oleaut32.dll":
    fn SysAllocStringByteLen(text: *const u8, size: u32) -> *mut u8;
    fn SysFreeString(text: *mut u8);
    fn SysStringByteLen(text: *const u8) -> u32;
    fn VariantClear(variant: *mut u8) -> i32;
    fn VariantCopy(target: *mut u8, source: *const u8) -> i32;
}

/// What an element of a list takes up, or the single value in the eighth byte.
fn size_of_kind(kind: u16) -> Option<usize> {
    Some(match kind {
        0 | 1 => 0,
        16 | 17 => 1,
        2 | 11 | 18 => 2,
        3 | 4 | 10 | 19 | 22 | 23 => 4,
        5..=9 | 13 | 20 | 21 | 64 | TEXT | WIDE_TEXT => 8,
        STREAM | STORAGE | STREAM_OBJECT | STORAGE_OBJECT => 8,
        VARIANT => SIZE,
        CLIPBOARD => 16,
        CLASS => 16,
        _ => return None,
    })
}

unsafe fn copy_bytes(source: *const u8, size: usize) -> Result<*mut u8, i32> {
    if source.is_null() {
        return Ok(ptr::null_mut());
    }
    let copy = CoTaskMemAlloc(size);
    if copy.is_null() {
        return Err(E_OUTOFMEMORY);
    }
    unsafe { copy.copy_from_nonoverlapping(source, size) };
    Ok(copy)
}

unsafe fn text_size<T: Copy + Default + PartialEq>(text: *const T) -> usize {
    let mut length = 0;
    unsafe {
        while !text.is_null() && *text.add(length) != T::default() {
            length += 1;
        }
    }
    (length + 1) * size_of::<T>()
}

/// Copies whatever is held by a value that has already been copied as is.
unsafe fn own(kind: u16, value: *mut u8) -> Result<(), i32> {
    unsafe {
        let pointer = value.cast::<*mut u8>();
        match kind {
            TEXT => *pointer = copy_bytes(*pointer, text_size(*pointer))?,
            WIDE_TEXT => {
                *pointer = copy_bytes(*pointer, text_size(pointer.cast::<*const u16>().read()))?
            }
            BSTR if !(*pointer).is_null() => {
                *pointer = SysAllocStringByteLen(*pointer, SysStringByteLen(*pointer));
                if (*pointer).is_null() {
                    return Err(E_OUTOFMEMORY);
                }
            }
            DISPATCH | UNKNOWN | STREAM | STORAGE | STREAM_OBJECT | STORAGE_OBJECT
                if !(*pointer).is_null() =>
            {
                add_reference(*pointer as u64);
            }
            // How many bytes there are and where they are.
            BLOB | BLOB_OBJECT => {
                let size = value.cast::<u32>().read() as usize;
                *pointer.add(1) = copy_bytes(*pointer.add(1), size)?;
            }
            // The same, but counting the four of the format, and with one more pointer.
            CLIPBOARD => {
                let size = value.cast::<u32>().read().saturating_sub(4) as usize;
                *pointer.add(1) = copy_bytes(*pointer.add(1), size)?;
            }
            VARIANT => {
                let mut copy = [0u64; SIZE / 8];
                match PropVariantCopy((&raw mut copy).cast(), value) {
                    S_OK => value.cast::<[u64; SIZE / 8]>().write(copy),
                    status => return Err(status),
                }
            }
            _ => {}
        }
    }
    Ok(())
}

unsafe fn free(kind: u16, value: *mut u8) {
    unsafe {
        let pointer = value.cast::<*mut u8>();
        match kind {
            TEXT | WIDE_TEXT => CoTaskMemFree(*pointer),
            BSTR if !(*pointer).is_null() => SysFreeString(*pointer),
            DISPATCH | UNKNOWN | STREAM | STORAGE | STREAM_OBJECT | STORAGE_OBJECT => {
                release(*pointer as u64)
            }
            BLOB | BLOB_OBJECT | CLIPBOARD => CoTaskMemFree(*pointer.add(1)),
            VARIANT => {
                PropVariantClear(value);
            }
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantCopy(target: *mut u8, source: *const u8) -> i32 {
    unsafe {
        let mut copy = source.cast::<[u64; SIZE / 8]>().read();
        let value = (&raw mut copy).cast::<u8>().add(8);
        let kind = source.cast::<u16>().read();
        let simple = kind & !VECTOR;
        let result = if kind & ARRAY != 0 {
            copy = [0; SIZE / 8];
            match VariantCopy((&raw mut copy).cast(), source) {
                S_OK => Ok(()),
                status => Err(status),
            }
        } else if kind & BY_REFERENCE != 0 || kind == 14 {
            Ok(())
        } else if kind & VECTOR == 0 {
            match kind {
                VARIANT => Err(BAD_KIND),
                // A single identifier goes separately.
                CLASS => copy_bytes(value.cast::<*const u8>().read(), 16)
                    .map(|class| value.cast::<*mut u8>().write(class)),
                BLOB | BLOB_OBJECT => own(kind, value),
                CLIPBOARD => {
                    let data = value.cast::<*const u8>().read();
                    match copy_bytes(data, 16) {
                        Ok(data) if !data.is_null() => {
                            value.cast::<*mut u8>().write(data);
                            own(kind, data)
                        }
                        other => other.map(drop),
                    }
                }
                kind if size_of_kind(kind).is_some() => own(kind, value),
                _ => Err(BAD_KIND),
            }
        } else if let Some(size) = size_of_kind(simple).filter(|size| *size > 0) {
            let count = value.cast::<u32>().read() as usize;
            let start = value.cast::<*mut u8>().add(1);
            match copy_bytes(*start, count * size) {
                Ok(elements) => {
                    *start = elements;
                    let mut own_all = (0..count).filter(|_| !elements.is_null());
                    own_all.try_for_each(|at| own(simple, elements.add(at * size)))
                }
                Err(status) => Err(status),
            }
        } else {
            Err(BAD_KIND)
        };
        match result {
            Ok(()) => {
                target.cast::<[u64; SIZE / 8]>().write(copy);
                S_OK
            }
            Err(status) => status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantClear(variant: *mut u8) -> i32 {
    if variant.is_null() {
        return S_OK;
    }
    unsafe {
        let kind = variant.cast::<u16>().read();
        let value = variant.add(8);
        let pointer = value.cast::<*mut u8>();
        let simple = kind & !VECTOR;
        let mut status = S_OK;
        if kind & ARRAY != 0 {
            if VariantClear(variant) != S_OK {
                status = BAD_KIND;
            }
        } else if kind & BY_REFERENCE != 0 {
        } else if kind & VECTOR == 0 {
            match kind {
                CLASS => CoTaskMemFree(*pointer),
                CLIPBOARD if !(*pointer).is_null() => {
                    free(kind, *pointer);
                    CoTaskMemFree(*pointer);
                }
                CLIPBOARD | VARIANT => {}
                kind if size_of_kind(kind).is_some() || matches!(kind, 14 | BLOB | BLOB_OBJECT) => {
                    free(kind, value);
                }
                _ => status = BAD_KIND,
            }
        } else if let Some(size) = size_of_kind(simple) {
            let count = value.cast::<u32>().read() as usize;
            let elements = *pointer.add(1);
            if !elements.is_null() {
                for at in 0..count {
                    free(simple, elements.add(at * size));
                }
                CoTaskMemFree(elements);
            }
        } else {
            status = BAD_KIND;
        }
        variant.write_bytes(0, SIZE);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreePropVariantArray(count: u32, variants: *mut u8) -> i32 {
    if variants.is_null() {
        return crate::E_INVALIDARG;
    }
    for at in 0..count as usize {
        unsafe { PropVariantClear(variants.add(at * SIZE)) };
    }
    S_OK
}

/// Copies what is put in the clipboard, according to what it is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleDuplicateData(source: u64, format: u16, _flags: u32) -> u64 {
    const BITMAP: u16 = 2;
    const METAFILE: u16 = 3;
    const PALETTE: u16 = 9;
    const ENHANCED_METAFILE: u16 = 14;
    const DEFAULT_SIZE: u32 = 0;
    if source == 0 {
        return 0;
    }
    unsafe {
        match format {
            BITMAP => CopyImage(source, 0, 0, 0, DEFAULT_SIZE),
            // `gdi32` has neither metafiles nor palettes to copy.
            METAFILE | PALETTE | ENHANCED_METAFILE => 0,
            // An empty one is also copied.
            _ => match crate::medium::copy_block(source) {
                0 => new_block(&[]),
                copy => copy,
            },
        }
    }
}

lazy! { c"user32.dll":
    fn CopyImage(image: u64, kind: u32, width: i32, height: i32, flags: u32) -> u64;
}
