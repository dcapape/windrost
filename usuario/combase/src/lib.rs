//! `combase.dll` de mi-os, que también hace de `ole32.dll`: la memoria y los
//! identificadores de COM, el portapapeles y arrastrar y soltar. Solo se pueden crear los
//! objetos de las propias DLL de mi-os; los demás fallan como en Windows cuando no están
//! registrados.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod apartment;
mod class;
mod clipboard;
mod context;
mod create;
mod drag;
mod lazy;
mod marshal;
mod medium;
mod object;
mod storage;
#[path = "../../shell32/src/stream.rs"]
mod stream;

use comun::user::process_heap;
use core::cell::UnsafeCell;
use core::ptr;

comun::runtime!();

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const CO_E_NOTINITIALIZED: i32 = 0x8004_01F0_u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapReAlloc(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn TlsAlloc() -> u32;
    fn TlsGetValue(index: u32) -> u64;
    fn TlsSetValue(index: u32, value: u64) -> i32;
}

struct Index(UnsafeCell<u32>);

// SAFETY: solo se escribe al cargar la DLL, antes de que nadie la use.
unsafe impl Sync for Index {}

/// Guarda por cada hilo cuántas veces ha iniciado COM y si lo hizo para él solo.
static INDEX: Index = Index(UnsafeCell::new(0));
const ALONE: u64 = 1;
const ONCE: u64 = 2;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_combase(_module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        // SAFETY: todavía no la usa nadie más.
        unsafe { *INDEX.0.get() = TlsAlloc() };
    }
    1
}

fn state() -> u64 {
    // SAFETY: el índice se obtuvo al cargar la DLL.
    unsafe { TlsGetValue(*INDEX.0.get()) }
}

fn set_state(value: u64) {
    apartment::changed(state(), value);
    // SAFETY: igual que arriba.
    unsafe { TlsSetValue(*INDEX.0.get(), value) };
}

