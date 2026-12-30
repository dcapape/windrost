//! Where each sound is and where it is heard from, as the program sees it: `IDirectSound3DBuffer`
//! and `IDirectSound3DListener`.

use crate::buffer::Buffer;
use crate::engine::Engine;
use crate::object::{Object, Table};
use crate::sounds::{Owned, Owner, owned_query};
use crate::space::{DISABLED, Ears, Place, Vector};
use crate::{E_INVALIDARG, S_OK, SILENCE, put};
use alloc::sync::Arc;

pub struct Placed(Owner, Arc<Buffer>);
pub struct Hearing(Owner, Arc<Engine>);

impl Owned for Placed {
    const ID: u128 = 0x279AFA86_4981_11CE_A521_0020AF0BE560;
    fn owner(&self) -> u64 {
        self.0.0
    }
}

impl Owned for Hearing {
    const ID: u128 = 0x279AFA84_4981_11CE_A521_0020AF0BE560;
    fn owner(&self) -> u64 {
        self.0.0
    }
}

pub fn place(owner: Owner, buffer: Arc<Buffer>) -> u64 {
    Object::create(&PLACE_TABLE, Placed(owner, buffer))
}

pub fn listener(owner: Owner, engine: Arc<Engine>) -> u64 {
    Object::create(&LISTENER_TABLE, Hearing(owner, engine))
}

fn is_deferred(apply: u32) -> bool {
    apply == 1
}

/// The functions that read a field and those that change it, if what comes is valid.
macro_rules! fields {
    ($all:ident, $change:ident;
     $($get:ident $set:ident $field:ident: $type:ty, $is_valid:expr;)*) => { $(
        unsafe extern "system" fn $get(this: u64, target: *mut $type) -> i32 {
            unsafe { put(target, $all(this).$field) }
        }

        unsafe extern "system" fn $set(this: u64, value: $type, apply: u32) -> i32 {
            let is_valid: fn(&$type) -> bool = $is_valid;
            if !is_valid(&value) {
                return E_INVALIDARG;
            }
            unsafe { $change(this, apply, |all| all.$field = value) }
        }
    )* };
}

/// The same for vectors, which come in three numbers.
macro_rules! vectors {
    ($all:ident, $change:ident; $($get:ident $set:ident $field:ident;)*) => { $(
        unsafe extern "system" fn $get(this: u64, target: *mut Vector) -> i32 {
            unsafe { put(target, $all(this).$field) }
        }

        unsafe extern "system" fn $set(this: u64, x: f32, y: f32, z: f32, apply: u32) -> i32 {
            unsafe { $change(this, apply, |all| all.$field = [x, y, z]) }
        }
    )* };
}

// --- `IDirectSound3DBuffer` ---

static PLACE_TABLE: Table<21> = Table([
    owned_query::<Placed> as *const (),
    Object::<Placed>::add_reference as *const (),
    Object::<Placed>::release as *const (),
    get_place as *const (),
    get_cone as *const (),
    get_direction as *const (),
    get_outside as *const (),
    get_most as *const (),
    get_least as *const (),
    get_mode as *const (),
    get_position as *const (),
    get_velocity as *const (),
    set_place as *const (),
    set_cone as *const (),
    set_direction as *const (),
    set_outside as *const (),
    set_most as *const (),
    set_least as *const (),
    set_mode as *const (),
    set_position as *const (),
    set_velocity as *const (),
]);

unsafe fn now(this: u64) -> Place {
    unsafe { Object::<Placed>::at(this) }
        .data
        .1
        .place
        .lock()
        .wanted
}

unsafe fn change(this: u64, apply: u32, change: impl Fn(&mut Place)) -> i32 {
    let buffer = unsafe { &Object::<Placed>::at(this).data.1 };
    buffer.place.lock().change(is_deferred(apply), change);
    S_OK
}

fields! {
    now, change;
    get_outside set_outside outside_volume: i32, |volume| (SILENCE..=0).contains(volume);
    get_most set_most most: f32, |distance| *distance > 0.0;
    get_least set_least least: f32, |distance| *distance > 0.0;
    get_mode set_mode mode: u32, |mode| *mode <= DISABLED;
}

vectors! {
    now, change;
    get_direction set_direction cone_direction;
    get_position set_position position;
    get_velocity set_velocity velocity;
}

unsafe extern "system" fn get_place(this: u64, target: *mut Place) -> i32 {
    unsafe {
        if target.is_null() || (*target).size < size_of::<Place>() as u32 {
            return E_INVALIDARG;
        }
        put(target, now(this))
    }
}

