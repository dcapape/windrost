//! What is plugged into the USB ports, those of the computer and those of the hubs: keyboards, mice,
//! sticks, and Bluetooth and wifi adapters.

mod foreign;
mod hub;
mod mediatek;
mod memory;
mod offered;
mod radio;
mod steady;
mod storage;
pub mod tests;
mod wireless;
mod xhci;

use crate::arch::pci::{self, Device as Pci};
use crate::bluetooth;
use crate::driver::pnp;
use crate::driver::usb::status;
use crate::fs;
use crate::input;
use crate::inventory;
use crate::limine;
use crate::scheduler::{self, TICKS_PER_SECOND, WaitFor, ticks};
use crate::second::Second;
use crate::sync::Mutex;
use crate::{println, report};
use ::bluetooth::hid::{self, Input, Keyboard};
use ::usb::configuration::{self, Function};
use ::usb::{Place, Speed, msos};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{Device, function, kind, put_text, state};
use comun::driver::Place as Seat;
use comun::nt::Status;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use foreign::{Foreign, Wish};
use hub::{Hub, Way};
use offered::{About, Offered};
use radio::Radio;
use storage::Storage;
use wireless::Wireless;
use xhci::{Controller, Endpoint, Failure, Pipe};

pub use foreign::Port;

type Result<T = ()> = xhci::Result<T>;

/// Like that of the PS/2 keyboard, and above that of the programs: also the sound of the Bluetooth
/// ones goes through here.
const PRIORITY: u8 = 22;
/// With nothing plugged in, it is enough to look at the ports every now and then.
const CALM: u64 = TICKS_PER_SECOND / 4;

/// What a device is for.
enum Use {
    Keyboard {
        pipe: Pipe,
        keyboard: Keyboard,
        interface: u8,
        lights: u8,
    },
    Mouse(Pipe, u8),
    Radio(Radio),
    Storage(Storage),
    Wireless(Wireless),
    Hub(Hub),
    /// What programs use on their own.
    Offered(Offered),
    /// What a driver of Windows uses.
    Foreign(Foreign),
}

/// Of a driver of Windows: which one has taken charge of the device or of one of its functions, and how
/// it has gone.
struct Note {
    interface: Option<u8>,
    driver: [u8; 16],
    state: u32,
}

/// Everything that was plugged in at power-on has already been looked at.
static HAS_LOOKED: AtomicBool = AtomicBool::new(false);

const DRIVER: &str = "xhci";

/// The last of the stages of a device.
const USING: &str = "uso";

struct Plugged {
    place: Place,
    /// For the report: what it is, and what was being done with it if it fails.
    about: String,
    stage: &'static str,
    /// For the inventory: who it is and what it says of itself.
    device: Device,
    /// It got stuck when it was asked for its texts.
    is_mute: bool,
    slot: Option<u8>,
    speed: Option<Speed>,
    uses: Vec<Use>,
    /// It is only known who it is.
    is_disabled: bool,
    /// For the drivers of Windows.
    configuration: Vec<u8>,
    /// What there is in one with several interfaces that windrost does not use.
    functions: Vec<Function>,
    notes: Vec<Note>,
}

struct Bus {
    device: Pci,
    /// What is plugged in is not what the inventory says.
    has_news: bool,
    controller: Controller,
    plugged: Vec<Plugged>,
    /// The sticks that nobody takes care of yet, how many units each one has, and where it is.
    new: Vec<(u64, u8, [u32; 2])>,
    /// The same, with the wifi adapters.
    new_wireless: Vec<(u64, wireless::Known)>,
    /// What the drivers of Windows want that is not only about their device.
    wishes: Vec<(Place, Wish)>,
}

/// Looks for controllers and starts the thread that takes care of them and of the radio that there
/// may be on the serial port. Returns how many there are.
pub fn init(serial: Option<Second>) -> usize {
    let is_one = |device: &Pci| device.class() == xhci::CLASS;
    let found: Vec<Pci> = pci::devices().filter(is_one).collect();
    let count = found.len();
    if [tests::COMMAND, tests::HUBS_COMMAND].contains(&limine::command_line()) {
        return count;
    }
    let serial = serial.map(bluetooth::Port::new);
    if count > 0 || serial.is_some() {
        // Without memory for it, it is as if there were nothing.
        _ = scheduler::spawn("usb", PRIORITY, move || serve(found, serial));
    } else {
        HAS_LOOKED.store(true, Ordering::Relaxed);
    }
    count
}

/// What somebody wants of the thread.
#[derive(Clone)]
pub enum Switch {
    /// To use a controller or to let go of it, by its number on the PCI bus.
    Controller(u32, bool),
    /// To meet again, or to let go of it first, what is in a place of a controller: it is already noted
    /// down whether it is disabled.
    Device(u32, u32, bool),
    /// A driver of Windows takes charge of one that nobody uses: see `take`.
    Take(Seat),
    /// It leaves it.
    Leave(Arc<Port>),
    /// What the inventory says of it: its driver and how it is.
    Note(Seat, [u8; 16], u32),
    /// Programs can use one that nobody uses, as WinUSB does, and they find it by that GUID.
    Offer(Seat, String),
    /// They no longer can.
    Withdraw(Seat),
}

/// What `Switch::Take` has given.
static TAKEN: Mutex<Option<Arc<Port>>> = Mutex::new(None);

/// Gives a device, or one of its functions, to a driver of Windows.
pub fn take(seat: Seat) -> core::result::Result<Arc<Port>, Status> {
    switch(Switch::Take(seat))?;
    TAKEN.lock().take().ok_or(Status::NO_SUCH_DEVICE)
}

/// Takes it away from it.
pub fn leave(port: &Arc<Port>) {
    // Without the controller, there is nothing left of it.
    _ = switch(Switch::Leave(port.clone()));
}

/// Says in the inventory which driver has it, and how it is. It does not matter if it is not there.
pub fn note(seat: Seat, driver: &str, state: u32) {
    let mut one = Device::EMPTY;
    one.set_driver(driver);
    _ = switch(Switch::Note(seat, one.driver, state));
}

/// Leaves a device, or one of its functions, to the programs: what WinUSB does in Windows.
pub fn offer(seat: Seat, guid: &str) -> fs::Result {
    switch(Switch::Offer(seat, guid.into()))
}

/// Takes it away from them, if none has it open.
pub fn withdraw(seat: Seat) -> fs::Result {
    switch(Switch::Withdraw(seat))
}

static WANTED: Mutex<Option<Switch>> = Mutex::new(None);
static RESULT: Mutex<fs::Result> = Mutex::new(Ok(()));
/// How many have been attended to. Its address is also the wait key.
static ATTENDED: AtomicU64 = AtomicU64::new(0);
static IS_SERVING: AtomicBool = AtomicBool::new(false);

/// Does it, and waits for it.
pub fn switch(what: Switch) -> fs::Result {
    /// Only one at a time.
    static ASKING: Mutex<()> = Mutex::new(());
    let _asking = ASKING.lock();
    if !IS_SERVING.load(Ordering::SeqCst) {
        return Err(Status::NOT_SUPPORTED);
    }
    let seen = ATTENDED.load(Ordering::SeqCst);
    *WANTED.lock() = Some(what);
    offered::call();
    scheduler::block_while(ATTENDED.as_ptr() as usize, || {
        ATTENDED.load(Ordering::SeqCst) == seen
    });
    *RESULT.lock()
}

