//! `WDFIOTARGET`: what the driver asks of other devices, above all of the one below it.

use crate::device::{self, Own as Device};
use crate::locks::Guarded;
use crate::memory::Offset;
use crate::nt::{self, *};
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::request::{self, Request};
use crate::usb::{self, Usb};
use crate::{memory, pnp, properties, work};
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// `WDF_IO_TARGET_STATE`.
mod state {
    pub const STARTED: u32 = 1;
    pub const STOPPED: u32 = 2;
    pub const CLOSED_FOR_REMOVAL: u32 = 3;
    pub const CLOSED: u32 = 4;
    pub const PURGED: u32 = 6;
}

struct Target {
    device: Cell<*mut nt::Device>,
    /// What has been opened by its name.
    file: Cell<*mut File>,
    opened: Cell<bool>,
    state: Cell<u32>,
    sent: Guarded<Vec<Handle>>,
    usb: Usb,
}

impl Body for Target {
    const KIND: Kind = Kind::Target;

    unsafe fn dispose(&self, own: Handle) {
        self.state.set(state::CLOSED);
        self.cancel_and_wait(true);
        usb::wait_for_reader(own);
        self.close(state::CLOSED);
    }
}

impl Target {
    unsafe fn cancel_and_wait(&self, cancels: bool) {
        loop {
            let sent = {
                let sent = self.sent.lock();
                for &one in sent.iter() {
                    object::refer(one);
                }
                sent.clone()
            };
            if sent.is_empty() {
                return;
            }
            for request in sent {
                if cancels {
                    cancel(request);
                }
                object::leave(request);
            }
            work::pause();
        }
    }

    unsafe fn close(&self, state: u32) {
        self.state.set(state);
        if self.opened.replace(false) && !self.file.get().is_null() {
            ObfDereferenceObject(self.file.replace(null_mut()).cast());
            self.device.set(null_mut());
        }
    }
}

/// The default one of each device.
pub unsafe fn below(device: Handle, below: *mut nt::Device) -> Result<Handle> {
    if below.is_null() {
        return Err(INVALID_DEVICE_REQUEST);
    }
    object::create_under(
        device,
        &Settings::NONE,
        new(below, state::STARTED, Usb::Nothing),
    )
}

/// A USB device, or one of its endpoints.
pub unsafe fn create_usb(
    parent: Handle,
    settings: *const Settings,
    below: *mut nt::Device,
    usb: Usb,
) -> Result<Handle> {
    object::create_under(parent, settings, new(below, state::STARTED, usb))
}

pub unsafe fn usb<'a>(target: Handle) -> &'a Usb {
    &body::<Target>(target).usb
}

pub unsafe fn is_started(target: Handle) -> bool {
    body::<Target>(target).state.get() == state::STARTED
}

/// Cancels what it has sent, without waiting.
pub unsafe fn cancel_all(target: Handle) {
    let sent = {
        let sent = body::<Target>(target).sent.lock();
        for &one in sent.iter() {
            object::refer(one);
        }
        sent.clone()
    };
    for request in sent {
        cancel(request);
        object::leave(request);
    }
}

fn new(device: *mut nt::Device, state: u32, usb: Usb) -> Target {
    Target {
        device: Cell::new(device),
        file: Cell::new(null_mut()),
        opened: Cell::new(false),
        state: Cell::new(state),
        sent: Guarded::new(Vec::new()),
        usb,
    }
}

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    match object::create_under(
        device,
        settings,
        new(null_mut(), state::CLOSED, Usb::Nothing),
    ) {
        Ok(target) => {
            *result = target;
            SUCCESS
        }
        Err(error) => error,
    }
}

/// `WDF_IO_TARGET_OPEN_PARAMS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Open {
    size: u32,
    kind: u32,
    calls: [u64; 3],
    device: *mut nt::Device,
    file: *mut File,
    name: UnicodeString,
    access: u32,
    others: [u32; 4],
    attributes: [u64; 4],
    file_name: UnicodeString,
}

