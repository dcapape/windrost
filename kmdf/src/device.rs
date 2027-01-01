//! The devices: how the driver describes them before creating them, and what it asks of them later.

use crate::children::{self, Identity};
use crate::locks::{Guarded, Lock};
use crate::memory;
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::queue::Queue;
use crate::{driver, pnp, properties, target, violation};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;

/// `WDF_PNPPOWER_EVENT_CALLBACKS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    size: u32,
    pub enter: Option<WithState>,
    pub enter_after_interrupts: Option<WithState>,
    pub exit: Option<WithState>,
    pub exit_before_interrupts: Option<WithState>,
    pub prepare: Option<unsafe extern "win64" fn(Handle, Handle, Handle) -> i32>,
    pub release: Option<unsafe extern "win64" fn(Handle, Handle) -> i32>,
    pub own_io_cleanup: Option<Tell>,
    pub own_io_flush: Option<Tell>,
    pub own_io_init: Option<Ask>,
    pub own_io_suspend: Option<Ask>,
    pub own_io_restart: Option<Ask>,
    pub surprise: Option<Tell>,
    pub query_remove: Option<Ask>,
    pub query_stop: Option<Ask>,
    others: [u64; 3],
}

pub type Tell = unsafe extern "win64" fn(Handle);
pub type Ask = unsafe extern "win64" fn(Handle) -> i32;
pub type WithState = unsafe extern "win64" fn(Handle, u32) -> i32;
pub type Preprocess = unsafe extern "win64" fn(Handle, *mut Irp) -> i32;

/// `WDF_FILEOBJECT_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileConfig {
    size: u32,
    pub create: Option<unsafe extern "win64" fn(Handle, Handle, Handle)>,
    pub close: Option<Tell>,
    pub cleanup: Option<Tell>,
    forwards: u32,
    class: u32,
}

/// The IRPs that the driver wants to see first.
pub struct Before {
    pub major: u8,
    /// None, if it wants all of them.
    pub minors: Vec<u8>,
    pub call: Preprocess,
}

/// `WDFDEVICE_INIT`, of which the drivers only have the address.
pub struct Init {
    driver: Handle,
    /// The one that the bus made. Null, if it is not of any hardware.
    bus: *mut Device,
    device: Handle,
    options: Options,
    name: Vec<u16>,
    kind: u32,
    characteristics: u32,
    is_exclusive: bool,
    io: u32,
    /// What it will find in it, if it is a bus.
    pub list: Option<(children::Config, Settings)>,
    /// If it is the driver that has found it.
    pub identity: Option<Identity>,
}

/// What is still needed once it is created.
pub struct Options {
    pub is_filter: bool,
    pub callbacks: Callbacks,
    pub files: Option<FileConfig>,
    file_settings: Settings,
    pub request_settings: Settings,
    pub in_caller: Option<unsafe extern "win64" fn(Handle, Handle)>,
    pub before: Vec<Before>,
    shutdown: Option<Tell>,
}

pub struct Interface {
    class: Guid,
    rest: Vec<u16>,
    name: UnicodeString,
    is_on: bool,
}

pub struct Own {
    driver: Handle,
    pub object: *mut Device,
    /// The one that the bus made. If it is the driver that has found it, its own.
    pub bus: *mut Device,
    /// The one that is next, going down.
    pub below: *mut Device,
    pub options: Options,
    name: Vec<u16>,
    pub lock: Lock,
    pub queues: Guarded<Vec<Handle>>,
    pub default_queue: Cell<Handle>,
    /// For each kind of request, if it has one of its own.
    pub routes: UnsafeCell<[Handle; major::COUNT]>,
    pub interrupts: Guarded<Vec<Handle>>,
    target: Cell<Handle>,
    files: Guarded<Vec<(u64, u64)>>,
    interfaces: Guarded<Vec<Interface>>,
    links: Guarded<Vec<Vec<u16>>>,
    pub phase: pnp::Phase,
    state: Cell<[u32; 8]>,
    capabilities: Cell<[u32; 12]>,
    pub default_list: Cell<Handle>,
    /// `PNP_BUS_INFORMATION`.
    pub bus_of_children: Cell<Option<[u32; 6]>>,
    pub identity: Option<Identity>,
}

impl Body for Own {
    const KIND: Kind = Kind::Device;

