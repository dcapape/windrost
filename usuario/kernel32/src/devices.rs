//! `setupapi` and `cfgmgr32`: the devices of the machine and the drivers. windrost has its own in the
//! kernel and does not show them, so the lists come out empty, the tree only has the root and
//! nothing can be installed.

use crate::text::copy_text;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;

const NO_MORE_ITEMS: u32 = 259;
const NO_SUCH_DEVICE: u32 = 0xE000_020B;
const NO_SUCH_INTERFACE: u32 = 0xE000_0225;
const NO_SELECTED_DRIVER: u32 = 0xE000_0203;
const NO_SUCH_CLASS: u32 = 0xE000_0206;

/// The functions that always answer with the same error.
macro_rules! failing {
    ($($error:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail($error);
            0
        }
    )*)* };
}

failing! {
    NO_MORE_ITEMS => Bool {
        SetupDiEnumDeviceInfo SetupDiEnumDeviceInterfaces SetupDiEnumDriverInfoW
        SetupDiEnumDriverInfoA
    }
    NO_SUCH_DEVICE => Bool {
        SetupDiGetDeviceInterfaceDetailW SetupDiGetDeviceInterfaceDetailA
        SetupDiGetDeviceRegistryPropertyW SetupDiGetDeviceRegistryPropertyA
        SetupDiOpenDeviceInfoW SetupDiOpenDeviceInfoA SetupDiGetDevicePropertyW
        SetupDiGetDevicePropertyKeys SetupDiSetDevicePropertyW
        SetupDiGetDeviceInstanceIdW SetupDiGetDeviceInstanceIdA SetupDiDeleteDeviceInfo
        SetupDiGetDeviceInstallParamsW SetupDiGetDeviceInstallParamsA
        SetupDiSetDeviceInstallParamsW SetupDiSetDeviceInstallParamsA
        SetupDiSetClassInstallParamsW SetupDiSetClassInstallParamsA
        SetupDiGetClassInstallParamsW SetupDiSetDeviceRegistryPropertyW
        SetupDiSetDeviceRegistryPropertyA SetupDiSetSelectedDevice SetupDiGetSelectedDevice
        SetupDiCallClassInstaller SetupDiChangeState SetupDiRemoveDevice
        SetupDiRestartDevices SetupDiBuildDriverInfoList SetupDiDestroyDriverInfoList
    }
    NO_SUCH_INTERFACE => Bool {
        SetupDiOpenDeviceInterfaceW SetupDiOpenDeviceInterfaceA
        SetupDiDeleteDeviceInterfaceData SetupDiGetDeviceInterfacePropertyW
        SetupDiGetDeviceInterfaceAlias
    }
    NO_SELECTED_DRIVER => Bool {
        SetupDiGetDriverInfoDetailW SetupDiGetDriverInfoDetailA SetupDiSetSelectedDriverW
        SetupDiGetSelectedDriverW SetupDiGetDriverInstallParamsW
        SetupDiSetDriverInstallParamsW
    }
    // Drivers and their `.inf` files: installing one is up to Windows.
    error::NOT_SUPPORTED => Bool {
        SetupDiCreateDeviceInfoW SetupDiCreateDeviceInfoA SetupDiRegisterDeviceInfo
        SetupCopyOEMInfW SetupCopyOEMInfA SetupUninstallOEMInfW SetupDiGetINFClassW
        SetupInstallFromInfSectionW SetupInstallServicesFromInfSectionW
        SetupInstallFilesFromInfSectionW SetupGetInfInformationW SetupGetInfFileListW
        SetupQueryInfVersionInformationW SetupFindFirstLineW SetupFindNextLine
        SetupFindNextMatchLineW SetupGetIntField SetupGetStringFieldW SetupGetSourceInfoW
        SetupIterateCabinetW SetupIterateCabinetA SetupCommitFileQueueW
        SetupCommitFileQueueA SetupScanFileQueueW SetupQueueCopyW SetupVerifyInfFileW
        SetupDecompressOrCopyFileW InstallHinfSectionW InstallHinfSectionA
    }
}

/// Those that give an invalid handle instead of zero.
macro_rules! no_handles {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            fail($error);
            u64::MAX
        }
    )*)* };
}

no_handles! {
    NO_SUCH_DEVICE => { SetupDiOpenDevRegKey SetupDiCreateDevRegKeyW }
    NO_SUCH_INTERFACE => { SetupDiOpenDeviceInterfaceRegKey SetupDiCreateDeviceInterfaceRegKeyW }
    NO_SUCH_CLASS => { SetupDiOpenClassRegKey SetupDiOpenClassRegKeyExW }
    error::FILE_NOT_FOUND => { SetupOpenInfFileW SetupOpenInfFileA SetupOpenMasterInf }
    error::NOT_SUPPORTED => { SetupOpenFileQueue }
}

