//! What the drivers of USB devices use: the device (`WDFUSBDEVICE`) and its endpoints (`WDFUSBPIPE`),
//! which are also targets, and its interfaces (`WDFUSBINTERFACE`). All of it ends up in requests for the
//! bus (URB), as `usb.h` describes them.

use crate::device::Own as Device;
use crate::memory::{self, Descriptor, Memory, Offset};
use crate::nt::{self, *};
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::request::{self, Request, Reuse};
use crate::target::{self, Completion, Options};
use crate::{pnp, violation, work};
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

/// What a target has of USB.
pub enum Usb {
    Nothing,
    Device(Whole),
    Pipe(Pipe),
}

pub struct Whole {
    descriptor: Cell<[u8; 18]>,
    configuration: UnsafeCell<Vec<u8>>,
    interfaces: UnsafeCell<Vec<Handle>>,
    /// That of the configuration that it has been left with.
    handle: Cell<u64>,
    version: Cell<[u32; 2]>,
    is_fast: Cell<bool>,
}

pub struct Pipe {
    handle: u64,
    about: PipeInformation,
    /// It reads in whole packets.
    checks: Cell<bool>,
    reader: UnsafeCell<Option<Reader>>,
}

/// `WDF_USB_PIPE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PipeInformation {
    size: u32,
    packet: u32,
    address: u8,
    interval: u8,
    setting: u8,
    kind: u32,
    maximum: u32,
}

impl PipeInformation {
    fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }
}

struct Interface {
    /// The target of its device.
    device: Handle,
    number: u8,
    /// Each way in which it can work: its descriptor, and what follows it.
    settings: Vec<Vec<u8>>,
    chosen: Cell<u8>,
    pipes: UnsafeCell<Vec<Handle>>,
}

impl Body for Interface {
    const KIND: Kind = Kind::UsbInterface;
}

unsafe fn whole<'a>(target: Handle) -> &'a Whole {
    match target::usb(target) {
        Usb::Device(own) => own,
        _ => violation(5, target as u64),
    }
}

unsafe fn pipe<'a>(target: Handle) -> &'a Pipe {
    match target::usb(target) {
        Usb::Pipe(own) => own,
        _ => violation(5, target as u64),
    }
}

// --- The requests for the bus ---

mod function {
    pub const SELECT_CONFIGURATION: u16 = 0x00;
    pub const SELECT_INTERFACE: u16 = 0x01;
    pub const ABORT: u16 = 0x02;
    pub const FRAME_NUMBER: u16 = 0x07;
    pub const CONTROL: u16 = 0x08;
    pub const TRANSFER: u16 = 0x09;
    pub const RESET: u16 = 0x1E;
}

/// `WDF_USB_REQUEST_TYPE`.
mod about {
    pub const NO_FORMAT: u32 = 1;
    pub const STRING: u32 = 2;
    pub const CONTROL: u32 = 3;
    pub const DEVICE_URB: u32 = 4;
    pub const WRITE: u32 = 5;
    pub const READ: u32 = 6;
    pub const ABORT: u32 = 7;
    pub const RESET: u32 = 8;
    pub const PIPE_URB: u32 = 9;
}

// Where things are in them.
const STATUS: usize = 4;
const FIRST: usize = 24;
const FLAGS: usize = 32;
const SIZE: usize = 36;
const BUFFER: usize = 40;
const SETUP: usize = 128;
/// The biggest ones of fixed size.
const WHOLE: usize = 136;
const INTERFACE_HEAD: usize = 24;
const PIPE_SIZE: usize = 24;

const SUBMIT_URB: u32 = 0x22_0003;
const RESET_PORT: u32 = 0x22_0007;
const PORT_STATUS: u32 = 0x22_0013;
const CYCLE_PORT: u32 = 0x22_001F;

const IN: u32 = 1;
const MAY_BE_SHORT: u32 = 2;
/// The biggest text that a device can have.
const TEXT: usize = 255;
const DEVICE_DOES_NOT_EXIST: i32 = 0xC000_00C0_u32 as i32;

unsafe fn put<T>(urb: *mut u8, at: usize, value: T) {
    urb.add(at).cast::<T>().write_unaligned(value);
}

unsafe fn get<T: Copy>(urb: *const u8, at: usize) -> T {
    urb.add(at).cast::<T>().read_unaligned()
}

/// One, with nothing but what it is for. `more`: what goes with it and is not part of it.
unsafe fn new_urb(function: u16, size: usize, more: usize) -> Result<*mut u8> {
    let short = u16::try_from(size).map_err(|_| INVALID_PARAMETER)?;
    let urb = ExAllocatePoolWithTag(NON_PAGED, size + more, crate::TAG);
    if urb.is_null() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    urb.write_bytes(0, size + more);
    put(urb, 0, short);
    put(urb, 2, function);
    Ok(urb)
}

/// What a request that goes to the bus keeps until it ends.
pub struct Sent {
    urb: Cell<*mut u8>,
    /// Where a text has to go.
    text: Cell<(*mut u8, usize)>,
    /// `WDF_USB_REQUEST_COMPLETION_PARAMS`.
    told: UnsafeCell<Told>,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Told {
    status: u32,
    kind: u32,
    memory: Handle,
    values: [u64; 2],
}

impl Sent {
    pub fn new() -> Self {
        let told = Told {
            status: 0,
            kind: about::NO_FORMAT,
            memory: null_mut(),
            values: [0; 2],
        };
        Self {
            urb: Cell::new(null_mut()),
            text: Cell::new((null_mut(), 0)),
            told: UnsafeCell::new(told),
        }
    }

    pub fn clear(&self) {
        self.urb.set(null_mut());
        self.text.set((null_mut(), 0));
    }

