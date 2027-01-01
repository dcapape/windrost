//! The requests: those of the programs, each of which is an IRP, and those that the driver makes for
//! others. What has to do with sending them is in `target`.

use crate::device::{self, Own as Device};
use crate::locks;
use crate::memory::{self, Memory};
use crate::nt::{self, *};
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::target::Sending;
use crate::{queue, violation, work};
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

pub type Cancel = unsafe extern "win64" fn(Handle);

pub struct Request {
    irp: Cell<*mut Irp>,
    /// It was made here, and goes with the request.
    frees_irp: bool,
    /// Null, in those that the driver makes.
    device: Handle,
    /// The one that has it, or that gave it.
    pub queue: Cell<Handle>,
    pub file: Cell<Handle>,
    /// The driver has already seen it.
    pub was_given: Cell<bool>,
    /// The driver knows that the device stops, and keeps it.
    pub is_acknowledged: Cell<bool>,
    information: Cell<u64>,
    cancel: Cell<Option<Cancel>>,
    /// What it gives and what it wants, once they have been asked for as memory.
    memories: [Cell<Handle>; 2],
    /// For what only has an address.
    mdls: [Cell<*mut Mdl>; 2],
    pub sending: Sending,
}

impl Body for Request {
    const KIND: Kind = Kind::Request;

    unsafe fn dispose(&self, _: Handle) {
        for mdl in &self.mdls {
            let mdl = mdl.replace(null_mut());
            if !mdl.is_null() {
                IoFreeMdl(mdl);
            }
        }
        self.sending.clear(self.irp.get());
        if self.frees_irp && !self.irp.get().is_null() {
            IoFreeIrp(self.irp.replace(null_mut()));
        }
    }
}

/// `WDF_REQUEST_PARAMETERS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parameters {
    size: u16,
    minor: u8,
    pub kind: u32,
    pub values: [u64; 4],
}

impl Parameters {
    pub unsafe fn of(irp: *mut Irp) -> Self {
        let stack = &*(*irp).stack;
        Self {
            size: size_of::<Self>() as u16,
            minor: stack.minor,
            kind: stack.major.into(),
            values: match stack.major {
                // The sizes are of 32 bits, and the rest of each place is not theirs.
                major::READ | major::WRITE => {
                    let [length, key, offset, _] = stack.parameters;
                    [low(length), low(key), offset, 0]
                }
                major::CONTROL | major::INTERNAL_CONTROL => {
                    let [output, input, code, buffer] = stack.parameters;
                    [low(output), low(input), low(code), buffer]
                }
                _ => stack.parameters,
            },
        }
    }

    pub fn is_empty_transfer(&self) -> bool {
        let moves = self.kind == major::READ.into() || self.kind == major::WRITE.into();
        moves && self.values[0] == 0
    }

    pub unsafe fn write(&self, target: *mut Self) {
        let size = usize::from((*target).size).min(size_of::<Self>());
        let source = (&raw const *self).cast::<u8>();
        target
            .cast::<u8>()
            .add(2)
            .copy_from_nonoverlapping(source.add(2), size.saturating_sub(2));
    }
}

fn low(value: u64) -> u64 {
    value & 0xFFFF_FFFF
}

impl Request {
    pub fn irp(&self) -> *mut Irp {
        self.irp.get()
    }

    fn new(irp: *mut Irp, device: Handle, frees_irp: bool) -> Self {
        Self {
            irp: Cell::new(irp),
            frees_irp,
            device,
            queue: Cell::new(null_mut()),
            file: Cell::new(null_mut()),
            was_given: Cell::new(false),
            is_acknowledged: Cell::new(false),
            information: Cell::new(0),
            cancel: Cell::new(None),
            memories: [const { Cell::new(null_mut()) }; 2],
            mdls: [const { Cell::new(null_mut()) }; 2],
            sending: Sending::new(),
        }
    }

    /// It ends without anybody having cancelled it.
    unsafe fn unmark(&self, own: Handle) {
        let was_marked = Irp::set_cancel(self.irp(), None).is_some();
        if was_marked && self.cancel.take().is_some() {
            object::leave(own);
        }
    }

    /// The driver has said that it can be cancelled.
    pub unsafe fn is_marked(&self) -> bool {
        self.cancel.get().is_some() && (*self.irp()).cancel_routine.is_some()
    }
}

