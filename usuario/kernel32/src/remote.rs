//! Memoria de otros procesos, y lo que se puede saber de sus páginas.

use crate::memory::VirtualProtect;
use crate::native::*;
use crate::process::GetCurrentProcess;
use crate::processes::{VirtualQueryEx, image_path, modules};
use crate::text::copy_text;
use crate::{Bool, FALSE, TRUE, check, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::{MemoryBasicInformation, Status, memory};
use core::mem::MaybeUninit;
use core::ptr;

const PAGE: u64 = 4096;

#[unsafe(no_mangle)]
pub extern "system" fn VirtualAllocEx(
    process: u64,
    address: u64,
    size: u64,
    kind: u32,
    protection: u32,
) -> u64 {
    let (mut base, mut size) = (address, size);
    // SAFETY: los punteros son válidos durante la llamada.
    let status =
        unsafe { NtAllocateVirtualMemory(process, &mut base, 0, &mut size, kind, protection) };
    if check(status) == FALSE { 0 } else { base }
}

/// Toda la memoria está igual de cerca de todos los procesadores.
#[unsafe(no_mangle)]
pub extern "system" fn VirtualAllocExNuma(
    process: u64,
    address: u64,
    size: u64,
    kind: u32,
    protection: u32,
    _node: u32,
) -> u64 {
    VirtualAllocEx(process, address, size, kind, protection)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualFreeEx(
    process: u64,
    address: u64,
    size: u64,
    kind: u32,
) -> Bool {
    if kind == memory::RELEASE && size != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let (mut base, mut size) = (address, size);
    check(unsafe { NtFreeVirtualMemory(process, &mut base, &mut size, kind) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VirtualProtectEx(
    process: u64,
    address: u64,
    size: u64,
    protection: u32,
    old: *mut u32,
) -> Bool {
    if old.is_null() {
        return check(Status::ACCESS_VIOLATION);
    }
    let (mut base, mut size) = (address, size);
    check(unsafe { NtProtectVirtualMemory(process, &mut base, &mut size, protection, old) })
}

fn query(process: u64, address: u64) -> Option<MemoryBasicInformation> {
    let mut found = MaybeUninit::zeroed();
    let size = size_of::<MemoryBasicInformation>();
    // SAFETY: es una estructura de enteros con ese tamaño.
    unsafe {
        (VirtualQueryEx(process, address, found.as_mut_ptr(), size) != 0)
            .then(|| found.assume_init())
    }
}

/// Como en Windows, el código se puede cambiar aunque no se pudiera escribir en él: se le
/// quita la protección mientras tanto.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteProcessMemory(
    process: u64,
    address: u64,
    buffer: *const u8,
    size: usize,
    written: *mut usize,
) -> Bool {
    const EXECUTE: u32 = 0x10;
    const EXECUTE_READ: u32 = 0x20;
    const EXECUTE_READ_WRITE: u32 = 0x40;
    let is_code = query(process, address)
        .is_some_and(|found| matches!(found.protection, EXECUTE | EXECUTE_READ));
    let mut old = 0;
    unsafe {
        let size = size as u64;
        let opened = is_code
            && VirtualProtectEx(process, address, size, EXECUTE_READ_WRITE, &mut old) != FALSE;
        let status = NtWriteVirtualMemory(process, address, buffer, size, written.cast());
        if opened {
            VirtualProtectEx(process, address, size, old, &mut old);
        }
        match status {
            Status::SUCCESS => TRUE,
            error => finish(Err(error)),
        }
    }
}

/// No hay depuradores.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckRemoteDebuggerPresent(process: u64, target: *mut Bool) -> Bool {
    if process == 0 || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { *target = FALSE };
    TRUE
}

/// `PSAPI_WORKING_SET_EX_INFORMATION`: una dirección, y lo que se dice de su página.
#[repr(C)]
pub struct PageInformation {
    address: u64,
    attributes: u64,
}

/// La memoria nunca sale al disco: está toda la que se haya pedido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32QueryWorkingSetEx(
    process: u64,
    pages: *mut PageInformation,
    size: u32,
) -> Bool {
    const COMMITTED: u32 = 0x1000;
    const IMAGE: u32 = 0x100_0000;
    const VALID: u64 = 1;
    const USED_ONCE: u64 = 1 << 1;
    const SHARED: u64 = 1 << 15;
    for index in 0..size as usize / size_of::<PageInformation>() {
        // SAFETY: caben tantas como dice el tamaño.
        let page = unsafe { &mut *pages.add(index) };
        page.attributes = match query(process, page.address) {
            Some(found) if found.state == COMMITTED => {
                let shared = if found.kind == IMAGE { SHARED } else { 0 };
                VALID | USED_ONCE | (found.protection as u64 & 0x7FF) << 4 | shared
            }
            _ => 0,
        };
    }
    TRUE
}

/// Todas las páginas que se han pedido, con su protección en los bits bajos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32QueryWorkingSet(
    process: u64,
    target: *mut u64,
    size: u32,
) -> Bool {
    const COMMITTED: u32 = 0x1000;
    let room = (size as usize / size_of::<u64>()).saturating_sub(1);
    let (mut address, mut count) = (0, 0);
    while let Some(found) = query(process, address) {
        if found.state == COMMITTED {
            for page in 0..found.size / PAGE {
                if count < room {
                    let entry = (found.base + page * PAGE) | found.protection as u64 & 0x1F;
                    // SAFETY: se ha comprobado que cabe.
                    unsafe { *target.add(count + 1) = entry };
                }
                count += 1;
            }
        }
        address = found.base + found.size;
    }
    if size as usize >= size_of::<u64>() {
        unsafe { *target = count as u64 };
    }
    if count > room {
        fail(error::BAD_LENGTH)
    } else {
        TRUE
    }
}

/// Lo que tuviera ya no importa. Se vacía, para que no siga ocupando sitio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiscardVirtualMemory(address: u64, size: usize) -> u32 {
    if !address.is_multiple_of(PAGE) || size == 0 || !(size as u64).is_multiple_of(PAGE) {
        return error::INVALID_PARAMETER;
    }
    let process = GetCurrentProcess();
    let Some(before) = query(process, address) else {
        return error::INVALID_PARAMETER;
    };
    let (mut base, mut length) = (address, size as u64);
    // SAFETY: el programa ha dicho que no necesita lo que hay ahí.
    let status = unsafe { NtFreeVirtualMemory(process, &mut base, &mut length, memory::DECOMMIT) };
    if !status.is_success() {
        return error::INVALID_PARAMETER;
    }
    match VirtualAllocEx(
        process,
        address,
        size as u64,
        memory::COMMIT,
        before.protection,
    ) {
        0 => error::NOT_ENOUGH_MEMORY,
        _ => 0,
    }
}