    unsafe fn dispose(&self, _: Handle) {
        for mut one in core::mem::take(&mut *self.interfaces.lock()) {
            if one.is_on {
                IoSetDeviceInterfaceState(&one.name, 0);
            }
            RtlFreeUnicodeString(&mut one.name);
        }
        for link in core::mem::take(&mut *self.links.lock()) {
            IoDeleteSymbolicLink(&UnicodeString::of(&link));
        }
        if self.options.shutdown.is_some() {
            IoUnregisterShutdownNotification(self.object);
        }
        if self.bus.is_null() {
            crate::queue::purge_all(self);
        }
        // The object of the kernel goes at the end: `forget`.
        *extension(self.object) = null_mut();
        if self.bus.is_null() {
            IoDeleteDevice(self.object);
        }
    }
}

impl Own {
    pub unsafe fn tell_shutdown(&self, own: Handle) {
        if let Some(call) = self.options.shutdown {
            call(own);
        }
    }
}

/// Where the object of the kernel keeps which one is that of the framework.
unsafe fn extension(device: *mut Device) -> *mut Handle {
    (*device).extension.cast()
}

/// That of an object of the kernel, or null.
pub unsafe fn of(device: *mut Device) -> Handle {
    if device.is_null() || (*device).extension.is_null() {
        return null_mut();
    }
    *extension(device)
}

const ZERO_CALLBACKS: Callbacks = Callbacks {
    size: 0,
    enter: None,
    enter_after_interrupts: None,
    exit: None,
    exit_before_interrupts: None,
    prepare: None,
    release: None,
    own_io_cleanup: None,
    own_io_flush: None,
    own_io_init: None,
    own_io_suspend: None,
    own_io_restart: None,
    surprise: None,
    query_remove: None,
    query_stop: None,
    others: [0; 3],
};

const BUFFERED: u32 = 2;
const DIRECT: u32 = 3;

impl Init {
    fn new(driver: Handle, bus: *mut Device) -> Self {
        /// `FILE_DEVICE_UNKNOWN`.
        const UNKNOWN: u32 = 0x22;
        /// `FILE_DEVICE_SECURE_OPEN`.
        const SECURE_OPEN: u32 = 0x100;
        Self {
            driver,
            bus,
            device: null_mut(),
            options: Options {
                is_filter: false,
                callbacks: ZERO_CALLBACKS,
                files: None,
                file_settings: Settings::NONE,
                request_settings: Settings::NONE,
                in_caller: None,
                before: Vec::new(),
                shutdown: None,
            },
            name: Vec::new(),
            kind: UNKNOWN,
            characteristics: SECURE_OPEN,
            is_exclusive: false,
            io: BUFFERED,
            list: None,
            identity: None,
        }
    }

    /// The driver frees it, or `create`.
    fn is_control(&self) -> bool {
        self.bus.is_null() && self.identity.is_none()
    }
}

/// There is a new device: the driver decides what to do with it.
pub unsafe fn add(driver: Handle, bus: *mut Device, call: impl FnOnce(*mut Init) -> i32) -> i32 {
    let init = Box::into_raw(Box::new(Init::new(driver, bus)));
    let status = call(init);
    let device = Box::from_raw(init).device;
    if !is_good(status) && !device.is_null() {
        pnp::forget(device);
    }
    status
}

/// The driver has found one in its bus, which is `parent`.
pub unsafe fn add_child(
    parent: &Own,
    identity: Identity,
    call: impl FnOnce(*mut Init) -> i32,
) -> (i32, Handle) {
    let mut init = Box::new(Init::new(parent.driver, null_mut()));
    init.identity = Some(identity);
    let init = Box::into_raw(init);
    let status = call(init);
    let device = Box::from_raw(init).device;
    if !is_good(status) && !device.is_null() {
        pnp::forget(device);
    }
    (status, device)
}

pub unsafe extern "win64" fn create(
    _: Handle,
    place: *mut *mut Init,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    if place.is_null() || (*place).is_null() || !(**place).device.is_null() {
        return INVALID_PARAMETER;
    }
    let init = *place;
    let is_control = (*init).is_control();
    match build(&mut *init, settings) {
        Ok(device) => {
            (*init).device = device;
            *place = null_mut();
            if is_control {
                drop(Box::from_raw(init));
            }
            *result = device;
            SUCCESS
        }
        Err(error) => error,
    }
}

