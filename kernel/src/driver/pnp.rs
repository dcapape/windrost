//! The devices of the computer that the drivers of Windows take charge of. For them, the kernel is the
//! driver of the PCI bus: it gives each one a device object that they attach to, with `AddDevice`, and
//! answers what they ask it. Which driver is for which device, `setupapi` decides, and it is in the
//! registry (`usuario/kernel32/src/devices/install.rs`): here it is only told.

use super::io;
use super::layout::{DeviceObject, DriverObject, IoStatusBlock, Irp, StackLocation, major, text};
use super::messages::Messages;
use super::{dispatcher, enter, interrupts, memory, objects, registry, wide, with};
use crate::arch::pci::Device as Pci;
use crate::sync::{Mutex, SpinLock};
use crate::{inventory, println};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{Device, Region, function, kind, put_text, state};
use comun::nt::{Status, UnicodeString};
use core::ptr::{null_mut, slice_from_raw_parts};

type Result<T = ()> = core::result::Result<T, Status>;

/// The minor functions of `IRP_MJ_PNP`.
mod minor {
    pub const START: u8 = 0x00;
    pub const QUERY_REMOVE: u8 = 0x01;
    pub const REMOVE: u8 = 0x02;
    pub const CANCEL_REMOVE: u8 = 0x03;
    pub const STOP: u8 = 0x04;
    pub const QUERY_STOP: u8 = 0x05;
    pub const CANCEL_STOP: u8 = 0x06;
    pub const RELATIONS: u8 = 0x07;
    pub const INTERFACE: u8 = 0x08;
    pub const CAPABILITIES: u8 = 0x09;
    pub const READ_CONFIGURATION: u8 = 0x0F;
    pub const WRITE_CONFIGURATION: u8 = 0x10;
    pub const ID: u8 = 0x13;
    pub const STATE: u8 = 0x14;
    pub const BUS: u8 = 0x15;
    pub const SURPRISE: u8 = 0x17;
}

/// Those of `IRP_MJ_POWER`.
mod power {
    pub const SET: u8 = 0x02;
    pub const QUERY: u8 = 0x03;
    /// The first parameter that counts is of what the state is.
    pub const OF_SYSTEM: u64 = 0;
    pub const OF_DEVICE: u64 = 1;
    /// `PowerSystemShutdown` and `PowerActionShutdownOff`.
    pub const SHUTDOWN: u64 = 6;
    pub const TURN_OFF: u64 = 6;
}

const PCI_BUS: u32 = 5;

/// A name by which programs open the device.
struct Interface {
    class: String,
    /// What goes after it, which the driver sees as the name of the file.
    rest: String,
    is_on: bool,
}

/// A device and its driver.
struct Node {
    pci: Pci,
    /// `PCI\VEN_…\3&…`.
    id: String,
    /// The key of its driver in its class.
    key: String,
    driver: u64,
    /// The one of the bus.
    object: u64,
    /// That of the bus, by its name.
    name: String,
    /// As the device has them, and as the processor sees them. Only those of the messages differ.
    resources: [Vec<Resource>; 2],
    /// That of its line, if it does not interrupt with messages.
    vector: Option<u32>,
    messages: Option<Arc<Messages>>,
    interfaces: Mutex<Vec<Interface>>,
}

/// With a lock that can be taken from anywhere: some functions are called with a high priority.
static NODES: SpinLock<Vec<Arc<Node>>> = SpinLock::new(Vec::new());
/// Serializes starting and stopping.
static CHANGING: Mutex<()> = Mutex::new(());

fn find(is_it: impl Fn(&Node) -> bool) -> Option<Arc<Node>> {
    let nodes = NODES.lock();
    nodes.iter().find(|node| is_it(node)).cloned()
}

fn node(object: *mut DeviceObject) -> Option<Arc<Node>> {
    find(|node| node.object == object as u64)
}

/// The PCI device of one of the objects of the bus.
pub fn pci(object: *mut DeviceObject) -> Option<Pci> {
    node(object).map(|node| node.pci)
}

/// With what a device interrupts.
pub enum Source {
    Line(Pci),
    Messages(Arc<Messages>),
}

impl Node {
    fn source(&self) -> Option<Source> {
        match &self.messages {
            Some(messages) => Some(Source::Messages(messages.clone())),
            None => self.vector.map(|_| Source::Line(self.pci)),
        }
    }
}

/// That of one of the objects of the bus.
pub fn interrupting(object: *mut DeviceObject) -> Option<Source> {
    node(object)?.source()
}

