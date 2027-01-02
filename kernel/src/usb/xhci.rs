//! USB 3 controllers (xHCI), which almost every PC has and VirtualBox emulates. Based on Intel's
//! public specification (eXtensible Host Controller Interface, revision 1.2).
//!
//! It does not use interrupts: whoever uses it looks at what has happened on every tick.

use super::memory::{Area, Page, Ring};
use crate::arch::pci::Device;
use crate::device::map_in_place;
use crate::memory::{OutOfMemory, PAGE_SIZE, USB_BASE};
use crate::scheduler;
use crate::time;
use ::usb::hub::Hub;
use ::usb::{Place, Speed};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::ptr;
use core::sync::atomic::{Ordering, fence};

/// Serial bus, USB, with this kind of controller.
pub const CLASS: (u16, u8) = (0x0C03, 0x30);
const REGISTERS_SIZE: u64 = 64 * 1024;

const COUNTS: u64 = 0x04;
const MORE_COUNTS: u64 = 0x08;
const ABILITIES: u64 = 0x10;
const DOORBELLS: u64 = 0x14;
const RUNTIME: u64 = 0x18;

// Of the operational ones.
const COMMAND: u64 = 0x00;
const STATUS: u64 = 0x04;
const COMMAND_RING: u64 = 0x18;
const DEVICE_TABLE: u64 = 0x30;
const CONFIGURE: u64 = 0x38;
const PORTS: u64 = 0x400;

const RUN: u32 = 1 << 0;
const RESET: u32 = 1 << 1;
const HALTED: u32 = 1 << 0;
const HOST_ERROR: u32 = 1 << 2;
const NOT_READY: u32 = 1 << 11;

// Of the only group of events that is used.
const EVENTS: u64 = 0x20;
const TABLE_SIZE: u64 = 0x08;
const TABLE: u64 = 0x10;
const EVENTS_READ: u64 = 0x18;
const EVENTS_SEEN: u64 = 1 << 3;

// Of each port.
const IS_CONNECTED: u32 = 1 << 0;
const IS_ENABLED: u32 = 1 << 1;
const PORT_RESET: u32 = 1 << 4;
const IS_POWERED: u32 = 1 << 9;
/// What has changed. It is cleared by writing ones, and so is being enabled.
const PORT_CHANGES: u32 = 0x7F << 17;

// Kinds of messages in the rings.
const SETUP: u32 = 2;
const DATA: u32 = 3;
const END: u32 = 4;
const NORMAL: u32 = 1;
const STEADY: u32 = 5;
const ENABLE_SLOT: u32 = 9;
const DISABLE_SLOT: u32 = 10;
const SET_ADDRESS: u32 = 11;
const CONFIGURE_ENDPOINTS: u32 = 12;
const EVALUATE: u32 = 13;
const RESET_ENDPOINT: u32 = 14;
const STOP_ENDPOINT: u32 = 15;
const MOVE_ENDPOINT: u32 = 16;
const TRANSFER_EVENT: u32 = 32;
const COMMAND_EVENT: u32 = 33;
const PORT_EVENT: u32 = 34;

/// The data is inside the message itself.
const IMMEDIATE: u32 = 1 << 6;
const NOTIFY: u32 = 1 << 5;
const NOTIFY_IF_SHORT: u32 = 1 << 2;
const INWARDS: u32 = 1 << 16;

const SUCCESS: u8 = 1;
const STALLED: u8 = 6;
const SHORT: u8 = 13;
/// What it was told is not for how the endpoint is now.
const WRONG_STATE: u8 = 19;
/// It was stopped halfway; the second one, without saying how much was left.
const STOPPED: u8 = 26;
const STOPPED_SHORT: u8 = 28;

/// The control endpoint, which every device has.
const CONTROL: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Failure {
    NoMemory,
    /// The controller does not do what it is told.
    Silent,
    /// The transfer has gone wrong, with that code.
    Transfer(u8),
    /// What the device says of itself does not make sense.
    Nonsense,
    /// It is no longer plugged in.
    Gone,
    /// It has been reset: it has to be met again.
    Restarted,
}

impl From<OutOfMemory> for Failure {
    fn from(_: OutOfMemory) -> Self {
        Self::NoMemory
    }
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

/// Waits for something, which is usually very fast.
fn wait(milliseconds: i64, done: impl FnMut() -> bool) -> Result {
    /// 300 µs.
    const WITHOUT_YIELDING: i64 = 3_000;
    wait_awake(WITHOUT_YIELDING, milliseconds, done)
}

/// Without sleeping for that time, in tenths of a microsecond: a sleep lasts at least a tick.
fn wait_awake(awake: i64, milliseconds: i64, mut done: impl FnMut() -> bool) -> Result {
    const UNITS: i64 = 10_000;
    let start = time::uptime();
    loop {
        if done() {
            return Ok(());
        }
        match time::uptime() - start {
            passed if passed < awake => spin_loop(),
            passed if passed < milliseconds * UNITS => scheduler::sleep_ms(1),
            _ => return Err(Failure::Silent),
        }
    }
}

#[derive(Clone, Copy)]
struct Registers(u64);

impl Registers {
    fn read(self, register: u64) -> u32 {
        // SAFETY: the controller has mapped them, and nobody goes beyond their size.
        unsafe { ptr::read_volatile((self.0 + register) as *const u32) }
    }