    /// What the bus says when it ends, if it was for it.
    pub unsafe fn end(&self, status: &mut IoStatus) {
        let urb = self.urb.replace(null_mut());
        if urb.is_null() {
            return;
        }
        let told = &mut *self.told.get();
        told.status = get(urb, STATUS);
        let size = match told.kind {
            about::STRING | about::CONTROL | about::READ | about::WRITE => get::<u32>(urb, SIZE),
            _ => return,
        };
        status.information = size.into();
        match told.kind {
            about::CONTROL => told.values[1] = size.into(),
            about::STRING if is_good(status.status) => self.take_text(urb, status, told),
            about::STRING => {}
            _ => told.values[0] = size.into(),
        }
    }

    /// The text of a descriptor, without its head and without a null.
    unsafe fn take_text(&self, urb: *const u8, status: &mut IoStatus, told: &mut Told) {
        let (target, room) = self.text.replace((null_mut(), 0));
        let descriptor = urb.add(WHOLE);
        let size = usize::from(*descriptor).min(status.information as usize);
        let size = size.saturating_sub(2) & !1;
        let fits = size.min(room) & !1;
        if !target.is_null() {
            target.copy_from_nonoverlapping(descriptor.add(2), fits);
        }
        // The last byte of these is how much it needs.
        told.values[0] |= (size as u64) << 24;
        status.information = size as u64;
        if fits < size {
            status.status = BUFFER_OVERFLOW;
        }
    }
}

/// The request becomes that of an URB. `is_own`: it is freed with it.
unsafe fn format(
    request: Handle,
    urb: *mut u8,
    is_own: bool,
    (kind, memory, values): (u32, Handle, [u64; 2]),
) {
    let sending = &body::<Request>(request).sending;
    target::format_bus(request, SUBMIT_URB, urb as u64);
    if is_own {
        sending.keep_block(urb);
    }
    sending.usb.urb.set(urb);
    let told = Told {
        status: 0,
        kind,
        memory,
        values,
    };
    sending.usb.told.get().write(told);
    sending.say_usb(sending.usb.told.get().cast());
}

/// Sends one and waits. Afterwards it is as the bus leaves it, and who made it frees it.
unsafe fn submit(target: Handle, urb: *mut u8, options: *const Options) -> i32 {
    target::ask(target, null_mut(), options, null_mut(), |request| {
        format(request, urb, false, (about::NO_FORMAT, null_mut(), [0; 2]));
        Ok(())
    })
}

/// The same for what starts and ends here. Also when the target is stopped.
unsafe fn submit_own<T>(
    target: Handle,
    urb: *mut u8,
    read: impl FnOnce(*mut u8) -> Result<T>,
) -> Result<T> {
    let result = check(submit(target, urb, &Options::ANYWAY)).and_then(|()| read(urb));
    ExFreePoolWithTag(urb, crate::TAG);
    result
}

/// An order for the port, with the address of what it answers.
unsafe fn ask_port(target: Handle, code: u32, answer: u64) -> i32 {
    target::ask(
        target,
        null_mut(),
        &Options::ANYWAY,
        null_mut(),
        |request| {
            target::format_bus(request, code, answer);
            Ok(())
        },
    )
}

unsafe fn control_urb(setup: [u8; 8], buffer: (*mut u8, usize), more: usize) -> Result<*mut u8> {
    const DEFAULT_PIPE: u32 = 8;
    let size = u16::try_from(buffer.1).map_err(|_| INVALID_PARAMETER)?;
    let urb = new_urb(function::CONTROL, WHOLE, more)?;
    let way = if setup[0] & 0x80 != 0 {
        IN | MAY_BE_SHORT
    } else {
        0
    };
    put(urb, FLAGS, way | DEFAULT_PIPE);
    put(urb, SIZE, u32::from(size));
    put(urb, BUFFER, buffer.0);
    let [a, b, c, d, e, f, _, _] = setup;
    let [low, high] = size.to_le_bytes();
    put(urb, SETUP, [a, b, c, d, e, f, low, high]);
    Ok(urb)
}

/// What a device has of a descriptor.
unsafe fn descriptor(target: Handle, kind: u8, room: &mut [u8]) -> Result<usize> {
    let setup = [0x80, 6, 0, kind, 0, 0, 0, 0];
    let urb = control_urb(setup, (room.as_mut_ptr(), room.len()), 0)?;
    submit_own(target, urb, |urb| Ok(get::<u32>(urb, SIZE) as usize))
}

// --- The device ---

/// The descriptors, one after another, from the first one of an interface.
unsafe fn settings_in(configuration: &[u8]) -> Vec<(u8, Vec<u8>)> {
    const INTERFACE: u8 = 4;
    let mut all: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut rest = configuration;
    while let Some(&size) = rest.first() {
        let size = usize::from(size);
        if size < 2 || size > rest.len() {
            break;
        }
        let (one, others) = rest.split_at(size);
        rest = others;
        if one[1] == INTERFACE && size >= 9 {
            all.push((one[2], one.to_vec()));
        } else if let Some(last) = all.last_mut() {
            last.1.extend_from_slice(one);
        }
    }
    all
}

unsafe fn prepare(target: Handle, device: Handle) -> Result {
    let own = whole(target);
    let mut about = [0; 18];
    if descriptor(target, 1, &mut about)? < about.len() {
        return Err(UNSUCCESSFUL);
    }
    own.descriptor.set(about);
    let mut head = [0; 9];
    if descriptor(target, 2, &mut head)? < head.len() {
        return Err(UNSUCCESSFUL);
    }
    let size = usize::from(u16::from_le_bytes([head[2], head[3]]));
    let mut configuration = alloc::vec![0; size];
    let count = descriptor(target, 2, &mut configuration)?;
    configuration.truncate(count);
    let mut numbers = Vec::new();
    let all = settings_in(&configuration);
    for (number, _) in &all {
        if !numbers.contains(number) {
            numbers.push(*number);
        }
    }
    for number in numbers {
        let mut settings: Vec<Vec<u8>> = all
            .iter()
            .filter(|one| one.0 == number)
            .map(|one| one.1.clone())
            .collect();
        settings.sort_by_key(|one| one[3]);
        let interface = Interface {
            device: target,
            number,
            settings,
            chosen: Cell::new(0),
            pipes: UnsafeCell::new(Vec::new()),
        };
        let interface = object::create_under(target, &Settings::NONE, interface)?;
        (*own.interfaces.get()).push(interface);
    }
    *own.configuration.get() = configuration;
    ask_bus(own, body::<Device>(device).below);
    Ok(())
}

/// What only the interface of the bus says. If it is not there, it stays as it was.
unsafe fn ask_bus(own: &Whole, below: *mut nt::Device) {
    /// `USB_BUS_INTERFACE_USBDI_GUID`.
    const OF_BUS: Guid = [0xB1A9_6A13, 0x4574_3DE0, 0x8FC0_019B, 0xD618_B3EA];
    type Version = unsafe extern "win64" fn(u64, *mut [u32; 2], *mut u32);
    type IsFast = unsafe extern "win64" fn(u64) -> u8;
    type Leave = unsafe extern "win64" fn(u64);
    let mut all = [0u64; 9];
    let size = size_of_val(&all) as u16;
    let target = all.as_mut_ptr().cast();
    if !is_good(pnp::query_interface(
        below,
        &OF_BUS,
        target,
        size,
        1,
        null_mut(),
    )) {
        return;
    }
    let (context, mut version, mut able) = (all[1], [0; 2], 0);
    core::mem::transmute::<u64, Version>(all[4])(context, &mut version, &mut able);
    own.version.set(version);
    own.is_fast
        .set(core::mem::transmute::<u64, IsFast>(all[8])(context) != 0);
    core::mem::transmute::<u64, Leave>(all[3])(context);
}

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let own = Whole {
        descriptor: Cell::new([0; 18]),
        configuration: UnsafeCell::new(Vec::new()),
        interfaces: UnsafeCell::new(Vec::new()),
        handle: Cell::new(0),
        version: Cell::new([0; 2]),
        is_fast: Cell::new(false),
    };
    let below = body::<Device>(device).below;
    let target = match target::create_usb(device, settings, below, Usb::Device(own)) {
        Ok(target) => target,
        Err(error) => return error,
    };
    if let Err(error) = prepare(target, device) {
        object::delete(target);
        return error;
    }
    *result = target;
    SUCCESS
}

