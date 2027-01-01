//! The interrupt of a card: that of its line, or all those that it writes (MSI), if its driver can do
//! with them and it has been given any.

use crate::adapter::{Adapter, INTERRUPT, RESOURCE_MESSAGE};
use crate::layout::*;
use crate::nt::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;

/// How many frames are wanted at once. If there are more, the driver is called again.
const AT_ONCE: u32 = 256;

/// The versions of `IoConnectInterruptEx`.
const WHOLE: u32 = 1;
const MESSAGES: u32 = 3;

pub struct Interrupt {
    own: InterruptCharacteristics,
    context: Context,
    /// Whether it is that of all the messages.
    is_messages: bool,
    /// That of the kernel, or its table (`IO_INTERRUPT_MESSAGE_INFO`).
    connected: Cell<u64>,
    lock: UnsafeCell<u64>,
    /// One for each message.
    deferred: Vec<Deferred>,
}

struct Deferred {
    interrupt: Cell<*const Interrupt>,
    message: u32,
    dpc: UnsafeCell<Dpc>,
}

/// `IO_CONNECT_INTERRUPT_PARAMETERS`, of the version of the messages.
#[repr(C)]
struct ConnectMessages {
    version: u32,
    device: *mut Device,
    result: *mut u64,
    service: unsafe extern "win64" fn(u64, *mut c_void, u32) -> u8,
    context: *mut c_void,
    lock: *mut u64,
    synchronize_level: u8,
    saves_float: u8,
    fallback: u64,
}

const _: () = assert!(offset_of!(ConnectMessages, fallback) == 56);

impl Interrupt {
    /// That of the kernel for a message, or the only one.
    unsafe fn of_message(&self, message: u32) -> u64 {
        /// Of the entries of `IO_INTERRUPT_MESSAGE_INFO`, which are of 48 bytes.
        const INTERRUPTS: u64 = 8 + 16;
        let connected = self.connected.get();
        match self.is_messages {
            true => *((connected + INTERRUPTS + u64::from(message) * 48) as *const u64),
            false => connected,
        }
    }

    unsafe fn queue(&self, message: u32, context: Context) -> bool {
        let message = if self.is_messages { message } else { 0 };
        let one = self.deferred.get(message as usize);
        one.is_some_and(|one| KeInsertQueueDpc(one.dpc.get(), context, null_mut()) != 0)
    }

    unsafe fn disconnect(&self) {
        let version = if self.is_messages { MESSAGES } else { WHOLE };
        let interrupt = self.connected.get();
        IoDisconnectInterruptEx(&mut Disconnect { version, interrupt });
    }
}

unsafe extern "win64" fn line_service(_: u64, interrupt: *mut c_void) -> u8 {
    let own = &*interrupt.cast::<Interrupt>();
    let Some(service) = own.own.service else {
        return 0;
    };
    let (mut wants_dpc, mut processors) = (0, 0);
    let is_own = service(own.context, &mut wants_dpc, &mut processors);
    if is_own != 0 && (wants_dpc != 0 || processors != 0) {
        own.queue(0, null_mut());
    }
    is_own
}

unsafe extern "win64" fn message_service(_: u64, interrupt: *mut c_void, message: u32) -> u8 {
    let own = &*interrupt.cast::<Interrupt>();
    let Some(service) = own.own.message_service else {
        return 0;
    };
    let (mut wants_dpc, mut processors) = (0, 0);
    let is_own = service(own.context, message, &mut wants_dpc, &mut processors);
    if is_own != 0 && (wants_dpc != 0 || processors != 0) {
        own.queue(message, null_mut());
    }
    is_own
}

