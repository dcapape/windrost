//! What the kernel sends to the devices: plug and play, energy, and the requests of the programs, which
//! go on to their queues. The driver is called in the order that Microsoft documents.

use crate::device::{self, Own};
use crate::nt::*;
use crate::object::{self, Handle, body};
use crate::{children, dma, interrupt, queue, resources};
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

/// `WDF_POWER_DEVICE_STATE`.
const D3_FINAL: u32 = 5;

/// How far it has got.
#[derive(Default)]
pub struct Phase {
    is_prepared: Cell<bool>,
    is_on: Cell<bool>,
    is_started: Cell<bool>,
    /// The input and output that the driver manages itself has started once.
    has_own_io: Cell<bool>,
    translated: Cell<Option<(u64, u64)>>,
}

impl Phase {
    pub fn is_on(&self) -> bool {
        self.is_on.get()
    }

    pub fn is_started(&self) -> bool {
        self.is_started.get()
    }
}

/// All that reaches a driver enters here.
pub unsafe extern "win64" fn dispatch(object: *mut Device, irp: *mut Irp) -> i32 {
    let device = device::of(object);
    if device.is_null() {
        return Irp::finish(irp, INVALID_DEVICE_REQUEST, 0);
    }
    let (major, minor) = ((*(*irp).stack).major, (*(*irp).stack).minor);
    let before =
        body::<Own>(device).options.before.iter().find(|one| {
            one.major == major && (one.minors.is_empty() || one.minors.contains(&minor))
        });
    match before {
        Some(before) => (before.call)(device, irp),
        None => attend(device, irp),
    }
}

/// The driver has seen it, and has passed over its place in the stack.
pub unsafe extern "win64" fn dispatch_seen(_: Handle, device: Handle, irp: *mut Irp) -> i32 {
    Irp::unskip(irp);
    attend(device, irp)
}

unsafe fn attend(device: Handle, irp: *mut Irp) -> i32 {
    match (*(*irp).stack).major {
        major::PNP => plug_and_play(device, irp),
        major::POWER => power(device, irp),
        major::CREATE | major::CLOSE | major::CLEANUP => files(device, irp),
        major::READ | major::WRITE | major::CONTROL | major::INTERNAL_CONTROL => {
            queue::arrive(device, irp, null_mut())
        }
        major::SHUTDOWN => {
            body::<Own>(device).tell_shutdown(device);
            pass_or(device, irp, SUCCESS)
        }
        _ => pass_or(device, irp, INVALID_DEVICE_REQUEST),
    }
}

/// Filters leave to the one below what they do not attend to. The others end it.
pub unsafe fn pass_or(device: Handle, irp: *mut Irp, status: i32) -> i32 {
    let own = body::<Own>(device);
    if own.options.is_filter {
        pass(own, irp)
    } else {
        Irp::finish(irp, status, 0)
    }
}

unsafe fn pass(own: &Own, irp: *mut Irp) -> i32 {
    if own.below.is_null() {
        return Irp::finish(irp, INVALID_DEVICE_REQUEST, 0);
    }
    Irp::skip(irp);
    IofCallDriver(own.below, irp)
}

/// Waits until those below have done their part.
unsafe fn pass_and_wait(own: &Own, irp: *mut Irp) -> i32 {
    unsafe extern "win64" fn done(_: *mut Device, _: *mut Irp, event: *mut c_void) -> i32 {
        Event::set(event.cast());
        MORE_PROCESSING_REQUIRED
    }
    let mut event = Event::NEW;
    Event::prepare(&raw mut event);
    Irp::copy_to_next(irp);
    Irp::when_done(irp, done, (&raw mut event).cast());
    IofCallDriver(own.below, irp);
    Event::wait(&raw mut event, None);
    (*irp).io.status
}

unsafe fn files(device: Handle, irp: *mut Irp) -> i32 {
    let own = body::<Own>(device);
    let (major, object) = ((*(*irp).stack).major, (*(*irp).stack).file);
    if major == major::CREATE {
        let has_route = !(*own.routes.get())[usize::from(major)].is_null();
        let has_call = own.options.files.is_some_and(|one| one.create.is_some());
        let file = match device::open_file(device, object) {
            Ok(file) => file,
            Err(error) => return Irp::finish(irp, error, 0),
        };
        if has_route || has_call {
            return queue::arrive(device, irp, file);
        }
        return pass_or(device, irp, SUCCESS);
    }
    let file = device::file_of(device, object);
    if let Some(files) = own.options.files.filter(|_| !file.is_null()) {
        let call = match major {
            major::CLEANUP => files.cleanup,
            _ => files.close,
        };
        if let Some(call) = call {
            call(file);
        }
        if major == major::CLOSE {
            device::forget_file(device, file);
        }
    }
    pass_or(device, irp, SUCCESS)
}

