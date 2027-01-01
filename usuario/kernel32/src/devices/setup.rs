//! The part of `setupapi` that lists the devices and says what each one is.

use super::choosing::Drivers;
use super::install;
use super::names::{self, Class, Guid};
use super::nodes::{self, Node};
use super::properties::{self, Key, Value};
use super::saved;
use super::{NO_SUCH_CLASS, NO_SUCH_DEVICE};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, TRUE, error, fail};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;

pub const INVALID_USER_BUFFER: u32 = 1784;
const INVALID_CLASS: u32 = 0xE000_0206;

/// `SP_DEVINFO_DATA`.
#[repr(C)]
pub struct Info {
    pub size: u32,
    class: Guid,
    pub number: u32,
    reserved: u64,
}

pub struct List {
    handle: u64,
    class: Guid,
    pub members: Vec<u32>,
    /// What `SetupDiSetClassInstallParams` has left for a device: the function that it is for, and
    /// what it has to become.
    change: Option<(u32, [u32; 2])>,
    /// Those that can be chosen for each device.
    pub drivers: BTreeMap<u32, Drivers>,
    /// It is of what can be opened.
    pub has_interfaces: bool,
}

static LISTS: Lock<Vec<List>> = Lock::new(Vec::new());

fn keep(class: Guid, members: Vec<u32>) -> u64 {
    let mut lists = LISTS.lock();
    // As with the handles, so that nobody mistakes it for a small number.
    let last = lists.iter().map(|one| one.handle).max().unwrap_or(0x1000);
    let handle = last + 4;
    lists.push(List {
        handle,
        class,
        members,
        change: None,
        drivers: BTreeMap::new(),
        has_interfaces: false,
    });
    handle
}

pub fn with_list<T>(handle: u64, action: impl FnOnce(&mut List) -> T) -> Option<T> {
    let mut lists = LISTS.lock();
    let list = lists.iter_mut().find(|one| one.handle == handle);
    if list.is_none() {
        fail(error::INVALID_HANDLE);
    }
    list.map(action)
}

/// The device of an element of a list. It fails if it is not one.
pub unsafe fn member(list: u64, info: *const Info) -> Option<Arc<Node>> {
    if info.is_null() || unsafe { (*info).size } as usize != size_of::<Info>() {
        fail(INVALID_USER_BUFFER);
        return None;
    }
    let number = unsafe { (*info).number };
    if !with_list(list, |list| list.members.contains(&number))? {
        fail(error::INVALID_PARAMETER);
        return None;
    }
    let node = nodes::get(number);
    if node.is_none() {
        fail(NO_SUCH_DEVICE);
    }
    node
}

pub unsafe fn fill(target: *mut Info, number: u32, node: &Node) {
    unsafe {
        (*target).class = node.class.map_or(Guid::NONE, |class| class.id);
        (*target).number = number;
        (*target).reserved = 0;
    }
}

/// Copies an answer with the convention of this library: the size that it takes goes apart.
unsafe fn deliver(
    bytes: &[u8],
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    small: u32,
) -> Result<(), u32> {
    unsafe {
        if !needed.is_null() {
            *needed = bytes.len() as u32;
        }
        if target.is_null() || (size as usize) < bytes.len() {
            return Err(small);
        }
        target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    Ok(())
}

fn finished(result: Result<(), u32>) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(code) => fail(code),
    }
}

unsafe fn deliver_text(text: &str, target: *mut u16, size: u32, needed: *mut u32) -> Bool {
    let bytes = Value::Text(text.into()).bytes(true);
    let mut bytes_needed = 0;
    let result = unsafe {
        let small = error::INSUFFICIENT_BUFFER;
        deliver(
            &bytes,
            target.cast(),
            size.saturating_mul(2),
            &mut bytes_needed,
            small,
        )
    };
    if !needed.is_null() {
        unsafe { *needed = bytes_needed / 2 };
    }
    finished(result)
}

unsafe fn deliver_narrow(text: &str, target: *mut u8, size: u32, needed: *mut u32) -> Bool {
    let bytes = Value::Text(text.into()).bytes(false);
    finished(unsafe { deliver(&bytes, target, size, needed, error::INSUFFICIENT_BUFFER) })
}

