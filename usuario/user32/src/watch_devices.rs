//! `WM_DEVICECHANGE`: to the windows that have asked for a kind of device with
//! `RegisterDeviceNotification`, which are told by `cfgmgr32` in this same process, and to all of them,
//! from `services.exe`, when anything changes.

use crate::message::{SendMessageTimeoutW, deliver_sent, post};
use crate::native::*;
use crate::{Bool, notice};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const DEVICE_CHANGE: u32 = 0x0219;
/// `DBT_...`
const NODES_CHANGED: u64 = 0x0007;
const ARRIVAL: u64 = 0x8000;
const REMOVAL: u64 = 0x8004;
const OF_A_VOLUME: u32 = 2;
pub const OF_AN_INTERFACE: u32 = 5;

const ABORT_IF_HUNG: u32 = 2;

/// `CM_NOTIFY_FILTER`.
#[repr(C)]
struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    what: [u32; 100],
}

type Callback = unsafe extern "system" fn(u64, u64, u32, *const u32, u32) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CM_Register_Notification(
        filter: *const Filter,
        context: u64,
        callback: Callback,
        notification: *mut u64,
    ) -> u32;
    fn GetCurrentProcessId() -> u32;
    fn MiosUnwatchDevices(notification: u64);
}

/// In the context, next to the window: the program wants the texts of one byte.
const NARROW: u64 = 1 << 63;

/// `DEV_BROADCAST_DEVICEINTERFACE`: where the GUID and the name are.
const CLASS: usize = 3;
const HEAD: usize = 7;

unsafe extern "system" fn told(
    _: u64,
    context: u64,
    action: u32,
    data: *const u32,
    size: u32,
) -> u32 {
    /// `CM_NOTIFY_EVENT_DATA`: the kind, a number, the GUID and the name.
    const NAME: usize = 6;
    const A_WHILE: u32 = 5000;
    let event = match action {
        0 => ARRIVAL,
        1 => REMOVAL,
        _ => return 0,
    };
    // SAFETY: `cfgmgr32` gives that size.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize / 4) };
    let units = data[NAME..]
        .iter()
        .flat_map(|two| [*two as u16, (two >> 16) as u16]);
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    let bytes: Vec<u8> = if context & NARROW != 0 {
        let mut text = String::from_utf16_lossy(&units).into_bytes();
        text.push(0);
        text
    } else {
        units
            .iter()
            .chain([&0])
            .flat_map(|unit| unit.to_le_bytes())
            .collect()
    };
    let whole = HEAD * 4 + bytes.len();
    let mut message = alloc::vec![0_u32; whole.div_ceil(4)];
    (message[0], message[1]) = (whole as u32, OF_AN_INTERFACE);
    message[CLASS..HEAD].copy_from_slice(&data[2..NAME]);
    for (to, four) in message[HEAD..].iter_mut().zip(bytes.chunks(4)) {
        let mut word = [0; 4];
        word[..four.len()].copy_from_slice(four);
        *to = u32::from_le_bytes(word);
    }
    let message = Box::leak(message.into_boxed_slice());
    let (window, lparam) = (context & !NARROW, message.as_mut_ptr() as u64);
    let none = ptr::null_mut();
    // SAFETY: the message lasts until it is known that the window has seen it. If it is late, it is never
    // freed.
    unsafe {
        let flags = ABORT_IF_HUNG;
        if SendMessageTimeoutW(window, DEVICE_CHANGE, event, lparam, flags, A_WHILE, none) != 0 {
            drop(Box::from_raw(message));
        }
    }
    0
}

/// `what` is a `DEV_BROADCAST_DEVICEINTERFACE`. Returns zero, with the error, if it cannot be.
///
/// # Safety
/// It is whole.
pub unsafe fn register(window: u64, what: *const u32, flags: u32, is_wide: bool) -> u64 {
    const ALL_CLASSES: u32 = 4;
    const INVALID_WINDOW: u32 = 1400;
    const INVALID_DATA: u32 = 13;
    // SAFETY: it takes nothing.
    let own = unsafe { GetCurrentProcessId() };
    if info(window).is_none_or(|info| info.process != own) {
        set_error(INVALID_WINDOW);
        return 0;
    }
    let is_all = flags & ALL_CLASSES != 0;
    let mut filter = Filter {
        size: size_of::<Filter>() as u32,
        flags: is_all.into(),
        kind: 0,
        reserved: 0,
        what: [0; 100],
    };
    let context = if is_wide { window } else { window | NARROW };
    let mut notification = 0;
    // SAFETY: the caller guarantees what it asks for, and the filter is whole.
    unsafe {
        if !is_all {
            if (*what as usize) < HEAD * 4 {
                set_error(INVALID_DATA);
                return 0;
            }
            ptr::copy_nonoverlapping(what.add(CLASS), filter.what.as_mut_ptr(), HEAD - CLASS);
        }
        if CM_Register_Notification(&filter, context, told, &mut notification) != 0 {
            const NO_MEMORY: u32 = 8;
            set_error(NO_MEMORY);
            return 0;
        }
    }
    notification
}

pub fn unregister(notification: u64) {
    // SAFETY: it takes no pointers.
    unsafe { MiosUnwatchDevices(notification) };
}

/// For `services.exe`: something has changed, and the letters of the drives that have come and of those
/// that have gone, one in each bit. In Windows, all the windows are told.
#[unsafe(no_mangle)]
pub extern "system" fn MiosDevicesChanged(new: u32, gone: u32) {
    const A_WHILE: u32 = 500;
    let drives = [(REMOVAL, gone), (ARRIVAL, new)];
    for window in children(0) {
        post(window, DEVICE_CHANGE, NODES_CHANGED, 0);
        for (event, letters) in drives.iter().filter(|(_, letters)| *letters != 0) {
            let (what, letters) = (notice::DRIVES_CHANGED, u64::from(*letters));
            let (flags, none) = (ABORT_IF_HUNG, ptr::null_mut());
            // SAFETY: nobody wants the answer.
            unsafe { SendMessageTimeoutW(window, what, *event, letters, flags, A_WHILE, none) };
        }
    }
}

/// What `MiosDevicesChanged` says of the drives, as the program wants it: a `DEV_BROADCAST_VOLUME`.
pub fn receive(window: u64, event: u64, letters: u64) -> u64 {
    const SIZE: u32 = 20;
    let volume: [Bool; 5] = [SIZE as i32, OF_A_VOLUME as i32, 0, letters as i32, 0];
    deliver_sent(window, DEVICE_CHANGE, event, volume.as_ptr() as u64, true)
}