pub fn has_looked() -> bool {
    HAS_LOOKED.load(Ordering::Relaxed)
}

/// Starts a controller and, in the report, says how it has gone.
fn start(device: Pci, number: u64) -> Option<Controller> {
    let mut stage = "";
    if report::is_on() {
        println!("USB {number}: en {}, arrancando", device.place());
    }
    let result = Controller::start(device, number, &mut stage);
    match &result {
        Ok(_) => inventory::attach(device, DRIVER),
        Err(_) => inventory::fail(device, DRIVER),
    }
    if report::is_on() {
        match &result {
            Ok(controller) => println!("USB {number}: {} puertos", controller.port_count),
            Err(error) => println!("USB {number}: no arranca, falla en «{stage}»: {error:?}"),
        }
    }
    result.ok()
}

type Buses = Vec<Arc<Mutex<Bus>>>;

fn open((number, &device): (usize, &Pci)) -> Option<Arc<Mutex<Bus>>> {
    let controller = start(device, number as u64)?;
    Some(Arc::new(Mutex::new(Bus {
        device,
        has_news: false,
        controller,
        plugged: Vec::new(),
        new: Vec::new(),
        new_wireless: Vec::new(),
        wishes: Vec::new(),
    })))
}

/// Does what somebody wants. `found` are all the controllers that there are.
fn attend_switch(found: &[Pci], all: &mut Buses, what: Switch) -> fs::Result {
    let (own, is_on) = match &what {
        Switch::Controller(own, is_on) | Switch::Device(own, _, is_on) => (*own, *is_on),
        Switch::Take(Seat::Usb(own, ..))
        | Switch::Note(Seat::Usb(own, ..), ..)
        | Switch::Offer(Seat::Usb(own, ..), _)
        | Switch::Withdraw(Seat::Usb(own, ..)) => (*own, true),
        Switch::Leave(port) => match port.place {
            Seat::Usb(own, ..) => (own, true),
            Seat::Pci(_) => return Err(Status::NO_SUCH_DEVICE),
        },
        Switch::Take(_) | Switch::Note(..) | Switch::Offer(..) | Switch::Withdraw(_) => {
            return Err(Status::NO_SUCH_DEVICE);
        }
    };
    let at = all.iter().position(|bus| bus.lock().device.number() == own);
    let (at, place) = match (what, at) {
        (Switch::Controller(..), None) => {
            let mut each = found.iter().enumerate();
            let one = each.find(|(_, one)| is_on && one.number() == own);
            // If it does not start, its state says it.
            all.extend(one.and_then(open));
            return Ok(());
        }
        (Switch::Controller(..), Some(_)) if is_on => return Ok(()),
        (Switch::Controller(..), Some(at)) => (at, None),
        (Switch::Device(_, number, _), Some(at)) => {
            let bus = all[at].lock();
            let mut plugged = bus.plugged.iter().map(|one| (one.device.place, one.place));
            let found = plugged.find(|one| one.0 == number);
            (at, Some(found.ok_or(Status::NO_SUCH_DEVICE)?.1))
        }
        (_, None) => return Err(Status::NO_SUCH_DEVICE),
        (Switch::Take(seat), Some(at)) => {
            *TAKEN.lock() = Some(all[at].lock().take(seat)?);
            return Ok(());
        }
        (Switch::Leave(port), Some(at)) => {
            all[at].lock().leave(&port);
            return Ok(());
        }
        (Switch::Note(seat, driver, state), Some(at)) => {
            return all[at].lock().note(seat, driver, state);
        }
        (Switch::Offer(seat, guid), Some(at)) => return all[at].lock().offer(seat, guid),
        (Switch::Withdraw(seat), Some(at)) => return all[at].lock().withdraw(seat),
    };
    if !is_on {
        all[at].lock().can_leave(place.as_ref())?;
        let sticks = all[at].lock().sticks(place.as_ref());
        // Whoever reads or writes wants the bus.
        storage::let_go(&sticks)?;
    }
    if let Some(place) = place {
        let mut bus = all[at].lock();
        bus.remove(&place);
        bus.update(at, place, true, true);
        return Ok(());
    }
    let bus = all.remove(at);
    let mut bus = bus.lock();
    let device = bus.device;
    bus.controller.stop(device);
    for mut one in bus.plugged.drain(..) {
        one.leave(true);
    }
    inventory::set_plugged(own, Vec::new());
    Ok(())
}

fn serve(found: Vec<Pci>, mut serial: Option<bluetooth::Port>) {
    let each = found.iter().enumerate();
    let usable = each.filter(|(_, one)| inventory::is_usable(one));
    let mut all: Buses = usable.filter_map(open).collect();
    IS_SERVING.store(true, Ordering::SeqCst);
    // It is only a radio if it answers like one.
    if serial.as_mut().is_some_and(|port| !port.is_radio()) {
        serial = None;
    }
    if serial.is_some() {
        bluetooth::attach();
    }
    loop {
        let wanted = WANTED.lock().take();
        let result = wanted.map(|what| attend_switch(&found, &mut all, what));
        let mut is_busy = serial.is_some();
        if let Some(port) = &mut serial {
            port.serve();
        }
        for (number, shared) in all.iter().enumerate() {
            let mut bus = shared.lock();
            bus.controller.poll();
            if core::mem::take(&mut bus.controller.has_changes) {
                bus.look(number);
            }
            let mut at = 0;
            // One may take others with it.
            while at < bus.plugged.len() {
                is_busy |= bus.attend(at);
                at += 1;
            }
            bus.look_at_hubs(number);
            bus.grant(number);
            if core::mem::take(&mut bus.has_news) {
                let all = bus.plugged.iter().flat_map(Plugged::describe).collect();
                inventory::set_plugged(bus.device.number(), all);
            }
            let new = core::mem::take(&mut bus.new);
            let new_wireless = core::mem::take(&mut bus.new_wireless);
            drop(bus);
            for (id, units, place) in new {
                storage::start(shared, id, units, place);
            }
            for one in new_wireless {
                wireless::start(shared, one);
            }
        }
        HAS_LOOKED.store(true, Ordering::Relaxed);
        if let Some(result) = result {
            // The inventory already says how everything has been left.
            *RESULT.lock() = result;
            ATTENDED.fetch_add(1, Ordering::SeqCst);
            scheduler::wake(ATTENDED.as_ptr() as usize);
        }
        all.retain(|bus| {
            let mut bus = bus.lock();
            let is_alive = bus.controller.is_alive();
            if !is_alive {
                bus.plugged.iter_mut().for_each(|one| one.leave(false));
                inventory::fail(bus.device, DRIVER);
                inventory::set_plugged(bus.device.number(), Vec::new());
            }
            is_alive
        });
        let next = ticks() + if is_busy { 1 } else { CALM };
        let key = WaitFor::Key(offered::work_key());
        scheduler::block(key, Some(next), || ticks() < next && !offered::has_work());
        offered::take_work();
    }
}

fn now() -> u64 {
    ticks() * 1000 / TICKS_PER_SECOND
}

impl Plugged {
    fn hub(&mut self) -> Option<&mut Hub> {
        self.uses.iter_mut().find_map(|one| match one {
            Use::Hub(hub) => Some(hub),
            _ => None,
        })
    }

