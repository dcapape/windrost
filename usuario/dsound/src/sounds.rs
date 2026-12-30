//! The buffers as the program sees them: `IDirectSoundBuffer`, `IDirectSoundBuffer8` and
//! `IDirectSoundNotify`.

use crate::buffer::{Buffer, Mark, ON_STOP, flag};
use crate::convert::Format;
use crate::device::copy_format;
use crate::engine::Engine;
use crate::object::{Object, Table, UNKNOWN, add_reference, guid};
use crate::{
    ALREADY_INITIALIZED, BAD_FORMAT, E_INVALIDARG, E_NOINTERFACE, E_POINTER, INVALID_CALL,
    NEEDS_PRIORITY, NO_EFFECTS, NOT_A_CONTROL, NOT_FOUND, S_OK, SILENCE, put, spatial,
};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const BUFFER: u128 = 0x279AFA85_4981_11CE_A521_0020AF0BE560;
const BUFFER_8: u128 = 0x6825A449_7524_4D82_920F_50E36AB3AB1E;
const NOTIFY: u128 = 0xB0210783_89CD_11D0_AF08_00A0C925CD16;
const PLACE: u128 = 0x279AFA86_4981_11CE_A521_0020AF0BE560;
const LISTENER: u128 = 0x279AFA84_4981_11CE_A521_0020AF0BE560;

const RATES: core::ops::RangeInclusive<u32> = 100..=200_000;

/// The buffer that everything is mixed in. Its format is kept, but it is always that of the kernel.
struct Primary {
    flags: u32,
    is_playing: AtomicBool,
}

static PRIMARY_FORMAT: Lock<Vec<u8>> = Lock::new(Vec::new());
/// Of two channels with 16 bits, at 48 000 frames per second.
const USUAL_FORMAT: [u8; 18] = [
    1, 0, 2, 0, 0x80, 0xBB, 0, 0, 0, 0xEE, 2, 0, 4, 0, 16, 0, 0, 0,
];

enum Kind {
    Primary(Primary),
    Normal(Arc<Buffer>),
}

struct Sound {
    engine: Arc<Engine>,
    kind: Kind,
}

impl Drop for Sound {
    fn drop(&mut self) {
        // Those that share the buffer, such as its place, do not keep it playing.
        if let Kind::Normal(buffer) = &self.kind {
            buffer.stop(&self.engine);
        }
    }
}

type This = Object<Sound>;

static TABLE: Table<24> = Table([
    sound_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    capabilities as *const (),
    position as *const (),
    format as *const (),
    volume as *const (),
    pan as *const (),
    frequency as *const (),
    status as *const (),
    initialize as *const (),
    lock as *const (),
    play as *const (),
    set_position as *const (),
    set_format as *const (),
    set_volume as *const (),
    set_pan as *const (),
    set_frequency as *const (),
    stop as *const (),
    unlock as *const (),
    restore as *const (),
    set_effects as *const (),
    acquire as *const (),
    find_effect as *const (),
]);

pub fn create(engine: Arc<Engine>, buffer: Arc<Buffer>) -> u64 {
    if buffer.flags & flag::HAS_PLACE != 0 {
        engine.add_placed(&buffer);
    }
    let kind = Kind::Normal(buffer);
    Object::create(&TABLE, Sound { engine, kind })
}

pub fn primary(engine: Arc<Engine>, flags: u32) -> u64 {
    let kind = Kind::Primary(Primary {
        flags,
        is_playing: AtomicBool::new(false),
    });
    Object::create(&TABLE, Sound { engine, kind })
}

/// The one inside an object of the program's, if it is ours and not the primary one.
pub unsafe fn buffer(object: u64) -> Option<Arc<Buffer>> {
    unsafe {
        match &This::is(object, &TABLE)
            .then(|| This::at(object))?
            .data
            .kind
        {
            Kind::Normal(buffer) => Some(buffer.clone()),
            Kind::Primary(_) => None,
        }
    }
}

unsafe fn sound<'a>(this: u64) -> &'a Sound {
    &unsafe { This::at(this) }.data
}

