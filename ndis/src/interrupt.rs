//! The interrupt of a card, which is that of a line: the kernel does not offer messages (MSI), and the
//! driver is told so.

use crate::adapter::{Adapter, INTERRUPT};
use crate::layout::*;
use crate::nt::*;
use alloc::boxed::Box;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;

/// How many frames are wanted at once. If there are more, the driver is called again.
const AT_ONCE: u32 = 256;

pub struct Interrupt {
    own: InterruptCharacteristics,
    context: Context,
    /// That of the kernel.
    connected: Cell<u64>,
    lock: UnsafeCell<u64>,
    dpc: UnsafeCell<Dpc>,
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRegisterInterruptEx(
    adapter: *mut Adapter,
    context: Context,
    characteristics: *mut InterruptCharacteristics,
    result: *mut *mut Interrupt,
) -> i32 {
    const LINE: u32 = 1;
    const WHOLE: u32 = 1;
    unsafe extern "win64" fn service(_: u64, interrupt: *mut c_void) -> u8 {
        let own = &*interrupt.cast::<Interrupt>();
        let Some(service) = own.own.service else {
            return 0;
        };
        let (mut wants_dpc, mut processors) = (0, 0);
        let is_own = service(own.context, &mut wants_dpc, &mut processors);
        if is_own != 0 && wants_dpc != 0 {
            KeInsertQueueDpc(own.dpc.get(), null_mut(), null_mut());
        }
        is_own
    }
    unsafe extern "win64" fn deferred(
        dpc: *mut Dpc,
        interrupt: *mut c_void,
        context: *mut c_void,
        _: *mut c_void,
    ) {
        let own = &*interrupt.cast::<Interrupt>();
        let mut throttle = Throttle {
            maximum: AT_ONCE,
            is_more: 0,
        };
        if let Some(call) = own.own.dpc {
            call(own.context, context, &mut throttle, null_mut());
        }
        if throttle.is_more != 0 {
            KeInsertQueueDpc(dpc, context, null_mut());
        }
    }
    let own = read(characteristics);
    if own.service.is_none() || own.dpc.is_none() {
        return status::BAD_CHARACTERISTICS;
    }
    let Some(resource) = (*adapter).resource(INTERRUPT) else {
        return status::FAILURE;
    };
    let interrupt = Box::into_raw(Box::new(Interrupt {
        own,
        context,
        connected: Cell::new(0),
        lock: UnsafeCell::new(0),
        dpc: UnsafeCell::new(Dpc::NEW),
    }));
    KeInitializeDpc((*interrupt).dpc.get(), deferred, interrupt.cast());
    (*characteristics).given = LINE;
    (*characteristics).table = 0;
    // It may interrupt before this returns.
    *result = interrupt;
    let level = resource.first as u32 as u8;
    let status = IoConnectInterruptEx(&mut Connect {
        version: WHOLE,
        device: (*adapter).bus,
        result: (*interrupt).connected.as_ptr(),
        service,
        context: interrupt.cast(),
        lock: (*interrupt).lock.get(),
        synchronize_level: level,
        saves_float: 0,
        is_shared: 1,
        vector: (resource.first >> 32) as u32,
        level,
        mode: (resource.flags & 1).into(),
        affinity: resource.second,
    });
    if !is_good(status) {
        *result = null_mut();
        drop(Box::from_raw(interrupt));
        return status::FAILURE;
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMDeregisterInterruptEx(interrupt: *mut Interrupt) {
    IoDisconnectInterruptEx(&mut Disconnect {
        version: 1,
        interrupt: (*interrupt).connected.get(),
    });
    // The driver could ask for it again while it ran.
    KeFlushQueuedDpcs();
    KeRemoveQueueDpc((*interrupt).dpc.get());
    KeFlushQueuedDpcs();
    drop(Box::from_raw(interrupt));
}

/// In which processors it will run. Here it is wherever it can.
unsafe fn queue(interrupt: *mut Interrupt, processors: u64, context: Context) -> u32 {
    match KeInsertQueueDpc((*interrupt).dpc.get(), context, null_mut()) {
        0 => 0,
        _ => (processors as u32).max(1),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMQueueDpc(
    interrupt: *mut Interrupt,
    _message: u32,
    processors: u32,
    context: Context,
) -> u32 {
    queue(interrupt, processors.into(), context)
}

/// The processors are a `GROUP_AFFINITY`, which starts with its mask.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMQueueDpcEx(
    interrupt: *mut Interrupt,
    _message: u32,
    processors: *const u64,
    context: Context,
) -> u32 {
    let processors = processors.as_ref().map_or(1, |mask| *mask);
    queue(interrupt, processors, context)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSynchronizeWithInterruptEx(
    interrupt: *mut Interrupt,
    _message: u32,
    call: unsafe extern "win64" fn(Context) -> u8,
    context: Context,
) -> u8 {
    let connected = (*interrupt).connected.get();
    let irql = KeAcquireInterruptSpinLock(connected);
    let result = call(context);
    KeReleaseInterruptSpinLock(connected, irql);
    result
}