pub unsafe extern "win64" fn open(_: Handle, target: Handle, open: *const Open) -> i32 {
    const EXISTING: u32 = 1;
    const BY_NAME: u32 = 2;
    let (own, open) = (body::<Target>(target), object::read(open));
    if own.state.get() == state::STARTED {
        return INVALID_DEVICE_STATE;
    }
    match open.kind {
        EXISTING if !open.device.is_null() => {
            own.device.set(open.device);
            own.file.set(open.file);
        }
        BY_NAME => {
            let (mut file, mut device) = (null_mut(), null_mut());
            let status = IoGetDeviceObjectPointer(&open.name, open.access, &mut file, &mut device);
            if !is_good(status) {
                return status;
            }
            own.device.set(device);
            own.file.set(file);
            own.opened.set(true);
        }
        EXISTING => return INVALID_PARAMETER,
        _ => return NOT_SUPPORTED,
    }
    own.state.set(state::STARTED);
    SUCCESS
}

pub unsafe extern "win64" fn close(_: Handle, target: Handle) {
    let own = body::<Target>(target);
    own.state.set(state::CLOSED);
    own.cancel_and_wait(true);
    own.close(state::CLOSED);
}

pub unsafe extern "win64" fn close_for_removal(_: Handle, target: Handle) {
    let own = body::<Target>(target);
    own.state.set(state::CLOSED_FOR_REMOVAL);
    own.cancel_and_wait(true);
    own.close(state::CLOSED_FOR_REMOVAL);
}

pub unsafe extern "win64" fn start(_: Handle, target: Handle) -> i32 {
    let own = body::<Target>(target);
    if own.device.get().is_null() {
        return INVALID_DEVICE_STATE;
    }
    own.state.set(state::STARTED);
    usb::started(target);
    SUCCESS
}

unsafe fn halt(target: Handle, state: u32, action: u32) {
    const CANCELS: u32 = 1;
    const LEAVES: u32 = 3;
    let own = body::<Target>(target);
    own.state.set(state);
    if action != LEAVES {
        own.cancel_and_wait(action == CANCELS);
        usb::wait_for_reader(target);
    }
}

pub unsafe extern "win64" fn stop(_: Handle, target: Handle, action: u32) {
    halt(target, state::STOPPED, action);
}

pub unsafe extern "win64" fn purge(_: Handle, target: Handle, action: u32) {
    /// Here the second one is not to wait.
    const DOES_NOT_WAIT: u32 = 2;
    halt(
        target,
        state::PURGED,
        if action == DOES_NOT_WAIT { 3 } else { 1 },
    );
}

pub unsafe extern "win64" fn get_state(_: Handle, target: Handle) -> u32 {
    body::<Target>(target).state.get()
}

pub unsafe extern "win64" fn get_device(_: Handle, target: Handle) -> Handle {
    device::owner(target)
}

pub unsafe extern "win64" fn kernel_device(_: Handle, target: Handle) -> *mut nt::Device {
    body::<Target>(target).device.get()
}

pub unsafe extern "win64" fn kernel_bus(_: Handle, target: Handle) -> *mut nt::Device {
    body::<Device>(device::owner(target)).bus
}

pub unsafe extern "win64" fn kernel_file(_: Handle, target: Handle) -> *mut File {
    body::<Target>(target).file.get()
}

pub unsafe extern "win64" fn query_property(
    _: Handle,
    target: Handle,
    which: u32,
    size: u32,
    buffer: *mut c_void,
    needed: *mut u32,
) -> i32 {
    IoGetDeviceProperty(kernel_bus(null_mut(), target), which, size, buffer, needed)
}

pub unsafe extern "win64" fn query_property_memory(
    globals: Handle,
    target: Handle,
    which: u32,
    _pool: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let bus = kernel_bus(globals, target);
    properties::into_memory(globals, bus, which, settings, result)
}

pub unsafe extern "win64" fn query_interface(
    _: Handle,
    target: Handle,
    kind: *const Guid,
    interface: *mut c_void,
    size: u16,
    version: u16,
    data: *mut c_void,
) -> i32 {
    let device = body::<Target>(target).device.get();
    if device.is_null() {
        return INVALID_DEVICE_STATE;
    }
    pnp::query_interface(device, kind, interface, size, version, data)
}