impl Sound {
    fn flags(&self) -> u32 {
        match &self.kind {
            Kind::Primary(primary) => primary.flags,
            Kind::Normal(buffer) => buffer.flags,
        }
    }

    fn has(&self, control: u32) -> bool {
        self.flags() & control != 0
    }
}

unsafe extern "system" fn sound_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let sound = sound(this);
        *target = match (guid(id), &sound.kind) {
            (UNKNOWN | BUFFER, _) | (BUFFER_8, Kind::Normal(_)) => {
                add_reference(this);
                this
            }
            (NOTIFY, Kind::Normal(buffer)) if sound.has(flag::HAS_NOTICES) => {
                add_reference(this);
                let owner = Owner(this);
                Object::create(&NOTIFY_TABLE, (owner, buffer.clone()))
            }
            (PLACE, Kind::Normal(buffer)) if sound.has(flag::HAS_PLACE) => {
                add_reference(this);
                spatial::place(Owner(this), buffer.clone())
            }
            (LISTENER, Kind::Primary(_)) if sound.has(flag::HAS_PLACE) => {
                add_reference(this);
                spatial::listener(Owner(this), sound.engine.clone())
            }
            _ => return E_NOINTERFACE,
        };
    }
    S_OK
}

/// The buffer that another interface belongs to: while there is one of them, it is alive.
pub struct Owner(pub u64);

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: it is the reference that was added on creating it.
        unsafe { crate::object::release(self.0) };
    }
}

/// `DSBCAPS`.
unsafe extern "system" fn capabilities(this: u64, target: *mut [u32; 5]) -> i32 {
    const SIZE: u32 = 20;
    unsafe {
        if target.is_null() || (*target)[0] < SIZE {
            return E_INVALIDARG;
        }
        let sound = sound(this);
        let size = match &sound.kind {
            Kind::Primary(_) => 32_768,
            Kind::Normal(buffer) => buffer.memory.size as u32,
        };
        *target = [SIZE, sound.flags(), size, 0, 0];
    }
    S_OK
}

unsafe extern "system" fn position(this: u64, heard: *mut u32, writable: *mut u32) -> i32 {
    unsafe {
        let sound = sound(this);
        let cursors = match &sound.kind {
            Kind::Primary(_) => return NEEDS_PRIORITY,
            Kind::Normal(buffer) => buffer.cursors(&sound.engine),
        };
        for (target, cursor) in [heard, writable].into_iter().zip(cursors) {
            if !target.is_null() {
                *target = cursor;
            }
        }
    }
    S_OK
}

/// With no target, it only says how much it takes up.
unsafe extern "system" fn format(this: u64, target: *mut u8, room: u32, size: *mut u32) -> i32 {
    if target.is_null() && size.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let bytes = match &sound(this).kind {
            Kind::Normal(buffer) => buffer.description.clone(),
            Kind::Primary(_) => match PRIMARY_FORMAT.lock().clone() {
                set if set.is_empty() => USUAL_FORMAT.to_vec(),
                set => set,
            },
        };
        let mut count = bytes.len();
        if !target.is_null() {
            count = count.min(room as usize);
            target.copy_from_nonoverlapping(bytes.as_ptr(), count);
        }
        if !size.is_null() {
            *size = count as u32;
        }
    }
    S_OK
}

unsafe extern "system" fn volume(this: u64, target: *mut i32) -> i32 {
    let sound = unsafe { sound(this) };
    if !sound.has(flag::HAS_VOLUME) {
        return NOT_A_CONTROL;
    }
    let volume = match &sound.kind {
        Kind::Primary(_) => sound.engine.volume.load(Relaxed),
        Kind::Normal(buffer) => buffer.volume(),
    };
    unsafe { put(target, volume) }
}

unsafe extern "system" fn set_volume(this: u64, volume: i32) -> i32 {
    let sound = unsafe { sound(this) };
    if !sound.has(flag::HAS_VOLUME) {
        return NOT_A_CONTROL;
    }
    if !(SILENCE..=0).contains(&volume) {
        return E_INVALIDARG;
    }
    match &sound.kind {
        Kind::Primary(_) => sound.engine.volume.store(volume, Relaxed),
        Kind::Normal(buffer) => buffer.set_volume(volume),
    }
    S_OK
}

