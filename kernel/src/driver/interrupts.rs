//! The interrupts of the drivers. Only those of a line, which several devices can share: the ones
//! that are written to memory (MSI) are not offered, and who asks for them gets the line if it can
//! do with it. If a line is not known to work, the function of the driver is called every so often,
//! as another device of its line would cause.

use super::dispatcher;
use super::layout::DeviceObject;
use super::pnp;
use crate::arch::cpu::{self, FpuState};
use crate::arch::lines;
use crate::arch::pic;
use crate::println;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Status;

/// The priority that they all have. It is not the processor who holds the others back, but that
/// they are disabled meanwhile.
pub const LEVEL: u8 = 5;

pub type Service = unsafe extern "win64" fn(*mut Interrupt, u64) -> u8;

/// `KINTERRUPT`, of which the drivers only have the address.
pub struct Interrupt {
    service: Service,
    context: u64,
    /// That of the driver, if it has given one.
    lock: *mut u64,
    own_lock: u64,
    /// What there was before `KeAcquireInterruptSpinLock`.
    was_enabled: bool,
    listener: u64,
}

/// Those that there are, by their address, and the function of each one.
static CONNECTED: SpinLock<Vec<(u64, u64)>> = SpinLock::new(Vec::new());

/// The number that a line has for the drivers.
pub fn vector_of(line: u8) -> u32 {
    u32::from(pic::FIRST) + u32::from(line)
}

/// Runs something with the lock of the interrupt, at its priority.
unsafe fn synchronize<T>(interrupt: *mut Interrupt, action: impl FnOnce() -> T) -> T {
    unsafe {
        let lock = (*interrupt).lock;
        let was_enabled = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        let before = cpu::irql();
        cpu::set_irql(before.max(LEVEL));
        dispatcher::acquire_spin_lock_at_dpc(lock);
        let result = action();
        dispatcher::release_spin_lock_from_dpc(lock);
        cpu::set_irql(before);
        if was_enabled {
            cpu::enable_interrupts();
        }
        result
    }
}

/// The device may have interrupted.
unsafe fn serve(interrupt: *mut Interrupt) -> bool {
    // Whoever has been interrupted does not know it: the driver uses those registers.
    let float = FpuState::current();
    let is_own = unsafe {
        synchronize(interrupt, || {
            ((*interrupt).service)(interrupt, (*interrupt).context) != 0
        })
    };
    float.restore();
    is_own
}

fn connect(
    device: crate::arch::pci::Device,
    service: Service,
    context: u64,
    lock: *mut u64,
) -> *mut Interrupt {
    let interrupt = Box::into_raw(Box::new(Interrupt {
        service,
        context,
        lock,
        own_lock: 0,
        was_enabled: false,
        listener: 0,
    }));
    let address = interrupt as u64;
    CONNECTED.lock().push((address, service as usize as u64));
    // SAFETY: it is new, and lasts until `disconnect` has stopped listening.
    unsafe {
        if lock.is_null() {
            (*interrupt).lock = &raw mut (*interrupt).own_lock;
        }
        let attend = move || serve(address as *mut Interrupt);
        (*interrupt).listener = lines::listen_always(device, Box::new(attend));
    }
    interrupt
}

pub unsafe extern "win64" fn disconnect(interrupt: *mut Interrupt) {
    let is_known = {
        let mut connected = CONNECTED.lock();
        let before = connected.len();
        connected.retain(|one| one.0 != interrupt as u64);
        connected.len() != before
    };
    if is_known {
        // SAFETY: it was made in `connect`, and nobody calls it any more.
        unsafe {
            lines::leave((*interrupt).listener);
            drop(Box::from_raw(interrupt));
        }
    }
}

/// `IoConnectInterrupt`.
pub unsafe extern "win64" fn connect_old(
    result: *mut *mut Interrupt,
    service: Service,
    context: u64,
    lock: *mut u64,
    vector: u32,
    _level: u8,
    _synchronize_level: u8,
    _mode: u32,
    _is_shared: u8,
    _affinity: u64,
    _saves_float: u8,
) -> Status {
    let Some(device) = pnp::with_vector(vector, service as usize as u64) else {
        return Status::INVALID_PARAMETER;
    };
    unsafe { *result = connect(device, service, context, lock) };
    Status::SUCCESS
}

