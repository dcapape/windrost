//! Lo común a los objetos COM: su tabla de funciones y su cuenta de referencias.
//!
//! Lo usan `combase`, `shell32` y `comdlg32`.

use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `IID_IUnknown`, con los números en el orden en que se escriben.
pub const UNKNOWN: u128 = interface(0);

/// Los identificadores de OLE solo cambian en el primer número.
pub const fn interface(number: u32) -> u128 {
    (number as u128) << 96 | 0xC000_0000_0000_0046
}

/// `GUID` como un solo número, con sus partes en el orden en que se escriben.
pub unsafe fn guid(id: *const u8) -> u128 {
    unsafe {
        let first = id.cast::<u32>().read_unaligned() as u128;
        let second = id.add(4).cast::<u16>().read_unaligned() as u128;
        let third = id.add(6).cast::<u16>().read_unaligned() as u128;
        let rest = u64::from_be(id.add(8).cast::<u64>().read_unaligned()) as u128;
        first << 96 | second << 80 | third << 64 | rest
    }
}

/// Función número `index` de un objeto. Quien llama dice de qué tipo es.
pub unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    unsafe {
        let table = *(object as *const *const u64);
        core::mem::transmute_copy(&*table.add(index))
    }
}

pub unsafe fn add_reference(object: u64) {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 1)(object) };
}

pub unsafe fn release(object: u64) {
    if object != 0 {
        unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) };
    }
}

/// Funciones de un tipo de objeto, en el orden de su interfaz.
#[repr(transparent)]
pub struct Table<const N: usize>(pub [*const (); N]);

// SAFETY: son direcciones de funciones, que no cambian.
unsafe impl<const N: usize> Sync for Table<N> {}

/// Un objeto propio, creado con `Object::create` y borrado al soltar la última
/// referencia.
#[repr(C)]
pub struct Object<T> {
    table: *const (),
    references: AtomicU32,
    pub data: T,
}

impl<T> Object<T> {
    pub fn create<const N: usize>(table: &'static Table<N>, data: T) -> u64 {
        Box::into_raw(Box::new(Self {
            table: (&raw const *table).cast(),
            references: AtomicU32::new(1),
            data,
        })) as u64
    }

    pub unsafe fn at<'a>(this: u64) -> &'a Self {
        unsafe { &*(this as *const Self) }
    }

    /// ¿Ese objeto se hizo aquí con esa tabla?
    #[allow(dead_code)]
    pub unsafe fn is<const N: usize>(this: u64, table: &'static Table<N>) -> bool {
        this != 0
            && core::ptr::eq(
                unsafe { *(this as *const *const ()) },
                (&raw const *table).cast(),
            )
    }

    pub unsafe extern "system" fn add_reference(this: u64) -> u32 {
        unsafe { Self::at(this) }.references.fetch_add(1, Relaxed) + 1
    }

    pub unsafe extern "system" fn release(this: u64) -> u32 {
        use core::sync::atomic::Ordering::AcqRel;
        let left = unsafe { Self::at(this) }.references.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(unsafe { Box::from_raw(this as *mut Self) });
        }
        left
    }
}

/// `QueryInterface` de un objeto que solo tiene esas interfaces.
pub unsafe fn query(this: u64, id: *const u8, target: *mut u64, own: &[u128]) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    const E_POINTER: i32 = 0x8000_4003_u32 as i32;
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        let id = guid(id);
        if id != UNKNOWN && !own.contains(&id) {
            *target = 0;
            return E_NOINTERFACE;
        }
        add_reference(this);
        *target = this;
    }
    0
}