pub unsafe extern "win64" fn create_with(
    globals: Handle,
    device: Handle,
    _config: *const u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    create(globals, device, settings, result)
}

/// `WDF_USB_DEVICE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information {
    size: u32,
    version: [u32; 2],
    able: u32,
    traits: u32,
}

pub unsafe extern "win64" fn information(
    _: Handle,
    target: Handle,
    result: *mut Information,
) -> i32 {
    const SELF_POWERED: u32 = 1;
    const CAN_WAKE: u32 = 2;
    const IS_FAST: u32 = 4;
    let own = whole(target);
    let attributes = (&*own.configuration.get()).get(7).copied().unwrap_or(0);
    let mut traits = 0;
    for (is_so, one) in [
        (attributes & 0x40 != 0, SELF_POWERED),
        (attributes & 0x20 != 0, CAN_WAKE),
        (own.is_fast.get(), IS_FAST),
    ] {
        if is_so {
            traits |= one;
        }
    }
    let all = Information {
        size: 0,
        version: own.version.get(),
        able: 0,
        traits,
    };
    object::write(result, &all);
    SUCCESS
}

pub unsafe extern "win64" fn device_descriptor(_: Handle, target: Handle, result: *mut [u8; 18]) {
    *result = whole(target).descriptor.get();
}

pub unsafe extern "win64" fn configuration(
    _: Handle,
    target: Handle,
    result: *mut u8,
    size: *mut u16,
) -> i32 {
    let all = &*whole(target).configuration.get();
    let room = if result.is_null() {
        0
    } else {
        usize::from(*size)
    };
    if !result.is_null() {
        result.copy_from_nonoverlapping(all.as_ptr(), room.min(all.len()));
    }
    *size = all.len() as u16;
    if room < all.len() {
        BUFFER_TOO_SMALL
    } else {
        SUCCESS
    }
}

// The texts.

unsafe fn format_text(
    request: Handle,
    target: (*mut u8, usize),
    memory: Handle,
    index: u8,
    language: u16,
) -> Result {
    const STRING: u8 = 3;
    let [low, high] = language.to_le_bytes();
    let setup = [0x80, 6, index, STRING, low, high, 0, 0];
    let urb = control_urb(setup, (null_mut(), TEXT), TEXT)?;
    put(urb, BUFFER, urb.add(WHOLE));
    let values = [u64::from(language) | u64::from(index) << 16, 0];
    format(request, urb, true, (about::STRING, memory, values));
    body::<Request>(request).sending.usb.text.set(target);
    Ok(())
}

pub unsafe extern "win64" fn query_text(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
    text: *mut u16,
    count: *mut u16,
    index: u8,
    language: u16,
) -> i32 {
    whole(target);
    if count.is_null() || index == 0 {
        return INVALID_PARAMETER;
    }
    let room = if text.is_null() {
        0
    } else {
        usize::from(*count) * 2
    };
    let mut size = 0;
    let status = target::ask(target, request, options, &mut size, |request| {
        format_text(request, (text.cast(), room), null_mut(), index, language)
    });
    if !is_good(status) && status != BUFFER_OVERFLOW {
        return status;
    }
    *count = (size / 2) as u16;
    // Whoever only asks for the size has it.
    if text.is_null() { SUCCESS } else { status }
}