// --- Inicio ---

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeEx(_reserved: u64, mode: u32) -> i32 {
    const APARTMENT_THREADED: u32 = 2;
    let alone = (mode & APARTMENT_THREADED != 0) as u64 * ALONE;
    match state() {
        0 => {
            set_state(ONCE | alone);
            S_OK
        }
        before if before & ALONE != alone => RPC_E_CHANGED_MODE,
        before => {
            set_state(before + ONCE);
            S_FALSE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitialize(_reserved: u64) -> i32 {
    CoInitializeEx(0, 2)
}

#[unsafe(no_mangle)]
pub extern "system" fn OleInitialize(_reserved: u64) -> i32 {
    CoInitializeEx(0, 2)
}

/// `RO_INIT_SINGLETHREADED` es el cero, y `RO_INIT_MULTITHREADED` el uno.
#[unsafe(no_mangle)]
pub extern "system" fn RoInitialize(kind: u32) -> i32 {
    CoInitializeEx(0, if kind == 0 { 2 } else { 0 })
}

#[unsafe(no_mangle)]
pub extern "system" fn CoUninitialize() {
    match state() {
        0 => {}
        last if last & !ALONE == ONCE => set_state(0),
        before => set_state(before - ONCE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn OleUninitialize() {
    CoUninitialize();
}

#[unsafe(no_mangle)]
pub extern "system" fn RoUninitialize() {
    CoUninitialize();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoIncrementMTAUsage(cookie: *mut u64) -> i32 {
    unsafe { *cookie = 1 };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDecrementMTAUsage(_cookie: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeSecurity(
    _descriptor: u64,
    _services: i32,
    _list: u64,
    _reserved: u64,
    _authentication: u32,
    _impersonation: u32,
    _authentication_list: u64,
    _capabilities: u32,
    _reserved_too: u64,
) -> i32 {
    if state() == 0 {
        CO_E_NOTINITIALIZED
    } else {
        S_OK
    }
}

/// No hay objetos de otros procesos a los que cambiar la seguridad.
#[unsafe(no_mangle)]
pub extern "system" fn CoSetProxyBlanket() -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    E_NOINTERFACE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetActivationFactory(
    _class: u64,
    _interface: *const Guid,
    factory: *mut u64,
) -> i32 {
    unsafe { *factory = 0 };
    REGDB_E_CLASSNOTREG
}

/// Un error con su explicación. No hay dónde guardarla, y contesta que sí.
#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateErrorW(_error: i32, _length: u32, _text: *const u16) -> i32 {
    1
}

/// Poder interrumpir las llamadas a otros programas, que no se hacen.
#[unsafe(no_mangle)]
pub extern "system" fn CoEnableCallCancellation(_reserved: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDisableCallCancellation(_reserved: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoCancelCall(_thread: u32, _seconds: u32) -> i32 {
    const CO_E_CANCEL_DISABLED: i32 = 0x8001_0140_u32 as i32;
    CO_E_CANCEL_DISABLED
}

/// Un objeto por un nombre escrito, como `Elevation:…`. No se entiende ninguno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetObject(
    _name: *const u16,
    _options: u64,
    _interface: *const Guid,
    target: *mut u64,
) -> i32 {
    const MK_E_SYNTAX: i32 = 0x8004_01E4_u32 as i32;
    unsafe { *target = 0 };
    MK_E_SYNTAX
}

/// Un archivo con carpetas dentro (`IStorage`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreateStorageEx(
    _name: *const u16,
    _mode: u32,
    _format: u32,
    _attributes: u32,
    _options: u64,
    _descriptor: u64,
    _interface: *const Guid,
    target: *mut u64,
) -> i32 {
    const STG_E_UNIMPLEMENTEDFUNCTION: i32 = 0x8003_00FE_u32 as i32;
    unsafe { *target = 0 };
    STG_E_UNIMPLEMENTEDFUNCTION
}

// --- Memoria ---

#[unsafe(no_mangle)]
pub extern "system" fn CoTaskMemAlloc(size: usize) -> *mut u8 {
    // SAFETY: es el montón del proceso.
    unsafe { HeapAlloc(process_heap(), 0, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemRealloc(block: *mut u8, size: usize) -> *mut u8 {
    unsafe {
        if block.is_null() {
            return CoTaskMemAlloc(size);
        }
        if size == 0 {
            CoTaskMemFree(block);
            return ptr::null_mut();
        }
        HeapReAlloc(process_heap(), 0, block, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemFree(block: *mut u8) {
    if !block.is_null() {
        unsafe { HeapFree(process_heap(), 0, block) };
    }
}

/// `PROPVARIANT`: solo tienen algo que soltar los textos y los bloques.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantClear(variant: *mut u8) -> i32 {
    const SIZE: usize = 24;
    const TEXT: u16 = 30;
    const WIDE_TEXT: u16 = 31;
    const CLASS: u16 = 72;
    if variant.is_null() {
        return S_OK;
    }
    unsafe {
        if let TEXT | WIDE_TEXT | CLASS = *variant.cast::<u16>() {
            CoTaskMemFree(*variant.add(8).cast::<*mut u8>());
        }
        variant.write_bytes(0, SIZE);
    }
    S_OK
}

// --- Identificadores ---

/// `GUID`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid {
    first: u32,
    second: u16,
    third: u16,
    rest: [u8; 8],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateGuid(target: *mut Guid) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let mut bytes = [0; 16];
    comun::random::fill(&mut bytes);
    // SAFETY: tienen el mismo tamaño y vale cualquier combinación de bits.
    let mut guid: Guid = unsafe { core::mem::transmute(bytes) };
    guid.third = guid.third & 0x0FFF | 0x4000; // versión 4: al azar
    guid.rest[0] = guid.rest[0] & 0x3F | 0x80;
    unsafe { *target = guid };
    S_OK
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`, con su nulo.
const GUID_TEXT: usize = 39;

fn guid_text(guid: &Guid) -> [u16; GUID_TEXT] {
    let mut text = [0; GUID_TEXT];
    let mut at = 0;
    let mut put = |c: u8| {
        text[at] = c as u16;
        at += 1;
    };
    let digits = |value: u64, count: u32, put: &mut dyn FnMut(u8)| {
        for index in (0..count).rev() {
            put(b"0123456789ABCDEF"[(value >> (index * 4)) as usize & 15]);
        }
    };
    put(b'{');
    digits(guid.first as u64, 8, &mut put);
    put(b'-');
    digits(guid.second as u64, 4, &mut put);
    put(b'-');
    digits(guid.third as u64, 4, &mut put);
    put(b'-');
    for (index, &byte) in guid.rest.iter().enumerate() {
        if index == 2 {
            put(b'-');
        }
        digits(byte as u64, 2, &mut put);
    }
    put(b'}');
    text
}

/// Devuelve cuántos caracteres ha escrito, o cero si no caben.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromGUID2(
    guid: *const Guid,
    target: *mut u16,
    size: i32,
) -> i32 {
    if size < GUID_TEXT as i32 {
        return 0;
    }
    let text = guid_text(unsafe { &*guid });
    unsafe { target.copy_from_nonoverlapping(text.as_ptr(), GUID_TEXT) };
    GUID_TEXT as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromCLSID(guid: *const Guid, target: *mut *mut u16) -> i32 {
    const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
    let block = CoTaskMemAlloc(GUID_TEXT * 2).cast();
    unsafe {
        *target = block;
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        StringFromGUID2(guid, block, GUID_TEXT as i32);
    }
    S_OK
}