    fn write(self, register: u64, value: u32) {
        // SAFETY: same as `read`.
        unsafe { ptr::write_volatile((self.0 + register) as *mut u32, value) };
    }

    fn write_address(self, register: u64, value: u64) {
        self.write(register, value as u32);
        self.write(register + 4, (value >> 32) as u32);
    }
}

/// How a transfer has ended.
#[derive(Clone, Copy)]
struct Ended {
    slot: u8,
    endpoint: u8,
    code: u8,
    /// The message that it speaks of.
    at: u64,
    /// Bytes that have not been transferred.
    rest: usize,
}

struct Slot {
    /// What the controller knows of the device, and where it is told what has to change.
    _device: Page,
    input: Page,
    control: Ring,
    data: Page,
    /// The endpoints that the controller has ready, by their index.
    ready: u32,
    /// The device has been told which configuration it has.
    is_configured: bool,
}

/// One of the endpoints of a device, as it says it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Endpoint {
    pub number: u8,
    pub is_in: bool,
    /// Bulk or, if not, interrupt.
    pub is_bulk: bool,
    pub packet: u16,
    pub interval: u8,
    /// It moves something at each fixed moment, whether it arrives well or not (isochronous): how many
    /// more packets go together, and how many more times.
    pub steady: Option<(u8, u8)>,
}

impl Endpoint {
    fn index(&self) -> u8 {
        self.number * 2 + self.is_in as u8
    }

    /// Its number, with the direction in the highest bit.
    pub fn address(&self) -> u8 {
        self.number | (self.is_in as u8) << 7
    }

    /// Tells the controller what it is like, and where its messages start.
    fn describe(&self, input: &Page, size: usize, speed: Speed, start: u64) {
        const TRIES: u32 = 3;
        const STEADY: u32 = 1;
        const BULK: u32 = 2;
        const INTERRUPT: u32 = 3;
        const OF_INPUT: u32 = 4;
        let kind = match self.steady {
            Some(_) => STEADY,
            None if self.is_bulk => BULK,
            None => INTERRUPT,
        };
        let kind = if self.is_in { kind | OF_INPUT } else { kind };
        let interval = match speed {
            _ if self.is_bulk => 0,
            _ if self.steady.is_some() => self.moment(speed),
            Speed::High | Speed::Super => u32::from(self.interval.clamp(1, 16)) - 1,
            // In milliseconds: the power of two of eighths of a millisecond that does not exceed it.
            _ => u32::from(self.interval.max(1)).ilog2() + 3,
        };
        let packet = u32::from(self.packet & 0x7FF);
        let at = size * (usize::from(self.index()) + 1);
        // What is lost at its moment is not tried again.
        let (burst, times) = self.steady.unwrap_or((0, 0));
        let tries = if self.steady.is_some() { 0 } else { TRIES };
        let load = self.load() as u32;
        input.write(at, interval << 16 | u32::from(times) << 8);
        input.write(
            at + 4,
            tries << 1 | kind << 3 | u32::from(burst) << 8 | packet << 16,
        );
        input.write(at + 8, start);
        let (most, usual) = match (self.is_bulk, self.steady) {
            (true, _) => (0, packet),
            (_, None) => (packet, packet),
            (_, Some(_)) => (load, load),
        };
        input.write(at + 16, most << 16 | usual);
    }

    /// Of one of fixed moments, how often they are: the power of two of eighths of a millisecond.
    fn moment(&self, speed: Speed) -> u32 {
        let own = u32::from(self.interval.clamp(1, 16)) - 1;
        match speed {
            Speed::High | Speed::Super => own,
            _ => own + 3,
        }
    }

    /// The same, in tenths of a microsecond.
    pub fn time_of_moment(&self, speed: Speed) -> i64 {
        1250 << self.moment(speed)
    }

    /// What it moves at most in each moment.
    pub fn load(&self) -> usize {
        let (burst, times) = self.steady.unwrap_or((0, 0));
        usize::from(self.packet & 0x7FF) * (usize::from(burst) + 1) * (usize::from(times) + 1)
    }
}

pub struct Controller {
    operational: Registers,
    doorbells: Registers,
    events_at: Registers,
    context_size: usize,
    pub port_count: u8,
    commands: Ring,
    events: Area,
    next_event: usize,
    event_cycle: u32,
    table: Page,
    /// Those that the controller asks for itself, and where its events are.
    _own: Vec<Page>,
    slots: BTreeMap<u8, Slot>,
    ended: VecDeque<Ended>,
    answer: Option<(u8, u8)>,
    /// Something has been plugged in or unplugged.
    pub has_changes: bool,
    /// Many requests in a row are going to be made: it does not sleep while it waits for each one.
    pub is_hurried: bool,
    /// In milliseconds, what a device is given to answer a request.
    pub patience: i64,
}

/// The usual one.
pub const PATIENCE: i64 = 1000;

/// A camera leaves eight in each millisecond, and nobody looks at them in ten.
const EVENT_COUNT: usize = 2048;