unsafe fn build(init: &mut Init, settings: *const Settings) -> Result<Handle> {
    const BUFFERED_FLAG: u32 = 0x4;
    const DIRECT_FLAG: u32 = 0x10;
    const INITIALIZING: u32 = 0x80;
    const POWER_PAGEABLE: u32 = 0x2000;
    /// `FILE_AUTOGENERATED_DEVICE_NAME`: those of a bus always have a name.
    const AUTOMATIC_NAME: u32 = 0x80;
    let is_child = init.identity.is_some();
    if is_child && init.name.is_empty() {
        init.characteristics |= AUTOMATIC_NAME;
    }
    let name = UnicodeString::of(if init.name.is_empty() {
        &[0]
    } else {
        &init.name
    });
    let mut object = null_mut();
    check(IoCreateDevice(
        driver::object(init.driver),
        size_of::<Handle>() as u32,
        if init.name.is_empty() {
            core::ptr::null()
        } else {
            &name
        },
        init.kind,
        init.characteristics,
        init.is_exclusive.into(),
        &mut object,
    ))?;
    *extension(object) = null_mut();
    let mut below = null_mut();
    if !init.bus.is_null() {
        below = IoAttachDeviceToDeviceStack(object, init.bus);
        if below.is_null() {
            IoDeleteDevice(object);
            return Err(INVALID_DEVICE_STATE);
        }
    }
    // A filter moves the data as the one below it.
    (*object).flags |= if init.options.is_filter && !below.is_null() {
        (*object).device_type = (*below).device_type;
        (*below).flags & (BUFFERED_FLAG | DIRECT_FLAG)
    } else {
        match init.io {
            BUFFERED => BUFFERED_FLAG,
            DIRECT => DIRECT_FLAG,
            _ => 0,
        }
    };
    if !below.is_null() {
        (*object).flags |= (*below).flags & POWER_PAGEABLE;
    }
    let is_passive = object::will_be_passive(init.driver, settings);
    let options = core::mem::replace(&mut init.options, Init::new(null_mut(), null_mut()).options);
    let has_shutdown = options.shutdown.is_some();
    let own = Own {
        driver: init.driver,
        object,
        bus: if is_child { object } else { init.bus },
        below,
        options,
        name: core::mem::take(&mut init.name),
        lock: Lock::new(is_passive),
        queues: Guarded::new(Vec::new()),
        default_queue: Cell::new(null_mut()),
        routes: UnsafeCell::new([null_mut(); major::COUNT]),
        interrupts: Guarded::new(Vec::new()),
        target: Cell::new(null_mut()),
        files: Guarded::new(Vec::new()),
        interfaces: Guarded::new(Vec::new()),
        links: Guarded::new(Vec::new()),
        phase: pnp::Phase::default(),
        state: Cell::new([2; 8]),
        capabilities: Cell::new([2; 12]),
        default_list: Cell::new(null_mut()),
        bus_of_children: Cell::new(None),
        identity: init.identity.take(),
    };
    let device = match object::create_under(init.driver, settings, own) {
        Ok(device) => device,
        Err(error) => {
            if !below.is_null() {
                IoDetachDevice(below);
            }
            IoDeleteDevice(object);
            return Err(error);
        }
    };
    body::<Own>(device).lock.prepare();
    *extension(object) = device;
    if let Some((config, settings)) = init.list.take() {
        match children::make(device, &config, &settings) {
            Ok(list) => body::<Own>(device).default_list.set(list),
            Err(error) => {
                pnp::forget(device);
                return Err(error);
            }
        }
    }
    if has_shutdown {
        IoRegisterShutdownNotification(object);
    }
    // Those without hardware wait until the driver says that they are ready.
    if !below.is_null() || is_child {
        (*object).flags &= !INITIALIZING;
    }
    Ok(device)
}

// Before it is created.

pub unsafe extern "win64" fn init_control(
    _: Handle,
    driver: Handle,
    _security: *const UnicodeString,
) -> *mut Init {
    Box::into_raw(Box::new(Init::new(driver, null_mut())))
}

pub unsafe extern "win64" fn init_free(_: Handle, init: *mut Init) {
    // The others go away when the driver returns.
    if !init.is_null() && (*init).is_control() {
        drop(Box::from_raw(init));
    }
}