/// For a request that is going to go to it.
pub unsafe fn stack_size(target: Handle) -> i8 {
    /// For those that say later where they go.
    const USUAL: i8 = 8;
    if target.is_null() {
        return USUAL;
    }
    let device = body::<Target>(target).device.get();
    if device.is_null() {
        USUAL
    } else {
        (*device).stack_size
    }
}

// Sending.

type Completed = unsafe extern "win64" fn(Handle, Handle, *const Completion, *mut c_void);

/// `WDF_REQUEST_COMPLETION_PARAMS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Completion {
    size: u32,
    kind: u32,
    status: IoStatus,
    values: [u64; 6],
}

impl Completion {
    /// How it has ended, and what the bus says.
    pub unsafe fn of_usb(&self) -> (IoStatus, u32) {
        (self.status, *(self.values[0] as *const u32))
    }
}

const EMPTY: Completion = Completion {
    size: size_of::<Completion>() as u32,
    kind: 0xFF,
    status: IoStatus {
        status: 0,
        information: 0,
    },
    values: [0; 6],
};

/// What the IRP of a program had before sending it on with other memory.
struct Kept {
    mdl: *mut Mdl,
    system_buffer: *mut u8,
    user_buffer: *mut u8,
}

/// The part of a request that has to do with sending it.
pub struct Sending {
    call: Cell<Option<(Completed, *mut c_void)>>,
    target: Cell<Handle>,
    /// Zero, if it is not sent. Whoever cancels it adds one, so that it does not end meanwhile.
    count: AtomicU32,
    waits: Cell<bool>,
    done: UnsafeCell<Event>,
    completion: Cell<Completion>,
    kept: Cell<Option<Kept>>,
    /// The copy that the kernel would have made of the memory of a program.
    copy: Cell<*mut u8>,
    /// Where the answer goes, and its size.
    answer: Cell<(*mut u8, usize)>,
    mdl: Cell<*mut Mdl>,
    timer: UnsafeCell<Timer>,
    dpc: UnsafeCell<Dpc>,
    has_timer: Cell<bool>,
    has_timed_out: Cell<bool>,
    pub usb: usb::Sent,
}

impl Sending {
    pub fn new() -> Self {
        Self {
            call: Cell::new(None),
            target: Cell::new(null_mut()),
            count: AtomicU32::new(0),
            waits: Cell::new(false),
            done: UnsafeCell::new(Event::NEW),
            completion: Cell::new(EMPTY),
            kept: Cell::new(None),
            copy: Cell::new(null_mut()),
            answer: Cell::new((null_mut(), 0)),
            mdl: Cell::new(null_mut()),
            timer: UnsafeCell::new(Timer::NEW),
            dpc: UnsafeCell::new(Dpc::NEW),
            has_timer: Cell::new(false),
            has_timed_out: Cell::new(false),
            usb: usb::Sent::new(),
        }
    }

    /// Once it is in its place.
    pub unsafe fn prepare(&self, request: Handle) {
        Event::prepare(self.done.get());
        KeInitializeTimer(self.timer.get());
        KeInitializeDpc(self.dpc.get(), time_out, request.cast());
    }

    /// Leaves the IRP as it was, and frees what was made for sending it.
    pub unsafe fn clear(&self, irp: *mut Irp) {
        if let Some(kept) = self.kept.take().filter(|_| !irp.is_null()) {
            (*irp).mdl = kept.mdl;
            (*irp).system_buffer = kept.system_buffer;
            (*irp).user_buffer = kept.user_buffer;
        }
        let copy = self.copy.replace(null_mut());
        if !copy.is_null() {
            ExFreePoolWithTag(copy, crate::TAG);
        }
        let mdl = self.mdl.replace(null_mut());
        if !mdl.is_null() {
            IoFreeMdl(mdl);
        }
        self.answer.set((null_mut(), 0));
        self.usb.clear();
    }

    /// Something that is freed when it ends.
    pub fn keep_block(&self, block: *mut u8) {
        self.copy.set(block);
    }

