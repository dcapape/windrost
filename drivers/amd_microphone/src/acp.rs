//! The audio coprocessor of AMD (ACP 6, «Yellow Carp»), only for what the digital microphones that are
//! connected to it need. AMD publishes no manual: the registers and the order in which they are written are
//! those of its driver for Linux (`sound/soc/amd/yc`, GPL-2.0-or-later), by Vijendar Mukunda.
//!
//! It does not use interrupts: whoever records looks at how far it has gone.

/// What the microphones give: 32 bits in each side, 48000 times in each second.
pub type Raw = [i32; 2];

pub const PAGE: usize = 4096;
/// How much the coprocessor goes round: 85 ms.
pub const SIZE: usize = 8 * PAGE;
/// What of the registers is used.
pub const REGISTERS: usize = register::TABLE + 8 * (SIZE / PAGE);

mod register {
    pub const PAGE_SIZE: usize = 0x0C00;
    pub const TABLE_PLACE: usize = 0x0C04;
    pub const TRANSLATION: usize = 0x0C40;
    pub const RESET: usize = 0x1000;
    pub const CONTROL: usize = 0x1004;
    pub const POWER: usize = 0x1024;
    pub const POWER_STATUS: usize = 0x1028;
    pub const CLOCK: usize = 0x102C;
    pub const PINS: usize = 0x1440;
    pub const INTERRUPTS: usize = 0x1A00;
    pub const INTERRUPT_KINDS: usize = 0x1A04;
    pub const INTERRUPT_STATUS: usize = 0x1A0C;
    pub const LISTEN: usize = 0x2C04;
    pub const COPY: usize = 0x2C08;
    pub const RING: usize = 0x2C0C;
    pub const RING_SIZE: usize = 0x2C10;
    pub const COUNT_HIGH: usize = 0x2C18;
    pub const COUNT_LOW: usize = 0x2C1C;
    pub const BITE: usize = 0x2C20;
    pub const FLUSH: usize = 0x2C24;
    pub const CHANNELS: usize = 0x2C28;
    pub const DECIMATION: usize = 0x2C2C;
    pub const GAIN: usize = 0x2C5C;
    pub const MICROPHONE_CLOCK: usize = 0x2C60;
    /// Its own memory, where the addresses of the pages are.
    pub const TABLE: usize = 0x1_0000;
}

/// How it is reached.
///
/// # Safety
///
/// What it reads and writes are the registers.
pub unsafe trait Bus {
    fn read(&self, register: usize) -> u32;
    fn write(&self, register: usize, value: u32);
    fn wait(&self, microseconds: u32);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    Power,
    Reset,
    Copy,
}

pub struct Chip<B: Bus> {
    pub bus: B,
    /// Where the coprocessor sees the memory that it goes round.
    place: u64,
    /// What its count said when it started, and how many bytes have been taken since then.
    start: u64,
    taken: u64,
}

impl<B: Bus> Chip<B> {
    pub fn new(bus: B, place: u64) -> Self {
        Self {
            bus,
            place,
            start: 0,
            taken: 0,
        }
    }

    /// Up to 20 ms.
    fn until(&self, failure: Failure, done: impl Fn(&B) -> bool) -> Result<(), Failure> {
        const TIMES: u32 = 2000;
        const EACH: u32 = 10;
        for _ in 0..TIMES {
            if done(&self.bus) {
                return Ok(());
            }
            self.bus.wait(EACH);
        }
        Err(failure)
    }

    fn reset(&self) -> Result<(), Failure> {
        /// The one of sound has been done.
        const DONE: u32 = 0x0001_0001;
        let bus = &self.bus;
        bus.write(register::RESET, 1);
        let is_done = |bus: &B| bus.read(register::RESET) & DONE != 0;
        let _ = self.until(Failure::Reset, is_done);
        bus.write(register::RESET, 0);
        self.until(Failure::Reset, |bus| bus.read(register::RESET) == 0)
    }

    fn turn_on(&self) -> Result<(), Failure> {
        const STATE: u32 = 3;
        const TURNING_ON: u32 = 1;
        let bus = &self.bus;
        let state = bus.read(register::POWER_STATUS);
        if state != 0 {
            if state & STATE != TURNING_ON {
                bus.write(register::POWER, 1);
            }
            self.until(Failure::Power, |bus| bus.read(register::POWER_STATUS) == 0)?;
        }
        bus.write(register::CONTROL, 1);
        self.reset()?;
        bus.write(register::CLOCK, 3);
        self.silence();
        Ok(())
    }