    /// What the inventory says of it, and of its parts.
    fn describe(&self) -> Vec<Device> {
        let mut device = self.device;
        if self.is_disabled {
            device.state = state::DISABLED;
            device.functions |= function::DISABLEABLE;
            return alloc::vec![device];
        }
        device.functions = self.uses.iter().fold(0, |all, one| {
            all | match one {
                Use::Keyboard { .. } => function::KEYBOARD,
                Use::Mouse(..) => function::MOUSE,
                Use::Radio(_) => function::BLUETOOTH,
                Use::Storage(_) => function::STORAGE,
                Use::Wireless(_) => function::WIFI,
                Use::Hub(_) => function::HUB,
                Use::Offered(_) => 0,
                Use::Foreign(_) => function::FOREIGN,
            }
        });
        let mut inside: Vec<Device> = self.functions.iter().map(|one| self.part(one)).collect();
        let whole = self.notes.iter().find(|one| one.interface.is_none());
        if let Some(note) = whole {
            // The others are part of what its driver does.
            inside.clear();
            (device.driver, device.functions) = (note.driver, function::FOREIGN);
        } else if !inside.is_empty() {
            device.functions &= !function::FOREIGN;
            device.functions |= function::COMPOSITE;
        }
        let parts = self.uses.iter().filter_map(|one| match one {
            Use::Offered(one) => Some(&one.parts),
            _ => None,
        });
        let parts: Vec<Device> = parts.flatten().copied().collect();
        device.state = match (self.slot, device.functions) {
            (None, _) => state::FAILED,
            _ if let Some(note) = whole => note.state,
            (_, 0) if parts.is_empty() => state::UNKNOWN,
            _ => state::WORKS,
        };
        // One that does not say who it is could not be told from another one.
        if (device.vendor, device.product) != (0, 0) {
            device.functions |= function::DISABLEABLE;
        }
        let mut all = alloc::vec![device];
        all.extend(parts);
        if self.slot.is_some() {
            all.extend(inside);
        }
        all
    }

    /// One of the functions that nobody else uses, for the inventory.
    fn part(&self, one: &Function) -> Device {
        let note = self
            .notes
            .iter()
            .find(|note| note.interface == Some(one.first));
        let [a, b, c] = one.class;
        Device {
            kind: kind::FUNCTION,
            line: one.first.into(),
            reserved: 1,
            class: u32::from_be_bytes([0, a, b, c]),
            state: note.map_or(state::UNKNOWN, |note| note.state),
            driver: note.map_or([0; 16], |note| note.driver),
            functions: note.map_or(0, |_| function::FOREIGN),
            ..self.device
        }
    }

    /// It is no longer used. If the controller has not let go of its memory, it is left as it is.
    fn leave(&mut self, is_free: bool) {
        for mut one in self.uses.drain(..) {
            match &mut one {
                Use::Keyboard { keyboard, .. } => {
                    let mut all = Vec::new();
                    keyboard.release(&mut all);
                    input::deliver(&all);
                }
                Use::Mouse(..) => input::deliver(&[Input::Mouse(0, 0, 0, 0)]),
                Use::Radio(radio) => radio.stop(),
                // Whoever uses it will see that it is no longer there.
                Use::Storage(_) | Use::Wireless(_) | Use::Hub(_) => {}
                Use::Offered(one) => one.stop(),
                Use::Foreign(one) => {
                    one.stop();
                    pnp::unplugged(one.port.clone());
                }
            }
            if !is_free {
                core::mem::forget(one);
            }
        }
    }
}

impl Bus {
    /// What is in a place and behind it, or everything.
    fn at(&self, place: Option<&Place>) -> impl Iterator<Item = &Plugged> {
        self.plugged.iter().filter(move |one| {
            place.is_none_or(|place| one.place.is_same(place) || one.place.is_behind(place))
        })
    }

    /// Whether it can be disabled now.
    fn can_leave(&self, place: Option<&Place>) -> fs::Result {
        for one in self.at(place).flat_map(|one| &one.uses) {
            match one {
                Use::Keyboard { .. } => return Err(Status::NOT_SUPPORTED),
                Use::Offered(one) if one.is_open() => return Err(Status::DEVICE_BUSY),
                // Its driver has to leave it before.
                Use::Foreign(_) => return Err(Status::DEVICE_BUSY),
                _ => {}
            }
        }
        Ok(())
    }

    fn sticks(&self, place: Option<&Place>) -> Vec<u64> {
        let uses = self.at(place).flat_map(|one| &one.uses);
        let sticks = uses.filter_map(|one| match one {
            Use::Storage(storage) => Some(storage.id),
            _ => None,
        });
        sticks.collect()
    }

    fn at_number(&mut self, number: u32) -> core::result::Result<&mut Plugged, Status> {
        let mut all = self.plugged.iter_mut();
        all.find(|one| one.device.place == number)
            .ok_or(Status::NO_SUCH_DEVICE)
    }

    /// Gives what nobody uses to a driver of Windows.
    fn take(&mut self, seat: Seat) -> core::result::Result<Arc<Port>, Status> {
        let Seat::Usb(_, number, interface) = seat else {
            return Err(Status::NO_SUCH_DEVICE);
        };
        let plugged = self.at_number(number)?;
        let (Some(slot), Some(speed), false) = (plugged.slot, plugged.speed, plugged.is_disabled)
        else {
            return Err(Status::NO_SUCH_DEVICE);
        };
        let is_taken = |one: &Use| match (one, interface) {
            (Use::Foreign(one), Some(_)) => one.port.is_whole() || one.port.place == seat,
            (Use::Offered(one), Some(_)) => one.seat == Some(seat) || one.is_given_whole(),
            // What windrost uses of it is not in the functions.
            (_, Some(_)) => false,
            (_, None) => true,
        };
        if plugged.uses.iter().any(is_taken) {
            return Err(Status::DEVICE_BUSY);
        }
        let mut device = plugged.device;
        let mut configuration = plugged.configuration.clone();
        if let Some(interface) = interface {
            let mut all = plugged.functions.iter();
            let one = all.find(|one| one.first == interface);
            let one = one.ok_or(Status::NO_SUCH_DEVICE)?;
            configuration = configuration::part(&configuration, one);
            device = plugged.part(one);
        }
        if configuration::size(&configuration).is_none() {
            return Err(Status::DEVICE_DATA_ERROR);
        }
        let new = Foreign::new(slot, seat, device, configuration, speed);
        let port = new.port.clone();
        plugged.uses.push(Use::Foreign(new));
        Ok(port)
    }

    /// Leaves to the programs what nobody uses.
    fn offer(&mut self, seat: Seat, guid: String) -> fs::Result {
        // The same that a driver would get.
        let port = self.take(seat)?;
        self.leave(&port);
        let Seat::Usb(_, number, interface) = seat else {
            return Err(Status::NO_SUCH_DEVICE);
        };
        let mut all = configuration::settings(&port.configuration).into_iter();
        let setting = all.find(|one| one.number == 0);
        let setting = setting.ok_or(Status::DEVICE_DATA_ERROR)?;
        let endpoints = foreign::endpoints(&setting);
        let at = self.at_number(number)?.device.place;
        let index = self.plugged.iter().position(|one| one.device.place == at);
        let index = index.ok_or(Status::NO_SUCH_DEVICE)?;
        let (plugged, controller) = (&mut self.plugged[index], &mut self.controller);
        let slot = plugged.slot.ok_or(Status::NO_SUCH_DEVICE)?;
        let mut prepare = || {
            if interface.is_none() || !controller.is_configured(slot) {
                controller.set_configuration(slot, port.configuration[5])?;
            }
            match endpoints[..] {
                [] => Ok(Vec::new()),
                _ => controller.reconfigure(slot, port.speed, &[], &endpoints, None),
            }
        };
        let pipes = prepare().map_err(offered::status_of)?;
        let about = About::Raw(guid, plugged.configuration.clone(), port.speed as u8);
        let place = (setting.interface, interface.is_some());
        let mut new = Offered::new(slot, &plugged.device, place, about, pipes);
        new.seat = Some(seat);
        plugged.uses.push(Use::Offered(new));
        Ok(())
    }