/// The one that interrupts with that number, whose driver has that function.
pub fn with_vector(vector: u32, function: u64) -> Option<Source> {
    let has_function = |driver: u64| {
        // SAFETY: its driver is loaded as long as it has devices.
        let driver = unsafe { &*(driver as *const DriverObject) };
        (driver.start..driver.start + u64::from(driver.image_size)).contains(&function)
    };
    let has_vector = |node: &Node| match &node.messages {
        Some(messages) => messages
            .all
            .iter()
            .any(|one| u32::from(one.vector) == vector),
        None => node.vector == Some(vector),
    };
    find(|node| has_vector(node) && has_function(node.driver))?.source()
}

/// Whether a driver has some device.
pub fn drives(driver: *const DriverObject) -> bool {
    find(|node| node.driver == driver as u64).is_some()
}

// What the device uses, as the drivers are told.

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct Resource {
    kind: u8,
    sharing: u8,
    flags: u16,
    /// Memory and ports: where it starts, and how much it is. Interrupts: the level and the vector,
    /// and the processors.
    first: u64,
    second: u64,
}

const _: () = assert!(size_of::<Resource>() == 20);

fn resources_of(
    device: &Device,
    vector: Option<u32>,
    messages: Option<&Messages>,
) -> [Vec<Resource>; 2] {
    const PORTS: u8 = 1;
    const INTERRUPT: u8 = 2;
    const MEMORY: u8 = 3;
    const EXCLUSIVE: u8 = 1;
    const SHARED: u8 = 3;
    const ANY_PROCESSOR: u64 = 1;
    const LATCHED: u16 = 1;
    const MESSAGE: u16 = 2;
    let of_region = |region: &Region| {
        let is_ports = region.is_ports != 0;
        Resource {
            kind: if is_ports { PORTS } else { MEMORY },
            sharing: EXCLUSIVE,
            flags: is_ports.into(),
            first: region.start,
            second: region.size.min(u64::from(u32::MAX)),
        }
    };
    let regions = device.regions.iter().filter(|region| region.size != 0);
    let mut all: Vec<_> = regions.map(of_region).collect();
    if let Some(vector) = vector {
        all.push(Resource {
            kind: INTERRUPT,
            sharing: SHARED,
            flags: 0,
            first: u64::from(interrupts::LEVEL) | u64::from(vector) << 32,
            second: ANY_PROCESSOR,
        });
    }
    let mut translated = all.clone();
    if let Some(messages) = messages {
        // Those of a block are a single resource.
        let count = if messages.is_block() {
            messages.all.len()
        } else {
            1
        };
        for one in messages.all.iter().step_by(count) {
            let vector = u64::from(one.vector) << 32;
            let of_first = |first: u64| Resource {
                kind: INTERRUPT,
                sharing: EXCLUSIVE,
                flags: LATCHED | MESSAGE,
                first,
                second: one.affinity(),
            };
            // The group of processors, and how many they are.
            all.push(of_first((count as u64) << 16 | vector));
            translated.push(of_first(u64::from(one.level()) | vector));
        }
    }
    [all, translated]
}

/// `CM_RESOURCE_LIST` with a single list.
fn resource_list(node: &Node, resources: &[Resource]) -> Vec<u32> {
    const VERSION: u32 = 1 | 1 << 16;
    let bus = node.pci.number() >> 8;
    let count = resources.len() as u32;
    let mut list = alloc::vec![1, PCI_BUS, bus, VERSION, count];
    for one in resources {
        let (first, second) = (one.first, one.second);
        list.extend([
            u32::from(one.kind) | u32::from(one.sharing) << 8 | u32::from(one.flags) << 16,
            first as u32,
            (first >> 32) as u32,
            second as u32,
            (second >> 32) as u32,
        ]);
    }
    list
}

// Starting and stopping.

/// Gives a device to the driver of a service, which is loaded if it was not.
pub fn start(service: &str, id: &str, key: &str, place: u32) -> Result {
    let _changing = CHANGING.lock();
    let name = service.rsplit('\\').next().unwrap_or(service);
    let device = inventory::find(place).ok_or(Status::NO_SUCH_DEVICE)?;
    let pci = Pci::at(place).ok_or(Status::NO_SUCH_DEVICE)?;
    // The one that has it, or one of the kernel, does not let go of it.
    let is_own = device.state != state::UNKNOWN && device.functions & function::FOREIGN == 0;
    if is_own || find(|node| node.pci.number() == place).is_some() {
        return Err(Status::DEVICE_BUSY);
    }
    let result = start_new(service, id, key, pci, &device);
    match result {
        Ok(()) => {
            let messages = find(|node| node.pci.number() == place && node.messages.is_some());
            inventory::attach_foreign(pci, name, messages.is_some());
        }
        Err(error) => {
            println!(
                "Dispositivo {}: {name} no lo arranca, error {:#x}.",
                pci.place(),
                error.0
            );
            inventory::fail_foreign(pci, name);
        }
    }
    result
}

