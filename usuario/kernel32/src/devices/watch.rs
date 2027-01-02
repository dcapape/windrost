//! Telling the programs that a device has come or gone: `CM_Register_Notification`, which the
//! `RegisterDeviceNotification` of `user32` uses too. `WM_DEVICECHANGE`, for the windows that have not
//! asked for anything, comes from `services.exe`.
//!
//! The first time that something is asked for, a thread starts. It asks the kernel for a number that is
//! another one when something changes, and only then it looks at what there is.

use super::manager::{INVALID_POINTER, SUCCESS};
use super::names::Guid;
use super::nodes;
use super::properties;
use super::step_aside;
use crate::processes::ask_system;
use crate::text::wide;
use crate::thread::{CreateThread, GetCurrentThreadId, Sleep};
use crate::volume;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::system;
use comun::user::Lock;
use core::ptr;

const INVALID_DATA: u32 = 0x1F;
const OUT_OF_MEMORY: u32 = 2;

/// `CM_NOTIFY_FILTER_TYPE_...`
mod filter {
    pub const INTERFACE: u32 = 0;
    pub const HANDLE: u32 = 1;
    pub const INSTANCE: u32 = 2;
    /// `CM_NOTIFY_FILTER_FLAG_...`
    pub const ALL_INTERFACES: u32 = 1;
    pub const ALL_INSTANCES: u32 = 2;
}

/// `CM_NOTIFY_ACTION_...`
mod action {
    pub const INTERFACE_ARRIVAL: u32 = 0;
    pub const INTERFACE_REMOVAL: u32 = 1;
    pub const INSTANCE_ENUMERATED: u32 = 7;
    pub const INSTANCE_STARTED: u32 = 8;
    pub const INSTANCE_REMOVED: u32 = 9;
}

/// `CM_NOTIFY_FILTER`.
#[repr(C)]
pub struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    /// The GUID, the handle or the ID, in the room of the longest one.
    what: [u64; 50],
}

const _: () = assert!(size_of::<Filter>() == 416);

type Callback = unsafe extern "system" fn(u64, u64, u32, *const u32, u32) -> u32;

#[derive(Clone, PartialEq)]
enum Wanted {
    /// Of a class, or all of them.
    Interfaces(Option<Guid>),
    /// One device, or all of them.
    Instances(Option<String>),
}

#[derive(Clone)]
struct Request {
    number: u64,
    wanted: Wanted,
    context: u64,
    callback: Callback,
}

/// What there was the last time.
#[derive(Default)]
struct Seen {
    interfaces: Vec<(Guid, String)>,
    /// Each device, and whether its driver has started it.
    instances: Vec<(String, bool)>,
}

struct Watch {
    requests: Vec<Request>,
    seen: Option<Seen>,
    last: u64,
    /// The one that is being told now, and by which thread.
    telling: (u64, u32),
}

static WATCH: Lock<Watch> = Lock::new(Watch {
    requests: Vec::new(),
    seen: None,
    last: FIRST,
    telling: (0, 0),
});

/// The numbers of the requests are out of those of the handles, which are also given (`step_aside`).
const FIRST: u64 = 0x4D69_4F53_0000_0000;

enum Event {
    Interface(u32, Guid, String),
    Instance(u32, String),
}

fn look() -> Seen {
    const STARTED: u32 = 8;
    nodes::refresh();
    let mut seen = Seen::default();
    for (_, node) in nodes::all() {
        seen.interfaces.extend(node.interfaces.iter().cloned());
        let is_started = properties::status(&node) & STARTED != 0;
        seen.instances.push((node.id.clone(), is_started));
    }
    seen
}

