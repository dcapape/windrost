//! What the lists share: finding one, which is by its number from one or by its name, and going
//! through all of them.

use crate::common::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use windows::Win32::Foundation::{S_FALSE, S_OK};
use windows::Win32::System::Ole::{IEnumVARIANT, IEnumVARIANT_Impl};

pub fn from_one(index: i32) -> Result<usize> {
    let index = usize::try_from(index)
        .ok()
        .and_then(|index| index.checked_sub(1));
    index.ok_or(Error::from_hresult(E_INVALIDARG))
}

pub fn find(index: &VARIANT, mut names: impl ExactSizeIterator<Item = String>) -> Result<usize> {
    let count = names.len();
    let found = match value(index)? {
        Value::Number(number) => Some(from_one(number)?).filter(|at| *at < count),
        Value::Text(text) => names.position(|name| name.eq_ignore_ascii_case(&text)),
        _ => None,
    };
    found.ok_or(Error::from_hresult(E_INVALIDARG))
}

#[implement(IEnumVARIANT)]
struct Enumerator {
    all: Vec<IDispatch>,
    at: AtomicUsize,
}

pub fn enumerate(all: Vec<IDispatch>) -> Result<IUnknown> {
    let own = Enumerator {
        all,
        at: AtomicUsize::new(0),
    };
    IEnumVARIANT::from(own).cast()
}

impl IEnumVARIANT_Impl for Enumerator_Impl {
    fn Next(&self, count: u32, target: *mut VARIANT, fetched: *mut u32) -> HRESULT {
        if target.is_null() {
            return E_POINTER;
        }
        let mut given = 0;
        while given < count {
            let at = self.at.fetch_add(1, Relaxed);
            let Some(one) = self.all.get(at) else {
                self.at.store(self.all.len(), Relaxed);
                break;
            };
            // SAFETY: the program gives room for as many as it asks for.
            unsafe { target.add(given as usize).write(VARIANT::from(one.clone())) };
            given += 1;
        }
        if !fetched.is_null() {
            // SAFETY: the program guarantees the pointer.
            unsafe { fetched.write(given) };
        }
        if given == count { S_OK } else { S_FALSE }
    }
    fn Skip(&self, count: u32) -> HRESULT {
        let at = self.at.load(Relaxed) + count as usize;
        self.at.store(at.min(self.all.len()), Relaxed);
        if at <= self.all.len() { S_OK } else { S_FALSE }
    }
    fn Reset(&self) -> Result<()> {
        self.at.store(0, Relaxed);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumVARIANT> {
        Ok(Enumerator {
            all: self.all.clone(),
            at: AtomicUsize::new(self.at.load(Relaxed)),
        }
        .into())
    }
}