// --- The lists ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsW(
    class: *const Guid,
    from: *const u16,
    _window: u64,
    flags: u32,
) -> u64 {
    const ALL_CLASSES: u32 = 0x04;
    const INTERFACES: u32 = 0x10;
    let class = unsafe { class.as_ref() }.filter(|_| flags & ALL_CLASSES == 0);
    if class.is_none() && flags & ALL_CLASSES == 0 {
        fail(error::INVALID_PARAMETER);
        return u64::MAX;
    }
    let has_interfaces = flags & INTERFACES != 0;
    nodes::refresh();
    let from = String::from_utf16_lossy(unsafe { wide(from) });
    let is_wanted = |node: &Node| {
        // The root of the tree is never in a list.
        const ROOT: &str = r"HTREE\ROOT\0";
        if node.id == ROOT {
            return false;
        }
        // In a list of what can be opened, it is the class of the interface.
        let own = match has_interfaces {
            true => node.interfaces.iter().map(|one| one.0).collect(),
            false => node.class.map(|one| one.id).into_iter().collect::<Vec<_>>(),
        };
        if has_interfaces && own.is_empty() {
            return false;
        }
        let is_class = class.is_none_or(|id| own.contains(id));
        // It can also be a whole ID.
        let is_from = from.is_empty()
            || node.bus_name().eq_ignore_ascii_case(&from)
            || node.id.eq_ignore_ascii_case(&from);
        is_class && is_from
    };
    let all = nodes::all().into_iter();
    let found = all.filter(|(_, node)| is_wanted(node));
    let members = found.map(|(number, _)| number).collect();
    let class = class.filter(|_| !has_interfaces);
    let list = keep(class.copied().unwrap_or(Guid::NONE), members);
    with_list(list, |list| list.has_interfaces = has_interfaces);
    list
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsA(
    class: *const Guid,
    from: *const u8,
    window: u64,
    flags: u32,
) -> u64 {
    unsafe {
        let from = to_wide(from);
        SetupDiGetClassDevsW(class, pointer(&from), window, flags)
    }
}

/// `list`: one to which they are added, if there is one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsExW(
    class: *const Guid,
    from: *const u16,
    window: u64,
    flags: u32,
    list: u64,
    _machine: *const u16,
    _reserved: u64,
) -> u64 {
    let new = unsafe { SetupDiGetClassDevsW(class, from, window, flags) };
    if new == u64::MAX || list == 0 {
        return new;
    }
    let members = with_list(new, |new| core::mem::take(&mut new.members));
    SetupDiDestroyDeviceInfoList(new);
    let add = |list: &mut List| {
        list.has_interfaces |= flags & 0x10 != 0;
        for one in members.unwrap_or_default() {
            if !list.members.contains(&one) {
                list.members.push(one);
            }
        }
    };
    with_list(list, add).map_or(u64::MAX, |()| list)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDevsExA(
    class: *const Guid,
    from: *const u8,
    window: u64,
    flags: u32,
    list: u64,
    _machine: *const u8,
    reserved: u64,
) -> u64 {
    unsafe {
        let from = to_wide(from);
        let none = core::ptr::null();
        SetupDiGetClassDevsExW(class, pointer(&from), window, flags, list, none, reserved)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoList(class: *const Guid, _window: u64) -> u64 {
    keep(
        unsafe { class.as_ref() }.copied().unwrap_or(Guid::NONE),
        Vec::new(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoListExW(
    class: *const Guid,
    window: u64,
    _machine: u64,
    _reserved: u64,
) -> u64 {
    unsafe { SetupDiCreateDeviceInfoList(class, window) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCreateDeviceInfoListExA(
    class: *const Guid,
    window: u64,
    _machine: u64,
    _reserved: u64,
) -> u64 {
    unsafe { SetupDiCreateDeviceInfoList(class, window) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupDiDestroyDeviceInfoList(list: u64) -> Bool {
    if with_list(list, |_| ()).is_none() {
        return 0;
    }
    LISTS.lock().retain(|one| one.handle != list);
    TRUE
}

/// `SP_DEVINFO_LIST_DETAIL_DATA_W`.
#[repr(C)]
pub struct ListDetail {
    size: u32,
    class: Guid,
    machine: u64,
    machine_name: [u16; 263],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInfoListDetailW(
    list: u64,
    target: *mut ListDetail,
) -> Bool {
    if target.is_null() || unsafe { (*target).size } as usize != size_of::<ListDetail>() {
        return fail(INVALID_USER_BUFFER);
    }
    let Some(class) = with_list(list, |list| list.class) else {
        return 0;
    };
    unsafe {
        *target = ListDetail {
            size: size_of::<ListDetail>() as u32,
            class,
            machine: 0,
            machine_name: [0; 263],
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInfoListClass(list: u64, target: *mut Guid) -> Bool {
    const NO_ASSOCIATED_CLASS: u32 = 0xE000_0200;
    match with_list(list, |list| list.class) {
        None => 0,
        Some(Guid::NONE) => fail(NO_ASSOCIATED_CLASS),
        Some(class) => {
            unsafe { *target = class };
            TRUE
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiEnumDeviceInfo(list: u64, at: u32, target: *mut Info) -> Bool {
    if target.is_null() || unsafe { (*target).size } as usize != size_of::<Info>() {
        return fail(INVALID_USER_BUFFER);
    }
    let Some(number) = with_list(list, |list| list.members.get(at as usize).copied()) else {
        return 0;
    };
    let Some(number) = number else {
        return fail(error::NO_MORE_ITEMS);
    };
    // If it has been unplugged in the meantime, it is still in its place, without anything.
    let node = nodes::get(number).unwrap_or_default();
    unsafe { fill(target, number, &node) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInfoW(
    list: u64,
    id: *const u16,
    _window: u64,
    _flags: u32,
    target: *mut Info,
) -> Bool {
    if !target.is_null() && unsafe { (*target).size } as usize != size_of::<Info>() {
        return fail(INVALID_USER_BUFFER);
    }
    let id = String::from_utf16_lossy(unsafe { wide(id) });
    let id = if id.is_empty() { nodes::ROOT } else { &id };
    let found = nodes::find(id);
    let Some((number, node)) = found.and_then(|number| Some((number, nodes::get(number)?))) else {
        return fail(NO_SUCH_DEVICE);
    };
    let add = |list: &mut List| {
        if !list.members.contains(&number) {
            list.members.push(number);
        }
    };
    if with_list(list, add).is_none() {
        return 0;
    }
    if !target.is_null() {
        unsafe { fill(target, number, &node) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDeviceInfoA(
    list: u64,
    id: *const u8,
    window: u64,
    flags: u32,
    target: *mut Info,
) -> Bool {
    unsafe { SetupDiOpenDeviceInfoW(list, pointer(&to_wide(id)), window, flags, target) }
}

/// Only takes it out of the list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiDeleteDeviceInfo(list: u64, info: *const Info) -> Bool {
    if unsafe { member(list, info) }.is_none() {
        return 0;
    }
    let number = unsafe { (*info).number };
    with_list(list, |list| list.members.retain(|&one| one != number));
    TRUE
}

// --- What each one is ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInstanceIdW(
    list: u64,
    info: *const Info,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match unsafe { member(list, info) } {
        Some(node) => unsafe { deliver_text(&node.id, target, size, needed) },
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDeviceInstanceIdA(
    list: u64,
    info: *const Info,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match unsafe { member(list, info) } {
        Some(node) => unsafe { deliver_narrow(&node.id, target, size, needed) },
        None => 0,
    }
}

/// The settings of a device, or those of its driver.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiOpenDevRegKey(
    list: u64,
    info: *const Info,
    scope: u32,
    _profile: u32,
    which: u32,
    access: u32,
) -> u64 {
    const GLOBAL: u32 = 1;
    const OF_DEVICE: u32 = 1;
    const OF_DRIVER: u32 = 2;
    const NO_KEY: u32 = 0xE000_0204;
    let Some(node) = (unsafe { member(list, info) }) else {
        return INVALID_HANDLE;
    };
    let path = match which {
        // Those of each hardware profile are not there.
        _ if scope != GLOBAL => Err(NO_KEY),
        OF_DEVICE => Ok(format!(r"{}\{}\Device Parameters", install::ENUM, node.id)),
        OF_DRIVER => match &node.installed {
            Some(installed) => Ok(format!(r"{}\{}", install::CLASS, installed.key)),
            None => Err(NO_KEY),
        },
        _ => Err(error::INVALID_PARAMETER),
    };
    give_key(path, access)
}

/// The key, or an invalid handle with its error.
pub fn give_key(path: saved::Result<String>, access: u32) -> u64 {
    match path.and_then(|path| saved::Key::open_for(saved::MACHINE, &path, access)) {
        Ok(key) => key,
        Err(error) => {
            fail(error);
            INVALID_HANDLE
        }
    }
}

const INVALID_HANDLE: u64 = u64::MAX;

/// `SetupDiGetDeviceRegistryPropertyW` and `A`.
macro_rules! registry_properties {
    ($($name:ident: $is_wide:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            list: u64,
            info: *const Info,
            property: u32,
            kind: *mut u32,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> Bool {
            let Some(node) = (unsafe { member(list, info) }) else {
                return 0;
            };
            let Some(value) = properties::by_number(&node, property) else {
                return fail(error::INVALID_DATA);
            };
            if !kind.is_null() {
                unsafe { *kind = value.registry_kind() };
            }
            let (bytes, small) = (value.bytes($is_wide), error::INSUFFICIENT_BUFFER);
            finished(unsafe { deliver(&bytes, target, size, needed, small) })
        }
    )* };
}

registry_properties! {
    SetupDiGetDeviceRegistryPropertyW: true;
    SetupDiGetDeviceRegistryPropertyA: false;
}

/// The same as in the others, for the properties with a key.
pub unsafe fn deliver_value(
    value: Option<Value>,
    kind: *mut u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    let Some(value) = value else {
        return fail(error::NOT_FOUND);
    };
    if !kind.is_null() {
        unsafe { *kind = value.property_kind() };
    }
    let (bytes, small) = (value.bytes(true), error::INSUFFICIENT_BUFFER);
    finished(unsafe { deliver(&bytes, target, size, needed, small) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDevicePropertyW(
    list: u64,
    info: *const Info,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    _flags: u32,
) -> Bool {
    let Some(node) = (unsafe { member(list, info) }) else {
        return 0;
    };
    unsafe { deliver_value(properties::by_key(&node, &*key), kind, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetDevicePropertyKeys(
    list: u64,
    info: *const Info,
    target: *mut Key,
    size: u32,
    needed: *mut u32,
    _flags: u32,
) -> Bool {
    let Some(node) = (unsafe { member(list, info) }) else {
        return 0;
    };
    let keys = properties::keys(&node);
    unsafe {
        if !needed.is_null() {
            *needed = keys.len() as u32;
        }
        if target.is_null() || (size as usize) < keys.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(keys.as_ptr(), keys.len());
    }
    TRUE
}

// --- Changing them ---

const PROPERTY_CHANGE: u32 = 0x12;

/// `SP_CLASSINSTALL_HEADER`: its size, and the function that it is for. Behind it, for the only one
/// that is known (`SP_PROPCHANGE_PARAMS`), what it has to become.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiSetClassInstallParamsW(
    list: u64,
    info: *const Info,
    parameters: *const u32,
    size: u32,
) -> Bool {
    const HEAD: u32 = 8;
    const WHOLE: u32 = 20;
    // Without a device, they are for the whole list: nobody uses them.
    let number = match unsafe { info.as_ref() } {
        Some(info) if unsafe { member(list, info) }.is_some() => info.number,
        Some(_) => return 0,
        None => 0,
    };
    if parameters.is_null() {
        with_list(list, |list| list.change = None);
        return TRUE;
    }
    // SAFETY: the caller says how much there is.
    let change = unsafe {
        if size < HEAD || *parameters != HEAD {
            return fail(INVALID_USER_BUFFER);
        }
        match *parameters.add(1) {
            PROPERTY_CHANGE if size < WHOLE => return fail(INVALID_USER_BUFFER),
            PROPERTY_CHANGE => [PROPERTY_CHANGE, *parameters.add(2)],
            other => [other, 0],
        }
    };
    with_list(list, |list| list.change = Some((number, change))).map_or(0, |()| TRUE)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiSetClassInstallParamsA(
    list: u64,
    info: *const Info,
    parameters: *const u32,
    size: u32,
) -> Bool {
    unsafe { SetupDiSetClassInstallParamsW(list, info, parameters, size) }
}

/// Of `function`, the ones that change something. The drivers that are part of the kernel cannot be
/// removed or changed for others.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiCallClassInstaller(
    function: u32,
    list: u64,
    info: *const Info,
) -> Bool {
    const REMOVE: u32 = 0x05;
    const ENABLE: u32 = 1;
    const DISABLE: u32 = 2;
    const RESTART: u32 = 3;
    const START: u32 = 4;
    const STOP: u32 = 5;
    let Some(node) = (unsafe { member(list, info) }) else {
        return 0;
    };
    let number = unsafe { (*info).number };
    let change = with_list(list, |list| list.change).flatten();
    let change = change.filter(|one| one.0 == number).map(|one| one.1);
    let result = match (function, change) {
        (REMOVE, _) => install::uninstall(&node),
        (PROPERTY_CHANGE, Some([PROPERTY_CHANGE, to])) => match to {
            _ if node.installed.is_none() && node.own.is_none() => Err(install::NOT_DISABLEABLE),
            ENABLE | START => install::enable(&node),
            DISABLE | STOP => install::disable(&node),
            RESTART => install::restart(&node),
            _ => Err(error::INVALID_PARAMETER),
        },
        (PROPERTY_CHANGE, _) => Err(error::INVALID_PARAMETER),
        _ => Err(error::NOT_SUPPORTED),
    };
    nodes::refresh();
    finished(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiChangeState(list: u64, info: *const Info) -> Bool {
    unsafe { SetupDiCallClassInstaller(PROPERTY_CHANGE, list, info) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiRemoveDevice(list: u64, info: *const Info) -> Bool {
    const REMOVE: u32 = 0x05;
    unsafe { SetupDiCallClassInstaller(REMOVE, list, info) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiRestartDevices(list: u64, info: *const Info) -> Bool {
    let Some(node) = (unsafe { member(list, info) }) else {
        return 0;
    };
    let result = install::restart(&node);
    nodes::refresh();
    finished(result)
}

// --- The classes ---

fn by_id(id: *const Guid) -> Option<&'static Class> {
    // SAFETY: whoever calls gives a valid one, or none.
    let id = unsafe { id.as_ref() }?;
    names::find(*id)
}

unsafe fn deliver_classes(
    found: impl Iterator<Item = &'static Class>,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
) -> Bool {
    let found: Vec<Guid> = found.map(|class| class.id).collect();
    unsafe {
        if !needed.is_null() {
            *needed = found.len() as u32;
        }
        let fits = found.len().min(size as usize);
        if !target.is_null() {
            target.copy_from_nonoverlapping(found.as_ptr(), fits);
        }
        if fits < found.len() || target.is_null() && !found.is_empty() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiBuildClassInfoList(
    _flags: u32,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { deliver_classes(names::all().into_iter(), target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiBuildClassInfoListExW(
    flags: u32,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
    _machine: u64,
    _reserved: u64,
) -> Bool {
    unsafe { SetupDiBuildClassInfoList(flags, target, size, needed) }
}

/// The classes with that name: none, or one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameW(
    name: *const u16,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
) -> Bool {
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    let classes = names::all().into_iter();
    let found = classes.filter(|class| class.name.eq_ignore_ascii_case(&name));
    unsafe { deliver_classes(found, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameA(
    name: *const u8,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { SetupDiClassGuidsFromNameW(pointer(&to_wide(name)), target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassGuidsFromNameExW(
    name: *const u16,
    target: *mut Guid,
    size: u32,
    needed: *mut u32,
    _machine: *const u16,
    _reserved: u64,
) -> Bool {
    unsafe { SetupDiClassGuidsFromNameW(name, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassNameFromGuidW(
    id: *const Guid,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match by_id(id) {
        Some(class) => unsafe { deliver_text(class.name, target, size, needed) },
        None => fail(NO_SUCH_CLASS),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassNameFromGuidA(
    id: *const Guid,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match by_id(id) {
        Some(class) => unsafe { deliver_narrow(class.name, target, size, needed) },
        None => fail(NO_SUCH_CLASS),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiClassNameFromGuidExW(
    id: *const Guid,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
    _machine: u64,
    _reserved: u64,
) -> Bool {
    unsafe { SetupDiClassNameFromGuidW(id, target, size, needed) }
}

fn words(class: &Class) -> &'static str {
    match crate::ui_languages::is_spanish() {
        true => class.words.0,
        false => class.words.1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDescriptionW(
    id: *const Guid,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match by_id(id) {
        Some(class) => unsafe { deliver_text(words(class), target, size, needed) },
        None => fail(INVALID_CLASS),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDescriptionA(
    id: *const Guid,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match by_id(id) {
        Some(class) => unsafe { deliver_narrow(words(class), target, size, needed) },
        None => fail(INVALID_CLASS),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassDescriptionExW(
    id: *const Guid,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
    _machine: u64,
    _reserved: u64,
) -> Bool {
    unsafe { SetupDiGetClassDescriptionW(id, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupDiGetClassPropertyW(
    id: *const Guid,
    key: *const Key,
    kind: *mut u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    _flags: u32,
) -> Bool {
    let Some(class) = by_id(id) else {
        return fail(INVALID_CLASS);
    };
    unsafe {
        deliver_value(
            properties::of_class(class, &*key),
            kind,
            target,
            size,
            needed,
        )
    }
}
