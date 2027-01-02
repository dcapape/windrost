//! The part of `cfgmgr32` that goes around the tree of devices.

use super::names::{self, Guid};
use super::nodes::{self, Node, ROOT};
use super::properties::{self, Key, Value};
use super::{install, saved};
use crate::error;
use crate::text::{pointer, to_wide, wide};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const SUCCESS: u32 = 0;
pub const INVALID_POINTER: u32 = 0x03;
const INVALID_FLAG: u32 = 0x04;
pub const INVALID_DEVICE: u32 = 0x05;
pub const NO_SUCH_DEVICE_NODE: u32 = 0x0D;
pub const BUFFER_SMALL: u32 = 0x1A;
pub const NO_SUCH_VALUE: u32 = 0x25;
pub const REMOVE_VETOED: u32 = 0x17;
const NOT_DISABLEABLE: u32 = 0x29;
/// The closest one that there is for what cannot be taken out.
pub const NOT_REMOVABLE: u32 = NO_SUCH_DEVICE_NODE;
pub const NO_SUCH_REGISTRY_KEY: u32 = 0x2E;
pub const NO_SUCH_DEVICE_INTERFACE: u32 = 0x37;

/// Copies something, with the size that it takes in the same place where the room came.
unsafe fn deliver(bytes: &[u8], target: *mut u8, size: *mut u32) -> u32 {
    unsafe {
        let room = core::mem::replace(&mut *size, bytes.len() as u32);
        if target.is_null() || (room as usize) < bytes.len() {
            return BUFFER_SMALL;
        }
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    SUCCESS
}

// --- The tree ---

/// Without a name, the root.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeW(
    device: *mut u32,
    name: *const u16,
    _flags: u32,
) -> u32 {
    if device.is_null() {
        return INVALID_POINTER;
    }
    nodes::refresh();
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    let name = if name.is_empty() { ROOT } else { &name };
    let found = nodes::find(name);
    unsafe { *device = found.unwrap_or(0) };
    match found {
        Some(_) => SUCCESS,
        None => NO_SUCH_DEVICE_NODE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNode_ExW(
    device: *mut u32,
    name: *const u16,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Locate_DevNodeW(device, name, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeA(
    device: *mut u32,
    name: *const u8,
    flags: u32,
) -> u32 {
    unsafe { CM_Locate_DevNodeW(device, pointer(&to_wide(name)), flags) }
}

/// Goes from one to another.
unsafe fn go(found: *mut u32, device: u32, to: impl FnOnce(&Node) -> Option<u32>) -> u32 {
    if found.is_null() {
        return INVALID_POINTER;
    }
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    let other = to(&node);
    unsafe { *found = other.unwrap_or(0) };
    match other {
        Some(_) => SUCCESS,
        None => NO_SUCH_DEVICE_NODE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Parent(found: *mut u32, device: u32, _flags: u32) -> u32 {
    unsafe { go(found, device, |node| nodes::find(&node.parent)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Child(found: *mut u32, device: u32, _flags: u32) -> u32 {
    let first = |node: &Node| Some(nodes::children(&node.id).first()?.0);
    unsafe { go(found, device, first) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Sibling(found: *mut u32, device: u32, _flags: u32) -> u32 {
    let next = |node: &Node| {
        // The root has nobody beside it.
        let all = match node.is_root() {
            true => Vec::new(),
            false => nodes::children(&node.parent),
        };
        let mut numbers = all.into_iter().map(|(number, _)| number);
        numbers.find(|&number| number > device)
    };
    unsafe { go(found, device, next) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Depth(depth: *mut u32, device: u32, _flags: u32) -> u32 {
    let Some(mut node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    let mut count = 0;
    while let Some(parent) = nodes::find(&node.parent).and_then(nodes::get) {
        (count, node) = (count + 1, parent);
    }
    unsafe { *depth = count };
    SUCCESS
}

/// They are all looked at again, and those that have no driver get one if there is one for them.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Reenumerate_DevNode(device: u32, _flags: u32) -> u32 {
    install::start_all(install::When::Asked);
    match nodes::get(device) {
        Some(_) => SUCCESS,
        None => INVALID_DEVICE,
    }
}

fn change(device: u32, action: impl FnOnce(&Node) -> saved::Result) -> u32 {
    const FAILURE: u32 = 0x13;
    const ACCESS_DENIED: u32 = 0x33;
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    let result = action(&node);
    nodes::refresh();
    match result {
        Ok(()) => SUCCESS,
        Err(install::NOT_DISABLEABLE) => NOT_DISABLEABLE,
        Err(error::ACCESS_DENIED) => ACCESS_DENIED,
        Err(error::BUSY) => REMOVE_VETOED,
        Err(_) => FAILURE,
    }
}

/// Those on which the computer depends, such as its disk, cannot be.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Disable_DevNode(device: u32, _flags: u32) -> u32 {
    change(device, install::disable)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Enable_DevNode(device: u32, _flags: u32) -> u32 {
    change(device, install::enable)
}

/// Starts it, if it was stopped.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Setup_DevNode(device: u32, _flags: u32) -> u32 {
    change(device, |node| match node.problem {
        nodes::problem::DISABLED => Ok(()),
        _ => install::enable(node),
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Uninstall_DevNode(device: u32, _flags: u32) -> u32 {
    change(device, install::uninstall)
}

// --- What each one is ---

unsafe fn give_name<T: Copy + Default>(
    device: u32,
    target: *mut T,
    size: u32,
    convert: impl Fn(u8) -> T,
) -> u32 {
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    if target.is_null() {
        return INVALID_POINTER;
    }
    let mut name: Vec<T> = node.id.bytes().map(convert).collect();
    // Here the size may not count the null, which is added if it fits.
    if (size as usize) < name.len() {
        return BUFFER_SMALL;
    }
    name.push(T::default());
    let fits = name.len().min(size as usize);
    unsafe { target.copy_from_nonoverlapping(name.as_ptr(), fits) };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDW(
    device: u32,
    target: *mut u16,
    size: u32,
    _flags: u32,
) -> u32 {
    unsafe { give_name(device, target, size, |c| c as u16) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_ExW(
    device: u32,
    target: *mut u16,
    size: u32,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Get_Device_IDW(device, target, size, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDA(
    device: u32,
    target: *mut u8,
    size: u32,
    _flags: u32,
) -> u32 {
    unsafe { give_name(device, target, size, |c| c) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_Size(
    size: *mut u32,
    device: u32,
    _flags: u32,
) -> u32 {
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    unsafe { *size = node.id.len() as u32 };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Status(
    status: *mut u32,
    problem: *mut u32,
    device: u32,
    _flags: u32,
) -> u32 {
    if status.is_null() || problem.is_null() {
        return INVALID_POINTER;
    }
    let Some(node) = nodes::get(device) else {
        return NO_SUCH_DEVICE_NODE;
    };
    unsafe { (*status, *problem) = (properties::status(&node), node.problem) };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Status_Ex(
    status: *mut u32,
    problem: *mut u32,
    device: u32,
    flags: u32,
    _machine: u64,
) -> u32 {
    unsafe { CM_Get_DevNode_Status(status, problem, device, flags) }
}

/// `CM_Get_DevNode_Registry_PropertyW` and `A`.
macro_rules! registry_properties {
    ($($name:ident: $is_wide:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            device: u32,
            property: u32,
            kind: *mut u32,
            target: *mut u8,
            size: *mut u32,
            _flags: u32,
        ) -> u32 {
            let Some(node) = nodes::get(device) else {
                return INVALID_DEVICE;
            };
            let number = property.checked_sub(1);
            let Some(value) = number.and_then(|one| properties::by_number(&node, one)) else {
                return NO_SUCH_VALUE;
            };
            if !kind.is_null() {
                unsafe { *kind = value.registry_kind() };
            }
            unsafe { deliver(&value.bytes($is_wide), target, size) }
        }
    )* };
}

registry_properties! {
    CM_Get_DevNode_Registry_PropertyW: true;
    CM_Get_DevNode_Registry_PropertyA: false;
}

pub unsafe fn deliver_value(
    value: Option<Value>,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let Some(value) = value else {
        unsafe { (*kind, *size) = (0, 0) };
        return NO_SUCH_VALUE;
    };
    unsafe {
        *kind = value.property_kind();
        deliver(&value.bytes(true), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_PropertyW(
    device: u32,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if key.is_null() || kind.is_null() || size.is_null() {
        return INVALID_POINTER;
    }
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    unsafe { deliver_value(properties::by_key(&node, &*key), kind, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Property_Keys(
    device: u32,
    target: *mut Key,
    count: *mut u32,
    _flags: u32,
) -> u32 {
    let Some(node) = nodes::get(device) else {
        return INVALID_DEVICE;
    };
    let keys = properties::keys(&node);
    unsafe {
        let room = core::mem::replace(&mut *count, keys.len() as u32);
        if target.is_null() || (room as usize) < keys.len() {
            return BUFFER_SMALL;
        }
        target.copy_from_nonoverlapping(keys.as_ptr(), keys.len());
    }
    SUCCESS
}

// --- The classes ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Enumerate_Classes(at: u32, target: *mut Guid, _flags: u32) -> u32 {
    match names::all().get(at as usize) {
        Some(class) => {
            unsafe { *target = class.id };
            SUCCESS
        }
        None => NO_SUCH_VALUE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Class_PropertyW(
    id: *const Guid,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if id.is_null() || key.is_null() || kind.is_null() || size.is_null() {
        return INVALID_POINTER;
    }
    unsafe {
        let Some(class) = names::find(*id) else {
            return NO_SUCH_REGISTRY_KEY;
        };
        deliver_value(properties::of_class(class, &*key), kind, target, size)
    }
}

// --- The lists ---

/// The IDs that a filter lets through, one after another. `None` if the flags are not known.
unsafe fn listed(filter: *const u16, flags: u32) -> Option<Vec<u16>> {
    const BUS: u32 = 0x1;
    const SERVICE: u32 = 0x2;
    const BELOW: u32 = 0x20;
    const PRESENT: u32 = 0x100;
    const CLASS: u32 = 0x200;
    let filter = String::from_utf16_lossy(unsafe { wide(filter) });
    let is_it = |node: &Node| {
        Some(match flags & !PRESENT {
            0 => true,
            // It can also bring the part of the ID that goes after it.
            BUS => {
                let start = node.id.get(..filter.len());
                start.is_some_and(|start| start.eq_ignore_ascii_case(&filter))
                    && node.id[filter.len()..].starts_with('\\')
            }
            SERVICE => node.service.eq_ignore_ascii_case(&filter),
            BELOW => node.parent.eq_ignore_ascii_case(&filter),
            CLASS => {
                let id = node.class.map(|class| properties::id_text(&class.id));
                id.is_some_and(|id| id.eq_ignore_ascii_case(&filter))
            }
            _ => return None,
        })
    };
    nodes::refresh();
    let mut list = Vec::new();
    for (_, node) in nodes::all() {
        let node: Arc<Node> = node;
        if is_it(&node)? {
            list.extend(node.id.encode_utf16().chain([0]));
        }
    }
    list.push(0);
    Some(list)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_List_SizeW(
    size: *mut u32,
    filter: *const u16,
    flags: u32,
) -> u32 {
    match unsafe { listed(filter, flags) } {
        Some(list) => {
            unsafe { *size = list.len() as u32 };
            SUCCESS
        }
        None => INVALID_FLAG,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_ListW(
    filter: *const u16,
    target: *mut u16,
    size: u32,
    flags: u32,
) -> u32 {
    if target.is_null() || size == 0 {
        return INVALID_POINTER;
    }
    let Some(list) = (unsafe { listed(filter, flags) }) else {
        return INVALID_FLAG;
    };
    unsafe { *target = 0 };
    if (size as usize) < list.len() {
        return BUFFER_SMALL;
    }
    unsafe { target.copy_from_nonoverlapping(list.as_ptr(), list.len()) };
    SUCCESS
}

/// The Windows error that corresponds to one of these, or the given one if there is none.
#[unsafe(no_mangle)]
pub extern "system" fn CM_MapCrToWin32Err(result: u32, other: u32) -> u32 {
    match result {
        SUCCESS => 0,
        BUFFER_SMALL => error::INSUFFICIENT_BUFFER,
        INVALID_POINTER | INVALID_DEVICE => error::INVALID_PARAMETER,
        NO_SUCH_DEVICE_NODE | NO_SUCH_VALUE | NO_SUCH_DEVICE_INTERFACE => error::NOT_FOUND,
        NO_SUCH_REGISTRY_KEY => error::FILE_NOT_FOUND,
        _ => other,
    }
}
