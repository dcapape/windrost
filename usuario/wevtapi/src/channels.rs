//! The channels: which ones there are, how each one is and how much it can have.

use super::variant::{self, Value};
use super::{
    Answer, Bool, Handle, INVALID_HANDLE, INVALID_PARAMETER, NO_MORE_ITEMS, NOT_SUPPORTED, Object,
    answer, find, give, lock, opened, text,
};
use ordenes::events::{self, Info, SECURITY};
use std::sync::Mutex;

pub struct Channel {
    name: String,
    info: Info,
}

fn names(names: Vec<String>) -> Object {
    Object::Names(Mutex::new(names.into_iter()))
}

/// The next name of a list, which is not left behind until it fits.
///
/// # Safety
///
/// `target` has to have that room.
pub unsafe fn next(list: Handle, room: u32, target: *mut u16, used: *mut u32) -> Bool {
    answer(find(list).and_then(|object| {
        let Object::Names(names) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let mut names = lock(names);
        let name = names.as_slice().first().ok_or(NO_MORE_ITEMS)?;
        let units: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the caller guarantees it.
        unsafe { give(&units, room, target, used) }?;
        names.next();
        Ok(())
    }))
}

pub fn list(result: Answer<Vec<String>>) -> Handle {
    opened(result.map(names))
}

#[unsafe(no_mangle)]
pub extern "system" fn EvtOpenChannelEnum(_session: Handle, _flags: u32) -> Handle {
    list(events::channels())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtNextChannelPath(
    list: Handle,
    room: u32,
    target: *mut u16,
    used: *mut u32,
) -> Bool {
    unsafe { next(list, room, target, used) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtOpenLog(_session: Handle, path: *const u16, flags: u32) -> Handle {
    const OF_CHANNEL: u32 = 1;
    const OF_FILE: u32 = 2;
    let path = unsafe { text(path) };
    opened(match flags {
        OF_CHANNEL => events::info(&path).map(Object::Log),
        OF_FILE => events::load(&path).map(|all| {
            Object::Log(Info {
                count: all.len() as u64,
                oldest: all.first().map_or(0, |event| event.record),
                size: std::fs::metadata(&path).map_or(0, |data| data.len()),
                file: path,
                ..Info::default()
            })
        }),
        _ => Err(INVALID_PARAMETER),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetLogInfo(
    log: Handle,
    property: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
) -> Bool {
    const ARCHIVE: u32 = 0x20;
    answer(find(log).and_then(|object| {
        let Object::Log(info) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let value = match property {
            0 => Value::Time(info.created),
            1 | 2 => Value::Time(info.written),
            3 => Value::Long(info.size),
            4 => Value::Number(ARCHIVE),
            5 => Value::Long(info.count),
            6 => Value::Long(info.oldest),
            // The oldest ones go before that.
            7 => Value::Flag(false),
            _ => return Err(INVALID_PARAMETER),
        };
        unsafe { variant::write(&[value], room, target, used) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtOpenChannelConfig(
    _session: Handle,
    name: *const u16,
    _flags: u32,
) -> Handle {
    let name = unsafe { text(name) };
    let channel = events::info(&name).map(|info| Channel { name, info });
    opened(channel.map(|channel| Object::Channel(Mutex::new(channel))))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetChannelConfigProperty(
    channel: Handle,
    property: u32,
    _flags: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
) -> Bool {
    answer(find(channel).and_then(|object| {
        let Object::Channel(channel) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let channel = lock(channel);
        let info = &channel.info;
        let value = match property {
            0 => Value::Flag(info.is_enabled),
            // Of the applications, of the system, or its own.
            1 => Value::Number(if channel.name == "System" { 1 } else { 0 }),
            // For administrators, or operational.
            2 => Value::Number(!info.is_classic as u32),
            4 => Value::Flag(info.is_classic),
            5 => Value::Text(security(&channel.name).into()),
            6 | 7 => Value::Flag(false),
            8 => Value::Long(info.largest),
            9 => Value::Text(info.file.clone()),
            3 | 10..=20 => Value::Null,
            _ => return Err(INVALID_PARAMETER),
        };
        unsafe { variant::write(&[value], room, target, used) }
    }))
}

/// Who can do what: read is one, write two and clear four.
fn security(name: &str) -> &'static str {
    match name {
        SECURITY => "O:BAG:SYD:(A;;0x7;;;SY)(A;;0x5;;;BA)",
        "Application" => "O:BAG:SYD:(A;;0x7;;;SY)(A;;0x7;;;BA)(A;;0x3;;;IU)",
        _ => "O:BAG:SYD:(A;;0x7;;;SY)(A;;0x7;;;BA)(A;;0x1;;;IU)",
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtSetChannelConfigProperty(
    channel: Handle,
    property: u32,
    _flags: u32,
    value: *const u8,
) -> Bool {
    answer(find(channel).and_then(|object| {
        let Object::Channel(channel) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let info = &mut lock(channel).info;
        match property {
            0 => info.is_enabled = unsafe { variant::number(value) }? != 0,
            8 => info.largest = unsafe { variant::number(value) }?,
            1..=20 => return Err(NOT_SUPPORTED),
            _ => return Err(INVALID_PARAMETER),
        }
        Ok(())
    }))
}

/// Only what is different is asked for.
#[unsafe(no_mangle)]
pub extern "system" fn EvtSaveChannelConfig(channel: Handle, _flags: u32) -> Bool {
    answer(find(channel).and_then(|object| {
        let Object::Channel(channel) = &*object else {
            return Err(INVALID_HANDLE);
        };
        let mut channel = lock(channel);
        let (old, new) = (events::info(&channel.name)?, channel.info.clone());
        let is_enabled = Some(new.is_enabled).filter(|new| *new != old.is_enabled);
        let largest = Some(new.largest).filter(|new| *new != old.largest);
        events::change(&channel.name, is_enabled, largest)?;
        channel.info = events::info(&channel.name)?;
        Ok(())
    }))
}