pub unsafe extern "win64" fn allocate_text(
    globals: Handle,
    target: Handle,
    settings: *const Settings,
    result: *mut Handle,
    count: *mut u16,
    index: u8,
    language: u16,
) -> i32 {
    let (mut text, mut size) = ([0u16; TEXT / 2], (TEXT / 2) as u16);
    let none = core::ptr::null();
    let status = query_text(
        globals,
        target,
        null_mut(),
        none,
        text.as_mut_ptr(),
        &mut size,
        index,
        language,
    );
    if !is_good(status) {
        return status;
    }
    if !count.is_null() {
        *count = size;
    }
    let data = core::slice::from_raw_parts(text.as_ptr().cast(), usize::from(size) * 2);
    memory::copy_into(globals, settings, data, result)
}

pub unsafe extern "win64" fn format_for_text(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
    index: u8,
    language: u16,
) -> i32 {
    whole(target);
    if index == 0 {
        return INVALID_PARAMETER;
    }
    target::code(
        memory::part(memory, part)
            .and_then(|target| format_text(request, target, memory, index, language)),
    )
}

// Choosing a configuration.

/// How much the part of an interface takes.
unsafe fn size_of_setting(setting: &[u8]) -> usize {
    INTERFACE_HEAD + usize::from(setting[4]) * PIPE_SIZE
}

unsafe fn put_setting(place: *mut u8, setting: &[u8]) {
    const ANY: u32 = u32::MAX;
    let count = usize::from(setting[4]);
    put(place, 0, size_of_setting(setting) as u16);
    put(place, 2, [setting[2], setting[3], setting[5], setting[6]]);
    put(place, 6, setting[7]);
    put(place, 16, count as u32);
    for at in 0..count {
        put(place, INTERFACE_HEAD + at * PIPE_SIZE + 16, ANY);
    }
}

/// Makes the endpoints that the bus has said, in the place of those that there were.
unsafe fn take_pipes(interface: Handle, place: *const u8, settings: *const Settings) -> Result {
    let own = body::<Interface>(interface);
    forget_pipes(own);
    let setting = get::<u8>(place, 3);
    own.chosen.set(setting);
    let below = target::kernel_device(null_mut(), own.device);
    for at in 0..get::<u32>(place, 16) as usize {
        let one = place.add(INTERFACE_HEAD + at * PIPE_SIZE);
        let about = PipeInformation {
            size: size_of::<PipeInformation>() as u32,
            packet: get::<u16>(one, 0).into(),
            address: get(one, 2),
            interval: get(one, 3),
            setting,
            kind: get::<u32>(one, 4) + 1,
            maximum: get(one, 16),
        };
        let pipe = Pipe {
            handle: get(one, 8),
            about,
            checks: Cell::new(true),
            reader: UnsafeCell::new(None),
        };
        let pipe = target::create_usb(own.device, settings, below, Usb::Pipe(pipe))?;
        (*own.pipes.get()).push(pipe);
    }
    Ok(())
}

unsafe fn forget_pipes(own: &Interface) {
    for pipe in core::mem::take(&mut *own.pipes.get()) {
        object::delete(pipe);
    }
}

unsafe fn find(own: &Whole, number: u8) -> Option<Handle> {
    let mut all = (*own.interfaces.get()).iter().copied();
    all.find(|&one| body::<Interface>(one).number == number)
}

/// Those interfaces, each one in that way.
unsafe fn configure(target: Handle, chosen: &[(Handle, u8)], settings: *const Settings) -> Result {
    const HEAD: usize = 40;
    let own = whole(target);
    let mut parts = Vec::new();
    for &(interface, number) in chosen {
        let all = &body::<Interface>(interface).settings;
        let setting = all.iter().find(|one| one[3] == number);
        parts.push(setting.ok_or(INVALID_PARAMETER)?);
    }
    let sizes = parts.iter().map(|one| size_of_setting(one));
    let urb = new_urb(
        function::SELECT_CONFIGURATION,
        HEAD + sizes.sum::<usize>(),
        0,
    )?;
    put(urb, FIRST, (*own.configuration.get()).as_ptr());
    let mut at = HEAD;
    for setting in &parts {
        put_setting(urb.add(at), setting);
        at += size_of_setting(setting);
    }
    submit_own(target, urb, |urb| {
        own.handle.set(get(urb, FLAGS));
        take_all(own, urb, settings)
    })
}

/// What an URB that has chosen a configuration says of each interface.
unsafe fn take_all(own: &Whole, urb: *const u8, settings: *const Settings) -> Result {
    let (mut at, end) = (BUFFER, usize::from(get::<u16>(urb, 0)));
    while at + INTERFACE_HEAD <= end {
        let size = usize::from(get::<u16>(urb, at));
        if size < INTERFACE_HEAD {
            break;
        }
        if let Some(interface) = find(own, get(urb, at + 2)) {
            take_pipes(interface, urb.add(at), settings)?;
        }
        at += size;
    }
    Ok(())
}

/// `WDF_USB_INTERFACE_SETTING_PAIR`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Pair {
    interface: Handle,
    setting: u8,
}

