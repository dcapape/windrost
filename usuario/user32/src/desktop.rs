//! Window stations and desktops. There is one of each, where all programs are. A program can make others, as
//! browsers do to leave there those of its processes that show nothing, but only their names are its own: what
//! is opened in them is seen with the rest, and only the program that made them knows them.

use crate::native::*;
use crate::system::GetUserObjectInformationW;
use crate::text::{is_number, lower, units, wide};
use crate::{Bool, FALSE, TRUE};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Those that there always are.
const STATION: u64 = 0x4_0001;
const DESKTOP: u64 = 0x4_0005;
const STATION_NAME: &str = "WinSta0";
const DESKTOP_NAME: &str = "Default";
const ACCESS_DENIED: u32 = 5;

/// One that the program has made.
struct Made {
    object: u64,
    name: Vec<u16>,
    /// The station where it is, if it is a desktop.
    station: Option<u64>,
}

struct State {
    made: Vec<Made>,
    last: u64,
    station: u64,
    /// The threads that are in another desktop, and which.
    threads: Vec<(u32, u64)>,
}

static STATE: comun::user::Lock<State> = comun::user::Lock::new(State {
    made: Vec::new(),
    last: 0x4_0101,
    station: STATION,
    threads: Vec::new(),
});

fn is_named(name: &[u16], expected: &str) -> bool {
    let expected: Vec<u16> = expected.encode_utf16().collect();
    lower(name) == lower(&expected)
}

/// The name of an object, and whether it is a station.
pub fn about(object: u64) -> Option<(Vec<u16>, bool)> {
    match object {
        STATION => Some((STATION_NAME.encode_utf16().collect(), true)),
        DESKTOP => Some((DESKTOP_NAME.encode_utf16().collect(), false)),
        _ => {
            let state = STATE.lock();
            let found = state.made.iter().find(|one| one.object == object)?;
            Some((found.name.clone(), found.station.is_none()))
        }
    }
}

/// The station that is shown on the screen.
pub fn is_visible(object: u64) -> bool {
    object == STATION
}

impl State {
    /// The one with that name, which is that of a desktop if it says in which station.
    fn find(&self, name: &[u16], station: Option<u64>) -> Option<u64> {
        let is_first = match station {
            None => is_named(name, STATION_NAME),
            Some(station) => station == STATION && is_named(name, DESKTOP_NAME),
        };
        if is_first {
            return Some(if station.is_none() { STATION } else { DESKTOP });
        }
        let mut made = self.made.iter();
        let same = |one: &&Made| one.station == station && lower(&one.name) == lower(name);
        made.find(same).map(|one| one.object)
    }

    fn open(&self, name: &[u16], station: Option<u64>) -> u64 {
        const NOT_FOUND: u32 = 2;
        self.find(name, station).unwrap_or_else(|| {
            set_error(NOT_FOUND);
            0
        })
    }

    /// Creating one that already exists opens it.
    fn make(&mut self, name: &[u16], station: Option<u64>) -> u64 {
        if let Some(found) = self.find(name, station) {
            return found;
        }
        self.last += 4;
        let object = self.last;
        let name = match name {
            // Windows makes up a name too.
            [] => format!("Service-0x0-{object:x}$").encode_utf16().collect(),
            _ => name.to_vec(),
        };
        self.made.push(Made {
            object,
            name,
            station,
        });
        object
    }
}

/// Whether there is one like this, with the error for when there is not.
fn is_object(object: u64, station: bool) -> Bool {
    if about(object).is_some_and(|(_, is_station)| is_station == station) {
        return TRUE;
    }
    set_error(error::INVALID_HANDLE);
    FALSE
}

