//! What the drivers of the wifi cards, which are files of their own (`wifi/drivers`), ask of the kernel.
//! They are only loaded if their card is there, as any other one; the firmware, the networks and the
//! passwords are not theirs.
//!
//! The form of all of it is in `wifi::apart`, because both sides have to agree.

use super::layout::DeviceObject;
use super::{enter, pnp};
use crate::arch::pci::Device as Pci;
use crate::device::{Registers, Shared};
use crate::scheduler::{self, TICKS_PER_SECOND, ticks};
use crate::sync::Mutex;
use crate::usb::wireless::{Failure, Wire};
use crate::wifi::{self, Card};
use crate::{computer, firmware, inventory, limine, println, time};
use ::wifi::apart::{
    self, About, End, Give, Host, NO_WINDOW, Offer, Opened, VERSION, Wanted, code, need,
};
use ::wifi::security::Skills;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{Device, kind, state};
use comun::random;
use core::ffi::c_void;
use core::hint::spin_loop;
use core::ptr::{null, null_mut};
use core::slice;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

static HOST: Host = Host {
    version: VERSION,
    size: size_of::<Host>() as u32,
    say,
    now,
    rest,
    sleep,
    fill,
    read,
    computer: about_computer,
    about,
    open_pci,
    close_pci,
    configuration,
    set_configuration,
    prepare,
    describe,
    open_usb,
    close_usb,
    ask,
    send,
    take,
    is_taken,
    attach,
    detach,
    fail,
};

/// `WindrostWifi`. Null for the drivers of another version.
pub extern "win64" fn host(version: u32) -> *const Host {
    if version != VERSION {
        println!("Wifi: un controlador es para otra versión de windrost");
        return null();
    }
    &raw const HOST
}

unsafe extern "win64" fn say(text: *const u8, size: usize) {
    let text = unsafe { slice::from_raw_parts(text, size) };
    println!("{}", String::from_utf8_lossy(text));
}

unsafe extern "win64" fn now() -> u64 {
    ticks() * 1000 / TICKS_PER_SECOND
}

/// The time between two questions to a card, when so many milliseconds have already been waited.
unsafe extern "win64" fn rest(waited: u64) {
    /// It is less than what the shortest sleep lasts.
    const TENTH_OF_A_MILLISECOND: i64 = 1_000;
    const WITHOUT_SLEEPING: u64 = 20;
    let start = time::uptime();
    while time::uptime() - start < TENTH_OF_A_MILLISECOND {
        spin_loop();
    }
    match waited {
        0..WITHOUT_SLEEPING => scheduler::yield_now(),
        _ => scheduler::sleep_ms(1),
    }
}

unsafe extern "win64" fn sleep(milliseconds: u64) {
    scheduler::sleep_ms(milliseconds);
}

unsafe extern "win64" fn fill(target: *mut u8, size: usize) {
    random::fill(unsafe { slice::from_raw_parts_mut(target, size) });
}

unsafe extern "win64" fn read(
    folder: *const u8,
    folder_size: usize,
    name: *const u8,
    name_size: usize,
    target: *mut c_void,
    give: Give,
) -> u8 {
    let text = |at, size| core::str::from_utf8(unsafe { slice::from_raw_parts(at, size) }).ok();
    let (Some(folder), Some(name)) = (text(folder, folder_size), text(name, name_size)) else {
        return 0;
    };
    let Some(data) = firmware::read(folder, name) else {
        return 0;
    };
    unsafe { give(target, data.as_ptr(), data.len()) };
    1
}

/// What the computer calls the board of a card of Qualcomm, if it does.
fn variant(all: &[computer::Structure]) -> String {
    const OWN: u8 = 0xF8;
    const START: &str = "BDF_";
    let own = all.iter().find(|one| one.kind == OWN);
    let text = own.and_then(|one| one.texts().first());
    let name = text.and_then(|text| text.strip_prefix(START));
    name.map_or(String::new(), String::from)
}

unsafe extern "win64" fn about_computer(target: *mut c_void, give: Give) {
    let all = computer::structures();
    let names = computer::names(&all);
    for text in [
        variant(&all),
        names.maker,
        names.product,
        names.board_maker,
        names.board,
        names.board_serial,
    ] {
        unsafe {
            give(target, text.as_ptr(), text.len());
            give(target, [0].as_ptr(), 1);
        }
    }
}

