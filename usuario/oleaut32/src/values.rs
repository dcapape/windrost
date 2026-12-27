//! Las funciones de `propsys.dll` para sacar un número o un texto de un `PROPVARIANT`. No hay
//! propiedades con nombre: los archivos de mi-os no las tienen.

use crate::array::{SafeArrayAccessData, SafeArrayCreateVector, SafeArrayUnaccessData};
use crate::variant::{VariantInit, kind, write_array};
use crate::{E_OUTOFMEMORY, S_OK, SysAllocString, TYPE_MISMATCH};

/// `ERROR_ARITHMETIC_OVERFLOW`: no cabe.
const TOO_BIG: i32 = 0x8007_0216_u32 as i32;

/// El número que contiene. Los tipos son los de `VARENUM`.
unsafe fn number(value: *const u8) -> Result<i128, i32> {
    // SAFETY: lo garantiza quien llama; el valor va en el byte 8.
    unsafe {
        let data = value.add(8);
        Ok(match value.cast::<u16>().read() {
            // Vacío.
            0 => 0,
            2 => data.cast::<i16>().read() as i128,
            3 | 22 | 10 => data.cast::<i32>().read() as i128,
            // Verdadero es -1.
            11 => (data.cast::<i16>().read() != 0) as i128,
            16 => data.cast::<i8>().read() as i128,
            17 => data.read() as i128,
            18 => data.cast::<u16>().read() as i128,
            19 | 23 => data.cast::<u32>().read() as i128,
            20 => data.cast::<i64>().read() as i128,
            21 => data.cast::<u64>().read() as i128,
            // Los que llevan decimales, y los escritos.
            4..=8 | 30 | 31 => {
                return crate::properties::integer(value).map(i128::from);
            }
            _ => return Err(TYPE_MISMATCH),
        })
    }
}

unsafe fn convert<T: TryFrom<i128> + Default>(value: *const u8, target: *mut T) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let (answer, status) = match unsafe { number(value) }.map(T::try_from) {
        Ok(Ok(number)) => (number, S_OK),
        Ok(Err(_)) => (T::default(), TOO_BIG),
        Err(status) => (T::default(), status),
    };
    // SAFETY: igual que arriba.
    unsafe { target.write(answer) };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToUInt32(value: *const u8, target: *mut u32) -> i32 {
    unsafe { convert(value, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToUInt64(value: *const u8, target: *mut u64) -> i32 {
    unsafe { convert(value, target) }
}

macro_rules! numbers {
    ($($name:ident: $type:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(value: *const u8, target: *mut $type) -> i32 {
            unsafe { convert(value, target) }
        }
    )* };
}

numbers! {
    PropVariantToInt16: i16;
    PropVariantToUInt16: u16;
    PropVariantToInt32: i32;
    PropVariantToInt64: i64;
}

/// También se entienden los textos que dicen verdadero o falso.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToBoolean(value: *const u8, target: *mut i32) -> i32 {
    unsafe {
        let done = crate::properties::boolean(value);
        *target = done.unwrap_or(false) as i32;
        done.err().unwrap_or(S_OK)
    }
}

/// Solo copia los que ya son textos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToBSTR(value: *const u8, target: *mut *mut u16) -> i32 {
    const EMPTY: u16 = 0;
    const BSTR: u16 = 8;
    const WIDE: u16 = 31;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = core::ptr::null_mut();
        let text = match value.cast::<u16>().read() {
            EMPTY => core::ptr::null(),
            BSTR | WIDE => value.add(8).cast::<*const u16>().read(),
            _ => return TYPE_MISMATCH,
        };
        *target = SysAllocString(if text.is_null() { &0 } else { text });
        if (*target).is_null() {
            E_OUTOFMEMORY
        } else {
            S_OK
        }
    }
}

/// Una lista con esos bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromBuffer(
    data: *const u8,
    size: u32,
    target: *mut u8,
) -> i32 {
    unsafe {
        VariantInit(target);
        let array = SafeArrayCreateVector(kind::UI1, 0, size);
        let mut start = core::ptr::null_mut();
        if array.is_null() || SafeArrayAccessData(array, &mut start) != S_OK {
            return E_OUTOFMEMORY;
        }
        if size > 0 {
            start.copy_from_nonoverlapping(data, size as usize);
        }
        SafeArrayUnaccessData(array);
        write_array(target, kind::UI1, array);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn PSGetPropertyKeyFromName(_name: *const u16, _key: u64) -> i32 {
    const ELEMENT_NOT_FOUND: i32 = 0x8002_802B_u32 as i32;
    ELEMENT_NOT_FOUND
}
