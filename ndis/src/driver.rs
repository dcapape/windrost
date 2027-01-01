//! What a driver registers, and what reaches its devices: those of its cards, and those that it makes
//! for the programs.

use crate::adapter::{self, Adapter};
use crate::guarded::Guarded;
use crate::layout::*;
use crate::nt::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

/// A driver of cards.
pub struct Miniport {
    pub object: *mut Driver,
    pub context: Context,
    pub own: Characteristics,
    pub pnp: Cell<Option<PnpCharacteristics>>,
    /// Its key, ended in a null.
    pub path: Vec<u16>,
}

static DRIVERS: Guarded<Vec<u64>> = Guarded::new(Vec::new());

/// Whether a handle is one of these.
pub fn find(handle: *mut c_void) -> Option<*mut Miniport> {
    let is_known = DRIVERS.lock().contains(&(handle as u64));
    is_known.then_some(handle.cast())
}

unsafe fn of(object: *mut Driver) -> Option<*mut Miniport> {
    let all = DRIVERS.lock();
    let mut all = all.iter().map(|&one| one as *mut Miniport);
    all.find(|&one| (*one).object == object)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRegisterMiniportDriver(
    object: *mut Driver,
    path: *const UnicodeString,
    context: Context,
    characteristics: *const Characteristics,
    result: *mut *mut c_void,
) -> i32 {
    let header = (*characteristics).header;
    if header.kind != kind::DRIVER {
        return status::BAD_CHARACTERISTICS;
    }
    let own = read(characteristics);
    let [major, minor] = own.version;
    if major != VERSION.0 || minor > VERSION.1 {
        DbgPrint(
            c"NDIS: el controlador es para la versión %u.%u, y esta es la %u.%u.\n".as_ptr(),
            u32::from(major),
            u32::from(minor),
            u32::from(VERSION.0),
            u32::from(VERSION.1),
        );
        return status::BAD_VERSION;
    }
    let is_whole = own.initialize.is_some()
        && own.halt.is_some()
        && own.pause.is_some()
        && own.restart.is_some()
        && own.request.is_some()
        && own.send.is_some()
        && own.give_back.is_some();
    if !is_whole {
        return status::BAD_CHARACTERISTICS;
    }
    let driver = Box::into_raw(Box::new(Miniport {
        object,
        context,
        own,
        pnp: Cell::new(None),
        path: UnicodeString::copy(path),
    }));
    DRIVERS.lock().push(driver as u64);
    *result = driver.cast();
    if let Some(options) = own.set_options {
        let status = options(driver.cast(), context);
        if status != SUCCESS {
            NdisMDeregisterMiniportDriver(driver.cast());
            *result = null_mut();
            return status;
        }
    }
    (*(*object).extension).add_device = Some(add_device);
    (*object).unload = Some(unload);
    (*object).major = [Some(dispatch); major::COUNT];
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMDeregisterMiniportDriver(driver: *mut c_void) {
    if find(driver).is_some() {
        DRIVERS.lock().retain(|&one| one != driver as u64);
        drop(Box::from_raw(driver.cast::<Miniport>()));
    }
}

unsafe extern "win64" fn unload(object: *mut Driver) {
    if let Some(unload) = of(object).and_then(|driver| (*driver).own.unload) {
        unload(object);
    }
    // It should have done it.
    if let Some(driver) = of(object) {
        NdisMDeregisterMiniportDriver(driver.cast());
    }
}

/// Of what a driver can add, only what has to do with its devices is here.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisSetOptionalHandlers(
    driver: *mut c_void,
    handlers: *const Header,
) -> i32 {
    let Some(driver) = find(driver) else {
        return INVALID_PARAMETER;
    };
    if (*handlers).kind != kind::PNP {
        return NOT_SUPPORTED;
    }
    let own = read(handlers.cast::<PnpCharacteristics>());
    (*driver).pnp.set(Some(own));
    SUCCESS
}

// Devices.

/// What they have of ours. In those of the programs, what the driver asks for goes behind.
#[repr(C, align(16))]
struct Extension {
    /// That of a card, if it is.
    adapter: *mut Adapter,
    major: [Option<Dispatch>; major::COUNT],
    link: UnicodeString,
}

unsafe fn extension(device: *mut Device) -> *mut Extension {
    (*device).extension.cast()
}

unsafe extern "win64" fn add_device(object: *mut Driver, bus: *mut Device) -> i32 {
    const NETWORK: u32 = 0x17;
    const DIRECT_IO: u32 = 0x10;
    const INITIALIZING: u32 = 0x80;
    let Some(driver) = of(object) else {
        return UNSUCCESSFUL;
    };
    let mut device = null_mut();
    let size = size_of::<Extension>() as u32;
    let none = core::ptr::null();
    let status = IoCreateDevice(object, size, none, NETWORK, 0, 0, &mut device);
    if !is_good(status) {
        return status;
    }
    let below = IoAttachDeviceToDeviceStack(device, bus);
    let own = match below.is_null() {
        true => Err(UNSUCCESSFUL),
        false => Adapter::create(driver, device, bus, below),
    };
    match own {
        Ok(adapter) => {
            (*extension(device)).adapter = adapter;
            (*device).flags |= DIRECT_IO;
            (*device).flags &= !INITIALIZING;
            SUCCESS
        }
        Err(error) => {
            if !below.is_null() {
                IoDetachDevice(below);
            }
            IoDeleteDevice(device);
            error
        }
    }
}

unsafe extern "win64" fn dispatch(device: *mut Device, irp: *mut Irp) -> i32 {
    let own = extension(device);
    let major = (*(*irp).stack).major;
    let adapter = (*own).adapter;
    if adapter.is_null() {
        return match (*own).major[usize::from(major)] {
            Some(call) => call(device, irp),
            None => Irp::finish(irp, INVALID_DEVICE_REQUEST, 0),
        };
    }
    match major {
        major::PNP => plug_and_play(device, adapter, irp),
        major::POWER => power(adapter, irp),
        major::SHUTDOWN => {
            (*adapter).shut_down();
            Irp::finish(irp, SUCCESS, 0)
        }
        major::CREATE | major::CLOSE | major::CLEANUP => Irp::finish(irp, SUCCESS, 0),
        // The network is used through the system.
        _ => Irp::finish(irp, INVALID_DEVICE_REQUEST, 0),
    }
}

unsafe fn pass(adapter: *mut Adapter, irp: *mut Irp) -> i32 {
    Irp::skip(irp);
    IofCallDriver((*adapter).below, irp)
}

/// Waits until those below have done their part.
unsafe fn pass_and_wait(adapter: *mut Adapter, irp: *mut Irp) -> i32 {
    unsafe extern "win64" fn done(_: *mut Device, _: *mut Irp, event: *mut c_void) -> i32 {
        Event::set(event.cast());
        MORE_PROCESSING_REQUIRED
    }
    let mut event = Event::NEW;
    Event::prepare(&raw mut event);
    Irp::copy_to_next(irp);
    Irp::when_done(irp, done, (&raw mut event).cast());
    IofCallDriver((*adapter).below, irp);
    Event::wait(&raw mut event, None);
    (*irp).io.status
}

unsafe fn power(adapter: *mut Adapter, irp: *mut Irp) -> i32 {
    const SET: u8 = 2;
    const OF_SYSTEM: u32 = 0;
    /// `PowerSystemWorking`. The following ones are of less energy, up to off.
    const WORKING: u32 = 1;
    let stack = *(*irp).stack;
    if stack.minor == SET && stack.parameters[1] as u32 == OF_SYSTEM {
        match stack.parameters[2] as u32 {
            WORKING => (*adapter).wake(),
            state if state > WORKING => (*adapter).sleep(),
            _ => {}
        }
    }
    PoStartNextPowerIrp(irp);
    Irp::skip(irp);
    PoCallDriver((*adapter).below, irp)
}

unsafe fn plug_and_play(device: *mut Device, adapter: *mut Adapter, irp: *mut Irp) -> i32 {
    mod minor {
        pub const START: u8 = 0;
        pub const QUERY_REMOVE: u8 = 1;
        pub const REMOVE: u8 = 2;
        pub const CANCEL_REMOVE: u8 = 3;
        pub const STOP: u8 = 4;
        pub const QUERY_STOP: u8 = 5;
        pub const CANCEL_STOP: u8 = 6;
        pub const FILTER_RESOURCES: u8 = 13;
        pub const SURPRISE: u8 = 0x17;
    }
    use adapter::halt;
    let own = &*adapter;
    let pnp = (*own.driver).pnp.get();
    let stack = *(*irp).stack;
    match stack.minor {
        minor::START => {
            let mut status = pass_and_wait(adapter, irp);
            if let Some(start) = pnp.and_then(|one| one.start)
                && is_good(status)
            {
                status = start(own.add_context.get(), irp);
            }
            if is_good(status) {
                let [raw, translated, ..] = stack.parameters;
                status = own.start(raw as *const u32, translated as *const u32);
            }
            let information = (*irp).io.information;
            Irp::finish(irp, status, information)
        }
        minor::FILTER_RESOURCES => {
            let mut status = pass_and_wait(adapter, irp);
            if let Some(filter) = pnp.and_then(|one| one.filter) {
                status = filter(own.add_context.get(), irp);
            }
            let information = (*irp).io.information;
            Irp::finish(irp, status, information)
        }
        minor::QUERY_REMOVE | minor::QUERY_STOP | minor::CANCEL_REMOVE | minor::CANCEL_STOP => {
            (*irp).io.status = SUCCESS;
            pass(adapter, irp)
        }
        minor::STOP => {
            own.stop(halt::STOPPED);
            (*irp).io.status = SUCCESS;
            pass(adapter, irp)
        }
        minor::SURPRISE => {
            own.tell(adapter::event::SURPRISE);
            own.stop(halt::SURPRISE);
            (*irp).io.status = SUCCESS;
            pass(adapter, irp)
        }
        minor::REMOVE => {
            own.stop(halt::DISABLED);
            if let Some(remove) = pnp.and_then(|one| one.remove) {
                remove(own.add_context.get());
            }
            (*irp).io.status = SUCCESS;
            let status = pass(adapter, irp);
            IoDetachDevice(own.below);
            Adapter::destroy(adapter);
            IoDeleteDevice(device);
            status
        }
        _ => pass(adapter, irp),
    }
}

// The devices for the programs.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisRegisterDeviceEx(
    handle: *mut c_void,
    attributes: *const DeviceAttributes,
    result: *mut *mut Device,
    device_handle: *mut *mut c_void,
) -> i32 {
    const NETWORK: u32 = 0x17;
    const SECURE_OPEN: u32 = 0x100;
    const INITIALIZING: u32 = 0x80;
    let own = &*attributes;
    let Some(driver) = find(handle).filter(|_| own.header.kind == kind::DEVICE) else {
        return NOT_SUPPORTED;
    };
    let mut device = null_mut();
    let object = (*driver).object;
    let size = size_of::<Extension>() as u32 + own.extension;
    let status = IoCreateDevice(object, size, own.name, NETWORK, SECURE_OPEN, 0, &mut device);
    if !is_good(status) {
        return status;
    }
    let place = extension(device);
    (*place).major = *own.major;
    (*place).link = UnicodeString::NONE;
    if !own.link.is_null() {
        let status = IoCreateSymbolicLink(own.link, own.name);
        if !is_good(status) {
            IoDeleteDevice(device);
            return status;
        }
        let name = UnicodeString::copy(own.link).leak();
        (*place).link = UnicodeString::of(name);
    }
    // The cards set theirs when they are registered, which may be later than this.
    (*object).major = [Some(dispatch); major::COUNT];
    (*device).flags &= !INITIALIZING;
    *result = device;
    *device_handle = device.cast();
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDeregisterDeviceEx(handle: *mut c_void) {
    let device: *mut Device = handle.cast();
    let link = (*extension(device)).link;
    if !link.buffer.is_null() {
        IoDeleteSymbolicLink(&link);
        let units = core::ptr::slice_from_raw_parts_mut(link.buffer, link.maximum as usize / 2);
        drop(Box::from_raw(units));
    }
    IoDeleteDevice(device);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisGetDeviceReservedExtension(device: *mut Device) -> *mut c_void {
    extension(device).add(1).cast()
}

// Protocols and filters.

/// A protocol can be there without being joined to any card, as those that nobody has installed are in
/// Windows. Here they always are so.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisRegisterProtocolDriver(
    _: Context,
    characteristics: *const Protocol,
    result: *mut *mut c_void,
) -> i32 {
    if (*characteristics).header.kind != kind::PROTOCOL {
        return status::BAD_CHARACTERISTICS;
    }
    DbgPrint(
        c"NDIS: el protocolo %wZ no se unirá a ninguna tarjeta.\n".as_ptr(),
        &raw const (*characteristics).name,
    );
    *result = Box::into_raw(Box::new(0u64)).cast();
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisDeregisterProtocolDriver(protocol: *mut c_void) {
    drop(Box::from_raw(protocol.cast::<u64>()));
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisOpenAdapterEx(
    _: *mut c_void,
    _: Context,
    _: *mut c_void,
    _: *mut c_void,
    _: *mut *mut c_void,
) -> i32 {
    NOT_SUPPORTED
}

/// Nobody has one open.
#[unsafe(no_mangle)]
pub extern "win64" fn NdisCloseAdapterEx(_: *mut c_void) -> i32 {
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisOidRequest(_: *mut c_void, _: *mut Oid) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisSendNetBufferLists(_: *mut c_void, _: *mut List, _: u32, _: u32) {}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisReturnNetBufferLists(_: *mut c_void, _: *mut List, _: u32) {}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisFRegisterFilterDriver(
    _: *mut Driver,
    _: Context,
    _: *mut c_void,
    _: *mut *mut c_void,
) -> i32 {
    NOT_SUPPORTED
}

// The polls of 6.85, later than our version.

#[unsafe(no_mangle)]
pub extern "win64" fn NdisRegisterPoll(
    _: *mut Adapter,
    _: Context,
    _: *mut c_void,
    _: *mut *mut c_void,
) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisDeregisterPoll(_: *mut c_void) {}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisSetPollAffinity(_: *mut c_void, _: *mut c_void) {}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisRequestPoll(_: *mut c_void, _: *mut c_void) {}