impl Controller {
    /// The `number` is only so that each one has its place. If it fails, `stage` says at what.
    pub fn start(device: Device, number: u64, stage: &mut &'static str) -> Result<Self> {
        *stage = "región de memoria";
        let phys = device.memory(0).ok_or(Failure::Nonsense)?;
        let base = USB_BASE + number * REGISTERS_SIZE;
        device.enable();
        map_in_place(base, phys, REGISTERS_SIZE)?;
        *stage = "registros";
        let registers = Registers(base);
        let abilities = registers.read(ABILITIES);
        let place = |offset: u32| match u64::from(offset) {
            offset if offset + 0x1000 <= REGISTERS_SIZE => Ok(Registers(base + offset)),
            _ => Err(Failure::Nonsense),
        };
        let operational = place(registers.read(0) & 0xFF)?;
        let doorbells = place(registers.read(DOORBELLS) & !3)?;
        let runtime = place(registers.read(RUNTIME) & !0x1F)?;
        Self::take_over(registers, abilities);

        let status = |bit: u32, value: u32| wait(1000, || operational.read(STATUS) & bit == value);
        *stage = "parada";
        operational.write(COMMAND, operational.read(COMMAND) & !RUN);
        status(HALTED, HALTED)?;
        *stage = "reinicio";
        operational.write(COMMAND, RESET);
        wait(1000, || operational.read(COMMAND) & RESET == 0)?;
        status(NOT_READY, 0)?;

        *stage = "memoria";
        let has_64_bits = abilities & 1 != 0;
        let page = || Page::new(has_64_bits);
        let counts = registers.read(COUNTS);
        let slot_count = counts & 0xFF;
        operational.write(CONFIGURE, slot_count);
        let table = page()?;
        let mut own = Vec::new();
        // Pages that it wants for itself.
        let more = registers.read(MORE_COUNTS);
        let wanted = (more >> 21 & 0x1F) << 5 | more >> 27;
        if wanted > 0 {
            let list = page()?;
            for at in 0..wanted.min(512) as usize {
                let one = page()?;
                list.write(at * 8, one.phys());
                own.push(one);
            }
            table.write(0, list.phys());
            own.push(list);
        }
        operational.write_address(DEVICE_TABLE, table.phys());
        let commands = Ring::new(has_64_bits)?;
        operational.write_address(COMMAND_RING, commands.start());
        let events = Area::new(EVENT_COUNT * 16, has_64_bits)?;
        let segments = page()?;
        segments.write(0, events.phys());
        segments.write(8, EVENT_COUNT as u64);
        let events_at = Registers(runtime.0 + EVENTS);
        events_at.write(TABLE_SIZE, 1);
        events_at.write_address(EVENTS_READ, events.phys());
        events_at.write_address(TABLE, segments.phys());
        own.push(segments);
        fence(Ordering::SeqCst);
        *stage = "puesta en marcha";
        operational.write(COMMAND, RUN);
        status(HALTED, 0)?;
        Ok(Self {
            operational,
            doorbells,
            events_at,
            context_size: if abilities & 1 << 2 != 0 { 64 } else { 32 },
            port_count: (counts >> 24) as u8,
            commands,
            events,
            next_event: 0,
            event_cycle: 1,
            table,
            _own: own,
            slots: BTreeMap::new(),
            ended: VecDeque::new(),
            answer: None,
            has_changes: true,
            is_hurried: false,
            patience: PATIENCE,
        })
    }

    /// Until now it may have been used by the firmware, to pretend that there is a PS/2 keyboard.
    fn take_over(registers: Registers, abilities: u32) {
        const LEGACY: u32 = 1;
        const THEIRS: u32 = 1 << 16;
        const OURS: u32 = 1 << 24;
        /// Whether it wants to be told, which is no longer needed, and what it has been told.
        const NOTICES: u32 = 0x1F_1FEE;
        const TOLD: u32 = 0b111 << 29;
        let mut at = u64::from(abilities >> 16) * 4;
        while at != 0 && at < REGISTERS_SIZE - 8 {
            let value = registers.read(at);
            if value & 0xFF == LEGACY {
                registers.write(at, value | OURS);
                // One that does not let go is not going to.
                _ = wait(1000, || registers.read(at) & THEIRS == 0);
                let notices = registers.read(at + 4) & NOTICES;
                registers.write(at + 4, notices | TOLD);
                return;
            }
            let next = u64::from(value >> 8 & 0xFF) * 4;
            at = if next == 0 { 0 } else { at + next };
        }
    }

    /// It no longer does anything, nor touches the memory. It cannot be used again.
    pub fn stop(&mut self, device: Device) {
        self.operational
            .write(COMMAND, self.operational.read(COMMAND) & !RUN);
        // One that does not answer stops reaching the memory all the same.
        _ = wait(1000, || self.operational.read(STATUS) & HALTED != 0);
        device.disable();
        self.slots.clear();
    }

    /// Whether it still works. One that is unplugged reads as all ones.
    pub fn is_alive(&self) -> bool {
        self.operational.read(STATUS) & (HOST_ERROR | HALTED) == 0
    }

    /// How the controller sees an endpoint, to say it when something fails: its state and where it is.
    pub fn state(&self, number: u8, endpoint: Endpoint) -> Option<(u32, u64)> {
        let at = self.context_size * usize::from(endpoint.index());
        let device = &self.slots.get(&number)?._device;
        Some((device.read::<u32>(at) & 7, device.read::<u64>(at + 8)))
    }

