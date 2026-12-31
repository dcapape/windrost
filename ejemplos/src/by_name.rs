//! Calling objects by name, as scripts do.

use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSIDFromProgID, CoCreateInstance, DISPATCH_FLAGS, DISPATCH_METHOD,
    DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{Error, GUID, HSTRING, IUnknown, PCWSTR, Result};

/// An object of which only the names are known.
#[derive(Clone)]
pub struct Named(pub IDispatch);

impl Named {
    pub fn create(name: &str) -> Result<Self> {
        // SAFETY: the name lives during the call.
        unsafe {
            let class = CLSIDFromProgID(&HSTRING::from(name))?;
            CoCreateInstance(&class, None, CLSCTX_ALL).map(Self)
        }
    }

    fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, given: &[VARIANT]) -> Result<VARIANT> {
        const NEW_VALUE: i32 = -3;
        const EXCEPTION: i32 = 0x8002_0009_u32 as i32;
        let wide = HSTRING::from(name);
        let (mut number, mut value) = (0, NEW_VALUE);
        let mut backwards: Vec<VARIANT> = given.iter().rev().cloned().collect();
        let is_put = flags == DISPATCH_PROPERTYPUT;
        let parameters = DISPPARAMS {
            rgvarg: backwards.as_mut_ptr(),
            rgdispidNamedArgs: if is_put {
                &mut value
            } else {
                std::ptr::null_mut()
            },
            cArgs: backwards.len() as u32,
            cNamedArgs: is_put as u32,
        };
        let (mut result, mut exception) = (VARIANT::default(), EXCEPINFO::default());
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            let pointer = PCWSTR(wide.as_ptr());
            self.0
                .GetIDsOfNames(&GUID::zeroed(), &pointer, 1, 0, &mut number)?;
            let done = self.0.Invoke(
                number,
                &GUID::zeroed(),
                0,
                flags,
                &parameters,
                Some(&mut result),
                Some(&mut exception),
                None,
            );
            match done {
                Err(error) if error.code().0 == EXCEPTION => {
                    Err(Error::from_hresult(windows::core::HRESULT(exception.scode)))
                }
                Err(error) => Err(error),
                Ok(()) => Ok(result),
            }
        }
    }

    /// The value of a property, or what a function gives.
    pub fn get(&self, name: &str, given: &[VARIANT]) -> Result<VARIANT> {
        let flags = DISPATCH_FLAGS(DISPATCH_METHOD.0 | DISPATCH_PROPERTYGET.0);
        self.invoke(name, flags, given)
    }

    pub fn object(&self, name: &str, given: &[VARIANT]) -> Result<Self> {
        IDispatch::try_from(&self.get(name, given)?).map(Self)
    }

    pub fn unknown(&self, name: &str) -> Result<IUnknown> {
        IUnknown::try_from(&self.get(name, &[])?)
    }

    pub fn put(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, &[value.into()])
            .map(drop)
    }
}
