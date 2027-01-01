//! Memory of other processes, and what can be known about their pages.

use crate::memory::VirtualProtect;
use crate::native::*;
use crate::process::GetCurrentProcess;
use crate::processes::{VirtualQueryEx, image_path, modules};
use crate::text::copy_text;
use crate::{Bool, FALSE, TRUE, check, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::{MemoryBasicInformation, NETWORK_DEVICE, Status, VOLUME_DEVICE, memory};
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
    // SAFETY: the pointers are valid during the call.
    let status =
        unsafe { NtAllocateVirtualMemory(process, &mut base, 0, &mut size, kind, protection) };
    if check(status) == FALSE { 0 } else { base }
}

/// With conditions about where it has to be.
#[unsafe(no_mangle)]
pub extern "system" fn VirtualAlloc2(
    process: u64,
    address: u64,
    size: u64,
    kind: u32,
    protection: u32,
    parameters: u64,
    count: u32,
) -> u64 {
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtAllocateVirtualMemoryEx(
            process: u64,
            base: *mut u64,
            size: *mut u64,
            kind: u32,
            protection: u32,
            parameters: u64,
            count: u32,
        ) -> Status;
    }
    // Zero is the process itself.
    let process = if process == 0 {
        comun::nt::CURRENT_PROCESS
    } else {
        process
    };
    let (mut base, mut size) = (address, size);
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        let (base, size) = (&mut base, &mut size);
        NtAllocateVirtualMemoryEx(process, base, size, kind, protection, parameters, count)
    };
    if check(status) == FALSE { 0 } else { base }
}

/// All memory is equally close to all processors.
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
    // SAFETY: it is a structure of integers with that size.
    unsafe {
        (VirtualQueryEx(process, address, found.as_mut_ptr(), size) != 0)
            .then(|| found.assume_init())
    }
}

/// As in Windows, code can be changed even if it was not writable: its protection is removed in the
/// meantime.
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

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckRemoteDebuggerPresent(process: u64, target: *mut Bool) -> Bool {
    if process == 0 || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let (mut port, size) = (0_u64, 8);
    let place = (&raw mut port).cast();
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            comun::nt::process::DEBUG_PORT,
            place,
            size,
            ptr::null_mut(),
        )
    };
    if status == Status::SUCCESS {
        unsafe { *target = (port != 0) as Bool };
    }
    check(status)
}

/// `PSAPI_WORKING_SET_EX_INFORMATION`: an address, and what is said about its page.
#[repr(C)]
pub struct PageInformation {
    address: u64,
    attributes: u64,
}

/// Memory never goes out to disk: everything that has been requested is there.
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
        // SAFETY: as many fit as the size says.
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

/// All the pages that have been requested, with their protection in the low bits.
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
                    // SAFETY: it has been checked that it fits.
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

/// What it held no longer matters. It is emptied so that it stops taking up space.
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
    // SAFETY: the program has said that it does not need what is there.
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

/// Paths as the kernel sees them.
fn device_path(path: &[u16]) -> Vec<u16> {
    if path.starts_with(&[b'\\' as u16; 2]) {
        return NETWORK_DEVICE
            .encode_utf16()
            .chain(path[1..].iter().copied())
            .collect();
    }
    let (drive, rest) = path.split_at_checked(2).unwrap_or_default();
    let device = drive
        .first()
        .and_then(|&letter| crate::volume::drive_device(letter).ok());
    let device = device.unwrap_or_else(|| VOLUME_DEVICE.encode_utf16().collect());
    [&device, rest].concat()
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

/// Of the files in memory, only the programs and DLLs are known.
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

/// Drivers are inside the kernel, which does not say where.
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

// --- Pointers that may not be valid ---

/// Whether all that memory can be used. It can change at any time: that is why Microsoft recommends
/// not asking.
fn is_usable(address: u64, size: u64, writing: bool) -> bool {
    const COMMITTED: u32 = 0x1000;
    /// The ones that allow reading, and the ones that also allow writing.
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

/// Up to the null or up to `size` characters.
fn is_bad_text<T: Copy + Default + PartialEq>(text: *const T, size: usize) -> Bool {
    for index in 0..size {
        let at = text.wrapping_add(index);
        let starts_page = index == 0 || (at as u64).is_multiple_of(PAGE);
        if starts_page && !is_usable(at as u64, size_of::<T>() as u64, false) {
            return TRUE;
        }
        // SAFETY: its page has been checked.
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

// --- Functions looked up when they are used ---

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

/// `DELAYLOAD_INFO`: what is reported when something is not found.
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

/// Looks up the function, records it in the table for next time and returns its address.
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
        // Before the name there is a hint of where it is.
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

/// If nobody handles it, using a function that is missing ends in an exception.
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