    fn withdraw(&mut self, seat: Seat) -> fs::Result {
        for plugged in &mut self.plugged {
            let is_it = |one: &Use| matches!(one, Use::Offered(one) if one.seat == Some(seat));
            let (Some(at), Some(speed)) = (plugged.uses.iter().position(is_it), plugged.speed)
            else {
                continue;
            };
            if matches!(&plugged.uses[at], Use::Offered(one) if one.is_open()) {
                return Err(Status::DEVICE_BUSY);
            }
            if let Use::Offered(mut one) = plugged.uses.remove(at) {
                one.leave(&mut self.controller, speed);
            }
            let Seat::Usb(_, _, interface) = seat else {
                continue;
            };
            plugged.notes.retain(|one| one.interface != interface);
            self.has_news = true;
            return Ok(());
        }
        Err(Status::NO_SUCH_DEVICE)
    }

    fn leave(&mut self, port: &Arc<Port>) {
        for plugged in &mut self.plugged {
            let is_it =
                |one: &Use| matches!(one, Use::Foreign(one) if Arc::ptr_eq(&one.port, port));
            let Some(at) = plugged.uses.iter().position(is_it) else {
                continue;
            };
            if let Use::Foreign(mut one) = plugged.uses.remove(at) {
                one.leave(&mut self.controller);
            }
            let Seat::Usb(_, _, interface) = port.place else {
                return;
            };
            plugged.notes.retain(|one| one.interface != interface);
            self.has_news = true;
            return;
        }
    }

    fn note(&mut self, seat: Seat, driver: [u8; 16], state: u32) -> fs::Result {
        let Seat::Usb(_, number, interface) = seat else {
            return Err(Status::NO_SUCH_DEVICE);
        };
        let plugged = self.at_number(number)?;
        plugged.notes.retain(|one| one.interface != interface);
        plugged.notes.push(Note {
            interface,
            driver,
            state,
        });
        self.has_news = true;
        Ok(())
    }

    /// Does what the drivers of Windows want of the port of their device.
    fn grant(&mut self, number: usize) {
        for (place, wish) in core::mem::take(&mut self.wishes) {
            match wish {
                Wish::Cycle(request) => {
                    request.finish(status::SUCCESS, 0);
                    self.update(number, place, true, true);
                }
                Wish::Reset(request) => {
                    let status = match self.start_again(&place) {
                        Ok(()) => status::SUCCESS,
                        Err(Failure::Nonsense) => status::NOT_SUPPORTED,
                        Err(_) => {
                            self.update(number, place, true, true);
                            status::DEVICE_GONE
                        }
                    };
                    request.finish(status, 0);
                }
            }
        }
    }

    /// Resets a device that one driver uses whole, and leaves it as it was.
    fn start_again(&mut self, place: &Place) -> Result {
        let find = |all: &mut Vec<Plugged>| all.iter().position(|one| one.place.is_same(place));
        let at = find(&mut self.plugged).ok_or(Failure::Gone)?;
        let plugged = &mut self.plugged[at];
        let (Some(slot), [Use::Foreign(one)]) = (plugged.slot, &mut plugged.uses[..]) else {
            return Err(Failure::Nonsense);
        };
        if !one.port.is_whole() {
            return Err(Failure::Nonsense);
        }
        one.prepare_for_reset(&mut self.controller)?;
        plugged.slot = None;
        let is_free = self.controller.close(slot);
        one.forget_lines(is_free);
        if !is_free {
            return Err(Failure::Silent);
        }
        let speed = self.reset(place)?;
        let slot = self.controller.open(place, speed)?;
        let plugged = &mut self.plugged[at];
        plugged.slot = Some(slot);
        if let [Use::Foreign(one)] = &mut plugged.uses[..] {
            one.restore(&mut self.controller, slot)?;
        }
        if place.hub().is_none() {
            self.controller.look(place.port);
        }
        Ok(())
    }

    /// Sees what has been plugged into the computer and what is no longer there. The number is that of
    /// the bus.
    fn look(&mut self, number: usize) {
        for port in 1..=self.controller.port_count {
            let (is_there, has_changed) = self.controller.look(port);
            self.update(number, Place::of_computer(port), is_there, has_changed);
        }
    }

    /// The same, in the hubs that have said something.
    fn look_at_hubs(&mut self, number: usize) {
        loop {
            let mut hubs = self.plugged.iter_mut().filter_map(|one| {
                let place = one.place;
                Some((place, one.hub()?))
            });
            let Some((place, hub)) = hubs.find(|(_, hub)| hub.changed != 0) else {
                return;
            };
            let changed = core::mem::take(&mut hub.changed);
            self.look_at_hub(number, place, changed);
        }
    }

    /// Sees what there is in some of the ports of a hub. If it stops answering, it is because it is no
    /// longer there, and whoever has it will say so.
    fn look_at_hub(&mut self, number: usize, place: Place, changed: u32) {
        if changed & 1 != 0 {
            _ = self.with_hub(&place, |hub, way| hub.about.look_at_itself(way));
        }
        for port in 1..=Place::LAST_PORT {
            if changed >> port & 1 == 0 {
                continue;
            }
            let state = self.with_hub(&place, |hub, way| match port <= hub.about.count {
                true => Ok((hub.place(&place, port), hub.about.look(way, port)?)),
                false => Ok((None, (false, false))),
            });
            if let Ok((Some(inside), (is_there, has_changed))) = state {
                self.update(number, inside, is_there, has_changed);
            }
        }
    }

    /// Does something with the hub that is in a place, if it is still there.
    fn with_hub<T>(
        &mut self,
        place: &Place,
        action: impl FnOnce(&Hub, &mut Way) -> Result<T>,
    ) -> Result<T> {
        let mut all = self.plugged.iter_mut();
        let found = all.find(|one| one.place.is_same(place));
        let hub = found.and_then(Plugged::hub).ok_or(Failure::Gone)?;
        action(hub, &mut hub.way(&mut self.controller))
    }

    /// Whatever there was in a place is no longer there, with everything that was behind it.
    fn remove(&mut self, place: &Place) {
        self.remove_behind(place);
        self.take_out(place);
    }

    /// First what is further away: the controller reaches it through the others.
    fn remove_behind(&mut self, hub: &Place) {
        loop {
            let all = self.plugged.iter().map(|one| one.place);
            let behind = all.filter(|one| one.is_behind(hub));
            let Some(furthest) = behind.max_by_key(Place::depth) else {
                return;
            };
            self.take_out(&furthest);
        }
    }

