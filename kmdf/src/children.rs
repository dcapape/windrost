//! The devices that a driver finds in its own, when it is the one of a bus. The driver keeps a list with a
//! description of each one, and is asked to create a device for the new ones when the kernel wants to know
//! what there is. Each of those devices has nothing below: what the bus would answer is answered here.

use crate::device::{self, Init, Own as Device, Tell};
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::{locks::Guarded, pnp};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

type Address = *mut c_void;

/// `WDF_CHILD_LIST_CONFIG`. A description starts with its size.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    id_size: u32,
    address_size: u32,
    create: Option<unsafe extern "win64" fn(Handle, Address, *mut Init) -> i32>,
    scan: Option<Tell>,
    id: Calls,
    compare: Option<Compare>,
    address: Calls,
    _reenumerated: u64,
}

type Compare = unsafe extern "win64" fn(Handle, Address, Address) -> u8;

/// How to copy a description which has memory of its own.
#[repr(C)]
#[derive(Clone, Copy)]
struct Calls {
    copy: Option<unsafe extern "win64" fn(Handle, Address, Address)>,
    duplicate: Option<unsafe extern "win64" fn(Handle, Address, Address) -> i32>,
    cleanup: Option<unsafe extern "win64" fn(Handle, Address)>,
}

/// What a driver says of one. It is always in the same place.
struct Description {
    memory: Box<[u64]>,
    list: Handle,
    calls: Calls,
}

impl Description {
    unsafe fn new(list: Handle, source: Address, size: u32, calls: Calls) -> Result<Self> {
        if size < 4 || source.is_null() || *source.cast::<u32>() != size {
            return Err(INVALID_PARAMETER);
        }
        let mut memory = vec![0u64; (size as usize).div_ceil(8)].into_boxed_slice();
        let target = memory.as_mut_ptr().cast::<u8>();
        match calls.duplicate {
            Some(duplicate) => {
                target.cast::<u32>().write(size);
                check(duplicate(list, source, target.cast()))?;
            }
            None => target.copy_from_nonoverlapping(source.cast(), size as usize),
        }
        Ok(Self {
            memory,
            list,
            calls,
        })
    }

    fn address(&self) -> Address {
        self.memory.as_ptr().cast_mut().cast()
    }

    unsafe fn give(&self, target: Address) -> Result {
        let source = self.address();
        let size = *source.cast::<u32>();
        if *target.cast::<u32>() != size {
            return Err(INVALID_PARAMETER);
        }
        match self.calls.copy {
            Some(copy) => copy(self.list, source, target),
            None => target.cast::<u8>().copy_from(source.cast(), size as usize),
        }
        Ok(())
    }
}

impl Drop for Description {
    fn drop(&mut self) {
        if let Some(cleanup) = self.calls.cleanup {
            // SAFETY: the driver filled it in, and nobody uses it any more.
            unsafe { cleanup(self.list, self.address()) };
        }
    }
}

struct Child {
    /// In the order in which they came.
    number: u64,
    id: Description,
    at: Option<Description>,
    /// Null, until the kernel asks.
    device: Handle,
    is_missing: bool,
    is_being_made: bool,
    /// The kernel has been told that it is there.
    is_told: bool,
    /// The driver has found it again since it started to look.
    is_seen: bool,
}

#[derive(Default)]
struct State {
    all: Vec<Child>,
    next: u64,
}

pub struct List {
    device: Handle,
    config: Config,
    state: Guarded<State>,
}

impl Body for List {
    const KIND: Kind = Kind::ChildList;
}

impl List {
    unsafe fn is_same(&self, own: Handle, one: &Description, other: Address) -> bool {
        match self.config.compare {
            Some(compare) => compare(own, one.address(), other) != 0,
            None => {
                let size = self.config.id_size as usize;
                let bytes = |of: Address| core::slice::from_raw_parts(of.cast::<u8>(), size);
                bytes(one.address()) == bytes(other)
            }
        }
    }

