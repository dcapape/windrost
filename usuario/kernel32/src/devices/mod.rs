//! `setupapi` and `cfgmgr32`: the devices of the machine and the drivers. The drivers are part of the
//! kernel, which says what there is (`nodes.rs`), or of Windows, which are installed for the devices
//! of PCI and USB that windrost does not drive (`install.rs`), from a store (`drivers.rs`). The devices that
//! programs can open have an interface (`interfaces.rs`).

mod choosing;
mod drivers;
mod ejection;
mod install;
mod interfaces;
mod manager;
mod names;
mod newdev;
mod nodes;
mod properties;
mod resources;
mod saved;
mod setup;
mod signature;

use crate::{Bool, TRUE, error, fail};
use manager::{NO_SUCH_DEVICE_INTERFACE, NO_SUCH_REGISTRY_KEY, SUCCESS};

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
    NO_SUCH_DEVICE => Bool {
        SetupDiSetDevicePropertyW
        SetupDiGetClassInstallParamsW SetupDiSetDeviceRegistryPropertyW
        SetupDiSetDeviceRegistryPropertyA SetupDiSetSelectedDevice SetupDiGetSelectedDevice
    }
    NO_SUCH_INTERFACE => Bool {
        SetupDiDeleteDeviceInterfaceData SetupDiGetDeviceInterfaceAlias
    }
    NO_SELECTED_DRIVER => Bool {
        SetupDiSetDriverInstallParamsW
    }
    // The parts of an `.inf` file one by one: they are only read whole.
    error::NOT_SUPPORTED => Bool {
        SetupDiCreateDeviceInfoW SetupDiCreateDeviceInfoA SetupDiRegisterDeviceInfo
        SetupDiGetINFClassW
        SetupInstallFromInfSectionW SetupInstallServicesFromInfSectionW
        SetupInstallFilesFromInfSectionW SetupGetInfInformationW SetupGetInfFileListW
        SetupQueryInfVersionInformationW SetupFindFirstLineW SetupFindNextLine
        SetupFindNextMatchLineW SetupGetIntField SetupGetStringFieldW SetupGetSourceInfoW
        SetupIterateCabinetW SetupIterateCabinetA SetupCommitFileQueueW
        SetupCommitFileQueueA SetupScanFileQueueW SetupQueueCopyW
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
    NO_SUCH_DEVICE => { SetupDiCreateDevRegKeyW }
    NO_SUCH_INTERFACE => { SetupDiCreateDeviceInterfaceRegKeyW }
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
        CM_Get_Device_Interface_AliasW CM_Open_Device_Interface_KeyW
    }
    SUCCESS => {
        CM_Free_Log_Conf_Handle CM_Free_Res_Des_Handle CM_Disconnect_Machine
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Connect_MachineW(_name: *const u16, machine: *mut u64) -> u32 {
    unsafe { *machine = 1 };
    SUCCESS
}

/// Notifications that something is plugged in or removed. They are registered, and none arrives. But
/// whoever asks for those of something that it has open does not prevent its drive from being ejected, as
/// in Windows, where it would close it on being told. What is given back is that handle, or 1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Register_Notification(
    filter: *const u32,
    _context: u64,
    _callback: u64,
    notification: *mut u64,
) -> u32 {
    /// `CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE`, and where the filter says the type and has the handle.
    const OF_A_HANDLE: u32 = 1;
    const TYPE: usize = 2;
    const HANDLE: usize = 4;
    // SAFETY: the caller guarantees the filter and the target.
    unsafe {
        *notification = match *filter.add(TYPE) {
            OF_A_HANDLE => step_aside(filter.add(HANDLE).cast::<u64>().read_unaligned(), true),
            _ => NOTHING,
        };
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Unregister_Notification(notification: u64) -> u32 {
    step_aside(notification, false);
    SUCCESS
}

const NOTHING: u64 = 1;

/// Returns what stands for the notification. `user32` uses it too.
fn step_aside(handle: u64, does: bool) -> u64 {
    if handle <= NOTHING {
        return NOTHING;
    }
    let (input, mut returned) = ([does as u8], 0);
    let (order, output) = (comun::nt::volume::STEP_ASIDE, core::ptr::null_mut());
    // What is not a file or a folder refuses, and it does not matter. The program does not see that error.
    // SAFETY: the input has that size.
    unsafe {
        let error = crate::GetLastError();
        let input = input.as_ptr();
        crate::link::DeviceIoControl(
            handle,
            order,
            input,
            1,
            output,
            0,
            &mut returned,
            core::ptr::null_mut(),
        );
        crate::SetLastError(error);
    }
    handle
}