    /// The last things that it has said, to say them when something fails.
    pub fn last_events(&self) -> Vec<[u32; 4]> {
        let from = self.next_event.saturating_sub(12);
        let word = |at: usize, which: usize| self.events.read::<u32>(at * 16 + which * 4);
        (from..self.next_event)
            .map(|at| [0, 1, 2, 3].map(|which| word(at, which)))
            .collect()
    }

    /// Looks at what has happened since the last time.
    pub fn poll(&mut self) {
        let mut has_read = false;
        loop {
            let at = self.next_event * 16;
            let control = self.events.read::<u32>(at + 12);
            if control & 1 != self.event_cycle {
                break;
            }
            fence(Ordering::Acquire);
            let status = self.events.read::<u32>(at + 8);
            let (code, slot) = ((status >> 24) as u8, (control >> 24) as u8);
            match control >> 10 & 0x3F {
                TRANSFER_EVENT => self.ended.push_back(Ended {
                    slot,
                    endpoint: (control >> 16 & 0x1F) as u8,
                    code,
                    at: self.events.read::<u64>(at),
                    rest: (status & 0xFF_FFFF) as usize,
                }),
                COMMAND_EVENT => self.answer = Some((code, slot)),
                PORT_EVENT => self.has_changes = true,
                _ => {}
            }
            self.next_event += 1;
            if self.next_event == EVENT_COUNT {
                self.next_event = 0;
                self.event_cycle ^= 1;
            }
            has_read = true;
        }
        if has_read {
            let next = self.events.phys() + self.next_event as u64 * 16;
            self.events_at
                .write_address(EVENTS_READ, next | EVENTS_SEEN);
        }
    }

    fn ring(&self, slot: u8, endpoint: u8) {
        fence(Ordering::SeqCst);
        self.doorbells.write(u64::from(slot) * 4, endpoint.into());
    }

    /// Tells the controller something and waits for it to do it. Returns the slot it speaks of.
    fn command(&mut self, address: u64, kind: u32, rest: u32) -> Result<u8> {
        self.poll();
        self.answer = None;
        self.commands.push(address, 0, kind << 10 | rest);
        self.ring(0, 0);
        wait(2000, || {
            self.poll();
            self.answer.is_some()
        })?;
        match self.answer.take() {
            Some((SUCCESS, slot)) => Ok(slot),
            Some((code, _)) => Err(Failure::Transfer(code)),
            None => Err(Failure::Silent),
        }
    }

    fn take(&mut self, slot: u8, endpoint: u8) -> Option<Ended> {
        let is_it = |ended: &Ended| (ended.slot, ended.endpoint) == (slot, endpoint);
        let at = self.ended.iter().position(is_it)?;
        self.ended.remove(at)
    }

    fn port(port: u8) -> u64 {
        PORTS + u64::from(port - 1) * 0x10
    }

    /// Whether there is something in a port, which start at one, and whether that has changed.
    pub fn look(&mut self, port: u8) -> (bool, bool) {
        const CONNECTION_CHANGE: u32 = 1 << 17;
        let register = Self::port(port);
        let value = self.operational.read(register);
        if value & PORT_CHANGES != 0 {
            let kept = value & !IS_ENABLED;
            self.operational.write(register, kept);
        }
        (value & IS_CONNECTED != 0, value & CONNECTION_CHANGE != 0)
    }

    /// Leaves the device of one of the ports of the computer ready to be talked to, and says how fast it
    /// goes.
    pub fn reset(&mut self, port: u8) -> Result<Speed> {
        let register = Self::port(port);
        let operational = self.operational;
        let keep = |value: u32| value & !(IS_ENABLED | PORT_CHANGES);
        // The fastest ones are ready on their own, but perhaps halfway through something that the firmware
        // was doing with them, such as starting from there.
        operational.write(
            register,
            keep(operational.read(register)) | IS_POWERED | PORT_RESET,
        );
        wait(500, || {
            let value = operational.read(register);
            value & PORT_RESET == 0 && value & (IS_ENABLED | IS_CONNECTED) != IS_CONNECTED
        })?;
        // What the device needs to recover.
        scheduler::sleep_ms(10);
        let value = operational.read(register);
        operational.write(register, value & !IS_ENABLED);
        let speeds = [Speed::Full, Speed::Low, Speed::High, Speed::Super];
        let number = value >> 10 & 0xF;
        match value & IS_ENABLED {
            0 => Err(Failure::Silent),
            // Those that go even faster are treated in the same way.
            _ => Ok(speeds
                .into_iter()
                .find(|&speed| speed as u32 == number)
                .unwrap_or(Speed::Super)),
        }
    }

    /// Gives a device its place. The number returned is the one it is known by.
    pub fn open(&mut self, place: &Place, speed: Speed) -> Result<u8> {
        let number = self.command(0, ENABLE_SLOT, 0)?;
        match self.address(number, place, speed) {
            Ok(()) => Ok(number),
            Err(error) => {
                self.close(number);
                Err(error)
            }
        }
    }