unsafe fn power(device: Handle, irp: *mut Irp) -> i32 {
    const SET: u8 = 2;
    const OF_SYSTEM: u64 = 0;
    /// `PowerSystemWorking`. The following ones are of less energy, up to off.
    const WORKING: u32 = 1;
    let own = body::<Own>(device);
    let stack = *(*irp).stack;
    if stack.minor == SET
        && stack.parameters[1] as u32 as u64 == OF_SYSTEM
        && own.phase.is_started()
    {
        match stack.parameters[2] as u32 {
            WORKING if !own.phase.is_on.get() => {
                turn_on(device, own).err();
            }
            state if state > WORKING && own.phase.is_on.get() => turn_off(device, own, false),
            _ => {}
        }
    }
    PoStartNextPowerIrp(irp);
    if own.below.is_null() {
        return Irp::finish(irp, SUCCESS, 0);
    }
    Irp::skip(irp);
    PoCallDriver(own.below, irp)
}

unsafe fn plug_and_play(device: Handle, irp: *mut Irp) -> i32 {
    mod minor {
        pub const START: u8 = 0;
        pub const QUERY_REMOVE: u8 = 1;
        pub const REMOVE: u8 = 2;
        pub const CANCEL_REMOVE: u8 = 3;
        pub const STOP: u8 = 4;
        pub const QUERY_STOP: u8 = 5;
        pub const CANCEL_STOP: u8 = 6;
        pub const RELATIONS: u8 = 7;
        pub const CAPABILITIES: u8 = 9;
        pub const STATE: u8 = 0x14;
        pub const SURPRISE: u8 = 0x17;
    }
    /// `BusRelations`.
    const OF_BUS: u32 = 0;
    let own = body::<Own>(device);
    if own.below.is_null() && own.identity.is_none() {
        return Irp::finish(irp, NOT_SUPPORTED, 0);
    }
    let calls = &own.options.callbacks;
    let stack = *(*irp).stack;
    match stack.minor {
        minor::START => {
            let mut status = match own.identity {
                Some(_) => SUCCESS,
                None => pass_and_wait(own, irp),
            };
            if is_good(status) {
                let [raw, translated, ..] = stack.parameters;
                status = start(device, own, raw as *const u32, translated as *const u32)
                    .err()
                    .unwrap_or(SUCCESS);
            }
            let information = (*irp).io.information;
            Irp::finish(irp, status, information)
        }
        minor::QUERY_REMOVE | minor::QUERY_STOP => {
            let call = match stack.minor {
                minor::QUERY_REMOVE => calls.query_remove,
                _ => calls.query_stop,
            };
            let status = call.map_or(SUCCESS, |call| call(device));
            if !is_good(status) {
                return Irp::finish(irp, status, 0);
            }
            (*irp).io.status = SUCCESS;
            pass_down(own, irp)
        }
        minor::CANCEL_REMOVE | minor::CANCEL_STOP => {
            (*irp).io.status = SUCCESS;
            pass_down(own, irp)
        }
        minor::STOP => {
            stop(device, own);
            (*irp).io.status = SUCCESS;
            pass_down(own, irp)
        }
        minor::SURPRISE => {
            if let Some(call) = calls.surprise {
                call(device);
            }
            stop(device, own);
            (*irp).io.status = SUCCESS;
            pass_down(own, irp)
        }
        minor::REMOVE => {
            stop(device, own);
            if own.phase.has_own_io.take() {
                if let Some(call) = calls.own_io_flush {
                    call(device);
                }
                if let Some(call) = calls.own_io_cleanup {
                    call(device);
                }
            }
            if let Some(identity) = &own.identity {
                children::removed(device, identity);
                return Irp::finish(irp, SUCCESS, 0);
            }
            (*irp).io.status = SUCCESS;
            let status = pass(own, irp);
            forget(device);
            status
        }
        minor::RELATIONS if stack.parameters[0] as u32 == OF_BUS => {
            match children::relations(device, (*irp).io.information) {
                Some(Ok(list)) => {
                    (*irp).io = IoStatus {
                        status: SUCCESS,
                        information: list,
                    };
                }
                Some(Err(error)) => return Irp::finish(irp, error, 0),
                None => {}
            }
            pass_down(own, irp)
        }
        minor::CAPABILITIES => {
            let target = stack.parameters[0] as *mut u32;
            if let Some(identity) = own.identity.as_ref().filter(|_| !target.is_null()) {
                children::capabilities(device, identity, target);
                return Irp::finish(irp, SUCCESS, 0);
            }
            let status = pass_and_wait(own, irp);
            if is_good(status) && !target.is_null() {
                device::add_capabilities(device, target);
            }
            let information = (*irp).io.information;
            Irp::finish(irp, status, information)
        }
        minor::STATE => {
            if own.identity.is_none() {
                pass_and_wait(own, irp);
            }
            let state = device::add_state(device, (*irp).io.information);
            Irp::finish(irp, SUCCESS, state)
        }
        _ => {
            let answer = match &own.identity {
                Some(identity) => children::answer(own, identity, &stack),
                None => None,
            };
            match answer {
                Some(Ok(information)) => Irp::finish(irp, SUCCESS, information),
                Some(Err(error)) => Irp::finish(irp, error, 0),
                None => pass_down(own, irp),
            }
        }
    }
}