/// All the lists are the same one, with nothing in it.
macro_rules! empty_lists {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            1
        }
    )* };
}

empty_lists! {
    SetupDiGetClassDevsW SetupDiGetClassDevsA SetupDiGetClassDevsExW SetupDiGetClassDevsExA
    SetupDiCreateDeviceInfoList SetupDiCreateDeviceInfoListExW SetupDiCreateDeviceInfoListExA
    SetupInitDefaultQueueCallback SetupInitDefaultQueueCallbackEx
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiDestroyDeviceInfoList(_list: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupTermDefaultQueueCallback(_context: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn SetupCloseInfFile(_file: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn SetupCloseFileQueue(_queue: u64) -> Bool {
    TRUE
}

/// What to do with each file that is copied: continue.
#[unsafe(no_mangle)]
pub extern "system" fn SetupDefaultQueueCallbackW() -> u32 {
    const PROCEED: u32 = 1;
    PROCEED
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDefaultQueueCallbackA() -> u32 {
    SetupDefaultQueueCallbackW()
}

/// `SP_DEVINFO_LIST_DETAIL_DATA_W`.
#[repr(C)]
pub struct ListDetail {
    size: u32,
    class: [u8; 16],
    machine: u64,
    machine_name: [u16; 263],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInfoListDetailW(
    _list: u64,
    target: *mut ListDetail,
) -> Bool {
    const INVALID_USER_BUFFER: u32 = 1784;
    if target.is_null() || unsafe { (*target).size } as usize != size_of::<ListDetail>() {
        return fail(INVALID_USER_BUFFER);
    }
    unsafe {
        *target = ListDetail {
            size: size_of::<ListDetail>() as u32,
            class: [0; 16],
            machine: 0,
            machine_name: [0; 263],
        };
    }
    TRUE
}

/// The classes with that name: none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameW(
    _name: *const u16,
    _list: *mut [u8; 16],
    _size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { *needed = 0 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameExW(
    name: *const u16,
    list: *mut [u8; 16],
    size: u32,
    needed: *mut u32,
    _machine: *const u16,
    _reserved: u64,
) -> Bool {
    unsafe { SetupDiClassGuidsFromNameW(name, list, size, needed) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiClassNameFromGuidW() -> Bool {
    fail(NO_SUCH_CLASS)
}

// --- `cfgmgr32` ---

const SUCCESS: u32 = 0;
const INVALID_POINTER: u32 = 3;
const INVALID_DEVICE: u32 = 5;
const NO_SUCH_DEVICE_NODE: u32 = 13;
const BUFFER_SMALL: u32 = 26;
const NO_SUCH_REGISTRY_KEY: u32 = 46;
const NO_SUCH_VALUE: u32 = 37;
const NO_SUCH_DEVICE_INTERFACE: u32 = 55;

/// The only device there is: the root of the tree.
const ROOT: u32 = 1;
const ROOT_NAME: &str = r"HTREE\ROOT\0";

/// Without a name, the root.
unsafe fn locate(device: *mut u32, is_root: bool) -> u32 {
    if device.is_null() {
        return INVALID_POINTER;
    }
    unsafe { *device = if is_root { ROOT } else { 0 } };
    if is_root {
        SUCCESS
    } else {
        NO_SUCH_DEVICE_NODE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeW(
    device: *mut u32,
    name: *const u16,
    _flags: u32,
) -> u32 {
    let name = unsafe { crate::text::wide(name) };
    let name = alloc::string::String::from_utf16_lossy(name);
    unsafe {
        locate(
            device,
            name.is_empty() || name.eq_ignore_ascii_case(ROOT_NAME),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNode_ExW(
    device: *mut u32,
    name: *const u16,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Locate_DevNodeW(device, name, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeA(
    device: *mut u32,
    name: *const u8,
    flags: u32,
) -> u32 {
    let name = unsafe { crate::text::to_wide(name) };
    unsafe { CM_Locate_DevNodeW(device, crate::text::pointer(&name), flags) }
}

macro_rules! alone {
    ($($name:ident)*) => { $(
        /// The root has nobody above, below or beside it.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(found: *mut u32, _device: u32, _flags: u32) -> u32 {
            unsafe { *found = 0 };
            NO_SUCH_DEVICE_NODE
        }
    )* };
}

alone! { CM_Get_Parent CM_Get_Child CM_Get_Sibling }

unsafe fn give_name<T: Copy + Default>(
    device: u32,
    target: *mut T,
    size: u32,
    convert: impl Fn(u8) -> T,
) -> u32 {
    if device != ROOT {
        return INVALID_DEVICE;
    }
    if target.is_null() {
        return INVALID_POINTER;
    }
    let name: Vec<T> = ROOT_NAME.bytes().map(convert).collect();
    // Here the size may not count the null, which is added if it fits.
    if (size as usize) < name.len() {
        return BUFFER_SMALL;
    }
    unsafe {
        if size as usize == name.len() {
            target.copy_from_nonoverlapping(name.as_ptr(), name.len());
        } else {
            copy_text(&name, target, size);
        }
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDW(
    device: u32,
    target: *mut u16,
    size: u32,
    _flags: u32,
) -> u32 {
    unsafe { give_name(device, target, size, |c| c as u16) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_ExW(
    device: u32,
    target: *mut u16,
    size: u32,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Get_Device_IDW(device, target, size, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDA(
    device: u32,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> u32 {
    unsafe { give_name(device, target, size, |c| c) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_Size(
    size: *mut u32,
    device: u32,
    _flags: u32,
) -> u32 {
    if device != ROOT {
        return INVALID_DEVICE;
    }
    unsafe { *size = ROOT_NAME.len() as u32 };
    SUCCESS
}

/// It is running and has no problems.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Status(
    status: *mut u32,
    problem: *mut u32,
    device: u32,
    _flags: u32,
) -> u32 {
    const STARTED_ROOT: u32 = 0x1 | 0x2 | 0x8;
    if device != ROOT {
        return NO_SUCH_DEVICE_NODE;
    }
    unsafe { (*status, *problem) = (STARTED_ROOT, 0) };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Status_Ex(
    status: *mut u32,
    problem: *mut u32,
    device: u32,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Get_DevNode_Status(status, problem, device, flags) }
}

/// Empty lists of texts are a lone null.
macro_rules! empty_texts {
    ($($size:ident($($size_extra:ident: $size_kind:ty),*)
        $list:ident($($extra:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $size(
            size: *mut u32,
            $($size_extra: $size_kind,)*
            _flags: u32,
        ) -> u32 {
            unsafe { *size = 1 };
            SUCCESS
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $list(
            $($extra: $kind,)*
            target: *mut u16,
            size: u32,
            _flags: u32,
        ) -> u32 {
            if size == 0 {
                return BUFFER_SMALL;
            }
            unsafe { *target = 0 };
            SUCCESS
        }
    )* };
}

empty_texts! {
    CM_Get_Device_ID_List_SizeW(_filter: *const u16)
        CM_Get_Device_ID_ListW(_filter: *const u16);
    CM_Get_Device_Interface_List_SizeW(_class: u64, _device: *const u16)
        CM_Get_Device_Interface_ListW(_class: u64, _device: *const u16);
}

macro_rules! answers {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )*)* };
}

answers! {
    NO_SUCH_VALUE => {
        CM_Get_DevNode_PropertyW CM_Get_DevNode_Registry_PropertyW
        CM_Get_DevNode_Registry_PropertyA
    }
    NO_SUCH_REGISTRY_KEY => { CM_Open_DevNode_Key }
    NO_SUCH_DEVICE_INTERFACE => {
        CM_Get_Device_Interface_PropertyW CM_Get_Device_Interface_AliasW
        CM_Open_Device_Interface_KeyW
    }
    NO_SUCH_DEVICE_NODE => {
        CM_Request_Device_EjectW CM_Get_First_Log_Conf CM_Get_Next_Res_Des CM_Get_Res_Des_Data
        CM_Get_Res_Des_Data_Size CM_Reenumerate_DevNode CM_Disable_DevNode CM_Enable_DevNode
    }
    SUCCESS => {
        CM_Free_Log_Conf_Handle CM_Free_Res_Des_Handle CM_Disconnect_Machine
        CM_Unregister_Notification
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Connect_MachineW(_name: *const u16, machine: *mut u64) -> u32 {
    unsafe { *machine = 1 };
    SUCCESS
}

/// Notifications that something is plugged in or removed. They are registered, and none arrives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Register_Notification(
    _filter: u64,
    _context: u64,
    _callback: u64,
    notification: *mut u64,
) -> u32 {
    unsafe { *notification = 1 };
    SUCCESS
}

/// The Windows error that corresponds to one of these, or the given one if there is none.
#[unsafe(no_mangle)]
pub extern "system" fn CM_MapCrToWin32Err(result: u32, other: u32) -> u32 {
    match result {
        SUCCESS => 0,
        BUFFER_SMALL => error::INSUFFICIENT_BUFFER,
        INVALID_POINTER | INVALID_DEVICE => error::INVALID_PARAMETER,
        NO_SUCH_DEVICE_NODE | NO_SUCH_VALUE | NO_SUCH_DEVICE_INTERFACE => error::NOT_FOUND,
        NO_SUCH_REGISTRY_KEY => error::FILE_NOT_FOUND,
        _ => other,
    }
}