    fn take_out(&mut self, place: &Place) {
        let mut all = self.plugged.iter();
        if let Some(at) = all.position(|one| one.place.is_same(place)) {
            let mut gone = self.plugged.remove(at);
            self.has_news = true;
            let is_free = gone.slot.is_none_or(|slot| self.controller.close(slot));
            gone.leave(is_free);
        }
    }

    /// Leaves a device ready to be talked to, wherever it is, and says how fast it goes.
    fn reset(&mut self, place: &Place) -> Result<Speed> {
        match place.hub() {
            Some((hub, port)) => self.with_hub(&hub, |hub, way| hub.about.reset(way, port)),
            None => self.controller.reset(place.port),
        }
    }

    /// One that is not used does not answer for the others of its hub.
    fn silence(&mut self, place: &Place) {
        if let Some((hub, port)) = place.hub() {
            // If it has been unplugged, there is nobody to tell.
            _ = self.with_hub(&hub, |hub, way| hub.about.silence(way, port));
        }
    }

    /// Meets what has been plugged into a place, or forgets what is no longer there.
    fn update(&mut self, number: usize, place: Place, is_there: bool, has_changed: bool) {
        let is_known = self.plugged.iter().any(|one| one.place.is_same(&place));
        if is_known && (!is_there || has_changed) {
            self.remove(&place);
        }
        if !is_there || is_known && !has_changed {
            return;
        }
        let mut one = Plugged {
            place,
            about: String::new(),
            stage: "",
            device: Device {
                kind: kind::USB,
                // From the last hub to the first one, as the controller wants it.
                place: u32::from(place.port) | place.route << u8::BITS,
                controller: self.device.number(),
                ..Device::EMPTY
            },
            is_mute: false,
            slot: None,
            speed: None,
            uses: Vec::new(),
            is_disabled: false,
            configuration: Vec::new(),
            functions: Vec::new(),
            notes: Vec::new(),
        };
        /// The first time, some do not answer.
        const TRIES: u32 = 3;
        let mut can_restart = true;
        for turn in 1..=TRIES {
            one.about.clear();
            let result = self.meet(&mut one, can_restart);
            if result.is_err()
                && let Some(slot) = one.slot.take()
            {
                let is_free = self.controller.close(slot);
                one.leave(is_free);
            }
            if result.is_err() {
                self.silence(&place);
            }
            let is_again = match result {
                Ok(()) => false,
                Err(Failure::Restarted) => core::mem::take(&mut can_restart),
                // What it is already known how to use has its own ways of trying again.
                Err(_) => turn < TRIES && one.stage != USING,
            };
            if report::is_on() {
                let (about, stage) = (&one.about, one.stage);
                match result {
                    Ok(()) => println!("USB {number}, puerto {place}: {about}"),
                    Err(error) => println!(
                        "USB {number}, puerto {place}: {about}, falla en «{stage}»: {error:?}"
                    ),
                }
            }
            if !is_again {
                break;
            }
        }
        let is_hub = one.hub().is_some();
        self.plugged.push(one);
        self.has_news = true;
        if place.hub().is_none() {
            // Those are the ones that starting it has caused.
            self.controller.look(place.port);
        }
        if is_hub {
            // What was already in it when it was plugged in.
            self.look_at_hub(number, place, hub::ALL);
        }
    }

    /// With `can_restart`, a device may ask to be met again.
    fn meet(&mut self, plugged: &mut Plugged, can_restart: bool) -> Result {
        // What it takes for it to be well plugged in.
        plugged.stage = "reinicio";
        scheduler::sleep_ms(100);
        let speed = self.reset(&plugged.place)?;
        plugged.stage = "dirección";
        let slot = self.controller.open(&plugged.place, speed)?;
        plugged.slot = Some(slot);
        plugged.speed = Some(speed);
        plugged.stage = "descripción";
        let about = identify(&mut self.controller, slot)?;
        about.tell(&mut plugged.device);
        if report::is_on() {
            let (vendor, product) = about.id();
            plugged.about = format!("{vendor:04x}:{product:04x} {speed:?}");
        }
        let configuration = describe(&mut self.controller, slot)?;
        let (number, mut interfaces) = parse(&configuration).ok_or(Failure::Nonsense)?;
        if plugged.device.class == 0
            && let Some(first) = interfaces.first()
        {
            // It is what each of its interfaces says.
            let [a, b, c] = first.class;
            plugged.device.class = u32::from_be_bytes([0, a, b, c]);
        }
        if !plugged.is_mute {
            // Whoever gets stuck here is not asked the next time.
            plugged.is_mute = true;
            about.ask_texts(&mut self.controller, slot, &mut plugged.device)?;
            plugged.is_mute = false;
            self.make_unique(&mut plugged.device);
        }
        let mut kinds: Vec<_> = interfaces.iter().map(Interface::kind).collect();
        let mut known = None;
        if kinds.contains(&Some(Kind::Wireless)) {
            // Their class only says that it is that of their manufacturer.
            let id = about.id();
            for (one, kind) in interfaces.iter_mut().zip(&mut kinds) {
                if *kind == Some(Kind::Wireless) {
                    // Of each one, only one is used.
                    let found = wireless::find(id, one).filter(|_| known.is_none());
                    *kind = found.as_ref().map(|_| Kind::Wireless);
                    if let Some((found, endpoints)) = found {
                        one.chosen = Some(endpoints);
                        known = Some(found);
                    }
                }
            }
        }
        let offered =
            self.look_for_offered(plugged, &about, &configuration, &interfaces, &kinds)?;
        for (kind, about) in kinds.iter_mut().zip(&offered) {
            *kind = kind.or(about.as_ref().map(|_| Kind::Offered));
        }
        if inventory::is_disabled(&plugged.device) {
            // It is left without a configuration: it only answers who it is.
            plugged.is_disabled = true;
            plugged.device.functions = functions(&kinds, &offered);
            return Ok(());
        }
        if report::is_on() {
            for (one, kind) in interfaces.iter().zip(&kinds) {
                let [a, b, c] = one.class;
                plugged.about += &format!(" {a:02x}.{b:02x}.{c:02x}");
                if let Some(kind) = kind {
                    plugged.about += &format!("={kind:?}");
                }
            }
        }
        plugged.functions = functions_left(&about, &configuration, &interfaces, &kinds);
        plugged.configuration = configuration;
        if kinds.iter().all(Option::is_none) {
            return Ok(());
        }
        let used = interfaces
            .iter()
            .zip(&kinds)
            .filter(|(_, kind)| kind.is_some());
        let endpoints: Vec<Endpoint> = used.flat_map(|(one, kind)| one.used_for(*kind)).collect();
        plugged.stage = "configuración";
        self.controller.set_configuration(slot, number)?;
        let mut hub = None;
        if kinds.contains(&Some(Kind::Hub)) {
            let controller = &mut self.controller;
            let mut way = Way { controller, slot };
            hub = Some(::usb::hub::Hub::read(&mut way, speed, &plugged.place)?);
        }
        let mut pipes = self
            .controller
            .configure(slot, speed, &endpoints, hub.as_ref())?
            .into_iter();
        // First they all get an owner: the controller already knows where their memory is.
        let used = interfaces.iter().zip(kinds).zip(offered);
        let used = used.filter_map(|((one, kind), about)| Some((one, kind?, about)));
        for (interface, kind, about) in used {
            let mut next = || pipes.next().expect("one for each endpoint");
            plugged.uses.push(match kind {
                Kind::Radio => Use::Radio(Radio::new(slot, next(), next(), next())),
                Kind::Mouse => Use::Mouse(next(), interface.number),
                Kind::Storage => Use::Storage(Storage::new(next(), next(), interface.number)?),
                Kind::Wireless => {
                    let known = known.ok_or(Failure::Nonsense)?;
                    Use::Wireless(Wireless::new(known, next)?)
                }
                Kind::Hub => Use::Hub(Hub {
                    slot,
                    speed,
                    about: hub.ok_or(Failure::Nonsense)?,
                    pipe: next(),
                    changed: 0,
                }),
                Kind::Offered => {
                    let count = interface.used_for(Some(Kind::Offered)).len();
                    let own = (0..count).map(|_| next()).collect();
                    let place = (interface.number, interfaces.len() > 1);
                    let about = about.ok_or(Failure::Nonsense)?;
                    let device = &plugged.device;
                    Use::Offered(Offered::new(slot, device, place, about, own))
                }
                Kind::Keyboard => Use::Keyboard {
                    pipe: next(),
                    keyboard: Keyboard::default(),
                    interface: interface.number,
                    lights: 0,
                },
            });
        }
        plugged.stage = USING;
        for one in &mut plugged.uses {
            let (pipe, interface) = match one {
                Use::Radio(radio) => {
                    radio.start(&mut self.controller, can_restart)?;
                    continue;
                }
                Use::Keyboard {
                    pipe, interface, ..
                } => (pipe, *interface),
                Use::Mouse(pipe, interface) => (pipe, *interface),
                Use::Storage(storage) => {
                    // Those that only have one may refuse to say it.
                    let ask = [0xA1, 0xFE, 0, 0, storage.interface, 0, 1, 0];
                    let mut last = [0];
                    match self.controller.control(slot, ask, &mut last) {
                        Ok(_) => storage.units = last[0].saturating_add(1),
                        Err(Failure::Transfer(_)) => {}
                        Err(error) => return Err(error),
                    }
                    let place = [plugged.device.controller, plugged.device.place];
                    self.new.push((storage.id, storage.units, place));
                    continue;
                }
                Use::Wireless(one) => {
                    one.listen(&self.controller);
                    self.new_wireless.push(one.about());
                    continue;
                }
                Use::Hub(hub) => {
                    hub.about.start(&mut hub.way(&mut self.controller))?;
                    hub.pipe.listen(&self.controller);
                    continue;
                }
                // It is listened to when someone opens it.
                Use::Offered(_) => continue,
                // They come later.
                Use::Foreign(_) => continue,
            };
            self.simplify(slot, interface)?;
            pipe.listen(&self.controller);
        }
        Ok(())
    }