fn start_new(service: &str, id: &str, key: &str, pci: Pci, device: &Device) -> Result {
    match super::load(service) {
        Ok(()) | Err(Status::IMAGE_ALREADY_LOADED) => {}
        Err(error) => return Err(error),
    }
    let lower = service.to_lowercase();
    let driver = {
        let mut loaded = super::LOADED.lock();
        let mut all = loaded.iter_mut();
        let found = all.find(|one| one.key == lower && one.state == super::State::Running);
        &raw mut *found.ok_or(Status::NO_SUCH_DEVICE)?.object
    };
    let result = add(driver, id, key, pci, device);
    if result.is_err() {
        leave(driver, service);
    }
    result
}

/// A driver without devices ends, if it can.
fn leave(driver: *mut DriverObject, service: &str) {
    let can_end = with(driver, |loaded| loaded.object.unload.is_some());
    if !drives(driver)
        && can_end == Some(true)
        && let Err(error) = super::unload(service)
    {
        println!("Controlador {service}: no termina, error {:#x}.", error.0);
    }
}

fn add(driver: *mut DriverObject, id: &str, key: &str, pci: Pci, device: &Device) -> Result {
    const AUTOMATIC_NAME: u32 = 0x80;
    const UNKNOWN: u32 = 0x22;
    // SAFETY: it is loaded, and it does not end while `CHANGING` is held.
    let add_device = unsafe { (*(*driver).extension).add_device };
    // It is not one of devices.
    let add_device = add_device.ok_or(Status::INVALID_DEVICE_REQUEST)?;
    let messages = Messages::choose(pci, &enum_key(id)).map(Arc::new);
    let vector = pci.line().filter(|_| messages.is_none());
    let vector = vector.map(interrupts::vector_of);
    let name = format!(r"\Device\NTPNP_PCI{:04x}", pci.number());
    let mut wide_name = wide(&name);
    let own_name = super::string(&mut wide_name);
    let mut object = null_mut();
    // SAFETY: the driver of the bus is never freed, and the object is new.
    unsafe {
        let named = &raw const own_name;
        let bus = bus();
        io::create_device(bus, 0, named, UNKNOWN, AUTOMATIC_NAME, 0, &mut object).ok()?;
        (*object).flags |= DeviceObject::FROM_BUS;
        (*object).flags &= !DeviceObject::INITIALIZING;
    }
    let node = Arc::new(Node {
        pci,
        id: id.into(),
        key: key.into(),
        driver: driver as u64,
        object: object as u64,
        name,
        resources: resources_of(device, vector, messages.as_deref()),
        vector,
        messages,
        interfaces: Mutex::new(Vec::new()),
    });
    NODES.lock().push(node.clone());
    pci.wake();
    // SAFETY: it is the function of the driver, which has this form.
    let status = enter(|| unsafe { add_device(driver, object) });
    if !status.is_success() {
        forget(&node);
        return Err(status);
    }
    // SAFETY: they are of the driver, and there is nobody else yet.
    unsafe {
        for one in io::devices(driver) {
            (*one).flags &= !DeviceObject::INITIALIZING;
        }
    }
    let lists = [0, 1].map(|which| resource_list(&node, &node.resources[which]));
    let [raw, translated] = [0, 1].map(|which: usize| lists[which].as_ptr() as u64);
    let started = ask(&node, minor::START, [raw, translated, 0, 0]).and_then(|_| {
        // It can say afterwards that it does not work.
        const FAILED: u64 = 0x04;
        const DISABLED: u64 = 0x01;
        const REMOVED: u64 = 0x08;
        match ask(&node, minor::STATE, [0; 4]) {
            Ok(state) if state & (FAILED | DISABLED | REMOVED) != 0 => Err(Status::UNSUCCESSFUL),
            _ => Ok(0),
        }
    });
    if let Err(error) = started {
        // Nothing can be done if it does not want.
        _ = ask(&node, minor::REMOVE, [0; 4]);
        forget(&node);
        return Err(error);
    }
    Ok(())
}

/// Asks the ones that are on top of it.
fn ask(node: &Node, minor: u8, parameters: [u64; 4]) -> Result<u64> {
    let object = node.object as *mut DeviceObject;
    // SAFETY: it lasts until `forget`.
    unsafe {
        let top = io::attached_device(object);
        let status = Status::NOT_SUPPORTED;
        io::ask(top, [major::PNP, minor], parameters, status, None)
    }
}

/// Its driver has finished with it, or has never started.
fn forget(node: &Arc<Node>) {
    if let Some(messages) = &node.messages {
        messages.stop();
    }
    node.pci.disable();
    let on = core::mem::take(&mut *node.interfaces.lock());
    for one in on.iter().filter(|one| one.is_on) {
        io::unlink(&link_of(node, &one.class));
    }
    inventory::set_plugged(inventory_key(node), Vec::new());
    NODES.lock().retain(|other| !Arc::ptr_eq(other, node));
    // SAFETY: it was made in `add`. If something still has it, it goes away when it lets go.
    unsafe { io::delete_device(node.object as *mut DeviceObject) };
}