    /// The driver will be told with that.
    pub fn say_usb(&self, told: *const c_void) {
        /// `WdfRequestTypeUsb`.
        const USB: u32 = 0x40;
        let mut completion = EMPTY;
        completion.kind = USB;
        completion.values[0] = told as u64;
        self.completion.set(completion);
    }

    unsafe fn keep(&self, irp: *mut Irp) {
        self.clear(irp);
        self.kept.set(Some(Kept {
            mdl: (*irp).mdl,
            system_buffer: (*irp).system_buffer,
            user_buffer: (*irp).user_buffer,
        }));
    }

    unsafe fn make_mdl(&self, (address, size): (*mut u8, usize)) -> Result<*mut Mdl> {
        if size == 0 {
            return Ok(null_mut());
        }
        let mdl = IoAllocateMdl(address, size as u32, 0, 0, null_mut());
        if mdl.is_null() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        MmBuildMdlForNonPagedPool(mdl);
        self.mdl.set(mdl);
        Ok(mdl)
    }
}

type Buffer = (*mut u8, usize);

/// Reading or writing.
unsafe fn format_transfer(
    target: Handle,
    request: Handle,
    major: u8,
    buffer: Buffer,
    offset: *const i64,
) -> Result {
    const BUFFERED: u32 = 0x4;
    const DIRECT: u32 = 0x10;
    let own = body::<Request>(request);
    let (irp, sending) = (own.irp(), &own.sending);
    let device = body::<Target>(target).device.get();
    if device.is_null() {
        return Err(INVALID_DEVICE_STATE);
    }
    sending.keep(irp);
    if (*device).flags & BUFFERED != 0 {
        (*irp).system_buffer = buffer.0;
    } else if (*device).flags & DIRECT != 0 {
        (*irp).mdl = sending.make_mdl(buffer)?;
    } else {
        (*irp).user_buffer = buffer.0;
    }
    let next = (*irp).stack.sub(1);
    next.write(core::mem::zeroed());
    (*next).major = major;
    (*next).file = body::<Target>(target).file.get();
    let offset = if offset.is_null() { 0 } else { *offset };
    (*next).parameters = [buffer.1 as u64, 0, offset as u64, 0];
    let mut completion = EMPTY;
    completion.kind = major.into();
    sending.completion.set(completion);
    Ok(())
}

/// An order, with its two buffers in the way that its code says.
unsafe fn format_control(
    target: Handle,
    request: Handle,
    major: u8,
    code: u32,
    input: Buffer,
    output: Buffer,
) -> Result {
    const BUFFERED: u32 = 0;
    const NEITHER: u32 = 3;
    let own = body::<Request>(request);
    let (irp, sending) = (own.irp(), &own.sending);
    sending.keep(irp);
    let next = (*irp).stack.sub(1);
    next.write(core::mem::zeroed());
    (*next).major = major;
    (*next).file = body::<Target>(target).file.get();
    (*next).parameters = [output.1 as u64, input.1 as u64, code.into(), 0];
    match code & 3 {
        BUFFERED => {
            let size = input.1.max(output.1);
            if size != 0 {
                let copy = ExAllocatePoolWithTag(NON_PAGED, size, crate::TAG);
                if copy.is_null() {
                    return Err(INSUFFICIENT_RESOURCES);
                }
                sending.copy.set(copy);
                copy.write_bytes(0, size);
                if input.1 != 0 {
                    copy.copy_from_nonoverlapping(input.0, input.1);
                }
                sending.answer.set(output);
            }
            (*irp).system_buffer = sending.copy.get();
        }
        NEITHER => {
            (*next).parameters[3] = input.0 as u64;
            (*irp).user_buffer = output.0;
        }
        _ => {
            (*irp).system_buffer = input.0;
            (*irp).mdl = sending.make_mdl(output)?;
        }
    }
    let mut completion = EMPTY;
    completion.kind = major.into();
    completion.values[0] = code.into();
    sending.completion.set(completion);
    Ok(())
}

