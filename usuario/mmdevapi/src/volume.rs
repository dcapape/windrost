//! The volume of everything: `IAudioEndpointVolume`. The kernel multiplies the sound by a number;
//! here it becomes the decibels and the zero to one that programs handle.

use crate::object::{Object, Table, add_reference, method, query, release};
use crate::{E_FAIL, E_INVALIDARG, E_NOTFOUND, E_POINTER, S_OK, stream};
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;

const ENDPOINT_VOLUME: u128 = 0x5CDF2C82_841E_4546_9722_0CF74078229A;
pub const INTERFACES: [u128; 1] = [ENDPOINT_VOLUME];

/// In decibels. Below the quietest nothing is heard.
const QUIETEST: f32 = -65.25;
const LOUDEST: f32 = 0.0;
const DECIBEL_STEP: f32 = 0.031_25;
/// Of the volume keys: from zero to fifty.
const STEPS: u32 = 51;
const CHANNELS: u32 = 2;

static TABLE: Table<21> = Table([
    volume_query as *const (),
    Object::<()>::add_reference as *const (),
    Object::<()>::release as *const (),
    listen as *const (),
    forget as *const (),
    channels as *const (),
    set_decibels as *const (),
    set_scalar as *const (),
    get_decibels as *const (),
    get_scalar as *const (),
    set_side_decibels as *const (),
    set_side_scalar as *const (),
    get_side_decibels as *const (),
    get_side_scalar as *const (),
    set_mute as *const (),
    get_mute as *const (),
    step as *const (),
    step_up as *const (),
    step_down as *const (),
    hardware as *const (),
    range as *const (),
]);

/// Those who want to know of the changes that this program makes. Those that others make are not
/// notified of.
static LISTENERS: Lock<Vec<u64>> = Lock::new(Vec::new());

pub fn create() -> u64 {
    Object::create(&TABLE, ())
}

unsafe extern "system" fn volume_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &INTERFACES) }
}

/// The ear notices proportions: with the square, half of the control sounds more or less like
/// half.
fn to_scalar(volume: u32) -> f32 {
    libm::sqrtf(volume as f32 / sound::FULL as f32)
}

fn from_scalar(scalar: f32) -> u32 {
    let volume = (scalar * scalar * sound::FULL as f32 + 0.5) as u32;
    // The lowest of all is still not silence.
    if scalar > 0.0 { volume.max(1) } else { 0 }
}

fn to_decibels(volume: u32) -> f32 {
    match volume {
        0 => QUIETEST,
        volume => (20.0 * libm::log10f(volume as f32 / sound::FULL as f32)).max(QUIETEST),
    }
}

fn from_decibels(decibels: f32) -> u32 {
    if decibels <= QUIETEST {
        return 0;
    }
    (libm::powf(10.0, decibels / 20.0) * sound::FULL as f32 + 0.5) as u32
}

unsafe fn put<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = value };
    S_OK
}

/// `AUDIO_VOLUME_NOTIFICATION_DATA`.
#[repr(C)]
struct Notification {
    context: [u8; 16],
    is_muted: i32,
    master: f32,
    channels: u32,
    sides: [f32; CHANNELS as usize],
}

unsafe fn notify(context: *const [u8; 16]) {
    type Changed = unsafe extern "system" fn(u64, *const Notification) -> i32;
    let listeners = LISTENERS.lock().clone();
    if listeners.is_empty() {
        return;
    }
    let card = stream::card();
    let sides = card.volume.map(to_scalar);
    let notification = Notification {
        // SAFETY: the caller guarantees it.
        context: unsafe { context.as_ref() }.copied().unwrap_or_default(),
        is_muted: card.is_muted as i32,
        master: sides[0].max(sides[1]),
        channels: CHANNELS,
        sides,
    };
    for &listener in &listeners {
        // SAFETY: they are references stored in `listen`.
        unsafe { add_reference(listener) };
    }
    for listener in listeners {
        // SAFETY: as above, and this one is ours.
        unsafe {
            let changed: Changed = method(listener, 3);
            changed(listener, &notification);
            release(listener);
        }
    }
}

unsafe fn change(action: u32, value: u64, context: *const [u8; 16]) -> i32 {
    if !stream::set_card(action, value) {
        return E_FAIL;
    }
    unsafe { notify(context) };
    S_OK
}

unsafe fn set_sides([left, right]: [u32; 2], context: *const [u8; 16]) -> i32 {
    let value = left as u64 | (right as u64) << 32;
    unsafe { change(sound::VOLUME, value, context) }
}

/// Changes both sides, keeping the difference between them.
unsafe fn set_both(volume: u32, context: *const [u8; 16]) -> i32 {
    let before = stream::card().volume;
    let loudest = before[0].max(before[1]);
    let sides = before.map(|side| match loudest {
        0 => volume,
        _ => (side as u64 * volume as u64 / loudest as u64) as u32,
    });
    unsafe { set_sides(sides, context) }
}

fn both() -> u32 {
    let sides = stream::card().volume;
    sides[0].max(sides[1])
}

