//! `taskschd.dll`: the objects with which programs see and create scheduled tasks. `services.exe`
//! has them and runs them: this only asks for them.
//!
//! Neither calling them by name, which is what scripts do, nor the objects of before Windows Vista
//! (`mstask.dll`) are there.

#![allow(non_snake_case)]

mod common;
mod definition;
mod lists;
mod service;
mod triggers;

use common::*;
use std::ffi::c_void;
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, S_FALSE};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::core::BOOL;

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        if outer.is_some() {
            return fail(CLASS_E_NOAGGREGATION);
        }
        let service = ITaskService::from(service::Service::default());
        // SAFETY: the caller guarantees the pointers.
        unsafe { service.query(id, target).ok() }
    }
    fn LockServer(&self, _is_wanted: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
///
/// The pointers have to be valid, as COM guarantees.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    if class.is_null() || id.is_null() || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        target.write(std::ptr::null_mut());
        match *class == TaskScheduler {
            true => IClassFactory::from(Factory).query(id, target),
            false => CLASS_E_CLASSNOTAVAILABLE,
        }
    }
}

/// Nobody counts the objects that are out there.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
