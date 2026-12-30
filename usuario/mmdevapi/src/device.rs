//! The devices: `IMMDeviceEnumerator`, `IMMDeviceCollection`, `IMMDevice` and `IMMEndpoint`.

use crate::object::{Object, Table, UNKNOWN, add_reference, guid, query, release};
use crate::{
    E_INVALIDARG, E_NOINTERFACE, E_NOTFOUND, E_OUTOFMEMORY, E_POINTER, S_OK, client, give_text,
    hand_over, properties, session, stream, volume,
};
use alloc::vec::Vec;
use comun::user::Lock;

const DEVICE_ENUMERATOR: u128 = 0xA95664D2_9614_4F35_A746_DE8DB63617E6;
const COLLECTION: u128 = 0x0BD7A1BE_7A1A_44DB_8397_CC5392387B5E;
const DEVICE: u128 = 0xD666063F_1587_4E43_81F1_B948E807363F;
const ENDPOINT: u128 = 0x1BE09788_6894_4089_8586_9A2A6C265AC5;

/// Which way the sound goes: `EDataFlow`.
pub type Flow = u32;
pub const OUTPUT: Flow = 0;
pub const INPUT: Flow = 1;
const BOTH: u32 = 2;
const ACTIVE: u32 = 1;
const ALL_STATES: u32 = 0xF;

/// The two devices that there may be. On Windows the last part is different on each machine.
pub const fn identifier(flow: Flow) -> &'static str {
    match flow {
        INPUT => "{0.0.1.00000000}.{6d692d6f-7300-4c0a-9e1f-000000000002}",
        _ => "{0.0.0.00000000}.{6d692d6f-7300-4c0a-9e1f-000000000001}",
    }
}

pub fn is_there(flow: Flow) -> bool {
    let card = stream::card();
    match flow {
        INPUT => card.can_record != 0,
        _ => card.is_present != 0,
    }
}

// --- `IMMDeviceEnumerator` ---

/// Those who want to know when devices are plugged in or changed. They never are.
type Listeners = Lock<Vec<u64>>;

static ENUMERATOR_TABLE: Table<8> = Table([
    enumerator_query as *const (),
    Object::<Watchers>::add_reference as *const (),
    Object::<Watchers>::release as *const (),
    enumerator_list as *const (),
    enumerator_default as *const (),
    enumerator_find as *const (),
    enumerator_listen as *const (),
    enumerator_forget as *const (),
]);

struct Watchers(Listeners);

impl Drop for Watchers {
    fn drop(&mut self) {
        for listener in self.0.lock().drain(..) {
            // SAFETY: it is the reference that was stored.
            unsafe { release(listener) };
        }
    }
}

pub fn enumerator() -> u64 {
    Object::create(&ENUMERATOR_TABLE, Watchers(Lock::new(Vec::new())))
}

unsafe extern "system" fn enumerator_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, DEVICE_ENUMERATOR]) }
}

unsafe extern "system" fn enumerator_list(
    _this: u64,
    flow: u32,
    states: u32,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    if flow > BOTH || states == 0 || states & !ALL_STATES != 0 {
        return E_INVALIDARG;
    }
    let mut flows: Flows = [OUTPUT, INPUT].into();
    flows.retain(|&one| (flow == BOTH || flow == one) && states & ACTIVE != 0 && is_there(one));
    unsafe { *target = Object::create(&COLLECTION_TABLE, flows) };
    S_OK
}

unsafe extern "system" fn enumerator_default(
    _this: u64,
    flow: u32,
    role: u32,
    target: *mut u64,
) -> i32 {
    const LAST_ROLE: u32 = 2;
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    if flow > INPUT || role > LAST_ROLE {
        return E_INVALIDARG;
    }
    if !is_there(flow) {
        return E_NOTFOUND;
    }
    unsafe { *target = device(flow) };
    S_OK
}

/// Which of our devices has that name.
pub unsafe fn named(name: *const u16) -> Option<Flow> {
    // SAFETY: the caller guarantees it.
    [OUTPUT, INPUT]
        .into_iter()
        .find(|&flow| unsafe { is_same(name, identifier(flow)) })
}

/// Do they say the same? The case does not matter.
pub unsafe fn is_same(name: *const u16, text: &str) -> bool {
    let mut letters = text.encode_utf16().chain([0]).enumerate();
    letters.all(|(at, unit)| {
        // SAFETY: on the first difference it stops, so it does not go past the null.
        let other = unsafe { *name.add(at) };
        let lower = |unit: u16| char::from_u32(unit as u32).map(|c| c.to_ascii_lowercase());
        lower(other) == lower(unit)
    })
}