unsafe extern "system" fn listen(_this: u64, listener: u64) -> i32 {
    if listener == 0 {
        return E_POINTER;
    }
    unsafe { add_reference(listener) };
    LISTENERS.lock().push(listener);
    S_OK
}

unsafe extern "system" fn forget(_this: u64, listener: u64) -> i32 {
    if listener == 0 {
        return E_POINTER;
    }
    let mut listeners = LISTENERS.lock();
    let Some(at) = listeners.iter().position(|&one| one == listener) else {
        return E_NOTFOUND;
    };
    listeners.swap_remove(at);
    drop(listeners);
    unsafe { release(listener) };
    S_OK
}

unsafe extern "system" fn channels(_this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, CHANNELS) }
}

type Context = *const [u8; 16];

unsafe extern "system" fn set_decibels(_this: u64, level: f32, context: Context) -> i32 {
    if !(QUIETEST..=LOUDEST).contains(&level) {
        return E_INVALIDARG;
    }
    unsafe { set_both(from_decibels(level), context) }
}

unsafe extern "system" fn set_scalar(_this: u64, level: f32, context: Context) -> i32 {
    if !(0.0..=1.0).contains(&level) {
        return E_INVALIDARG;
    }
    unsafe { set_both(from_scalar(level), context) }
}

unsafe extern "system" fn get_decibels(_this: u64, target: *mut f32) -> i32 {
    unsafe { put(target, to_decibels(both())) }
}

unsafe extern "system" fn get_scalar(_this: u64, target: *mut f32) -> i32 {
    unsafe { put(target, to_scalar(both())) }
}

unsafe fn set_side(side: u32, volume: u32, context: Context) -> i32 {
    let mut sides = stream::card().volume;
    match sides.get_mut(side as usize) {
        Some(side) => *side = volume,
        None => return E_INVALIDARG,
    }
    unsafe { set_sides(sides, context) }
}

unsafe extern "system" fn set_side_decibels(
    _this: u64,
    side: u32,
    level: f32,
    context: Context,
) -> i32 {
    if !(QUIETEST..=LOUDEST).contains(&level) {
        return E_INVALIDARG;
    }
    unsafe { set_side(side, from_decibels(level), context) }
}

unsafe extern "system" fn set_side_scalar(
    _this: u64,
    side: u32,
    level: f32,
    context: Context,
) -> i32 {
    if !(0.0..=1.0).contains(&level) {
        return E_INVALIDARG;
    }
    unsafe { set_side(side, from_scalar(level), context) }
}

unsafe fn get_side(side: u32, target: *mut f32, convert: fn(u32) -> f32) -> i32 {
    match stream::card().volume.get(side as usize) {
        Some(&volume) => unsafe { put(target, convert(volume)) },
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn get_side_decibels(_this: u64, side: u32, target: *mut f32) -> i32 {
    unsafe { get_side(side, target, to_decibels) }
}

unsafe extern "system" fn get_side_scalar(_this: u64, side: u32, target: *mut f32) -> i32 {
    unsafe { get_side(side, target, to_scalar) }
}

/// It answers `S_FALSE` if it already was.
unsafe extern "system" fn set_mute(_this: u64, is_muted: i32, context: Context) -> i32 {
    let is_muted = (is_muted != 0) as u32;
    if stream::card().is_muted == is_muted {
        return crate::S_FALSE;
    }
    unsafe { change(sound::MUTE, is_muted as u64, context) }
}

unsafe extern "system" fn get_mute(_this: u64, target: *mut i32) -> i32 {
    unsafe { put(target, stream::card().is_muted as i32) }
}

fn current_step() -> u32 {
    (to_scalar(both()) * (STEPS - 1) as f32 + 0.5) as u32
}

unsafe extern "system" fn step(_this: u64, current: *mut u32, count: *mut u32) -> i32 {
    unsafe {
        match put(current, current_step()) {
            S_OK => put(count, STEPS),
            error => error,
        }
    }
}

unsafe fn go_to(step: u32, context: Context) -> i32 {
    let scalar = step.min(STEPS - 1) as f32 / (STEPS - 1) as f32;
    unsafe { set_both(from_scalar(scalar), context) }
}

unsafe extern "system" fn step_up(_this: u64, context: Context) -> i32 {
    unsafe { go_to(current_step() + 1, context) }
}

unsafe extern "system" fn step_down(_this: u64, context: Context) -> i32 {
    unsafe { go_to(current_step().saturating_sub(1), context) }
}

/// What the card does by itself: nothing, the mixer does it all.
unsafe extern "system" fn hardware(_this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, 0) }
}

unsafe extern "system" fn range(
    _this: u64,
    least: *mut f32,
    most: *mut f32,
    step: *mut f32,
) -> i32 {
    if least.is_null() || most.is_null() || step.is_null() {
        return E_POINTER;
    }
    unsafe {
        *least = QUIETEST;
        *most = LOUDEST;
        *step = DECIBEL_STEP;
    }
    S_OK
}
