//! Lo que quedaba por contestar de `kernel32` y `psapi`: versiones en letras de un byte, avisos
//! de cosas que no cambian y partes de Windows que mi-os no tiene.

use crate::exception::{DecodePointer, EncodePointer};
use crate::misc::{
    _lread, _lwrite, CreateBoundaryDescriptorW, CreatePrivateNamespaceW, OpenPrivateNamespaceW,
};
use crate::national::{deliver, narrow};

use crate::pool::{DeleteTimerQueueTimer, Group, Work};
use crate::sync::{CreateMutexExW, CreateSemaphoreExW, Security};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::volume::*;
use crate::{Bool, FALSE, INVALID_HANDLE, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

/// Lo que siempre contesta lo mismo, con el error anotado.
macro_rules! absent {
    ($($error:expr => $result:ty = $value:expr; { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            SetLastError($error);
            $value
        }
    )*)* };
}

/// `ERROR_INVALID_FUNCTION`, que es lo que contesta un equipo sin UEFI.
const INVALID_FUNCTION: u32 = 1;
/// `ERROR_PRIVILEGE_NOT_HELD`
const NO_PRIVILEGE: u32 = 1314;

absent! {
    // No hay gestor de transacciones (`CreateTransaction`), así que ninguna vale.
    error::INVALID_HANDLE => u64 = INVALID_HANDLE; {
        CreateFileTransactedA CreateFileTransactedW FindFirstFileTransactedA
        FindFirstFileTransactedW FindFirstFileNameTransactedW FindFirstStreamTransactedW
    }
    error::INVALID_HANDLE => u32 = u32::MAX; {
         GetCompressedFileSizeTransactedA
        GetCompressedFileSizeTransactedW
    }
    error::INVALID_HANDLE => Bool = FALSE; {
        CopyFileTransactedA CopyFileTransactedW CreateDirectoryTransactedA
        CreateDirectoryTransactedW CreateHardLinkTransactedA CreateHardLinkTransactedW
        CreateSymbolicLinkTransactedA CreateSymbolicLinkTransactedW DeleteFileTransactedA
        DeleteFileTransactedW GetFileAttributesTransactedA GetFileAttributesTransactedW
        GetFullPathNameTransactedA GetFullPathNameTransactedW GetLongPathNameTransactedA
        GetLongPathNameTransactedW MoveFileTransactedA MoveFileTransactedW
        RemoveDirectoryTransactedA RemoveDirectoryTransactedW SetFileAttributesTransactedA
        SetFileAttributesTransactedW
    }
    // Sin puntos de montaje.
    error::NO_MORE_FILES => u64 = INVALID_HANDLE; {
        FindFirstVolumeMountPointA FindFirstVolumeMountPointW
    }
    error::NOT_SUPPORTED => Bool = FALSE; {
        SetVolumeMountPointA DeleteVolumeMountPointA SetVolumeLabelA SetFileShortNameA
        CreateHardLinkA AddConsoleAliasA
        // Los hilos repartidos por el programa (UMS), que tampoco están ya en Windows 11.
        CreateUmsCompletionList CreateUmsThreadContext DeleteUmsCompletionList
        DeleteUmsThreadContext DequeueUmsCompletionListItems EnterUmsSchedulingMode
        ExecuteUmsThread GetUmsCompletionListEvent GetUmsSystemThreadInformation
        QueryUmsThreadInformation SetUmsThreadInformation UmsThreadYield
        // Las cuentas del procesador.
        DisableThreadProfiling EnableThreadProfiling QueryThreadProfiling
        ReadThreadProfilingData
        // Enclaves, memoria que falla y reservas del disco.
        InitializeEnclave LoadEnclaveData
        GetMemoryErrorHandlingCapabilities UnregisterBadMemoryNotification
        AddSecureMemoryCacheCallback RemoveSecureMemoryCacheCallback
        SetFileBandwidthReservation GetFileBandwidthReservation SetFileIoOverlappedRange
        SetIoRateControlInformationJobObject ReplacePartitionUnit CreateJobSet
        AllocateUserPhysicalPagesNuma MapUserPhysicalPagesScatter
        // La configuración de un puerto serie se cambia con `SetCommState`.
        CommConfigDialogA CommConfigDialogW GetDefaultCommConfigA GetDefaultCommConfigW
        SetDefaultCommConfigA SetDefaultCommConfigW
        AddResourceAttributeAce AddScopedPolicyIDAce GetAppContainerAce
        SetProtectedPolicy QueryProtectedPolicy InstallELAMCertificateInfo
        SetProcessDynamicEHContinuationTargets SetProcessDynamicEnforcedCetCompatibleRanges
    }
    error::NOT_SUPPORTED => u64 = 0; {
        CreateEnclave GetCurrentUmsThread GetNextUmsListItem RegisterBadMemoryNotification
        QueryIoRateControlInformationJobObject CreateMailslotA

    }
    // El programa no puede cambiar el equipo.
    NO_PRIVILEGE => Bool = FALSE; {
        SetFileValidData SetSystemTimeAdjustment SetSystemPowerState SetComputerNameA
        SetComputerNameW SetComputerNameExA SetComputerNameEx2W
    }
    INVALID_FUNCTION => u32 = 0; {
        GetFirmwareEnvironmentVariableA GetFirmwareEnvironmentVariableW
        GetFirmwareEnvironmentVariableExA GetFirmwareEnvironmentVariableExW
        SetFirmwareEnvironmentVariableA SetFirmwareEnvironmentVariableW
        SetFirmwareEnvironmentVariableExA SetFirmwareEnvironmentVariableExW

    }
    error::INVALID_PARAMETER => Bool = FALSE; {
        // Las tablas de segmentos, que solo tienen los programas de 32 bits.
        GetThreadSelectorEntry Wow64GetThreadSelectorEntry
        SetLocaleInfoA SetLocaleInfoW SetCalendarInfoA SetCalendarInfoW
    }
    error::NO_MORE_FILES => Bool = FALSE; {
        FindNextVolumeMountPointA FindNextVolumeMountPointW FindNextVolumeA
        // Los montones de otro proceso no se pueden recorrer.
        Heap32First Heap32Next Heap32ListFirst Heap32ListNext
    }
    error::FILE_NOT_FOUND => u32 = 0; {
        GetConsoleAliasA GetConsoleAliasesA GetConsoleAliasExesA GetConsoleAliasExesW
    }
    0 => u32 = 0; {
        GetConsoleAliasExesLengthA GetConsoleAliasesLengthA
        // No se guarda lo que se ha escrito en otra parte que en el propio programa.
        GetConsoleCommandHistoryA GetConsoleCommandHistoryW GetConsoleCommandHistoryLengthA
        GetConsoleCommandHistoryLengthW
        CeipIsOptedIn IsNativeVhdBoot  IsEnclaveTypeSupported
        ExpungeConsoleCommandHistoryA ExpungeConsoleCommandHistoryW
        GlobalFix GlobalUnfix
        SetFileApisToANSI SetFileApisToOEM

    }
    0 => Bool = TRUE; {
        FindVolumeMountPointClose SetConsoleNumberOfCommandsA SetConsoleNumberOfCommandsW
        SetConsoleHistoryInfo SetMessageWaitingIndicator SetProcessAffinityUpdateMode
        NotifyUILanguageChange RequestWakeupLatency SetThreadpoolStackInformation
        EnableProcessOptionalXStateFeatures SetUserGeoName UnregisterWaitUntilOOBECompleted
        // Elegir procesadores es una sugerencia.
        SetProcessDefaultCpuSets SetProcessDefaultCpuSetMasks SetThreadSelectedCpuSets
        SetThreadSelectedCpuSetMasks
    }
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

const E_NOT_SUPPORTED: u32 = 0x8007_0032;

answers! {
    // `APPMODEL_ERROR_NO_PACKAGE`: los programas de mi-os no vienen en paquetes.
    15700 => u32 {
        GetCurrentPackageInfo3 GetPackageApplicationIds GetStagedPackagePathByFullName
        PackageFullNameFromId
    }
    error::NOT_SUPPORTED => u32 {
        PssCaptureSnapshot PssDuplicateSnapshot PssFreeSnapshot PssQuerySnapshot
        PssWalkSnapshot PssWalkMarkerCreate PssWalkMarkerFree PssWalkMarkerGetPosition
        PssWalkMarkerSetPosition PssWalkMarkerSeekToBeginning
    }
    E_NOT_SUPPORTED => u32 {
        ActivatePackageVirtualizationContext CreatePackageVirtualizationContext
        DuplicatePackageVirtualizationContext GetProcessesInVirtualizationContext
        BuildIoRingFlushFile BuildIoRingWriteFile
    }
    0 => u32 {
        DeactivatePackageVirtualizationContext ReleasePackageVirtualizationContext
        // Los avisos de errores se aceptan, y nadie los recoge.
        WerRegisterAdditionalProcess WerUnregisterAdditionalProcess WerRegisterAppLocalDump
        WerUnregisterAppLocalDump

    }
    0 => u64 { GetCurrentPackageVirtualizationContext }
}

// --- Versiones en letras de un byte ---

/// El texto en UTF-16, que dura hasta que acaba la llamada en la que se usa.
macro_rules! w {
    ($text:expr) => {
        pointer(&to_wide($text))
    };
}

macro_rules! wrappers {
    ($($name:ident = $wide:path, ($($arg:ident: $kind:ty),*), ($($given:expr),*) -> $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        #[allow(unused_unsafe)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> $result {
            // SAFETY: lo garantiza quien llama.
            unsafe { $wide($($given),*) }
        }
    )* };
}