/// What has changed: first what has gone.
fn differences(before: &Seen, now: &Seen) -> Vec<Event> {
    let mut events = Vec::new();
    let gone = before.interfaces.iter();
    for (class, path) in gone.filter(|one| !now.interfaces.contains(one)) {
        events.push(Event::Interface(
            action::INTERFACE_REMOVAL,
            *class,
            path.clone(),
        ));
    }
    let was = |id: &String| before.instances.iter().find(|one| one.0 == *id);
    for (id, _) in &before.instances {
        if !now.instances.iter().any(|one| one.0 == *id) {
            events.push(Event::Instance(action::INSTANCE_REMOVED, id.clone()));
        }
    }
    for (id, is_started) in &now.instances {
        let old = was(id);
        if old.is_none() {
            events.push(Event::Instance(action::INSTANCE_ENUMERATED, id.clone()));
        }
        if *is_started && old.is_none_or(|old| !old.1) {
            events.push(Event::Instance(action::INSTANCE_STARTED, id.clone()));
        }
    }
    let new = now.interfaces.iter();
    for (class, path) in new.filter(|one| !before.interfaces.contains(one)) {
        events.push(Event::Interface(
            action::INTERFACE_ARRIVAL,
            *class,
            path.clone(),
        ));
    }
    events
}

impl Event {
    fn is_for(&self, wanted: &Wanted) -> bool {
        match (self, wanted) {
            (Self::Interface(_, class, _), Wanted::Interfaces(only)) => {
                only.is_none_or(|only| only == *class)
            }
            (Self::Instance(_, id), Wanted::Instances(only)) => only
                .as_ref()
                .is_none_or(|only| only.eq_ignore_ascii_case(id)),
            _ => false,
        }
    }

    /// What is done, and its `CM_NOTIFY_EVENT_DATA`.
    fn data(&self) -> (u32, Vec<u32>) {
        let (action, kind, class, text) = match self {
            Self::Interface(action, class, path) => (*action, filter::INTERFACE, Some(class), path),
            Self::Instance(action, id) => (*action, filter::INSTANCE, None, id),
        };
        let mut data = alloc::vec![kind, 0];
        if let Some(Guid(first, second, third, rest)) = class {
            let (low, high) = rest.split_at(4);
            let number = |four: &[u8]| four.iter().rev().fold(0, |all, &one| all << 8 | one as u32);
            let middle = u32::from(*second) | u32::from(*third) << 16;
            data.extend([*first, middle, number(low), number(high)]);
        }
        let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let pairs = units.chunks(2);
        data.extend(
            pairs.map(|two| u32::from(two[0]) | u32::from(two.get(1).copied().unwrap_or(0)) << 16),
        );
        (action, data)
    }
}

fn tell(event: &Event) {
    let requests = WATCH.lock().requests.clone();
    for request in requests.iter().filter(|one| event.is_for(&one.wanted)) {
        {
            let mut watch = WATCH.lock();
            // Somebody may have asked for it to stop meanwhile.
            if !watch
                .requests
                .iter()
                .any(|one| one.number == request.number)
            {
                continue;
            }
            watch.telling = (request.number, GetCurrentThreadId());
        }
        let (action, data) = event.data();
        let size = size_of_val(&data[..]) as u32;
        // SAFETY: it is the one that the program has given, which is still there: whoever takes it away
        // waits for this to end.
        unsafe {
            (request.callback)(request.number, request.context, action, data.as_ptr(), size);
        }
        WATCH.lock().telling = (0, 0);
    }
}

/// Something that is different when a device or a drive comes or goes.
fn sign() -> (u64, u32) {
    let changes = ask_system(system::DEVICE_CHANGES).unwrap_or(0);
    let letters = volume::letters().fold(0, |all, letter| all | 1 << (letter - b'A' as u16));
    (changes, letters)
}

extern "system" fn run(_: u64) -> u32 {
    const EVERY_MS: u32 = 500;
    /// The files of a stick and the driver of a device come a little after it.
    const MORE: u32 = 4;
    let (mut before, mut left) = (sign(), MORE);
    loop {
        Sleep(EVERY_MS);
        let now = sign();
        if now != before {
            (before, left) = (now, MORE);
        }
        if left == 0 {
            continue;
        }
        left -= 1;
        let now = look();
        let events = {
            let mut watch = WATCH.lock();
            if watch.requests.is_empty() {
                watch.seen = Some(now);
                continue;
            }
            let events = watch.seen.as_ref().map(|before| differences(before, &now));
            watch.seen = Some(now);
            events.unwrap_or_default()
        };
        events.iter().for_each(tell);
    }
}