pub unsafe fn from_irp(device: Handle, irp: *mut Irp, file: Handle) -> Result<Handle> {
    let own = body::<Device>(device);
    let request = object::create_under(
        device,
        &own.options.request_settings,
        Request::new(irp, device, false),
    )?;
    let file = if file.is_null() {
        device::file_of(device, (*(*irp).stack).file)
    } else {
        file
    };
    let body_of = body::<Request>(request);
    body_of.file.set(file);
    body_of.sending.prepare(request);
    // What a program has not been given is not told to it.
    (*irp).io.information = 0;
    Ok(request)
}

pub unsafe fn file(request: Handle) -> Handle {
    body::<Request>(request).file.get()
}

/// The driver has ended with it.
pub unsafe fn finish(request: Handle, status: i32, information: u64) {
    let own = body::<Request>(request);
    let irp = own.irp();
    if irp.is_null() || !object::start_deleting(request) {
        // It had already ended.
        violation(6, request as u64);
    }
    own.unmark(request);
    let (queue, device) = (own.queue.replace(null_mut()), own.device);
    if !queue.is_null() {
        object::refer(queue);
    }
    // What is below it, such as its memory, goes before the program goes on.
    object::clean(request);
    if !device.is_null() {
        let file = own.file.get();
        if (*(*irp).stack).major == major::CREATE && !is_good(status) && !file.is_null() {
            device::forget_file(device, file);
        }
        Irp::finish(irp, status, information);
    }
    if !queue.is_null() {
        queue::gone(queue, request);
        object::leave(queue);
    }
    object::leave(request);
}

/// The one below ends it: nobody here will know when.
pub unsafe fn let_go(request: Handle, below: *mut nt::Device) {
    let own = body::<Request>(request);
    let (irp, queue) = (own.irp(), own.queue.replace(null_mut()));
    if !object::start_deleting(request) {
        violation(6, request as u64);
    }
    own.unmark(request);
    if !queue.is_null() {
        object::refer(queue);
    }
    object::clean(request);
    Irp::skip(irp);
    IofCallDriver(below, irp);
    if !queue.is_null() {
        queue::gone(queue, request);
        object::leave(queue);
    }
    object::leave(request);
}

// Cancelling.

unsafe extern "win64" fn cancel_marked(_: *mut nt::Device, irp: *mut Irp) {
    IoReleaseCancelSpinLock((*irp).cancel_irql);
    tell_cancelled((*irp).driver_context[0].cast());
}

/// The reference that it has is for this.
unsafe fn tell_cancelled(request: Handle) {
    unsafe extern "win64" fn later(request: *mut c_void) {
        tell_now(request.cast());
    }
    let own = body::<Request>(request);
    let queue = own.queue.get();
    if queue.is_null() {
        return tell_now(request);
    }
    let turn = object::turn(queue);
    let has_turn = !turn.is_null() && (*turn).is_own();
    if has_turn || (*queue).is_passive && KeGetCurrentIrql() != 0 {
        work::later(later, request.cast());
    } else {
        tell_now(request);
    }
}

unsafe fn tell_now(request: Handle) {
    let own = body::<Request>(request);
    let queue = own.queue.get();
    let turn = if queue.is_null() {
        core::ptr::null()
    } else {
        object::turn(queue)
    };
    if let Some(cancel) = own.cancel.take() {
        locks::with(turn, || cancel(request));
    }
    object::leave(request);
}

/// The device goes away. What the driver does not let cancel, it ends itself.
pub unsafe fn cancel_if_marked(request: Handle) {
    let own = body::<Request>(request);
    if own.is_marked() && Irp::set_cancel(own.irp(), None).is_some() {
        tell_cancelled(request);
    }
}

pub unsafe extern "win64" fn mark_cancelable_new(
    _: Handle,
    request: Handle,
    call: Option<Cancel>,
) -> i32 {
    let own = body::<Request>(request);
    let irp = own.irp();
    if call.is_none() {
        return INVALID_PARAMETER;
    }
    if own.is_marked() {
        return WDF_REQUEST_ALREADY_PENDING;
    }
    own.cancel.set(call);
    // It is left in `tell_now`, or when it is taken back.
    object::refer(request);
    (*irp).driver_context[0] = request.cast();
    Irp::set_cancel(irp, Some(cancel_marked));
    if Irp::is_cancelled(irp) && Irp::set_cancel(irp, None).is_some() {
        own.cancel.set(None);
        object::leave(request);
        return CANCELLED;
    }
    SUCCESS
}

pub unsafe extern "win64" fn mark_cancelable(
    globals: Handle,
    request: Handle,
    call: Option<Cancel>,
) {
    if mark_cancelable_new(globals, request, call) == CANCELLED {
        body::<Request>(request).cancel.set(call);
        object::refer(request);
        tell_cancelled(request);
    }
}