    /// It calls nobody.
    fn silence(&self) {
        self.bus.write(register::INTERRUPT_STATUS, u32::MAX);
        self.bus.write(register::INTERRUPT_KINDS, 0);
        self.bus.write(register::INTERRUPTS, 0);
    }

    fn turn_off(&self) {
        self.silence();
        let _ = self.reset();
        self.bus.write(register::CLOCK, 0);
        self.bus.write(register::CONTROL, 0);
    }

    /// Whether its pins are for microphones, and not for other uses of the sound.
    pub fn has_microphones(&self) -> Result<bool, Failure> {
        /// Those of sound cards.
        const OTHERS: [u32; 6] = [0, 1, 2, 3, 9, 15];
        let result = self.turn_on().map(|()| self.bus.read(register::PINS));
        self.turn_off();
        result.map(|pins| !OTHERS.contains(&pins))
    }

    /// Says where the memory is, page by page.
    fn say_place(&self) {
        /// Where the coprocessor sees its own memory, and where it then sees the one of outside.
        const OWN: u32 = 0x0380_0000;
        const WINDOW: u32 = 0x0400_0000;
        const IS_USED: u32 = 1 << 31;
        const OF_4_KB: u32 = 2;
        let bus = &self.bus;
        bus.write(register::TABLE_PLACE, OWN | IS_USED);
        bus.write(register::PAGE_SIZE, OF_4_KB);
        for page in 0..SIZE / PAGE {
            let place = self.place + (page * PAGE) as u64;
            let entry = register::TABLE + page * 8;
            bus.write(entry, place as u32);
            bus.write(entry + 4, (place >> 32) as u32 | IS_USED);
        }
        bus.write(register::RING, WINDOW);
        bus.write(register::RING_SIZE, SIZE as u32);
        bus.write(register::BITE, (SIZE / 4) as u32);
        bus.write(register::TRANSLATION, 1);
    }

    fn count(&self) -> u64 {
        loop {
            let high = self.bus.read(register::COUNT_HIGH);
            let low = self.bus.read(register::COUNT_LOW);
            if self.bus.read(register::COUNT_HIGH) == high {
                return u64::from(high) << 32 | u64::from(low);
            }
        }
    }

    pub fn start(&mut self) -> Result<(), Failure> {
        let result = self.turn_on().and_then(|()| self.listen());
        if result.is_err() {
            self.turn_off();
        }
        result
    }

    fn listen(&mut self) -> Result<(), Failure> {
        const STEREO: u32 = 0;
        /// What gives 48000 in each second.
        const FACTOR: u32 = 2;
        const FAST: u32 = 7;
        const GAINS: u32 = 3 << 3;
        const IS_COPYING: u32 = 2;
        self.say_place();
        let bus = &self.bus;
        bus.write(register::CHANNELS, STEREO);
        bus.write(register::DECIMATION, FACTOR);
        bus.write(register::MICROPHONE_CLOCK, FAST);
        // As loud as it can.
        bus.write(register::GAIN, bus.read(register::GAIN) | GAINS);
        self.start = self.count();
        self.taken = 0;
        let bus = &self.bus;
        bus.write(register::LISTEN, 1);
        bus.write(register::COPY, 1);
        self.until(Failure::Copy, |bus| {
            bus.read(register::COPY) & IS_COPYING != 0
        })
    }

    pub fn stop(&mut self) {
        const IS_COPYING: u32 = 2;
        let bus = &self.bus;
        if bus.read(register::COPY) & 1 != 0 {
            bus.write(register::COPY, 2);
            let _ = self.until(Failure::Copy, |bus| {
                bus.read(register::COPY) & IS_COPYING == 0
            });
        }
        bus.write(register::LISTEN, 0);
        bus.write(register::FLUSH, 1);
        self.turn_off();
    }

    /// What there is since the last time, in the memory that it goes round: where it starts and how many
    /// bytes, which may go on at the beginning. What has been lost is not counted.
    pub fn take(&mut self, most: usize) -> (usize, usize) {
        const FRAME: usize = size_of::<Raw>();
        let written = self.count().saturating_sub(self.start);
        // It is about to write over the oldest part.
        if written.saturating_sub(self.taken) > (SIZE - PAGE) as u64 {
            self.taken = written - (SIZE / 2) as u64;
            self.taken -= self.taken % FRAME as u64;
        }
        let count = ((written - self.taken) as usize / FRAME * FRAME).min(most / FRAME * FRAME);
        let start = (self.taken % SIZE as u64) as usize;
        self.taken += count as u64;
        (start, count)
    }
}