pub unsafe extern "win64" fn select_configuration(
    _: Handle,
    target: Handle,
    settings: *const Settings,
    how: *mut u8,
) -> i32 {
    const NONE: u32 = 1;
    const SINGLE: u32 = 2;
    const SEVERAL: u32 = 3;
    const PAIRS: u32 = 4;
    const DESCRIPTORS: u32 = 5;
    const URB: u32 = 6;
    // Where each thing is.
    const KIND: usize = 4;
    const VALUE: usize = 8;
    const LIST: usize = 16;
    const COUNT: usize = 24;
    let own = whole(target);
    let interfaces = &*own.interfaces.get();
    let select = || {
        let kind = get::<u32>(how, KIND);
        match kind {
            NONE => {
                let urb = new_urb(function::SELECT_CONFIGURATION, BUFFER + INTERFACE_HEAD, 0)?;
                submit_own(target, urb, |_| Ok(()))?;
                own.handle.set(0);
                for &one in interfaces {
                    forget_pipes(body::<Interface>(one));
                }
            }
            SINGLE | SEVERAL | PAIRS => {
                let pairs = get::<*const Pair>(how, LIST);
                let chosen: Vec<_> = if kind == SINGLE || pairs.is_null() {
                    interfaces.iter().map(|&one| (one, 0)).collect()
                } else {
                    let count = usize::from(get::<u8>(how, VALUE));
                    let pairs = core::slice::from_raw_parts(pairs, count);
                    pairs
                        .iter()
                        .map(|one| (one.interface, one.setting))
                        .collect()
                };
                configure(target, &chosen, settings)?;
                if kind == SINGLE {
                    let &first = interfaces.first().ok_or(INVALID_DEVICE_REQUEST)?;
                    let count = (*body::<Interface>(first).pipes.get()).len();
                    put(how, VALUE, count as u8);
                    put(how, LIST, first);
                } else {
                    put(how, COUNT, chosen.len() as u8);
                }
            }
            DESCRIPTORS => {
                let list = get::<*const *const u8>(how, LIST);
                let mut chosen = Vec::new();
                for at in 0..get::<u32>(how, COUNT) as usize {
                    let one = *list.add(at);
                    let interface = find(own, *one.add(2)).ok_or(INVALID_PARAMETER)?;
                    chosen.push((interface, *one.add(3)));
                }
                configure(target, &chosen, settings)?;
            }
            URB => {
                let urb = get::<*mut u8>(how, VALUE);
                check(submit(target, urb, &Options::ANYWAY))?;
                own.handle.set(get(urb, FLAGS));
                take_all(own, urb, settings)?;
            }
            _ => return Err(INVALID_PARAMETER),
        }
        Ok(())
    };
    target::code(select())
}

pub unsafe extern "win64" fn configuration_handle(_: Handle, target: Handle) -> u64 {
    whole(target).handle.get()
}

// What is asked of the whole device.

pub unsafe extern "win64" fn frame_number(_: Handle, target: Handle, result: *mut u32) -> i32 {
    whole(target);
    let ask = || {
        let urb = new_urb(function::FRAME_NUMBER, FIRST + 8, 0)?;
        *result = submit_own(target, urb, |urb| Ok(get(urb, FIRST)))?;
        Ok(())
    };
    target::code(ask())
}

/// The sizes of a request and of its answer are of 32 bits here.
unsafe fn ask_counting(
    target: Handle,
    request: Handle,
    options: *const Options,
    count: *mut u32,
    format: impl FnOnce(Handle) -> Result,
) -> i32 {
    let mut size = 0;
    let status = target::ask(target, request, options, &mut size, format);
    if !count.is_null() {
        *count = size as u32;
    }
    status
}

unsafe fn format_control(
    request: Handle,
    setup: [u8; 8],
    buffer: (*mut u8, usize),
    memory: Handle,
) -> Result {
    let urb = control_urb(setup, buffer, 0)?;
    let values = [u64::from_le_bytes(get(urb, SETUP)), 0];
    format(request, urb, true, (about::CONTROL, memory, values));
    Ok(())
}

pub unsafe extern "win64" fn control(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
    setup: *const [u8; 8],
    buffer: *const Descriptor,
    count: *mut u32,
) -> i32 {
    whole(target);
    ask_counting(target, request, options, count, |request| {
        format_control(request, *setup, memory::described(buffer)?, null_mut())
    })
}

pub unsafe extern "win64" fn format_for_control(
    _: Handle,
    target: Handle,
    request: Handle,
    setup: *const [u8; 8],
    memory: Handle,
    part: *const Offset,
) -> i32 {
    whole(target);
    target::code(
        request::piece(memory, part)
            .and_then(|buffer| format_control(request, *setup, buffer, memory)),
    )
}

pub unsafe extern "win64" fn is_connected(_: Handle, target: Handle) -> i32 {
    const CONNECTED: u32 = 2;
    let mut state = 0u32;
    let status = ask_port(target, PORT_STATUS, &raw mut state as u64);
    match state & CONNECTED {
        _ if !is_good(status) => status,
        0 => DEVICE_DOES_NOT_EXIST,
        _ => SUCCESS,
    }
}

pub unsafe extern "win64" fn reset_port(_: Handle, target: Handle) -> i32 {
    whole(target);
    ask_port(target, RESET_PORT, 0)
}

pub unsafe extern "win64" fn cycle_port(_: Handle, target: Handle) -> i32 {
    whole(target);
    ask_port(target, CYCLE_PORT, 0)
}

pub unsafe extern "win64" fn format_for_cycle(_: Handle, target: Handle, request: Handle) -> i32 {
    whole(target);
    target::format_bus(request, CYCLE_PORT, 0);
    SUCCESS
}

// Those that the driver writes itself. They are for the device and for its endpoints.

unsafe fn kind_of_urb(target: Handle) -> u32 {
    match target::usb(target) {
        Usb::Device(_) => about::DEVICE_URB,
        Usb::Pipe(_) => about::PIPE_URB,
        Usb::Nothing => violation(5, target as u64),
    }
}

pub unsafe extern "win64" fn send_urb(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
    urb: *mut u8,
) -> i32 {
    let kind = kind_of_urb(target);
    target::ask(target, request, options, null_mut(), |request| {
        format(request, urb, false, (kind, null_mut(), [0; 2]));
        Ok(())
    })
}

pub unsafe extern "win64" fn format_for_urb(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
) -> i32 {
    let kind = kind_of_urb(target);
    target::code(memory::part(memory, part).map(|(urb, _)| {
        format(request, urb, false, (kind, memory, [0; 2]));
    }))
}

pub unsafe extern "win64" fn create_urb(
    globals: Handle,
    target: Handle,
    settings: *const Settings,
    result: *mut Handle,
    urb: *mut *mut u8,
) -> i32 {
    create_isochronous_urb(globals, target, settings, 0, result, urb)
}