    /// Two of the same brand may say that they have the same number: the second one is known by where
    /// it is plugged in.
    fn make_unique(&self, device: &mut Device) {
        let id = |one: &Device| (one.kind, one.vendor, one.product, one.serial);
        let known = inventory::all();
        let here = self.plugged.iter().map(|one| &one.device);
        let is_other =
            |one: &&Device| (one.controller, one.place) != (device.controller, device.place);
        if known
            .iter()
            .chain(here)
            .filter(is_other)
            .any(|one| id(one) == id(device))
        {
            device.serial = Device::EMPTY.serial;
        }
    }

    /// What windrost does not use itself and programs can use on their own: the HID interfaces, and
    /// those that say that they want WinUSB. One for each interface.
    fn look_for_offered(
        &mut self,
        plugged: &Plugged,
        about: &Identity,
        configuration: &[u8],
        interfaces: &[Interface],
        kinds: &[Option<Kind>],
    ) -> Result<Vec<Option<About>>> {
        let Some(slot) = plugged.slot else {
            return Ok(Vec::new());
        };
        let mut wanted = None;
        let mut all = Vec::new();
        for (one, kind) in interfaces.iter().zip(kinds) {
            if kind.is_some() {
                all.push(None);
                continue;
            }
            if one.class[0] == HID {
                all.push(self.read_reports(slot, one)?);
                continue;
            }
            if wanted.is_none() {
                wanted = Some(self.ask_for_windows(slot, about)?);
            }
            let is_it = |found: &&msos::Interface| {
                found.is_winusb && found.number.is_none_or(|number| number == one.number)
            };
            let found = wanted.as_ref().and_then(|all| all.iter().find(is_it));
            all.push(match found {
                Some(found) => {
                    let guid = match &found.guid {
                        Some(guid) => Some(guid.clone()),
                        None => self.ask_for_guid(slot, about, one.number)?,
                    };
                    // `GUID_DEVINTERFACE_USB_DEVICE`, if it does not say it.
                    const ANY: &str = "{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
                    let speed = plugged.speed.map_or(0, |speed| speed as u8);
                    let guid = guid.unwrap_or_else(|| ANY.into());
                    Some(About::Raw(guid, configuration.to_vec(), speed))
                }
                None => None,
            });
        }
        Ok(all)
    }

