//! The little that is needed of COM: objects, texts and `VARIANT`.

use std::ffi::c_void;
use std::io;
use std::mem::{ManuallyDrop, transmute_copy};
use std::ptr::{NonNull, null, null_mut};

pub type Code = i32;
/// `VARIANT_BOOL`.
pub type Flag = i16;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, how: u32) -> Code;
    fn CoCreateInstance(
        class: *const Guid,
        outer: *const c_void,
        context: u32,
        interface: *const Guid,
        object: *mut *mut c_void,
    ) -> Code;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SysStringLen(text: *const u16) -> u32;
    fn VariantClear(variant: *mut Variant) -> Code;
}

/// Why something has failed, in the words of Windows.
pub fn check(code: Code) -> Result<(), io::Error> {
    if code < 0 {
        Err(io::Error::from_raw_os_error(code))
    } else {
        Ok(())
    }
}

/// For the thread of the window, which is the only one.
pub fn start() {
    const APARTMENT: u32 = 2;
    // SAFETY: it carries no pointers.
    unsafe { CoInitializeEx(null(), APARTMENT) };
}

pub struct Object(NonNull<c_void>);

impl Object {
    pub fn create(class: &Guid, interface: &Guid) -> Result<Self, io::Error> {
        const IN_PROCESS: u32 = 1;
        let mut object = null_mut();
        // SAFETY: the pointers are valid during the call.
        check(unsafe { CoCreateInstance(class, null(), IN_PROCESS, interface, &mut object) })?;
        Self::new(object)
    }

    /// Keeps a reference that is already counted.
    pub fn new(object: *mut c_void) -> Result<Self, io::Error> {
        let object = NonNull::new(object);
        object
            .map(Self)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn pointer(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// The method that is in that place of the table.
    ///
    /// # Safety
    /// `F` is the signature of that method, with the object in front.
    pub unsafe fn method<F: Copy>(&self, place: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: an object starts with the pointer to its table.
        unsafe {
            let table = *self.pointer().cast::<*const usize>();
            transmute_copy(&*table.add(place))
        }
    }

    pub fn query(&self, interface: &Guid) -> Result<Self, io::Error> {
        type Query = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Code;
        let mut object = null_mut();
        // SAFETY: it is `IUnknown::QueryInterface`.
        check(unsafe { self.method::<Query>(0)(self.pointer(), interface, &mut object) })?;
        Self::new(object)
    }
}

type Count = unsafe extern "system" fn(*mut c_void) -> u32;

impl Clone for Object {
    fn clone(&self) -> Self {
        // SAFETY: it is `IUnknown::AddRef`.
        unsafe { self.method::<Count>(1)(self.pointer()) };
        Self(self.0)
    }
}

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: it is `IUnknown::Release`.
        unsafe { self.method::<Count>(2)(self.pointer()) };
    }
}

/// `BSTR`. Null if there is no text.
#[repr(transparent)]
pub struct Text(*mut u16);

impl Text {
    pub const NONE: Self = Self(null_mut());

    pub fn new(text: &str) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the length is that of the text.
        Self(unsafe { SysAllocStringLen(units.as_ptr(), units.len() as u32) })
    }

    pub fn raw(&self) -> *const u16 {
        self.0
    }

    pub fn read(&self) -> String {
        if self.0.is_null() {
            return String::new();
        }
        // SAFETY: it is a `BSTR`, which knows its length.
        unsafe {
            let units = std::slice::from_raw_parts(self.0, SysStringLen(self.0) as usize);
            String::from_utf16_lossy(units)
        }
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        // SAFETY: it is ours, or null.
        unsafe { SysFreeString(self.0) };
    }
}

/// `VARIANT`.
#[repr(C)]
#[derive(Default)]
pub struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: [usize; 2],
}

impl Variant {
    pub fn is_empty(&self) -> bool {
        self.kind == 0
    }

    /// The object it has, if it has one.
    pub fn object(self) -> Option<Object> {
        const UNKNOWN: u16 = 13;
        const DISPATCH: u16 = 9;
        if ![UNKNOWN, DISPATCH].contains(&self.kind) {
            return None;
        }
        // Its reference becomes ours.
        let variant = ManuallyDrop::new(self);
        Object::new(variant.value[0] as *mut c_void).ok()
    }
}

impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: it is one that has been given to us, or an empty one.
        unsafe { VariantClear(self) };
    }
}