pub unsafe extern "win64" fn init_shutdown(_: Handle, init: *mut Init, call: Option<Tell>, _: u8) {
    (*init).options.shutdown = call;
}

pub unsafe extern "win64" fn init_callbacks(_: Handle, init: *mut Init, calls: *const Callbacks) {
    (*init).options.callbacks = object::read(calls);
}

pub unsafe extern "win64" fn init_io(_: Handle, init: *mut Init, kind: u32) {
    (*init).io = kind;
}

/// `WDF_IO_TYPE_CONFIG`: how to read and write, and how to send orders, which each one says by itself.
pub unsafe extern "win64" fn init_io_new(_: Handle, init: *mut Init, config: *const [u32; 4]) {
    (*init).io = (*config)[1];
}

pub unsafe extern "win64" fn init_exclusive(_: Handle, init: *mut Init, is_exclusive: u8) {
    (*init).is_exclusive = is_exclusive != 0;
}

pub unsafe extern "win64" fn init_kind(_: Handle, init: *mut Init, kind: u32) {
    (*init).kind = kind;
}

pub unsafe extern "win64" fn init_name(
    _: Handle,
    init: *mut Init,
    name: *const UnicodeString,
) -> i32 {
    (*init).name = if name.is_null() {
        Vec::new()
    } else {
        UnicodeString::copy(name)
    };
    SUCCESS
}

/// The kernel does not keep permissions for the devices: it only lets in the programs that are trusted.
pub unsafe extern "win64" fn init_security(
    _: Handle,
    _: *mut Init,
    _: *const UnicodeString,
) -> i32 {
    SUCCESS
}

pub unsafe extern "win64" fn init_characteristics(
    _: Handle,
    init: *mut Init,
    value: u32,
    is_added: u8,
) {
    let before = if is_added != 0 {
        (*init).characteristics
    } else {
        0
    };
    (*init).characteristics = before | value;
}

pub unsafe extern "win64" fn init_files(
    _: Handle,
    init: *mut Init,
    config: *const FileConfig,
    settings: *const Settings,
) {
    (*init).options.files = Some(object::read(config));
    (*init).options.file_settings = Settings::of(settings);
}

pub unsafe extern "win64" fn init_requests(_: Handle, init: *mut Init, settings: *const Settings) {
    (*init).options.request_settings = Settings::of(settings);
}

pub unsafe extern "win64" fn init_in_caller(
    _: Handle,
    init: *mut Init,
    call: Option<unsafe extern "win64" fn(Handle, Handle)>,
) {
    (*init).options.in_caller = call;
}

pub unsafe extern "win64" fn init_before(
    _: Handle,
    init: *mut Init,
    call: Option<Preprocess>,
    major: u8,
    minors: *const u8,
    count: u32,
) -> i32 {
    let Some(call) = call.filter(|_| usize::from(major) < major::COUNT) else {
        return INVALID_PARAMETER;
    };
    let minors = if minors.is_null() {
        Vec::new()
    } else {
        core::slice::from_raw_parts(minors, count as usize).to_vec()
    };
    (*init).options.before.push(Before {
        major,
        minors,
        call,
    });
    SUCCESS
}

pub unsafe extern "win64" fn init_filter(_: Handle, init: *mut Init) {
    (*init).options.is_filter = true;
}

pub unsafe extern "win64" fn init_bus(_: Handle, init: *mut Init) -> *mut Device {
    (*init).bus
}

pub unsafe extern "win64" fn init_property(
    _: Handle,
    init: *mut Init,
    which: u32,
    size: u32,
    target: *mut c_void,
    needed: *mut u32,
) -> i32 {
    IoGetDeviceProperty((*init).bus, which, size, target, needed)
}

pub unsafe extern "win64" fn init_property_memory(
    globals: Handle,
    init: *mut Init,
    which: u32,
    _pool: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    properties::into_memory(globals, (*init).bus, which, settings, result)
}

pub unsafe extern "win64" fn init_key(
    globals: Handle,
    init: *mut Init,
    which: u32,
    access: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    crate::registry::open_of_device(
        object::driver(globals),
        (*init).bus,
        which,
        access,
        settings,
        result,
    )
}

// Once it is created.

pub unsafe extern "win64" fn finish_control(_: Handle, device: Handle) {
    const INITIALIZING: u32 = 0x80;
    (*body::<Own>(device).object).flags &= !INITIALIZING;
}