/// Takes a device away from its driver, which ends if it was the last one.
pub fn stop(place: u32) -> Result {
    let _changing = CHANGING.lock();
    let node = find(|node| node.pci.number() == place).ok_or(Status::NO_SUCH_DEVICE)?;
    let object = node.object as *mut DeviceObject;
    // SAFETY: it lasts until `forget`.
    if unsafe { io::is_open(object) } {
        return Err(Status::DEVICE_BUSY);
    }
    if let Err(error) = ask(&node, minor::QUERY_REMOVE, [0; 4]) {
        _ = ask(&node, minor::CANCEL_REMOVE, [0; 4]);
        return Err(error);
    }
    ask(&node, minor::REMOVE, [0; 4])?;
    let driver = node.driver as *mut DriverObject;
    forget(&node);
    inventory::detach(node.pci);
    let service = with(driver, |loaded| loaded.key.clone());
    if let Some(service) = service {
        leave(driver, &service);
    }
    Ok(())
}

/// The computer is about to be turned off.
pub fn shut_down() {
    /// One that does not answer does not stop the rest.
    const PATIENCE_MS: u64 = 2000;
    let nodes = NODES.lock().clone();
    for node in nodes.iter().rev() {
        let parameters = [0, power::OF_SYSTEM, power::SHUTDOWN, power::TURN_OFF];
        // SAFETY: nobody stops it any more.
        let result = unsafe {
            let top = io::attached_device(node.object as *mut DeviceObject);
            let status = Status::NOT_SUPPORTED;
            let what = [major::POWER, power::SET];
            io::ask(top, what, parameters, status, Some(PATIENCE_MS))
        };
        if result == Err(Status::TIMEOUT) {
            println!("Dispositivo {}: no contesta al apagar.", node.pci.place());
        }
    }
}

// The driver of the bus.

fn bus() -> *mut DriverObject {
    static KEPT: Mutex<u64> = Mutex::new(0);
    let mut kept = KEPT.lock();
    if *kept == 0 {
        *kept = super::built_in("pci", dispatch) as u64;
    }
    *kept as *mut DriverObject
}

unsafe extern "win64" fn dispatch(object: *mut DeviceObject, irp: *mut Irp) -> Status {
    unsafe {
        let stack = &*(*irp).stack;
        let outcome = &mut (*irp).io_status;
        let answer = match (stack.major, node(object)) {
            // Those that open and close it go through its driver, which may let them get here.
            (major::CREATE | major::CLOSE | major::CLEANUP, _) => Some(Ok(0)),
            (major::PNP, Some(node)) => answer(&node, stack, outcome),
            (major::POWER, _) if matches!(stack.minor, power::SET | power::QUERY) => Some(Ok(0)),
            // What is not known stays as it came.
            (major::PNP | major::POWER | major::SYSTEM_CONTROL, _) => None,
            _ => Some(Err(Status::INVALID_DEVICE_REQUEST)),
        };
        if let Some(answer) = answer {
            outcome.status = answer.err().unwrap_or(Status::SUCCESS);
            outcome.information = answer.unwrap_or(0);
        }
        // Whoever completes it no longer has it.
        let status = outcome.status;
        io::complete_request(irp, 0);
        status
    }
}

/// Memory that the driver frees.
unsafe fn give<T: Copy>(data: &[T]) -> Result<u64> {
    let size = size_of_val(data);
    let block = memory::allocate(size, false);
    if block.is_null() {
        return Err(Status::INSUFFICIENT_RESOURCES);
    }
    unsafe { block.copy_from_nonoverlapping(data.as_ptr().cast(), size) };
    Ok(block as u64)
}

