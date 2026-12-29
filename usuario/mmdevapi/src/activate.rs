//! `ActivateAudioInterfaceAsync`: opening a device without waiting for it, which notifies when it
//! is done.

use crate::object::{Object, Table, add_reference, method, query, release};
use crate::{
    CloseHandle, CreateThread, E_FAIL, E_NOTFOUND, E_OUTOFMEMORY, E_POINTER, S_OK, device, stream,
};

const OPERATION: u128 = 0x72A22D78_CDE4_431D_B8CC_843A71199B6D;
/// `DEVINTERFACE_AUDIO_RENDER`: the usual output, whichever it is.
const USUAL_OUTPUT: &str = "{E6327CAD-DCEC-4949-AE8A-991E976A79D2}";

/// What came out, and who has to be told.
struct Operation {
    status: i32,
    object: u64,
    listener: u64,
}

impl Drop for Operation {
    fn drop(&mut self) {
        // SAFETY: both are references of ours.
        unsafe {
            release(self.object);
            release(self.listener);
        }
    }
}

static TABLE: Table<4> = Table([
    operation_query as *const (),
    Object::<Operation>::add_reference as *const (),
    Object::<Operation>::release as *const (),
    result as *const (),
]);

unsafe extern "system" fn operation_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[OPERATION]) }
}

unsafe extern "system" fn result(this: u64, status: *mut i32, target: *mut u64) -> i32 {
    if status.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        let operation = &Object::<Operation>::at(this).data;
        *status = operation.status;
        *target = operation.object;
        if operation.object != 0 {
            add_reference(operation.object);
        }
    }
    S_OK
}

/// Is that text the class of the outputs? The case does not matter.
unsafe fn is_usual(name: *const u16) -> bool {
    let mut letters = USUAL_OUTPUT.bytes().chain([0]).enumerate();
    letters.all(|(at, byte)| {
        // SAFETY: on the first difference it stops, so it does not go past the null.
        let other = unsafe { *name.add(at) };
        u8::try_from(other).is_ok_and(|other| other.eq_ignore_ascii_case(&byte))
    })
}

unsafe extern "system" fn tell(operation: u64) -> u32 {
    type Completed = unsafe extern "system" fn(u64, u64) -> i32;
    // SAFETY: whoever creates the thread gives it a reference.
    unsafe {
        let listener = Object::<Operation>::at(operation).data.listener;
        let completed: Completed = method(listener, 3);
        completed(listener, operation);
        release(operation);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ActivateAudioInterfaceAsync(
    name: *const u16,
    id: *const u8,
    _parameters: u64,
    listener: u64,
    target: *mut u64,
) -> i32 {
    if name.is_null() || id.is_null() || listener == 0 || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees the pointers and the object.
    unsafe {
        *target = 0;
        let is_there = stream::card().is_present != 0;
        let mut object = 0;
        let status = match is_there && (device::is_ours(name) || is_usual(name)) {
            true => device::activate(id, &mut object),
            false => E_NOTFOUND,
        };
        add_reference(listener);
        let operation = Object::create(
            &TABLE,
            Operation {
                status,
                object,
                listener,
            },
        );
        if operation == 0 {
            return E_OUTOFMEMORY;
        }
        add_reference(operation);
        let thread = CreateThread(0, 0, tell, operation, 0, core::ptr::null_mut());
        if thread == 0 {
            release(operation);
            release(operation);
            return E_FAIL;
        }
        CloseHandle(thread);
        *target = operation;
    }
    S_OK
}
