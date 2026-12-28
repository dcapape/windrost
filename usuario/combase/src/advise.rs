//! Who wants to know that an object changes: that it is saved, closed or renamed
//! (`IOleAdviseHolder`), or that it has new data (`IDataAdviseHolder`).

use crate::medium::{Format, Medium, ReleaseStgMedium};
use crate::object::{Object, Table, add_reference, interface, method, query, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const OLE_E_NOCONNECTION: i32 = 0x8004_0004_u32 as i32;

const OLE_HOLDER: u128 = interface(0x111);
const DATA_HOLDER: u128 = interface(0x110);

/// One that wants to know, with a reference.
#[derive(Clone, Copy)]
struct Listener {
    cookie: u32,
    object: u64,
    /// What it wants and how. Only if it is for data.
    format: Format,
    how: u32,
}

/// Do not give it the data, only tell it that they have changed; give them now, and no more than
/// once.
const NO_DATA: u32 = 1;
const AT_ONCE: u32 = 2;
const ONLY_ONCE: u32 = 4;

struct Holder {
    listeners: Lock<Vec<Listener>>,
    next: AtomicU32,
}

impl Holder {
    unsafe fn add(&self, object: u64, format: Format, how: u32) -> u32 {
        let cookie = self.next.fetch_add(1, Relaxed) + 1;
        unsafe { add_reference(object) };
        self.listeners.lock().push(Listener {
            cookie,
            object,
            format,
            how,
        });
        cookie
    }

    unsafe fn remove(&self, cookie: u32) -> bool {
        let mut listeners = self.listeners.lock();
        let at = listeners.iter().position(|one| one.cookie == cookie);
        let object = at.map(|at| listeners.remove(at).object);
        // It may call the program.
        drop(listeners);
        if let Some(object) = object {
            unsafe { release(object) };
        }
        object.is_some()
    }

    /// Notifies all of them without the lock: they may be removed in the meantime.
    unsafe fn tell(&self, mut tell: impl FnMut(&Listener)) {
        let listeners = {
            let listeners = self.listeners.lock();
            for one in listeners.iter() {
                unsafe { add_reference(one.object) };
            }
            listeners.clone()
        };
        for one in listeners {
            tell(&one);
            unsafe { release(one.object) };
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        for one in self.listeners.lock().drain(..) {
            // SAFETY: it is the reference that was taken.
            unsafe { release(one.object) };
        }
    }
}

type This = Object<Holder>;

unsafe fn create<const N: usize>(table: &'static Table<N>, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let holder = Holder {
        listeners: Lock::new(Vec::new()),
        next: AtomicU32::new(0),
    };
    unsafe { *target = Object::create(table, holder) };
    S_OK
}

unsafe extern "system" fn unadvise(this: u64, cookie: u32) -> i32 {
    match unsafe { This::at(this).data.remove(cookie) } {
        true => S_OK,
        false => OLE_E_NOCONNECTION,
    }
}

unsafe extern "system" fn list(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

// --- `IOleAdviseHolder` ---

static OLE_TABLE: Table<9> = Table([
    ole_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    ole_advise as *const (),
    unadvise as *const (),
    list as *const (),
    ole_renamed as *const (),
    ole_saved as *const (),
    ole_closed as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateOleAdviseHolder(target: *mut u64) -> i32 {
    unsafe { create(&OLE_TABLE, target) }
}

unsafe extern "system" fn ole_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[OLE_HOLDER]) }
}

unsafe extern "system" fn ole_advise(this: u64, object: u64, cookie: *mut u32) -> i32 {
    if object == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *cookie = This::at(this).data.add(object, Format::new(0), 0) };
    S_OK
}

/// The functions of `IAdviseSink` do not answer anything.
type Simple = unsafe extern "system" fn(u64);

unsafe extern "system" fn ole_renamed(this: u64, name: u64) -> i32 {
    type Renamed = unsafe extern "system" fn(u64, u64);
    unsafe {
        let holder = &This::at(this).data;
        holder.tell(|one| method::<Renamed>(one.object, 5)(one.object, name));
    }
    S_OK
}

unsafe extern "system" fn ole_saved(this: u64) -> i32 {
    unsafe {
        let holder = &This::at(this).data;
        holder.tell(|one| method::<Simple>(one.object, 6)(one.object));
    }
    S_OK
}

unsafe extern "system" fn ole_closed(this: u64) -> i32 {
    unsafe {
        let holder = &This::at(this).data;
        holder.tell(|one| method::<Simple>(one.object, 7)(one.object));
    }
    S_OK
}

// --- `IDataAdviseHolder` ---

static DATA_TABLE: Table<7> = Table([
    data_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    data_advise as *const (),
    unadvise as *const (),
    list as *const (),
    data_changed as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDataAdviseHolder(target: *mut u64) -> i32 {
    unsafe { create(&DATA_TABLE, target) }
}

unsafe extern "system" fn data_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_HOLDER]) }
}

/// Gives the data to one, or only notifies it.
unsafe fn give(source: u64, one: &Listener, how: u32) {
    type GetData = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    type Changed = unsafe extern "system" fn(u64, *const Format, *const Medium);
    let mut medium = Medium::default();
    unsafe {
        if how & NO_DATA == 0
            && method::<GetData>(source, 3)(source, &one.format, &mut medium) != S_OK
        {
            return;
        }
        method::<Changed>(one.object, 3)(one.object, &one.format, &medium);
        ReleaseStgMedium(&mut medium);
    }
}

unsafe extern "system" fn data_advise(
    this: u64,
    source: u64,
    format: *const Format,
    how: u32,
    object: u64,
    cookie: *mut u32,
) -> i32 {
    if object == 0 || format.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let one = Listener {
            cookie: 0,
            object,
            format: *format,
            how,
        };
        *cookie = 0;
        if how & AT_ONCE != 0 && source != 0 {
            give(source, &one, how);
            if how & ONLY_ONCE != 0 {
                return S_OK;
            }
        }
        *cookie = This::at(this).data.add(object, *format, how);
    }
    S_OK
}

unsafe extern "system" fn data_changed(this: u64, source: u64, _reserved: u32, how: u32) -> i32 {
    unsafe {
        let holder = &This::at(this).data;
        holder.tell(|one| {
            give(source, one, how | one.how);
            if one.how & ONLY_ONCE != 0 {
                holder.remove(one.cookie);
            }
        });
    }
    S_OK
}
