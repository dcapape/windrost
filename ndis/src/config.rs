//! What a driver has written in the registry: that of a card in its key, and that of the driver itself
//! in `Parameters`.

use crate::adapter;
use crate::driver;
use crate::kernel::ZwEnumerateKey;
use crate::layout::*;
use crate::nt::*;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;

const ALL_ACCESS: u32 = 0xF_003F;

const TEXT: u32 = 1;
const BINARY: u32 = 3;
const NUMBER: u32 = 4;
const TEXTS: u32 = 7;

/// `NDIS_PARAMETER_TYPE`.
mod parameter {
    pub const INTEGER: u32 = 0;
    pub const HEXADECIMAL: u32 = 1;
    pub const TEXT: u32 = 2;
    pub const TEXTS: u32 = 3;
    pub const BINARY: u32 = 4;
}

/// `NDIS_CONFIGURATION_PARAMETER`. A number is in the first half of `data`; a text is a
/// `UNICODE_STRING`, and bytes are as one.
#[repr(C)]
pub struct Parameter {
    kind: u32,
    data: UnicodeString,
}

/// An open key. What has been read of it lasts as long as it.
pub struct Configuration {
    key: u64,
    read: UnsafeCell<Vec<(Box<Parameter>, Vec<u16>)>>,
}

impl Configuration {
    fn new(key: u64) -> *mut Self {
        Box::into_raw(Box::new(Self {
            key,
            read: UnsafeCell::new(Vec::new()),
        }))
    }

    /// It keeps a value, and says where.
    unsafe fn keep(&self, kind: u32, units: Vec<u16>, size: usize) -> *mut Parameter {
        let data = UnicodeString {
            length: size as u16,
            maximum: size as u16,
            buffer: units.as_ptr().cast_mut(),
        };
        let read = &mut *self.read.get();
        read.push((Box::new(Parameter { kind, data }), units));
        read.last_mut().map_or(null_mut(), |one| &raw mut *one.0)
    }

