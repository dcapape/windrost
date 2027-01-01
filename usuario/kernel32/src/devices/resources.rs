//! What a device has reserved: memory, ports and interrupt lines. `cfgmgr32` gives it with a handle
//! for each thing. Here they are the number of the device and the place of the resource, plus one.

use super::manager::{BUFFER_SMALL, INVALID_POINTER, SUCCESS};
use super::nodes;
use alloc::vec::Vec;
use comun::device::Region;

const INVALID_DEVICE: u32 = 0x05;
const NO_MORE_CONFIGURATIONS: u32 = 0x0E;
const NO_MORE_RESOURCES: u32 = 0x0F;
const INVALID_HANDLE: u32 = 0x08;

/// So that they are never zero, nor taken for a small number.
const MARK: u64 = 1 << 48;
const PLACE_BITS: u32 = 8;

mod kind {
    pub const ALL: u32 = 0;
    pub const MEMORY: u32 = 1;
    pub const PORTS: u32 = 2;
    pub const LINE: u32 = 4;
    /// Memory beyond 4 GB.
    pub const FAR_MEMORY: u32 = 7;
}

enum Resource {
    Region(Region),
    Line(u32),
}

impl Resource {
    fn kind(&self) -> u32 {
        match self {
            Self::Region(one) if one.is_ports != 0 => kind::PORTS,
            Self::Region(one) if one.start + one.size > 1 << 32 => kind::FAR_MEMORY,
            Self::Region(_) => kind::MEMORY,
            Self::Line(_) => kind::LINE,
        }
    }

    /// `MEM_DES`, `IO_DES` or `IRQ_DES_64`, without alternatives after it.
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut put = |numbers: &[u32]| {
            for number in numbers {
                bytes.extend(number.to_le_bytes());
            }
        };
        let halves = |number: u64| [number as u32, (number >> 32) as u32];
        match self {
            Self::Region(one) => {
                put(&[0, 0]);
                put(&halves(one.start));
                put(&halves(one.start + one.size - 1));
                put(match one.is_ports {
                    0 => &[0, 0],
                    _ => &[1],
                });
            }
            Self::Line(line) => {
                put(&[0, 0, 0, *line]);
                put(&halves(crate::system::processor_mask()));
            }
        }
        bytes
    }
}

fn all(device: u32) -> Option<Vec<Resource>> {
    let node = nodes::get(device)?;
    let regions = node.regions.iter().copied().map(Resource::Region);
    Some(regions.chain(node.line.map(Resource::Line)).collect())
}

/// The device and the resource of a handle.
fn split(handle: u64) -> (u32, usize) {
    let whole = handle & !MARK;
    let place = whole & ((1 << PLACE_BITS) - 1);
    ((whole >> PLACE_BITS) as u32, place as usize)
}

fn resource(handle: u64) -> Option<Resource> {
    let (device, place) = split(handle);
    let mut all = all(device)?;
    let at = place.checked_sub(1).filter(|&at| at < all.len())?;
    Some(all.swap_remove(at))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_First_Log_Conf(
    target: *mut u64,
    device: u32,
    flags: u32,
) -> u32 {
    /// What it has now, and what the firmware gave it, which is the same.
    const GIVEN: [u32; 2] = [2, 3];
    match all(device) {
        None => INVALID_DEVICE,
        Some(all) if all.is_empty() || !GIVEN.contains(&(flags & 7)) => NO_MORE_CONFIGURATIONS,
        Some(_) => {
            if !target.is_null() {
                unsafe { *target = MARK | u64::from(device) << PLACE_BITS };
            }
            SUCCESS
        }
    }
}

/// The next one after a resource, or the first one of a configuration.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Next_Res_Des(
    target: *mut u64,
    from: u64,
    wanted: u32,
    found: *mut u32,
    _flags: u32,
) -> u32 {
    if target.is_null() {
        return INVALID_POINTER;
    }
    let (device, place) = split(from);
    let Some(all) = all(device).filter(|_| from & MARK != 0) else {
        return INVALID_HANDLE;
    };
    let mut rest = all.iter().enumerate().skip(place);
    let is_it = |one: &(usize, &Resource)| wanted == kind::ALL || one.1.kind() == wanted;
    let Some((at, one)) = rest.find(is_it) else {
        return NO_MORE_RESOURCES;
    };
    unsafe {
        *target = MARK | u64::from(device) << PLACE_BITS | (at as u64 + 1);
        if !found.is_null() {
            *found = one.kind();
        }
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Res_Des_Data_Size(
    size: *mut u32,
    handle: u64,
    _flags: u32,
) -> u32 {
    match resource(handle) {
        Some(one) => {
            unsafe { *size = one.bytes().len() as u32 };
            SUCCESS
        }
        None => INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Res_Des_Data(
    handle: u64,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> u32 {
    let Some(one) = resource(handle) else {
        return INVALID_HANDLE;
    };
    let bytes = one.bytes();
    if target.is_null() {
        return INVALID_POINTER;
    }
    if (size as usize) < bytes.len() {
        return BUFFER_SMALL;
    }
    unsafe { target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    SUCCESS
}
