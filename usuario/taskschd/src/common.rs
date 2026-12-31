//! What the objects share: errors, texts, dates and what a program puts in a variant.

pub use ordenes::tasks::time::{parse_date, parse_span, write_date, write_span};
pub use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
pub use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, VARIANT_BOOL};
pub use windows::Win32::System::Com::{
    DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, IDispatch, IDispatch_Impl, ITypeInfo,
};
pub use windows::Win32::System::TaskScheduler::*;
pub use windows::Win32::System::Variant::VARIANT;
pub use windows::core::{
    BSTR, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement,
};

use ordenes::manager::Answer;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::{
    VT_ARRAY, VT_BSTR, VT_BYREF, VT_EMPTY, VT_ERROR, VT_I2, VT_I4, VT_NULL, VT_UI4, VT_VARIANT,
};

/// Those of COM stay as they are, and the others become one.
pub fn error(code: u32) -> Error {
    let whole = if code >> 31 != 0 {
        code
    } else {
        0x8007_0000 | code
    };
    Error::from_hresult(HRESULT(whole as i32))
}

pub fn fail<T>(code: HRESULT) -> Result<T> {
    Err(Error::from_hresult(code))
}

pub fn answer<T>(answer: Answer<T>) -> Result<T> {
    answer.map_err(error)
}

pub const NOT_SUPPORTED: u32 = 50;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Leaves the value where the program says.
pub fn put<T>(target: *mut T, value: T) -> Result<()> {
    if target.is_null() {
        return fail(E_POINTER);
    }
    // SAFETY: the caller guarantees the target, which has nothing to release.
    unsafe { target.write(value) };
    Ok(())
}

pub fn put_text(target: *mut BSTR, text: &str) -> Result<()> {
    put(target, BSTR::from(text))
}

pub fn put_flag(target: *mut VARIANT_BOOL, flag: bool) -> Result<()> {
    put(target, VARIANT_BOOL::from(flag))
}

/// A date or a span of time, which may be empty.
pub fn read_with<T>(text: &BSTR, read: impl Fn(&str) -> Option<T>) -> Result<Option<T>> {
    let text = text.to_string();
    match text.is_empty() {
        true => Ok(None),
        false => read(&text)
            .map(Some)
            .ok_or(Error::from_hresult(E_INVALIDARG)),
    }
}

pub fn read_span(text: &BSTR) -> Result<Option<i64>> {
    read_with(text, parse_span)
}

/// The dates of COM, which are days since the end of 1899.
pub fn ole_date(date: Option<i64>) -> f64 {
    date.map_or(0.0, |date| date as f64 / 86400.0 + 25569.0)
}

/// What a program puts in a variant.
#[derive(Debug, PartialEq)]
pub enum Value {
    Nothing,
    Number(i32),
    Text(String),
    List(Vec<String>),
}

fn read(variant: &VARIANT) -> Result<Value> {
    // SAFETY: the type says which of the fields it has, and the program guarantees its pointers.
    unsafe {
        let inside = &variant.Anonymous.Anonymous;
        let (kind, data) = (inside.vt, &inside.Anonymous);
        Ok(match kind {
            VT_EMPTY | VT_NULL | VT_ERROR => Value::Nothing,
            VT_BSTR => Value::Text(data.bstrVal.to_string()),
            VT_I2 => Value::Number(data.iVal as i32),
            VT_I4 | VT_UI4 => Value::Number(data.lVal),
            _ if kind.0 == VT_VARIANT.0 | VT_BYREF.0 && !data.pvarVal.is_null() => {
                return read(&*data.pvarVal);
            }
            _ if kind.0 == VT_BSTR.0 | VT_BYREF.0 && !data.pbstrVal.is_null() => {
                Value::Text((*data.pbstrVal).to_string())
            }
            _ if kind.0 == VT_ARRAY.0 | VT_BSTR.0 && !data.parray.is_null() => {
                Value::List(list(data.parray, |array, at| {
                    let mut text = BSTR::new();
                    SafeArrayGetElement(array, &at, (&raw mut text).cast())?;
                    Ok(text.to_string())
                })?)
            }
            _ if kind.0 == VT_ARRAY.0 | VT_VARIANT.0 && !data.parray.is_null() => {
                Value::List(list(data.parray, |array, at| {
                    let mut one = VARIANT::default();
                    SafeArrayGetElement(array, &at, (&raw mut one).cast())?;
                    match read(&one)? {
                        Value::Text(text) => Ok(text),
                        Value::Number(number) => Ok(number.to_string()),
                        _ => fail(E_INVALIDARG),
                    }
                })?)
            }
            _ => return fail(E_INVALIDARG),
        })
    }
}

