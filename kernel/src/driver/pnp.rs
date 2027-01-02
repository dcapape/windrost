//! The devices of the computer that the drivers of Windows take charge of. For them, the kernel is the
//! driver of the PCI bus, and that of the USB hubs: it gives each one a device object that they attach
//! to, with `AddDevice`, and answers what they ask it. Which driver is for which device, `setupapi` decides, and it is in the
//! registry (`usuario/kernel32/src/devices/install.rs`): here it is only told.

use super::io;
use super::layout::{DeviceObject, DriverObject, IoStatusBlock, Irp, StackLocation, major, text};
use super::messages::Messages;
use super::{dispatcher, enter, interrupts, memory, objects, registry, threads, usb, wide, with};
use crate::arch::pci::Device as Pci;
use crate::sync::{Mutex, SpinLock};
use crate::usb::{self as ports, Port};
use crate::{inventory, println};
use ::usb::Place as UsbPlace;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{Device, Id, Region, function, kind, put_text, state};
use comun::driver::Place;
use comun::nt::{Status, UnicodeString};
use core::ptr::{null_mut, slice_from_raw_parts};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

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
    pub const TEXT: u8 = 0x0C;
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
/// `PNPBus`.
const USB_BUS: u32 = 15;

/// A name by which programs open the device.
struct Interface {
    class: String,
    /// What goes after it, which the driver sees as the name of the file.
    rest: String,
    is_on: bool,
}

/// What it is.
enum Hardware {
    Pci(Pci),
    Usb(Arc<Port>),
    Child(Box<Child>),
}

/// One that the driver of another device has found in it: that one is its bus, and its object is of that
/// driver.
struct Child {
    /// The object of the bus for the device that it is in.
    parent: u64,
    /// `PNP_BUS_INFORMATION`, if the driver says it.
    bus: Option<[u32; 6]>,
    /// In its bus.
    address: u32,
    /// As the programs are told: what it is called, and where it is.
    about: Device,
    state: AtomicU32,
}

impl Hardware {
    /// Nothing, if it is not installed or stopped on its own.
    fn place(&self) -> Option<Place> {
        match self {
            Self::Pci(pci) => Some(Place::Pci(pci.number())),
            Self::Usb(port) => Some(port.place),
            Self::Child(_) => None,
        }
    }

    fn pci(&self) -> Option<Pci> {
        match self {
            Self::Pci(pci) => Some(*pci),
            Self::Usb(_) | Self::Child(_) => None,
        }
    }

    /// What it is called in the messages.
    fn name(&self) -> String {
        match self {
            Self::Pci(pci) => format!("{}", pci.place()),
            Self::Usb(port) => {
                let (vendor, product) = (port.device.vendor, port.device.product);
                format!("USB {vendor:04x}:{product:04x}")
            }
            Self::Child(child) => format!("{}", Id(&child.about)),
        }
    }

    /// The number of the bus, and where it is in it, as Windows gives them.
    fn numbers(&self) -> [u32; 2] {
        match self {
            Self::Pci(pci) => {
                let number = pci.number();
                [number >> 8, (number >> 3 & 0x1F) << 16 | number & 7]
            }
            Self::Usb(port) => {
                let place = usb_place(port.device.place);
                // The port of its hub.
                let own = place.hub().map_or(place.port, |(_, port)| port);
                [0, own.into()]
            }
            Self::Child(child) => [child.bus.map_or(0, |bus| bus[5]), child.address],
        }
    }
}

fn usb_place(number: u32) -> UsbPlace {
    UsbPlace {
        port: number as u8,
        route: number >> u8::BITS,
        translator: None,
    }
}

/// A device and its driver.
struct Node {
    hardware: Hardware,
    /// Of those of USB, each one has its own: another one may take its place while it leaves.
    number: u32,
    /// It has been unplugged, and its driver knows.
    is_gone: AtomicBool,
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
    node(object)?.hardware.pci()
}