// The device.

fn pci(device: *mut c_void) -> Option<Pci> {
    pnp::pci(device.cast::<DeviceObject>())
}

unsafe extern "win64" fn about(device: *mut c_void, target: *mut About) -> u8 {
    let about = if let Some(pci) = pci(device) {
        let ((vendor, product), (board_maker, board_model)) = (pci.id(), pci.card());
        About {
            is_usb: 0,
            is_express: pci.is_express().into(),
            tells_latency: pci.tells_latency().into(),
            bus: pci.bus(),
            vendor,
            product,
            board_maker,
            board_model,
        }
    } else if let Some(port) = pnp::port(device.cast()) {
        About {
            is_usb: 1,
            vendor: port.device.vendor,
            product: port.device.product,
            ..About::default()
        }
    } else {
        return 0;
    };
    unsafe { target.write(about) };
    1
}

/// The cards of PCI that are being used, with what they share with the computer.
static BOARDS: Mutex<Vec<(Pci, Shared)>> = Mutex::new(Vec::new());
/// Those that have not finished starting, by their place, for the records of a real computer.
static STARTING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// All those that have a driver have started or failed and, with `C:` in memory, have looked around.
pub fn has_looked() -> bool {
    STARTING.lock().is_empty()
}

/// Whether there is a card that has no driver yet.
pub fn is_waiting() -> bool {
    /// What they say that they are: something of a network that is not Ethernet.
    const CLASS: u16 = 0x0280;
    let is_it = |one: &Device| {
        one.kind == kind::PCI && one.class >> 8 == CLASS.into() && one.state == state::UNKNOWN
    };
    inventory::all().iter().any(is_it)
}

fn has_started(pci: Pci) {
    STARTING.lock().retain(|&one| one != pci.number());
}

unsafe extern "win64" fn open_pci(
    device: *mut c_void,
    wanted: *const Wanted,
    target: *mut Opened,
) -> u32 {
    let Some(pci) = pci(device) else {
        return code::GONE;
    };
    let wanted = unsafe { *wanted };
    // First the memory: without it, the card is left as it was.
    let Ok(memory) = Shared::new(wanted.memory) else {
        return code::NO_MEMORY;
    };
    // SAFETY: the card does not know about it yet.
    let give_back = || unsafe { memory.free() };
    if !memory.is_low() {
        give_back();
        return code::NO_MEMORY;
    }
    // Asleep, it may have forgotten where its registers are.
    pci.wake();
    // It has to be asked before it is being used.
    let second_size = match wanted.second {
        NO_WINDOW => 0,
        second => pci.size(second).unwrap_or_default(),
    };
    let map = |window, size| match Registers::map(pci, window, 0, size) {
        Ok(Some(registers)) => Ok(registers.address()),
        Ok(None) => Err(code::NONSENSE),
        Err(_) => Err(code::NO_MEMORY),
    };
    let registers = map(wanted.window, wanted.registers);
    let second = match wanted.second {
        NO_WINDOW => Ok(0),
        _ if second_size == 0 => Err(code::NONSENSE),
        second => map(second, second_size),
    };
    let (registers, second) = match (registers, second) {
        (Ok(registers), Ok(second)) => (registers, second),
        (Err(code), _) | (_, Err(code)) => {
            give_back();
            return code;
        }
    };
    BOARDS.lock().push((pci, memory));
    STARTING.lock().push(pci.number());
    pci.enable();
    // Nobody would attend to it.
    pci.silence();
    unsafe {
        target.write(Opened {
            registers,
            second,
            second_size,
            memory: crate::memory::phys_to_virt::<u8>(memory.address) as u64,
            address: memory.address,
        });
    }
    code::DONE
}

unsafe extern "win64" fn close_pci(_device: *mut c_void, opened: *const Opened) {
    /// What it had halfway ends, in milliseconds.
    const PAUSE: u64 = 10;
    let address = unsafe { (*opened).address };
    let own = {
        let mut all = BOARDS.lock();
        let at = all.iter().position(|(_, memory)| memory.address == address);
        at.map(|at| all.swap_remove(at))
    };
    let Some((pci, memory)) = own else {
        return;
    };
    pci.disable();
    scheduler::sleep_ms(PAUSE);
    // SAFETY: the card no longer reaches the memory, and its driver has finished with it.
    unsafe { memory.free() };
    has_started(pci);
}

