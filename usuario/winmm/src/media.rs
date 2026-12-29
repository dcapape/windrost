//! `mf`, `mfreadwrite` and `dxva2`: playing, recording and decoding video with the graphics card.
//! As in `foundation.rs`, Media Foundation is not there; there are no cameras either.

use core::ptr;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
/// `DXVA2_E_NOT_AVAILABLE`.
const NOT_AVAILABLE: i32 = 0x8004_1003_u32 as i32;

macro_rules! no_objects {
    ($($error:ident: $($name:ident($($argument:ident),*))*;)*) => { $($(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            if target.is_null() {
                return E_POINTER;
            }
            // SAFETY: the caller guarantees it.
            unsafe { *target = 0 };
            $error
        }
    )*)* };
}

no_objects! {
    E_NOTIMPL:
        MFCreateMediaSession(_settings)
        MFCreatePMPMediaSession(_flags, _settings)
        MFCreateTopology()
        MFCreateTopologyNode(_kind)
        MFCreateTopoLoader()
        MFCreateSequencerSource(_reserved)
        MFCreateAggregateSource(_sources)
        MFCreateDeviceSource(_attributes)
        MFCreateDeviceSourceActivate(_attributes)
        MFCreateAudioRenderer(_attributes)
        MFCreateAudioRendererActivate()
        MFCreateVideoRenderer(_interface)
        MFCreateVideoRendererActivate(_window)
        MFCreateSampleGrabberSinkActivate(_kind, _callback)
        MFCreatePresentationClock()
        MFCreateSimpleTypeHandler()
        MFCreateStandardQualityManager()
        MFCreateMP3MediaSink(_stream)
        MFCreateMPEG4MediaSink(_stream, _video, _audio)
        MFCreateSourceReaderFromURL(_url, _attributes)
        MFCreateSourceReaderFromByteStream(_stream, _attributes)
        MFCreateSourceReaderFromMediaSource(_source, _attributes)
        MFCreateSinkWriterFromURL(_url, _stream, _attributes)
        MFCreateSinkWriterFromMediaSink(_sink, _attributes);
    NOT_AVAILABLE:
        DXVA2CreateVideoService(_device, _interface);
}

/// The cameras and microphones: none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFEnumDeviceSources(
    _attributes: u64,
    target: *mut u64,
    count: *mut u32,
) -> i32 {
    if target.is_null() || count.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*target, *count) = (0, 0) };
    S_OK
}

/// Asks an object for one of its services (`IMFGetService`). This one depends only on the object.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetService(
    object: *const *const [u64; 4],
    service: u64,
    interface: u64,
    target: *mut u64,
) -> i32 {
    /// `IID_IMFGetService`.
    const GET_SERVICE: [u8; 16] = [
        0x88, 0x38, 0x99, 0xFA, 0x83, 0x43, 0x5A, 0x41, 0xA9, 0x30, 0xDD, 0x47, 0x2A, 0x8C, 0xF6,
        0xF7,
    ];
    type Query =
        unsafe extern "system" fn(*const *const [u64; 4], *const [u8; 16], *mut u64) -> i32;
    type Get = unsafe extern "system" fn(u64, u64, u64, *mut u64) -> i32;
    type Release = unsafe extern "system" fn(u64) -> u32;
    if object.is_null() || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees that it is an object, and tables are as COM says.
    unsafe {
        *target = 0;
        let mut found = 0;
        let query: Query = core::mem::transmute((**object)[0]);
        let status = query(object, &GET_SERVICE, &mut found);
        if status < 0 {
            return status;
        }
        let table = *ptr::with_exposed_provenance::<*const [u64; 4]>(found as usize);
        let get: Get = core::mem::transmute((*table)[3]);
        let status = get(found, service, interface, target);
        let release: Release = core::mem::transmute((*table)[2]);
        release(found);
        status
    }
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
