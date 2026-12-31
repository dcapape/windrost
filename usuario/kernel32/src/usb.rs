//! `hid` and `winusb`: talking directly to USB devices and game controllers. `devices` tells which
//! ones there are, but not how to open them, so no program gets to have the handle of one: whatever
//! they bring here is not a device.

use crate::{Bool, error, fail};

/// `HIDP_STATUS_INVALID_PREPARSED_DATA`: the description of the reports is not one.
const INVALID_DESCRIPTION: i32 = 0xC011_0001_u32 as i32;
/// `GUID_DEVINTERFACE_HID`, as it is in memory.
const INTERFACE: [u8; 16] = [
    0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30,
];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetHidGuid(target: *mut [u8; 16]) {
    // SAFETY: the caller guarantees it.
    unsafe { *target = INTERFACE };
}

macro_rules! no_device {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::INVALID_HANDLE);
            0
        }
    )* };
}

no_device! {
    HidD_GetAttributes HidD_GetPreparsedData HidD_FreePreparsedData HidD_GetProductString
    HidD_GetManufacturerString HidD_GetSerialNumberString HidD_GetPhysicalDescriptor
    HidD_GetIndexedString HidD_GetFeature HidD_SetFeature HidD_GetInputReport
    HidD_SetOutputReport HidD_FlushQueue HidD_GetNumInputBuffers HidD_SetNumInputBuffers
    HidD_GetConfiguration HidD_SetConfiguration HidD_GetMsGenreDescriptor
    WinUsb_Initialize WinUsb_Free WinUsb_GetAssociatedInterface WinUsb_GetDescriptor
    WinUsb_QueryInterfaceSettings WinUsb_QueryDeviceInformation
    WinUsb_SetCurrentAlternateSetting WinUsb_GetCurrentAlternateSetting WinUsb_QueryPipe
    WinUsb_QueryPipeEx WinUsb_SetPipePolicy WinUsb_GetPipePolicy WinUsb_ReadPipe
    WinUsb_WritePipe WinUsb_ControlTransfer WinUsb_ResetPipe WinUsb_AbortPipe WinUsb_FlushPipe
    WinUsb_SetPowerPolicy WinUsb_GetPowerPolicy WinUsb_GetOverlappedResult
    WinUsb_ResetDevice
}

macro_rules! no_description {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            INVALID_DESCRIPTION
        }
    )* };
}

no_description! {
    HidP_GetCaps HidP_GetButtonCaps HidP_GetSpecificButtonCaps HidP_GetValueCaps
    HidP_GetSpecificValueCaps HidP_GetExtendedAttributes HidP_GetLinkCollectionNodes
    HidP_GetData HidP_SetData HidP_GetUsages HidP_GetUsagesEx HidP_SetUsages HidP_UnsetUsages
    HidP_GetUsageValue HidP_SetUsageValue HidP_GetUsageValueArray HidP_SetUsageValueArray
    HidP_GetScaledUsageValue HidP_SetScaledUsageValue HidP_InitializeReportForID
    HidP_UsageListDifference HidP_TranslateUsagesToI8042ScanCodes
}

/// How many there may be at most: none.
#[unsafe(no_mangle)]
pub extern "system" fn HidP_MaxUsageListLength(_kind: i32, _page: u16, _description: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn HidP_MaxDataListLength(_kind: i32, _description: u64) -> u32 {
    0
}