    fn address(&mut self, number: u8, place: &Place, speed: Speed) -> Result {
        const CONTROL_KIND: u32 = 4;
        const TRIES: u32 = 3;
        let slot = Slot {
            _device: Page::new(true)?,
            input: Page::new(true)?,
            control: Ring::new(true)?,
            data: Page::new(true)?,
            ready: 0,
            is_configured: false,
        };
        self.table.write(number as usize * 8, slot._device.phys());
        let size = self.context_size;
        let packet = match speed {
            Speed::Low | Speed::Full => 8,
            Speed::High => 64,
            Speed::Super => 512,
        };
        let input = &slot.input;
        // Both the device and its control endpoint change.
        input.write(4, 0b11u32);
        input.write(size, place.route | (speed as u32) << 20 | 1 << 27);
        input.write(size + 4, u32::from(place.port) << 16);
        if let Some(one) = place.translator
            && speed.is_slow()
        {
            input.write(size + 8, u32::from(one.slot) | u32::from(one.port) << 8);
        }
        input.write(size * 2 + 4, TRIES << 1 | CONTROL_KIND << 3 | packet << 16);
        input.write(size * 2 + 8, slot.control.start());
        input.write(size * 2 + 16, 8u32);
        let address = input.phys();
        self.slots.insert(number, slot);
        self.command(address, SET_ADDRESS, u32::from(number) << 24)?;
        scheduler::sleep_ms(2);
        if speed == Speed::Full {
            // It is not known how much it takes at once until it says so.
            let mut start = [0; 8];
            self.control(number, [0x80, 6, 0, 1, 0, 0, 8, 0], &mut start)?;
            let packet = u32::from(start[7]);
            if ![8, 16, 32, 64].contains(&packet) {
                return Err(Failure::Nonsense);
            }
            let slot = self.slots.get(&number).ok_or(Failure::Nonsense)?;
            slot.input.write(4, 0b10u32);
            slot.input
                .write(size * 2 + 4, TRIES << 1 | CONTROL_KIND << 3 | packet << 16);
            self.command(address, EVALUATE, u32::from(number) << 24)?;
        }
        Ok(())
    }

    /// The device is no longer there, or is not wanted. Returns whether the controller has let go of
    /// its memory: if it does not say so, it cannot be given back.
    pub fn close(&mut self, number: u8) -> bool {
        let is_done = self
            .command(0, DISABLE_SLOT, u32::from(number) << 24)
            .is_ok();
        let slot = self.slots.remove(&number);
        if is_done {
            self.table.write(number as usize * 8, 0u64);
        } else {
            core::mem::forget(slot);
        }
        self.ended.retain(|ended| ended.slot != number);
        is_done
    }

    /// Asks a device something, or tells it, through the control endpoint. The direction and the size
    /// are in the request itself. Returns how many bytes there have been.
    pub fn control(&mut self, number: u8, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        let is_in = request[0] & 0x80 != 0;
        let size = data.len().min(PAGE_SIZE as usize);
        let slot = self.slots.get_mut(&number).ok_or(Failure::Nonsense)?;
        let way = if is_in { INWARDS } else { 0 };
        let stages = if size == 0 { 0 } else { 2 + is_in as u32 };
        slot.control.push(
            u64::from_le_bytes(request),
            8,
            SETUP << 10 | IMMEDIATE | stages << 16,
        );
        if size > 0 {
            if !is_in {
                slot.data.copy_from(0, &data[..size]);
            }
            let phys = slot.data.phys();
            slot.control
                .push(phys, size as u32, DATA << 10 | way | NOTIFY_IF_SHORT);
        }
        // The end goes the other way.
        let back = if is_in && size > 0 { 0 } else { INWARDS };
        slot.control.push(0, 0, END << 10 | back | NOTIFY);
        while self.take(number, CONTROL).is_some() {}
        self.ring(number, CONTROL);
        let mut done = size;
        /// 300 µs, and 10 ms.
        const AWAKE: [i64; 2] = [3_000, 100_000];
        let awake = AWAKE[usize::from(self.is_hurried)];
        loop {
            let mut ended = None;
            wait_awake(awake, self.patience, || {
                self.poll();
                ended = self.take(number, CONTROL);
                ended.is_some()
            })?;
            match ended {
                Some(ended) if ended.code == SHORT => done = size - ended.rest.min(size),
                Some(ended) if ended.code == SUCCESS => break,
                Some(ended) => {
                    self.revive(number, CONTROL)?;
                    return Err(Failure::Transfer(ended.code));
                }
                None => return Err(Failure::Silent),
            }
        }
        if is_in {
            let slot = self.slots.get(&number).ok_or(Failure::Nonsense)?;
            slot.data.copy_to(0, &mut data[..done]);
        }
        Ok(done)
    }

    /// The control endpoint works again after an error, from what is queued from now on.
    fn revive(&mut self, number: u8, endpoint: u8) -> Result {
        let slot = self.slots.get(&number).ok_or(Failure::Nonsense)?;
        let next = slot.control.next();
        self.restart(number, endpoint, next)
    }

    fn restart(&mut self, number: u8, endpoint: u8, next: u64) -> Result {
        let which = u32::from(number) << 24 | u32::from(endpoint) << 16;
        // One that was only stopped does not need it.
        match self.command(0, RESET_ENDPOINT, which) {
            Ok(_) | Err(Failure::Transfer(WRONG_STATE)) => {}
            Err(error) => return Err(error),
        }
        self.command(next, MOVE_ENDPOINT, which).map(drop)
    }