    /// The one which is there with that description.
    unsafe fn find<'a>(
        &self,
        own: Handle,
        state: &'a mut State,
        id: Address,
    ) -> Option<&'a mut Child> {
        let mut all = state.all.iter_mut();
        all.find(|one| !one.is_missing && self.is_same(own, &one.id, id))
    }

    /// The kernel will ask again what there is.
    unsafe fn tell(&self) {
        const OF_BUS: u32 = 0;
        IoInvalidateDeviceRelations(body::<Device>(self.device).bus, OF_BUS);
    }
}

/// What a device that a driver has found says of itself.
#[derive(Default)]
pub struct Identity {
    /// The list, and its number in it.
    list: u64,
    number: u64,
    parent: u64,
    device: Vec<u16>,
    instance: Vec<u16>,
    hardware: Vec<u16>,
    compatible: Vec<u16>,
    /// The language, what it is and where it is.
    texts: Vec<(u32, Vec<u16>, Vec<u16>)>,
    language: u32,
    is_raw: bool,
    /// The last one of `WDF_PDO_EVENT_CALLBACKS`.
    missing: Option<Tell>,
}

// The lists.

pub unsafe fn make(device: Handle, config: &Config, settings: *const Settings) -> Result<Handle> {
    if config.create.is_none() || config.id_size < 4 {
        return Err(INVALID_PARAMETER);
    }
    let own = List {
        device,
        config: *config,
        state: Guarded::new(State::default()),
    };
    object::create_under(device, settings, own)
}

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    match make(device, &object::read(config), settings) {
        Ok(list) => {
            *result = list;
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn init_default(
    _: Handle,
    init: *mut Init,
    config: *const Config,
    settings: *const Settings,
) {
    (*init).list = Some((object::read(config), Settings::of(settings)));
}

pub unsafe extern "win64" fn get_default(_: Handle, device: Handle) -> Handle {
    body::<Device>(device).default_list.get()
}

pub unsafe extern "win64" fn get_device(_: Handle, list: Handle) -> Handle {
    body::<List>(list).device
}

pub unsafe extern "win64" fn add(_: Handle, list: Handle, id: Address, at: Address) -> i32 {
    let own = body::<List>(list);
    let config = &own.config;
    let new = Description::new(list, id, config.id_size, config.id);
    let at = match at.is_null() || config.address_size == 0 {
        true => Ok(None),
        false => Description::new(list, at, config.address_size, config.address).map(Some),
    };
    let (new, mut at) = match (new, at) {
        (Ok(new), Ok(at)) => (new, at),
        (Err(error), _) | (_, Err(error)) => return error,
    };
    let mut state = own.state.lock();
    if let Some(known) = own.find(list, &mut state, id) {
        known.is_seen = true;
        if at.is_some() {
            core::mem::swap(&mut known.at, &mut at);
        }
        return OBJECT_NAME_EXISTS;
    }
    state.next += 1;
    let number = state.next;
    state.all.push(Child {
        number,
        id: new,
        at,
        device: null_mut(),
        is_missing: false,
        is_being_made: false,
        is_told: false,
        is_seen: true,
    });
    drop(state);
    own.tell();
    SUCCESS
}

pub unsafe extern "win64" fn remove(_: Handle, list: Handle, id: Address) -> i32 {
    let own = body::<List>(list);
    let mut state = own.state.lock();
    let Some(known) = own.find(list, &mut state, id) else {
        return NO_SUCH_DEVICE;
    };
    known.is_missing = true;
    drop(state);
    own.tell();
    SUCCESS
}

pub unsafe extern "win64" fn begin_scan(_: Handle, list: Handle) {
    let mut state = body::<List>(list).state.lock();
    state.all.iter_mut().for_each(|one| one.is_seen = false);
}

/// Those that have not been found are no longer there.
pub unsafe extern "win64" fn end_scan(_: Handle, list: Handle) {
    let own = body::<List>(list);
    let mut state = own.state.lock();
    let mut has_changed = false;
    for one in state.all.iter_mut() {
        has_changed |= !one.is_seen && !one.is_missing;
        one.is_missing |= !one.is_seen;
    }
    drop(state);
    if has_changed {
        own.tell();
    }
}

pub unsafe extern "win64" fn all_seen(_: Handle, list: Handle) {
    let mut state = body::<List>(list).state.lock();
    state.all.iter_mut().for_each(|one| one.is_seen = true);
}

/// Each driver that looks for what it has when it starts.
pub unsafe fn scan_all(device: Handle) {
    for list in object::children(device, Kind::ChildList) {
        if let Some(scan) = body::<List>(list).config.scan {
            scan(list);
        }
    }
}

// Going through a list.

/// `WDF_CHILD_LIST_ITERATOR`.
#[repr(C)]
pub struct Iterator {
    size: u32,
    flags: u32,
    /// The number of the last one that has been given.
    last: u64,
    reserved: [u64; 3],
}

/// `WDF_CHILD_RETRIEVE_INFO`.
#[repr(C)]
pub struct Retrieve {
    size: u32,
    id: Address,
    at: Address,
    status: u32,
    compare: Option<Compare>,
}

mod found {
    pub const DONE: u32 = 1;
    pub const NOT_MADE: u32 = 2;
    pub const NO_DEVICE: u32 = 3;
}

unsafe fn retrieve(one: &Child, info: *mut Retrieve) -> Result {
    one.id.give((*info).id)?;
    if let Some(at) = one.at.as_ref().filter(|_| !(*info).at.is_null()) {
        at.give((*info).at)?;
    }
    (*info).status = match one.device.is_null() {
        true => found::NOT_MADE,
        false => found::DONE,
    };
    Ok(())
}

pub unsafe extern "win64" fn begin(_: Handle, _list: Handle, iterator: *mut Iterator) {
    (*iterator).last = 0;
}

pub unsafe extern "win64" fn end(_: Handle, _list: Handle, _iterator: *mut Iterator) {}

pub unsafe extern "win64" fn next(
    _: Handle,
    list: Handle,
    iterator: *mut Iterator,
    device: *mut Handle,
    info: *mut Retrieve,
) -> i32 {
    const PRESENT: u32 = 1;
    const MISSING: u32 = 2;
    const PENDING: u32 = 4;
    let (flags, last) = ((*iterator).flags, (*iterator).last);
    let state = body::<List>(list).state.lock();
    let is_wanted = |one: &&Child| {
        let kind = match (one.is_missing, one.device.is_null()) {
            (true, _) => MISSING,
            (false, true) => PENDING,
            (false, false) => PRESENT,
        };
        one.number > last && kind & flags != 0
    };
    let Some(one) = state.all.iter().find(is_wanted) else {
        return NO_MORE_ENTRIES;
    };
    if !info.is_null()
        && let Err(error) = retrieve(one, info)
    {
        return error;
    }
    (*iterator).last = one.number;
    *device = one.device;
    SUCCESS
}

/// The device with that description, if it has been made.
pub unsafe extern "win64" fn get_child(_: Handle, list: Handle, info: *mut Retrieve) -> Handle {
    let own = body::<List>(list);
    let state = own.state.lock();
    let wanted = (*info).id;
    let found = state.all.iter().find(|one| {
        !one.is_missing
            && match (*info).compare {
                Some(compare) => compare(list, wanted, one.id.address()) != 0,
                None => own.is_same(list, &one.id, wanted),
            }
    });
    match found {
        Some(one) if retrieve(one, info).is_ok() => one.device,
        _ => {
            (*info).status = found::NO_DEVICE;
            null_mut()
        }
    }
}

pub unsafe extern "win64" fn get_address(
    _: Handle,
    list: Handle,
    id: Address,
    target: Address,
) -> i32 {
    let own = body::<List>(list);
    let mut state = own.state.lock();
    match own.find(list, &mut state, id).map(|one| &one.at) {
        Some(Some(at)) => at.give(target).err().unwrap_or(SUCCESS),
        Some(None) => INVALID_DEVICE_REQUEST,
        None => NO_SUCH_DEVICE,
    }
}

// What the kernel asks of the bus.

/// Creates the devices of those that are new, and returns all those that there are.
unsafe fn present(list: Handle) -> Vec<*mut Lower> {
    let own = body::<List>(list);
    loop {
        // It is called without the lock: what is being made is not taken out.
        let new = {
            let mut state = own.state.lock();
            let mut all = state.all.iter_mut();
            let new = all.find(|one| one.device.is_null() && !one.is_missing && !one.is_being_made);
            new.map(|one| {
                one.is_being_made = true;
                (one.number, one.id.address())
            })
        };
        let Some((number, id)) = new else {
            break;
        };
        let device = make_device(own, list, number, id);
        let mut state = own.state.lock();
        let at = state.all.iter().position(|one| one.number == number);
        let removed = match (at, device) {
            (Some(at), Ok(device)) => {
                let one = &mut state.all[at];
                (one.device, one.is_being_made) = (device, false);
                None
            }
            (Some(at), Err(error)) => {
                DbgPrint(
                    c"KMDF: el controlador no ha creado un dispositivo de su bus, error %x.\n"
                        .as_ptr(),
                    error,
                );
                Some(state.all.remove(at))
            }
            (None, _) => None,
        };
        drop(state);
        drop(removed);
    }
    // Those that have gone before anybody knew of them.
    let (mut gone, mut told, mut lost) = (Vec::new(), Vec::new(), Vec::new());
    {
        let mut state = own.state.lock();
        let mut at = 0;
        while let Some(one) = state.all.get_mut(at) {
            if one.is_being_made {
                at += 1;
            } else if one.is_missing && !one.is_told {
                gone.push(state.all.remove(at));
            } else {
                match one.is_missing {
                    true => lost.push(one.device),
                    false => {
                        one.is_told = true;
                        told.push(body::<Device>(one.device).object);
                    }
                }
                at += 1;
            }
        }
    }
    for one in gone {
        if !one.device.is_null() {
            pnp::forget(one.device);
        }
    }
    for device in lost {
        let identity = body::<Device>(device).identity.as_ref();
        if let Some(call) = identity.and_then(|one| one.missing) {
            call(device);
        }
    }
    told
}

type Lower = crate::nt::Device;

unsafe fn make_device(own: &List, list: Handle, number: u64, id: Address) -> Result<Handle> {
    let Some(call) = own.config.create else {
        return Err(INVALID_DEVICE_REQUEST);
    };
    let identity = Identity {
        list: list as u64,
        number,
        parent: own.device as u64,
        ..Identity::default()
    };
    let (status, device) = device::add_child(body::<Device>(own.device), identity, |init| {
        call(list, id, init)
    });
    check(status)?;
    match device.is_null() {
        true => Err(INVALID_DEVICE_STATE),
        false => Ok(device),
    }
}

/// Memory which is freed by whoever has asked.
unsafe fn give<T: Copy>(data: &[T]) -> Result<u64> {
    let target = ExAllocatePoolWithTag(NON_PAGED, size_of_val(data), crate::TAG).cast::<T>();
    if target.is_null() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    Ok(target as u64)
}

/// `DEVICE_RELATIONS`: what there is in a device. `before` is what those above have found, which also
/// goes. Nothing, if it is not a bus.
pub unsafe fn relations(device: Handle, before: u64) -> Option<Result<u64>> {
    let lists = object::children(device, Kind::ChildList);
    if lists.is_empty() {
        return None;
    }
    let mut all = vec![0u64];
    let old = before as *mut u64;
    if !old.is_null() {
        let count = old.cast::<u32>().read() as usize;
        all.extend((1..=count).map(|at| old.add(at).read()));
    }
    for list in lists {
        for object in present(list) {
            ObfReferenceObject(object.cast());
            all.push(object as u64);
        }
    }
    all[0] = all.len() as u64 - 1;
    let new = give(&all);
    if new.is_ok() && !old.is_null() {
        ExFreePoolWithTag(old.cast(), 0);
    }
    Some(new)
}

/// What is asked of a device that is only of its bus. Nothing, if the answer is that of always.
pub unsafe fn answer(own: &Device, identity: &Identity, stack: &Stack) -> Option<Result<u64>> {
    mod minor {
        pub const RELATIONS: u8 = 7;
        pub const TEXT: u8 = 0x0C;
        pub const ID: u8 = 0x13;
        pub const BUS: u8 = 0x15;
    }
    const TARGET: u32 = 4;
    let [one, two, ..] = stack.parameters;
    match stack.minor {
        minor::RELATIONS if one as u32 == TARGET => {
            ObfReferenceObject(own.object.cast());
            Some(give(&[1, own.object as u64]))
        }
        minor::ID => {
            let text = match one as u32 {
                0 => &identity.device,
                1 => &identity.hardware,
                2 => &identity.compatible,
                3 => &identity.instance,
                _ => return None,
            };
            match (text.is_empty(), one as u32) {
                (true, _) => None,
                // They end in an empty one.
                (false, 1 | 2) => Some(give(&[&text[..], &[0]].concat())),
                (false, _) => Some(give(text)),
            }
        }
        minor::TEXT => {
            let in_language = |wanted: u32| identity.texts.iter().find(|text| text.0 == wanted);
            let text = in_language(two as u32).or_else(|| in_language(identity.language))?;
            match one as u32 {
                0 => Some(give(&text.1)),
                1 => Some(give(&text.2)),
                _ => None,
            }
        }
        minor::BUS => {
            let bus = body::<Device>(identity.parent as Handle)
                .bus_of_children
                .get()?;
            Some(give(&bus))
        }
        _ => None,
    }
}

/// `DEVICE_CAPABILITIES`.
pub unsafe fn capabilities(device: Handle, identity: &Identity, target: *mut u32) {
    const RAW: u32 = 1 << 8;
    if identity.is_raw {
        *target.add(1) |= RAW;
    }
    device::add_capabilities(device, target);
    device::add_address(device, target);
}

/// The kernel has finished with one. It stays if it is still there: it may be started again.
pub unsafe fn removed(device: Handle, identity: &Identity) {
    let own = body::<List>(identity.list as Handle);
    let gone = {
        let mut state = own.state.lock();
        let at = state
            .all
            .iter()
            .position(|one| one.number == identity.number && one.is_missing);
        at.map(|at| state.all.remove(at))
    };
    if gone.is_some() {
        pnp::forget(device);
    }
}

/// The bus goes away, with all that there is in it.
pub unsafe fn forget_all(device: Handle) {
    for list in object::children(device, Kind::ChildList) {
        let all = core::mem::take(&mut body::<List>(list).state.lock().all);
        for one in all.iter().filter(|one| !one.device.is_null()) {
            pnp::forget(one.device);
        }
    }
}

// What the driver says of each one while it creates it, and later.

unsafe fn of_init<'a>(init: *mut Init) -> Result<&'a mut Identity> {
    (*init).identity.as_mut().ok_or(INVALID_DEVICE_REQUEST)
}

unsafe fn set(init: *mut Init, action: impl FnOnce(&mut Identity)) -> i32 {
    match of_init(init) {
        Ok(identity) => {
            action(identity);
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn init_callbacks(_: Handle, init: *mut Init, calls: *const [u64; 8]) {
    let calls = object::read(calls);
    let missing = core::mem::transmute::<u64, Option<Tell>>(calls[7]);
    set(init, |one| one.missing = missing);
}

type Text = *const UnicodeString;

pub unsafe extern "win64" fn init_device(_: Handle, init: *mut Init, text: Text) -> i32 {
    set(init, |one| one.device = UnicodeString::copy(text))
}

pub unsafe extern "win64" fn init_instance(_: Handle, init: *mut Init, text: Text) -> i32 {
    set(init, |one| one.instance = UnicodeString::copy(text))
}

pub unsafe extern "win64" fn init_hardware(_: Handle, init: *mut Init, text: Text) -> i32 {
    set(init, |one| one.hardware.extend(UnicodeString::copy(text)))
}

pub unsafe extern "win64" fn init_compatible(_: Handle, init: *mut Init, text: Text) -> i32 {
    set(init, |one| one.compatible.extend(UnicodeString::copy(text)))
}

pub unsafe extern "win64" fn init_text(
    _: Handle,
    init: *mut Init,
    what: Text,
    place: Text,
    language: u32,
) -> i32 {
    let text = (
        language,
        UnicodeString::copy(what),
        UnicodeString::copy(place),
    );
    set(init, |one| one.texts.push(text))
}

pub unsafe extern "win64" fn init_language(_: Handle, init: *mut Init, language: u32) {
    set(init, |one| one.language = language);
}

/// It works without any other driver. The class is that of its permissions, which are not kept.
pub unsafe extern "win64" fn init_raw(_: Handle, init: *mut Init, _class: *const Guid) -> i32 {
    set(init, |one| one.is_raw = true)
}

pub unsafe extern "win64" fn set_bus(_: Handle, device: Handle, bus: *const [u32; 6]) {
    body::<Device>(device)
        .bus_of_children
        .set(Some(bus.read_unaligned()));
}

unsafe fn of_device<'a>(device: Handle) -> Result<&'a Identity> {
    let identity = body::<Device>(device).identity.as_ref();
    identity.ok_or(INVALID_PARAMETER)
}

pub unsafe extern "win64" fn get_parent(_: Handle, device: Handle) -> Handle {
    of_device(device).map_or(null_mut(), |one| one.parent as Handle)
}

/// What the list has of a device.
unsafe fn with_child(
    device: Handle,
    action: impl FnOnce(&List, Handle, &mut Child) -> Result,
) -> Result {
    let identity = of_device(device)?;
    let list = identity.list as Handle;
    let own = body::<List>(list);
    let mut state = own.state.lock();
    let mut all = state.all.iter_mut();
    let one = all.find(|one| one.number == identity.number);
    action(own, list, one.ok_or(NO_SUCH_DEVICE)?)
}

pub unsafe extern "win64" fn mark_missing(_: Handle, device: Handle) -> i32 {
    let result = with_child(device, |_, _, one| {
        one.is_missing = true;
        Ok(())
    });
    match result.and_then(|()| of_device(device)) {
        Ok(identity) => {
            body::<List>(identity.list as Handle).tell();
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn get_id(_: Handle, device: Handle, target: Address) -> i32 {
    let result = with_child(device, |_, _, one| one.id.give(target));
    result.err().unwrap_or(SUCCESS)
}

pub unsafe extern "win64" fn get_place(_: Handle, device: Handle, target: Address) -> i32 {
    let result = with_child(device, |_, _, one| {
        one.at.as_ref().ok_or(INVALID_DEVICE_REQUEST)?.give(target)
    });
    result.err().unwrap_or(SUCCESS)
}

pub unsafe extern "win64" fn set_place(_: Handle, device: Handle, source: Address) -> i32 {
    let mut old = None;
    let result = with_child(device, |own, list, one| {
        let config = &own.config;
        let new = Description::new(list, source, config.address_size, config.address)?;
        old = one.at.replace(new);
        Ok(())
    });
    drop(old);
    result.err().unwrap_or(SUCCESS)
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Config>() == 96 && offset_of!(Config, id) == 32);
    assert!(offset_of!(Config, compare) == 56);
    assert!(size_of::<Retrieve>() == 40 && size_of::<Iterator>() == 40);
};