/// To the one below. If it is the last one, it ends as it is.
unsafe fn pass_down(own: &Own, irp: *mut Irp) -> i32 {
    if own.identity.is_none() {
        return pass(own, irp);
    }
    let IoStatus {
        status,
        information,
    } = (*irp).io;
    Irp::finish(irp, status, information)
}

/// It goes away for good: also from the kernel.
pub unsafe fn forget(device: Handle) {
    let own = body::<Own>(device);
    let (object, below, has_bus) = (own.object, own.below, !own.bus.is_null());
    children::forget_all(device);
    object::delete(device);
    if !below.is_null() {
        IoDetachDevice(below);
    }
    if has_bus {
        IoDeleteDevice(object);
    }
}

unsafe fn start(device: Handle, own: &Own, raw: *const u32, translated: *const u32) -> Result {
    let raw = resources::from_kernel(device, raw)?;
    let translated = resources::from_kernel(device, translated)?;
    own.phase
        .translated
        .set(Some((raw as u64, translated as u64)));
    interrupt::assign(own, raw, translated);
    own.phase.is_prepared.set(true);
    let result = match own.options.callbacks.prepare {
        Some(prepare) => check(prepare(device, raw, translated)),
        None => Ok(()),
    };
    let result = match result {
        Ok(()) => {
            // Those created just now.
            interrupt::assign(own, raw, translated);
            turn_on(device, own)
        }
        error => error,
    };
    if result.is_err() {
        stop(device, own);
        return result;
    }
    own.phase.is_started.set(true);
    device::set_interfaces(own, true);
    children::scan_all(device);
    Ok(())
}

unsafe fn turn_on(device: Handle, own: &Own) -> Result {
    let calls = &own.options.callbacks;
    if let Some(enter) = calls.enter {
        check(enter(device, D3_FINAL))?;
    }
    own.phase.is_on.set(true);
    interrupt::connect_all(device, own)?;
    if let Some(enter) = calls.enter_after_interrupts {
        check(enter(device, D3_FINAL))?;
    }
    dma::turn_all(device, true)?;
    queue::resume_all(own);
    let own_io = match own.phase.has_own_io.replace(true) {
        false => calls.own_io_init,
        true => calls.own_io_restart,
    };
    own_io.map_or(Ok(()), |call| check(call(device)))
}

unsafe fn turn_off(device: Handle, own: &Own, is_final: bool) {
    if !own.phase.is_on.replace(false) {
        return;
    }
    let calls = &own.options.callbacks;
    if let Some(suspend) = calls.own_io_suspend.filter(|_| own.phase.has_own_io.get()) {
        suspend(device);
    }
    queue::hold_all(own, is_final);
    dma::turn_all(device, false).ok();
    if let Some(exit) = calls.exit_before_interrupts {
        exit(device, D3_FINAL);
    }
    interrupt::disconnect_all(device, own);
    if let Some(exit) = calls.exit {
        exit(device, D3_FINAL);
    }
}

/// From wherever it had got to.
unsafe fn stop(device: Handle, own: &Own) {
    own.phase.is_started.set(false);
    device::set_interfaces(own, false);
    turn_off(device, own, true);
    queue::purge_all(own);
    let lists = own.phase.translated.take();
    if own.phase.is_prepared.replace(false)
        && let Some(release) = own.options.callbacks.release
        && let Some((_, translated)) = lists
    {
        release(device, translated as Handle);
    }
    if let Some((raw, translated)) = lists {
        object::delete(raw as Handle);
        object::delete(translated as Handle);
    }
}

/// Asks the ones below for the functions that they offer (`IRP_MN_QUERY_INTERFACE`).
pub unsafe fn query_interface(
    below: *mut Device,
    kind: *const Guid,
    target: *mut c_void,
    size: u16,
    version: u16,
    data: *mut c_void,
) -> i32 {
    const QUERY_INTERFACE: u8 = 8;
    let (mut event, mut result) = (Event::NEW, IoStatus::default());
    Event::prepare(&raw mut event);
    let irp = IoBuildSynchronousFsdRequest(
        major::PNP.into(),
        below,
        null_mut(),
        0,
        core::ptr::null(),
        &raw mut event,
        &raw mut result,
    );
    if irp.is_null() {
        return INSUFFICIENT_RESOURCES;
    }
    let next = (*irp).stack.sub(1);
    (*next).minor = QUERY_INTERFACE;
    (*next).parameters = [
        kind as u64,
        u64::from(size) | u64::from(version) << 16,
        target as u64,
        data as u64,
    ];
    (*irp).io.status = NOT_SUPPORTED;
    let status = IofCallDriver(below, irp);
    if status != PENDING {
        return status;
    }
    Event::wait(&raw mut event, None);
    (&raw const result.status).read_volatile()
}

pub unsafe extern "win64" fn fdo_query_interface(
    _: Handle,
    device: Handle,
    kind: *const Guid,
    target: *mut c_void,
    size: u16,
    version: u16,
    data: *mut c_void,
) -> i32 {
    query_interface(body::<Own>(device).below, kind, target, size, version, data)
}