/// The USB device of one of the objects of the bus.
pub fn port(object: *mut DeviceObject) -> Option<Arc<Port>> {
    match &node(object)?.hardware {
        Hardware::Usb(port) => Some(port.clone()),
        Hardware::Pci(_) | Hardware::Child(_) => None,
    }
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
            None => self
                .hardware
                .pci()
                .filter(|_| self.vector.is_some())
                .map(Source::Line),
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
fn resource_list(pci: Pci, resources: &[Resource]) -> Vec<u32> {
    const VERSION: u32 = 1 | 1 << 16;
    let bus = pci.number() >> 8;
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
pub fn start(service: &str, id: &str, key: &str, place: Place) -> Result {
    let _changing = CHANGING.lock();
    let name = service.rsplit('\\').next().unwrap_or(service);
    let place = match place {
        Place::Pci(place) => place,
        place => return start_usb(service, id, key, place),
    };
    let device = inventory::find(place).ok_or(Status::NO_SUCH_DEVICE)?;
    let pci = Pci::at(place).ok_or(Status::NO_SUCH_DEVICE)?;
    // The one that has it, or one of the kernel, does not let go of it.
    let is_own = device.state != state::UNKNOWN && device.functions & function::FOREIGN == 0;
    if is_own || at(Place::Pci(place)).is_some() {
        return Err(Status::DEVICE_BUSY);
    }
    let result = start_new(service, id, key, Hardware::Pci(pci), &device);
    match result {
        Ok(()) => {
            let has_messages = at(Place::Pci(place)).is_some_and(|node| node.messages.is_some());
            inventory::attach_foreign(pci, name, has_messages);
        }
        Err(error) => {
            say_failed(&Hardware::Pci(pci), name, error);
            inventory::fail_foreign(pci, name);
        }
    }
    result
}

fn say_failed(hardware: &Hardware, name: &str, error: Status) {
    println!(
        "Dispositivo {}: {name} no lo arranca, error {:#x}.",
        hardware.name(),
        error.0
    );
}

/// The one that is in a place now.
fn at(place: Place) -> Option<Arc<Node>> {
    find(|node| node.hardware.place() == Some(place) && !node.is_gone.load(SeqCst))
}

fn start_usb(service: &str, id: &str, key: &str, place: Place) -> Result {
    let name = service.rsplit('\\').next().unwrap_or(service);
    if name.eq_ignore_ascii_case(comun::driver::WINUSB) {
        ports::offer(place, key)?;
        ports::note(place, comun::driver::WINUSB, state::WORKS);
        return Ok(());
    }
    // Nobody else has it, or it fails.
    let port = ports::take(place)?;
    let device = port.device;
    let result = start_new(service, id, key, Hardware::Usb(port.clone()), &device);
    let state = match result {
        Ok(()) => state::WORKS,
        Err(error) => {
            say_failed(&Hardware::Usb(port.clone()), name, error);
            ports::leave(&port);
            state::FAILED
        }
    };
    // If it has been unplugged meanwhile, there may be another one there.
    if !port.is_over() || result.is_err() {
        ports::note(place, name, state);
    }
    result
}

fn start_new(service: &str, id: &str, key: &str, hardware: Hardware, device: &Device) -> Result {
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
    let result = add(driver, id, key, hardware, device);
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

fn add(
    driver: *mut DriverObject,
    id: &str,
    key: &str,
    hardware: Hardware,
    device: &Device,
) -> Result {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    const AUTOMATIC_NAME: u32 = 0x80;
    const UNKNOWN: u32 = 0x22;
    // SAFETY: it is loaded, and it does not end while `CHANGING` is held.
    let add_device = unsafe { (*(*driver).extension).add_device };
    // It is not one of devices.
    let add_device = add_device.ok_or(Status::INVALID_DEVICE_REQUEST)?;
    let pci = hardware.pci();
    let messages = pci.and_then(|pci| Messages::choose(pci, &enum_key(id)));
    let messages = messages.map(Arc::new);
    let vector = pci
        .and_then(|pci| pci.line())
        .filter(|_| messages.is_none());
    let vector = vector.map(interrupts::vector_of);
    let (number, name) = match pci {
        Some(pci) => (
            pci.number(),
            format!(r"\Device\NTPNP_PCI{:04x}", pci.number()),
        ),
        None => {
            let number = NEXT.fetch_add(1, SeqCst);
            (number, format!(r"\Device\USBPDO-{number}"))
        }
    };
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
    let resources = match pci {
        Some(_) => resources_of(device, vector, messages.as_deref()),
        None => [Vec::new(), Vec::new()],
    };
    let node = Arc::new(Node {
        hardware,
        number,
        is_gone: AtomicBool::new(false),
        id: id.into(),
        key: key.into(),
        driver: driver as u64,
        object: object as u64,
        name,
        resources,
        vector,
        messages,
        interfaces: Mutex::new(Vec::new()),
    });
    NODES.lock().push(node.clone());
    if let Some(pci) = pci {
        pci.wake();
    }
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
    // Those of USB have none, and are told so.
    let lists = [0, 1].map(|which| Some(resource_list(pci?, &node.resources[which])));
    let address = |list: &Option<Vec<u32>>| list.as_ref().map_or(0, |list| list.as_ptr() as u64);
    let [raw, translated] = [address(&lists[0]), address(&lists[1])];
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
    look_inside(&node);
    Ok(())
}

/// Asks the ones that are on top of it.
fn ask(node: &Node, minor: u8, parameters: [u64; 4]) -> Result<u64> {
    ask_object(node.object as *mut DeviceObject, minor, parameters)
}

fn ask_object(object: *mut DeviceObject, minor: u8, parameters: [u64; 4]) -> Result<u64> {
    // SAFETY: it lasts until `forget`, or until its bus says that it is not there.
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
    match &node.hardware {
        Hardware::Pci(pci) => pci.disable(),
        Hardware::Usb(port) if port.is_over() => {}
        Hardware::Usb(port) => ports::leave(port),
        Hardware::Child(_) => {}
    }
    close_interfaces(node);
    NODES.lock().retain(|other| !Arc::ptr_eq(other, node));
    if let Hardware::Child(_) = node.hardware {
        // Its bus deletes it.
        return;
    }
    // SAFETY: it was made in `add`. If something still has it, it goes away when it lets go.
    unsafe { io::delete_device(node.object as *mut DeviceObject) };
}

/// Programs can no longer open it.
fn close_interfaces(node: &Node) {
    let on = core::mem::take(&mut *node.interfaces.lock());
    for one in on.iter().filter(|one| one.is_on) {
        io::unlink(&link_of(node, &one.class));
    }
    inventory::set_plugged(inventory_key(node), Vec::new());
}

/// A USB device has been unplugged. Its driver is told from another thread: it may wait for what it had
/// halfway.
pub fn unplugged(port: Arc<Port>) {
    threads::GONE.push(Box::new(move || {
        let _changing = CHANGING.lock();
        let is_it = |node: &Node| match &node.hardware {
            Hardware::Usb(own) => Arc::ptr_eq(own, &port),
            Hardware::Pci(_) | Hardware::Child(_) => false,
        };
        let Some(node) = find(is_it) else {
            return;
        };
        node.is_gone.store(true, SeqCst);
        children(&node).iter().for_each(lose);
        _ = ask(&node, minor::SURPRISE, [0; 4]);
        close_interfaces(&node);
        take_away(&node);
    }));
}

/// Its driver says afterwards that it cannot do anything with it.
pub fn fail(object: *mut DeviceObject) {
    let Some(node) = node(object) else {
        return;
    };
    // Whoever has started it may not have said yet that it works.
    threads::GONE.push(Box::new(move || {
        let _changing = CHANGING.lock();
        if node.is_gone.load(SeqCst)
            || find(|other| core::ptr::eq(other, &raw const *node)).is_none()
        {
            return;
        }
        let service = with(node.driver as *mut DriverObject, |loaded| {
            loaded.key.clone()
        });
        let service = service.unwrap_or_default();
        let name = service.rsplit('\\').next().unwrap_or_default();
        match &node.hardware {
            Hardware::Pci(pci) => inventory::fail_foreign(*pci, name),
            Hardware::Usb(port) => ports::note(port.place, name, state::FAILED),
            Hardware::Child(_) => {}
        }
    }));
}

/// The last step, for when nobody has it open any more. With `CHANGING` held.
fn take_away(node: &Arc<Node>) {
    // SAFETY: it lasts until `forget`.
    if unsafe { io::is_open(node.object as *mut DeviceObject) } || !children(node).is_empty() {
        return;
    }
    _ = ask(node, minor::REMOVE, [0; 4]);
    let driver = node.driver as *mut DriverObject;
    forget(node);
    if let Some(service) = with(driver, |loaded| loaded.key.clone()) {
        leave(driver, &service);
    }
}

/// A file has been closed: it may be the last one of something that is no longer there.
pub fn file_closed() {
    let is_gone = |node: &Node| node.is_gone.load(SeqCst);
    if find(is_gone).is_none() {
        return;
    }
    threads::GONE.push(Box::new(move || {
        let _changing = CHANGING.lock();
        let nodes = NODES.lock().clone();
        // Those that are in another one, before it.
        nodes
            .iter()
            .rev()
            .filter(|node| is_gone(node))
            .for_each(take_away);
    }));
}

/// Takes away from their drivers what there is in a place of a USB controller and behind it, or
/// everything that it has. If one does not want, it stops there.
pub fn stop_plugged(controller: u32, number: Option<u32>) -> Result {
    let hub = number.map(usb_place);
    let nodes = NODES.lock().clone();
    for node in nodes {
        let Some(place @ Place::Usb(own, number, _)) = node.hardware.place() else {
            continue;
        };
        let own_place = usb_place(number);
        let is_there = hub.is_none_or(|hub| own_place.is_same(&hub) || own_place.is_behind(&hub));
        if own == controller && is_there && !node.is_gone.load(SeqCst) {
            match stop(place) {
                // It has just been unplugged.
                Ok(()) | Err(Status::NO_SUCH_DEVICE) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

/// Takes a device away from its driver, which ends if it was the last one.
pub fn stop(place: Place) -> Result {
    let _changing = CHANGING.lock();
    let Some(node) = at(place) else {
        return ports::withdraw(place);
    };
    // First those that are in it.
    let mut all = children(&node);
    all.push(node.clone());
    // SAFETY: it lasts until `forget`.
    let is_open = |one: &Arc<Node>| unsafe { io::is_open(one.object as *mut DeviceObject) };
    if all.iter().any(is_open) {
        return Err(Status::DEVICE_BUSY);
    }
    for (at, one) in all.iter().enumerate() {
        if let Err(error) = ask(one, minor::QUERY_REMOVE, [0; 4]) {
            for asked in &all[..=at] {
                _ = ask(asked, minor::CANCEL_REMOVE, [0; 4]);
            }
            return Err(error);
        }
    }
    all.pop();
    for child in &all {
        _ = ask(child, minor::REMOVE, [0; 4]);
        forget(child);
    }
    ask(&node, minor::REMOVE, [0; 4])?;
    let driver = node.driver as *mut DriverObject;
    forget(&node);
    if let Some(pci) = node.hardware.pci() {
        inventory::detach(pci);
    }
    let service = with(driver, |loaded| loaded.key.clone());
    if let Some(service) = service {
        leave(driver, &service);
    }
    Ok(())
}

// Those that the drivers find: theirs is the bus.

/// Those that there are in a device.
fn children(node: &Node) -> Vec<Arc<Node>> {
    let is_in = |one: &&Arc<Node>| match &one.hardware {
        Hardware::Child(child) => child.parent == node.object,
        _ => false,
    };
    NODES.lock().iter().filter(is_in).cloned().collect()
}

/// `IoInvalidateDeviceRelations`: what there is in a device has changed. It can be called from anywhere.
pub extern "win64" fn invalidate_relations(object: *mut DeviceObject, kind: u32) {
    /// `BusRelations`. The others are not kept here.
    const OF_BUS: u32 = 0;
    if kind != OF_BUS {
        return;
    }
    let object = object as u64;
    threads::GONE.push(Box::new(move || {
        let _changing = CHANGING.lock();
        if let Some(node) = node(object as *mut DeviceObject)
            && !node.is_gone.load(SeqCst)
        {
            look_inside(&node);
        }
    }));
}

type Reported = unsafe extern "win64" fn(u64);

/// `IoReportTargetDeviceChangeAsynchronous`: something of its own has happened to a device. Nobody can ask to
/// be told, so there is only whoever reports it to tell that it has been done.
pub unsafe extern "win64" fn report_change(
    object: *mut DeviceObject,
    change: *const u8,
    done: Option<Reported>,
    context: u64,
) -> Status {
    if node(object).is_none() || change.is_null() {
        return Status::INVALID_DEVICE_REQUEST;
    }
    if let Some(done) = done {
        // SAFETY: it is the function of the driver, which is still loaded.
        threads::WORK.push(Box::new(move || enter(|| unsafe { done(context) })));
    }
    Status::SUCCESS
}

/// Asks the driver of a device what there is in it, and takes charge of what is new and of what is no
/// longer there. With `CHANGING` held.
fn look_inside(node: &Arc<Node>) {
    // Most of them have nothing, and do not even answer.
    let Ok(list @ 1..) = ask(node, minor::RELATIONS, [0; 4]) else {
        return;
    };
    // SAFETY: it is a `DEVICE_RELATIONS`, which is freed by whoever asks.
    let found: Vec<u64> = unsafe {
        let list = list as *mut u64;
        let count = list.cast::<u32>().read() as usize;
        let found = (1..=count).map(|at| list.add(at).read()).collect();
        memory::free(list.cast());
        found
    };
    let known = children(node);
    for child in &known {
        if !found.contains(&child.object) && !child.is_gone.load(SeqCst) {
            lose(child);
        }
    }
    for &object in &found {
        if !known.iter().any(|one| one.object == object)
            && let Err(error) = meet(node, object as *mut DeviceObject)
        {
            let name = node.hardware.name();
            println!(
                "Dispositivo {name}: lo que tiene dentro no se puede usar, error {:#x}.",
                error.0
            );
        }
        // SAFETY: the driver gives them with a reference.
        unsafe { objects::dereference(object) };
    }
}

/// One is no longer there.
fn lose(child: &Arc<Node>) {
    child.is_gone.store(true, SeqCst);
    _ = ask(child, minor::SURPRISE, [0; 4]);
    close_interfaces(child);
    take_away(child);
}

/// Some texts that a driver has given, up to an empty one if there are `several`.
unsafe fn taken(address: u64, several: bool) -> Vec<u16> {
    /// A driver that forgets the null does not take all of the memory.
    const MOST: usize = 4096;
    let mut units: Vec<u16> = Vec::new();
    let from = address as *mut u16;
    if from.is_null() {
        return units;
    }
    unsafe {
        while units.len() < MOST {
            let unit = from.add(units.len()).read();
            let is_end = unit == 0 && (!several || units.last().is_none_or(|&last| last == 0));
            units.push(unit);
            if is_end {
                break;
            }
        }
        memory::free(from.cast());
    }
    units
}

/// There is a new one: it is given its name and, if its bus can drive it, it starts. With `CHANGING` held.
fn meet(parent: &Arc<Node>, object: *mut DeviceObject) -> Result {
    const ENGLISH: u64 = 0x409;
    const DEVICE: u64 = 0;
    const HARDWARE: u64 = 1;
    const COMPATIBLE: u64 = 2;
    const INSTANCE: u64 = 3;
    // Of its capabilities.
    const UNIQUE: u32 = 1 << 6;
    const RAW: u32 = 1 << 8;
    let ask = |minor: u8, parameters: [u64; 2]| {
        ask_object(object, minor, [parameters[0], parameters[1], 0, 0])
    };
    let text = |minor: u8, parameters: [u64; 2], several: bool| {
        // SAFETY: what it answers is that.
        ask(minor, parameters).map(|found| unsafe { taken(found, several) })
    };
    let one = |units: Vec<u16>| {
        let units = units.strip_suffix(&[0]).unwrap_or(&units);
        String::from_utf16_lossy(units)
    };
    let device = one(text(minor::ID, [DEVICE, 0], false)?);
    let instance = one(text(minor::ID, [INSTANCE, 0], false)?);
    let is_right = |text: &str| !text.contains(|c: char| c <= ' ' || matches!(c, ',' | '\u{7F}'..));
    if device.split('\\').count() != 2 || !is_right(&device) || !is_right(&instance) {
        return Err(Status::INVALID_PARAMETER);
    }
    // The size, and the version.
    let mut able = [0u32; 16];
    able[0] = 64 | 1 << 16;
    // Neither its address nor its number are known.
    (able[2], able[3]) = (u32::MAX, u32::MAX);
    ask(minor::CAPABILITIES, [able.as_mut_ptr() as u64, 0])?;
    let bus = ask(minor::BUS, [0; 2]).ok().filter(|&found| found != 0);
    let bus = bus.map(|found| {
        let found = found as *mut [u32; 6];
        // SAFETY: it is a `PNP_BUS_INFORMATION`, which is freed by whoever asks.
        unsafe {
            let own = found.read();
            memory::free(found.cast());
            own
        }
    });
    // Without a name for the whole computer, it has one that depends on where it is.
    let instance = match able[1] & UNIQUE {
        0 => {
            let start = 0x811C_9DC5_u32;
            let mix = |now: u32, byte: u8| (now ^ u32::from(byte)).wrapping_mul(0x0100_0193);
            format!("7&{:x}&0&{instance}", parent.id.bytes().fold(start, mix))
        }
        _ => instance,
    };
    let mut about = Device {
        kind: kind::CHILD,
        ..Device::EMPTY
    };
    match parent.hardware.place() {
        Some(Place::Pci(place)) => about.controller = place,
        Some(Place::Usb(controller, place, interface)) => {
            (about.controller, about.place, about.reserved) = (controller, place, 1);
            about.line = interface.map_or(comun::device::NONE, u32::from);
        }
        // Another driver would have to be on top of this one.
        None => return Err(Status::NOT_SUPPORTED),
    }
    put_text(&mut about.name, &device);
    put_text(&mut about.serial, &instance);
    let id = format!(r"{device}\{instance}");
    if format!("{}", Id(&about)) != id {
        return Err(Status::NAME_TOO_LONG);
    }
    if find(|node| node.id.eq_ignore_ascii_case(&id)).is_some() {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, SeqCst);
    about.behind = number;
    // What the programs are told of it is in the registry.
    let key = enum_key(&id);
    for (name, kind, found) in [
        (
            "DeviceDesc",
            registry::SZ,
            text(minor::TEXT, [0, ENGLISH], false),
        ),
        (
            "LocationInformation",
            registry::SZ,
            text(minor::TEXT, [1, ENGLISH], false),
        ),
        (
            "HardwareID",
            registry::MULTI_SZ,
            text(minor::ID, [HARDWARE, 0], true),
        ),
        (
            "CompatibleIDs",
            registry::MULTI_SZ,
            text(minor::ID, [COMPATIBLE, 0], true),
        ),
    ] {
        if let Ok(units) = found
            && units.len() > 1
        {
            let data: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
            registry::set(&key, name, kind, &data)?;
        }
    }
    let node = Arc::new(Node {
        hardware: Hardware::Child(Box::new(Child {
            parent: parent.object,
            bus,
            address: able[2],
            about,
            state: AtomicU32::new(state::UNKNOWN),
        })),
        number,
        is_gone: AtomicBool::new(false),
        id,
        key: String::new(),
        driver: parent.driver,
        object: object as u64,
        name: io::name_of(object).unwrap_or_default(),
        resources: [Vec::new(), Vec::new()],
        vector: None,
        messages: None,
        interfaces: Mutex::new(Vec::new()),
    });
    NODES.lock().push(node.clone());
    if able[1] & RAW != 0 {
        // Without any other driver: its bus drives it.
        let started = ask(minor::START, [0; 2]);
        let state = match started {
            Ok(_) => state::WORKS,
            Err(error) => {
                say_failed(&node.hardware, "su bus", error);
                _ = ask(minor::REMOVE, [0; 2]);
                state::FAILED
            }
        };
        if let Hardware::Child(child) = &node.hardware {
            child.state.store(state, SeqCst);
        }
    }
    tell(&node, &node.interfaces.lock());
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
            println!(
                "Dispositivo {}: no contesta al apagar.",
                node.hardware.name()
            );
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
            (major::INTERNAL_DEVICE_CONTROL, Some(node)) => match &node.hardware {
                // It ends by itself.
                Hardware::Usb(port) => return usb::dispatch(port, irp),
                Hardware::Pci(_) | Hardware::Child(_) => Some(Err(Status::INVALID_DEVICE_REQUEST)),
            },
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
            if let Some(pci) = node.hardware.pci() {
                pci.enable();
                if has_ports {
                    pci.enable_ports();
                }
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
            let [size, version] = [two as u16, (two >> 16) as u16];
            let which = *(one as *const [u8; 16]);
            if let Hardware::Usb(port) = &node.hardware {
                let target = three as *mut usb::Functions;
                if !usb::give(port, object, which, [size, version], target) {
                    return None;
                }
                return Some(Ok(outcome.information));
            }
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
            let pci = node.hardware.pci()?;
            // Only that of the device: there is no other.
            if one as u32 != 0 {
                return Some(Err(Status::INVALID_PARAMETER));
            }
            let count = unsafe { configure(pci, two as *mut u8, three as u32, size, is_write) };
            Ok(count.into())
        }
        minor::ID => {
            let text = id_of(node, one as u32)?;
            unsafe { give(&text) }
        }
        minor::BUS => {
            let mut data = [0u32; 6];
            let (guid, bus) = bus_of(node)?;
            let guid = guid.as_chunks::<4>().0;
            for (to, from) in data.iter_mut().zip(guid) {
                *to = u32::from_le_bytes(*from);
            }
            (data[4], data[5]) = (bus, node.hardware.numbers()[0]);
            unsafe { give(&data) }
        }
        _ => return None,
    })
}

/// `GUID_BUS_TYPE_PCI`, as it is in memory.
const BUS_TYPE: [u8; 16] = [
    0xB0, 0xDF, 0xEB, 0xC8, 0x10, 0xB5, 0xD0, 0x11, 0x80, 0xE5, 0x00, 0xA0, 0xC9, 0x25, 0x42, 0xE3,
];

/// `GUID_BUS_TYPE_USB`.
const USB_TYPE: [u8; 16] = [
    0xBC, 0xEB, 0x7D, 0x9D, 0x5D, 0xC8, 0xD1, 0x11, 0x9E, 0xB4, 0x00, 0x60, 0x08, 0xC3, 0xA1, 0x9A,
];

/// Of what kind it is, in both ways of saying it.
fn bus_of(node: &Node) -> Option<([u8; 16], u32)> {
    match &node.hardware {
        Hardware::Pci(_) => Some((BUS_TYPE, PCI_BUS)),
        Hardware::Usb(_) => Some((USB_TYPE, USB_BUS)),
        Hardware::Child(child) => {
            let bus = child.bus?;
            let mut guid = [0; 16];
            for (to, from) in guid.as_chunks_mut::<4>().0.iter_mut().zip(bus) {
                *to = from.to_le_bytes();
            }
            Some((guid, bus[4]))
        }
    }
}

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
    /// It can be unplugged at any moment, and it may have a name of its own.
    const REMOVABLE: u32 = 1 << 4;
    const UNIQUE: u32 = 1 << 6;
    const SURPRISE_IS_FINE: u32 = 1 << 9;
    unsafe {
        target.add(2).write(node.hardware.numbers()[1]);
        if let Hardware::Usb(port) = &node.hardware {
            let unique = if port.device.serial[0] != 0 {
                UNIQUE
            } else {
                0
            };
            let bits = REMOVABLE | SURPRISE_IS_FINE | unique;
            target.add(1).write(target.add(1).read() | bits);
        }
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

pub extern "win64" fn nothing(_context: u64) {}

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
    const NAME: u32 = 11;
    let of_text =
        |text: &str| -> Vec<u8> { wide(text).iter().flat_map(|c| c.to_le_bytes()).collect() };
    let give = |data: Vec<u8>| unsafe {
        *needed = data.len() as u32;
        if (size as usize) < data.len() {
            return Status::BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        Status::SUCCESS
    };
    let Some(node) = node(object) else {
        // A bus asks for the name of what it has found before anyone else knows it.
        return match io::name_of(object).filter(|_| which == NAME) {
            Some(name) => give(of_text(&name)),
            None => Status::INVALID_DEVICE_REQUEST,
        };
    };
    let [bus, place] = node.hardware.numbers();
    let of_bus = bus_of(&node);
    let of_list = |which: usize| {
        let list = resource_list(node.hardware.pci()?, &node.resources[which]);
        Some(list.iter().flat_map(|one| one.to_le_bytes()).collect())
    };
    let kept = |name: &str| Ok(registry::raw(&enum_key(&node.id), name)?.map(|(_, data)| data));
    let found: Result<Option<Vec<u8>>> = match which {
        0 => kept("DeviceDesc"),
        1 => kept("HardwareID"),
        2 => kept("CompatibleIDs"),
        3 | 21 => Ok(of_list(0)),
        4 => Ok(of_list(1)),
        5 => kept("Class"),
        6 => kept("ClassGUID"),
        7 => kept("Driver"),
        8 => kept("Mfg"),
        9 => kept("FriendlyName"),
        10 => kept("LocationInformation"),
        NAME => Ok(Some(of_text(&node.name))),
        12 => Ok(of_bus.map(|one| one.0.to_vec())),
        13 => Ok(of_bus.map(|one| one.1.to_le_bytes().to_vec())),
        14 => Ok(Some(bus.to_le_bytes().to_vec())),
        15 => Ok(Some(of_text(
            node.id.split('\\').next().unwrap_or_default(),
        ))),
        16 => Ok(Some(place.to_le_bytes().to_vec())),
        // It is installed.
        18 => Ok(Some(alloc::vec![0; 4])),
        _ => Err(Status::INVALID_PARAMETER),
    };
    match found {
        Ok(Some(data)) => give(data),
        Ok(None) => Status::OBJECT_NAME_NOT_FOUND,
        Err(error) => error,
    }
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
        OF_DRIVER if node.key.is_empty() => return Status::OBJECT_NAME_NOT_FOUND,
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
    const OF_USB: u32 = 1 << 30;
    const OF_CHILDREN: u32 = 1 << 29;
    match node.hardware {
        Hardware::Pci(_) => OF_DRIVERS | node.number,
        Hardware::Usb(_) => OF_DRIVERS | OF_USB | node.number,
        Hardware::Child(_) => OF_DRIVERS | OF_CHILDREN | node.number,
    }
}

/// Tells the programs which ones there are.
fn tell(node: &Node, interfaces: &[Interface]) {
    let on = interfaces.iter().filter(|one| one.is_on);
    let all = on.map(|one| {
        let mut device = Device {
            kind: kind::INTERFACE,
            state: state::WORKS,
            controller: node.number,
            ..Device::EMPTY
        };
        match node.hardware.place() {
            Some(Place::Pci(_)) => {}
            Some(Place::Usb(controller, place, interface)) => {
                (device.controller, device.place, device.reserved) = (controller, place, 1);
                device.line = interface.map_or(comun::device::NONE, u32::from);
            }
            None => device.reserved = 2,
        }
        put_text(&mut device.name, &one.class);
        put_text(&mut device.serial, &one.rest);
        device
    });
    // Of those that another driver has found, also that they are there.
    let own = match &node.hardware {
        Hardware::Child(child) if !node.is_gone.load(SeqCst) => Some(Device {
            state: child.state.load(SeqCst),
            ..child.about
        }),
        _ => None,
    };
    inventory::set_plugged(inventory_key(node), own.into_iter().chain(all).collect());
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
    let Some(node) = node(object).filter(|node| !node.name.is_empty()) else {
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

/// `IoOpenDeviceInterfaceRegistryKey`.
pub unsafe extern "win64" fn open_interface_key(
    name: *const UnicodeString,
    _access: u32,
    target: *mut u64,
) -> Status {
    /// Where Windows has them.
    const CLASSES: &str = r"\Registry\Machine\SYSTEM\CurrentControlSet\Control\DeviceClasses";
    let name = unsafe { text(name) };
    let Some(rest) = name.strip_prefix(r"\??\") else {
        return Status::OBJECT_NAME_INVALID;
    };
    // The GUID is the last thing of the name, and what the driver has added goes after it.
    let (device, after) = rest.split_once('\\').unwrap_or((rest, ""));
    let Some((_, class)) = device.rsplit_once('#') else {
        return Status::OBJECT_NAME_INVALID;
    };
    let path = format!(r"{CLASSES}\{class}\##?#{device}\#{after}\Device Parameters");
    match registry::create(&path) {
        Ok(handle) => {
            unsafe { *target = handle };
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
