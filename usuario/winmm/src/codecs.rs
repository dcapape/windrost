//! `msacm32`, `msvfw32` and `avifil32`: the codecs of old, for sound and video, and AVI files.
//! None are installed. `dinput8` is also here, game controllers with force feedback, and `avicap32`,
//! the old way of using cameras, of which there are none.

/// `ACMERR_NOTPOSSIBLE`: no codec knows how to do it.
const NOT_POSSIBLE: u32 = 512;
const INVALID_HANDLE: u32 = 5;
const NOT_SUPPORTED: u32 = 8;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
/// `AVIERR_UNSUPPORTED`.
const NO_AVI: i32 = 0x8004_4065_u32 as i32;
/// `ICERR_BADHANDLE`.
const BAD_CODEC: i64 = -8;

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    // The lists, which end without having called anyone.
    0 => u32 {
        acmDriverEnum acmFormatEnumA acmFormatEnumW acmFormatTagEnumA acmFormatTagEnumW
        acmFilterEnumA acmFilterEnumW acmFilterTagEnumA acmFilterTagEnumW
    }
    NOT_POSSIBLE => u32 {
        acmFormatSuggest acmFormatDetailsA acmFormatDetailsW acmFormatTagDetailsA
        acmFormatTagDetailsW acmFormatChooseA acmFormatChooseW acmFilterDetailsA
        acmFilterDetailsW
    }
    INVALID_HANDLE => u32 {
        acmDriverOpen acmDriverClose acmDriverDetailsA acmDriverDetailsW acmDriverID
        acmDriverPriority acmDriverRemove acmStreamClose acmStreamConvert acmStreamMessage
        acmStreamPrepareHeader acmStreamUnprepareHeader acmStreamReset acmStreamSize
    }
    NOT_SUPPORTED => u32 { acmDriverAddA acmDriverAddW }
    0 => i64 { acmDriverMessage }
    // That of the last Windows that changed it: 5.0.
    0x0500_0000 => u32 { acmGetVersion }
    // `msvfw32`: there is no codec to open, and whoever has none cannot use it.
    0 => u64 { ICOpen ICOpenFunction ICLocate ICGetDisplayFormat }
    0 => i32 { ICInfo ICInstall ICRemove }
    0 => i64 { ICGetInfo }
    BAD_CODEC => i64 { ICClose ICSendMessage }
    BAD_CODEC as u32 => u32 { ICCompress ICDecompress ICDraw ICDrawBegin }
    0 => u64 { DrawDibOpen }
    0 => i32 {
        DrawDibClose DrawDibBegin DrawDibDraw DrawDibEnd DrawDibRealize DrawDibSetPalette
        DrawDibStart DrawDibStop
    }
    // `avicap32`: no camera to name, and no window to show it in.
    0 => i32 { capGetDriverDescriptionA capGetDriverDescriptionW }
    0 => u64 { capCreateCaptureWindowA capCreateCaptureWindowW }
    // `avifil32`, whose first and last functions give nothing.
    0 => u32 { AVIFileInit AVIFileExit AVIFileRelease AVIStreamRelease }
    NO_AVI => i32 {
        AVIFileInfoA AVIFileInfoW AVIFileGetStream AVIFileCreateStreamA AVIFileCreateStreamW
        AVIStreamInfoA AVIStreamInfoW AVIStreamRead AVIStreamWrite AVIStreamReadFormat
        AVIStreamSetFormat
    }
}

macro_rules! no_objects {
    ($($error:expr => $result:ty { $($name:ident($($argument:ident)*))* })*) => { $($(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> $result {
            if !target.is_null() {
                // SAFETY: the caller guarantees it.
                unsafe { *target = 0 };
            }
            $error
        }
    )*)* };
}

no_objects! {
    // The rest of the arguments go after the result.
    NOT_POSSIBLE => u32 { acmStreamOpen() }
    NO_AVI => i32 {
        AVIFileOpenA() AVIFileOpenW() AVIStreamOpenFromFileA() AVIStreamOpenFromFileW()
        AVIMakeCompressedStream()
    }
    E_NOTIMPL => i32 {
        DirectInput8Create(_module _version _interface)
    }
}

/// How many codecs there are and how large the formats are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn acmMetrics(_object: u64, wanted: u32, target: *mut u32) -> u32 {
    const INVALID_PARAMETER: u32 = 11;
    /// `WAVEFORMATEX` and `WAVEFILTER`, without anything that a codec would add.
    const FORMAT: u32 = 18;
    const FILTER: u32 = 24;
    if target.is_null() {
        return INVALID_PARAMETER;
    }
    let answer = match wanted {
        1..=8 => 0,
        50 => FORMAT,
        51 => FILTER,
        _ => return NOT_SUPPORTED,
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = answer };
    0
}
