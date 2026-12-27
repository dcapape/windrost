//! Lo que los monitores del sistema preguntan a `powrprof`, `setupapi` y `netapi32`:
//! la velocidad del procesador, los aparatos instalados y los usuarios.

use crate::memory::{LocalAlloc, LocalFree};
use crate::process::GetCurrentProcessId;
use crate::system::processors;
use crate::text::wide;
use crate::{Bool, TRUE, error};
use alloc::vec::Vec;
use comun::nt::{Status, WINDOWS_VERSION};
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

// --- `powrprof` ---

/// En megahercios. Si el procesador no la dice, se mide.
pub fn processor_speed() -> u32 {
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

/// Un número que no tiene nadie más: lleva el del proceso en la mitad alta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateLocallyUniqueId(id: *mut u64) -> Bool {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let own = (GetCurrentProcessId() as u64) << 32;
    unsafe { *id = own | NEXT.fetch_add(1, Ordering::Relaxed) as u64 };
    TRUE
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

/// En qué está el equipo: en un grupo de trabajo, y no en el dominio de una empresa.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetGetJoinInformation(
    _server: *const u16,
    name: *mut *mut u16,
    status: *mut u32,
) -> u32 {
    const IN_WORKGROUP: u32 = 2;
    let text: Vec<u16> = WORKGROUP.encode_utf16().chain([0]).collect();
    let block = LocalAlloc(0, text.len() * 2).cast::<u16>();
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    unsafe {
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        (*name, *status) = (block, IN_WORKGROUP);
    }
    0
}

const WORKGROUP: &str = "WORKGROUP";

/// Cuentas de Microsoft de una empresa: no hay ninguna.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetGetAadJoinInformation(
    _tenant: *const u16,
    found: *mut *mut u8,
) -> u32 {
    unsafe { *found = ptr::null_mut() };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn NetFreeAadJoinInformation(_information: *mut u8) {}

/// `DSROLE_PRIMARY_DOMAIN_INFO_BASIC`, y el nombre del grupo detrás.
#[repr(C)]
struct Role {
    role: u32,
    flags: u32,
    flat_name: *const u16,
    dns_name: *const u16,
    forest: *const u16,
    id: [u8; 16],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DsRoleGetPrimaryDomainInformation(
    _server: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    const BASIC: u32 = 1;
    if level != BASIC || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let name: Vec<u16> = WORKGROUP.encode_utf16().chain([0]).collect();
    let block = LocalAlloc(0, size_of::<Role>() + name.len() * 2);
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    // SAFETY: el bloque es de ese tamaño.
    unsafe {
        let name_at = block.add(size_of::<Role>()).cast::<u16>();
        name_at.copy_from_nonoverlapping(name.as_ptr(), name.len());
        block.cast::<Role>().write(Role {
            // Un equipo suelto, que no es un servidor.
            role: 0,
            flags: 0,
            flat_name: name_at,
            dns_name: ptr::null(),
            forest: ptr::null(),
            id: [0; 16],
        });
        *target = block;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DsRoleFreeMemory(block: *mut u8) {
    unsafe { LocalFree(block) };
}

/// `WKSTA_INFO_100`, con los nombres detrás.
#[repr(C)]
struct Workstation {
    platform: u32,
    computer: *const u16,
    group: *const u16,
    major: u32,
    minor: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetWkstaGetInfo(
    _server: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    const NT: u32 = 500;
    const INVALID_LEVEL: u32 = 124;
    if level != 100 {
        return INVALID_LEVEL;
    }
    let computer: Vec<u16> = crate::system::COMPUTER.encode_utf16().chain([0]).collect();
    let group: Vec<u16> = WORKGROUP.encode_utf16().chain([0]).collect();
    let units = computer.len() + group.len();
    let block = LocalAlloc(0, size_of::<Workstation>() + units * 2);
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    // SAFETY: el bloque es de ese tamaño.
    unsafe {
        let computer_at = block.add(size_of::<Workstation>()).cast::<u16>();
        let group_at = computer_at.add(computer.len());
        computer_at.copy_from_nonoverlapping(computer.as_ptr(), computer.len());
        group_at.copy_from_nonoverlapping(group.as_ptr(), group.len());
        block.cast::<Workstation>().write(Workstation {
            platform: NT,
            computer: computer_at,
            group: group_at,
            major: WINDOWS_VERSION[0],
            minor: WINDOWS_VERSION[1],
        });
        *target = block;
    }
    0
}

macro_rules! net_answers {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )*)* };
}

net_answers! {
    // ERROR_NO_SUCH_DOMAIN y ERROR_NO_SITENAME: no hay un dominio al que preguntar.
    1355 => { DsGetDcNameW DsGetDcNameA }
    1919 => { DsGetSiteNameW }
    2453 => { NetGetDCName NetGetAnyDCName }
    // Los grupos de usuarios y las normas de las contraseñas.
    2220 => { NetLocalGroupGetInfo NetGroupGetInfo NetLocalGroupGetMembers }
    error::NOT_SUPPORTED => {
        NetUserChangePassword NetUserModalsGet NetUserModalsSet NetUserSetInfo NetUserAdd
        NetUserDel NetGroupEnum NetLocalGroupEnum NetUserGetLocalGroups NetServerEnum
        NetValidatePasswordPolicy NetShareAdd NetShareDel NetShareGetInfo NetUseAdd
        NetWkstaUserEnum NetSessionEnum NetServerGetInfo NetStatisticsGet Netbios
        // Las carpetas de la web.
        DavFlushFile DavGetExtendedError DavGetHTTPFromUNCPath DavGetUNCFromHTTPPath
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn NetValidatePasswordPolicyFree(_block: *mut *mut u8) -> u32 {
    0
}
