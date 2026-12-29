//! What COM objects have in common: their function table and their reference count.
//!
//! `combase`, `shell32` and `comdlg32` use it.

use alloc::boxed::Box;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// `IID_IUnknown`, with the numbers in the order in which they are written.
pub const UNKNOWN: u128 = interface(0);

/// OLE identifiers only differ in the first number.
pub const fn interface(number: u32) -> u128 {
    (number as u128) << 96 | 0xC000_0000_0000_0046
}

/// `GUID` as a single number, with its parts in the order in which they are written.
pub unsafe fn guid(id: *const u8) -> u128 {
    unsafe {
        let first = id.cast::<u32>().read_unaligned() as u128;
        let second = id.add(4).cast::<u16>().read_unaligned() as u128;
        let third = id.add(6).cast::<u16>().read_unaligned() as u128;
        let rest = u64::from_be(id.add(8).cast::<u64>().read_unaligned()) as u128;
        first << 96 | second << 80 | third << 64 | rest
    }
}

/// Function number `index` of an object. The caller says what type it is.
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

#[allow(dead_code)]
pub unsafe fn release(object: u64) {
    if object != 0 {
        unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) };
    }
}

/// Functions of a type of object, in the order of its interface.
#[repr(transparent)]
pub struct Table<const N: usize>(pub [*const (); N]);

// SAFETY: they are addresses of functions, which do not change.
unsafe impl<const N: usize> Sync for Table<N> {}

/// An object of our own, created with `Object::create` and deleted when the last reference is
/// released.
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

    /// Was that object made here with that table?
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

/// `QueryInterface` of an object that only has those interfaces.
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
