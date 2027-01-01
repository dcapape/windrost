//! The interrupts of the drivers: that of the line of a device, which several can share, or the ones
//! that it writes to memory (`messages.rs`). If a line is not known to work, the function of the
//! driver is called every so often, as another device of its line would cause.

use super::dispatcher;
use super::layout::DeviceObject;
use super::messages::Messages;
use super::pnp::{self, Source};
use crate::arch::cpu::{self, FpuState};
use crate::arch::lines;
use crate::arch::pci::Device as Pci;
use crate::arch::pic;
use crate::println;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

/// The priority of those of a line. It is not the processor who holds the others back, but that
/// they are disabled meanwhile.
pub const LEVEL: u8 = 5;
/// `HIGH_LEVEL`.
const HIGHEST: u8 = 15;

pub type Service = unsafe extern "win64" fn(*mut Interrupt, u64) -> u8;
/// `KMESSAGE_SERVICE_ROUTINE`: it is told which one has arrived.
type MessageService = unsafe extern "win64" fn(*mut Interrupt, u64, u32) -> u8;

#[derive(Clone, Copy)]
enum Routine {
    Plain(Service),
    WithMessage(MessageService, u32),
}

impl Routine {
    fn address(self) -> u64 {
        match self {
            Self::Plain(service) => service as usize as u64,
            Self::WithMessage(service, _) => service as usize as u64,
        }
    }
}

/// Where it comes from.
enum Origin {
    Line(Pci),
    Message(Arc<Messages>, usize),
}

/// `KINTERRUPT`, of which the drivers only have the address.
pub struct Interrupt {
    service: Routine,
    context: u64,
    level: u8,
    /// That of the driver, if it has given one.
    lock: *mut u64,
    own_lock: u64,
    /// What there was before `KeAcquireInterruptSpinLock`.
    was_enabled: bool,
    origin: Origin,
    /// That of the line.
    listener: u64,
}

/// Those that there are, by their address, and the function of each one.
static CONNECTED: SpinLock<Vec<(u64, u64)>> = SpinLock::new(Vec::new());

/// An `IO_INTERRUPT_MESSAGE_INFO` that a driver has been given, which ends with the lock of all its
/// interrupts, in case the driver has given none.
struct Table {
    start: u64,
    size: usize,
    service: u64,
    interrupts: Vec<u64>,
}

static TABLES: SpinLock<Vec<Table>> = SpinLock::new(Vec::new());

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
        cpu::set_irql(before.max((*interrupt).level));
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
        let context = (*interrupt).context;
        synchronize(interrupt, || match (*interrupt).service {
            Routine::Plain(service) => service(interrupt, context) != 0,
            Routine::WithMessage(service, which) => service(interrupt, context, which) != 0,
        })
    };
    float.restore();
    is_own
}

fn connect(
    origin: Origin,
    service: Routine,
    context: u64,
    lock: *mut u64,
    level: u8,
) -> *mut Interrupt {
    let interrupt = Box::into_raw(Box::new(Interrupt {
        service,
        context,
        level,
        lock,
        own_lock: 0,
        was_enabled: false,
        origin,
        listener: 0,
    }));
    let address = interrupt as u64;
    CONNECTED.lock().push((address, service.address()));
    // SAFETY: it is new, and lasts until `disconnect` has stopped listening.
    unsafe {
        if lock.is_null() {
            (*interrupt).lock = &raw mut (*interrupt).own_lock;
        }
        let attend = move || serve(address as *mut Interrupt);
        match &(*interrupt).origin {
            Origin::Line(device) => {
                (*interrupt).listener = lines::listen_always(*device, Box::new(attend));
            }
            Origin::Message(all, which) => all.attend(*which, Box::new(move || _ = attend())),
        }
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
            match &(*interrupt).origin {
                Origin::Line(_) => lines::leave((*interrupt).listener),
                Origin::Message(all, which) => all.leave(*which),
            }
            drop(Box::from_raw(interrupt));
        }
    }
}

/// With a number of those that the device has been given. That of a line is not looked at.
fn connect_one(
    source: Source,
    vector: u32,
    service: Service,
    context: u64,
    lock: *mut u64,
    level: u8,
) -> Option<*mut Interrupt> {
    let (origin, own) = match source {
        Source::Line(device) => (Origin::Line(device), LEVEL),
        Source::Messages(all) => {
            let mut each = all.all.iter();
            let which = each.position(|one| u32::from(one.vector) == vector)?;
            let own = all.all[which].level();
            (Origin::Message(all, which), own)
        }
    };
    let service = Routine::Plain(service);
    let level = level.clamp(own, HIGHEST);
    Some(connect(origin, service, context, lock, level))
}

/// `IO_INTERRUPT_MESSAGE_INFO`, without its entries.
#[repr(C)]
struct Information {
    level: u8,
    count: u32,
}

/// `IO_INTERRUPT_MESSAGE_INFO_ENTRY`.
#[repr(C)]
struct InformationEntry {
    place: u64,
    processors: u64,
    interrupt: *mut Interrupt,
    data: u32,
    vector: u32,
    level: u8,
    mode: u32,
    polarity: u32,
}

const _: () = {
    assert!(size_of::<Information>() == 8);
    assert!(size_of::<InformationEntry>() == 48);
};

