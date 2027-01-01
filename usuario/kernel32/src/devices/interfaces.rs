//! How programs find the devices that they can open: `setupapi` and `cfgmgr32` give, for a class of
//! interface, the names that `CreateFile` takes.

use super::manager::{
    BUFFER_SMALL, INVALID_POINTER, NO_SUCH_DEVICE_INTERFACE, NO_SUCH_VALUE, SUCCESS,
};
use super::names::Guid;
use super::nodes::{self, Node};
use super::properties::{INSTANCE, Key, Value, id_text};
use super::setup::{INVALID_USER_BUFFER, Info, fill, member, with_list};
use super::{NO_SUCH_INTERFACE, setup};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, TRUE, error, fail};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// `SP_DEVICE_INTERFACE_DATA`.
#[repr(C)]
pub struct Interface {
    size: u32,
    class: Guid,
    flags: u32,
    /// The number of its device and, in the high half, its place among those that it has.
    reserved: u64,
}

const ACTIVE: u32 = 1;

fn is_right(target: *const Interface) -> bool {
    // SAFETY: the caller gives one, or nothing.
    let size = unsafe { target.as_ref() }.map(|one| one.size as usize);
    size == Some(size_of::<Interface>())
}

unsafe fn write(target: *mut Interface, class: Guid, (number, at): (u32, usize)) {
    // SAFETY: `is_right` has looked at it.
    unsafe {
        (*target).class = class;
        (*target).flags = ACTIVE;
        (*target).reserved = u64::from(number) | (at as u64) << 32;
    }
}

/// `info`: only those of that device.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiEnumDeviceInterfaces(
    list: u64,
    info: *const Info,
    class: *const Guid,
    at: u32,
    target: *mut Interface,
) -> Bool {
    if !is_right(target) {
        return fail(INVALID_USER_BUFFER);
    }
    // SAFETY: the caller gives one, or nothing.
    let Some(&class) = (unsafe { class.as_ref() }) else {
        return fail(error::INVALID_PARAMETER);
    };
    if !info.is_null() && unsafe { member(list, info) }.is_none() {
        return 0;
    }
    let only = unsafe { info.as_ref() }.map(|info| info.number);
    let members = with_list(list, |list| match list.has_interfaces {
        true => list.members.clone(),
        false => Vec::new(),
    });
    let Some(members) = members else {
        return 0;
    };
    let members = members.into_iter();
    let wanted = members.filter(|number| only.is_none_or(|only| only == *number));
    let mut found = Vec::new();
    for (number, node) in wanted.filter_map(|number| Some((number, nodes::get(number)?))) {
        let own = node.interfaces.iter().enumerate();
        let same = own.filter(|(_, one)| one.0 == class);
        found.extend(same.map(|(at, _)| (number, at)));
    }
    match found.get(at as usize) {
        Some(&one) => {
            unsafe { write(target, class, one) };
            TRUE
        }
        None => fail(error::NO_MORE_ITEMS),
    }
}

/// The device of one of them, and its name.
unsafe fn opened(list: u64, from: *const Interface) -> Option<(u32, Arc<Node>, Guid, String)> {
    if !is_right(from) {
        fail(INVALID_USER_BUFFER);
        return None;
    }
    let reserved = unsafe { (*from).reserved };
    let (number, at) = (reserved as u32, (reserved >> 32) as usize);
    let is_member = with_list(list, |list| list.members.contains(&number))?;
    let node = nodes::get(number).filter(|_| is_member);
    let found = node.and_then(|node| {
        let (class, path) = node.interfaces.get(at)?.clone();
        Some((number, node, class, path))
    });
    if found.is_none() {
        fail(NO_SUCH_INTERFACE);
    }
    found
}

/// What a driver keeps of one of them (`IoOpenDeviceInterfaceRegistryKey`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInterfaceRegKey(
    list: u64,
    from: *const Interface,
    _reserved: u32,
    access: u32,
) -> u64 {
    const CLASSES: &str = r"SYSTEM\CurrentControlSet\Control\DeviceClasses";
    let Some((_, _, class, path)) = (unsafe { opened(list, from) }) else {
        return u64::MAX;
    };
    // After the GUID there may be something of the driver.
    let own = path.trim_start_matches(r"\\?\");
    let (device, rest) = own.split_once('\\').unwrap_or((own, ""));
    let class = id_text(&class);
    let path = format!(r"{CLASSES}\{class}\##?#{device}\#{rest}\Device Parameters");
    setup::give_key(Ok(path), access)
}

/// `SetupDiGetDeviceInterfaceDetailW` and `A`: a number with the size, and the name behind it.
macro_rules! details {
    ($($name:ident: $is_wide:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            list: u64,
            from: *const Interface,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
            info: *mut Info,
        ) -> Bool {
            const HEAD: usize = 4;
            // What the structure takes up, with the first letter and what is left to align it.
            const SIZE: u32 = 8;
            // SAFETY: the caller gives them with that size, or null.
            unsafe {
                let Some((number, node, _, path)) = opened(list, from) else {
                    return 0;
                };
                let has_target = !target.is_null();
                if has_target != (size != 0)
                    || has_target && target.cast::<u32>().read_unaligned() != SIZE
                {
                    return fail(INVALID_USER_BUFFER);
                }
                if !info.is_null() {
                    if (*info).size as usize != size_of::<Info>() {
                        return fail(INVALID_USER_BUFFER);
                    }
                    fill(info, number, &node);
                }
                let bytes = Value::Text(path).bytes($is_wide);
                let whole = HEAD + bytes.len();
                if !needed.is_null() {
                    *needed = whole as u32;
                }
                if (size as usize) < whole {
                    return fail(error::INSUFFICIENT_BUFFER);
                }
                target.add(HEAD).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            }
            TRUE
        }
    )* };
}

