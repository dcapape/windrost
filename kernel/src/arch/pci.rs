//! PCI bus, through the classic configuration ports.

use super::port::{inl, outb, outl, outw};
use crate::sync::SpinLock;
use comun::device::Region;

const ADDRESS: u16 = 0xCF8;
const DATA: u16 = 0xCFC;

const COMMAND: u8 = 0x04;
const COMMAND_PORTS: u32 = 1 << 0;
const COMMAND_MEMORY: u32 = 1 << 1;
const COMMAND_BUS_MASTER: u32 = 1 << 2;
const COMMAND_SILENT: u32 = 1 << 10;
const FIRST_BAR: u8 = 0x10;
const CONFIGURATION: usize = 256;

/// Of the address: that something is being asked for.
const ENABLED: u32 = 1 << 31;

/// The two ports are always used together.
static PORTS: SpinLock<()> = SpinLock::new(());

/// A function of a device.
#[derive(Clone, Copy)]
pub struct Device(u32);

impl Device {
    pub fn read(self, register: u8) -> u32 {
        let _lock = PORTS.lock();
        // SAFETY: reading the configuration does not change the device.
        unsafe {
            outl(ADDRESS, self.0 | register as u32);
            inl(DATA)
        }
    }

    /// As the driver of the Radeon knows it: bus, device and function, from bit 8 on.
    pub fn tag(self) -> u32 {
        self.0 & !ENABLED
    }

    /// The opposite of `tag`.
    pub fn from_tag(number: u32) -> Self {
        Self(number & 0x00FF_FF00 | ENABLED)
    }

    pub fn write(self, register: u8, value: u32) {
        let _lock = PORTS.lock();
        // SAFETY: only the functions below use it, for what they say, and the graphics driver, with
        // its card.
        unsafe {
            outl(ADDRESS, self.0 | register as u32);
            outl(DATA, value);
        }
    }

    /// The one that has those three numbers, if it is there.
    pub fn at(number: u32) -> Option<Self> {
        let device = Self(1 << 31 | (number & 0xFFFF) << 8);
        (device.id().0 != 0xFFFF).then_some(device)
    }

    /// Part of its configuration, which is 256 bytes long. Returns how much there was.
    pub fn read_bytes(self, from: usize, target: &mut [u8]) -> usize {
        let mut count = 0;
        for (at, byte) in (from..CONFIGURATION).zip(target) {
            *byte = self.read(at as u8 & !3).to_le_bytes()[at % 4];
            count += 1;
        }
        count
    }

    /// The registers next to what is written, which may do something when they are written, are not
    /// touched. Returns how much fitted.
    pub fn write_bytes(self, from: usize, data: &[u8]) -> usize {
        let count = data.len().min(CONFIGURATION.saturating_sub(from));
        let mut at = 0;
        while at < count {
            let (place, left) = (from + at, count - at);
            let size = match place % 4 {
                0 if left >= 4 => 4,
                0 | 2 if left >= 2 => 2,
                _ => 1,
            };
            let _lock = PORTS.lock();
            let port = DATA + place as u16 % 4;
            // SAFETY: whoever asks for it knows what it does to its device.
            unsafe {
                outl(ADDRESS, self.0 | place as u32 & 0xFC);
                match data[at..at + size] {
                    [a, b, c, d] => outl(port, u32::from_le_bytes([a, b, c, d])),
                    [a, b] => outw(port, u16::from_le_bytes([a, b])),
                    [a, ..] => outb(port, a),
                    [] => {}
                }
            }
            at += size;
        }
        count
    }

    /// Bus, device and function, as they are usually written.
    pub fn place(self) -> impl core::fmt::Display {
        let Self(place) = self;
        let (bus, device, function) = (place >> 16 & 0xFF, place >> 11 & 0x1F, place >> 8 & 7);
        core::fmt::from_fn(move |f| write!(f, "{bus:02x}:{device:02x}.{function}"))
    }

    /// Vendor and model.
    pub fn id(self) -> (u16, u16) {
        let id = self.read(0);
        (id as u16, (id >> 16) as u16)
    }

    /// Class and subclass, and the programming interface.
    pub fn class(self) -> (u16, u8) {
        let class = self.read(0x08);
        ((class >> 16) as u16, (class >> 8) as u8)
    }