/// All the messages of a device. Returns the table.
fn connect_all(
    all: Arc<Messages>,
    service: MessageService,
    context: u64,
    lock: *mut u64,
    level: u8,
) -> u64 {
    const LATCHED: u32 = 1;
    const ACTIVE_HIGH: u32 = 1;
    let count = all.all.len();
    let size = (size_of::<Information>() + count * size_of::<InformationEntry>()) / 8 + 1;
    let table = Box::into_raw(alloc::vec![0u64; size].into_boxed_slice()).cast::<u64>();
    // One priority for all of them: they have the same lock.
    let highest = all.all.iter().map(|one| one.level()).max().unwrap_or(LEVEL);
    let level = level.clamp(highest, HIGHEST);
    let mut interrupts = Vec::with_capacity(count);
    // SAFETY: the table is new and has that size. It is not freed until they are disconnected.
    unsafe {
        let lock = match lock.is_null() {
            true => table.add(size - 1),
            false => lock,
        };
        let count = count as u32;
        table
            .cast::<Information>()
            .write(Information { level, count });
        let entries = table.add(1).cast::<InformationEntry>();
        for (which, one) in all.all.iter().enumerate() {
            let origin = Origin::Message(all.clone(), which);
            let routine = Routine::WithMessage(service, which as u32);
            let interrupt = connect(origin, routine, context, lock, level);
            let (place, data) = one.written();
            entries.add(which).write(InformationEntry {
                place,
                processors: one.affinity(),
                interrupt,
                data,
                vector: one.vector.into(),
                level: one.level(),
                mode: LATCHED,
                polarity: ACTIVE_HIGH,
            });
            interrupts.push(interrupt as u64);
        }
    }
    TABLES.lock().push(Table {
        start: table as u64,
        size,
        service: service as usize as u64,
        interrupts,
    });
    table as u64
}

fn disconnect_all(start: u64) {
    let table = {
        let mut tables = TABLES.lock();
        let at = tables.iter().position(|one| one.start == start);
        at.map(|at| tables.swap_remove(at))
    };
    let Some(table) = table else {
        return;
    };
    for interrupt in table.interrupts {
        // SAFETY: if it is no longer there, it is known.
        unsafe { disconnect(interrupt as *mut Interrupt) };
    }
    let block = core::ptr::slice_from_raw_parts_mut(table.start as *mut u64, table.size);
    // SAFETY: it was made in `connect_all`, and nobody uses its lock any more.
    drop(unsafe { Box::from_raw(block) });
}

/// `IoConnectInterrupt`.
pub unsafe extern "win64" fn connect_old(
    result: *mut *mut Interrupt,
    service: Service,
    context: u64,
    lock: *mut u64,
    vector: u32,
    _level: u8,
    synchronize_level: u8,
    _mode: u32,
    _is_shared: u8,
    _affinity: u64,
    _saves_float: u8,
) -> Status {
    let source = pnp::with_vector(vector, service as usize as u64);
    let connected = source
        .and_then(|source| connect_one(source, vector, service, context, lock, synchronize_level));
    let Some(interrupt) = connected else {
        return Status::INVALID_PARAMETER;
    };
    unsafe { *result = interrupt };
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
        if !(version::WHOLE..=version::WHOLE_WITH_GROUP).contains(&own.version) {
            // It is told which ones there are.
            own.version = version::WHOLE_WITH_GROUP;
            return Status::NOT_SUPPORTED;
        }
        let Some(service) = own.service.filter(|_| !own.result.is_null()) else {
            return Status::INVALID_PARAMETER;
        };
        let Some(source) = pnp::interrupting(own.device) else {
            return Status::INVALID_PARAMETER;
        };
        let (context, lock, level) = (own.context, own.lock, own.synchronize_level);
        let connected = match (own.version, source) {
            (version::MESSAGE, Source::Messages(all)) => {
                // SAFETY: in this version it is the function that is told the message.
                let service = core::mem::transmute::<Service, MessageService>(service);
                *own.result = connect_all(all, service, context, lock, level) as *mut Interrupt;
                return Status::SUCCESS;
            }
            (version::MESSAGE, source) => {
                let place = parameters.cast::<u8>().add(FALLBACK);
                let Some(fallback) = place.cast::<Option<Service>>().read() else {
                    return Status::NOT_FOUND;
                };
                own.version = version::LINE;
                connect_one(source, 0, fallback, context, lock, level)
            }
            (version::LINE, Source::Messages(_)) => return Status::NOT_FOUND,
            (_, source) => connect_one(source, own.vector, service, context, lock, level),
        };
        let Some(interrupt) = connected else {
            return Status::INVALID_PARAMETER;
        };
        *own.result = interrupt;
    }
    Status::SUCCESS
}

/// `IO_DISCONNECT_INTERRUPT_PARAMETERS`.
#[repr(C)]
pub struct Disconnection {
    version: u32,
    /// The interrupt, or the table of those of messages.
    connected: u64,
}

/// `IoDisconnectInterruptEx`.
pub unsafe extern "win64" fn disconnect_new(parameters: *const Disconnection) {
    unsafe {
        match (*parameters).version {
            version::MESSAGE => disconnect_all((*parameters).connected),
            _ => disconnect((*parameters).connected as *mut Interrupt),
        }
    }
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
        cpu::set_irql(before.max((*interrupt).level));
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
    let tables: Vec<u64> = {
        let tables = TABLES.lock();
        let own = tables.iter().filter(|one| range.contains(&one.service));
        own.map(|one| one.start).collect()
    };
    for table in tables {
        println!("Controlador: se han dejado los mensajes de un dispositivo conectados.");
        disconnect_all(table);
    }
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
