//! The sound of each program: `IAudioSessionManager2`, `IAudioSessionEnumerator`,
//! `IAudioSessionControl2` and `ISimpleAudioVolume`. The kernel keeps the volume of each process,
//! so a program has a single session, whatever identifier it asks for.

use crate::object::{Object, Table, UNKNOWN, add_reference, guid, method, query, release};
use crate::{
    E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_NOTFOUND, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER,
    GetCurrentProcessId, S_FALSE, S_OK, device, give_text, stream,
};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{SoundSession, sound};
use comun::user::Lock;

const MANAGER: u128 = 0xBFA971F1_4D5E_40BB_935E_967039BFBEE4;
const MANAGER_2: u128 = 0x77AA99A0_1BD6_484F_8BC7_2C654C9A9B6F;
pub const MANAGERS: [u128; 2] = [MANAGER, MANAGER_2];

const LIST: u128 = 0xE2F5BB11_0570_40CA_ACDD_3AA01277DEE8;
const CONTROL: u128 = 0xF4B1A599_7266_4319_A8CA_E70ACB11E8CD;
const CONTROL_2: u128 = 0xBFB7FF88_7239_4FC9_8FA2_07C950BE9C6D;
pub const VOLUME: u128 = 0x87CE5498_68D6_44E5_9215_6DA47EF883D8;
/// What a client gives of its program.
pub const SERVICES: [u128; 3] = [CONTROL, CONTROL_2, VOLUME];

fn own_process() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetCurrentProcessId() }
}

/// How a process sounds. One that has not sounded yet is as they all start.
fn find(process: u32) -> SoundSession {
    let sessions = stream::sessions();
    let found = sessions.into_iter().find(|one| one.process == process);
    found.unwrap_or(SoundSession {
        process,
        volume: sound::FULL,
        ..SoundSession::default()
    })
}

// --- `IAudioSessionManager2` ---

static MANAGER_TABLE: Table<10> = Table([
    manager_query as *const (),
    Object::<()>::add_reference as *const (),
    Object::<()>::release as *const (),
    manager_control as *const (),
    manager_volume as *const (),
    manager_list as *const (),
    manager_watch as *const (),
    manager_watch as *const (),
    manager_duck as *const (),
    manager_unduck as *const (),
]);

pub fn manager() -> u64 {
    Object::create(&MANAGER_TABLE, ())
}

unsafe extern "system" fn manager_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &MANAGERS) }
}

unsafe fn give_own(target: *mut u64, volume: bool) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = create(own_process(), volume) };
    S_OK
}

unsafe extern "system" fn manager_control(_: u64, _: u64, _: u32, target: *mut u64) -> i32 {
    unsafe { give_own(target, false) }
}

unsafe extern "system" fn manager_volume(_: u64, _: u64, _: u32, target: *mut u64) -> i32 {
    unsafe { give_own(target, true) }
}

unsafe extern "system" fn manager_list(_this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    let processes: Vec<u32> = stream::sessions().iter().map(|one| one.process).collect();
    unsafe { *target = Object::create(&LIST_TABLE, processes) };
    S_OK
}

/// Nobody notifies of new programs: whoever wants to know has to ask for the list again.
extern "system" fn manager_watch(_this: u64, _listener: u64) -> i32 {
    E_NOTIMPL
}

/// The others are never turned down during a call, so there is nothing to notify of.
extern "system" fn manager_duck(_this: u64, _session: u64, listener: u64) -> i32 {
    if listener == 0 { E_POINTER } else { S_OK }
}

extern "system" fn manager_unduck(_this: u64, listener: u64) -> i32 {
    if listener == 0 { E_POINTER } else { S_OK }
}

// --- `IAudioSessionEnumerator` ---

type Processes = Vec<u32>;

static LIST_TABLE: Table<5> = Table([
    list_query as *const (),
    Object::<Processes>::add_reference as *const (),
    Object::<Processes>::release as *const (),
    list_count as *const (),
    list_item as *const (),
]);

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[LIST]) }
}

unsafe extern "system" fn list_count(this: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = Object::<Processes>::at(this).data.len() as i32 };
    S_OK
}

unsafe extern "system" fn list_item(this: u64, index: i32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let processes = &Object::<Processes>::at(this).data;
        let Some(&process) = usize::try_from(index).ok().and_then(|at| processes.get(at)) else {
            return E_INVALIDARG;
        };
        *target = create(process, false);
    }
    S_OK
}

// --- `IAudioSessionControl2` and `ISimpleAudioVolume` ---

static CONTROL_TABLE: Table<17> = Table([
    session_query as *const (),
    Object::<u32>::add_reference as *const (),
    Object::<u32>::release as *const (),
    state as *const (),
    get_text::<0> as *const (),
    set_text::<0> as *const (),
    get_text::<1> as *const (),
    set_text::<1> as *const (),
    get_group as *const (),
    set_group as *const (),
    listen as *const (),
    forget as *const (),
    identifier as *const (),
    identifier as *const (),
    process as *const (),
    is_system as *const (),
    set_ducking as *const (),
]);

static VOLUME_TABLE: Table<7> = Table([
    session_query as *const (),
    Object::<u32>::add_reference as *const (),
    Object::<u32>::release as *const (),
    set_volume as *const (),
    get_volume as *const (),
    set_mute as *const (),
    get_mute as *const (),
]);