    /// The same three numbers as in `comun::device::Device::place`.
    pub fn number(self) -> u32 {
        self.0 >> 8 & 0xFFFF
    }

    /// The three numbers of its class, and its revision.
    pub fn whole_class(self) -> (u32, u8) {
        let class = self.read(0x08);
        (class >> 8, class as u8)
    }

    /// Who has made the card, and which one it is, if it says so.
    pub fn subsystem(self) -> u32 {
        const SUBSYSTEM: u8 = 0x2C;
        match self.header() {
            0 => self.read(SUBSYSTEM),
            _ => 0,
        }
    }

    /// The bus on the other side, if it is a bridge to one.
    pub fn behind(self) -> Option<u32> {
        const BUSES: u8 = 0x18;
        (self.header() == 1).then(|| self.read(BUSES) >> 8 & 0xFF)
    }

    /// The kind of configuration: zero, or one for those that lead to another bus.
    fn header(self) -> u32 {
        self.read(0x0C) >> 16 & 0x7F
    }

    /// Where it answers, and how much each region takes up. To know that, they are moved for a moment:
    /// only for when nobody uses the device yet. Those of the bridges are left alone, because others
    /// depend on them, and their size is not known.
    pub fn regions(self) -> [Region; 6] {
        const BRIDGE: u32 = 0x06;
        const ANSWERS: u32 = COMMAND_PORTS | COMMAND_MEMORY;
        let count = match self.header() {
            0 => 6,
            1 => 2,
            _ => 0,
        };
        let is_bridge = self.whole_class().0 >> 16 == BRIDGE || self.header() != 0;
        let command = self.read(COMMAND) & 0xFFFF;
        if !is_bridge {
            self.write(COMMAND, command & !ANSWERS);
        }
        let mask = |register: u8, value: u32| {
            if is_bridge {
                return 0;
            }
            self.write(register, u32::MAX);
            let mask = self.read(register);
            self.write(register, value);
            mask
        };
        let mut all = [Region::default(); 6];
        let mut bar = 0;
        while bar < count {
            let register = FIRST_BAR + bar * 4;
            let low = self.read(register);
            let region = &mut all[bar as usize];
            bar += 1;
            if low & 1 != 0 {
                let size = mask(register, low) & 0xFFFC;
                *region = Region {
                    start: (low & 0xFFFC).into(),
                    size: ((size as u16).wrapping_neg()).into(),
                    is_ports: 1,
                };
            } else {
                let is_long = low >> 1 & 3 == 2 && bar < count;
                let mut start = u64::from(low & !0xF);
                let mut size = u64::from(mask(register, low) & !0xF);
                if is_long {
                    let high = self.read(register + 4);
                    start |= u64::from(high) << 32;
                    size |= u64::from(mask(register + 4, high)) << 32;
                    bar += 1;
                } else if size != 0 {
                    size |= !0 << 32;
                }
                *region = Region {
                    start,
                    size: size.wrapping_neg(),
                    is_ports: 0,
                };
            }
            if region.start == 0 {
                *region = Region::default();
            }
        }
        if !is_bridge {
            self.write(COMMAND, command);
        }
        all
    }

    /// First port of one of its regions, if it is a port region.
    pub fn ports(self, bar: u8) -> Option<u16> {
        let value = self.read(FIRST_BAR + bar * 4);
        let port = (value & 0xFFFC) as u16;
        (value & 1 != 0 && port != 0).then_some(port)
    }

    /// Physical address of one of its regions, if it is a memory one.
    pub fn memory(self, bar: u8) -> Option<u64> {
        let register = FIRST_BAR + bar * 4;
        let low = self.read(register);
        if low & 1 != 0 {
            return None;
        }
        let high = match low >> 1 & 3 {
            2 => self.read(register + 4),
            _ => 0,
        };
        let address = (high as u64) << 32 | (low & !0xF) as u64;
        (address != 0).then_some(address)
    }

    /// How big one of its memory regions is. It must not be in use yet: for a moment, it does not answer.
    pub fn size(self, bar: u8) -> Option<u64> {
        let region = self.memory(bar)?;
        let register = FIRST_BAR + bar * 4;
        let command = self.read(COMMAND) & 0xFFFF;
        self.write(COMMAND, command & !COMMAND_MEMORY);
        self.write(register, !0);
        let fixed = self.read(register) & !0xF;
        self.write(register, region as u32);
        self.write(COMMAND, command);
        // Those of more than four gigabytes are not used by anyone here.
        (fixed != 0).then(|| u64::from(fixed.wrapping_neg()))
    }