fn is_cone([inside, outside]: [u32; 2]) -> bool {
    inside <= outside && outside <= 360
}

unsafe extern "system" fn set_place(this: u64, new: *const Place, apply: u32) -> i32 {
    unsafe {
        if new.is_null() || (*new).size < size_of::<Place>() as u32 {
            return E_INVALIDARG;
        }
        let new = Place {
            size: size_of::<Place>() as u32,
            ..*new
        };
        let is_valid = is_cone(new.cone)
            && (SILENCE..=0).contains(&new.outside_volume)
            && new.least > 0.0
            && new.most > 0.0
            && new.mode <= DISABLED;
        match is_valid {
            true => change(this, apply, |all| *all = new),
            false => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn get_cone(this: u64, inside: *mut u32, outside: *mut u32) -> i32 {
    unsafe {
        let cone = now(this).cone;
        match put(inside, cone[0]) {
            S_OK => put(outside, cone[1]),
            error => error,
        }
    }
}

unsafe extern "system" fn set_cone(this: u64, inside: u32, outside: u32, apply: u32) -> i32 {
    if !is_cone([inside, outside]) {
        return E_INVALIDARG;
    }
    unsafe { change(this, apply, |all| all.cone = [inside, outside]) }
}

// --- `IDirectSound3DListener` ---

static LISTENER_TABLE: Table<18> = Table([
    owned_query::<Hearing> as *const (),
    Object::<Hearing>::add_reference as *const (),
    Object::<Hearing>::release as *const (),
    get_ears as *const (),
    get_distance as *const (),
    get_doppler as *const (),
    get_orientation as *const (),
    get_ears_position as *const (),
    get_rolloff as *const (),
    get_ears_velocity as *const (),
    set_ears as *const (),
    set_distance as *const (),
    set_doppler as *const (),
    set_orientation as *const (),
    set_ears_position as *const (),
    set_rolloff as *const (),
    set_ears_velocity as *const (),
    commit as *const (),
]);

unsafe fn ears(this: u64) -> Ears {
    unsafe { Object::<Hearing>::at(this) }
        .data
        .1
        .listener
        .lock()
        .wanted
}

unsafe fn change_ears(this: u64, apply: u32, change: impl Fn(&mut Ears)) -> i32 {
    let engine = unsafe { &Object::<Hearing>::at(this).data.1 };
    engine.listener.lock().change(is_deferred(apply), change);
    S_OK
}

fields! {
    ears, change_ears;
    get_distance set_distance distance: f32, |metres| *metres > 0.0;
    get_doppler set_doppler doppler: f32, |doppler| (0.0..=10.0).contains(doppler);
    get_rolloff set_rolloff rolloff: f32, |rolloff| (0.0..=10.0).contains(rolloff);
}

vectors! {
    ears, change_ears;
    get_ears_position set_ears_position position;
    get_ears_velocity set_ears_velocity velocity;
}

unsafe extern "system" fn get_ears(this: u64, target: *mut Ears) -> i32 {
    unsafe {
        if target.is_null() || (*target).size < size_of::<Ears>() as u32 {
            return E_INVALIDARG;
        }
        put(target, ears(this))
    }
}

unsafe extern "system" fn set_ears(this: u64, new: *const Ears, apply: u32) -> i32 {
    unsafe {
        if new.is_null() || (*new).size < size_of::<Ears>() as u32 {
            return E_INVALIDARG;
        }
        let new = Ears {
            size: size_of::<Ears>() as u32,
            ..*new
        };
        let is_valid = new.distance > 0.0
            && (0.0..=10.0).contains(&new.rolloff)
            && (0.0..=10.0).contains(&new.doppler);
        match is_valid {
            true => change_ears(this, apply, |all| *all = new),
            false => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn get_orientation(this: u64, front: *mut Vector, top: *mut Vector) -> i32 {
    unsafe {
        let ears = ears(this);
        match put(front, ears.front) {
            S_OK => put(top, ears.top),
            error => error,
        }
    }
}

unsafe extern "system" fn set_orientation(
    this: u64,
    front_x: f32,
    front_y: f32,
    front_z: f32,
    top_x: f32,
    top_y: f32,
    top_z: f32,
    apply: u32,
) -> i32 {
    unsafe {
        change_ears(this, apply, |all| {
            all.front = [front_x, front_y, front_z];
            all.top = [top_x, top_y, top_z];
        })
    }
}

/// Puts in use what had been left for later, here and in all the buffers.
unsafe extern "system" fn commit(this: u64) -> i32 {
    unsafe { &Object::<Hearing>::at(this).data.1 }.commit();
    S_OK
}