    unsafe fn keep_number(&self, kind: u32, number: u32) -> *mut Parameter {
        let parameter = self.keep(kind, Vec::new(), 0);
        (&raw mut (*parameter).data).cast::<u32>().write(number);
        parameter
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The kind of a value, its data, and how many bytes it has.
unsafe fn query(key: u64, name: *const UnicodeString) -> Option<(u32, Vec<u16>, usize)> {
    const PARTIAL: u32 = 2;
    const HEADER: usize = 12;
    let mut needed = 0;
    let mut data = vec![0u16; 64];
    for _ in 0..2 {
        let size = data.len() * 2;
        let target = data.as_mut_ptr().cast();
        let result = ZwQueryValueKey(key, name, PARTIAL, target, size as u32, &mut needed);
        match result {
            SUCCESS => {
                let header = data.as_ptr().cast::<[u32; 3]>().read_unaligned();
                let size = header[2] as usize;
                let units = data.get(HEADER / 2..)?.to_vec();
                return Some((header[1], units, size));
            }
            BUFFER_OVERFLOW | BUFFER_TOO_SMALL => data = vec![0; needed as usize / 2 + 1],
            _ => return None,
        }
    }
    None
}

unsafe fn open_under(key: u64, name: *const UnicodeString) -> Result<u64> {
    let mut handle = 0;
    check(ZwOpenKey(
        &mut handle,
        ALL_ACCESS,
        &Attributes::new(key, name),
    ))?;
    Ok(handle)
}

/// What the `.inf` says that a setting is worth while nobody changes it.
unsafe fn query_default(key: u64, name: *const UnicodeString) -> Option<(u32, Vec<u16>, usize)> {
    let units = UnicodeString::units(name);
    let path: Vec<u16> = r"Ndi\Params\"
        .encode_utf16()
        .chain(units.iter().copied())
        .chain([0])
        .collect();
    let handle = open_under(key, &UnicodeString::of(&path)).ok()?;
    let found = query(handle, &UnicodeString::of(&wide("default")));
    ZwClose(handle);
    found
}

/// A text as a number, if it is one.
fn number_of(units: &[u16], base: u32) -> Option<u32> {
    let mut digits = units
        .iter()
        .take_while(|&&unit| unit != 0)
        .map(|&unit| char::from_u32(unit.into()).and_then(|one| one.to_digit(base)))
        .peekable();
    digits.peek()?;
    digits.try_fold(0u32, |all, digit| {
        Some(all.wrapping_mul(base).wrapping_add(digit?))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisOpenConfigurationEx(
    object: *const ConfigurationObject,
    result: *mut *mut Configuration,
) -> i32 {
    const OF_DRIVER: u32 = 2;
    let handle = (*object).handle;
    let mut key = 0;
    *result = null_mut();
    let status = if let Some(adapter) = adapter::find(handle) {
        IoOpenDeviceRegistryKey((*adapter).bus, OF_DRIVER, ALL_ACCESS, &mut key)
    } else if let Some(driver) = driver::find(handle) {
        let mut path = (*driver).path.clone();
        path.pop();
        path.extend(wide(r"\Parameters"));
        match open_under(0, &UnicodeString::of(&path)) {
            Ok(handle) => {
                key = handle;
                SUCCESS
            }
            Err(error) => error,
        }
    } else {
        INVALID_PARAMETER
    };
    if !is_good(status) {
        return status::FAILURE;
    }
    *result = Configuration::new(key);
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisCloseConfiguration(own: *mut Configuration) {
    if !own.is_null() {
        ZwClose((*own).key);
        drop(Box::from_raw(own));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisOpenConfigurationKeyByName(
    result: *mut i32,
    own: *mut Configuration,
    name: *const UnicodeString,
    target: *mut *mut Configuration,
) {
    *target = null_mut();
    *result = match open_under((*own).key, name) {
        Ok(key) => {
            *target = Configuration::new(key);
            SUCCESS
        }
        Err(_) => status::FAILURE,
    };
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisOpenConfigurationKeyByIndex(
    result: *mut i32,
    own: *mut Configuration,
    index: u32,
    name: *mut UnicodeString,
    target: *mut *mut Configuration,
) {
    /// `KeyBasicInformation`: the time, something else, the size of the name, and the name.
    const BASIC: u32 = 0;
    const NAME: usize = 16;
    let (mut data, mut needed) = ([0u32; 136], 0);
    let size = size_of_val(&data) as u32;
    let place = data.as_mut_ptr().cast();
    *target = null_mut();
    *result = status::FAILURE;
    if ZwEnumerateKey((*own).key, index, BASIC, place, size, &mut needed) != SUCCESS {
        return;
    }
    let units = data.as_ptr().cast::<u8>().add(NAME).cast::<u16>();
    let units = core::slice::from_raw_parts(units, data[3] as usize / 2).to_vec();
    let size = units.len() * 2;
    *name = (*(*own).keep(parameter::TEXT, units, size)).data;
    NdisOpenConfigurationKeyByName(result, own, name, target);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisReadConfiguration(
    result: *mut i32,
    target: *mut *mut Parameter,
    own: *mut Configuration,
    name: *const UnicodeString,
    wanted: u32,
) {
    *target = null_mut();
    *result = status::FAILURE;
    let key = (*own).key;
    let found = query(key, name).or_else(|| query_default(key, name));
    let Some((kind, units, size)) = found else {
        return;
    };
    let base = if wanted == parameter::INTEGER { 10 } else { 16 };
    let wants_number = matches!(wanted, parameter::INTEGER | parameter::HEXADECIMAL);
    *target = match kind {
        NUMBER => {
            let number = u32::from(units[0]) | u32::from(units[1]) << 16;
            (*own).keep_number(parameter::INTEGER, number)
        }
        TEXT if wants_number => match number_of(&units[..size / 2], base) {
            Some(number) => (*own).keep_number(wanted, number),
            None => return,
        },
        TEXT => {
            let length = units.iter().position(|&unit| unit == 0);
            let length = length.unwrap_or(size / 2).min(size / 2);
            (*own).keep(parameter::TEXT, units, length * 2)
        }
        TEXTS => (*own).keep(parameter::TEXTS, units, size),
        BINARY => (*own).keep(parameter::BINARY, units, size),
        _ => return,
    };
    *result = SUCCESS;
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisWriteConfiguration(
    result: *mut i32,
    own: *mut Configuration,
    name: *const UnicodeString,
    parameter: *const Parameter,
) {
    let data = (*parameter).data;
    let set = |kind, place: *const c_void, size| {
        let status = ZwSetValueKey((*own).key, name, 0, kind, place, size);
        if is_good(status) {
            SUCCESS
        } else {
            status::FAILURE
        }
    };
    *result = match (*parameter).kind {
        parameter::INTEGER | parameter::HEXADECIMAL => {
            set(NUMBER, (&raw const (*parameter).data).cast(), 4)
        }
        parameter::TEXT => {
            let text = UnicodeString::copy(&data);
            set(TEXT, text.as_ptr().cast(), text.len() as u32 * 2)
        }
        parameter::TEXTS => set(TEXTS, data.buffer.cast(), data.length.into()),
        parameter::BINARY => set(BINARY, data.buffer.cast(), data.length.into()),
        _ => NOT_SUPPORTED,
    };
}

/// The address that someone has chosen for the card: twelve hexadecimal digits, perhaps with dashes.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisReadNetworkAddress(
    result: *mut i32,
    target: *mut *mut c_void,
    length: *mut u32,
    own: *mut Configuration,
) {
    *target = null_mut();
    *length = 0;
    *result = status::FAILURE;
    let name = wide("NetworkAddress");
    let Some((TEXT, units, size)) = query((*own).key, &UnicodeString::of(&name)) else {
        return;
    };
    let digits: Option<Vec<u8>> = units[..size / 2]
        .iter()
        .take_while(|&&unit| unit != 0)
        .filter(|&&unit| unit != u16::from(b'-'))
        .map(|&unit| Some(char::from_u32(unit.into())?.to_digit(16)? as u8))
        .collect();
    let Some(digits) = digits.filter(|one| !one.is_empty() && one.len() % 2 == 0) else {
        return;
    };
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair[1])
        .collect();
    let mut units = vec![0u16; bytes.len().div_ceil(2)];
    units
        .as_mut_ptr()
        .cast::<u8>()
        .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    let kept = (*own).keep(parameter::BINARY, units, bytes.len());
    *target = (*kept).data.buffer.cast();
    *length = bytes.len() as u32;
    *result = SUCCESS;
}