pub unsafe extern "win64" fn create_isochronous_urb(
    globals: Handle,
    target: Handle,
    settings: *const Settings,
    packets: u32,
    result: *mut Handle,
    urb: *mut *mut u8,
) -> i32 {
    /// Of `_URB_ISOCH_TRANSFER`, which is the biggest one, and of each packet.
    const HEAD: usize = 160;
    const PACKET: usize = 12;
    whole(target);
    let size = HEAD + PACKET * packets as usize;
    let mut place = null_mut();
    let status = memory::create(globals, settings, 0, 0, size, result, &mut place);
    if is_good(status) {
        place.write_bytes(0, size);
        if !urb.is_null() {
            *urb = place;
        }
    }
    status
}

// --- The interfaces ---

pub unsafe extern "win64" fn count_interfaces(_: Handle, target: Handle) -> u8 {
    (*whole(target).interfaces.get()).len() as u8
}

pub unsafe extern "win64" fn interface(_: Handle, target: Handle, at: u8) -> Handle {
    let all = &*whole(target).interfaces.get();
    all.get(usize::from(at)).copied().unwrap_or(null_mut())
}

pub unsafe extern "win64" fn interface_number(_: Handle, interface: Handle) -> u8 {
    body::<Interface>(interface).number
}

pub unsafe extern "win64" fn count_settings(_: Handle, interface: Handle) -> u8 {
    body::<Interface>(interface).settings.len() as u8
}

pub unsafe extern "win64" fn count_endpoints(_: Handle, interface: Handle, setting: u8) -> u8 {
    let all = &body::<Interface>(interface).settings;
    all.get(usize::from(setting)).map_or(0, |one| one[4])
}

pub unsafe extern "win64" fn interface_descriptor(
    _: Handle,
    interface: Handle,
    setting: u8,
    result: *mut [u8; 9],
) {
    let all = &body::<Interface>(interface).settings;
    let setting = all.get(usize::from(setting));
    *result = setting
        .and_then(|one| one.first_chunk().copied())
        .unwrap_or_default();
}

pub unsafe extern "win64" fn endpoint(
    _: Handle,
    interface: Handle,
    setting: u8,
    at: u8,
    result: *mut PipeInformation,
) {
    const ENDPOINT: u8 = 5;
    let all = &body::<Interface>(interface).settings;
    let Some(mut rest) = all.get(usize::from(setting)).map(Vec::as_slice) else {
        return;
    };
    let mut left = at;
    while let Some(&size) = rest.first() {
        let (one, others) = rest.split_at(usize::from(size).clamp(1, rest.len()));
        rest = others;
        if one.len() < 7 || one[1] != ENDPOINT {
            continue;
        }
        if left > 0 {
            left -= 1;
            continue;
        }
        let about = PipeInformation {
            size: 0,
            packet: (u16::from_le_bytes([one[4], one[5]]) & 0x7FF).into(),
            address: one[2],
            interval: one[6],
            setting,
            kind: u32::from(one[3] & 3) + 1,
            maximum: u32::MAX,
        };
        return object::write(result, &about);
    }
}

pub unsafe extern "win64" fn select_setting(
    _: Handle,
    interface: Handle,
    settings: *const Settings,
    how: *const u8,
) -> i32 {
    const DESCRIPTOR: u32 = 0x10;
    const SETTING: u32 = 0x11;
    const URB: u32 = 0x12;
    const VALUE: usize = 8;
    const PLACE: usize = 32;
    let own = body::<Interface>(interface);
    let select = || {
        let number = match get::<u32>(how, 4) {
            DESCRIPTOR => *get::<*const u8>(how, VALUE).add(3),
            SETTING => get(how, VALUE),
            URB => {
                let urb = get::<*mut u8>(how, VALUE);
                check(submit(own.device, urb, &Options::ANYWAY))?;
                return take_pipes(interface, urb.add(PLACE), settings);
            }
            _ => return Err(INVALID_PARAMETER),
        };
        let setting = own.settings.iter().find(|one| one[3] == number);
        let setting = setting.ok_or(INVALID_PARAMETER)?;
        let size = PLACE + size_of_setting(setting);
        let urb = new_urb(function::SELECT_INTERFACE, size, 0)?;
        put(urb, FIRST, whole(own.device).handle.get());
        put_setting(urb.add(PLACE), setting);
        submit_own(own.device, urb, |urb| {
            take_pipes(interface, urb.add(PLACE), settings)
        })
    };
    target::code(select())
}

pub unsafe extern "win64" fn chosen_setting(_: Handle, interface: Handle) -> u8 {
    body::<Interface>(interface).chosen.get()
}

pub unsafe extern "win64" fn count_pipes(_: Handle, interface: Handle) -> u8 {
    (*body::<Interface>(interface).pipes.get()).len() as u8
}

pub unsafe extern "win64" fn configured_pipe(
    _: Handle,
    interface: Handle,
    at: u8,
    about: *mut PipeInformation,
) -> Handle {
    let all = &*body::<Interface>(interface).pipes.get();
    let Some(&target) = all.get(usize::from(at)) else {
        return null_mut();
    };
    if !about.is_null() {
        object::write(about, &pipe(target).about);
    }
    target
}

// --- The endpoints ---

pub unsafe extern "win64" fn pipe_information(
    _: Handle,
    target: Handle,
    result: *mut PipeInformation,
) {
    object::write(result, &pipe(target).about);
}

pub unsafe extern "win64" fn is_in(_: Handle, target: Handle) -> u8 {
    pipe(target).about.is_in().into()
}

pub unsafe extern "win64" fn is_out(_: Handle, target: Handle) -> u8 {
    (!pipe(target).about.is_in()).into()
}

pub unsafe extern "win64" fn pipe_kind(_: Handle, target: Handle) -> u32 {
    pipe(target).about.kind
}