unsafe fn answer(
    node: &Arc<Node>,
    stack: &StackLocation,
    outcome: &mut IoStatusBlock,
) -> Option<Result<u64>> {
    let [one, two, three, four] = stack.parameters;
    let object = node.object;
    Some(match stack.minor {
        minor::START => {
            let has_ports = node.resources[0].iter().any(|one| one.kind == 1);
            node.pci.enable();
            if has_ports {
                node.pci.enable_ports();
            }
            if let Some(messages) = &node.messages {
                messages.start();
            }
            Ok(0)
        }
        minor::QUERY_REMOVE
        | minor::REMOVE
        | minor::CANCEL_REMOVE
        | minor::STOP
        | minor::QUERY_STOP
        | minor::CANCEL_STOP
        | minor::SURPRISE => Ok(0),
        minor::STATE => Ok(outcome.information),
        minor::RELATIONS => {
            const TARGET: u32 = 4;
            if one as u32 != TARGET {
                return None;
            }
            unsafe {
                objects::reference(object);
                give(&[1, object])
            }
        }
        minor::CAPABILITIES => {
            unsafe { capabilities(node, one as *mut u32) };
            Ok(outcome.information)
        }
        minor::INTERFACE => unsafe {
            let size = two as u16;
            let which = *(one as *const [u8; 16]);
            if !give_bus(node, which, size, three as *mut BusInterface)
                && !give_table(node, which, size, three as *mut TableInterface)
            {
                return None;
            }
            Ok(outcome.information)
        },
        minor::READ_CONFIGURATION | minor::WRITE_CONFIGURATION => {
            let is_write = stack.minor == minor::WRITE_CONFIGURATION;
            let size = four as u32;
            // Only that of the device: there is no other.
            if one as u32 != 0 {
                return Some(Err(Status::INVALID_PARAMETER));
            }
            let count =
                unsafe { configure(node.pci, two as *mut u8, three as u32, size, is_write) };
            Ok(count.into())
        }
        minor::ID => {
            let text = id_of(node, one as u32)?;
            unsafe { give(&text) }
        }
        minor::BUS => {
            let mut data = [0u32; 6];
            let guid = BUS_TYPE.as_chunks::<4>().0;
            for (to, from) in data.iter_mut().zip(guid) {
                *to = u32::from_le_bytes(*from);
            }
            (data[4], data[5]) = (PCI_BUS, node.pci.number() >> 8);
            unsafe { give(&data) }
        }
        _ => return None,
    })
}

/// `GUID_BUS_TYPE_PCI`, as it is in memory.
const BUS_TYPE: [u8; 16] = [
    0xB0, 0xDF, 0xEB, 0xC8, 0x10, 0xB5, 0xD0, 0x11, 0x80, 0xE5, 0x00, 0xA0, 0xC9, 0x25, 0x42, 0xE3,
];

/// What `IRP_MN_QUERY_ID` asks for. The lists end with one more null.
fn id_of(node: &Node, which: u32) -> Option<Vec<u16>> {
    const DEVICE: u32 = 0;
    const HARDWARE: u32 = 1;
    const COMPATIBLE: u32 = 2;
    const INSTANCE: u32 = 3;
    let (device, instance) = node.id.rsplit_once('\\')?;
    let list = |name: &str| {
        let value = registry::raw(&enum_key(&node.id), name).ok()??;
        Some(units(&value.1))
    };
    match which {
        DEVICE => Some(wide(device)),
        INSTANCE => Some(wide(instance)),
        HARDWARE => list("HardwareID"),
        COMPATIBLE => list("CompatibleIDs"),
        _ => None,
    }
}

fn units(data: &[u8]) -> Vec<u16> {
    let pairs = data.as_chunks::<2>().0.iter();
    pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
}

/// `DEVICE_CAPABILITIES`: 64 bytes, of which the size comes filled in.
unsafe fn capabilities(node: &Node, target: *mut u32) {
    const STATES: usize = 4;
    const WORKING: u32 = 1;
    const OFF: u32 = 4;
    unsafe {
        // The number of its place, as Windows gives it.
        let number = node.pci.number();
        target.add(2).write((number >> 3 & 0x1F) << 16 | number & 7);
        for (index, state) in (0..7).zip([0, WORKING, OFF, OFF, OFF, OFF, OFF]) {
            target.add(STATES + index).write(state);
        }
    }
}

/// Reads or writes its configuration. Returns how much.
unsafe fn configure(pci: Pci, data: *mut u8, from: u32, size: u32, is_write: bool) -> u32 {
    let (from, size) = (from as usize, size as usize);
    let count = match is_write {
        // SAFETY: the driver says that it is of that size.
        true => pci.write_bytes(from, unsafe { &*slice_from_raw_parts(data, size) }),
        // SAFETY: as above.
        false => pci.read_bytes(from, unsafe {
            &mut *core::ptr::slice_from_raw_parts_mut(data, size)
        }),
    };
    count as u32
}

type Configure = unsafe extern "win64" fn(u64, u32, *mut u8, u32, u32) -> u32;

/// `BUS_INTERFACE_STANDARD`.
#[repr(C)]
pub struct BusInterface {
    size: u16,
    version: u16,
    context: u64,
    refer: extern "win64" fn(u64),
    leave: extern "win64" fn(u64),
    translate: unsafe extern "win64" fn(u64, u64, u32, *mut u32, *mut u64) -> u8,
    adapter: unsafe extern "win64" fn(
        u64,
        *const super::hardware::Description,
        *mut u32,
    ) -> *mut super::hardware::Adapter,
    write: Configure,
    read: Configure,
}