/// `IO_CONNECT_INTERRUPT_PARAMETERS`: up to `lock`, all its variants are the same.
#[repr(C)]
pub struct Parameters {
    version: u32,
    device: *mut DeviceObject,
    result: *mut *mut Interrupt,
    service: Option<Service>,
    context: u64,
    lock: *mut u64,
    synchronize_level: u8,
    saves_float: u8,
    is_shared: u8,
    /// In the one of messages, the function for a line, if the driver can do with it, is here.
    vector: u32,
    level: u8,
    mode: u32,
    affinity: u64,
    group: u16,
}

const _: () = {
    assert!(core::mem::offset_of!(Parameters, service) == 24);
    assert!(core::mem::offset_of!(Parameters, vector) == 52);
    assert!(core::mem::offset_of!(Parameters, affinity) == 64);
};

mod version {
    pub const WHOLE: u32 = 1;
    pub const LINE: u32 = 2;
    pub const MESSAGE: u32 = 3;
    pub const WHOLE_WITH_GROUP: u32 = 4;
}

/// `IoConnectInterruptEx`.
pub unsafe extern "win64" fn connect_new(parameters: *mut Parameters) -> Status {
    /// Of those of messages.
    const FALLBACK: usize = 56;
    unsafe {
        let own = &mut *parameters;
        let service = match own.version {
            version::WHOLE | version::WHOLE_WITH_GROUP | version::LINE => own.service,
            version::MESSAGE => {
                let place = parameters.cast::<u8>().add(FALLBACK);
                let fallback = place.cast::<Option<Service>>().read();
                if fallback.is_none() {
                    return Status::NOT_FOUND;
                }
                fallback
            }
            _ => {
                // It is told which ones there are.
                own.version = version::WHOLE_WITH_GROUP;
                return Status::NOT_SUPPORTED;
            }
        };
        let Some(service) = service.filter(|_| !own.result.is_null()) else {
            return Status::INVALID_PARAMETER;
        };
        let Some(device) = pnp::interrupting(own.device) else {
            return Status::INVALID_PARAMETER;
        };
        *own.result = connect(device, service, own.context, own.lock);
        if own.version == version::MESSAGE {
            own.version = version::LINE;
        }
    }
    Status::SUCCESS
}

/// `IoDisconnectInterruptEx`: the version, and the interrupt.
pub unsafe extern "win64" fn disconnect_new(parameters: *const [u64; 2]) {
    unsafe { disconnect((*parameters)[1] as *mut Interrupt) };
}

/// `KeSynchronizeExecution`.
pub unsafe extern "win64" fn synchronize_execution(
    interrupt: *mut Interrupt,
    routine: unsafe extern "win64" fn(u64) -> u8,
    context: u64,
) -> u8 {
    unsafe { synchronize(interrupt, || routine(context)) }
}

/// `KeAcquireInterruptSpinLock`.
pub unsafe extern "win64" fn acquire_lock(interrupt: *mut Interrupt) -> u8 {
    unsafe {
        let was_enabled = cpu::interrupts_enabled();
        cpu::disable_interrupts();
        let before = cpu::irql();
        cpu::set_irql(before.max(LEVEL));
        dispatcher::acquire_spin_lock_at_dpc((*interrupt).lock);
        (*interrupt).was_enabled = was_enabled;
        before
    }
}

pub unsafe extern "win64" fn release_lock(interrupt: *mut Interrupt, before: u8) {
    unsafe {
        let was_enabled = (*interrupt).was_enabled;
        dispatcher::release_spin_lock_from_dpc((*interrupt).lock);
        cpu::set_irql(before);
        if was_enabled {
            cpu::enable_interrupts();
        }
    }
}

/// The driver that was in that range is about to go away: what it has left connected is
/// disconnected.
pub fn driver_ended(range: &core::ops::Range<u64>) {
    let left: Vec<u64> = {
        let connected = CONNECTED.lock();
        let own = connected.iter().filter(|one| range.contains(&one.1));
        own.map(|one| one.0).collect()
    };
    for interrupt in left {
        println!("Controlador: se ha dejado una interrupción conectada.");
        // SAFETY: it is still connected.
        unsafe { disconnect(interrupt as *mut Interrupt) };
    }
}
