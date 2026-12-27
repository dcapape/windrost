//! `oleaut32.dll` de mi-os: los textos de COM (`BSTR`) y el error del hilo. Los
//! programas suelen pedir sus funciones por número.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

mod values;

use comun::user::process_heap;
use core::ptr;

comun::runtime!();

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
/// Delante del texto va su tamaño en bytes. Con ocho, el texto queda alineado.
const HEADER: usize = 8;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn lstrlenW(text: *const u16) -> i32;
}

comun::numbered! {
    SysAllocString: SysAllocString = 2;
    SysReAllocString: SysReAllocString = 3;
    SysAllocStringLen: SysAllocStringLen = 4;
    SysReAllocStringLen: SysReAllocStringLen = 5;
    SysFreeString: SysFreeString = 6;
    SysStringLen: SysStringLen = 7;
    VariantInit: VariantInit = 8;
    VariantClear: VariantClear = 9;
    SafeArrayPutElement: SafeArrayPutElement = 26;
    DispGetIDsOfNames: DispGetIDsOfNames = 29;
    DispInvoke: DispInvoke = 30;
    SysStringByteLen: SysStringByteLen = 149;
    SysAllocStringByteLen: SysAllocStringByteLen = 150;
    LoadRegTypeLib: LoadRegTypeLib = 162;
    GetErrorInfo: GetErrorInfo = 200;
    SetErrorInfo: SetErrorInfo = 201;
    SafeArrayCreateVector: SafeArrayCreateVector = 411;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_oleaut32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Reserva un texto de `size` bytes, con un nulo detrás. Si no se da de dónde
/// copiarlo, queda sin rellenar.
unsafe extern "system" fn SysAllocStringByteLen(text: *const u8, size: u32) -> *mut u16 {
    unsafe {
        let block = HeapAlloc(process_heap(), 0, HEADER + size as usize + 2);
        if block.is_null() {
            return ptr::null_mut();
        }
        let start = block.add(HEADER);
        start.sub(4).cast::<u32>().write(size);
        if !text.is_null() {
            start.copy_from_nonoverlapping(text, size as usize);
        }
        start.add(size as usize).cast::<u16>().write_unaligned(0);
        start.cast()
    }
}

unsafe extern "system" fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16 {
    match length.checked_mul(2) {
        Some(size) => unsafe { SysAllocStringByteLen(text.cast(), size) },
        None => ptr::null_mut(),
    }
}

unsafe extern "system" fn SysAllocString(text: *const u16) -> *mut u16 {
    if text.is_null() {
        return ptr::null_mut();
    }
    unsafe { SysAllocStringLen(text, lstrlenW(text) as u32) }
}

unsafe extern "system" fn SysReAllocStringLen(
    old: *mut *mut u16,
    text: *const u16,
    length: u32,
) -> i32 {
    unsafe {
        let new = SysAllocStringLen(text, length);
        if new.is_null() {
            return 0;
        }
        SysFreeString(old.replace(new));
    }
    1
}

unsafe extern "system" fn SysReAllocString(old: *mut *mut u16, text: *const u16) -> i32 {
    unsafe { SysReAllocStringLen(old, text, lstrlenW(text) as u32) }
}

unsafe extern "system" fn SysFreeString(text: *mut u16) {
    if !text.is_null() {
        unsafe { HeapFree(process_heap(), 0, text.cast::<u8>().sub(HEADER)) };
    }
}

unsafe extern "system" fn SysStringByteLen(text: *const u16) -> u32 {
    if text.is_null() {
        return 0;
    }
    unsafe { *text.cast::<u32>().sub(1) }
}

unsafe extern "system" fn SysStringLen(text: *const u16) -> u32 {
    unsafe { SysStringByteLen(text) / 2 }
}

/// `VARIANT`: un tipo de dos bytes y, en el octavo, el valor.
const VARIANT: usize = 24;

unsafe extern "system" fn VariantInit(variant: *mut u8) {
    unsafe { variant.write_bytes(0, VARIANT) };
}

/// Solo pueden contener algo que soltar los textos: no hay objetos.
unsafe extern "system" fn VariantClear(variant: *mut u8) -> i32 {
    const TEXT: u16 = 8;
    unsafe {
        if *variant.cast::<u16>() == TEXT {
            SysFreeString(*variant.add(8).cast::<*mut u16>());
        }
        variant.write_bytes(0, 2);
    }
    S_OK
}

/// Nadie deja descripciones de errores.
unsafe extern "system" fn GetErrorInfo(_reserved: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    S_FALSE
}

extern "system" fn SetErrorInfo(_reserved: u32, _error: u64) -> i32 {
    S_OK
}

// Las listas de COM aún no están: es como si no quedara memoria para ellas.

extern "system" fn SafeArrayCreateVector(_kind: u16, _first: i32, _count: u32) -> u64 {
    0
}

extern "system" fn SafeArrayPutElement(_list: u64, _index: *const i32, _value: u64) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    E_INVALIDARG
}

// --- Llamar a un objeto por nombres (`IDispatch`) ---

/// Función número `index` del objeto que describe a otro (`ITypeInfo`).
unsafe fn method<F: Copy>(info: u64, index: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    // SAFETY: lo garantiza quien llama: es un objeto COM y la función es de ese tipo.
    unsafe {
        let table = *(info as *const *const u64);
        core::mem::transmute_copy(&*table.add(index))
    }
}

unsafe extern "system" fn DispGetIDsOfNames(
    info: u64,
    names: *const *const u16,
    count: u32,
    ids: *mut i32,
) -> i32 {
    type Names = unsafe extern "system" fn(u64, *const *const u16, u32, *mut i32) -> i32;
    // SAFETY: lo garantiza quien llama.
    unsafe { method::<Names>(info, 10)(info, names, count, ids) }
}

unsafe extern "system" fn DispInvoke(
    object: u64,
    info: u64,
    member: i32,
    how: u16,
    arguments: u64,
    result: u64,
    exception: u64,
    wrong: u64,
) -> i32 {
    type Invoke = unsafe extern "system" fn(u64, u64, i32, u16, u64, u64, u64, u64) -> i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let invoke = method::<Invoke>(info, 11);
        invoke(
            info, object, member, how, arguments, result, exception, wrong,
        )
    }
}

/// No hay ninguna biblioteca de tipos registrada.
unsafe extern "system" fn LoadRegTypeLib(
    _id: u64,
    _major: u16,
    _minor: u16,
    _language: u32,
    target: *mut u64,
) -> i32 {
    const NOT_REGISTERED: i32 = 0x8002_801D_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    NOT_REGISTERED
}