unsafe fn give_bus(node: &Node, which: [u8; 16], size: u16, target: *mut BusInterface) -> bool {
    /// `GUID_BUS_INTERFACE_STANDARD`.
    const STANDARD: [u8; 16] = [
        0x80, 0x82, 0x6B, 0x49, 0x25, 0x6F, 0xD0, 0x11, 0xBE, 0xAF, 0x08, 0x00, 0x2B, 0xE2, 0x09,
        0x2F,
    ];
    let own = size_of::<BusInterface>() as u16;
    if which != STANDARD || size < own {
        return false;
    }
    unsafe {
        target.write(BusInterface {
            size: own,
            version: 1,
            context: node.object,
            refer: nothing,
            leave: nothing,
            translate,
            adapter: adapter_for,
            write: write_bus,
            read: read_bus,
        });
    }
    true
}

/// `PCI_MSIX_TABLE_CONFIG_INTERFACE`, up to what Microsoft has not reserved.
#[repr(C)]
pub struct TableInterface {
    size: u16,
    version: u16,
    context: u64,
    refer: extern "win64" fn(u64),
    leave: extern "win64" fn(u64),
    set: unsafe extern "win64" fn(u64, u32, u32) -> Status,
    mask: unsafe extern "win64" fn(u64, u32) -> Status,
    unmask: unsafe extern "win64" fn(u64, u32) -> Status,
}

unsafe fn give_table(node: &Node, which: [u8; 16], size: u16, target: *mut TableInterface) -> bool {
    /// `GUID_MSIX_TABLE_CONFIG_INTERFACE`.
    const TABLE: [u8; 16] = [
        0x0B, 0x46, 0x6A, 0x1A, 0x4F, 0x19, 0x5D, 0x45, 0xB3, 0x4B, 0xB8, 0x4C, 0x5B, 0x05, 0x71,
        0x2B,
    ];
    let own = size_of::<TableInterface>() as u16;
    if which != TABLE || size < own {
        return false;
    }
    unsafe {
        target.write(TableInterface {
            size: own,
            version: 1,
            context: node.object,
            refer: nothing,
            leave: nothing,
            set: set_entry,
            mask: mask_entry,
            unmask: unmask_entry,
        });
    }
    true
}

fn with_table(context: u64, action: impl FnOnce(&Messages) -> Status) -> Status {
    match node(context as *mut DeviceObject).map(|node| node.messages.clone()) {
        Some(Some(messages)) => action(&messages),
        _ => Status::INVALID_PARAMETER,
    }
}

unsafe extern "win64" fn set_entry(context: u64, entry: u32, message: u32) -> Status {
    with_table(context, |table| table.set_entry(entry, message))
}

unsafe extern "win64" fn mask_entry(context: u64, entry: u32) -> Status {
    with_table(context, |table| table.mask_entry(entry, true))
}

unsafe extern "win64" fn unmask_entry(context: u64, entry: u32) -> Status {
    with_table(context, |table| table.mask_entry(entry, false))
}

extern "win64" fn nothing(_context: u64) {}

/// They are the same for the processor and for the bus.
unsafe extern "win64" fn translate(
    _context: u64,
    address: u64,
    _size: u32,
    _space: *mut u32,
    target: *mut u64,
) -> u8 {
    unsafe { *target = address };
    1
}

unsafe extern "win64" fn adapter_for(
    context: u64,
    description: *const super::hardware::Description,
    registers: *mut u32,
) -> *mut super::hardware::Adapter {
    unsafe { super::hardware::adapter(context as *mut DeviceObject, description, registers) }
}

unsafe extern "win64" fn read_bus(
    context: u64,
    space: u32,
    data: *mut u8,
    from: u32,
    size: u32,
) -> u32 {
    match pci(context as *mut DeviceObject).filter(|_| space == 0) {
        Some(pci) => unsafe { configure(pci, data, from, size, false) },
        None => 0,
    }
}

unsafe extern "win64" fn write_bus(
    context: u64,
    space: u32,
    data: *mut u8,
    from: u32,
    size: u32,
) -> u32 {
    match pci(context as *mut DeviceObject).filter(|_| space == 0) {
        Some(pci) => unsafe { configure(pci, data, from, size, true) },
        None => 0,
    }
}

// What is known of them.

fn enum_key(id: &str) -> String {
    format!(r"\Registry\Machine\System\CurrentControlSet\Enum\{id}")
}

