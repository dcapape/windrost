//! What is asked of an HID device: `HidD_…`.

use super::ask;
use crate::{Bool, TRUE, error, fail};
use alloc::vec::Vec;
use comun::usb::hid as code;
use core::ptr::{null, null_mut};

/// `GUID_DEVINTERFACE_HID`, as it is in memory.
const INTERFACE: [u8; 16] = [
    0xB2, 0x55, 0x1E, 0x4D, 0x6F, 0xF1, 0xCF, 0x11, 0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30,
];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetHidGuid(target: *mut [u8; 16]) {
    // SAFETY: the caller guarantees it.
    unsafe { *target = INTERFACE };
}

/// `HIDD_ATTRIBUTES`.
#[repr(C)]
pub struct Attributes {
    size: u32,
    vendor: u16,
    product: u16,
    version: u16,
}

/// How much its description takes up, and who it is.
fn information(device: u64) -> Option<(usize, [u16; 3])> {
    let mut data = [0; 12];
    // SAFETY: the size is that of the data.
    let size = unsafe {
        let target = (data.as_mut_ptr(), data.len() as u32);
        ask(device, code::INFORMATION, (null(), 0), target)?
    };
    if size as usize != data.len() {
        fail(error::INVALID_DATA);
        return None;
    }
    let half = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let [a, b, c, d, ..] = data;
    let size = u32::from_le_bytes([a, b, c, d]) as usize;
    Some((size, [half(6), half(8), half(10)]))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetAttributes(device: u64, target: *mut Attributes) -> Bool {
    let Some((_, [vendor, product, version])) = information(device) else {
        return 0;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = Attributes {
            size: size_of::<Attributes>() as u32,
            vendor,
            product,
            version,
        };
    }
    TRUE
}

/// Before the description there is its size, to be able to free it.
const BEFORE: usize = 8;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetPreparsedData(device: u64, target: *mut *mut u8) -> Bool {
    let Some((size, _)) = information(device) else {
        return 0;
    };
    let mut data: Vec<u64> = alloc::vec![0; (BEFORE + size).div_ceil(8)];
    data[0] = data.len() as u64;
    // SAFETY: it has room for that, and it is only freed in `HidD_FreePreparsedData`.
    unsafe {
        let start = data.as_mut_ptr().cast::<u8>().add(BEFORE);
        if ask(device, code::DESCRIPTOR, (null(), 0), (start, size as u32)).is_none() {
            return 0;
        }
        core::mem::forget(data);
        *target = start;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_FreePreparsedData(data: *mut u8) -> Bool {
    if data.is_null() {
        return 0;
    }
    // SAFETY: it comes from `HidD_GetPreparsedData`, which put its size before it.
    unsafe {
        let start = data.sub(BEFORE).cast::<u64>();
        let count = *start as usize;
        drop(Vec::from_raw_parts(start, count, count));
    }
    TRUE
}

/// Those that only bring something, or only take it.
macro_rules! orders {
    ($($name:ident: $code:ident, $has_input:expr, $has_output:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(device: u64, data: *mut u8, size: u32) -> Bool {
            let input = if $has_input { (data.cast_const(), size) } else { (null(), 0) };
            let output = if $has_output { (data, size) } else { (null_mut(), 0) };
            // SAFETY: the caller gives a buffer of that size.
            unsafe { ask(device, code::$code, input, output) }.is_some().into()
        }
    )* };
}

orders! {
    HidD_GetFeature: FEATURE, true, true;
    HidD_SetFeature: SET_FEATURE, true, false;
    HidD_GetInputReport: INPUT, true, true;
    HidD_SetOutputReport: SET_OUTPUT, true, false;
    HidD_GetProductString: PRODUCT, false, true;
    HidD_GetManufacturerString: MAKER, false, true;
    HidD_GetSerialNumberString: SERIAL, false, true;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetIndexedString(
    device: u64,
    index: u32,
    data: *mut u8,
    size: u32,
) -> Bool {
    let index = index.to_le_bytes();
    // SAFETY: the caller gives a buffer of that size.
    let answer = unsafe {
        let input = (index.as_ptr(), index.len() as u32);
        ask(device, code::TEXT, input, (data, size))
    };
    answer.is_some().into()
}

#[unsafe(no_mangle)]
pub extern "system" fn HidD_FlushQueue(device: u64) -> Bool {
    // SAFETY: there are no buffers.
    let answer = unsafe { ask(device, code::FLUSH, (null(), 0), (null_mut(), 0)) };
    answer.is_some().into()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn HidD_GetNumInputBuffers(device: u64, count: *mut u32) -> Bool {
    // SAFETY: the caller guarantees it.
    let answer = unsafe { ask(device, code::INPUT_BUFFERS, (null(), 0), (count.cast(), 4)) };
    answer.is_some().into()
}

#[unsafe(no_mangle)]
pub extern "system" fn HidD_SetNumInputBuffers(device: u64, count: u32) -> Bool {
    let count = count.to_le_bytes();
    // SAFETY: the size is that of the data.
    let answer = unsafe {
        let input = (count.as_ptr(), count.len() as u32);
        ask(device, code::SET_INPUT_BUFFERS, input, (null_mut(), 0))
    };
    answer.is_some().into()
}

/// Neither Windows has the first ones any more, and devices do not give the others.
macro_rules! not_supported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(error::NOT_SUPPORTED)
        }
    )* };
}

not_supported! {
    HidD_GetConfiguration HidD_SetConfiguration HidD_GetPhysicalDescriptor
    HidD_GetMsGenreDescriptor
}
