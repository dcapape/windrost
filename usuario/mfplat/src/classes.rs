//! What is asked for with `CoCreateInstance`, and the functions that only start and end.

use crate::common::*;
use crate::{engine, reader, source, transforms, work};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};

const RESOLVER: GUID = GUID::from_u128(0x90eab60f_e43a_4188_bcc4_e47fdf04868c);
const READ_WRITE: GUID = GUID::from_u128(0x48e2ed0f_98c2_4a37_bed5_166312ddd83f);
const ENGINE: GUID = GUID::from_u128(0xb44392da_499b_446b_a4cb_005fead0e6d5);

fn make(class: &GUID) -> Result<IUnknown> {
    match *class {
        RESOLVER => source::resolver().cast(),
        READ_WRITE => IMFReadWriteClassFactory::from(reader::Factory).cast(),
        ENGINE => IMFMediaEngineClassFactoryEx::from(engine::EngineFactory).cast(),
        _ => match transforms::create(class) {
            Some(own) => own.cast(),
            None => fail(CLASS_E_CLASSNOTAVAILABLE),
        },
    }
}

#[implement(IClassFactory)]
struct Factory(GUID);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        if outer.is_some() {
            return fail(CLASS_E_NOAGGREGATION);
        }
        // SAFETY: the caller guarantees the pointers.
        unsafe { give_as(target, &make(&self.0)?, id) }
    }
    fn LockServer(&self, _is_wanted: BOOL) -> Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        put(target, std::ptr::null_mut());
        let class = class.as_ref().ok_or(Error::from_hresult(E_POINTER))?;
        make(class)?;
        work::stay();
        give_as(target, &IClassFactory::from(Factory(*class)), id)
    })
}

/// There may be threads of its own at work.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// Everything is prepared when it is needed.
#[unsafe(no_mangle)]
pub extern "system" fn MFStartup(version: u32, _flags: u32) -> HRESULT {
    /// The interface has always been the 70, and the version of the system, the 1 or the 2.
    const INTERFACE: u32 = 0x70;
    if version & 0xffff != INTERFACE || !matches!(version >> 16, 1 | 2) {
        return MF_E_BAD_STARTUP_VERSION;
    }
    work::stay();
    HRESULT(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn MFShutdown() -> HRESULT {
    HRESULT(0)
}

// --- What there is none of ---

/// Cameras and microphones: none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFEnumDeviceSources(
    _list: *mut c_void,
    target: *mut *mut c_void,
    count: *mut u32,
) -> HRESULT {
    unsafe {
        put(target, std::ptr::null_mut());
        put(count, 0);
    }
    HRESULT(0)
}

/// The functions that make an object that there is not. They say so and leave nothing.
macro_rules! missing {
    ($($name:ident($($argument:ident),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            $($argument: usize,)*
            target: *mut *mut c_void,
        ) -> HRESULT {
            $(let _ = $argument;)*
            unsafe { put(target, std::ptr::null_mut()) };
            E_NOTIMPL
        }
    )*};
}

missing! {
    MFCreate3GPMediaSink(_bytes, _video, _audio);
    MFCreateADTSMediaSink(_bytes, _kind);
    MFCreateASFMediaSink(_bytes);
    MFCreateAggregateSource(_sources);
    MFCreateDeviceSource(_list);
    MFCreateDeviceSourceActivate(_list);
    MFCreateFMPEG4MediaSink(_bytes, _video, _audio);
    MFCreateLegacyMediaBufferOnMFMediaBuffer(_sample, _buffer, _offset);
    MFCreateMP3MediaSink(_bytes);
    MFCreateMPEG4MediaSink(_bytes, _video, _audio);
    MFCreateSequencerSource(_reserved);
    MFCreateSinkWriterFromMediaSink(_sink, _list);
    MFCreateSinkWriterFromURL(_address, _bytes, _list);
    MFCreateStandardQualityManager();
    MFCreateTranscodeProfile();
    MFCreateTranscodeSinkActivate();
    MFCreateTranscodeTopology(_source, _address, _profile);
    MFCreateVideoMixer(_owner, _device, _id);
    MFCreateVideoPresenter(_owner, _device, _id);
    MFCreateWAVEMediaSink(_bytes, _kind);
    MFTranscodeGetAudioOutputAvailableTypes(_kind, _flags, _list);
}
