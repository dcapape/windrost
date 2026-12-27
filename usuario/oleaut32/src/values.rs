//! Las funciones de `propsys.dll` para sacar un número o un texto de un `PROPVARIANT`. No hay
//! propiedades con nombre: los archivos de mi-os no las tienen.

use crate::{S_OK, SysAllocString};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const TYPE_MISMATCH: i32 = 0x8002_0005_u32 as i32;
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

/// Iría en una lista de COM, que aún no están.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromBuffer(
    _data: *const u8,
    _size: u32,
    target: *mut u16,
) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub extern "system" fn PSGetPropertyKeyFromName(_name: *const u16, _key: u64) -> i32 {
    const ELEMENT_NOT_FOUND: i32 = 0x8002_802B_u32 as i32;
    ELEMENT_NOT_FOUND
}