    /// Prepares the endpoints of a device, once it has been told which configuration it has. Of a hub,
    /// the controller has to know what it is like.
    pub fn configure(
        &mut self,
        number: u8,
        speed: Speed,
        endpoints: &[Endpoint],
        hub: Option<&Hub>,
    ) -> Result<Vec<Pipe>> {
        self.reconfigure(number, speed, &[], endpoints, hub)
    }

    /// The same, letting go first of some of those that were ready, by their address. What they had
    /// halfway is lost.
    pub fn reconfigure(
        &mut self,
        number: u8,
        speed: Speed,
        dropped: &[u8],
        endpoints: &[Endpoint],
        hub: Option<&Hub>,
    ) -> Result<Vec<Pipe>> {
        let mut gone = 0u32;
        for address in dropped {
            gone |= 1 << ((address & 0xF) * 2 + (address >> 7));
        }
        let size = self.context_size;
        let slot = self.slots.get(&number).ok_or(Failure::Nonsense)?;
        let gone = gone & slot.ready;
        let mut pipes = Vec::new();
        let mut added = 0u32;
        for &endpoint in endpoints {
            let index = endpoint.index();
            if !(2..32).contains(&index) || (added | slot.ready & !gone) >> index & 1 != 0 {
                return Err(Failure::Nonsense);
            }
            added |= 1 << index;
            let pipe = Pipe::new(number, endpoint)?;
            endpoint.describe(&slot.input, size, speed, pipe.ring.start());
            pipes.push(pipe);
        }
        if let Some(hub) = hub {
            const IS_HUB: u32 = 1 << 26;
            let more = |at: usize, value: u32| {
                let known = slot.input.read::<u32>(size + at);
                slot.input.write(size + at, known | value);
            };
            more(0, IS_HUB);
            more(4, u32::from(hub.count) << 24);
            more(8, u32::from(hub.think) << 16);
        }
        self.change(number, gone, added)?;
        Ok(pipes)
    }

    /// Lets go of some endpoints, and gets ready those that have just been described.
    fn change(&mut self, number: u8, gone: u32, added: u32) -> Result {
        let size = self.context_size;
        let slot = self.slots.get_mut(&number).ok_or(Failure::Nonsense)?;
        let ready = slot.ready & !gone | added;
        slot.input.write(0, gone);
        slot.input.write(4, added | 1);
        // How many there are, up to the last one. That of control is always there.
        let last = (ready | 1 << CONTROL).ilog2();
        let first = slot.input.read::<u32>(size) & !(0x1F << 27);
        slot.input.write(size, first | last << 27);
        let address = slot.input.phys();
        self.command(address, CONFIGURE_ENDPOINTS, u32::from(number) << 24)?;
        if let Some(slot) = self.slots.get_mut(&number) {
            slot.ready = ready;
        }
        let is_gone = |one: &Ended| one.slot == number && gone >> one.endpoint & 1 != 0;
        self.ended.retain(|one| !is_gone(one));
        Ok(())
    }

    /// Tells a device which configuration it has. Zero is none.
    pub fn set_configuration(&mut self, number: u8, configuration: u8) -> Result {
        self.control(number, [0, 9, configuration, 0, 0, 0, 0, 0], &mut [])?;
        if let Some(slot) = self.slots.get_mut(&number) {
            slot.is_configured = configuration != 0;
        }
        Ok(())
    }

    pub fn is_configured(&self, number: u8) -> bool {
        self.slots.get(&number).is_some_and(|one| one.is_configured)
    }

    /// The device has not answered through the control endpoint: it is no longer waited for.
    pub fn give_up(&mut self, number: u8) -> Result {
        self.halt(number, CONTROL)?;
        while self.take(number, CONTROL).is_some() {}
        self.revive(number, CONTROL)
    }

    /// The controller leaves an endpoint where it is. Returns whether it was working.
    fn halt(&mut self, number: u8, endpoint: u8) -> Result<bool> {
        let which = u32::from(number) << 24 | u32::from(endpoint) << 16;
        let is_done = match self.command(0, STOP_ENDPOINT, which) {
            Ok(_) => true,
            Err(Failure::Transfer(WRONG_STATE)) => false,
            Err(error) => return Err(error),
        };
        self.poll();
        Ok(is_done)
    }

    /// Which of the moments of the bus this is, as USB counts them: one in each millisecond.
    pub fn frame(&self) -> u32 {
        const MOMENTS_IN_EACH: u32 = 8;
        let base = self.events_at.0 - EVENTS;
        Registers(base).read(0) / MOMENTS_IN_EACH
    }
}

/// How a transfer has ended, for those who look at it themselves.
pub enum Ending {
    /// What has not been moved.
    Done(usize),
    Failed(u8),
}

/// How something for a fixed moment has ended.
pub enum Landing {
    Well,
    /// Its moment went by, and that of the ones before it.
    Missed,
    Failed(u8),
}

/// Pages with the buffers of a bulk endpoint, one each. Those of the others share a single one.
const BULK_PAGES: usize = 8;