unsafe extern "win64" fn configuration(device: *mut c_void, at: u8) -> u32 {
    // With nobody there, all the bits are set.
    pci(device).map_or(!0, |pci| pci.read(at & !3))
}

unsafe extern "win64" fn set_configuration(device: *mut c_void, at: u8, value: u32) {
    if let Some(pci) = pci(device) {
        pci.set(at & !3, value);
    }
}

unsafe extern "win64" fn prepare(device: *mut c_void, what: u32) {
    let Some(pci) = pci(device) else {
        return;
    };
    if what & need::LINK_AWAKE != 0 {
        pci.keep_link_awake();
    }
    if what & need::TURNS != 0 {
        pci.prepare_turns();
    }
    if what & need::PATIENCE != 0 {
        pci.wait_for_memory();
    }
}

fn code_of(failure: Failure) -> u32 {
    match failure {
        Failure::Transfer(code) => code::REFUSED + u32::from(code),
        Failure::Gone | Failure::Restarted => code::GONE,
        Failure::Silent => code::SILENT,
        Failure::Nonsense => code::NONSENSE,
        Failure::NoMemory => code::NO_MEMORY,
    }
}

unsafe extern "win64" fn describe(device: *mut c_void, target: *mut c_void, give: Give) {
    if let Some(port) = pnp::port(device.cast()) {
        let all = &port.configuration;
        unsafe { give(target, all.as_ptr(), all.len()) };
    }
}

unsafe extern "win64" fn open_usb(
    device: *mut c_void,
    ends: *const End,
    count: usize,
    handle: *mut *mut c_void,
) -> u32 {
    let Some(port) = pnp::port(device.cast()) else {
        return code::GONE;
    };
    match Wire::open(port, unsafe { slice::from_raw_parts(ends, count) }) {
        Ok(wire) => {
            unsafe { handle.write(Box::into_raw(Box::new(wire)).cast()) };
            code::DONE
        }
        Err(failure) => code_of(failure),
    }
}

unsafe extern "win64" fn close_usb(handle: *mut c_void) {
    unsafe { Box::from_raw(handle.cast::<Wire>()) }.close();
}

unsafe extern "win64" fn ask(
    handle: *mut c_void,
    request: *const [u8; 8],
    data: *mut u8,
    size: *mut usize,
    patience: u64,
) -> u32 {
    let wire = unsafe { &*handle.cast::<Wire>() };
    let data = unsafe { slice::from_raw_parts_mut(data, *size) };
    match wire.ask(unsafe { *request }, data, patience) {
        Ok(moved) => {
            unsafe { size.write(moved) };
            code::DONE
        }
        Err(failure) => code_of(failure),
    }
}

unsafe extern "win64" fn send(
    handle: *mut c_void,
    output: usize,
    data: *const u8,
    size: usize,
) -> u32 {
    /// How long it waits for there to be room, in milliseconds.
    const PATIENCE: u64 = 1000;
    let wire = unsafe { &*handle.cast::<Wire>() };
    let data = unsafe { slice::from_raw_parts(data, size) };
    let clock = || unsafe { now() };
    let start = clock();
    loop {
        let waited = clock() - start;
        match wire.send(output, data, waited >= PATIENCE) {
            Ok(true) => return code::DONE,
            Ok(false) => unsafe { rest(waited) },
            Err(failure) => return code_of(failure),
        }
    }
}

unsafe extern "win64" fn take(
    handle: *mut c_void,
    input: *mut usize,
    target: *mut c_void,
    give: Give,
) -> u32 {
    let wire = unsafe { &*handle.cast::<Wire>() };
    match wire.take() {
        Ok(None) => code::NOTHING,
        Ok(Some((which, data))) => {
            unsafe {
                input.write(which);
                give(target, data.as_ptr(), data.len());
            }
            code::DONE
        }
        Err(failure) => code_of(failure),
    }
}

// The card.

#[derive(Default)]
struct Hand {
    /// Its driver wants it back.
    is_leaving: AtomicBool,
    /// Nobody calls its functions any more.
    is_over: AtomicBool,
}