pub unsafe extern "win64" fn pipe_handle(_: Handle, target: Handle) -> u64 {
    pipe(target).handle
}

pub unsafe extern "win64" fn do_not_check(_: Handle, target: Handle) {
    pipe(target).checks.set(false);
}

unsafe fn format_transfer(
    target: Handle,
    request: Handle,
    buffer: (*mut u8, usize),
    is_in: bool,
    (memory, part): (Handle, *const Offset),
) -> Result {
    const TRANSFER_SIZE: usize = 128;
    let own = pipe(target);
    if own.about.is_in() != is_in {
        return Err(INVALID_DEVICE_REQUEST);
    }
    let packet = own.about.packet.max(1) as usize;
    if is_in && own.checks.get() && !buffer.1.is_multiple_of(packet) {
        return Err(INVALID_BUFFER_SIZE);
    }
    let size = u32::try_from(buffer.1).map_err(|_| INVALID_PARAMETER)?;
    let urb = new_urb(function::TRANSFER, TRANSFER_SIZE, 0)?;
    put(urb, FIRST, own.handle);
    put(urb, FLAGS, if is_in { IN | MAY_BE_SHORT } else { 0 });
    put(urb, SIZE, size);
    put(urb, BUFFER, buffer.0);
    let kind = if is_in { about::READ } else { about::WRITE };
    let start = if part.is_null() { 0 } else { (*part).start() };
    format(request, urb, true, (kind, memory, [0, start as u64]));
    Ok(())
}

pub unsafe extern "win64" fn read(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
    buffer: *const Descriptor,
    count: *mut u32,
) -> i32 {
    ask_counting(target, request, options, count, |request| {
        let none = (null_mut(), core::ptr::null());
        format_transfer(target, request, memory::described(buffer)?, true, none)
    })
}

pub unsafe extern "win64" fn write(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
    buffer: *const Descriptor,
    count: *mut u32,
) -> i32 {
    ask_counting(target, request, options, count, |request| {
        let none = (null_mut(), core::ptr::null());
        format_transfer(target, request, memory::described(buffer)?, false, none)
    })
}

unsafe fn format_piece(
    target: Handle,
    request: Handle,
    what: (Handle, *const Offset),
    is_in: bool,
) -> i32 {
    target::code(
        request::piece(what.0, what.1)
            .and_then(|buffer| format_transfer(target, request, buffer, is_in, what)),
    )
}

pub unsafe extern "win64" fn format_for_read(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
) -> i32 {
    format_piece(target, request, (memory, part), true)
}

pub unsafe extern "win64" fn format_for_write(
    _: Handle,
    target: Handle,
    request: Handle,
    memory: Handle,
    part: *const Offset,
) -> i32 {
    format_piece(target, request, (memory, part), false)
}

unsafe fn format_about(target: Handle, request: Handle, function: u16, kind: u32) -> Result {
    let urb = new_urb(function, FIRST + 16, 0)?;
    put(urb, FIRST, pipe(target).handle);
    format(request, urb, true, (kind, null_mut(), [0; 2]));
    Ok(())
}

pub unsafe extern "win64" fn abort(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
) -> i32 {
    target::ask(target, request, options, null_mut(), |request| {
        format_about(target, request, function::ABORT, about::ABORT)
    })
}

pub unsafe extern "win64" fn reset(
    _: Handle,
    target: Handle,
    request: Handle,
    options: *const Options,
) -> i32 {
    target::ask(target, request, options, null_mut(), |request| {
        format_about(target, request, function::RESET, about::RESET)
    })
}

pub unsafe extern "win64" fn format_for_abort(_: Handle, target: Handle, request: Handle) -> i32 {
    target::code(format_about(target, request, function::ABORT, about::ABORT))
}

pub unsafe extern "win64" fn format_for_reset(_: Handle, target: Handle, request: Handle) -> i32 {
    target::code(format_about(target, request, function::RESET, about::RESET))
}

// --- Reading all the time ---

type HasRead = unsafe extern "win64" fn(Handle, Handle, usize, *mut c_void);
type HasFailed = unsafe extern "win64" fn(Handle, i32, u32) -> u8;

/// `WDF_USB_CONTINUOUS_READER_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReaderConfig {
    size: u32,
    length: usize,
    /// What goes before and after, which is of the driver.
    head: usize,
    tail: usize,
    count: u8,
    settings: *const Settings,
    has_read: Option<HasRead>,
    context: *mut c_void,
    has_failed: Option<HasFailed>,
}

/// It always has several requests waiting, so that nothing of what the device says is lost.
struct Reader {
    config: ReaderConfig,
    settings: Settings,
    slots: Vec<Slot>,
    /// Those that wait or whose data the driver is looking at, and the work of after a failure.
    busy: AtomicU32,
    is_recovering: AtomicBool,
    failure: Cell<(i32, u32)>,
}

struct Slot {
    pipe: Handle,
    request: Handle,
    memory: Cell<Handle>,
    is_busy: AtomicBool,
}