/// An endpoint with its buffers.
pub struct Pipe {
    slot: u8,
    endpoint: Endpoint,
    ring: Ring,
    pages: Vec<Page>,
    /// Buffers that there are, and how much each one takes up.
    count: usize,
    room: usize,
    /// The first one of those that the controller has, and how many there are.
    first: usize,
    queued: usize,
    /// All its buffers are always waiting for data.
    is_listening: bool,
    /// The device has refused what was last asked of it.
    has_refused: bool,
}

impl Pipe {
    fn new(slot: u8, endpoint: Endpoint) -> Result<Self> {
        /// Of messages: a thousand moments.
        const LONG: usize = 4;
        let is_steady = endpoint.steady.is_some();
        let packet = usize::from(endpoint.packet & 0x7FF);
        // What goes out through one of interrupts can be longer than its packets.
        let (pages, room) = match endpoint.is_bulk || !endpoint.is_in {
            // Whoever uses them brings their memory.
            _ if is_steady => (0, PAGE_SIZE as usize),
            true => (BULK_PAGES, PAGE_SIZE as usize),
            false => (1, packet.next_power_of_two().max(64)),
        };
        let count = pages * (PAGE_SIZE as usize / room);
        let pages: core::result::Result<_, _> = (0..pages).map(|_| Page::new(true)).collect();
        Ok(Self {
            slot,
            endpoint,
            ring: Ring::long(if is_steady { LONG } else { 1 }, true)?,
            pages: pages?,
            count,
            room,
            first: 0,
            queued: 0,
            is_listening: false,
            has_refused: false,
        })
    }

    /// Gives it more buffers, a page for each one, also if it is one of interrupts. It cannot be in use yet.
    pub fn enlarge(&mut self, count: usize) -> core::result::Result<(), OutOfMemory> {
        assert!(self.queued == 0);
        self.room = PAGE_SIZE as usize;
        while self.pages.len() < count {
            self.pages.push(Page::new(true)?);
        }
        self.count = self.pages.len();
        Ok(())
    }

    /// What is asked for each time: whole packets, and only one if they do not have a page for each.
    fn size(&self) -> usize {
        let packet = usize::from(self.endpoint.packet & 0x7FF).max(1);
        match self.room == PAGE_SIZE as usize {
            true => PAGE_SIZE as usize / packet * packet,
            false => packet,
        }
    }

    /// The page of a buffer, and where it is in it.
    fn place(&self, buffer: usize) -> (&Page, usize) {
        let at = buffer % self.count * self.room;
        (
            &self.pages[at / PAGE_SIZE as usize],
            at % PAGE_SIZE as usize,
        )
    }

    fn queue(&mut self, size: usize) {
        let (page, at) = self.place(self.first + self.queued);
        let phys = page.phys() + at as u64;
        let kind = NORMAL << 10 | NOTIFY | NOTIFY_IF_SHORT;
        self.ring.push(phys, size as u32, kind);
        self.queued += 1;
    }

    /// Its number, with the direction in the highest bit.
    pub fn address(&self) -> u8 {
        self.endpoint.address()
    }

    pub fn packet(&self) -> usize {
        usize::from(self.endpoint.packet & 0x7FF).max(1)
    }

    /// From now on, whatever the device has to say is received.
    pub fn listen(&mut self, controller: &Controller) {
        self.is_listening = self.endpoint.is_in;
        self.fill(controller);
    }

    /// Asks for something once, for the devices that only want to be asked when they have it.
    pub fn ask(&mut self, controller: &Controller) {
        self.queue(self.size());
        controller.ring(self.slot, self.endpoint.index());
    }

    fn fill(&mut self, controller: &Controller) {
        if self.is_listening {
            while self.queued < self.count {
                self.queue(self.size());
            }
            controller.ring(self.slot, self.endpoint.index());
        }
    }

    /// The next thing that has arrived.
    pub fn receive(&mut self, controller: &mut Controller) -> Result<Option<Vec<u8>>> {
        let Some(ended) = self.next_ended(controller)? else {
            return Ok(None);
        };
        let size = self.size() - ended.rest.min(self.size());
        let mut data = alloc::vec![0; size];
        let (page, at) = self.place(self.first + self.count - 1);
        page.copy_to(at, &mut data);
        self.fill(controller);
        Ok(Some(data))
    }

    /// Sends something, if there is room for it.
    pub fn send(&mut self, controller: &mut Controller, data: &[u8]) -> Result<bool> {
        while self.next_ended(controller)?.is_some() {}
        if self.queued == self.count || data.len() > self.room {
            return Ok(false);
        }
        let (page, at) = self.place(self.first + self.queued);
        page.copy_from(at, data);
        self.queue(data.len());
        controller.ring(self.slot, self.endpoint.index());
        Ok(true)
    }

    /// Whether everything that has been sent has got there.
    pub fn is_sent(&mut self, controller: &mut Controller) -> Result<bool> {
        while self.next_ended(controller)?.is_some() {}
        Ok(self.queued == 0)
    }

    /// Moves memory of whoever calls, up to 64 KB and without crossing a multiple of that.
    pub fn transfer(&mut self, controller: &Controller, phys: u64, size: usize) {
        self.has_refused = false;
        self.queued += 1;
        let kind = NORMAL << 10 | NOTIFY | NOTIFY_IF_SHORT;
        self.ring.push(phys, size as u32, kind);
        controller.ring(self.slot, self.endpoint.index());
    }

