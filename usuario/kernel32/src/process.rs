use crate::native::*;
use crate::text::{copy_text, pointer, to_wide, units, wide};
use crate::{Bool, check, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, Teb};
use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

#[unsafe(no_mangle)]
pub extern "system" fn ExitProcess(code: u32) -> ! {
    // SAFETY: no tiene requisitos.
    unsafe { RtlExitUserProcess(code) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcess() -> u64 {
    CURRENT_PROCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateProcess(process: u64, code: u32) -> Bool {
    // SAFETY: si el identificador no es válido, el núcleo lo rechaza.
    check(unsafe { NtTerminateProcess(process, code) })
}

fn teb() -> *const Teb {
    let teb;
    // SAFETY: GS apunta siempre al bloque de entorno, que empieza con su dirección.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly)) };
    teb
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessId() -> u32 {
    // SAFETY: el bloque de entorno siempre es válido.
    unsafe { (*teb()).process_id as u32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThreadId() -> u32 {
    // SAFETY: el bloque de entorno siempre es válido.
    unsafe { (*teb()).thread_id as u32 }
}

/// Un error siempre termina el proceso sin preguntar, así que solo se recuerda.
#[unsafe(no_mangle)]
pub extern "system" fn SetErrorMode(mode: u32) -> u32 {
    static MODE: AtomicU32 = AtomicU32::new(0);
    MODE.swap(mode, Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineW() -> *const u16 {
    // SAFETY: el núcleo la termina en nulo.
    unsafe { (*parameters()).command_line.buffer }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineA() -> *const u8 {
    static CONVERTED: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    if CONVERTED.load(Ordering::Relaxed).is_null() {
        // SAFETY: igual que arriba.
        let text = units(unsafe { &(*parameters()).command_line });
        let mut text = String::from_utf16_lossy(text).into_bytes();
        text.push(0);
        CONVERTED.store(text.leak().as_mut_ptr(), Ordering::Relaxed);
    }
    CONVERTED.load(Ordering::Relaxed)
}

/// `STARTUPINFO`; las versiones `A` y `W` solo cambian el tipo de los punteros.
#[repr(C)]
pub struct StartupInfo {
    size: u32,
    texts: [u64; 3],
    window: [u32; 8],
    show: [u16; 2],
    reserved: u64,
    standard: [u64; 3],
}

const _: () = assert!(size_of::<StartupInfo>() == 104);

unsafe fn startup_info(target: *mut StartupInfo) {
    unsafe {
        *target = StartupInfo {
            size: size_of::<StartupInfo>() as u32,
            texts: [0; 3],
            window: [0; 8],
            show: [0; 2],
            reserved: 0,
            standard: [0; 3],
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoW(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoA(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

/// Variables de entorno, cada una como `NOMBRE=valor`.
fn variables() -> impl Iterator<Item = &'static [u16]> {
    // SAFETY: el núcleo pone la lista, que acaba en un texto vacío.
    let mut next = unsafe { (*parameters()).environment }.cast_const();
    core::iter::from_fn(move || {
        let variable = unsafe { wide(next) };
        next = next.wrapping_add(variable.len() + 1);
        (!variable.is_empty()).then_some(variable)
    })
}

fn find_variable(name: &[u16]) -> Option<&'static [u16]> {
    let upper = |c: &u16| match *c {
        c @ 0x61..=0x7A => c - 0x20,
        c => c,
    };
    let value = variables().find_map(|variable| {
        let equals = variable.iter().position(|&c| c == b'=' as u16)?;
        let same = variable[..equals]
            .iter()
            .map(upper)
            .eq(name.iter().map(upper));
        same.then_some(&variable[equals + 1..])
    });
    if value.is_none() {
        fail(error::ENVVAR_NOT_FOUND);
    }
    value
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableW(
    name: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    let value = find_variable(unsafe { wide(name) });
    value.map_or(0, |value| unsafe { copy_text(value, buffer, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableA(
    name: *const u8,
    buffer: *mut u8,
    size: u32,
) -> u32 {
    let name = unsafe { to_wide(name) };
    let value = find_variable(unsafe { wide(pointer(&name)) });
    value.map_or(0, |value| {
        let value = String::from_utf16_lossy(value);
        unsafe { copy_text(value.as_bytes(), buffer, size) }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsW() -> *mut u16 {
    let mut copy: Vec<u16> = Vec::new();
    for variable in variables() {
        copy.extend(variable);
        copy.push(0);
    }
    copy.push(0);
    copy.leak().as_mut_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeEnvironmentStringsW(block: *mut u16) -> Bool {
    unsafe { crate::memory::HeapFree(crate::memory::GetProcessHeap(), 0, block.cast()) }
}