    /// For the few that keep something of their own in their configuration.
    pub fn set(self, register: u8, value: u32) {
        self.write(register, value);
    }

    /// For the oldest ones, which are not PCI Express and take turns on their bus: they can keep it for
    /// a while, they know how much is read at once, and they insist if they are not attended to.
    pub fn prepare_turns(self) {
        const TURNS: u8 = 0x0C;
        const INSISTENCE: u8 = 0x40;
        const LINE: u32 = 64 / 4;
        const LATENCY: u32 = 0xA8;
        let usual = self.read(TURNS);
        let line = if usual & 0xFF == 0 {
            LINE
        } else {
            usual & 0xFF
        };
        self.write(TURNS, usual & 0xFFFF_0000 | LATENCY << 8 | line);
        self.write(INSISTENCE, self.read(INSISTENCE) & !0xFF00);
    }

    /// The number of its bus.
    pub fn bus(self) -> u8 {
        (self.0 >> 16) as u8
    }

    /// Where each of its capabilities is in its configuration.
    pub fn capabilities(self) -> impl Iterator<Item = u8> {
        const HAS_THEM: u32 = 1 << 20;
        const FIRST: u8 = 0x34;
        /// They fit in what is left of the configuration, and so a circle ends.
        const MOST: usize = 48;
        let follow = |at: u32| Some((at & 0xFC) as u8).filter(|&at| at != 0);
        let has_them = self.read(COMMAND) & HAS_THEM != 0;
        let first = has_them.then(|| follow(self.read(FIRST))).flatten();
        core::iter::successors(first, move |&at| follow(self.read(at) >> 8)).take(MOST)
    }

    /// Lets it respond in memory and read and write RAM on its own.
    pub fn enable(self) {
        self.allow(COMMAND_MEMORY | COMMAND_BUS_MASTER);
    }

    /// It no longer responds nor touches the RAM.
    pub fn disable(self) {
        let command = self.read(COMMAND) & 0xFFFF;
        let all = COMMAND_PORTS | COMMAND_MEMORY | COMMAND_BUS_MASTER;
        self.write(COMMAND, command & !all | COMMAND_SILENT);
    }

    /// Like `enable`, for those that respond on ports.
    pub fn enable_ports(self) {
        self.allow(COMMAND_PORTS | COMMAND_BUS_MASTER);
    }

    /// Makes a sound card of AMD see what the processor has not written to memory yet, and the other way
    /// round. The others always do.
    pub fn share_sound_memory(self) {
        const AMD: [u16; 2] = [0x1002, 0x1022];
        const REGISTER: u8 = 0x40;
        /// Within the third byte.
        const HOW: u32 = 0b111 << 16;
        const SHARED: u32 = 0b010 << 16;
        if AMD.contains(&self.id().0) {
            self.write(REGISTER, self.read(REGISTER) & !HOW | SHARED);
        }
    }

    /// It no longer interrupts, for those that are only looked at.
    pub fn silence(self) {
        self.allow(COMMAND_SILENT);
    }

    /// The interrupt line that the firmware has given it, if it has one.
    pub fn line(self) -> Option<u8> {
        const INTERRUPT: u8 = 0x3C;
        let [line, pin, ..] = self.read(INTERRUPT).to_le_bytes();
        (pin != 0).then_some(line)
    }

    /// The opposite of `silence`.
    pub fn speak(self) {
        let command = self.read(COMMAND) & 0xFFFF;
        self.write(COMMAND, command & !COMMAND_SILENT);
    }

    /// Turns it on, if whoever used it before left it asleep.
    pub fn wake(self) {
        const POWER: u32 = 1;
        const STATE: u32 = 0b11;
        /// Of the state, that something has happened is cleared by writing it.
        const NOTICE: u32 = 1 << 15;
        /// What the specification gives it to wake up, in milliseconds.
        const PATIENCE: u64 = 10;
        let mut all = self.capabilities();
        let Some(at) = all.find(|&at| self.read(at) & 0xFF == POWER) else {
            return;
        };
        let state = self.read(at + 4);
        if state & STATE != 0 {
            self.write(at + 4, state & !(STATE | NOTICE));
            crate::scheduler::sleep_ms(PATIENCE);
        }
    }