pub unsafe extern "win64" fn of_object(_: Handle, device: *mut Device) -> Handle {
    of(device)
}

pub unsafe extern "win64" fn get_object(_: Handle, device: Handle) -> *mut Device {
    body::<Own>(device).object
}

pub unsafe extern "win64" fn get_below(_: Handle, device: Handle) -> *mut Device {
    body::<Own>(device).below
}

pub unsafe extern "win64" fn get_bus(_: Handle, device: Handle) -> *mut Device {
    body::<Own>(device).bus
}

pub unsafe extern "win64" fn get_driver(_: Handle, device: Handle) -> Handle {
    body::<Own>(device).driver
}

pub unsafe extern "win64" fn get_name(_: Handle, device: Handle, target: Handle) -> i32 {
    match &body::<Own>(device).name {
        name if name.is_empty() => INVALID_DEVICE_STATE,
        name => memory::set_text(target, name),
    }
}

pub unsafe extern "win64" fn get_target(_: Handle, device: Handle) -> Handle {
    let own = body::<Own>(device);
    if own.target.get().is_null()
        && let Ok(target) = target::below(device, own.below)
    {
        own.target.set(target);
    }
    own.target.get()
}

pub unsafe extern "win64" fn get_characteristics(_: Handle, device: Handle) -> u32 {
    (*body::<Own>(device).object).characteristics
}

pub unsafe extern "win64" fn set_characteristics(_: Handle, device: Handle, value: u32) {
    (*body::<Own>(device).object).characteristics = value;
}

pub unsafe extern "win64" fn get_alignment(_: Handle, device: Handle) -> u32 {
    (*body::<Own>(device).object).alignment
}

pub unsafe extern "win64" fn set_alignment(_: Handle, device: Handle, value: u32) {
    (*body::<Own>(device).object).alignment = value;
}

pub unsafe extern "win64" fn get_phase(_: Handle, device: Handle) -> u32 {
    const INIT: u32 = 0x105;
    const STARTED: u32 = 0x119;
    if body::<Own>(device).phase.is_started() {
        STARTED
    } else {
        INIT
    }
}

/// `WDF_DEVICE_STATE`: its size, and seven of yes, no or as always.
pub unsafe extern "win64" fn get_state(_: Handle, device: Handle, target: *mut [u32; 8]) {
    object::write(target, &body::<Own>(device).state.get());
}

pub unsafe extern "win64" fn set_state(_: Handle, device: Handle, source: *const [u32; 8]) {
    body::<Own>(device).state.set(object::read(source));
}

pub unsafe extern "win64" fn set_failed(_: Handle, device: Handle, _action: u32) {
    const FAILED: usize = 3;
    let own = body::<Own>(device);
    let mut state = own.state.get();
    state[FAILED] = 1;
    own.state.set(state);
}

pub unsafe extern "win64" fn set_capabilities(_: Handle, device: Handle, source: *const [u32; 12]) {
    body::<Own>(device).capabilities.set(object::read(source));
}

/// The `PNP_DEVICE_STATE` that it adds to that of the bus.
pub unsafe fn add_state(device: Handle, before: u64) -> u64 {
    // Disabled, hidden, failed, always on, removed, and with other resources.
    const BITS: [(usize, u64); 6] = [(1, 1), (2, 2), (3, 4), (4, 0x20), (5, 8), (6, 0x10)];
    apply(&body::<Own>(device).state.get(), &BITS, before)
}

/// The same with `DEVICE_CAPABILITIES`.
pub unsafe fn add_capabilities(device: Handle, target: *mut u32) {
    const BITS: [(usize, u64); 9] = [
        (1, 1 << 2),
        (2, 1 << 3),
        (3, 1 << 4),
        (4, 1 << 5),
        (5, 1 << 6),
        (6, 1 << 7),
        (7, 1 << 9),
        (8, 1 << 14),
        (9, 1 << 17),
    ];
    let wanted = body::<Own>(device).capabilities.get();
    let flags = target.add(1);
    *flags = apply(&wanted, &BITS, (*flags).into()) as u32;
}