fn close(object: u64, station: bool) -> Bool {
    if is_object(object, station) == FALSE {
        return FALSE;
    }
    let mut state = STATE.lock();
    let is_used = state.station == object || state.threads.iter().any(|one| one.1 == object);
    if is_used {
        const BUSY: u32 = 170;
        drop(state);
        set_error(BUSY);
        return FALSE;
    }
    state.made.retain(|one| one.object != object);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessWindowStation() -> u64 {
    STATE.lock().station
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadDesktop(thread: u32) -> u64 {
    let state = STATE.lock();
    let found = state.threads.iter().find(|one| one.0 == thread);
    found.map_or(DESKTOP, |one| one.1)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenWindowStationW(name: *const u16, _inherit: Bool, _access: u32) -> u64 {
    // SAFETY: the caller gives a null-terminated text, or nothing.
    STATE.lock().open(unsafe { units(name) }, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWindowStationA(
    name: *const u8,
    inherit: Bool,
    access: u32,
) -> u64 {
    OpenWindowStationW(unsafe { wide(name) }.as_ptr(), inherit, access)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWindowStationW(
    name: *const u16,
    _flags: u32,
    _access: u32,
    _security: u64,
) -> u64 {
    // SAFETY: the caller gives a null-terminated text, or nothing.
    STATE.lock().make(unsafe { units(name) }, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowStationA(
    name: *const u8,
    flags: u32,
    access: u32,
    security: u64,
) -> u64 {
    let name = unsafe { wide(name) };
    CreateWindowStationW(name.as_ptr(), flags, access, security)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWindowStation(object: u64) -> Bool {
    let is_station = is_object(object, true);
    if is_station != FALSE {
        STATE.lock().station = object;
    }
    is_station
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseWindowStation(object: u64) -> Bool {
    close(object, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenDesktopW(
    name: *const u16,
    _flags: u32,
    _inherit: Bool,
    _access: u32,
) -> u64 {
    let state = STATE.lock();
    // SAFETY: the caller gives a null-terminated text, or nothing.
    state.open(unsafe { units(name) }, Some(state.station))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenDesktopA(
    name: *const u8,
    flags: u32,
    inherit: Bool,
    access: u32,
) -> u64 {
    OpenDesktopW(unsafe { wide(name) }.as_ptr(), flags, inherit, access)
}

/// The one shown on the screen.
#[unsafe(no_mangle)]
pub extern "system" fn OpenInputDesktop(_flags: u32, _inherit: Bool, _access: u32) -> u64 {
    DESKTOP
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDesktopW(
    name: *const u16,
    _device: u64,
    _mode: u64,
    _flags: u32,
    _access: u32,
    _security: u64,
) -> u64 {
    // SAFETY: the caller gives a null-terminated text, or nothing.
    let name = unsafe { units(name) };
    if name.is_empty() {
        const INVALID_NAME: u32 = 123;
        set_error(INVALID_NAME);
        return 0;
    }
    let mut state = STATE.lock();
    let station = state.station;
    state.make(name, Some(station))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDesktopA(
    name: *const u8,
    device: u64,
    mode: u64,
    flags: u32,
    access: u32,
    security: u64,
) -> u64 {
    let name = unsafe { wide(name) };
    CreateDesktopW(name.as_ptr(), device, mode, flags, access, security)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDesktop(object: u64) -> Bool {
    if is_object(object, false) == FALSE {
        return FALSE;
    }
    // SAFETY: it has no requirements.
    let thread = unsafe { GetCurrentThreadId() };
    let mut state = STATE.lock();
    state.threads.retain(|one| one.0 != thread);
    if object != DESKTOP {
        state.threads.push((thread, object));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SwitchDesktop(object: u64) -> Bool {
    if object == DESKTOP {
        return TRUE;
    }
    // There is nothing to show in the others.
    if is_object(object, false) != FALSE {
        set_error(ACCESS_DENIED);
    }
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseDesktop(object: u64) -> Bool {
    close(object, false)
}

type Told = unsafe extern "system" fn(*const u16, u64) -> Bool;

fn tell(name: &str, told: Told, parameter: u64) -> Bool {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: it is the program's function, and the name lives until it returns.
    unsafe { told(name.as_ptr(), parameter) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumWindowStationsW(told: Told, parameter: u64) -> Bool {
    tell(STATION_NAME, told, parameter)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumDesktopsW(object: u64, told: Told, parameter: u64) -> Bool {
    match object {
        0 | STATION => tell(DESKTOP_NAME, told, parameter),
        _ => is_object(object, true),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDesktopWindows(
    object: u64,
    told: unsafe extern "system" fn(u64, u64) -> Bool,
    parameter: u64,
) -> Bool {
    if object != 0 && is_object(object, false) == FALSE {
        return FALSE;
    }
    if object != 0 && object != DESKTOP {
        // Its windows are with the rest.
        return TRUE;
    }
    unsafe { crate::window::EnumWindows(told, parameter) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectInformationA(
    object: u64,
    what: i32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const NAME: i32 = 2;
    const KIND: i32 = 3;
    if !matches!(what, NAME | KIND) {
        return unsafe { GetUserObjectInformationW(object, what, target, size, needed) };
    }
    let mut text = [0u16; 260];
    let mut bytes = 0;
    let room = size_of_val(&text) as u32;
    // SAFETY: the caller guarantees it; the existing names are short.
    unsafe {
        let wide = text.as_mut_ptr().cast();
        GetUserObjectInformationW(object, what, wide, room, &mut bytes);
        let text = String::from_utf16_lossy(&text[..bytes as usize / 2]);
        if !needed.is_null() {
            *needed = text.len() as u32;
        }
        if target.is_null() || (size as usize) < text.len() {
            set_error(error::INSUFFICIENT_BUFFER);
            return FALSE;
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    TRUE
}

/// Only the flags can be changed, which change nothing here.
#[unsafe(no_mangle)]
pub extern "system" fn SetUserObjectInformationW(
    object: u64,
    what: i32,
    _data: u64,
    _size: u32,
) -> Bool {
    const FLAGS: i32 = 1;
    if what != FLAGS {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    if about(object).is_none() {
        set_error(error::INVALID_HANDLE);
        return FALSE;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetUserObjectInformationA(
    object: u64,
    what: i32,
    data: u64,
    size: u32,
) -> Bool {
    SetUserObjectInformationW(object, what, data, size)
}

/// A name that may also be a small number, converted.
pub unsafe fn wide_name(name: u64) -> (Vec<u16>, u64) {
    if is_number(name) {
        return (Vec::new(), name);
    }
    let text = unsafe { wide(name as *const u8) };
    let address = text.as_ptr() as u64;
    (text, address)
}