    /// The firmware of the computer wants it to say how long it can wait each time (LTR).
    pub fn tells_latency(self) -> bool {
        const TELLS: u32 = 1 << 10;
        let control = self.express_control();
        control.is_some_and(|control| self.read(control) & TELLS != 0)
    }

    /// It does not give up on what it asks the memory for, however long it takes.
    pub fn wait_for_memory(self) {
        const WAITS: u32 = 1 << 4;
        if let Some(control) = self.express_control() {
            self.write(control, self.read(control) & 0xFFFF | WAITS);
        }
    }

    /// Whether it responds in memory.
    pub fn is_enabled(self) -> bool {
        self.read(COMMAND) & COMMAND_MEMORY != 0
    }

    /// Its connection does not sleep between one thing and the next (ASPM).
    pub fn keep_link_awake(self) {
        const ASPM: u32 = 0b11;
        self.keep_awake(ASPM);
    }

    /// The same, and its clock does not stop either.
    pub fn stay_awake(self) {
        const SLEEPS: u32 = 0b11 | 1 << 8;
        self.keep_awake(SLEEPS);
    }

    fn keep_awake(self, sleeps: u32) {
        const LINK: u8 = 0x10;
        if let Some(link) = self.express().and_then(|at| at.checked_add(LINK)) {
            // The upper half is the state, where writing ones clears notifications.
            self.write(link, self.read(link) & 0xFFFF & !sleeps);
        }
    }

    /// Who made the whole card, and which one of theirs it is.
    pub fn card(self) -> (u16, u16) {
        let card = self.read(0x2C);
        (card as u16, (card >> 16) as u16)
    }

    /// The second register of what a PCI Express device is told.
    fn express_control(self) -> Option<u8> {
        const CONTROL: u8 = 0x28;
        self.express()?.checked_add(CONTROL)
    }

    pub fn is_express(self) -> bool {
        self.express().is_some()
    }

    /// Where what it has as a PCI Express device is.
    fn express(self) -> Option<u8> {
        const EXPRESS: u32 = 0x10;
        let mut all = self.capabilities();
        all.find(|&at| self.read(at) & 0xFF == EXPRESS)
    }

    /// Lets it send the messages of its table (MSI-X), whose capability is there.
    pub fn allow_table(self, at: u8) {
        const ENABLED: u32 = 1 << 31;
        const ALL_MASKED: u32 = 1 << 30;
        self.write(at, self.read(at) & !ALL_MASKED | ENABLED);
    }

    /// Lets it send a single message (MSI), whose capability is there.
    pub fn allow_message(self, at: u8, address: u32, data: u16) {
        const ENABLED: u32 = 1 << 16;
        /// How many it may use, as a power of two: only one.
        const HOW_MANY: u32 = 0b111 << 20;
        const IS_LONG: u32 = 1 << 23;
        let control = self.read(at);
        self.write(at + 4, address);
        let place = if control & IS_LONG != 0 {
            self.write(at + 8, 0);
            at + 12
        } else {
            at + 8
        };
        self.write(place, self.read(place) & 0xFFFF_0000 | data as u32);
        self.write(at, control & !HOW_MANY | ENABLED);
    }

    fn allow(self, what: u32) {
        // The upper half is the status: writing ones clears notifications.
        let command = self.read(COMMAND) & 0xFFFF;
        self.write(COMMAND, command | what);
    }
}

/// All the functions present on the bus.
pub fn devices() -> impl Iterator<Item = Device> {
    const HEADER_TYPE: u8 = 0x0C;
    const MULTIPLE_FUNCTIONS: u32 = 1 << 23;
    let present = |device: &Device| device.id().0 != 0xFFFF;
    (0..256u32 * 32)
        .map(|index| Device(ENABLED | index << 11))
        .filter(present)
        .flat_map(move |device| {
            let multiple = device.read(HEADER_TYPE) & MULTIPLE_FUNCTIONS != 0;
            let count = if multiple { 8 } else { 1 };
            (0..count)
                .map(move |function| Device(device.0 | function << 8))
                .filter(present)
        })
}