pub unsafe extern "win64" fn read_always(
    _: Handle,
    target: Handle,
    config: *const ReaderConfig,
) -> i32 {
    const USUAL: u8 = 2;
    const MOST: u8 = 10;
    let (own, config) = (pipe(target), object::read(config));
    let place = own.reader.get();
    if config.has_read.is_none() || config.length == 0 {
        return INVALID_PARAMETER;
    }
    if (*place).is_some() {
        return INVALID_DEVICE_STATE;
    }
    let is_of_packets = config
        .length
        .is_multiple_of(own.about.packet.max(1) as usize);
    if !own.about.is_in() || own.checks.get() && !is_of_packets {
        return if own.about.is_in() {
            INVALID_BUFFER_SIZE
        } else {
            INVALID_DEVICE_REQUEST
        };
    }
    let count = match config.count {
        0 => USUAL,
        count => count.min(MOST),
    };
    let mut slots = Vec::new();
    for _ in 0..count {
        let irp = IoAllocateIrp(target::stack_size(target), 0);
        let request = match request::make(target, &Settings::NONE, irp, true) {
            Ok(request) => request,
            Err(error) => {
                slots
                    .iter()
                    .for_each(|slot: &Slot| object::delete(slot.request));
                return error;
            }
        };
        slots.push(Slot {
            pipe: target,
            request,
            memory: Cell::new(null_mut()),
            is_busy: AtomicBool::new(false),
        });
    }
    *place = Some(Reader {
        config,
        settings: Settings::of(config.settings),
        slots,
        busy: AtomicU32::new(0),
        is_recovering: AtomicBool::new(false),
        failure: Cell::new((SUCCESS, 0)),
    });
    SUCCESS
}

unsafe fn reader<'a>(target: Handle) -> Option<&'a Reader> {
    match target::usb(target) {
        Usb::Pipe(own) => (*own.reader.get()).as_ref(),
        _ => None,
    }
}

/// The target has started: the reader does too, if it has one.
pub unsafe fn started(target: Handle) {
    let Some(own) = reader(target).filter(|own| !own.is_recovering.load(SeqCst)) else {
        return;
    };
    own.start();
}

/// The target is stopping, and nothing of it is waiting for the bus. What is left ends soon.
pub unsafe fn wait_for_reader(target: Handle) {
    if let Some(own) = reader(target) {
        while own.busy.load(SeqCst) != 0 {
            work::pause();
        }
    }
}

impl Reader {
    unsafe fn start(&self) {
        for slot in &self.slots {
            if !slot.is_busy.swap(true, SeqCst) {
                self.busy.fetch_add(1, SeqCst);
                self.listen(slot);
            }
        }
    }

    fn rest(&self, slot: &Slot) {
        slot.is_busy.store(false, SeqCst);
        self.busy.fetch_sub(1, SeqCst);
    }

    /// Asks for what comes next. Each time with its own memory: the driver may keep the one of before.
    unsafe fn listen(&self, slot: &Slot) {
        if let Err(error) = self.try_to_listen(slot) {
            self.forget_memory(slot);
            // It is stopping.
            if target::is_started(slot.pipe) {
                self.fail(slot, error, 0);
            } else {
                self.rest(slot);
            }
        }
    }

    unsafe fn try_to_listen(&self, slot: &Slot) -> Result {
        let ReaderConfig {
            length, head, tail, ..
        } = self.config;
        let size = head + length + tail;
        let none = null_mut();
        let memory = Memory::allocate(size, crate::TAG)?;
        let memory = object::create_under(slot.pipe, &self.settings, memory)?;
        slot.memory.set(memory);
        check(request::reuse(none, slot.request, &Reuse::NEW))?;
        let part = Offset::new(head, length);
        check(format_for_read(
            none,
            slot.pipe,
            slot.request,
            memory,
            &part,
        ))?;
        let context = (&raw const *slot).cast_mut().cast();
        target::set_call(none, slot.request, Some(heard), context);
        match target::send_to(slot.request, slot.pipe, Options::NONE) {
            true => Ok(()),
            false => Err(target::get_status(none, slot.request)),
        }
    }

    unsafe fn forget_memory(&self, slot: &Slot) {
        let memory = slot.memory.replace(null_mut());
        if !memory.is_null() {
            object::delete(memory);
        }
    }

    /// It stops, and someone will see later what can be done.
    unsafe fn fail(&self, slot: &Slot, status: i32, of_bus: u32) {
        if !self.is_recovering.swap(true, SeqCst) {
            self.failure.set((status, of_bus));
            self.busy.fetch_add(1, SeqCst);
            object::refer(slot.pipe);
            work::later(recover, slot.pipe.cast());
        }
        self.rest(slot);
    }
}

unsafe extern "win64" fn heard(
    _request: Handle,
    target: Handle,
    completion: *const Completion,
    slot: *mut c_void,
) {
    let slot = &*slot.cast::<Slot>();
    let Some(own) = reader(target) else {
        return;
    };
    let (status, of_bus) = (*completion).of_usb();
    if is_good(status.status) {
        if let Some(call) = own.config.has_read {
            let size = status.information as usize;
            call(target, slot.memory.get(), size, own.config.context);
        }
        own.forget_memory(slot);
        return own.listen(slot);
    }
    own.forget_memory(slot);
    if target::is_started(target) {
        own.fail(slot, status.status, of_bus);
    } else {
        own.rest(slot);
    }
}

/// After a failure: when none is left, the driver says whether it goes on, and the endpoint starts again.
unsafe extern "win64" fn recover(pipe: *mut c_void) {
    let target: Handle = pipe.cast();
    if let Some(own) = reader(target) {
        target::cancel_all(target);
        while own.busy.load(SeqCst) > 1 {
            work::pause();
        }
        let (status, of_bus) = own.failure.get();
        let goes_on = match own.config.has_failed {
            Some(call) => call(target, status, of_bus) != 0,
            None => true,
        };
        let goes_on = goes_on
            && target::is_started(target)
            && is_good(is_connected(null_mut(), target))
            && is_good(reset(null_mut(), target, null_mut(), &Options::ANYWAY));
        own.is_recovering.store(false, SeqCst);
        if goes_on {
            own.start();
        }
        own.busy.fetch_sub(1, SeqCst);
    }
    object::leave(target);
}

/// What the bus can do apart from the usual: streams, for example. It has nothing.
pub unsafe extern "win64" fn no_capability(
    _: Handle,
    target: Handle,
    _which: *const Guid,
    _size: u32,
    _result: *mut c_void,
    needed: *mut u32,
) -> i32 {
    whole(target);
    if !needed.is_null() {
        *needed = 0;
    }
    NOT_SUPPORTED
}