unsafe extern "system" fn pan(this: u64, target: *mut i32) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Normal(buffer) if buffer.flags & flag::HAS_PAN != 0 => unsafe {
            put(target, buffer.pan())
        },
        _ => NOT_A_CONTROL,
    }
}

unsafe extern "system" fn set_pan(this: u64, pan: i32) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Normal(buffer) if buffer.flags & flag::HAS_PAN != 0 => {
            if !(SILENCE..=-SILENCE).contains(&pan) {
                return E_INVALIDARG;
            }
            buffer.set_pan(pan);
            S_OK
        }
        _ => NOT_A_CONTROL,
    }
}

unsafe extern "system" fn frequency(this: u64, target: *mut u32) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Normal(buffer) => unsafe { put(target, buffer.rate()) },
        Kind::Primary(_) => NOT_A_CONTROL,
    }
}

unsafe extern "system" fn set_frequency(this: u64, rate: u32) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Normal(buffer) if buffer.flags & flag::HAS_FREQUENCY != 0 => {
            if rate != 0 && !RATES.contains(&rate) {
                return E_INVALIDARG;
            }
            buffer.set_rate(rate);
            S_OK
        }
        _ => NOT_A_CONTROL,
    }
}

unsafe extern "system" fn status(this: u64, target: *mut u32) -> i32 {
    const PLAYING: u32 = 1;
    const LOOPING: u32 = 4;
    let sound = unsafe { sound(this) };
    let (is_playing, is_looping) = match &sound.kind {
        Kind::Primary(primary) => {
            let is_playing = primary.is_playing.load(Relaxed);
            (is_playing, is_playing)
        }
        Kind::Normal(buffer) => buffer.status(&sound.engine),
    };
    let status = is_playing as u32 * PLAYING | is_looping as u32 * LOOPING;
    unsafe { put(target, status) }
}

extern "system" fn initialize(_this: u64, _device: u64, _description: u64) -> i32 {
    ALREADY_INITIALIZED
}

unsafe extern "system" fn lock(
    this: u64,
    offset: u32,
    bytes: u32,
    first: *mut u64,
    first_size: *mut u32,
    second: *mut u64,
    second_size: *mut u32,
    how: u32,
) -> i32 {
    const FROM_CURSOR: u32 = 1;
    const EVERYTHING: u32 = 2;
    if first.is_null() || first_size.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *first = 0;
        *first_size = 0;
        if !second.is_null() {
            *second = 0;
        }
        if !second_size.is_null() {
            *second_size = 0;
        }
        let sound = sound(this);
        let Kind::Normal(buffer) = &sound.kind else {
            return NEEDS_PRIORITY;
        };
        let size = buffer.memory.size;
        let offset = match how & FROM_CURSOR {
            0 => offset,
            _ => buffer.cursors(&sound.engine)[1],
        } as usize;
        let bytes = match how & EVERYTHING {
            0 => bytes as usize,
            _ => size,
        };
        if offset >= size || bytes > size || bytes == 0 {
            return E_INVALIDARG;
        }
        // What does not fit before the end goes on at the start.
        let count = bytes.min(size - offset);
        *first = buffer.memory.at(offset) as u64;
        *first_size = count as u32;
        if bytes > count && !second.is_null() && !second_size.is_null() {
            *second = buffer.memory.at(0) as u64;
            *second_size = (bytes - count) as u32;
        }
    }
    S_OK
}

/// What was written is already in its place.
unsafe extern "system" fn unlock(
    this: u64,
    first: u64,
    _first_size: u32,
    _second: u64,
    _second_size: u32,
) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Primary(_) => NEEDS_PRIORITY,
        Kind::Normal(_) if first == 0 => E_INVALIDARG,
        Kind::Normal(_) => S_OK,
    }
}

unsafe extern "system" fn play(this: u64, reserved: u32, _priority: u32, flags: u32) -> i32 {
    const LOOPING: u32 = 1;
    if reserved != 0 {
        return E_INVALIDARG;
    }
    let sound = unsafe { sound(this) };
    match &sound.kind {
        Kind::Primary(_) if flags & LOOPING == 0 => return E_INVALIDARG,
        Kind::Primary(primary) => primary.is_playing.store(true, Relaxed),
        Kind::Normal(buffer) => buffer.start(&sound.engine, flags & LOOPING != 0),
    }
    S_OK
}