/// An order for the bus that is below, which only has an address.
pub unsafe fn format_bus(request: Handle, code: u32, first: u64) {
    let own = body::<Request>(request);
    let irp = own.irp();
    own.sending.keep(irp);
    let next = (*irp).stack.sub(1);
    next.write(core::mem::zeroed());
    (*next).major = major::INTERNAL_CONTROL;
    (*next).parameters = [first, 0, code.into(), 0];
    let mut completion = EMPTY;
    completion.kind = major::INTERNAL_CONTROL.into();
    completion.values[0] = code.into();
    own.sending.completion.set(completion);
}

/// `WDF_REQUEST_SEND_OPTIONS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Options {
    size: u32,
    flags: u32,
    timeout: i64,
}

impl Options {
    pub const NONE: Self = Self {
        size: size_of::<Self>() as u32,
        flags: 0,
        timeout: 0,
    };
    /// Even if the target is stopped.
    pub const ANYWAY: Self = Self {
        flags: option::IGNORES_STATE,
        ..Self::NONE
    };
}

mod option {
    pub const TIMEOUT: u32 = 1;
    pub const WAITS: u32 = 2;
    pub const IGNORES_STATE: u32 = 4;
    pub const FORGETS: u32 = 8;
}

unsafe extern "win64" fn time_out(
    _: *mut Dpc,
    request: *mut c_void,
    _: *mut c_void,
    _: *mut c_void,
) {
    let request: Handle = request.cast();
    let own = body::<Request>(request);
    own.sending.has_timed_out.set(true);
    cancel(request);
    object::leave(request);
}

/// Whether it was sent.
unsafe fn cancel(request: Handle) -> bool {
    let own = body::<Request>(request);
    let add = |count| (count != 0).then_some(count + 1);
    if own.sending.count.try_update(SeqCst, SeqCst, add).is_err() {
        return false;
    }
    let is_cancelled = IoCancelIrp(own.irp()) != 0;
    release(request);
    is_cancelled
}

unsafe fn release(request: Handle) {
    if body::<Request>(request).sending.count.fetch_sub(1, SeqCst) == 1 {
        ended(request);
    }
}

unsafe extern "win64" fn completed(_: *mut nt::Device, _: *mut Irp, request: *mut c_void) -> i32 {
    release(request.cast());
    MORE_PROCESSING_REQUIRED
}

unsafe fn ended(request: Handle) {
    const IO_TIMEOUT: i32 = 0xC000_00B5_u32 as i32;
    let own = body::<Request>(request);
    let (irp, sending) = (own.irp(), &own.sending);
    if sending.has_timer.replace(false) && KeCancelTimer(sending.timer.get()) != 0 {
        object::leave(request);
    }
    let mut status = (*irp).io;
    if sending.has_timed_out.get() && status.status == CANCELLED {
        status.status = IO_TIMEOUT;
    }
    sending.usb.end(&mut status);
    let (address, size) = sending.answer.replace((null_mut(), 0));
    if !address.is_null() && (is_good(status.status) || status.status == BUFFER_OVERFLOW) {
        let count = size.min(status.information as usize);
        address.copy_from_nonoverlapping(sending.copy.get(), count);
    }
    let mut completion = sending.completion.get();
    completion.status = status;
    let length = match completion.kind as u8 {
        major::READ | major::WRITE => 1,
        _ => 5,
    };
    completion.values[length] = status.information;
    sending.completion.set(completion);
    let target = sending.target.replace(null_mut());
    body::<Target>(target)
        .sent
        .lock()
        .retain(|&one| one != request);
    if sending.waits.replace(false) {
        Event::set(sending.done.get());
    } else if let Some((call, context)) = sending.call.take() {
        call(request, target, &completion, context);
    }
    object::leave(target);
    object::leave(request);
}