/// `IoGetDeviceProperty`.
pub unsafe extern "win64" fn property(
    object: *mut DeviceObject,
    which: u32,
    size: u32,
    target: *mut u8,
    needed: *mut u32,
) -> Status {
    let Some(node) = node(object) else {
        return Status::INVALID_DEVICE_REQUEST;
    };
    let number = node.pci.number();
    let of_text =
        |text: &str| -> Vec<u8> { wide(text).iter().flat_map(|c| c.to_le_bytes()).collect() };
    let of_list = |which: usize| {
        resource_list(&node, &node.resources[which])
            .iter()
            .flat_map(|one| one.to_le_bytes())
            .collect()
    };
    let kept = |name: &str| Ok(registry::raw(&enum_key(&node.id), name)?.map(|(_, data)| data));
    let found: Result<Option<Vec<u8>>> = match which {
        0 => kept("DeviceDesc"),
        1 => kept("HardwareID"),
        2 => kept("CompatibleIDs"),
        3 | 21 => Ok(Some(of_list(0))),
        4 => Ok(Some(of_list(1))),
        5 => kept("Class"),
        6 => kept("ClassGUID"),
        7 => kept("Driver"),
        8 => kept("Mfg"),
        9 => kept("FriendlyName"),
        10 => kept("LocationInformation"),
        11 => Ok(Some(of_text(&node.name))),
        12 => Ok(Some(BUS_TYPE.to_vec())),
        13 => Ok(Some(PCI_BUS.to_le_bytes().to_vec())),
        14 => Ok(Some((number >> 8).to_le_bytes().to_vec())),
        15 => Ok(Some(of_text("PCI"))),
        16 => Ok(Some(
            ((number >> 3 & 0x1F) << 16 | number & 7)
                .to_le_bytes()
                .to_vec(),
        )),
        // It is installed.
        18 => Ok(Some(alloc::vec![0; 4])),
        _ => Err(Status::INVALID_PARAMETER),
    };
    let data = match found {
        Ok(Some(data)) => data,
        Ok(None) => return Status::OBJECT_NAME_NOT_FOUND,
        Err(error) => return error,
    };
    unsafe {
        *needed = data.len() as u32;
        if (size as usize) < data.len() {
            return Status::BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Status::SUCCESS
}

/// `IoOpenDeviceRegistryKey`.
pub unsafe extern "win64" fn open_key(
    object: *mut DeviceObject,
    which: u32,
    _access: u32,
    target: *mut u64,
) -> Status {
    const OF_DEVICE: u32 = 1;
    const OF_DRIVER: u32 = 2;
    let Some(node) = node(object) else {
        return Status::INVALID_DEVICE_REQUEST;
    };
    let path = match which & 0xF {
        OF_DEVICE => enum_key(&node.id) + r"\Device Parameters",
        OF_DRIVER => node.key.clone(),
        _ => return Status::INVALID_PARAMETER,
    };
    match registry::create(&path) {
        Ok(handle) => {
            unsafe { *target = handle };
            Status::SUCCESS
        }
        Err(error) => error,
    }
}

// The names by which programs open them.

/// Without what goes after it: that is left for the driver.
fn link_of(node: &Node, class: &str) -> String {
    format!(r"\??\{}#{class}", node.id.replace('\\', "#"))
}

fn inventory_key(node: &Node) -> u32 {
    // Those of the USB controllers have the number of each one.
    const OF_DRIVERS: u32 = 1 << 31;
    OF_DRIVERS | node.pci.number()
}

/// Tells the programs which ones there are.
fn tell(node: &Node, interfaces: &[Interface]) {
    let on = interfaces.iter().filter(|one| one.is_on);
    let all = on.map(|one| {
        let mut device = Device {
            kind: kind::INTERFACE,
            state: state::WORKS,
            controller: node.pci.number(),
            ..Device::EMPTY
        };
        put_text(&mut device.name, &one.class);
        put_text(&mut device.serial, &one.rest);
        device
    });
    inventory::set_plugged(inventory_key(node), all.collect());
}

/// `IoRegisterDeviceInterface`. The name is freed by the driver.
pub unsafe extern "win64" fn register_interface(
    object: *mut DeviceObject,
    class: *const [u8; 16],
    rest: *const UnicodeString,
    target: *mut UnicodeString,
) -> Status {
    /// What fits in what the programs are told, without its null.
    const LONGEST: usize = 31;
    let Some(node) = node(object) else {
        return Status::INVALID_DEVICE_REQUEST;
    };
    let rest = unsafe { text(rest) };
    if rest.contains(['\\', '/']) {
        return Status::INVALID_DEVICE_REQUEST;
    }
    if rest.encode_utf16().count() > LONGEST {
        return Status::NAME_TOO_LONG;
    }
    let class = unsafe { super::strings::guid_text(&*class) };
    let mut name = link_of(&node, &class);
    if !rest.is_empty() {
        name = name + "\\" + &rest;
    }
    let mut interfaces = node.interfaces.lock();
    let is_known = |one: &Interface| one.class == class && one.rest.eq_ignore_ascii_case(&rest);
    if !interfaces.iter().any(is_known) {
        interfaces.push(Interface {
            class,
            rest,
            is_on: false,
        });
    }
    let units = wide(&name);
    match unsafe { give(&units) } {
        Ok(buffer) => {
            let size = units.len() as u16 * 2;
            let name = UnicodeString {
                length: size - 2,
                maximum_length: size,
                buffer: buffer as *mut u16,
            };
            unsafe { *target = name };
            Status::SUCCESS
        }
        Err(error) => error,
    }
}

/// `IoSetDeviceInterfaceState`.
pub unsafe extern "win64" fn set_interface(name: *const UnicodeString, is_on: u8) -> Status {
    let (name, is_on) = (unsafe { text(name) }, is_on != 0);
    let nodes = NODES.lock().clone();
    for node in nodes {
        let mut interfaces = node.interfaces.lock();
        let is_it = |one: &Interface| {
            let link = link_of(&node, &one.class);
            let after = name.get(link.len()..).unwrap_or_default();
            name.get(..link.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(&link))
                && after
                    .trim_start_matches('\\')
                    .eq_ignore_ascii_case(&one.rest)
        };
        let Some(at) = interfaces.iter().position(is_it) else {
            continue;
        };
        if interfaces[at].is_on == is_on {
            return match is_on {
                true => Status::OBJECT_NAME_EXISTS,
                false => Status::OBJECT_NAME_NOT_FOUND,
            };
        }
        // Several can share the name, with something different after it.
        let class = interfaces[at].class.clone();
        let count = |all: &[Interface]| {
            let same = all.iter().filter(|one| one.is_on && one.class == class);
            same.count()
        };
        let before = count(&interfaces);
        interfaces[at].is_on = is_on;
        let link = link_of(&node, &class);
        match (before, count(&interfaces)) {
            (0, _) => {
                if let Err(error) = io::link(&link, &node.name) {
                    interfaces[at].is_on = false;
                    return error;
                }
            }
            (_, 0) => io::unlink(&link),
            _ => {}
        }
        tell(&node, &interfaces);
        return Status::SUCCESS;
    }
    Status::OBJECT_NAME_NOT_FOUND
}

// Power.

type PowerDone = unsafe extern "win64" fn(*mut DeviceObject, u8, u64, u64, *mut IoStatusBlock);

struct PowerRequest {
    device: u64,
    minor: u8,
    state: u64,
    done: Option<PowerDone>,
    context: u64,
}

unsafe extern "win64" fn power_done(_: *mut DeviceObject, irp: *mut Irp, context: u64) -> Status {
    unsafe {
        let request = Box::from_raw(context as *mut PowerRequest);
        if let Some(done) = request.done {
            let device = request.device as *mut DeviceObject;
            let outcome = &raw mut (*irp).io_status;
            done(
                device,
                request.minor,
                request.state,
                request.context,
                outcome,
            );
        }
        io::free_irp(irp);
    }
    // It no longer exists.
    Status::MORE_PROCESSING_REQUIRED
}

/// `PoRequestPowerIrp`: only of the state of the device.
pub unsafe extern "win64" fn request_power(
    device: *mut DeviceObject,
    minor: u8,
    state: u64,
    done: Option<PowerDone>,
    context: u64,
    result: *mut *mut Irp,
) -> Status {
    // Waiting for the device to wake the computer up: it does not sleep.
    if !matches!(minor, power::SET | power::QUERY) {
        return Status::NOT_SUPPORTED;
    }
    unsafe {
        let top = io::attached_device(device);
        let irp = io::allocate_irp((*top).stack_size, 0);
        if irp.is_null() {
            return Status::INSUFFICIENT_RESOURCES;
        }
        // It is a number of 32 bits.
        let state = state & u64::from(u32::MAX);
        let request = Box::into_raw(Box::new(PowerRequest {
            device: device as u64,
            minor,
            state,
            done,
            context,
        }));
        (*irp).io_status.status = Status::NOT_SUPPORTED;
        (*irp).thread = dispatcher::processor_thread();
        let stack = (*irp).stack.sub(1);
        ((*stack).major, (*stack).minor) = (major::POWER, minor);
        (*stack).parameters = [0, power::OF_DEVICE, state, 0];
        io::set_completion_routine(top, irp, Some(power_done), request as u64, 1, 1, 1);
        if !result.is_null() {
            *result = irp;
        }
        io::call_driver(top, irp);
    }
    Status::PENDING
}

/// `PoSetPowerState`: what it was before. Nobody notes it down.
pub extern "win64" fn set_power_state(_device: *mut DeviceObject, kind: u32, state: u64) -> u64 {
    const WORKING: u64 = 1;
    match kind {
        1 => WORKING,
        _ => state,
    }
}
