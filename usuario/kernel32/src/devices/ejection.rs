//! Taking out what is plugged in by USB and stores files: `CM_Request_Device_Eject`, and the names
//! by which programs find its disks.

use super::manager::{INVALID_DEVICE, NOT_REMOVABLE, REMOVE_VETOED, SUCCESS};
use super::names::Guid;
use super::nodes::{self, Node};
use crate::file::{Handle, open_existing};
use crate::link::DeviceIoControl;
use crate::volume;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::device::Device;
use comun::nt::volume as order;
use core::ptr;

/// `GUID_DEVINTERFACE_DISK`. The kernel looks for it in the names.
const DISK: &str = "{53f56307-b6bf-11d0-94f2-00a0c91efb8b}";

/// A whole drive, open.
struct Drive(Handle);

impl Drive {
    fn open(letter: u16, access: u32) -> Option<Self> {
        let mut name: Vec<u16> = r"\\.\".encode_utf16().collect();
        name.extend([letter, b':' as u16, 0]);
        // SAFETY: the name ends in a null.
        let handle = unsafe { open_existing(name.as_ptr(), access, 0) };
        handle.ok().map(Self)
    }

    /// Gives an order that answers with some numbers, or with none.
    fn ask<const N: usize>(&self, order: u32) -> Option<[u32; N]> {
        let (mut answer, mut done) = ([0_u32; N], 0);
        let size = size_of_val(&answer) as u32;
        // SAFETY: the answer has that size.
        let worked = unsafe {
            let target = answer.as_mut_ptr().cast();
            let none = ptr::null_mut();
            DeviceIoControl(
                self.0.0,
                order,
                ptr::null(),
                0,
                target,
                size,
                &mut done,
                none,
            )
        };
        (worked != 0 && done == size).then_some(answer)
    }
}

/// The drives of what is plugged in there.
fn drives([controller, place]: [u32; 2], access: u32) -> Vec<Drive> {
    let all = volume::letters().filter_map(|letter| Drive::open(letter, access));
    all.filter(|drive| drive.ask(order::USB_PLACE) == Some([controller, place]))
        .collect()
}

/// A name for each of the disks that the device has now.
pub fn interfaces(one: &Device, id: &str) -> Vec<(Guid, String)> {
    let own = drives([one.controller, one.place], 0);
    let numbers = own
        .iter()
        .filter_map(|drive| drive.ask::<3>(order::DEVICE_NUMBER));
    let id = id.replace('\\', "#").to_ascii_lowercase();
    let named = numbers.filter_map(|[_, number, _]| {
        Some((Guid::read(DISK)?, format!(r"\\?\{id}#{DISK}\{number}")))
    });
    named.collect()
}

/// Where the USB device of a node is: it can be asked of it or of its disk.
fn place_of(node: &Node) -> Option<[u32; 2]> {
    let is_storage = |node: &Node| node.service == "usbstor";
    let place = |node: &Node| node.own.map(|[_, place, controller]| [controller, place]);
    if is_storage(node) {
        return place(node);
    }
    let above = nodes::find(&node.parent).and_then(nodes::get)?;
    is_storage(&above).then(|| place(&above))?
}

/// Saves what is left and takes the letters of a stick, or of a disk, away. If something is open in any
/// of its drives, they all stay, and it is said in `veto`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Request_Device_EjectW(
    device: u32,
    veto: *mut u32,
    name: *mut u16,
    size: u32,
    _flags: u32,
) -> u32 {
    const SOMETHING_OPEN: u32 = 5;
    const READ_AND_WRITE: u32 = 0xC000_0000;
    // SAFETY: the caller gives them with that size, or null.
    unsafe {
        if !veto.is_null() {
            *veto = 0;
        }
        if !name.is_null() && size > 0 {
            *name = 0;
        }
    }
    nodes::refresh();
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    let Some(place) = place_of(&node) else {
        return NOT_REMOVABLE;
    };
    let drives = drives(place, READ_AND_WRITE);
    let give = |order: u32| drives.iter().all(|drive| drive.ask::<0>(order).is_some());
    if give(order::LOCK) && give(order::EJECT) {
        nodes::refresh();
        return SUCCESS;
    }
    if !veto.is_null() {
        // SAFETY: it is not null.
        unsafe { *veto = SOMETHING_OPEN };
    }
    REMOVE_VETOED
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Request_Device_Eject_ExW(
    device: u32,
    veto: *mut u32,
    name: *mut u16,
    size: u32,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Request_Device_EjectW(device, veto, name, size, flags) }
}