pub unsafe extern "win64" fn unmark_cancelable(_: Handle, request: Handle) -> i32 {
    let own = body::<Request>(request);
    if Irp::set_cancel(own.irp(), None).is_some() {
        own.cancel.set(None);
        object::leave(request);
        return SUCCESS;
    }
    if Irp::is_cancelled(own.irp()) {
        CANCELLED
    } else {
        INVALID_DEVICE_REQUEST
    }
}

pub unsafe extern "win64" fn is_cancelled(_: Handle, request: Handle) -> u8 {
    Irp::is_cancelled(body::<Request>(request).irp()).into()
}

// Ending.

pub unsafe extern "win64" fn complete(_: Handle, request: Handle, status: i32) {
    let information = body::<Request>(request).information.get();
    finish(request, status, information);
}

pub unsafe extern "win64" fn complete_boosted(_: Handle, request: Handle, status: i32, _: i8) {
    complete(null_mut(), request, status);
}

pub unsafe extern "win64" fn complete_with(_: Handle, request: Handle, status: i32, count: u64) {
    finish(request, status, count);
}

pub unsafe extern "win64" fn set_information(_: Handle, request: Handle, count: u64) {
    body::<Request>(request).information.set(count);
}

pub unsafe extern "win64" fn get_information(_: Handle, request: Handle) -> u64 {
    body::<Request>(request).information.get()
}

// What it says.

pub unsafe extern "win64" fn get_parameters(_: Handle, request: Handle, target: *mut Parameters) {
    Parameters::of(body::<Request>(request).irp()).write(target);
}

pub unsafe extern "win64" fn get_irp(_: Handle, request: Handle) -> *mut Irp {
    body::<Request>(request).irp()
}

pub unsafe extern "win64" fn get_file(_: Handle, request: Handle) -> Handle {
    file(request)
}

pub unsafe extern "win64" fn get_queue(_: Handle, request: Handle) -> Handle {
    body::<Request>(request).queue.get()
}

pub unsafe extern "win64" fn get_mode(_: Handle, request: Handle) -> u8 {
    (*body::<Request>(request).irp()).mode
}

pub unsafe extern "win64" fn is_32_bit(_: Handle, request: Handle) -> u8 {
    IoIs32bitProcess(body::<Request>(request).irp())
}

pub unsafe extern "win64" fn get_process(_: Handle, request: Handle) -> u32 {
    IoGetRequestorProcessId(body::<Request>(request).irp())
}

// Its memory.

#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// What the program gives.
    Input = 0,
    Output = 1,
}

enum Place {
    /// An address of the kernel.
    Kernel(*mut u8),
    Mdl(*mut Mdl),
    /// An address of the program, without anything that checks it.
    User(*mut u8),
}

/// `METHOD_...`, in the last two bits of an order.
mod method {
    pub const BUFFERED: u64 = 0;
    pub const NEITHER: u64 = 3;
}

