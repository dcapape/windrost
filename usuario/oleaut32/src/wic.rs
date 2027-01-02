//! What there is of `WindowsCodecs.dll`: changing the kind of pixels of an image. Without the codecs of
//! Windows, the only images are those that the program makes, and they already come as it wants them.

use crate::object::{add_reference, method};
use crate::{E_INVALIDARG, S_OK};

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WICConvertBitmapSource(
    wanted: *const [u8; 16],
    source: u64,
    target: *mut u64,
) -> i32 {
    /// `WINCODEC_ERR_COMPONENTNOTFOUND`.
    const NO_CONVERTER: i32 = 0x8898_2F50_u32 as i32;
    /// `IWICBitmapSource::GetPixelFormat`, after `GetSize`.
    const GET_KIND: usize = 4;
    type GetKind = unsafe extern "system" fn(u64, *mut [u8; 16]) -> i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees the pointers and the object.
    unsafe {
        *target = 0;
        if wanted.is_null() || source == 0 {
            return E_INVALIDARG;
        }
        let mut kind = [0; 16];
        let status = method::<GetKind>(source, GET_KIND)(source, &mut kind);
        if status < 0 {
            return status;
        }
        if kind != *wanted {
            return NO_CONVERTER;
        }
        add_reference(source);
        *target = source;
    }
    S_OK
}