/// The address and the number of one that the driver has found, in `DEVICE_CAPABILITIES`.
pub unsafe fn add_address(device: Handle, target: *mut u32) {
    let wanted = body::<Own>(device).capabilities.get();
    // If the driver has said how it is.
    if wanted[0] > 2 {
        *target.add(2) = wanted[10];
        *target.add(3) = wanted[11];
    }
}

fn apply(wanted: &[u32], bits: &[(usize, u64)], before: u64) -> u64 {
    bits.iter()
        .fold(before, |now, &(at, bit)| match wanted[at] {
            0 if wanted[0] > 2 => now & !bit,
            1 => now | bit,
            _ => now,
        })
}

// What the programs open it with.

pub unsafe extern "win64" fn create_link(
    _: Handle,
    device: Handle,
    link: *const UnicodeString,
) -> i32 {
    /// `DevicePropertyPhysicalDeviceObjectName`.
    const NAME: u32 = 11;
    let own = body::<Own>(device);
    // Without a name, that of what is below, if it is of Plug and Play.
    let below: Vec<u16> = match own.name.is_empty() && !own.bus.is_null() {
        true => match properties::whole(own.bus, NAME) {
            Ok(data) => data
                .as_chunks()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit))
                .collect(),
            Err(error) => return error,
        },
        false => Vec::new(),
    };
    let name = match own.name.is_empty() {
        true => &below[..],
        false => &own.name[..],
    };
    if name.is_empty() {
        return INVALID_DEVICE_STATE;
    }
    let status = IoCreateSymbolicLink(link, &UnicodeString::of(name));
    if is_good(status) {
        own.links.lock().push(UnicodeString::copy(link));
    }
    status
}

pub unsafe extern "win64" fn create_interface(
    _: Handle,
    device: Handle,
    class: *const Guid,
    rest: *const UnicodeString,
) -> i32 {
    let own = body::<Own>(device);
    if own.bus.is_null() {
        return INVALID_DEVICE_REQUEST;
    }
    let mut name = UnicodeString::NONE;
    let is_on = own.phase.is_started();
    // The kernel does not know those that the driver finds until they start.
    if own.identity.is_none() || is_on {
        let status = IoRegisterDeviceInterface(own.bus, class, rest, &mut name);
        if !is_good(status) {
            return status;
        }
    }
    own.interfaces.lock().push(Interface {
        class: class.read_unaligned(),
        rest: UnicodeString::units(rest).to_vec(),
        name,
        is_on,
    });
    if is_on {
        IoSetDeviceInterfaceState(&name, 1);
    }
    SUCCESS
}

/// Those that were created before the kernel knew the device.
unsafe fn name_interfaces(device: &Own) {
    let is_new = |one: &Interface| one.name.buffer.is_null();
    loop {
        let found = {
            let all = device.interfaces.lock();
            let found = all.iter().find(|one| is_new(one));
            found.map(|one| (one.class, one.rest.clone()))
        };
        let Some((class, mut rest)) = found else {
            return;
        };
        rest.push(0);
        let text = UnicodeString::of(&rest);
        rest.pop();
        let mut name = UnicodeString::NONE;
        let status = IoRegisterDeviceInterface(device.bus, &class, &text, &mut name);
        let mut all = device.interfaces.lock();
        let place = all
            .iter()
            .position(|one| is_new(one) && one.class == class && one.rest == rest);
        match place {
            Some(at) if is_good(status) => all[at].name = name,
            Some(at) => drop(all.remove(at)),
            None => {}
        }
    }
}

/// When it starts and when it stops.
pub unsafe fn set_interfaces(device: &Own, is_on: bool) {
    if is_on && device.identity.is_some() {
        name_interfaces(device);
    }
    let mut changed = Vec::new();
    for one in device.interfaces.lock().iter_mut() {
        if one.is_on != is_on {
            one.is_on = is_on;
            changed.push(one.name);
        }
    }
    for name in changed {
        IoSetDeviceInterfaceState(&name, is_on.into());
    }
}

unsafe fn with_interface<T>(
    device: Handle,
    class: *const Guid,
    rest: *const UnicodeString,
    action: impl FnOnce(&mut Interface) -> T,
) -> Option<T> {
    let (class, rest) = (class.read_unaligned(), UnicodeString::units(rest));
    let mut all = body::<Own>(device).interfaces.lock();
    all.iter_mut()
        .find(|one| one.class == class && one.rest == rest)
        .map(action)
}

