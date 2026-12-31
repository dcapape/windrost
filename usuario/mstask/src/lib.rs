//! `mstask.dll`: the objects with which programs made scheduled tasks before Windows Vista. The
//! tasks are the same ones: those that are in the first folder and do no more than what these
//! objects can say. The others are not listed, as in Windows.
//!
//! The pages of the properties (`IProvideTaskPage`) are not there: `EditWorkItem` opens the window
//! of the tasks instead.

#![allow(non_snake_case, non_upper_case_globals)]

mod item;
mod scheduler;
mod trigger;

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER,
    S_FALSE, SYSTEMTIME,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::TaskScheduler::*;
use windows::core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR};
use windows::core::{Ref, Result, implement};

/// Those of COM stay as they are, and the others become one.
fn error(code: u32) -> Error {
    let whole = match code >> 31 {
        0 => 0x8007_0000 | code,
        _ => code,
    };
    Error::from_hresult(HRESULT(whole as i32))
}

/// Also for those that are not a failure but say something else than that all is well.
fn fail<T>(code: HRESULT) -> Result<T> {
    Err(Error::from_hresult(code))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A block that whoever receives it releases with `CoTaskMemFree`.
fn give<T: Copy>(all: &[T]) -> Result<*mut T> {
    // SAFETY: the block has room for all of them.
    unsafe {
        let block: *mut T = CoTaskMemAlloc(size_of_val(all).max(1)).cast();
        if block.is_null() {
            return fail(E_OUTOFMEMORY);
        }
        block.copy_from_nonoverlapping(all.as_ptr(), all.len());
        Ok(block)
    }
}

fn give_text(text: &str) -> Result<PWSTR> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    give(&units).map(PWSTR)
}

fn read_text(text: &PCWSTR) -> Result<String> {
    if text.is_null() {
        return fail(E_INVALIDARG);
    }
    // SAFETY: the caller guarantees that it ends in a null.
    Ok(String::from_utf16_lossy(unsafe { text.as_wide() }))
}

fn put<T>(target: *mut T, value: T) -> Result<()> {
    if target.is_null() {
        return fail(E_POINTER);
    }
    // SAFETY: the caller guarantees the target, which has nothing to release.
    unsafe { target.write(value) };
    Ok(())
}

fn system_time(date: i64) -> SYSTEMTIME {
    use ordenes::tasks::time::{DAY, parts, week_day};
    let [year, month, day, hour, minute, second] = parts(date).map(|part| part as u16);
    SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDayOfWeek: week_day(date.div_euclid(DAY)) as u16,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        wMilliseconds: 0,
    }
}

/// What `CoCreateInstance` makes: the scheduler, or a task that has no name yet.
#[implement(IClassFactory)]
struct Factory(bool);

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
        let object: IUnknown = match self.0 {
            true => ITaskScheduler::from(scheduler::Scheduler).cast()?,
            false => item::new(None, ordenes::tasks::Task::default()).cast()?,
        };
        // SAFETY: the caller guarantees the pointers.
        unsafe { object.query(id, target).ok() }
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
        let is_scheduler = match *class {
            CLSID_CTaskScheduler => true,
            CLSID_CTask => false,
            _ => return CLASS_E_CLASSNOTAVAILABLE,
        };
        IClassFactory::from(Factory(is_scheduler)).query(id, target)
    }
}

/// Nobody counts the objects that are out there.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