impl Request {
    unsafe fn place(&self, side: Side) -> Result<(Place, usize)> {
        const BUFFERED: u32 = 0x4;
        const DIRECT: u32 = 0x10;
        let irp = self.irp();
        let parameters = Parameters::of(irp);
        let [first, second, third, last] = parameters.values;
        match parameters.kind as u8 {
            major::CONTROL | major::INTERNAL_CONTROL => {
                let size = if side == Side::Input { second } else { first } as usize;
                let place = match third & 3 {
                    method::NEITHER if side == Side::Input => Place::User(last as *mut u8),
                    method::NEITHER => Place::User((*irp).user_buffer),
                    method::BUFFERED => Place::Kernel((*irp).system_buffer),
                    _ if side == Side::Input => Place::Kernel((*irp).system_buffer),
                    _ => Place::Mdl((*irp).mdl),
                };
                Ok((place, size))
            }
            kind @ (major::READ | major::WRITE) => {
                if (kind == major::WRITE) != (side == Side::Input) {
                    return Err(INVALID_DEVICE_REQUEST);
                }
                let flags = (*(*(*irp).stack).device).flags;
                let place = if flags & BUFFERED != 0 {
                    Place::Kernel((*irp).system_buffer)
                } else if flags & DIRECT != 0 {
                    Place::Mdl((*irp).mdl)
                } else {
                    Place::User((*irp).user_buffer)
                };
                Ok((place, first as usize))
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }

    /// Where it can be read from here, and how much there is.
    unsafe fn buffer(&self, side: Side, minimum: usize) -> Result<(*mut u8, usize)> {
        let (place, size) = self.place(side)?;
        let address = match place {
            Place::User(_) => return Err(INVALID_DEVICE_REQUEST),
            _ if size == 0 || size < minimum => return Err(BUFFER_TOO_SMALL),
            Place::Kernel(address) => address,
            Place::Mdl(mdl) if mdl.is_null() => null_mut(),
            Place::Mdl(mdl) => Mdl::system_address(mdl),
        };
        if address.is_null() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        Ok((address, size))
    }

    unsafe fn mdl(&self, side: Side) -> Result<*mut Mdl> {
        let (place, size) = self.place(side)?;
        if size == 0 {
            return Err(BUFFER_TOO_SMALL);
        }
        match place {
            Place::Mdl(mdl) => Ok(mdl),
            Place::User(_) => Err(INVALID_DEVICE_REQUEST),
            Place::Kernel(address) => {
                let kept = &self.mdls[side as usize];
                if kept.get().is_null() {
                    let mdl = IoAllocateMdl(address, size as u32, 0, 0, null_mut());
                    if mdl.is_null() {
                        return Err(INSUFFICIENT_RESOURCES);
                    }
                    MmBuildMdlForNonPagedPool(mdl);
                    kept.set(mdl);
                }
                Ok(kept.get())
            }
        }
    }
}

unsafe fn answer<T>(found: Result<T>, result: *mut T) -> i32 {
    match found {
        Ok(found) => {
            *result = found;
            SUCCESS
        }
        Err(error) => error,
    }
}

unsafe fn give_buffer(
    found: Result<(*mut u8, usize)>,
    buffer: *mut *mut u8,
    length: *mut usize,
) -> i32 {
    let (address, size, status) = match found {
        Ok((address, size)) => (address, size, SUCCESS),
        Err(error) => (null_mut(), 0, error),
    };
    *buffer = address;
    if !length.is_null() {
        *length = size;
    }
    status
}

pub unsafe extern "win64" fn input_buffer(
    _: Handle,
    request: Handle,
    minimum: usize,
    buffer: *mut *mut u8,
    length: *mut usize,
) -> i32 {
    let found = body::<Request>(request).buffer(Side::Input, minimum);
    give_buffer(found, buffer, length)
}

pub unsafe extern "win64" fn output_buffer(
    _: Handle,
    request: Handle,
    minimum: usize,
    buffer: *mut *mut u8,
    length: *mut usize,
) -> i32 {
    let found = body::<Request>(request).buffer(Side::Output, minimum);
    give_buffer(found, buffer, length)
}

unsafe fn user(request: Handle, side: Side, minimum: usize) -> Result<(*mut u8, usize)> {
    match body::<Request>(request).place(side)? {
        (Place::User(_), size) if size == 0 || size < minimum => Err(BUFFER_TOO_SMALL),
        (Place::User(address), size) => Ok((address, size)),
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

pub unsafe extern "win64" fn user_input(
    _: Handle,
    request: Handle,
    minimum: usize,
    buffer: *mut *mut u8,
    length: *mut usize,
) -> i32 {
    give_buffer(user(request, Side::Input, minimum), buffer, length)
}

pub unsafe extern "win64" fn user_output(
    _: Handle,
    request: Handle,
    minimum: usize,
    buffer: *mut *mut u8,
    length: *mut usize,
) -> i32 {
    give_buffer(user(request, Side::Output, minimum), buffer, length)
}

unsafe fn memory_of(request: Handle, side: Side) -> Result<Handle> {
    let own = body::<Request>(request);
    let kept = &own.memories[side as usize];
    if kept.get().is_null() {
        let (address, size) = own.buffer(side, 0)?;
        let memory = Memory::borrowed(address, size);
        kept.set(object::create_under(request, &Settings::NONE, memory)?);
    }
    Ok(kept.get())
}

pub unsafe extern "win64" fn input_memory(_: Handle, request: Handle, result: *mut Handle) -> i32 {
    answer(memory_of(request, Side::Input), result)
}

pub unsafe extern "win64" fn output_memory(_: Handle, request: Handle, result: *mut Handle) -> i32 {
    answer(memory_of(request, Side::Output), result)
}

pub unsafe extern "win64" fn input_mdl(_: Handle, request: Handle, result: *mut *mut Mdl) -> i32 {
    answer(body::<Request>(request).mdl(Side::Input), result)
}

pub unsafe extern "win64" fn output_mdl(_: Handle, request: Handle, result: *mut *mut Mdl) -> i32 {
    answer(body::<Request>(request).mdl(Side::Output), result)
}

/// To be read while the program goes on: it stays in its place until the request ends.
unsafe fn lock_user(
    request: Handle,
    buffer: *mut u8,
    length: usize,
    operation: u32,
    result: *mut Handle,
) -> i32 {
    if length == 0 {
        return INVALID_BUFFER_SIZE;
    }
    let Ok(size) = u32::try_from(length) else {
        return INVALID_BUFFER_SIZE;
    };
    let mdl = IoAllocateMdl(buffer, size, 0, 0, null_mut());
    if mdl.is_null() {
        return INSUFFICIENT_RESOURCES;
    }
    let mode = (*body::<Request>(request).irp()).mode;
    let status = lock_pages_guarded(mdl, mode, operation);
    if !is_good(status) {
        IoFreeMdl(mdl);
        return status;
    }
    let address = Mdl::system_address(mdl);
    if address.is_null() {
        MmUnlockPages(mdl);
        IoFreeMdl(mdl);
        return INSUFFICIENT_RESOURCES;
    }
    let memory = Memory::locked(address, length, mdl);
    answer(
        object::create_under(request, &Settings::NONE, memory),
        result,
    )
}

pub unsafe extern "win64" fn lock_user_read(
    _: Handle,
    request: Handle,
    buffer: *mut u8,
    length: usize,
    result: *mut Handle,
) -> i32 {
    lock_user(request, buffer, length, 0, result)
}

pub unsafe extern "win64" fn lock_user_write(
    _: Handle,
    request: Handle,
    buffer: *mut u8,
    length: usize,
    result: *mut Handle,
) -> i32 {
    lock_user(request, buffer, length, 1, result)
}

// Those that the driver makes.

pub unsafe fn make(
    parent: Handle,
    settings: *const Settings,
    irp: *mut Irp,
    frees_irp: bool,
) -> Result<Handle> {
    if irp.is_null() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let own = Request::new(irp, null_mut(), frees_irp);
    let request = match object::create_under(parent, settings, own) {
        Ok(request) => request,
        Err(error) => {
            if frees_irp {
                IoFreeIrp(irp);
            }
            return Err(error);
        }
    };
    body::<Request>(request).sending.prepare(request);
    Ok(request)
}

pub unsafe extern "win64" fn create(
    globals: Handle,
    settings: *const Settings,
    target: Handle,
    result: *mut Handle,
) -> i32 {
    let size = crate::target::stack_size(target);
    let irp = IoAllocateIrp(size, 0);
    answer(make(object::driver(globals), settings, irp, true), result)
}

pub unsafe extern "win64" fn create_from_irp(
    globals: Handle,
    settings: *const Settings,
    irp: *mut Irp,
    frees_irp: u8,
    result: *mut Handle,
) -> i32 {
    answer(
        make(object::driver(globals), settings, irp, frees_irp != 0),
        result,
    )
}

/// `WDF_REQUEST_REUSE_PARAMS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reuse {
    size: u32,
    flags: u32,
    status: i32,
    irp: *mut Irp,
}

impl Reuse {
    pub const NEW: Self = Self {
        size: size_of::<Self>() as u32,
        flags: 0,
        status: SUCCESS,
        irp: null_mut(),
    };
}

pub unsafe extern "win64" fn reuse(_: Handle, request: Handle, parameters: *const Reuse) -> i32 {
    const OTHER_IRP: u32 = 1;
    let (own, parameters) = (body::<Request>(request), object::read(parameters));
    own.sending.clear(own.irp());
    own.information.set(0);
    if parameters.flags & OTHER_IRP != 0 {
        if own.frees_irp {
            return INVALID_DEVICE_REQUEST;
        }
        own.irp.set(parameters.irp);
    }
    let irp = own.irp();
    if own.frees_irp {
        IoReuseIrp(irp, parameters.status);
    } else if !irp.is_null() {
        (*irp).io.status = parameters.status;
    }
    SUCCESS
}

pub unsafe extern "win64" fn is_reserved(_: Handle, _: Handle) -> u8 {
    0
}

/// The memory object that the driver gives, if it is one.
pub unsafe fn piece(memory: Handle, offset: *const memory::Offset) -> Result<(*mut u8, usize)> {
    if memory.is_null() {
        return Ok((null_mut(), 0));
    }
    memory::part(memory, offset)
}