pub unsafe extern "win64" fn set_interface(
    _: Handle,
    device: Handle,
    class: *const Guid,
    rest: *const UnicodeString,
    is_on: u8,
) {
    let name = with_interface(device, class, rest, |one| {
        one.is_on = is_on != 0;
        one.name
    });
    if let Some(name) = name.filter(|name| !name.buffer.is_null()) {
        IoSetDeviceInterfaceState(&name, is_on);
    }
}

pub unsafe extern "win64" fn get_interface(
    _: Handle,
    device: Handle,
    class: *const Guid,
    rest: *const UnicodeString,
    target: Handle,
) -> i32 {
    match with_interface(device, class, rest, |one| one.name) {
        Some(name) if name.buffer.is_null() => INVALID_DEVICE_STATE,
        Some(name) => memory::set_text(target, &UnicodeString::copy(&name)),
        None => OBJECT_NAME_NOT_FOUND,
    }
}

pub unsafe extern "win64" fn open_key(
    _: Handle,
    device: Handle,
    which: u32,
    access: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let bus = body::<Own>(device).bus;
    crate::registry::open_of_device(device, bus, which, access, settings, result)
}

// The queues that the requests go to.

pub unsafe extern "win64" fn get_default_queue(_: Handle, device: Handle) -> Handle {
    body::<Own>(device).default_queue.get()
}

pub unsafe extern "win64" fn route(_: Handle, device: Handle, queue: Handle, kind: u32) -> i32 {
    let own = body::<Own>(device);
    body::<Queue>(queue);
    if kind as usize >= major::COUNT {
        return INVALID_PARAMETER;
    }
    let place = &mut (*own.routes.get())[kind as usize];
    if !place.is_null() {
        return WDF_BUSY;
    }
    *place = queue;
    SUCCESS
}

// Energy. It is always on: what is asked is what there already is.

pub unsafe extern "win64" fn set_idle(_: Handle, _: Handle, settings: *const [u32; 2]) -> i32 {
    /// The device does not have to wake up by itself.
    const CANNOT_WAKE: u32 = 1;
    if (*settings)[1] == CANNOT_WAKE {
        SUCCESS
    } else {
        POWER_STATE_INVALID
    }
}

pub unsafe extern "win64" fn set_wake(_: Handle, _: Handle, _: *const c_void) -> i32 {
    POWER_STATE_INVALID
}

// The files.

struct FileBody {
    object: *mut File,
    device: Handle,
}

impl Body for FileBody {
    const KIND: Kind = Kind::File;
}

/// If the driver wants them, there is one for each time that it is opened.
pub unsafe fn open_file(device: Handle, object: *mut File) -> Result<Handle> {
    let own = body::<Own>(device);
    if own.options.files.is_none() || object.is_null() {
        return Ok(null_mut());
    }
    let new = FileBody { object, device };
    let file = object::create_under(device, &own.options.file_settings, new)?;
    own.files.lock().push((object as u64, file as u64));
    Ok(file)
}

pub unsafe fn file_of(device: Handle, object: *mut File) -> Handle {
    let files = body::<Own>(device).files.lock();
    files
        .iter()
        .find(|one| one.0 == object as u64)
        .map_or(null_mut(), |one| one.1 as Handle)
}

pub unsafe fn forget_file(device: Handle, file: Handle) {
    body::<Own>(device)
        .files
        .lock()
        .retain(|one| one.1 != file as u64);
    object::delete(file);
}

pub unsafe extern "win64" fn get_file(_: Handle, device: Handle, object: *mut File) -> Handle {
    file_of(device, object)
}

pub unsafe extern "win64" fn file_name(_: Handle, file: Handle) -> *const UnicodeString {
    &raw const (*body::<FileBody>(file).object).name
}

pub unsafe extern "win64" fn file_flags(_: Handle, file: Handle) -> u32 {
    (*body::<FileBody>(file).object).flags
}

pub unsafe extern "win64" fn file_device(_: Handle, file: Handle) -> Handle {
    body::<FileBody>(file).device
}

pub unsafe extern "win64" fn file_object(_: Handle, file: Handle) -> *mut File {
    body::<FileBody>(file).object
}

/// The device that an object belongs to.
pub unsafe fn owner(object: Handle) -> Handle {
    match object::above(object, Kind::Device) {
        Some(device) => device,
        None => violation(5, object as u64),
    }
}