/// Las rutas como las ve el núcleo.
fn device_path(path: &[u16]) -> Vec<u16> {
    const DEVICE: &str = r"\Device\HarddiskVolume1";
    let rest = path.get(2..).unwrap_or_default();
    DEVICE.encode_utf16().chain(rest.iter().copied()).collect()
}

unsafe fn give(path: Result<Vec<u16>, Status>, target: *mut u16, size: u32) -> u32 {
    let path = match path {
        Ok(path) => device_path(&path),
        Err(status) => return finish(Err(status)) as u32,
    };
    if path.len() >= size as usize {
        return fail(error::INSUFFICIENT_BUFFER) as u32;
    }
    unsafe { copy_text(&path, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessImageFileNameW(
    process: u64,
    target: *mut u16,
    size: u32,
) -> u32 {
    unsafe { give(image_path(process), target, size) }
}

/// De los archivos que hay en la memoria solo se sabe cuáles son los programas y las DLL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetMappedFileNameW(
    process: u64,
    address: u64,
    target: *mut u16,
    size: u32,
) -> u32 {
    let found = modules(process).and_then(|modules| {
        let holds = |base: u64, size: u32| (base..base + size as u64).contains(&address);
        let mut modules = modules.into_iter();
        let module = modules.find(|module| holds(module.base, module.size));
        module.map(|module| module.path).ok_or(Status::UNSUCCESSFUL)
    });
    unsafe { give(found, target, size) }
}

/// Los controladores están dentro del núcleo, que no dice dónde.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumDeviceDrivers(
    _target: *mut u64,
    _size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { *needed = 0 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessImageFileNameA(
    process: u64,
    target: *mut u8,
    size: u32,
) -> u32 {
    let path = match image_path(process) {
        Ok(path) => alloc::string::String::from_utf16_lossy(&device_path(&path)),
        Err(status) => return finish(Err(status)) as u32,
    };
    if path.len() >= size as usize {
        return fail(error::INSUFFICIENT_BUFFER) as u32;
    }
    unsafe { copy_text(path.as_bytes(), target, size) }
}

macro_rules! no_drivers {
    ($($name:ident: $unit:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_address: u64, _target: *mut $unit, _size: u32) -> u32 {
            fail(error::INVALID_HANDLE) as u32
        }
    )* };
}

no_drivers! {
    K32GetDeviceDriverBaseNameW: u16;
    K32GetDeviceDriverBaseNameA: u8;
    K32GetDeviceDriverFileNameW: u16;
}

// --- Punteros que quizá no valgan ---

/// Si se puede usar toda esa memoria. Puede cambiar en cualquier momento: por eso Microsoft
/// recomienda no preguntarlo.
fn is_usable(address: u64, size: u64, writing: bool) -> bool {
    const COMMITTED: u32 = 0x1000;
    /// Las que dejan leer, y las que además dejan escribir.
    const READABLE: u32 = 0xEE;
    const WRITABLE: u32 = 0xCC;
    const GUARD: u32 = 0x100;
    let wanted = if writing { WRITABLE } else { READABLE };
    let Some(end) = address.checked_add(size) else {
        return false;
    };
    let mut at = address;
    while at < end {
        match query(GetCurrentProcess(), at) {
            Some(found)
                if found.state == COMMITTED
                    && found.protection & wanted != 0
                    && found.protection & GUARD == 0 =>
            {
                at = found.base + found.size;
            }
            _ => return false,
        }
    }
    true
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadReadPtr(address: u64, size: usize) -> Bool {
    !is_usable(address, size as u64, false) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadWritePtr(address: u64, size: usize) -> Bool {
    !is_usable(address, size as u64, true) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadCodePtr(address: u64) -> Bool {
    !is_usable(address, 1, false) as Bool
}

/// Hasta el nulo o hasta `size` caracteres.
fn is_bad_text<T: Copy + Default + PartialEq>(text: *const T, size: usize) -> Bool {
    for index in 0..size {
        let at = text.wrapping_add(index);
        let starts_page = index == 0 || (at as u64).is_multiple_of(PAGE);
        if starts_page && !is_usable(at as u64, size_of::<T>() as u64, false) {
            return TRUE;
        }
        // SAFETY: se ha comprobado su página.
        if unsafe { at.read() } == T::default() {
            break;
        }
    }
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadStringPtrA(text: *const u8, size: usize) -> Bool {
    is_bad_text(text, size)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadStringPtrW(text: *const u16, size: usize) -> Bool {
    is_bad_text(text, size)
}

// --- Funciones que se buscan al usarlas ---

/// `IMAGE_DELAYLOAD_DESCRIPTOR`.
#[repr(C)]
pub struct DelayedLibrary {
    attributes: u32,
    name: u32,
    module: u32,
    addresses: u32,
    names: u32,
    bound: u32,
    unload: u32,
    time: u32,
}

/// `DELAYLOAD_INFO`: lo que se cuenta cuando no se encuentra algo.
#[repr(C)]
pub struct DelayedFailure {
    size: u32,
    library: *const DelayedLibrary,
    slot: *mut u64,
    library_name: *const u8,
    by_name: u32,
    function: u64,
    module: u64,
    unused: u64,
    error: u32,
}

type FailureHook = extern "system" fn(u32, *const DelayedFailure) -> u64;
type SystemFailureHook = extern "system" fn(*const u8, *const u8) -> u64;

/// Busca la función, la apunta en la tabla para la próxima vez y devuelve su dirección.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResolveDelayLoadedAPI(
    base: u64,
    library: *const DelayedLibrary,
    hook: Option<FailureHook>,
    system_hook: Option<SystemFailureHook>,
    slot: *mut u64,
    _flags: u32,
) -> u64 {
    const BY_NUMBER: u64 = 1 << 63;
    const NO_LIBRARY: u32 = 3;
    const NO_FUNCTION: u32 = 4;
    const READ_WRITE: u32 = 4;
    unsafe {
        let description = &*library;
        let name = (base + description.name as u64) as *const u8;
        let index = (slot as u64 - base - description.addresses as u64) / 8;
        let wanted = *((base + description.names as u64) as *const u64).add(index as usize);
        // Delante del nombre va una pista de dónde está.
        let function = match wanted & BY_NUMBER {
            0 => base + wanted + 2,
            _ => wanted & 0xFFFF,
        };
        let known = (base + description.module as u64) as *mut u64;
        let mut module = if description.module == 0 { 0 } else { *known };
        if module == 0 {
            module = crate::module::LoadLibraryA(name);
            if description.module != 0 && module != 0 {
                *known = module;
            }
        }
        let address = match module {
            0 => 0,
            _ => crate::module::GetProcAddress(module, function as *const u8),
        };
        if address != 0 {
            let mut old = 0;
            VirtualProtect(slot as u64, 8, READ_WRITE, &mut old);
            slot.write_volatile(address);
            VirtualProtect(slot as u64, 8, old, &mut old);
            return address;
        }
        let failure = DelayedFailure {
            size: size_of::<DelayedFailure>() as u32,
            library,
            slot,
            library_name: name,
            by_name: (wanted & BY_NUMBER == 0) as u32,
            function,
            module,
            unused: 0,
            error: crate::GetLastError(),
        };
        let kind = if module == 0 { NO_LIBRARY } else { NO_FUNCTION };
        let replacement = hook.map_or(0, |hook| hook(kind, &failure));
        match (replacement, system_hook) {
            (0, Some(hook)) => hook(name, function as *const u8),
            _ => replacement,
        }
    }
}

/// Sin nadie que lo remedie, usar una función que no está termina en una excepción.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DelayLoadFailureHook(library: *const u8, _name: *const u8) -> u64 {
    const NO_LIBRARY: u32 = 0xC06D_007E;
    const NO_FUNCTION: u32 = 0xC06D_007F;
    let code = match unsafe { crate::module::GetModuleHandleA(library) } {
        0 => NO_LIBRARY,
        _ => NO_FUNCTION,
    };
    // SAFETY: no lleva argumentos.
    unsafe { crate::exception::RaiseException(code, 0, 0, ptr::null()) };
    0
}