/// From here on, what comes is told.
fn add(wanted: Wanted, context: u64, callback: Callback) -> Option<u64> {
    if WATCH.lock().seen.is_none() {
        let seen = look();
        let is_first = {
            let mut watch = WATCH.lock();
            let is_first = watch.seen.is_none();
            if is_first {
                watch.seen = Some(seen);
            }
            is_first
        };
        if is_first {
            let start = run as *const () as u64;
            // SAFETY: that function takes nothing.
            let thread = unsafe { CreateThread(ptr::null(), 0, start, 0, 0, ptr::null_mut()) };
            if thread == 0 {
                WATCH.lock().seen = None;
                return None;
            }
            crate::file::CloseHandle(thread);
        }
    }
    let mut watch = WATCH.lock();
    watch.last += 1;
    let number = watch.last;
    watch.requests.push(Request {
        number,
        wanted,
        context,
        callback,
    });
    Some(number)
}

/// Returns whether it was one of these.
fn remove(number: u64, waits: bool) -> bool {
    const PAUSE_MS: u32 = 5;
    if number <= FIRST {
        return false;
    }
    WATCH.lock().requests.retain(|one| one.number != number);
    // As in Windows, when this returns it is not being told any more.
    while waits {
        let (telling, thread) = WATCH.lock().telling;
        if telling != number || thread == GetCurrentThreadId() {
            break;
        }
        Sleep(PAUSE_MS);
    }
    true
}

/// Whoever asks for the notifications of something that it has open is told nothing, but does not
/// prevent its drive from being ejected, as in Windows, where it would close it on being told. What is
/// given back then is that handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Register_Notification(
    asked: *const Filter,
    context: u64,
    callback: Option<Callback>,
    notification: *mut u64,
) -> u32 {
    if asked.is_null() || notification.is_null() {
        return INVALID_POINTER;
    }
    // SAFETY: the caller guarantees the filter, and its size is looked at first.
    let (asked, size) = unsafe { (&raw const *asked, (*asked).size) };
    if size as usize != size_of::<Filter>() {
        return INVALID_DATA;
    }
    // SAFETY: it has the whole size.
    let asked = unsafe { &*asked };
    let Some(callback) = callback else {
        return INVALID_POINTER;
    };
    let what = asked.what.as_ptr();
    // SAFETY: the room of `what` is enough for any of them, and the text ends within it.
    let wanted = unsafe {
        match asked.kind {
            filter::HANDLE => {
                *notification = step_aside(*what, true);
                return SUCCESS;
            }
            filter::INTERFACE if asked.flags & filter::ALL_INTERFACES != 0 => {
                Wanted::Interfaces(None)
            }
            filter::INTERFACE => Wanted::Interfaces(Some(what.cast::<Guid>().read())),
            filter::INSTANCE if asked.flags & filter::ALL_INSTANCES != 0 => Wanted::Instances(None),
            filter::INSTANCE => {
                let text = core::slice::from_raw_parts(what.cast::<u16>(), 200);
                if !text.contains(&0) {
                    return INVALID_DATA;
                }
                Wanted::Instances(Some(String::from_utf16_lossy(wide(text.as_ptr()))))
            }
            _ => return INVALID_DATA,
        }
    };
    match add(wanted, context, callback) {
        Some(number) => {
            // SAFETY: the caller guarantees it.
            unsafe { *notification = number };
            SUCCESS
        }
        None => OUT_OF_MEMORY,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Unregister_Notification(notification: u64) -> u32 {
    if !remove(notification, true) {
        step_aside(notification, false);
    }
    SUCCESS
}

/// The same for `user32`, without waiting: it may be the thread of the window that is being told.
#[unsafe(no_mangle)]
pub extern "system" fn MiosUnwatchDevices(notification: u64) {
    remove(notification, false);
}