unsafe extern "system" fn stop(this: u64) -> i32 {
    let sound = unsafe { sound(this) };
    match &sound.kind {
        Kind::Primary(primary) => primary.is_playing.store(false, Relaxed),
        Kind::Normal(buffer) => buffer.stop(&sound.engine),
    }
    S_OK
}

unsafe extern "system" fn set_position(this: u64, offset: u32) -> i32 {
    match &unsafe { sound(this) }.kind {
        Kind::Primary(_) => INVALID_CALL,
        Kind::Normal(buffer) if offset as usize >= buffer.memory.size => E_INVALIDARG,
        Kind::Normal(buffer) => {
            buffer.go(offset);
            S_OK
        }
    }
}

unsafe extern "system" fn set_format(this: u64, format: *const u8) -> i32 {
    if format.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        match &sound(this).kind {
            Kind::Normal(_) => INVALID_CALL,
            Kind::Primary(_) if Format::read(format).is_none() => BAD_FORMAT,
            Kind::Primary(_) => {
                *PRIMARY_FORMAT.lock() = copy_format(format);
                S_OK
            }
        }
    }
}

/// The memory of the buffers is never lost.
extern "system" fn restore(_this: u64) -> i32 {
    S_OK
}

/// There are none, so only taking them away works.
unsafe extern "system" fn set_effects(
    this: u64,
    count: u32,
    _effects: u64,
    results: *mut u32,
) -> i32 {
    /// `DSFXR_UNKNOWN`.
    const UNKNOWN_EFFECT: u32 = 4;
    if !unsafe { sound(this) }.has(flag::HAS_EFFECTS) {
        return NOT_A_CONTROL;
    }
    if count == 0 {
        return S_OK;
    }
    if !results.is_null() {
        for index in 0..count as usize {
            unsafe { *results.add(index) = UNKNOWN_EFFECT };
        }
    }
    NO_EFFECTS
}

extern "system" fn acquire(_this: u64, _flags: u32, _count: u32, _results: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn find_effect(
    _this: u64,
    _class: u64,
    _index: u32,
    _id: u64,
    target: *mut u64,
) -> i32 {
    match unsafe { put(target, 0) } {
        S_OK => NOT_FOUND,
        error => error,
    }
}

// --- `IDirectSoundNotify` ---

type Notify = Object<(Owner, Arc<Buffer>)>;

static NOTIFY_TABLE: Table<4> = Table([
    owned_query::<(Owner, Arc<Buffer>)> as *const (),
    Notify::add_reference as *const (),
    Notify::release as *const (),
    set_marks as *const (),
]);

/// What an interface that belongs to a buffer stores.
pub trait Owned {
    const ID: u128;
    fn owner(&self) -> u64;
}

impl Owned for (Owner, Arc<Buffer>) {
    const ID: u128 = NOTIFY;
    fn owner(&self) -> u64 {
        self.0.0
    }
}

/// Itself, or whatever the buffer has.
pub unsafe extern "system" fn owned_query<T: Owned>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || id.is_null() {
        return E_POINTER;
    }
    unsafe {
        if guid(id) == T::ID {
            add_reference(this);
            *target = this;
            return S_OK;
        }
        sound_query(Object::<T>::at(this).data.owner(), id, target)
    }
}

unsafe extern "system" fn set_marks(this: u64, count: u32, marks: *const Mark) -> i32 {
    const MOST: u32 = 100_000;
    if count > MOST || count > 0 && marks.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let buffer = &Notify::at(this).data.1;
        let marks: Vec<Mark> = (0..count as usize).map(|at| *marks.add(at)).collect();
        let size = buffer.memory.size as u32;
        let is_valid = |mark: &Mark| mark.offset < size || mark.offset == ON_STOP;
        if !marks.iter().all(is_valid) {
            return E_INVALIDARG;
        }
        match buffer.set_marks(marks) {
            true => INVALID_CALL,
            false => S_OK,
        }
    }
}
