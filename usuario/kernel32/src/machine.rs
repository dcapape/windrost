//! Lo que los monitores del sistema preguntan a `powrprof`, `setupapi` y `netapi32`:
//! la velocidad del procesador, los aparatos instalados y los usuarios.

use crate::memory::{LocalAlloc, LocalFree};
use crate::process::GetCurrentProcessId;
use crate::system::processors;
use crate::text::wide;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::Status;
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

// --- `powrprof` ---

/// En megahercios. Si el procesador no la dice, se mide.
fn processor_speed() -> u32 {
    const FREQUENCY_LEAF: u32 = 0x16;
    /// Diez milisegundos, en unidades de 100 ns.
    const SAMPLE: i64 = 100_000;
    static KNOWN: AtomicU32 = AtomicU32::new(0);
    let known = KNOWN.load(Ordering::Relaxed);
    if known != 0 {
        return known;
    }
    let mut speed = match __cpuid(0).eax >= FREQUENCY_LEAF {
        true => __cpuid(FREQUENCY_LEAF).eax & 0xFFFF,
        false => 0,
    };
    if speed == 0 {
        // SAFETY: todos los procesadores de 64 bits tienen ese contador.
        let (start, cycles) = unsafe { (crate::time::uptime(), _rdtsc()) };
        let elapsed = loop {
            let elapsed = crate::time::uptime() - start;
            if elapsed >= SAMPLE {
                break elapsed;
            }
        };
        // SAFETY: igual que arriba.
        let cycles = unsafe { _rdtsc() } - cycles;
        speed = (cycles * 10 / elapsed as u64) as u32;
    }
    KNOWN.store(speed, Ordering::Relaxed);
    speed
}

/// Solo la velocidad: un `PROCESSOR_POWER_INFORMATION` por procesador.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNtPowerInformation(
    level: u32,
    _input: u64,
    _input_size: u32,
    target: *mut [u32; 6],
    size: u32,
) -> u32 {
    const PROCESSOR_INFORMATION: u32 = 11;
    const BUFFER_TOO_SMALL: u32 = 0xC000_0023;
    if level != PROCESSOR_INFORMATION {
        return Status::NOT_SUPPORTED.0;
    }
    let processors = processors();
    if size < 24 * processors || target.is_null() {
        return BUFFER_TOO_SMALL;
    }
    let speed = processor_speed();
    for number in 0..processors {
        // Número, velocidad máxima, actual y límite, y estados de reposo.
        unsafe { *target.add(number as usize) = [number, speed, speed, speed, 0, 0] };
    }
    0
}

// --- `setupapi` ---
//
// Las listas de aparatos salen siempre vacías: no hay baterías ni otros que contar.

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiGetClassDevsW(_: u64, _: u64, _: u64, _: u32) -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiDestroyDeviceInfoList(_list: u64) -> Bool {
    TRUE
}

macro_rules! no_devices {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            const NO_MORE_ITEMS: u32 = 259;
            fail(NO_MORE_ITEMS)
        }
    )* };
}

no_devices! {
    SetupDiEnumDeviceInfo SetupDiEnumDeviceInterfaces SetupDiGetDeviceInterfaceDetailW
    SetupDiGetDeviceRegistryPropertyW
}

/// La clave del registro de un dispositivo.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDiOpenDevRegKey(
    _list: u64,
    _device: u64,
    _scope: u32,
    _profile: u32,
    _kind: u32,
    _access: u32,
) -> u64 {
    const NO_SUCH_DEVINST: u32 = 0xE000_020B;
    fail(NO_SUCH_DEVINST);
    u64::MAX
}

/// Un número que no tiene nadie más: lleva el del proceso en la mitad alta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateLocallyUniqueId(id: *mut u64) -> Bool {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let own = (GetCurrentProcessId() as u64) << 32;
    unsafe { *id = own | NEXT.fetch_add(1, Ordering::Relaxed) as u64 };
    TRUE
}

// --- `cfgmgr32` ---
//
// Lo mismo, con los errores de los aparatos.

const NO_SUCH_DEVICE: u32 = 13;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Parent(parent: *mut u32, _device: u32, _flags: u32) -> u32 {
    unsafe { *parent = 0 };
    NO_SUCH_DEVICE
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Request_Device_EjectW(
    _device: u32,
    _reason: *mut i32,
    _name: *mut u16,
    _size: u32,
    _flags: u32,
) -> u32 {
    NO_SUCH_DEVICE
}

/// Avisos de que se enchufa o se quita algo. Se apuntan, y no llega ninguno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Register_Notification(
    _filter: u64,
    _context: u64,
    _callback: u64,
    notification: *mut u64,
) -> u32 {
    unsafe { *notification = 1 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Unregister_Notification(_notification: u64) -> u32 {
    0
}

/// El error de Windows que corresponde a uno de estos, o el que se diga si no hay.
#[unsafe(no_mangle)]
pub extern "system" fn CM_MapCrToWin32Err(result: u32, other: u32) -> u32 {
    match result {
        0 => 0,
        NO_SUCH_DEVICE => error::NOT_FOUND,
        _ => other,
    }
}

// --- `netapi32` ---

/// `USER_INFO_23`; `USER_INFO_0` es solo el nombre.
#[repr(C)]
struct User {
    name: *const u16,
    full_name: *const u16,
    comment: *const u16,
    flags: u32,
    sid: *const u8,
}

/// Datos del único usuario, en un bloque que se suelta con `NetApiBufferFree`.
unsafe fn describe_user(level: u32, target: *mut *mut u8) -> u32 {
    const INVALID_LEVEL: u32 = 124;
    const NORMAL_ACCOUNT: u32 = 0x201;
    if !matches!(level, 0 | 23) {
        return INVALID_LEVEL;
    }
    let sid = crate::security::USER;
    let name: Vec<u16> = crate::other::USER.encode_utf16().chain([0]).collect();
    let block = LocalAlloc(0, size_of::<User>() + sid.len() + name.len() * 2);
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    // SAFETY: el bloque es de ese tamaño, y el identificador tiene un número par de bytes.
    unsafe {
        let sid_at = block.add(size_of::<User>());
        let name_at = sid_at.add(sid.len()).cast::<u16>();
        sid_at.copy_from_nonoverlapping(sid.as_ptr(), sid.len());
        name_at.copy_from_nonoverlapping(name.as_ptr(), name.len());
        block.cast::<User>().write(User {
            name: name_at,
            full_name: name_at,
            comment: name_at.add(name.len() - 1),
            flags: NORMAL_ACCOUNT,
            sid: sid_at,
        });
        *target = block;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserEnum(
    _server: *const u16,
    level: u32,
    _filter: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    _resume: *mut u32,
) -> u32 {
    unsafe {
        let result = describe_user(level, target);
        if result == 0 {
            (*read, *total) = (1, 1);
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserGetInfo(
    _server: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    const USER_NOT_FOUND: u32 = 2221;
    unsafe {
        *target = ptr::null_mut();
        let known = crate::other::USER.encode_utf16();
        if !wide(name).iter().copied().eq(known) {
            return USER_NOT_FOUND;
        }
        describe_user(level, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferFree(block: *mut u8) -> u32 {
    unsafe { LocalFree(block) };
    0
}

/// Las carpetas compartidas con otros equipos: no hay quien las comparta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareEnum(
    _server: *const u16,
    _level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    _resume: *mut u32,
) -> u32 {
    const SERVER_NOT_STARTED: u32 = 2114;
    unsafe { (*target, *read, *total) = (ptr::null_mut(), 0, 0) };
    SERVER_NOT_STARTED
}