pub unsafe fn send_to(request: Handle, target: Handle, options: Options) -> bool {
    let own = body::<Request>(request);
    let (sending, to) = (&own.sending, body::<Target>(target));
    let fail = |status: i32| {
        let mut completion = sending.completion.get();
        completion.status = IoStatus {
            status,
            information: 0,
        };
        sending.completion.set(completion);
        false
    };
    let device = to.device.get();
    let ignores = options.flags & option::IGNORES_STATE != 0;
    if device.is_null() || (to.state.get() != state::STARTED && !ignores) {
        return fail(INVALID_DEVICE_STATE);
    }
    if options.flags & option::FORGETS != 0 {
        request::let_go(request, device);
        return true;
    }
    let irp = own.irp();
    if (*irp).location <= 1 {
        return fail(REQUEST_NOT_ACCEPTED);
    }
    // One for the kernel, and another for what is done here.
    if sending
        .count
        .compare_exchange(0, 2, SeqCst, SeqCst)
        .is_err()
    {
        return fail(WDF_REQUEST_ALREADY_PENDING);
    }
    object::refer(request);
    object::refer(target);
    sending.target.set(target);
    sending.has_timed_out.set(false);
    let waits = options.flags & option::WAITS != 0;
    sending.waits.set(waits);
    KeInitializeEvent(sending.done.get(), 0, 0);
    to.sent.lock().push(request);
    Irp::when_done(irp, completed, request.cast());
    if options.flags & option::TIMEOUT != 0 && options.timeout != 0 {
        object::refer(request);
        sending.has_timer.set(true);
        KeSetTimerEx(sending.timer.get(), options.timeout, 0, sending.dpc.get());
    }
    if waits {
        object::refer(request);
    }
    IofCallDriver(device, irp);
    release(request);
    if waits {
        Event::wait(sending.done.get(), None);
        object::leave(request);
    }
    true
}

const REQUEST_NOT_ACCEPTED: i32 = 0xC000_00D0_u32 as i32;

pub unsafe extern "win64" fn send(
    _: Handle,
    request: Handle,
    target: Handle,
    options: *const Options,
) -> u8 {
    send_to(request, target, object::read(options)).into()
}

pub unsafe extern "win64" fn cancel_sent(_: Handle, request: Handle) -> u8 {
    cancel(request).into()
}

pub unsafe extern "win64" fn get_status(_: Handle, request: Handle) -> i32 {
    body::<Request>(request)
        .sending
        .completion
        .get()
        .status
        .status
}

pub unsafe extern "win64" fn get_completion(_: Handle, request: Handle, target: *mut Completion) {
    object::write(target, &body::<Request>(request).sending.completion.get());
}

pub unsafe extern "win64" fn set_call(
    _: Handle,
    request: Handle,
    call: Option<Completed>,
    context: *mut c_void,
) {
    let sending = &body::<Request>(request).sending;
    sending.call.set(call.map(|call| (call, context)));
}

pub unsafe extern "win64" fn change_target(_: Handle, request: Handle, target: Handle) -> i32 {
    let irp = body::<Request>(request).irp();
    if (*irp).location - 1 < stack_size(target) {
        REQUEST_NOT_ACCEPTED
    } else {
        SUCCESS
    }
}

/// There is a place for it in each request.
pub extern "win64" fn allocate_timer(_: Handle, _: Handle) -> i32 {
    SUCCESS
}

pub unsafe extern "win64" fn format_same(_: Handle, request: Handle) {
    let own = body::<Request>(request);
    own.sending.clear(own.irp());
    Irp::copy_to_next(own.irp());
}

pub unsafe extern "win64" fn format_stack(_: Handle, request: Handle, source: *const Stack) {
    let own = body::<Request>(request);
    own.sending.clear(own.irp());
    (*own.irp()).stack.sub(1).write(*source);
}

pub fn code(result: Result) -> i32 {
    result.err().unwrap_or(SUCCESS)
}

pub unsafe extern "win64" fn format_read(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
    offset: *const i64,
) -> i32 {
    code(
        request::piece(memory, part)
            .and_then(|buffer| format_transfer(target, request, major::READ, buffer, offset)),
    )
}

pub unsafe extern "win64" fn format_write(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
    offset: *const i64,
) -> i32 {
    code(
        request::piece(memory, part)
            .and_then(|buffer| format_transfer(target, request, major::WRITE, buffer, offset)),
    )
}