details! {
    SetupDiGetDeviceInterfaceDetailW: true;
    SetupDiGetDeviceInterfaceDetailA: false;
}

/// The device that is opened with that name.
fn by_path(path: &str) -> Option<((u32, usize), Arc<Node>, Guid)> {
    let mut all = nodes::all().into_iter();
    all.find_map(|(number, node)| {
        let mut own = node.interfaces.iter();
        let at = own.position(|(_, own)| own.eq_ignore_ascii_case(path))?;
        let class = node.interfaces[at].0;
        Some(((number, at), node, class))
    })
}

/// Adds its device to the list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInterfaceW(
    list: u64,
    path: *const u16,
    _flags: u32,
    target: *mut Interface,
) -> Bool {
    if !target.is_null() && !is_right(target) {
        return fail(INVALID_USER_BUFFER);
    }
    nodes::refresh();
    let path = String::from_utf16_lossy(unsafe { wide(path) });
    let Some((one, _, class)) = by_path(&path) else {
        return fail(NO_SUCH_INTERFACE);
    };
    let add = |list: &mut setup::List| {
        list.has_interfaces = true;
        if !list.members.contains(&one.0) {
            list.members.push(one.0);
        }
    };
    if with_list(list, add).is_none() {
        return 0;
    }
    if !target.is_null() {
        unsafe { write(target, class, one) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInterfaceA(
    list: u64,
    path: *const u8,
    flags: u32,
    target: *mut Interface,
) -> Bool {
    unsafe { SetupDiOpenDeviceInterfaceW(list, pointer(&to_wide(path)), flags, target) }
}

/// What is known of the interface itself: the rest is of its device.
fn property(node: &Node, class: Guid, asked: &Key) -> Option<Value> {
    const OF_INTERFACE: Guid = Guid(
        0x026E_516E,
        0xB814,
        0x414B,
        [0x83, 0xCD, 0x85, 0x6D, 0x6F, 0xEF, 0x48, 0x22],
    );
    match (asked.set, asked.number) {
        _ if *asked == INSTANCE => Some(Value::Text(node.id.clone())),
        (OF_INTERFACE, 3) => Some(Value::Truth(true)),
        (OF_INTERFACE, 4) => Some(Value::Id(class)),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInterfacePropertyW(
    list: u64,
    from: *const Interface,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    _flags: u32,
) -> Bool {
    let Some((_, node, class, _)) = (unsafe { opened(list, from) }) else {
        return 0;
    };
    unsafe {
        let value = property(&node, class, &*key);
        setup::deliver_value(value, kind, target, size, needed)
    }
}

// --- `cfgmgr32` ---

/// The names of those of a class, one after another. `device`: only that one.
unsafe fn listed(class: *const Guid, device: *const u16) -> Vec<u16> {
    let device = String::from_utf16_lossy(unsafe { wide(device) });
    nodes::refresh();
    let mut list = Vec::new();
    for (_, node) in nodes::all() {
        if !device.is_empty() && !node.id.eq_ignore_ascii_case(&device) {
            continue;
        }
        for (own, path) in &node.interfaces {
            // SAFETY: the caller guarantees it.
            if unsafe { class.as_ref() } == Some(own) {
                list.extend(path.encode_utf16().chain([0]));
            }
        }
    }
    list.push(0);
    list
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_List_SizeW(
    size: *mut u32,
    class: *const Guid,
    device: *const u16,
    _flags: u32,
) -> u32 {
    if size.is_null() || class.is_null() {
        return INVALID_POINTER;
    }
    unsafe { *size = listed(class, device).len() as u32 };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_ListW(
    class: *const Guid,
    device: *const u16,
    target: *mut u16,
    size: u32,
    _flags: u32,
) -> u32 {
    if target.is_null() || class.is_null() {
        return INVALID_POINTER;
    }
    let list = unsafe { listed(class, device) };
    if (size as usize) < list.len() {
        return BUFFER_SMALL;
    }
    // SAFETY: the caller says how much fits.
    unsafe { target.copy_from_nonoverlapping(list.as_ptr(), list.len()) };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_Interface_PropertyW(
    path: *const u16,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if path.is_null() || key.is_null() || kind.is_null() || size.is_null() {
        return INVALID_POINTER;
    }
    let path = String::from_utf16_lossy(unsafe { wide(path) });
    let Some((_, node, class)) = by_path(&path) else {
        return NO_SUCH_DEVICE_INTERFACE;
    };
    // SAFETY: they are not null.
    unsafe {
        match property(&node, class, &*key) {
            None => NO_SUCH_VALUE,
            value => super::manager::deliver_value(value, kind, target, size),
        }
    }
}
