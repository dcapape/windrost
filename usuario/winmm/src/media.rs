//! `dxva2`: decoding video with the graphics card, which cannot be done, and the controls of the
//! monitors.

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
/// `DXVA2_E_NOT_AVAILABLE`.
const NOT_AVAILABLE: i32 = 0x8004_1003_u32 as i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DXVA2CreateVideoService(
    _device: u64,
    _interface: u64,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    NOT_AVAILABLE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DXVA2CreateDirect3DDeviceManager9(
    token: *mut u32,
    target: *mut u64,
) -> i32 {
    if token.is_null() || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*token, *target) = (0, 0) };
    NOT_AVAILABLE
}

/// The outputs with copy protection.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OPMGetVideoOutputsFromHMONITOR(
    _monitor: u64,
    _semantics: i32,
    count: *mut u32,
    target: *mut u64,
) -> i32 {
    if count.is_null() || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*count, *target) = (0, 0) };
    E_NOTIMPL
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

/// Changing the brightness and the rest from here (DDC/CI): the monitor does not allow it.
macro_rules! no_control {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            /// `ERROR_GRAPHICS_I2C_NOT_SUPPORTED`.
            const NO_CHANNEL: u32 = 0xC026_2580;
            // SAFETY: it only changes the thread's error.
            unsafe { SetLastError(NO_CHANNEL) };
            0
        }
    )* };
}

no_control! {
    GetNumberOfPhysicalMonitorsFromHMONITOR GetNumberOfPhysicalMonitorsFromIDirect3DDevice9
    GetPhysicalMonitorsFromHMONITOR GetPhysicalMonitorsFromIDirect3DDevice9
    DestroyPhysicalMonitor DestroyPhysicalMonitors GetMonitorCapabilities GetMonitorBrightness
    SetMonitorBrightness GetMonitorContrast SetMonitorContrast GetVCPFeatureAndVCPFeatureReply
    SetVCPFeature GetCapabilitiesStringLength CapabilitiesRequestAndCapabilitiesReply
    SaveCurrentSettings GetTimingReport GetMonitorTechnologyType
}