/// What a program says of itself: its name and its icon, and its group.
struct Labels {
    texts: [String; 2],
    group: u128,
}

static LABELS: Lock<Labels> = Lock::new(Labels {
    texts: [String::new(), String::new()],
    group: 0,
});
/// Those who want to know of the changes that this program makes. Those that others make are not
/// notified of.
static LISTENERS: Lock<Vec<u64>> = Lock::new(Vec::new());

fn create(process: u32, volume: bool) -> u64 {
    match volume {
        true => Object::create(&VOLUME_TABLE, process),
        false => Object::create(&CONTROL_TABLE, process),
    }
}

/// The session of this program.
pub fn own() -> u64 {
    create(own_process(), false)
}

unsafe fn owner(this: u64) -> u32 {
    unsafe { Object::<u32>::at(this).data }
}

unsafe extern "system" fn session_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() || id.is_null() {
            return E_POINTER;
        }
        let is_volume = Object::<u32>::is(this, &VOLUME_TABLE);
        let wants_volume = match guid(id) {
            UNKNOWN => is_volume,
            VOLUME => true,
            CONTROL | CONTROL_2 => false,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        if wants_volume == is_volume {
            add_reference(this);
            *target = this;
        } else {
            *target = create(owner(this), wants_volume);
        }
    }
    S_OK
}

unsafe fn put<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = value };
    S_OK
}

unsafe extern "system" fn state(this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, find(owner(this)).is_active) }
}

unsafe fn put_text(target: *mut u64, text: &str) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = give_text(text);
        if *target == 0 { E_OUTOFMEMORY } else { S_OK }
    }
}

/// Another program's are not known, and are given empty, as when it has not set any.
unsafe extern "system" fn get_text<const WHICH: usize>(this: u64, target: *mut u64) -> i32 {
    let text = match unsafe { owner(this) } == own_process() {
        true => LABELS.lock().texts[WHICH].clone(),
        false => String::new(),
    };
    unsafe { put_text(target, &text) }
}

unsafe extern "system" fn set_text<const WHICH: usize>(
    this: u64,
    text: *const u16,
    _context: u64,
) -> i32 {
    if text.is_null() {
        return E_POINTER;
    }
    if unsafe { owner(this) } != own_process() {
        return E_FAIL;
    }
    // SAFETY: the caller guarantees that it ends in a null.
    let units = unsafe { core::slice::from_raw_parts(text, comun::crt::wcslen(text)) };
    LABELS.lock().texts[WHICH] = String::from_utf16_lossy(units);
    S_OK
}

unsafe extern "system" fn get_group(_this: u64, target: *mut u8) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    let group = LABELS.lock().group;
    unsafe { target.cast::<u128>().write_unaligned(group) };
    S_OK
}

unsafe extern "system" fn set_group(_this: u64, group: *const u8, _context: u64) -> i32 {
    if group.is_null() {
        return E_POINTER;
    }
    LABELS.lock().group = unsafe { group.cast::<u128>().read_unaligned() };
    S_OK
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

unsafe extern "system" fn identifier(this: u64, target: *mut u64) -> i32 {
    let process = unsafe { owner(this) };
    let text = alloc::format!("{}|{process}", device::identifier(device::OUTPUT));
    unsafe { put_text(target, &text) }
}

unsafe extern "system" fn process(this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, owner(this)) }
}

/// Is it that of the system's own sounds?
extern "system" fn is_system(_this: u64) -> i32 {
    S_FALSE
}

extern "system" fn set_ducking(_this: u64, _is_opted_out: i32) -> i32 {
    S_OK
}

/// Changes something of a process and tells whoever listens, if it is this one.
unsafe fn change(this: u64, action: u32, value: u32, context: u64) -> i32 {
    let process = unsafe { owner(this) };
    if !stream::set_card(action, process as u64 | (value as u64) << 32) {
        return E_FAIL;
    }
    if process == own_process() {
        type Changed = unsafe extern "system" fn(u64, f32, i32, u64) -> i32;
        /// `OnSimpleVolumeChanged`.
        const CHANGED: usize = 5;
        let session = find(process);
        let listeners = LISTENERS.lock().clone();
        for &listener in &listeners {
            unsafe { add_reference(listener) };
        }
        for listener in listeners {
            unsafe {
                let is_muted = session.is_muted as i32;
                let changed: Changed = method(listener, CHANGED);
                changed(listener, level(session.volume), is_muted, context);
                release(listener);
            }
        }
    }
    S_OK
}

fn level(volume: u32) -> f32 {
    volume as f32 / sound::FULL as f32
}

unsafe extern "system" fn set_volume(this: u64, level: f32, context: u64) -> i32 {
    if !(0.0..=1.0).contains(&level) {
        return E_INVALIDARG;
    }
    let volume = (level * sound::FULL as f32 + 0.5) as u32;
    unsafe { change(this, sound::PROCESS_VOLUME, volume, context) }
}

unsafe extern "system" fn get_volume(this: u64, target: *mut f32) -> i32 {
    unsafe { put(target, level(find(owner(this)).volume)) }
}

unsafe extern "system" fn set_mute(this: u64, is_muted: i32, context: u64) -> i32 {
    unsafe { change(this, sound::PROCESS_MUTE, (is_muted != 0) as u32, context) }
}

unsafe extern "system" fn get_mute(this: u64, target: *mut i32) -> i32 {
    unsafe { put(target, find(owner(this)).is_muted as i32) }
}