    /// Something for the next moment that is free. Returns how `landed` will call it. It is not started
    /// until `go`.
    pub fn push_steady(&mut self, phys: u64, size: usize) -> u64 {
        const AS_SOON_AS_POSSIBLE: u32 = 1 << 31;
        let (burst, _) = self.endpoint.steady.unwrap_or((0, 0));
        let together = usize::from(burst) + 1;
        let packets = size.div_ceil(self.packet()).max(1);
        let more_bursts = (packets.div_ceil(together) - 1) as u32;
        let last = ((packets - 1) % together) as u32;
        let kind = STEADY << 10 | NOTIFY | NOTIFY_IF_SHORT | AS_SOON_AS_POSSIBLE;
        let at = self.ring.next() & !1;
        self.ring
            .push(phys, size as u32, kind | more_bursts << 7 | last << 16);
        at
    }

    pub fn go(&self, controller: &Controller) {
        controller.ring(self.slot, self.endpoint.index());
    }

    /// The next one of those that has ended: which one, how, and how much has not been moved.
    pub fn landed(&self, controller: &mut Controller) -> Option<(u64, Landing, usize)> {
        /// There was nothing to do at some moment. They speak of nobody.
        const NOTHING_TO_DO: [u8; 2] = [14, 15];
        const MISSED: u8 = 23;
        loop {
            let ended = controller.take(self.slot, self.endpoint.index())?;
            let how = match ended.code {
                code if NOTHING_TO_DO.contains(&code) => continue,
                STOPPED..=STOPPED_SHORT => continue,
                SUCCESS | SHORT => Landing::Well,
                MISSED => Landing::Missed,
                code => Landing::Failed(code),
            };
            return Some((ended.at, how, ended.rest));
        }
    }

    pub fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// If that has ended, how much has not been moved.
    pub fn transferred(&mut self, controller: &mut Controller) -> Result<Option<usize>> {
        Ok(self.next_ended(controller)?.map(|ended| ended.rest))
    }

    /// Whether the device has refused it, and that is why it does not end.
    pub fn take_refusal(&mut self) -> bool {
        core::mem::take(&mut self.has_refused)
    }

    /// How what was last asked for has ended, for those who want to know it. After an error, nothing
    /// else moves until `renew`.
    pub fn ending(&mut self, controller: &mut Controller) -> Option<Ending> {
        let ended = controller.take(self.slot, self.endpoint.index())?;
        self.queued = self.queued.saturating_sub(1);
        Some(match ended.code {
            SUCCESS | SHORT => Ending::Done(ended.rest),
            code => Ending::Failed(code),
        })
    }

    /// Nobody wants what was last asked for any more. Returns how much was not moved, if it is known.
    pub fn cancel(&mut self, controller: &mut Controller) -> Result<Option<usize>> {
        let index = self.endpoint.index();
        controller.halt(self.slot, index)?;
        let mut rest = None;
        while let Some(ended) = controller.take(self.slot, index) {
            if [SUCCESS, SHORT, STOPPED, STOPPED_SHORT].contains(&ended.code) {
                rest = Some(ended.rest);
            }
        }
        self.queued = 0;
        controller.restart(self.slot, index, self.ring.next())?;
        Ok(rest)
    }

    /// The controller starts again with this endpoint as if it were new. The device has to do the same
    /// (`clear_halt`): both count the packets.
    pub fn renew(&mut self, controller: &mut Controller, speed: Speed) -> Result {
        let index = self.endpoint.index();
        controller.halt(self.slot, index)?;
        while controller.take(self.slot, index).is_some() {}
        self.queued = 0;
        controller.restart(self.slot, index, self.ring.next())?;
        // One that had not failed still remembers where it was.
        let size = controller.context_size;
        let slot = controller.slots.get(&self.slot).ok_or(Failure::Nonsense)?;
        let start = self.ring.next();
        self.endpoint.describe(&slot.input, size, speed, start);
        controller.change(self.slot, 1 << index, 1 << index)
    }

    /// Tells the device that it can go on after having refused something.
    pub fn clear_halt(&self, controller: &mut Controller) -> Result {
        const CLEAR_HALT: [u8; 4] = [0x02, 1, 0, 0];
        let [a, b, c, d] = CLEAR_HALT;
        let request = [a, b, c, d, self.address(), 0, 0, 0];
        controller.control(self.slot, request, &mut []).map(drop)
    }

    fn next_ended(&mut self, controller: &mut Controller) -> Result<Option<Ended>> {
        let index = self.endpoint.index();
        let Some(ended) = controller.take(self.slot, index) else {
            return Ok(None);
        };
        match ended.code {
            SUCCESS | SHORT => {
                self.first = (self.first + 1) % self.count;
                self.queued = self.queued.saturating_sub(1);
                Ok(Some(ended))
            }
            // It says that it cannot. It is told that it is known, and starts again.
            STALLED => {
                controller.restart(self.slot, index, self.ring.next())?;
                self.clear_halt(controller)?;
                self.queued = 0;
                self.has_refused = true;
                self.fill(controller);
                Ok(None)
            }
            code => Err(Failure::Transfer(code)),
        }
    }
}