unsafe extern "win64" fn deferred(
    dpc: *mut Dpc,
    one: *mut c_void,
    context: *mut c_void,
    _: *mut c_void,
) {
    let one = &*one.cast::<Deferred>();
    let own = &*one.interrupt.get();
    let mut throttle = Throttle {
        maximum: AT_ONCE,
        is_more: 0,
    };
    let throttle = &raw mut throttle;
    if own.is_messages {
        if let Some(call) = own.own.message_dpc {
            call(own.context, one.message, context, throttle, null_mut());
        }
    } else if let Some(call) = own.own.dpc {
        call(own.context, context, throttle, null_mut());
    }
    if (*throttle).is_more != 0 {
        KeInsertQueueDpc(dpc, context, null_mut());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRegisterInterruptEx(
    adapter: *mut Adapter,
    context: Context,
    characteristics: *mut InterruptCharacteristics,
    result: *mut *mut Interrupt,
) -> i32 {
    /// `NDIS_CONNECT_LINE_BASED` and `NDIS_CONNECT_MESSAGE_BASED`.
    const LINE: u32 = 1;
    const MESSAGE: u32 = 2;
    let own = read(characteristics);
    let wants_messages = own.wants_messages != 0;
    let has_messages = own.message_service.is_some() && own.message_dpc.is_some();
    if own.service.is_none() || own.dpc.is_none() || wants_messages && !has_messages {
        return status::BAD_CHARACTERISTICS;
    }
    let Some(resource) = (*adapter).resource(INTERRUPT) else {
        return status::FAILURE;
    };
    let is_messages = wants_messages && resource.flags & RESOURCE_MESSAGE != 0;
    let count = if is_messages {
        (*adapter).messages.get()
    } else {
        1
    };
    let new = |message: u32| Deferred {
        interrupt: Cell::new(core::ptr::null()),
        message,
        dpc: UnsafeCell::new(Dpc::NEW),
    };
    let interrupt = Box::into_raw(Box::new(Interrupt {
        own,
        context,
        is_messages,
        connected: Cell::new(0),
        lock: UnsafeCell::new(0),
        deferred: (0..count).map(new).collect(),
    }));
    for one in &(*interrupt).deferred {
        one.interrupt.set(interrupt);
        let context = core::ptr::from_ref(one).cast_mut().cast();
        KeInitializeDpc(one.dpc.get(), deferred, context);
    }
    (*characteristics).given = if is_messages { MESSAGE } else { LINE };
    (*characteristics).table = 0;
    // It may interrupt before this returns.
    *result = interrupt;
    let device = (*adapter).bus;
    let connected = (*interrupt).connected.as_ptr();
    let lock = (*interrupt).lock.get();
    let status = if is_messages {
        let mut connect = ConnectMessages {
            version: MESSAGES,
            device,
            result: connected,
            service: message_service,
            context: interrupt.cast(),
            lock,
            synchronize_level: 0,
            saves_float: 0,
            fallback: 0,
        };
        IoConnectInterruptEx((&raw mut connect).cast())
    } else {
        let level = resource.first as u32 as u8;
        IoConnectInterruptEx(&mut Connect {
            version: WHOLE,
            device,
            result: connected,
            service: line_service,
            context: interrupt.cast(),
            lock,
            synchronize_level: level,
            saves_float: 0,
            is_shared: 1,
            vector: (resource.first >> 32) as u32,
            level,
            mode: (resource.flags & 1).into(),
            affinity: resource.second,
        })
    };
    if !is_good(status) {
        *result = null_mut();
        drop(Box::from_raw(interrupt));
        return status::FAILURE;
    }
    if is_messages {
        (*characteristics).table = (*interrupt).connected.get();
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMDeregisterInterruptEx(interrupt: *mut Interrupt) {
    (*interrupt).disconnect();
    // The driver could ask for it again while it ran.
    KeFlushQueuedDpcs();
    for one in &(*interrupt).deferred {
        KeRemoveQueueDpc(one.dpc.get());
    }
    KeFlushQueuedDpcs();
    drop(Box::from_raw(interrupt));
}

/// In which processors it will run. Here it is wherever it can.
unsafe fn queue(interrupt: *mut Interrupt, message: u32, processors: u64, context: Context) -> u32 {
    match (*interrupt).queue(message, context) {
        false => 0,
        true => (processors as u32).max(1),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMQueueDpc(
    interrupt: *mut Interrupt,
    message: u32,
    processors: u32,
    context: Context,
) -> u32 {
    queue(interrupt, message, processors.into(), context)
}

/// The processors are a `GROUP_AFFINITY`, which starts with its mask.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMQueueDpcEx(
    interrupt: *mut Interrupt,
    message: u32,
    processors: *const u64,
    context: Context,
) -> u32 {
    let processors = processors.as_ref().map_or(1, |mask| *mask);
    queue(interrupt, message, processors, context)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSynchronizeWithInterruptEx(
    interrupt: *mut Interrupt,
    message: u32,
    call: unsafe extern "win64" fn(Context) -> u8,
    context: Context,
) -> u8 {
    let connected = (*interrupt).of_message(message);
    let irql = KeAcquireInterruptSpinLock(connected);
    let result = call(context);
    KeReleaseInterruptSpinLock(connected, irql);
    result
}
