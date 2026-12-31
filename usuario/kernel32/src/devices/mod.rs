//! `setupapi` and `cfgmgr32`: the devices of the machine and the drivers. The drivers are part of the
//! kernel, which says what there is (`nodes.rs`): the devices are listed and looked at as in Windows,
//! but nothing can be installed, and no program can talk to one, so there are no interfaces.

mod manager;
mod names;
mod nodes;
mod properties;
mod resources;
mod setup;

use crate::{Bool, TRUE, error, fail};
use manager::{BUFFER_SMALL, NO_SUCH_DEVICE_INTERFACE, NO_SUCH_DEVICE_NODE};
use manager::{NO_SUCH_REGISTRY_KEY, SUCCESS};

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
        SetupDiEnumDeviceInterfaces SetupDiEnumDriverInfoW
        SetupDiEnumDriverInfoA
    }
    NO_SUCH_DEVICE => Bool {
        SetupDiGetDeviceInterfaceDetailW SetupDiGetDeviceInterfaceDetailA
        SetupDiSetDevicePropertyW
        SetupDiGetDeviceInstallParamsW SetupDiGetDeviceInstallParamsA
        SetupDiSetDeviceInstallParamsW SetupDiSetDeviceInstallParamsA
        SetupDiGetClassInstallParamsW SetupDiSetDeviceRegistryPropertyW
        SetupDiSetDeviceRegistryPropertyA SetupDiSetSelectedDevice SetupDiGetSelectedDevice
        SetupDiChangeState SetupDiRemoveDevice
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

/// The context of a queue has nothing in it.
macro_rules! empty_contexts {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            1
        }
    )* };
}

empty_contexts! {
    SetupInitDefaultQueueCallback SetupInitDefaultQueueCallbackEx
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

// --- `cfgmgr32` ---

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
    NO_SUCH_REGISTRY_KEY => { CM_Open_DevNode_Key }
    NO_SUCH_DEVICE_INTERFACE => {
        CM_Get_Device_Interface_PropertyW CM_Get_Device_Interface_AliasW
        CM_Open_Device_Interface_KeyW
    }
    NO_SUCH_DEVICE_NODE => {
        CM_Request_Device_EjectW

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