type Progress = u64;

wrappers! {
    CreateBoundaryDescriptorA = CreateBoundaryDescriptorW,
        (name: *const u8, flags: u32), (w!(name), flags) -> u64;
    CreatePrivateNamespaceA = CreatePrivateNamespaceW,
        (security: *const Security, boundary: u64, name: *const u8),
        (security, boundary, w!(name)) -> u64;
    OpenPrivateNamespaceA = OpenPrivateNamespaceW,
        (boundary: u64, name: *const u8), (boundary, w!(name)) -> u64;
    CreateMutexExA = CreateMutexExW,
        (security: *const Security, name: *const u8, flags: u32, access: u32),
        (security, w!(name), flags, access) -> u64;
    CreateSemaphoreExA = CreateSemaphoreExW,
        (security: *const Security, count: i32, maximum: i32, name: *const u8, flags: u32,
         access: u32),
        (security, count, maximum, w!(name), flags, access) -> u64;
    CreateWaitableTimerExA = crate::sync::CreateWaitableTimerExW,
        (security: *const Security, name: *const u8, flags: u32, access: u32),
        (security, w!(name), flags, access) -> u64;
    OpenWaitableTimerA = crate::sync::OpenWaitableTimerW,
        (access: u32, inherit: Bool, name: *const u8), (access, inherit, w!(name)) -> u64;
    CreateFileMappingNumaA = crate::mapping::CreateFileMappingA,
        (file: u64, security: *const Security, protection: u32, high: u32, low: u32,
         name: *const u8, _node: u32),
        (file, security, protection, high, low, name) -> u64;
    CreateFileMappingNumaW = crate::mapping::CreateFileMappingW,
        (file: u64, security: *const Security, protection: u32, high: u32, low: u32,
         name: *const u16, _node: u32),
        (file, security, protection, high, low, name) -> u64;
    MapViewOfFileExNuma = crate::mapping::MapViewOfFileEx,
        (mapping: u64, access: u32, high: u32, low: u32, size: usize, address: u64, _node: u32),
        (mapping, access, high, low, size, address) -> u64;
    UnmapViewOfFileEx = crate::mapping::UnmapViewOfFile,
        (address: u64, _flags: u32), (address) -> Bool;
    GetBinaryTypeA = crate::volume::GetBinaryTypeW,
        (path: *const u8, kind: *mut u32), (w!(path), kind) -> Bool;
    GetCompressedFileSizeA = GetCompressedFileSizeW,
        (path: *const u8, high: *mut u32), (w!(path), high) -> u32;
    MoveFileWithProgressA = crate::misc::MoveFileWithProgressW,
        (from: *const u8, to: *const u8, progress: Progress, data: u64, flags: u32),
        (w!(from), w!(to), progress, data, flags) -> Bool;
    GetTempPath2W = GetTempPathW, (size: u32, target: *mut u16), (size, target) -> u32;
    GetTempPath2A = GetTempPathA, (size: u32, target: *mut u8), (size, target) -> u32;
    GetPrivateProfileStructA = crate::profile::GetPrivateProfileStructW,
        (section: *const u8, key: *const u8, target: *mut u8, size: u32, file: *const u8),
        (w!(section), w!(key), target, size, w!(file)) -> Bool;
    WritePrivateProfileStructA = crate::profile::WritePrivateProfileStructW,
        (section: *const u8, key: *const u8, data: *const u8, size: u32, file: *const u8),
        (w!(section), w!(key), data, size, w!(file)) -> Bool;
    // Los de `win.ini`.
    WriteProfileStringW = crate::profile::WritePrivateProfileStringW,
        (section: *const u16, key: *const u16, value: *const u16),
        (section, key, value, w!(WIN_INI.as_ptr())) -> Bool;
    WriteProfileStringA = crate::profile::WritePrivateProfileStringA,
        (section: *const u8, key: *const u8, value: *const u8),
        (section, key, value, WIN_INI.as_ptr()) -> Bool;
    WriteProfileSectionW = crate::profile::WritePrivateProfileSectionW,
        (section: *const u16, lines: *const u16),
        (section, lines, w!(WIN_INI.as_ptr())) -> Bool;
    WriteProfileSectionA = crate::profile::WritePrivateProfileSectionA,
        (section: *const u8, lines: *const u8), (section, lines, WIN_INI.as_ptr()) -> Bool;
    GetProfileSectionA = crate::ansi::GetPrivateProfileSectionA,
        (section: *const u8, target: *mut u8, size: u32),
        (section, target, size, WIN_INI.as_ptr()) -> u32;
    EnumResourceNamesExA = crate::resource::EnumResourceNamesA,
        (module: u64, kind: u64, callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
         context: u64, _flags: u32, _language: u16),
        (module, kind, callback, context) -> Bool;
    EnumResourceTypesExA = crate::resource::EnumResourceTypesA,
        (module: u64, callback: extern "system" fn(u64, u64, u64) -> Bool, context: u64,
         _flags: u32, _language: u16),
        (module, callback, context) -> Bool;
    EnumResourceTypesExW = crate::resource::EnumResourceTypesW,
        (module: u64, callback: extern "system" fn(u64, u64, u64) -> Bool, context: u64,
         _flags: u32, _language: u16),
        (module, callback, context) -> Bool;
    EnumResourceLanguagesExA = crate::resource::EnumResourceLanguagesA,
        (module: u64, kind: u64, name: u64,
         callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool, context: u64,
         _flags: u32, _language: u16),
        (module, kind, name, callback, context) -> Bool;
    EnumResourceLanguagesExW = crate::resource::EnumResourceLanguagesW,
        (module: u64, kind: u64, name: u64,
         callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool, context: u64,
         _flags: u32, _language: u16),
        (module, kind, name, callback, context) -> Bool;
    // Un temporizador de una cola, con los nombres antiguos.
    CancelTimerQueueTimer = DeleteTimerQueueTimer,
        (queue: *const Group, timer: *const Work), (queue, timer, 0) -> Bool;
    InitializeContext2 = crate::seldom::InitializeContext,
        (buffer: *mut u8, flags: u32, target: *mut *mut comun::nt::Context, size: *mut u32,
         _compact: u64),
        (buffer, flags, target, size) -> Bool;
    QueueUserAPC2 = apc, (routine: u64, thread: u64, data: u64, _flags: u32),
        (routine, thread, data) -> Bool;
    // Aquí no hay una clave de todo el sistema.
    EncodeSystemPointer = EncodePointer, (pointer: u64), (pointer) -> u64;
    DecodeSystemPointer = DecodePointer, (pointer: u64), (pointer) -> u64;
    ReadDirectoryChangesExW = directory_changes,
        (folder: u64, target: u64, size: u32, inside: Bool, filter: u32, returned: *mut u32,
         overlapped: u64, routine: u64, class: u32),
        (folder, target, size, inside, filter, returned, overlapped, routine, class) -> Bool;
}