unsafe fn format_order(
    (target, request, major, number): (Handle, Handle, u8, u32),
    input: (Handle, *const Offset),
    output: (Handle, *const Offset),
) -> i32 {
    let format = || {
        let input_piece = request::piece(input.0, input.1)?;
        let output_piece = request::piece(output.0, output.1)?;
        format_control(target, request, major, number, input_piece, output_piece)?;
        let sending = &body::<Request>(request).sending;
        let mut completion = sending.completion.get();
        completion.values[1] = input.0 as u64;
        completion.values[3] = output.0 as u64;
        sending.completion.set(completion);
        Ok(())
    };
    code(format())
}

pub unsafe extern "win64" fn format_ioctl(
    _: Handle,
    target: Handle,
    request: Handle,
    number: u32,
    input: Handle,
    input_part: *const Offset,
    output: Handle,
    output_part: *const Offset,
) -> i32 {
    format_order(
        (target, request, major::CONTROL, number),
        (input, input_part),
        (output, output_part),
    )
}

pub unsafe extern "win64" fn format_internal(
    _: Handle,
    target: Handle,
    request: Handle,
    number: u32,
    input: Handle,
    input_part: *const Offset,
    output: Handle,
    output_part: *const Offset,
) -> i32 {
    format_order(
        (target, request, major::INTERNAL_CONTROL, number),
        (input, input_part),
        (output, output_part),
    )
}

/// Sends it and waits. Without a request, one is made for it.
pub unsafe fn ask(
    target: Handle,
    request: Handle,
    options: *const Options,
    count: *mut u64,
    format: impl FnOnce(Handle) -> Result,
) -> i32 {
    let is_own = request.is_null();
    let request = if is_own {
        let irp = IoAllocateIrp(stack_size(target), 0);
        match request::make(target, &Settings::NONE, irp, true) {
            Ok(request) => request,
            Err(error) => return error,
        }
    } else {
        request
    };
    let mut options = object::read(options);
    options.flags = (options.flags | option::WAITS) & !option::FORGETS;
    let result = format(request);
    let status = match result {
        Ok(()) => {
            send_to(request, target, options);
            let done = body::<Request>(request).sending.completion.get().status;
            if !count.is_null() {
                *count = done.information;
            }
            done.status
        }
        Err(error) => error,
    };
    if is_own {
        object::delete(request);
    }
    status
}

pub unsafe extern "win64" fn read(
    _: Handle,
    target: Handle,
    request: Handle,
    buffer: *const memory::Descriptor,
    offset: *const i64,
    options: *const Options,
    count: *mut u64,
) -> i32 {
    ask(target, request, options, count, |request| {
        let buffer = memory::described(buffer)?;
        format_transfer(target, request, major::READ, buffer, offset)
    })
}

pub unsafe extern "win64" fn write(
    _: Handle,
    target: Handle,
    request: Handle,
    buffer: *const memory::Descriptor,
    offset: *const i64,
    options: *const Options,
    count: *mut u64,
) -> i32 {
    ask(target, request, options, count, |request| {
        let buffer = memory::described(buffer)?;
        format_transfer(target, request, major::WRITE, buffer, offset)
    })
}

unsafe fn order(
    (target, request, major, number): (Handle, Handle, u8, u32),
    input: *const memory::Descriptor,
    output: *const memory::Descriptor,
    options: *const Options,
    count: *mut u64,
) -> i32 {
    ask(target, request, options, count, |request| {
        let (input, output) = (memory::described(input)?, memory::described(output)?);
        format_control(target, request, major, number, input, output)
    })
}

pub unsafe extern "win64" fn ioctl(
    _: Handle,
    target: Handle,
    request: Handle,
    number: u32,
    input: *const memory::Descriptor,
    output: *const memory::Descriptor,
    options: *const Options,
    count: *mut u64,
) -> i32 {
    let what = (target, request, major::CONTROL, number);
    order(what, input, output, options, count)
}

pub unsafe extern "win64" fn internal(
    _: Handle,
    target: Handle,
    request: Handle,
    number: u32,
    input: *const memory::Descriptor,
    output: *const memory::Descriptor,
    options: *const Options,
    count: *mut u64,
) -> i32 {
    let what = (target, request, major::INTERNAL_CONTROL, number);
    order(what, input, output, options, count)
}