unsafe fn list(
    array: *const SAFEARRAY,
    read: impl Fn(*const SAFEARRAY, i32) -> Result<String>,
) -> Result<Vec<String>> {
    // SAFETY: the caller guarantees the array.
    let (first, last) = unsafe { (SafeArrayGetLBound(array, 1)?, SafeArrayGetUBound(array, 1)?) };
    (first..=last).map(|at| read(array, at)).collect()
}

/// What arrives in a call is still of whoever calls, which releases it. But the functions that the
/// `windows` crate leaves in front of ours release it too when they end, so nothing is left in the
/// copy that they have. Every variant of a call has to go through here once.
pub fn leave(variant: &VARIANT) {
    // SAFETY: it is the copy of this call, which nobody else looks at. All its types are plain when
    // it is all zeros, and the write is volatile so that it is always done.
    unsafe {
        (&raw const *variant)
            .cast_mut()
            .cast::<[u64; 3]>()
            .write_volatile([0; 3])
    };
}

/// What there is in a variant of a call.
pub fn value(variant: &VARIANT) -> Result<Value> {
    let found = read(variant);
    leave(variant);
    found
}

/// The text of a variant of a call, empty if there is nothing in it.
pub fn text_of(variant: &VARIANT) -> Result<String> {
    match value(variant)? {
        Value::Nothing => Ok(String::new()),
        Value::Text(text) => Ok(text),
        _ => fail(E_INVALIDARG),
    }
}

/// Calling by name, with the members that each one has.
macro_rules! dispatch {
    ($($name:ty => $interface:ty: [$($members:ident)*];)*) => {$(
        impl $name {
            const MEMBERS: $crate::names::Members = &[$(&$crate::names::$members),*];
        }

        impl IDispatch_Impl for $name {
            fn GetTypeInfoCount(&self) -> Result<u32> {
                Ok(0)
            }
            fn GetTypeInfo(&self, _which: u32, _language: u32) -> Result<ITypeInfo> {
                fail(E_NOTIMPL)
            }
            fn GetIDsOfNames(
                &self,
                _id: *const GUID,
                names: *const PCWSTR,
                count: u32,
                _language: u32,
                ids: *mut i32,
            ) -> Result<()> {
                // SAFETY: the caller guarantees the pointers.
                unsafe { $crate::names::numbers(Self::MEMBERS, names, count, ids) }
            }
            fn Invoke(
                &self,
                member: i32,
                _id: *const GUID,
                _language: u32,
                flags: DISPATCH_FLAGS,
                parameters: *const DISPPARAMS,
                result: *mut VARIANT,
                exception: *mut EXCEPINFO,
                _argument: *mut u32,
            ) -> Result<()> {
                use windows_core::ComObjectInterface;
                let own: windows_core::InterfaceRef<$interface> = self.as_interface_ref();
                // SAFETY: the members are those of the interface, and the caller guarantees the rest.
                unsafe {
                    let done = $crate::names::invoke(
                        own.as_raw(), Self::MEMBERS, member, flags, parameters, result,
                    );
                    $crate::names::explain(done, exception)
                }
            }
        }
    )*};
}
pub(crate) use dispatch;