const WIN_INI: &[u8] = b"win.ini\0";

fn apc(routine: u64, thread: u64, data: u64) -> Bool {
    (crate::overlapped::QueueUserAPC(routine, thread, data) != 0) as Bool
}

/// La lista larga, con fechas y tamaños, no está.
#[allow(clippy::too_many_arguments)]
unsafe fn directory_changes(
    folder: u64,
    target: u64,
    size: u32,
    inside: Bool,
    filter: u32,
    returned: *mut u32,
    overlapped: u64,
    routine: u64,
    class: u32,
) -> Bool {
    // `ReadDirectoryNotifyInformation`
    if class != 1 {
        return fail(error::NOT_SUPPORTED);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        crate::watch::ReadDirectoryChangesW(
            folder,
            target as _,
            size,
            inside,
            filter,
            returned,
            overlapped as _,
            routine as _,
        )
    }
}

/// Lo deja en la cola de siempre si no se dice otra. Devuelve un manejador distinto.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTimerQueueTimer(
    queue: *const Group,
    callback: extern "system" fn(u64, u8),
    context: u64,
    due_ms: u32,
    period_ms: u32,
    io: Bool,
) -> u64 {
    let mut timer: *const Work = ptr::null();
    // SAFETY: el destino es válido; lo demás lo garantiza quien llama.
    unsafe {
        let flags = (io != FALSE) as u32;
        crate::pool::CreateTimerQueueTimer(
            &mut timer, queue, callback, context, due_ms, period_ms, flags,
        );
    }
    timer as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FoldStringA(
    flags: u32,
    source: *const u8,
    length: i32,
    target: *mut u8,
    size: i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if source.is_null() || length == 0 {
            return fail(error::INVALID_PARAMETER);
        }
        let text = narrow(source, length);
        let mut folded = alloc::vec![0; text.len() * 4 + 1];
        let count = crate::fold::FoldStringW(
            flags,
            text.as_ptr(),
            text.len() as i32,
            folded.as_mut_ptr(),
            folded.len() as i32,
        );
        if count == 0 {
            return 0;
        }
        let folded = String::from_utf16_lossy(&folded[..count as usize]);
        deliver(folded.as_bytes(), target, size)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumUILanguagesA(
    callback: extern "system" fn(*mut u8, u64) -> Bool,
    flags: u32,
    context: u64,
) -> Bool {
    /// Los nombres en vez de los números.
    const NAMES: u32 = 8;
    let mut text = match flags & NAMES {
        0 => *b"0C0A\0\0",
        _ => *b"es-ES\0",
    };
    callback(text.as_mut_ptr(), context);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLanguageGroupsA(
    callback: extern "system" fn(u32, *mut u8, *mut u8, u32, i64) -> Bool,
    _flags: u32,
    context: i64,
) -> Bool {
    const WESTERN: u32 = 1;
    const INSTALLED: u32 = 1;
    let mut number = *b"1\0";
    let mut name = *b"Europa occidental y Estados Unidos\0";
    let (number, name) = (number.as_mut_ptr(), name.as_mut_ptr());
    callback(WESTERN, number, name, INSTALLED, context);
    TRUE
}

/// Los que usan esas letras: aquí solo se sabe del que hay.
#[unsafe(no_mangle)]
pub extern "system" fn EnumLanguageGroupLocalesW(
    callback: extern "system" fn(u32, u32, *mut u16, i64) -> Bool,
    group: u32,
    _flags: u32,
    context: i64,
) -> Bool {
    if group != 1 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut text: Vec<u16> = "00000409\0".encode_utf16().collect();
    callback(group, 0x409, text.as_mut_ptr(), context);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumLanguageGroupLocalesA(
    callback: extern "system" fn(u32, u32, *mut u8, i64) -> Bool,
    group: u32,
    _flags: u32,
    context: i64,
) -> Bool {
    if group != 1 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut text = *b"00000409\0";
    callback(group, 0x409, text.as_mut_ptr(), context);
    TRUE
}

/// Copia a un sitio de letras de un byte lo que da una función de las largas.
unsafe fn shrink(
    target: *mut u8,
    size: u32,
    get: impl Fn(*mut u16, u32) -> Bool,
) -> Result<u32, u32> {
    let mut text = [0u16; 512];
    if get(text.as_mut_ptr(), text.len() as u32) == FALSE {
        // SAFETY: no tiene requisitos.
        return Err(crate::GetLastError());
    }
    // Puede ser una lista, que acaba en un texto vacío.
    let end = text.windows(2).position(|pair| pair == [0, 0]).unwrap_or(0);
    let text = String::from_utf16_lossy(&text[..end + 1]);
    if text.len() > size as usize {
        return Err(error::MORE_DATA);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { target.copy_from_nonoverlapping(text.as_ptr(), text.len()) };
    Ok(text.len() as u32)
}

fn done(result: Result<u32, u32>) -> Bool {
    match result {
        Ok(_) => TRUE,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstVolumeA(target: *mut u8, size: u32) -> u64 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let found = shrink(target, size, |to, room| {
            (FindFirstVolumeW(to, room) != INVALID_HANDLE) as Bool
        });
        match done(found) {
            FALSE => INVALID_HANDLE,
            _ => 1,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointA(
    path: *const u8,
    target: *mut u8,
    size: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let path = to_wide(path);
        done(shrink(target, size, |to, room| {
            GetVolumeNameForVolumeMountPointW(pointer(&path), to, room)
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNamesForVolumeNameA(
    volume: *const u8,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let (volume, mut length) = (to_wide(volume), 0);
        let mut text = [0; 64];
        let room = text.len() as u32;
        let volume = pointer(&volume);
        let all = GetVolumePathNamesForVolumeNameW(volume, text.as_mut_ptr(), room, &mut length);
        if all == FALSE {
            return FALSE;
        }
        // Son letras de unidad: ocupan lo mismo.
        if !needed.is_null() {
            *needed = length;
        }
        if size < length {
            return fail(error::MORE_DATA);
        }
        for (at, &c) in text[..length as usize].iter().enumerate() {
            *target.add(at) = c as u8;
        }
    }
    TRUE
}

// --- Códigos de página e idiomas ---

/// `CPINFOEXA`.
#[repr(C)]
pub struct NamedPage {
    size: u32,
    default: [u8; 2],
    lead: [u8; 12],
    unicode: u16,
    page: u32,
    name: [u8; 260],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCPInfoExA(page: u32, flags: u32, target: *mut NamedPage) -> Bool {
    /// La de letras largas, con el mismo principio.
    #[repr(C)]
    struct Wide {
        size: u32,
        default: [u8; 2],
        lead: [u8; 12],
        unicode: u16,
        page: u32,
        name: [u16; 260],
    }
    // SAFETY: las dos estructuras empiezan igual, y todos los ceros valen.
    unsafe {
        let mut wide_page = core::mem::zeroed::<Wide>();
        let as_wide = (&raw mut wide_page).cast();
        if crate::regions::GetCPInfoExW(page, flags, as_wide) == FALSE {
            return FALSE;
        }
        let name = String::from_utf16_lossy(wide(wide_page.name.as_ptr()));
        (*target).size = wide_page.size;
        (*target).default = wide_page.default;
        (*target).lead = wide_page.lead;
        (*target).unicode = wide_page.unicode;
        (*target).page = wide_page.page;
        copy_text(name.as_bytes(), (&raw mut (*target).name).cast(), 260);
    }
    TRUE
}

/// Con qué tablas se comparan los textos (`NLSVERSIONINFOEX`). La versión solo cambia si cambian
/// ellas.
const TABLES: u32 = 0x0006_0101;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNLSVersionEx(
    function: u32,
    _locale: *const u16,
    target: *mut u32,
) -> Bool {
    const COMPARE: u32 = 1;
    const SHORT: u32 = 12;
    const LONG: u32 = 32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(&size) = target.as_ref() else {
            return fail(error::INVALID_PARAMETER);
        };
        if function != COMPARE {
            return fail(error::INVALID_FLAGS);
        }
        if !matches!(size, SHORT | LONG) {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.add(1).write_bytes(0, size as usize / 4 - 1);
        *target.add(1) = TABLES;
        *target.add(2) = TABLES;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNLSVersion(function: u32, _locale: u32, target: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { GetNLSVersionEx(function, ptr::null(), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidNLSVersion(
    function: u32,
    _locale: *const u16,
    version: *const u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { (function == 1 && !version.is_null() && *version.add(1) == TABLES) as Bool }
}

/// Si todas las letras son de verdad: ni medias parejas ni sitios sin repartir.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsNLSDefinedString(
    function: u32,
    flags: u32,
    _version: *const u32,
    text: *const u16,
    length: i32,
) -> Bool {
    if function != 1 || flags != 0 || text.is_null() || length < -1 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { crate::national::text(text, length) };
    let is_known = |c: char| !matches!(c as u32 & 0xFFFF, 0xFFFE | 0xFFFF);
    let all = char::decode_utf16(text.iter().copied());
    all.into_iter().all(|c| c.is_ok_and(is_known)) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerLanguageNameW(language: u32, target: *mut u16, size: u32) -> u32 {
    let name: Vec<u16> = language_name(language).encode_utf16().collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { copy_text(&name, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerLanguageNameA(language: u32, target: *mut u8, size: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { copy_text(language_name(language).as_bytes(), target, size) }
}

/// Los que suelen llevar los programas en su versión.
fn language_name(language: u32) -> &'static str {
    match language as u16 {
        0x0000 => "Idioma neutral",
        0x0400 => "Idioma predeterminado del proceso",
        0x0403 => "Catalán",
        0x0404 => "Chino (tradicional, Taiwán)",
        0x0405 => "Checo (Chequia)",
        0x0406 => "Danés (Dinamarca)",
        0x0407 => "Alemán (Alemania)",
        0x0408 => "Griego (Grecia)",
        0x0409 => "Inglés (Estados Unidos)",
        0x040A | 0x0C0A => "Español (España)",
        0x040B => "Finés (Finlandia)",
        0x040C => "Francés (Francia)",
        0x040D => "Hebreo (Israel)",
        0x040E => "Húngaro (Hungría)",
        0x0410 => "Italiano (Italia)",
        0x0411 => "Japonés (Japón)",
        0x0412 => "Coreano (Corea)",
        0x0413 => "Neerlandés (Países Bajos)",
        0x0414 => "Noruego bokmål (Noruega)",
        0x0415 => "Polaco (Polonia)",
        0x0416 => "Portugués (Brasil)",
        0x0419 => "Ruso (Rusia)",
        0x041D => "Sueco (Suecia)",
        0x041F => "Turco (Turquía)",
        0x0804 => "Chino (simplificado, China)",
        0x0809 => "Inglés (Reino Unido)",
        0x080A => "Español (México)",
        0x0816 => "Portugués (Portugal)",
        _ => "Idioma desconocido",
    }
}

/// Un nombre corto de antes: ocho letras, un punto y tres.
fn is_short(name: &str) -> (bool, bool) {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let is_plain =
        |c: char| c.is_ascii_alphanumeric() || c >= '\u{80}' || "!#$%&'()-@^_`{}~ ".contains(c);
    let fits = (1..=8).contains(&stem.len()) && extension.len() <= 3;
    let has_dot = name.contains('.') && extension.is_empty();
    let all = stem.chars().chain(extension.chars()).all(is_plain);
    (fits && all && !has_dot, name.contains(' '))
}

unsafe fn check_short(name: &str, spaces: *mut Bool, legal: *mut Bool) -> Bool {
    let (is_legal, has_spaces) = is_short(name);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if legal.is_null() {
            return fail(error::INVALID_PARAMETER);
        }
        *legal = is_legal as Bool;
        if !spaces.is_null() {
            *spaces = (is_legal && has_spaces) as Bool;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckNameLegalDOS8Dot3W(
    name: *const u16,
    _oem: *mut u8,
    _oem_size: u32,
    spaces: *mut Bool,
    legal: *mut Bool,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { check_short(&String::from_utf16_lossy(wide(name)), spaces, legal) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckNameLegalDOS8Dot3A(
    name: *const u8,
    _oem: *mut u8,
    _oem_size: u32,
    spaces: *mut Bool,
    legal: *mut Bool,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = core::ffi::CStr::from_ptr(name.cast()).to_string_lossy();
        check_short(&name, spaces, legal)
    }
}

/// El disco no guarda nombres cortos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AreShortNamesEnabled(_volume: u64, enabled: *mut Bool) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { *enabled = FALSE };
    TRUE
}

/// El nombre corto de un equipo: hasta quince letras de la primera parte.
fn computer_name(host: &str) -> Option<String> {
    let first = host.split('.').next().unwrap_or_default();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "!@#$%^&')(-_{}~".contains(c);
    let name: String = first.chars().take(15).collect();
    (!name.is_empty() && name.chars().all(is_plain)).then(|| name.to_uppercase())
}

unsafe fn give_computer<T: Copy + Default>(
    name: Option<Vec<T>>,
    target: *mut T,
    size: *mut u32,
) -> Bool {
    let Some(name) = name else {
        return fail(error::INVALID_NAME);
    };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let room = *size;
        *size = copy_text(&name, target, room);
        match *size < room {
            true => TRUE,
            false => fail(error::MORE_DATA),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsHostnameToComputerNameW(
    host: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = computer_name(&String::from_utf16_lossy(wide(host)));
        give_computer(name.map(|name| name.encode_utf16().collect()), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsHostnameToComputerNameExW(
    host: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe { DnsHostnameToComputerNameW(host, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsHostnameToComputerNameA(
    host: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = computer_name(&core::ffi::CStr::from_ptr(host.cast()).to_string_lossy());
        give_computer(name.map(String::into_bytes), target, size)
    }
}

// --- La hora ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalFileTimeToLocalSystemTime(
    _zone: u64,
    source: *const i64,
    target: *mut crate::time::SystemTime,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::time::FileTimeToSystemTime(source, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalSystemTimeToLocalFileTime(
    _zone: u64,
    source: *const crate::time::SystemTime,
    target: *mut i64,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::time::SystemTimeToFileTime(source, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemLeapSecondInformation(
    enabled: *mut Bool,
    flags: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *enabled = FALSE;
        *flags = 0;
    }
    TRUE
}

// --- La memoria de antes ---

#[unsafe(no_mangle)]
pub extern "system" fn GlobalCompact(_least: u32) -> usize {
    LARGEST
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalCompact(_least: u32) -> usize {
    LARGEST
}

/// Lo más que se puede pedir, que aquí no baja.
const LARGEST: usize = 0x7FFF_0000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalShrink(block: *mut u8, _size: u32) -> usize {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::memory::LocalSize(block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalWire(block: *mut u8) -> *mut u8 {
    crate::memory::GlobalLock(block)
}

#[unsafe(no_mangle)]
pub extern "system" fn GlobalUnWire(block: *mut u8) -> Bool {
    crate::memory::GlobalUnlock(block)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsBadHugeWritePtr(address: u64, size: usize) -> Bool {
    crate::remote::IsBadWritePtr(address as _, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn _hread(file: i32, target: *mut u8, size: i32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { _lread(file, target, size as u32) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn _hwrite(file: i32, source: *const u8, size: i32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { _lwrite(file, source, size as u32) as i32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn FatalExit(code: i32) -> ! {
    crate::process::ExitProcess(code as u32)
}

// --- El disco ---

/// `DISK_SPACE_INFORMATION`.
#[repr(C)]
pub struct Space {
    total_units: u64,
    caller_total_units: u64,
    available_units: u64,
    total_reserved: u64,
    reserved: u64,
    committed: u64,
    used: u64,
    remaining: u64,
    sectors_per_unit: u32,
    bytes_per_sector: u32,
}

/// Contesta con un `HRESULT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskSpaceInformationW(
    root: *const u16,
    target: *mut Space,
) -> u32 {
    let (mut sectors, mut size, mut free, mut total) = (0, 0, 0, 0);
    // SAFETY: los destinos son válidos; lo demás lo garantiza quien llama.
    unsafe {
        let found = GetDiskFreeSpaceW(root, &mut sectors, &mut size, &mut free, &mut total);
        if found == FALSE {
            return 0x8007_0000 | crate::GetLastError() & 0xFFFF;
        }
        let (total, free) = (total as u64, free as u64);
        target.write(Space {
            total_units: total,
            caller_total_units: total,
            available_units: free,
            total_reserved: 0,
            reserved: 0,
            committed: 0,
            used: total - free,
            remaining: free,
            sectors_per_unit: sectors,
            bytes_per_sector: size,
        });
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDiskSpaceInformationA(root: *const u8, target: *mut Space) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { GetDiskSpaceInformationW(w!(root), target) }
}

// --- La consola ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleOriginalTitleW(target: *mut u16, size: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::console::GetConsoleTitleW(target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleOriginalTitleA(target: *mut u8, size: u32) -> u32 {
    // SAFETY: igual.
    unsafe { crate::console::GetConsoleTitleA(target, size) }
}

/// `CONSOLE_HISTORY_INFO`: el tamaño, cuántas líneas, cuántas listas y las opciones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleHistoryInfo(target: *mut [u32; 4]) -> Bool {
    const SIZE: u32 = 16;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if target.is_null() || (*target)[0] != SIZE {
            return fail(error::INVALID_PARAMETER);
        }
        *target = [SIZE, 50, 4, 0];
    }
    TRUE
}

/// `CONSOLE_SELECTION_INFO`: lo marcado con el ratón lo lleva la ventana, y no se dice.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleSelectionInfo(target: *mut [u32; 4]) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write_unaligned([0, 0, 0, 0]) };
    TRUE
}

/// La pantalla completa no está; en una ventana es como ya está.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleDisplayMode(
    _output: u64,
    mode: u32,
    size: *mut [i16; 2],
) -> Bool {
    const WINDOWED: u32 = 2;
    if mode != WINDOWED {
        return fail(error::NOT_SUPPORTED);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !size.is_null() {
            *size = [80, 25];
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetStdHandleEx(which: u32, new: u64, old: *mut u64) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !old.is_null() {
            *old = crate::console::GetStdHandle(which);
        }
    }
    crate::console::SetStdHandle(which, new)
}

// --- El entorno ---

/// Cambia todas las variables por las de la lista.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentStringsW(new: *const u16) -> Bool {
    const EQUAL: u16 = b'=' as u16;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let split = |line: &[u16]| {
            // Las que empiezan por `=` guardan la carpeta de cada unidad.
            let at = line.iter().skip(1).position(|&c| c == EQUAL)? + 1;
            let part = |part: &[u16]| [part, &[0]].concat();
            Some((part(&line[..at]), part(&line[at + 1..])))
        };
        let list = |mut at: *const u16| {
            let mut all = Vec::new();
            while !at.is_null() && *at != 0 {
                let line = wide(at);
                all.extend(split(line));
                at = at.add(line.len() + 1);
            }
            all
        };
        let new = list(new);
        let current = crate::environment::GetEnvironmentStringsW();
        for (name, _) in list(current) {
            crate::environment::SetEnvironmentVariableW(name.as_ptr(), ptr::null());
        }
        crate::environment::FreeEnvironmentStringsW(current);
        for (name, value) in new {
            crate::environment::SetEnvironmentVariableW(name.as_ptr(), value.as_ptr());
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentStringsA(new: *const u8) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut size = 0;
        while !(*new.add(size) == 0 && (size == 0 || *new.add(size - 1) == 0)) {
            size += 1;
        }
        let text = String::from_utf8_lossy(core::slice::from_raw_parts(new, size)).into_owned();
        let text: Vec<u16> = text.encode_utf16().chain([0, 0]).collect();
        SetEnvironmentStringsW(text.as_ptr())
    }
}

// --- El equipo ---

/// `FirmwareTypeUnknown`: el núcleo no lo cuenta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFirmwareType(target: *mut u32) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    TRUE
}

/// Siempre está puesta: la memoria de datos no se ejecuta.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDEPPolicy() -> u32 {
    1
}

/// `SYSTEM_CPU_SET_INFORMATION`: uno por procesador, todos iguales.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemCpuSetInformation(
    target: *mut [u32; 8],
    size: u32,
    needed: *mut u32,
    _process: u64,
    _flags: u32,
) -> Bool {
    const SIZE: u32 = 32;
    let count = crate::system::GetActiveProcessorCount(0);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *needed = count * SIZE;
        if target.is_null() || size < count * SIZE {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        for at in 0..count {
            // Tamaño, tipo, número, grupo y sitio en él, núcleo y caché, y lo demás a cero.
            let place = at << 16 | at << 24;
            let one = [SIZE, 0, 0x100 + at, place, 0, 0, 0, 0];
            target.add(at as usize).write_unaligned(one);
        }
    }
    TRUE
}

macro_rules! no_choice {
    ($($name:ident $count:ty;)*) => { $(
        /// No hay ninguno elegido: valen todos.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _handle: u64,
            _target: u64,
            _size: $count,
            needed: *mut $count,
        ) -> Bool {
            if needed.is_null() {
                return fail(error::INVALID_PARAMETER);
            }
            // SAFETY: lo garantiza quien llama.
            unsafe { *needed = 0 };
            TRUE
        }
    )* };
}

no_choice! {
    GetProcessDefaultCpuSets u32;
    GetProcessDefaultCpuSetMasks u16;
    GetThreadSelectedCpuSets u32;
    GetThreadSelectedCpuSetMasks u16;
}

/// Toda la memoria está en el único nodo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaAvailableMemoryNodeEx(node: u16, target: *mut u64) -> Bool {
    if node != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut memory = [0u64; 8];
        // `MEMORYSTATUSEX`: el tamaño y la carga, el total y lo libre.
        memory[0] = 64;
        crate::system::GlobalMemoryStatusEx(memory.as_mut_ptr().cast());
        *target = memory[2];
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaAvailableMemoryNode(node: u8, target: *mut u64) -> Bool {
    // SAFETY: igual.
    unsafe { GetNumaAvailableMemoryNodeEx(node as u16, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaProcessorNode(processor: u8, node: *mut u8) -> Bool {
    let is_there = (processor as u32) < crate::system::GetActiveProcessorCount(0);
    // SAFETY: lo garantiza quien llama.
    unsafe { *node = if is_there { 0 } else { u8::MAX } };
    match is_there {
        true => TRUE,
        false => fail(error::INVALID_PARAMETER),
    }
}

macro_rules! only_node {
    ($($name:ident $given:ty, $node:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_which: $given, node: *mut $node) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe { *node = 0 };
            TRUE
        }
    )* };
}

only_node! {
    GetNumaProximityNode u32, u8;
    GetNumaProximityNodeEx u32, u16;
    GetNumaNodeNumberFromHandle u64, u16;
    QueryProcessAffinityUpdateMode u64, u32;
}

/// El disco no se para nunca.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDevicePowerState(_device: u64, is_on: *mut Bool) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { *is_on = TRUE };
    TRUE
}

/// Solo se ejecutan programas de 64 bits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMachineTypeAttributes(machine: u16, target: *mut u32) -> u32 {
    const AMD64: u16 = 0x8664;
    const ALL: u32 = 7;
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = if machine == AMD64 { ALL } else { 0 } };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWow64GuestMachineSupported(
    _machine: u16,
    target: *mut Bool,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = FALSE };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemRegistryQuota(allowed: *mut u32, used: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        for (target, value) in [(allowed, i32::MAX as u32), (used, 0)] {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemFileCacheSize(
    least: *mut usize,
    most: *mut usize,
    flags: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *least = 1 << 20;
        *most = 1 << 40;
        if !flags.is_null() {
            *flags = 0;
        }
    }
    TRUE
}

macro_rules! policies {
    ($($name:ident = $value:expr;)*) => { $(
        /// Lo de un programa corriente, que no viene en un paquete.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_token: u64, target: *mut u32) -> u32 {
            // SAFETY: lo garantiza quien llama.
            unsafe { *target = $value };
            0
        }
    )* };
}

policies! {
    AppPolicyGetClrCompat = 0;
    AppPolicyGetCreateFileAccess = 0;
    AppPolicyGetLifecycleManagement = 0;
    AppPolicyGetMediaFoundationCodecLoading = 0;
    AppPolicyGetProcessTerminationMethod = 0;
    AppPolicyGetShowDeveloperDiagnostic = 1;
    AppPolicyGetThreadInitializationType = 0;
}

// --- Las tuberías ---

/// `ERROR_PIPE_LOCAL`: el otro lado está en este mismo equipo, y es lo que contesta Windows.
const PIPE_LOCAL: u32 = 229;

#[unsafe(no_mangle)]
pub extern "system" fn GetNamedPipeClientComputerNameW(_: u64, _: *mut u16, _: u32) -> Bool {
    fail(PIPE_LOCAL)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNamedPipeClientComputerNameA(_: u64, _: *mut u8, _: u32) -> Bool {
    fail(PIPE_LOCAL)
}

macro_rules! sessions {
    ($($name:ident = $process:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(pipe: u64, session: *mut u32) -> Bool {
            let mut process = 0;
            // SAFETY: lo garantiza quien llama.
            unsafe {
                $process(pipe, &mut process) != FALSE
                    && crate::processes::ProcessIdToSessionId(process, session) != FALSE
            }
            .into()
        }
    )* };
}

sessions! {
    GetNamedPipeClientSessionId = crate::pipe::GetNamedPipeClientProcessId;
    GetNamedPipeServerSessionId = crate::pipe::GetNamedPipeServerProcessId;
}

/// Lee la memoria de otro proceso.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Toolhelp32ReadProcessMemory(
    id: u32,
    address: u64,
    target: *mut u8,
    size: usize,
    read: *mut usize,
) -> Bool {
    const READ: u32 = 0x10;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if id == 0 {
            return crate::processes::ReadProcessMemory(
                u64::MAX,
                address as _,
                target as _,
                size,
                read as _,
            );
        }
        let process = crate::processes::OpenProcess(READ, FALSE, id);
        if process == 0 {
            return FALSE;
        }
        let result = crate::processes::ReadProcessMemory(
            process,
            address as _,
            target as _,
            size,
            read as _,
        );
        crate::file::CloseHandle(process);
        result
    }
}

// --- Textos sin alinear ---

/// Copia lo que está en una dirección impar, con su nulo.
unsafe fn aligned(text: *const u16) -> Vec<u16> {
    let mut all = Vec::new();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        loop {
            let c = text.add(all.len()).read_unaligned();
            all.push(c);
            if c == 0 {
                return all;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn uaw_wcslen(text: *const u16) -> usize {
    // SAFETY: lo garantiza quien llama.
    unsafe { aligned(text).len() - 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn uaw_lstrlenW(text: *const u16) -> i32 {
    // SAFETY: igual.
    unsafe { uaw_wcslen(text) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn uaw_wcschr(text: *const u16, wanted: u16) -> *const u16 {
    // SAFETY: igual.
    unsafe {
        let found = aligned(text).iter().position(|&c| c == wanted);
        found.map_or(ptr::null(), |at| text.add(at))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn uaw_wcsrchr(text: *const u16, wanted: u16) -> *const u16 {
    // SAFETY: igual.
    unsafe {
        let found = aligned(text).iter().rposition(|&c| c == wanted);
        found.map_or(ptr::null(), |at| text.add(at))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn uaw_wcscpy(target: *mut u16, source: *const u16) -> *mut u16 {
    // SAFETY: igual.
    unsafe {
        for (at, c) in aligned(source).into_iter().enumerate() {
            target.add(at).write_unaligned(c);
        }
    }
    target
}

macro_rules! comparisons {
    ($($name:ident = $other:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(one: *const u16, two: *const u16) -> i32 {
            // SAFETY: lo garantiza quien llama.
            unsafe { $other(aligned(one).as_ptr(), aligned(two).as_ptr()) }
        }
    )* };
}

comparisons! {
    uaw_lstrcmpW = crate::national::lstrcmpW;
    uaw_lstrcmpiW = crate::national::lstrcmpiW;
    uaw_wcsicmp = crate::national::lstrcmpiW;
}

// --- `psapi` ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetMappedFileNameA(
    process: u64,
    address: u64,
    target: *mut u8,
    size: u32,
) -> u32 {
    let mut text = [0; 512];
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let room = text.len() as u32;
        match crate::remote::K32GetMappedFileNameW(process, address, text.as_mut_ptr(), room) {
            0 => 0,
            length => {
                let text = String::from_utf16_lossy(&text[..length as usize]);
                copy_text(text.as_bytes(), target, size)
            }
        }
    }
}

absent! {
    error::NOT_SUPPORTED => u32 = 0; {
        // No hay archivo de paginación, y lo que se usa de la memoria no se vigila.
        K32InitializeProcessForWsWatch K32GetWsChanges K32GetWsChangesEx
        K32GetDeviceDriverFileNameA
    }
    0 => Bool = TRUE; { K32EnumPageFilesA K32EnumPageFilesW }
}
