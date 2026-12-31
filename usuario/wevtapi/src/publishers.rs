//! Who writes the events. Those that there are, are the ones of the registry: nobody describes its
//! events in a manifest.

use super::variant::{self, Value};
use super::{
    Answer, Bool, Handle, INVALID_HANDLE, INVALID_PARAMETER, NO_MORE_ITEMS, Object, answer,
    channels, find, opened, text,
};
use ordenes::events::messages::{files_of, publishers};

const PUBLISHER_NOT_FOUND: u32 = 15002;

/// Those that have its texts.
pub fn files(name: &str) -> Vec<String> {
    let found = publishers().into_iter();
    let own = found.filter(|(own, _)| own.eq_ignore_ascii_case(name));
    own.flat_map(|(own, channel)| files_of(&channel, &own))
        .collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtOpenPublisherEnum(_session: Handle, _flags: u32) -> Handle {
    let mut names: Vec<String> = publishers().into_iter().map(|one| one.0).collect();
    names.sort();
    names.dedup();
    channels::list(Ok(names))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtNextPublisherId(
    list: Handle,
    room: u32,
    target: *mut u16,
    used: *mut u32,
) -> Bool {
    unsafe { channels::next(list, room, target, used) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtOpenPublisherMetadata(
    _session: Handle,
    name: *const u16,
    _file: *const u16,
    _locale: u32,
    _flags: u32,
) -> Handle {
    let name = unsafe { text(name) };
    let all = publishers();
    let is_there = all.iter().any(|(own, _)| own.eq_ignore_ascii_case(&name));
    opened(match is_there {
        true => Ok(Object::Publisher(name)),
        false => Err(PUBLISHER_NOT_FOUND),
    })
}

fn publisher(handle: Handle) -> Answer<String> {
    match &*find(handle)? {
        Object::Publisher(name) => Ok(name.clone()),
        _ => Err(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetPublisherMetadataProperty(
    handle: Handle,
    property: u32,
    _flags: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
) -> Bool {
    answer(publisher(handle).and_then(|name| {
        let value = match property {
            1 | 3 => match files(&name).into_iter().next() {
                Some(file) => Value::Text(file),
                None => Value::Null,
            },
            // The number of its own name.
            5 => Value::Number(u32::MAX),
            // Lists of what a manifest says, which are empty.
            6 | 12 | 16 | 21 | 25 => Value::Handle(super::keep(Object::Nothing)),
            0 | 2 | 4 => Value::Null,
            _ => return Err(INVALID_PARAMETER),
        };
        unsafe { variant::write(&[value], room, target, used) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetObjectArraySize(list: Handle, count: *mut u32) -> Bool {
    answer(find(list).and_then(|object| match &*object {
        Object::Nothing if !count.is_null() => {
            unsafe { *count = 0 };
            Ok(())
        }
        Object::Nothing => Err(INVALID_PARAMETER),
        _ => Err(INVALID_HANDLE),
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtGetObjectArrayProperty(
    list: Handle,
    _property: u32,
    _at: u32,
    _flags: u32,
    _room: u32,
    _target: *mut u8,
    _used: *mut u32,
) -> Bool {
    // They have nothing.
    answer(find(list).and(Err(INVALID_PARAMETER)))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtOpenEventMetadataEnum(handle: Handle, _flags: u32) -> Handle {
    opened(publisher(handle).map(|_| Object::Nothing))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtNextEventMetadata(list: Handle, _flags: u32) -> Handle {
    opened(find(list).and(Err(NO_MORE_ITEMS)))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtGetEventMetadataProperty(
    _event: Handle,
    _property: u32,
    _flags: u32,
    _room: u32,
    _target: *mut u8,
    _used: *mut u32,
) -> Bool {
    answer(Err(INVALID_HANDLE))
}
