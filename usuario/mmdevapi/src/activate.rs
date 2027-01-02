//! `ActivateAudioInterfaceAsync`: opening a device without waiting for it, which notifies when it
//! is done.

use crate::device::{self, Flow, INPUT, OUTPUT};
use crate::object::{Object, Table, add_reference, method, query, release};
use crate::{CloseHandle, CreateThread, E_FAIL, E_NOTFOUND, E_OUTOFMEMORY, E_POINTER, S_OK};

const OPERATION: u128 = 0x72A22D78_CDE4_431D_B8CC_843A71199B6D;
/// `DEVINTERFACE_AUDIO_RENDER`: the usual output, whichever it is.
const USUAL_OUTPUT: &str = "{E6327CAD-DCEC-4949-AE8A-991E976A79D2}";
/// `DEVINTERFACE_AUDIO_CAPTURE`: the same, for the inputs.
const USUAL_INPUT: &str = "{2EEF81BE-33FA-4800-9670-1CD474972C3F}";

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

/// The device with that name, or the usual one of that class.
unsafe fn find(name: *const u16) -> Option<Flow> {
    // SAFETY: the caller guarantees it.
    let flow = unsafe {
        if device::is_same(name, USUAL_OUTPUT) {
            Some(OUTPUT)
        } else if device::is_same(name, USUAL_INPUT) {
            Some(INPUT)
        } else {
            device::named(name)
        }
    };
    flow.filter(|&flow| device::is_there(flow))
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

comun::numbered! {
    ActivateAudioInterfaceAsync: ActivateAudioInterfaceAsync = 17;
}

unsafe extern "system" fn ActivateAudioInterfaceAsync(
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
        let mut object = 0;
        let status = match find(name) {
            Some(flow) => device::activate(flow, id, &mut object),
            None => E_NOTFOUND,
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