/// The card, as the wifi sees it.
struct Offered {
    mac: Mac,
    is_slow: bool,
    skills: Skills,
    abilities: Vec<(Band, Vec<u8>)>,
    context: *mut c_void,
    receive: unsafe extern "win64" fn(*mut c_void, *mut c_void, Give),
    perform: unsafe extern "win64" fn(*mut c_void, *const u8, usize),
    is_gone: unsafe extern "win64" fn(*mut c_void) -> u8,
    hand: Arc<Hand>,
}

// SAFETY: its functions are always called from the thread of the wifi.
unsafe impl Send for Offered {}

unsafe extern "win64" fn collect(target: *mut c_void, data: *const u8, size: usize) {
    let all = unsafe { &mut *target.cast::<Vec<Report>>() };
    all.extend(apart::read_report(unsafe {
        slice::from_raw_parts(data, size)
    }));
}

impl Card for Offered {
    fn name(&self) -> &'static str {
        "de un controlador"
    }

    fn mac(&self) -> Mac {
        self.mac
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.abilities.clone()
    }

    fn skills(&self) -> Skills {
        self.skills
    }

    fn is_slow(&self) -> bool {
        self.is_slow
    }

    fn receive(&mut self) -> Vec<Report> {
        let mut all = Vec::<Report>::new();
        if !self.hand.is_leaving.load(SeqCst) {
            // SAFETY: whoever has offered it waits in `detach` until nobody is here.
            enter(|| unsafe { (self.receive)(self.context, (&raw mut all).cast(), collect) });
        }
        all
    }

    fn perform(&mut self, action: &Action) {
        let data = apart::write_action(action);
        // SAFETY: as in `receive`.
        enter(|| unsafe { (self.perform)(self.context, data.as_ptr(), data.len()) });
    }

    fn is_gone(&self) -> bool {
        self.hand.is_leaving.load(SeqCst)
            // SAFETY: as in `receive`.
            || enter(|| unsafe { (self.is_gone)(self.context) }) != 0
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.hand.is_over.store(true, SeqCst);
    }
}

unsafe extern "win64" fn is_taken() -> u8 {
    wifi::is_there().into()
}

unsafe extern "win64" fn attach(offer: *const Offer) -> *mut c_void {
    let offer = unsafe { &*offer };
    if offer.size as usize != size_of::<Offer>() {
        return null_mut();
    }
    let bytes = |at, size| unsafe { slice::from_raw_parts(at, size) };
    let Some(abilities) = apart::read_abilities(bytes(offer.abilities, offer.abilities_size))
    else {
        return null_mut();
    };
    let hand = Arc::new(Hand::default());
    let card = Offered {
        mac: offer.mac,
        is_slow: offer.is_slow != 0,
        skills: apart::read_skills(offer.skills),
        abilities,
        context: offer.context,
        receive: offer.receive,
        perform: offer.perform,
        is_gone: offer.is_gone,
        hand: hand.clone(),
    };
    if !wifi::plug(Box::new(card)) {
        return null_mut();
    }
    let name = String::from_utf8_lossy(bytes(offer.name, offer.name_size));
    // What is said may be shared: only who has made it.
    let [a, b, c, ..] = offer.mac;
    println!("Wifi: tarjeta {name}, {a:02x}:{b:02x}:{c:02x}…");
    // Its driver does not wait for it: it may have to leave meanwhile.
    if scheduler::spawn("wifi primera", scheduler::NORMAL, look).is_err() {
        STARTING.lock().clear();
    }
    Arc::into_raw(hand).cast_mut().cast()
}

/// On a real computer, this is how it is known that the card does hear.
fn look() {
    if limine::has(limine::IN_MEMORY) {
        match wifi::look_around() {
            Some([two, five]) => {
                println!("Wifi: puntos de acceso: {two} en 2,4 GHz y {five} en 5 GHz");
            }
            None => println!("Wifi: está apagada, o la búsqueda no termina"),
        }
    }
    // There is only one card in use.
    STARTING.lock().clear();
}

unsafe extern "win64" fn detach(handle: *mut c_void) {
    // SAFETY: it is what `attach` gave.
    let hand = unsafe { Arc::from_raw(handle.cast::<Hand>()) };
    hand.is_leaving.store(true, SeqCst);
    while !hand.is_over.load(SeqCst) {
        scheduler::sleep_ms(1);
    }
}

unsafe extern "win64" fn fail(device: *mut c_void) {
    if let Some(pci) = pci(device) {
        has_started(pci);
    }
    pnp::fail(device.cast());
}