unsafe extern "system" fn enumerator_find(_this: u64, name: *const u16, target: *mut u64) -> i32 {
    if target.is_null() || name.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let Some(flow) = named(name).filter(|&flow| is_there(flow)) else {
            return E_NOTFOUND;
        };
        *target = device(flow);
    }
    S_OK
}

unsafe extern "system" fn enumerator_listen(this: u64, listener: u64) -> i32 {
    if listener == 0 {
        return E_POINTER;
    }
    unsafe {
        add_reference(listener);
        Object::<Watchers>::at(this).data.0.lock().push(listener);
    }
    S_OK
}

unsafe extern "system" fn enumerator_forget(this: u64, listener: u64) -> i32 {
    if listener == 0 {
        return E_POINTER;
    }
    let mut listeners = unsafe { Object::<Watchers>::at(this) }.data.0.lock();
    let Some(at) = listeners.iter().position(|&one| one == listener) else {
        return E_NOTFOUND;
    };
    listeners.swap_remove(at);
    drop(listeners);
    unsafe { release(listener) };
    S_OK
}

// --- `IMMDeviceCollection` ---

/// Those of a collection.
type Flows = Vec<Flow>;

static COLLECTION_TABLE: Table<5> = Table([
    collection_query as *const (),
    Object::<Flows>::add_reference as *const (),
    Object::<Flows>::release as *const (),
    collection_count as *const (),
    collection_item as *const (),
]);

unsafe extern "system" fn collection_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, COLLECTION]) }
}

unsafe extern "system" fn collection_count(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = Object::<Flows>::at(this).data.len() as u32 };
    S_OK
}

unsafe extern "system" fn collection_item(this: u64, index: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let Some(&flow) = Object::<Flows>::at(this).data.get(index as usize) else {
            return E_INVALIDARG;
        };
        *target = device(flow);
    }
    S_OK
}

// --- `IMMDevice` and `IMMEndpoint` ---

static DEVICE_TABLE: Table<7> = Table([
    device_query as *const (),
    Object::<Flow>::add_reference as *const (),
    Object::<Flow>::release as *const (),
    device_activate as *const (),
    device_properties as *const (),
    device_name as *const (),
    device_state as *const (),
]);

static ENDPOINT_TABLE: Table<4> = Table([
    device_query as *const (),
    Object::<Flow>::add_reference as *const (),
    Object::<Flow>::release as *const (),
    endpoint_flow as *const (),
]);

pub fn device(flow: Flow) -> u64 {
    Object::create(&DEVICE_TABLE, flow)
}

unsafe fn flow(this: u64) -> Flow {
    unsafe { Object::<Flow>::at(this).data }
}

/// The device is only which one it is, so each interface is an object of its own.
unsafe extern "system" fn device_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() {
            return E_POINTER;
        }
        let is_device = Object::<Flow>::is(this, &DEVICE_TABLE);
        match guid(id) {
            DEVICE if !is_device => *target = device(flow(this)),
            ENDPOINT if is_device => *target = Object::create(&ENDPOINT_TABLE, flow(this)),
            DEVICE | ENDPOINT | UNKNOWN => {
                add_reference(this);
                *target = this;
            }
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        }
    }
    S_OK
}

/// Creates what is asked of a device: a client, its volume or its programs.
/// The kernel has no volume for what is recorded, so an input has only clients.
pub unsafe fn activate(flow: Flow, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let wanted = guid(id);
        let object = if client::INTERFACES.contains(&wanted) {
            client::create(flow)
        } else if flow == INPUT {
            return E_NOINTERFACE;
        } else if volume::INTERFACES.contains(&wanted) {
            volume::create()
        } else if session::MANAGERS.contains(&wanted) {
            session::manager()
        } else {
            return E_NOINTERFACE;
        };
        hand_over(object, id, target)
    }
}

unsafe extern "system" fn device_activate(
    this: u64,
    id: *const u8,
    _context: u32,
    _parameters: u64,
    target: *mut u64,
) -> i32 {
    unsafe { activate(flow(this), id, target) }
}

unsafe extern "system" fn device_properties(this: u64, _access: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = properties::create(flow(this)) };
    S_OK
}

unsafe extern "system" fn device_name(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = give_text(identifier(flow(this)));
        if *target == 0 { E_OUTOFMEMORY } else { S_OK }
    }
}

unsafe extern "system" fn device_state(_this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = ACTIVE };
    S_OK
}

unsafe extern "system" fn endpoint_flow(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = flow(this) };
    S_OK
}
