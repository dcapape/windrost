//! Funciones sueltas: la versión, los mensajes para un depurador, los mapas de bits y lo que
//! solo hay en otras ediciones de Windows.

use crate::path::from_pointer;
use crate::rtl::RtlGetCurrentPeb;
use crate::sync::CriticalSection;
use crate::syscalls::{NtClose, NtOpenFile, NtQueryInformationFile};
use comun::nt::{Context, FileBasicInformation, IoStatus, ObjectAttributes, Status, file};
use core::ptr;

// --- La versión ---

/// El número de compilación lleva arriba la marca de que Windows es una versión acabada.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNtVersionNumbers(
    major: *mut u32,
    minor: *mut u32,
    build: *mut u32,
) {
    const FINAL: u32 = 0xF000_0000;
    let numbers = comun::nt::WINDOWS_VERSION;
    let marked = [numbers[0], numbers[1], numbers[2] | FINAL];
    for (target, number) in [major, minor, build].into_iter().zip(marked) {
        if !target.is_null() {
            unsafe { *target = number };
        }
    }
}

/// Un Windows con varias personas trabajando a la vez, que es otro producto.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsMultiSessionSku() -> u8 {
    0
}

/// `Windows.Desktop`: la versión, en un número, la familia y la forma del equipo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetDeviceFamilyInfoEnum(
    version: *mut u64,
    family: *mut u32,
    form: *mut u32,
) {
    const DESKTOP: u32 = 3;
    let [major, minor, build] = comun::nt::WINDOWS_VERSION.map(u64::from);
    unsafe {
        if !version.is_null() {
            *version = major << 48 | minor << 32 | build << 16;
        }
        if !family.is_null() {
            *family = DESKTOP;
        }
        if !form.is_null() {
            *form = DESKTOP;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetNtSystemRoot() -> *const u16 {
    static ROOT: [u16; 11] = {
        let (text, mut units, mut at) = (br"C:\Windows", [0; 11], 0);
        while at < text.len() {
            units[at] = text[at] as u16;
            at += 1;
        }
        units
    };
    ROOT.as_ptr()
}

// --- Depuración ---

/// Los mensajes son para un depurador, y no hay ninguno.
#[unsafe(no_mangle)]
pub extern "system" fn DbgPrintEx() -> Status {
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgPrompt(_question: *const u8, answer: *mut u8, size: u32) -> u32 {
    if size > 0 && !answer.is_null() {
        // SAFETY: es un sitio de quien llama, de ese tamaño.
        unsafe { *answer = 0 };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgBreakPoint() {
    // SAFETY: es la excepción que espera un depurador.
    unsafe { core::arch::asm!("int3", options(nomem, nostack)) };
}

/// Las direcciones a las que vuelve cada función de la pila, empezando por la que llama a
/// esta. Devuelve cuántas.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCaptureStackBackTrace(
    skip: u32,
    count: u32,
    frames: *mut u64,
    hash: *mut u32,
) -> u16 {
    // SAFETY: es una estructura de números.
    let mut context: Context = unsafe { core::mem::zeroed() };
    let (mut found, mut total) = (0, 0_u32);
    unsafe {
        crate::exception::RtlCaptureContext(&mut context);
        // La primera es la propia función.
        for index in 0..skip.saturating_add(count).saturating_add(1) {
            if !crate::exception::unwind_one(&mut context) {
                break;
            }
            if index >= skip && found < count {
                *frames.add(found as usize) = context.rip;
                total = total.wrapping_add(context.rip as u32);
                found += 1;
            }
        }
        if !hash.is_null() {
            *hash = total;
        }
    }
    found as u16
}

// --- Archivos ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryAttributesFile(
    attributes: *const ObjectAttributes,
    target: *mut FileBasicInformation,
) -> Status {
    let (mut handle, mut io) = (0, IoStatus::default());
    let share = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
    unsafe {
        let status = NtOpenFile(
            &mut handle,
            file::READ_ATTRIBUTES | file::SYNCHRONIZE,
            attributes,
            &mut io,
            share,
            file::OPEN_REPARSE_POINT,
        );
        if !status.is_success() {
            return status;
        }
        let size = size_of::<FileBasicInformation>() as u32;
        let class = file::BASIC_INFORMATION;
        let status = NtQueryInformationFile(handle, &mut io, target.cast(), size, class);
        NtClose(handle);
        status
    }
}

/// Las respuestas fijas: los objetos y las clases de sistema de archivos que no hay.
macro_rules! answers {
    ($($status:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Status {
            $status
        }
    )*)* };
}

/// `STATUS_EAS_NOT_SUPPORTED`: el disco es FAT.
const NO_ATTRIBUTES: Status = Status(0xC000_004F);

answers! {
    NO_ATTRIBUTES => { NtQueryEaFile NtSetEaFile }
    Status::INVALID_DEVICE_REQUEST => {
        NtQueryQuotaInformationFile NtSetQuotaInformationFile NtSetVolumeInformationFile
    }
    // La memoria nunca sale al disco, y los archivos no se bloquean por partes.
    Status::SUCCESS => {
        NtLockVirtualMemory NtUnlockVirtualMemory NtLockFile NtUnlockFile
    }
    Status::OBJECT_NAME_NOT_FOUND => {
        NtOpenDirectoryObject NtOpenSymbolicLinkObject NtOpenSection
        NtAlpcConnectPort NtConnectPort NtSecureConnectPort
    }
    Status::NOT_SUPPORTED => {
        NtQueryDirectoryObject NtQuerySymbolicLinkObject NtCreateDirectoryObject
        NtCreateSymbolicLinkObject NtGetNextThread NtGetNextProcess NtCreateToken
        NtSetInformationToken NtDuplicateToken NtPrivilegeCheck NtQuerySecurityAttributesToken
        NtCreateTransaction NtCommitTransaction NtRollbackTransaction NtPowerInformation
        NtAlpcAcceptConnectPort NtAlpcCreatePort NtAlpcDisconnectPort NtAlpcQueryInformation
        NtAlpcImpersonateClientOfPort NtAlpcSendWaitReceivePort NtNotifyChangeMultipleKeys
        NtQueryWnfStateData NtUpdateWnfStateData NtQuerySection NtQueryEvent NtQuerySemaphore
        NtQueryTimer NtQueryMutant NtAllocateReserveObject NtSetIoCompletionEx
        NtCreateWaitCompletionPacket NtAssociateWaitCompletionPacket
        NtCancelWaitCompletionPacket RtlSubscribeWnfStateChangeNotification
        RtlUnsubscribeWnfStateChangeNotification RtlQueryProcessDebugInformation
        RtlQueryRegistryValues RtlQueryRegistryValuesEx
    }
    // STATUS_NO_PACKAGE.
    Status(0xC000_0225) => { RtlQueryPackageIdentity RtlQueryPackageIdentityEx }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetCurrentTransaction() -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetCurrentTransaction(_transaction: u64) -> u8 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateQueryDebugBuffer(_size: u32, _shared: u8) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyQueryDebugBuffer(_buffer: u64) -> Status {
    Status::SUCCESS
}

/// Datos de uso para Microsoft, que aquí no se recogen.
#[unsafe(no_mangle)]
pub extern "system" fn WinSqmSetDWORD(_session: u64, _id: u32, _value: u32) {}

#[unsafe(no_mangle)]
pub extern "system" fn WinSqmIsOptedIn() -> u32 {
    0
}

// --- El reloj ---

/// Cada cuánto puede sonar un temporizador, en unidades de 100 ns. Aquí es fijo.
const RESOLUTION: u32 = 10_000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryTimerResolution(
    longest: *mut u32,
    shortest: *mut u32,
    current: *mut u32,
) -> Status {
    unsafe { (*longest, *shortest, *current) = (RESOLUTION, RESOLUTION, RESOLUTION) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetTimerResolution(
    _wanted: u32,
    _set: u8,
    current: *mut u32,
) -> Status {
    unsafe { *current = RESOLUTION };
    Status::SUCCESS
}

// --- Cerrojos del proceso ---

static PROCESS_LOCK: CriticalSection = CriticalSection::new();

#[unsafe(no_mangle)]
pub extern "system" fn RtlAcquirePebLock() {
    PROCESS_LOCK.enter();
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlReleasePebLock() {
    PROCESS_LOCK.leave();
}

// --- Memoria ---

/// Todos los montones son el del proceso.
#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateHeap(
    _flags: u32,
    _base: u64,
    _reserve: usize,
    _commit: usize,
    _lock: u64,
    _parameters: u64,
) -> u64 {
    // SAFETY: el bloque existe desde antes de arrancar el programa.
    unsafe { (*RtlGetCurrentPeb()).process_heap }
}

/// Los bloques que quedaran dentro siguen ahí: no se sabe cuáles son.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyHeap(_heap: u64) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareMemory(a: *const u8, b: *const u8, size: usize) -> usize {
    let same = |&at: &usize| unsafe { *a.add(at) == *b.add(at) };
    (0..size).take_while(same).count()
}

// --- Mapas de bits ---

/// `RTL_BITMAP`.
#[repr(C)]
pub struct Bitmap {
    count: u32,
    words: *mut u32,
}

impl Bitmap {
    unsafe fn get(&self, bit: u32) -> bool {
        unsafe { *self.words.add(bit as usize / 32) >> (bit % 32) & 1 != 0 }
    }

    unsafe fn set(&self, start: u32, count: u32, value: bool) {
        for bit in start..start.saturating_add(count).min(self.count) {
            unsafe {
                let word = self.words.add(bit as usize / 32);
                let mask = 1 << (bit % 32);
                *word = if value { *word | mask } else { *word & !mask };
            }
        }
    }

    /// Dónde empiezan los primeros `count` bits seguidos con ese valor. Se busca desde
    /// `hint`, y si no, desde el principio.
    unsafe fn find(&self, count: u32, hint: u32, value: bool) -> Option<u32> {
        let hint = if hint < self.count { hint } else { 0 };
        let last = self.count.checked_sub(count)?;
        let fits =
            |&start: &u32| (start..start + count).all(|bit| unsafe { self.get(bit) } == value);
        (hint..=last).chain(0..hint.min(last + 1)).find(fits)
    }
}

const NOT_FOUND: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeBitMap(map: *mut Bitmap, words: *mut u32, count: u32) {
    unsafe { *map = Bitmap { count, words } };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetBits(map: *const Bitmap, start: u32, count: u32) {
    unsafe { (*map).set(start, count, true) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlClearBits(map: *const Bitmap, start: u32, count: u32) {
    unsafe { (*map).set(start, count, false) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetAllBits(map: *const Bitmap) {
    unsafe { (*map).set(0, u32::MAX, true) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlClearAllBits(map: *const Bitmap) {
    unsafe { (*map).set(0, u32::MAX, false) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTestBit(map: *const Bitmap, bit: u32) -> u8 {
    unsafe { (bit < (*map).count && (*map).get(bit)) as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindClearBits(map: *const Bitmap, count: u32, hint: u32) -> u32 {
    unsafe { (*map).find(count, hint, false).unwrap_or(NOT_FOUND) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindClearBitsAndSet(
    map: *const Bitmap,
    count: u32,
    hint: u32,
) -> u32 {
    unsafe {
        let found = RtlFindClearBits(map, count, hint);
        if found != NOT_FOUND {
            RtlSetBits(map, found, count);
        }
        found
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNumberOfSetBits(map: *const Bitmap) -> u32 {
    unsafe { (0..(*map).count).filter(|&bit| (*map).get(bit)).count() as u32 }
}

/// Si existe la clave del registro que se dice por partes. Solo se entiende la ruta entera.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCheckRegistryKey(relative: u32, path: *const u16) -> Status {
    const ABSOLUTE: u32 = 0;
    if relative & 0xFF != ABSOLUTE {
        return Status::NOT_SUPPORTED;
    }
    let name = crate::path::unicode(unsafe { from_pointer(path) });
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &name,
        attributes: 0,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut key = 0;
    let read = 0x2_0019;
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe {
        let status = crate::bridge::NtOpenKey(&mut key, read, ptr::from_ref(&attributes));
        if status.is_success() {
            NtClose(key);
        }
        status
    }
}

/// Lo mismo, con palabras. Los tamaños son en bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertDeviceFamilyInfoToString(
    family_size: *mut u32,
    form_size: *mut u32,
    family: *mut u16,
    form: *mut u16,
) -> Status {
    let mut status = Status::SUCCESS;
    for (text, size, target) in [
        ("Windows.Desktop", family_size, family),
        ("Desktop", form_size, form),
    ] {
        let needed = (text.len() as u32 + 1) * 2;
        // SAFETY: lo garantiza quien llama.
        unsafe {
            let room = size.replace(needed);
            if target.is_null() || room < needed {
                status = Status(0xC000_0023); // no cabe
                continue;
            }
            for (at, unit) in text.encode_utf16().chain([0]).enumerate() {
                target.add(at).write(unit);
            }
        }
    }
    status
}

/// Buscar en los recursos por varios idiomas a la vez, que no está: `kernel32` los busca por
/// su cuenta.
#[unsafe(no_mangle)]
pub extern "system" fn LdrResSearchResource() -> Status {
    const NOT_IMPLEMENTED: Status = Status(0xC000_0002);
    NOT_IMPLEMENTED
}

/// Toca cada página de las que va a usar una función con muchas variables, en orden, para que
/// la pila crezca. El tamaño llega en `rax`, y solo se pueden cambiar `r10` y `r11`.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn __chkstk() {
    core::arch::naked_asm!(
        "mov r10, rax",
        "mov r11, rsp",
        "2:",
        "cmp r10, 0x1000",
        "jb 3f",
        "sub r11, 0x1000",
        "test byte ptr [r11], 0",
        "sub r10, 0x1000",
        "jmp 2b",
        "3:",
        "sub r11, r10",
        "test byte ptr [r11], 0",
        "ret",
    )
}