    /// Asks something that it may not know how to answer.
    fn ask(&mut self, slot: u8, request: [u8; 6], size: usize) -> Result<Vec<u8>> {
        let mut data = alloc::vec![0; size.min(4096)];
        let [a, b, c, d, e, f] = request;
        let [low, high] = (data.len() as u16).to_le_bytes();
        let request = [a, b, c, d, e, f, low, high];
        match self.controller.control(slot, request, &mut data) {
            Ok(size) => {
                data.truncate(size);
                Ok(data)
            }
            Err(Failure::Transfer(_)) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// The descriptor of the reports of an HID interface, if it is well made.
    fn read_reports(&mut self, slot: u8, one: &Interface) -> Result<Option<About>> {
        let is_right = matches!(one.used_for(Some(Kind::Offered))[..], [first, ..] if first.is_in);
        if !is_right || one.report_size == 0 {
            return Ok(None);
        }
        let data = self.ask(slot, [0x81, 6, 0, 0x22, one.number, 0], one.report_size)?;
        let reports = ::usb::hid::parse(&data);
        Ok(reports.map(|reports| About::Hid(data, reports)))
    }

    /// What it says for Windows (`usb::msos`), if it says anything.
    fn ask_for_windows(&mut self, slot: u8, about: &Identity) -> Result<Vec<msos::Interface>> {
        const VERSION: usize = 2;
        let version = about.number(VERSION);
        if version < 0x200 {
            return Ok(Vec::new());
        }
        if version > 0x200 {
            let start = self.ask(slot, [0x80, 6, 0, 15, 0, 0], 5)?;
            if let &[_, _, low, high, ..] = &start[..] {
                let size = usize::from(u16::from_le_bytes([low, high]));
                let whole = self.ask(slot, [0x80, 6, 0, 15, 0, 0], size)?;
                if let Some((code, size)) = msos::capability(&whole) {
                    let set = self.ask(slot, [0xC0, code, 0, 0, 7, 0], size.into())?;
                    return Ok(msos::set(&set));
                }
            }
        }
        let Some(code) = self.windows_code(slot)? else {
            return Ok(Vec::new());
        };
        let start = self.ask(slot, [0xC0, code, 0, 0, 4, 0], 16)?;
        let Some(&size) = start.first_chunk() else {
            return Ok(Vec::new());
        };
        let size = u32::from_le_bytes(size) as usize;
        let whole = self.ask(slot, [0xC0, code, 0, 0, 4, 0], size)?;
        Ok(msos::compatible(&whole))
    }

    fn windows_code(&mut self, slot: u8) -> Result<Option<u8>> {
        let text = self.ask(slot, [0x80, 6, msos::TEXT, 3, 0, 0], 18)?;
        Ok(msos::vendor_code(&text))
    }

    /// With the first version, the GUID is asked for apart.
    fn ask_for_guid(
        &mut self,
        slot: u8,
        about: &Identity,
        interface: u8,
    ) -> Result<Option<String>> {
        if about.number(2) < 0x200 {
            return Ok(None);
        }
        let Some(code) = self.windows_code(slot)? else {
            return Ok(None);
        };
        let start = self.ask(slot, [0xC1, code, 0, interface, 5, 0], 10)?;
        let Some(&size) = start.first_chunk() else {
            return Ok(None);
        };
        let size = u32::from_le_bytes(size) as usize;
        let whole = self.ask(slot, [0xC1, code, 0, interface, 5, 0], size)?;
        Ok(msos::properties(&whole))
    }

    /// The mode in which all of them say the same, and only when something changes.
    fn simplify(&mut self, slot: u8, interface: u8) -> Result {
        const SET_MODE: [u8; 4] = [0x21, 0x0B, 0, 0];
        const SET_IDLE: [u8; 4] = [0x21, 0x0A, 0, 0];
        let request = |[a, b, c, d]: [u8; 4]| [a, b, c, d, interface, 0, 0, 0];
        // Some refuse them because they only have that mode, as those of VirtualBox do.
        for order in [SET_MODE, SET_IDLE] {
            match self.controller.control(slot, request(order), &mut []) {
                Err(Failure::Transfer(_)) | Ok(_) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Takes what a device has sent. Returns whether it has to be looked at often.
    fn attend(&mut self, at: usize) -> bool {
        let Self {
            controller,
            plugged,
            wishes,
            ..
        } = self;
        let plugged = &mut plugged[at];
        let Some(slot) = plugged.slot else {
            return false;
        };
        let (mut is_busy, mut is_broken) = (false, false);
        let mut all = Vec::new();
        for one in &mut plugged.uses {
            let result = match one {
                Use::Keyboard {
                    pipe,
                    keyboard,
                    interface,
                    lights,
                } => read(controller, pipe, |data| {
                    keyboard.report(data, now(), input::repetition(), &mut all);
                })
                .and_then(|()| {
                    keyboard.tick(now(), input::repetition(), &mut all);
                    let wanted = input::lights();
                    if core::mem::replace(lights, wanted) == wanted {
                        return Ok(());
                    }
                    const SET_LIGHTS: [u8; 4] = [0x21, 9, 0, 2];
                    let [a, b, c, d] = SET_LIGHTS;
                    let request = [a, b, c, d, *interface, 0, 1, 0];
                    match controller.control(slot, request, &mut [wanted]) {
                        Err(Failure::Transfer(_)) | Ok(_) => Ok(()),
                        Err(error) => Err(error),
                    }
                }),
                Use::Mouse(pipe, _) => read(controller, pipe, |data| all.extend(hid::mouse(data))),
                Use::Radio(radio) => radio.serve(controller),
                Use::Storage(storage) => {
                    is_broken |= storage.is_broken;
                    continue;
                }
                Use::Wireless(one) => {
                    is_broken |= one.is_broken;
                    continue;
                }
                Use::Hub(hub) => {
                    is_broken |= hub.listen(controller).is_err();
                    continue;
                }
                Use::Offered(one) => {
                    match one.serve(controller) {
                        Ok(is_open) => is_busy |= is_open,
                        Err(_) => is_broken = true,
                    }
                    continue;
                }
                Use::Foreign(one) => {
                    let mut own = Vec::new();
                    match one.serve(controller, &mut own) {
                        Ok(is_moving) => is_busy |= is_moving,
                        Err(_) => is_broken = true,
                    }
                    wishes.extend(own.into_iter().map(|one| (plugged.place, one)));
                    continue;
                }
            };
            is_broken |= result.is_err();
            is_busy = true;
        }
        input::deliver(&all);
        if is_broken {
            // It is only used again if it is plugged in again.
            let place = plugged.place;
            self.remove_behind(&place);
            // Those that were behind it may have been before it in the list.
            let mut all = self.plugged.iter_mut();
            if let Some(plugged) = all.find(|one| one.place.is_same(&place)) {
                plugged.slot = None;
                self.has_news = true;
                let is_free = self.controller.close(slot);
                plugged.leave(is_free);
            }
            self.silence(&place);
        }
        is_busy
    }
}

/// The functions of a device with several that nobody uses. Of the others, its driver is that of the
/// whole device.
fn functions_left(
    about: &Identity,
    configuration: &[u8],
    interfaces: &[Interface],
    kinds: &[Option<Kind>],
) -> Vec<Function> {
    // Those that say that they are for each of their interfaces, or for associations.
    let [_, _, _, _, a, b, c, ..] = about.0;
    let is_composite = interfaces.len() > 1 && matches!([a, b, c], [0, ..] | [0xEF, 2, 1]);
    if !is_composite {
        return Vec::new();
    }
    let is_used = |one: &Function| {
        let mut all = interfaces.iter().zip(kinds);
        all.any(|(interface, kind)| one.has(interface.number) && kind.is_some())
    };
    let mut all = configuration::functions(configuration);
    all.retain(|one| !is_used(one));
    all
}

/// What a device would be used for.
fn functions(kinds: &[Option<Kind>], offered: &[Option<About>]) -> u32 {
    let of_kind = |kind: &Option<Kind>| match kind {
        Some(Kind::Keyboard) => function::KEYBOARD,
        Some(Kind::Mouse) => function::MOUSE,
        Some(Kind::Radio) => function::BLUETOOTH,
        Some(Kind::Storage) => function::STORAGE,
        Some(Kind::Wireless) => function::WIFI,
        Some(Kind::Hub) => function::HUB,
        Some(Kind::Offered) | None => 0,
    };
    let of_offered = |about: &Option<About>| match about {
        Some(About::Hid(..)) => function::INPUT,
        Some(About::Raw(..)) => function::WINUSB,
        None => 0,
    };
    let all = kinds.iter().map(of_kind);
    let all = all.chain(offered.iter().map(of_offered));
    let is_composite = kinds.len() > 1 && offered.iter().any(Option::is_some);
    let composite = if is_composite { function::COMPOSITE } else { 0 };
    all.fold(composite, |all, one| all | one)
}

fn read(controller: &mut Controller, pipe: &mut Pipe, mut take: impl FnMut(&[u8])) -> Result {
    while let Some(data) = pipe.receive(controller)? {
        take(&data);
    }
    Ok(())
}

/// What a device says of itself, before any configuration.
struct Identity([u8; 18]);

fn identify(controller: &mut Controller, slot: u8) -> Result<Identity> {
    const GET_DEVICE: [u8; 8] = [0x80, 6, 0, 1, 0, 0, 18, 0];
    let mut device = [0; 18];
    if controller.control(slot, GET_DEVICE, &mut device)? < device.len() {
        return Err(Failure::Nonsense);
    }
    Ok(Identity(device))
}

impl Identity {
    fn number(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.0[at], self.0[at + 1]])
    }

    /// Who makes it, and which one of its products it is.
    fn id(&self) -> (u16, u16) {
        (self.number(8), self.number(10))
    }

    fn tell(&self, device: &mut Device) {
        let [_, _, _, _, a, b, c, ..] = self.0;
        (device.vendor, device.product) = self.id();
        device.class = u32::from_be_bytes([0, a, b, c]);
        device.revision = self.number(12).into();
    }

    /// Its texts, in English. Not all of them have them, and some refuse to say them.
    fn ask_texts(&self, controller: &mut Controller, slot: u8, device: &mut Device) -> Result {
        const ENGLISH: [u8; 2] = 0x0409_u16.to_le_bytes();
        let targets: [&mut [u16]; 3] = [&mut device.maker, &mut device.name, &mut device.serial];
        for (&index, target) in self.0[14..17].iter().zip(targets) {
            if index == 0 {
                continue;
            }
            let [low, high] = ENGLISH;
            let mut data = [0; 255];
            let request = [0x80, 6, index, 3, low, high, data.len() as u8, 0];
            let size = match controller.control(slot, request, &mut data) {
                Ok(size) => size.min(data[0].into()),
                Err(Failure::Transfer(_)) => continue,
                Err(error) => return Err(error),
            };
            let units = data[..size].get(2..).unwrap_or_default();
            let units = units.as_chunks::<2>().0.iter().copied();
            put_text(
                target,
                &String::from_utf16_lossy(&units.map(u16::from_le_bytes).collect::<Vec<_>>()),
            );
        }
        Ok(())
    }
}

/// The first configuration, with everything that it has inside.
fn describe(controller: &mut Controller, slot: u8) -> Result<Vec<u8>> {
    const GET_CONFIGURATION: [u8; 6] = [0x80, 6, 0, 2, 0, 0];
    let mut get = |data: &mut [u8]| {
        let [a, b, c, d, e, f] = GET_CONFIGURATION;
        let [low, high] = (data.len() as u16).to_le_bytes();
        controller.control(slot, [a, b, c, d, e, f, low, high], data)
    };
    let mut start = [0; 9];
    if get(&mut start)? < start.len() {
        return Err(Failure::Nonsense);
    }
    let size = usize::from(u16::from_le_bytes([start[2], start[3]]));
    let mut whole = alloc::vec![0; size.clamp(9, 4096)];
    let size = get(&mut whole)?;
    whole.truncate(size);
    Ok(whole)
}

/// The class of keyboards, mice, game controllers…
const HID: u8 = 3;
/// The class of the USB sticks.
const STORAGE: u8 = 8;
/// That of what each manufacturer does in its own way.
const OF_MAKER: u8 = 0xFF;

#[derive(Debug, PartialEq)]
struct Interface {
    number: u8,
    class: [u8; 3],
    endpoints: Vec<Endpoint>,
    /// How much the descriptor of its reports takes up, if it is an HID one.
    report_size: usize,
    /// Those that matter of one of a manufacturer, once it is known which one it is.
    chosen: Option<Vec<Endpoint>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Keyboard,
    Mouse,
    Radio,
    Storage,
    Wireless,
    Hub,
    /// For the programs. It is not known by its class alone.
    Offered,
}

impl Interface {
    fn kind(&self) -> Option<Kind> {
        let kind = match self.class {
            [3, 1, 1] => Kind::Keyboard,
            [3, 1, 2] => Kind::Mouse,
            [::usb::hub::CLASS, 0, _] => Kind::Hub,
            // The first one: the second one is that of the voice, which has no data endpoints.
            [0xE0, 1, 1] => Kind::Radio,
            // The one it has started from is one of them.
            // For the report they are looked at, but only the one for records is used.
            // And while installing, none.
            [STORAGE, 6, 0x50] if limine::has(limine::INSTALL) => return None,
            [STORAGE, 6, 0x50] if !limine::has(limine::IN_MEMORY) || report::is_on() => {
                Kind::Storage
            }
            [OF_MAKER, ..] => return wireless::is_possible(self).then_some(Kind::Wireless),
            _ => return None,
        };
        let count = match kind {
            Kind::Radio => 3,
            Kind::Storage => 2,
            _ => 1,
        };
        (self.used().len() == count).then_some(kind)
    }

    /// The same, for what it is going to be used for.
    fn used_for(&self, kind: Option<Kind>) -> Vec<Endpoint> {
        if kind != Some(Kind::Offered) {
            return self.used();
        }
        if self.class[0] != HID {
            return self.endpoints.clone();
        }
        // The reports that come and, if it has it, where the others go.
        let first = |is_in: bool| {
            let mut all = self.endpoints.iter();
            all.find(|one| !one.is_bulk && one.is_in == is_in).copied()
        };
        [first(true), first(false)].into_iter().flatten().collect()
    }

    /// The endpoints that matter, always in the same order: events, input and output.
    fn used(&self) -> Vec<Endpoint> {
        if let Some(chosen) = &self.chosen {
            return chosen.clone();
        }
        let all = |is_bulk: bool, is_in: bool| {
            let is_it = move |one: &&Endpoint| (one.is_bulk, one.is_in) == (is_bulk, is_in);
            self.endpoints.iter().filter(is_it).copied()
        };
        let (events, bulk) = match self.class[0] {
            0xE0 => (1, 1),
            STORAGE => (0, 1),
            // Those are for different things.
            OF_MAKER => (0, usize::MAX),
            _ => (1, 0),
        };
        let bulk = all(true, true)
            .take(bulk)
            .chain(all(true, false).take(bulk));
        all(false, true).take(events).chain(bulk).collect()
    }
}

/// The number of a configuration, and its interfaces as they are at first.
fn parse(mut data: &[u8]) -> Option<(u8, Vec<Interface>)> {
    const INTERFACE: u8 = 4;
    const ENDPOINT: u8 = 5;
    const HID_DESCRIPTOR: u8 = 0x21;
    const REPORTS: u8 = 0x22;
    let number = *data.get(5)?;
    let mut interfaces: Vec<Interface> = Vec::new();
    let mut is_first = false;
    while let &[size, kind, ..] = data
        && size >= 2
    {
        let (one, rest) = data.split_at_checked(size.into())?;
        data = rest;
        match (kind, one) {
            (INTERFACE, &[_, _, number, other, _, a, b, c, ..]) => {
                is_first = other == 0;
                if is_first {
                    interfaces.push(Interface {
                        number,
                        class: [a, b, c],
                        endpoints: Vec::new(),
                        report_size: 0,
                        chosen: None,
                    });
                }
            }
            (HID_DESCRIPTOR, &[_, _, _, _, _, _, REPORTS, low, high, ..]) if is_first => {
                if let Some(last) = interfaces.last_mut() {
                    last.report_size = u16::from_le_bytes([low, high]).into();
                }
            }
            (ENDPOINT, &[_, _, address, kind, low, high, interval, ..]) if is_first => {
                const BULK: u8 = 2;
                const INTERRUPT: u8 = 3;
                let kind = kind & 3;
                if let Some(last) = interfaces.last_mut()
                    && [BULK, INTERRUPT].contains(&kind)
                {
                    last.endpoints.push(Endpoint {
                        number: address & 0xF,
                        is_in: address & 0x80 != 0,
                        is_bulk: kind == BULK,
                        packet: u16::from_le_bytes([low, high]),
                        interval,
                        steady: None,
                    });
                }
            }
            _ => {}
        }
    }
    Some((number, interfaces))
}
