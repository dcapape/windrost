//! `directmanipulation`: moving and zooming with two fingers on a touchpad. windrost has none, so
//! whatever the program asks for is accepted and no gesture ever arrives: whoever registers is not
//! called, nor does it need to be stored.
//!
//! The objects store nothing, so there is one of each that lasts forever.

use crate::class::{done, give, keep};
use crate::object::{Table, UNKNOWN, guid};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK};

const MANAGER: u128 = 0xFBF5D3B4_70C7_4163_9322_5A6F660D6FBC;
/// `IDirectManipulationUpdateManager`.
const UPDATES: u128 = 0xB0AE62FD_BE34_46E7_9CAA_D361FACBB9CC;
const VIEWPORT: u128 = 0x28B85A3D_60A0_48BD_9BA1_5CE8D9EA3A6D;

static MANAGER_TABLE: Table<10> = Table([
    manager_query as *const (),
    keep as *const (),
    keep as *const (),
    done as *const (), // Activate
    done as *const (), // Deactivate
    done as *const (), // RegisterHitTestTarget
    process_input as *const (),
    get_update_manager as *const (),
    create_viewport as *const (),
    create_content as *const (),
]);

static UPDATES_TABLE: Table<6> = Table([
    updates_query as *const (),
    keep as *const (),
    keep as *const (),
    register_wait as *const (),
    done as *const (), // UnregisterWaitHandleCallback
    done as *const (), // Update
]);

static VIEWPORT_TABLE: Table<31> = Table([
    viewport_query as *const (),
    keep as *const (),
    keep as *const (),
    done as *const (),    // Enable
    done as *const (),    // Disable
    done as *const (),    // SetContact
    done as *const (),    // ReleaseContact
    done as *const (),    // ReleaseAllContacts
    unknown as *const (), // GetStatus
    unknown as *const (), // GetTag
    done as *const (),    // SetTag
    unknown as *const (), // GetViewportRect
    done as *const (),    // SetViewportRect
    done as *const (),    // ZoomToRect
    done as *const (),    // SetViewportTransform
    done as *const (),    // SyncDisplayTransform
    unknown as *const (), // GetPrimaryContent
    unknown as *const (), // AddContent
    unknown as *const (), // RemoveContent
    done as *const (),    // SetViewportOptions
    done as *const (),    // AddConfiguration
    done as *const (),    // RemoveConfiguration
    done as *const (),    // ActivateConfiguration
    done as *const (),    // SetManualGesture
    done as *const (),    // SetChaining
    add_event_handler as *const (),
    done as *const (), // RemoveEventHandler
    done as *const (), // SetInputMode
    done as *const (), // SetUpdateMode
    done as *const (), // Stop
    done as *const (), // Abandon
]);

static THE_MANAGER: &Table<10> = &MANAGER_TABLE;
static THE_UPDATES: &Table<6> = &UPDATES_TABLE;
static THE_VIEWPORT: &Table<31> = &VIEWPORT_TABLE;

unsafe fn query(object: u64, own: u128, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let wanted = guid(id);
        give(
            (wanted == UNKNOWN || wanted == own).then_some(object),
            target,
        )
    }
}

pub unsafe extern "system" fn manager_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(&raw const THE_MANAGER as u64, MANAGER, id, target) }
}

unsafe extern "system" fn updates_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(&raw const THE_UPDATES as u64, UPDATES, id, target) }
}

unsafe extern "system" fn viewport_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(&raw const THE_VIEWPORT as u64, VIEWPORT, id, target) }
}

/// No message is from a gesture.
unsafe extern "system" fn process_input(_: u64, _message: u64, handled: *mut i32) -> i32 {
    if handled.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *handled = 0 };
    S_OK
}

unsafe extern "system" fn get_update_manager(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { updates_query(0, id, target) }
}

unsafe extern "system" fn create_viewport(
    _: u64,
    _frames: u64,
    _window: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { viewport_query(0, id, target) }
}

unsafe extern "system" fn create_content(
    _: u64,
    _frames: u64,
    _class: u64,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Any number serves to remove it later.
unsafe fn give_cookie(cookie: *mut u32) -> i32 {
    if cookie.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *cookie = 1 };
    S_OK
}

unsafe extern "system" fn register_wait(
    _: u64,
    _handle: u64,
    _handler: u64,
    cookie: *mut u32,
) -> i32 {
    unsafe { give_cookie(cookie) }
}

unsafe extern "system" fn add_event_handler(
    _: u64,
    _window: u64,
    _handler: u64,
    cookie: *mut u32,
) -> i32 {
    unsafe { give_cookie(cookie) }
}

extern "system" fn unknown(_: u64) -> i32 {
    E_NOTIMPL
}
