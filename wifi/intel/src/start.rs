//! What has to be done with the card before it can be used, and each time that it fails.

use crate::card::register;
use crate::chip::Chip;
use crate::firmware::{self, Firmware};
use crate::orders::{self, Order, news};
use crate::{Failure, Kind, Model, Result, Slot, WITH_ONE, chip_of, model, radio_of};
use alloc::vec::Vec;
use wifi::{Band, Channel, Mac};
use wifi_card::air::channels;
use wifi_card::network::Body;
use wifi_card::wide::Place;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It may be in the hands of whoever manages the computer from afar.
    Identify,
    /// Leaving it as when it is turned on.
    Open,
    /// It reads its program and begins to work with it.
    Boot,
    FindOut,
    Prepare,
    Ready,
}

pub(crate) fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).ok_or(Failure::Nonsense)?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("it has four")))
}

impl<S: Slot> Chip<S> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and with that the files that it needs.
    pub fn identify(&mut self) -> Result<Model> {
        self.step = Step::Identify;
        self.card.take()?;
        let revision = self.card.slot.read(register::REVISION);
        let radio = self.card.slot.read(register::RADIO);
        let found = model(self.card.kind, revision, radio);
        found.ok_or(Failure::Model(revision << 16 | radio >> 12 & 0xFFFF))
    }

    /// Leaves it as when the computer is turned on, and with its program working. The second file is
    /// only for those that need it, and without it they work worse, if they do.
    pub fn start(&mut self, file: &[u8], more: Option<&[u8]>) -> Result<()> {
        if let Some(old) = self.card.kind.old {
            return self.start_old(file, old);
        }
        let firmware = Firmware::read(file, self.card.kind)?;
        self.identify()?;
        self.keep_trying(|chip| chip.start_once(&firmware, more))
    }

    pub(crate) fn keep_trying(&mut self, start: impl Fn(&mut Self) -> Result<()>) -> Result<()> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            self.forget();
            let result = start(self);
            if result.is_err() {
                // It has to let go of the memory.
                self.card.stop();
            }
            match result {
                Err(Failure::File) => return Err(Failure::File),
                // Trying again does not switch it on.
                Err(Failure::SwitchedOff) => return Err(Failure::SwitchedOff),
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, firmware: &Firmware, more: Option<&[u8]>) -> Result<()> {
        self.step = Step::Open;
        self.card.wake_up()?;
        self.step = Step::Boot;
        self.boot(firmware, more)?;
        self.step = Step::FindOut;
        self.find_out(firmware)?;
        self.step = Step::Prepare;
        self.prepare(firmware)?;
        self.step = Step::Ready;
        Ok(())
    }

    fn boot(&mut self, firmware: &Firmware, more: Option<&[u8]>) -> Result<()> {
        const WORKS: u32 = 0xCAFE;
        /// Where its processors say where they write why they fail.
        const FAULTS: [usize; 2] = [20, 108];
        const ALLOWED: [usize; 3] = [116, 120, 124];
        self.card.faults_at = [0; 2];
        self.card.faults = None;
        self.card.launch(firmware)?;
        let (group, code) = news::LOADED;
        let about = self.card.listen(group, code, 1000)?;
        for (own, at) in self.card.faults_at.iter_mut().zip(FAULTS) {
            *own = word(&about, at)?;
        }
        if word(&about, 0)? & 0xFFFF != WORKS {
            return Err(Failure::Refused);
        }
        if self.card.kind.is_new {
            let [first, second, third] = ALLOWED.map(|at| word(&about, at));
            self.tell_radio([first?, second?, third?], more, firmware.takes_parts)?;
        }
        Ok(())
    }

    /// Those of the new family that say what they are allowed to be wait for what is for them in the
    /// second file. If there is nothing, they have to be told that too.
    fn tell_radio(&mut self, allowed: [u32; 3], more: Option<&[u8]>, in_parts: bool) -> Result<()> {
        const PATIENCE: u64 = 2000;
        if allowed == [0; 3] {
            return Ok(());
        }
        let chip = chip_of(self.card.slot.read(register::REVISION));
        let radio = radio_of(self.card.slot.read(register::RADIO));
        let own = match more {
            Some(file) => firmware::more(file, allowed, chip, radio)?,
            None => None,
        };
        self.card.tell_radio(own.as_deref(), in_parts)?;
        let (group, code) = news::RADIO_READY;
        self.card.listen(group, code, PATIENCE).map(|_| ())
    }

    /// It reads what it has written inside, and then says what it can do.
    fn find_out(&mut self, firmware: &Firmware) -> Result<()> {
        const READS_ITS_OWN: [u8; 4] = [2, 0, 0, 0];
        const PATIENCE: u64 = 2000;
        self.tell(Order::BEGIN, &READS_ITS_OWN)?;
        self.tell(Order::READ_ALL, &[0; 4])?;
        let (group, code) = news::READY;
        self.card.listen(group, code, PATIENCE)?;

        const ABOUT: usize = 8;
        const SENDS: usize = 12;
        const RECEIVES: usize = 16;
        const HAS_LAWS: usize = 20;
        const CHANNELS: usize = 28;
        const HAS_FIVE: u32 = 1 << 1;
        const IS_FASTER: u32 = 1 << 2;
        const HAS_ONLY_ONE: u32 = 1 << 5;
        let all = self.ask(Order::FIND_OUT, &[0; 4])?;
        let about = word(&all, ABOUT)?;
        let [sends, receives] = firmware.antennas();
        let soldered = [word(&all, SENDS)?, word(&all, RECEIVES)?];
        self.know_antennas([sends, receives], soldered, about & HAS_ONLY_ONE != 0);
        self.is_faster = about & IS_FASTER != 0;
        self.has_laws = word(&all, HAS_LAWS)? != 0;
        self.has_five = about & HAS_FIVE != 0;
        self.know_channels(allowed(all.get(CHANNELS..).unwrap_or(&[])))?;
        self.is_double = firmware.is_double;
        self.mac = self.read_mac().ok_or(Failure::Nonsense)?;
        Ok(())
    }

    /// With which antennas it sends and receives, by what its program can do and by what this card has
    /// soldered, if it says it.
    pub(crate) fn know_antennas(
        &mut self,
        [sends, receives]: [u32; 2],
        soldered: [u32; 2],
        has_only_one: bool,
    ) {
        let both = |own: u32, theirs: u32| match own & theirs {
            0 => own,
            both => both,
        };
        self.sends = both(sends, soldered[0]);
        self.receives = both(receives, soldered[1]);
        let has_two = [self.sends, self.receives].map(|one| one.count_ones() > 1) == [true; 2];
        self.antennas = if has_two && !has_only_one { 2 } else { 1 };
    }

    /// Where it can be, as it is said by what it has written inside or by the laws of where it is.
    pub(crate) fn know_channels(&mut self, allowed: impl Iterator<Item = bool>) -> Result<()> {
        /// How it has them in order. The first families do not have those that hardly anyone uses.
        fn order(is_early: bool) -> impl Iterator<Item = u8> {
            const UNUSED: core::ops::Range<u8> = 65..100;
            const LAST: u8 = 165;
            let five = (36..=144).step_by(4).chain((149..=181).step_by(4));
            let is_there = move |one: &u8| !is_early || !UNUSED.contains(one) && *one <= LAST;
            (1..=14).chain(five.filter(is_there))
        }
        let allowed = allowed.zip(order(self.card.is_early()));
        let allowed = allowed.filter(|(is_allowed, _)| *is_allowed);
        let allowed: Vec<u8> = allowed.map(|(_, number)| number).collect();
        let known = channels(self.has_five).filter(|one| allowed.contains(&one.number));
        self.channels = known.collect();
        match self.channels.is_empty() {
            true => Err(Failure::Nonsense),
            false => Ok(()),
        }
    }

    fn read_mac(&mut self) -> Option<Mac> {
        let own = match self.card.kind.is_newest {
            true => register::NEWEST_ADDRESS,
            false => register::OWN_ADDRESS,
        };
        let places = [own + 8, own];
        places.into_iter().find_map(|place| {
            let [a, b, c, d] = self.card.slot.read(place).to_be_bytes();
            let [_, _, e, f] = self.card.slot.read(place + 4).to_be_bytes();
            let mac = [a, b, c, d, e, f];
            is_mac(mac).then_some(mac)
        })
    }

    /// What its program does not do on its own.
    fn prepare(&mut self, firmware: &Firmware) -> Result<()> {
        const TOGETHER_WITH_BLUETOOTH: u32 = 3;
        let antennas = Body::default().word(self.sends);
        self.tell(Order::ANTENNAS, &antennas.0)?;
        if self.card.kind.inside.is_some()
            && radio_of(self.card.slot.read(register::RADIO)) == WITH_ONE
        {
            // It chooses the best of its two antennas each time.
            let [first, second] = firmware.adjusts;
            let radio = Body::default().word(firmware.radio);
            let radio = radio.word(first).word(second).zeros(4 * 4);
            self.tell(Order::RADIO, &radio.0)?;
        }
        let bluetooth = Body::default().word(TOGETHER_WITH_BLUETOOTH).word(0);
        self.tell(Order::BLUETOOTH, &bluetooth.0)?;
        self.tell(Order::CHIP, &chip(self.card.kind))?;
        if self.card.has_latency {
            const IS_ON: u32 = 1;
            self.tell(Order::LATENCY, &Body::default().word(IS_ON).zeros(28).0)?;
        }
        // It takes care of its own heat, and does not have to say how much it is.
        self.tell(Order::HEAT, &[0; 20])?;
        // It never saves power.
        self.tell(Order::POWER, &orders::power(false))?;
        if self.has_laws {
            self.ask_laws(firmware.laws_at)?;
        }
        let searches = Body::default().word(0).word(self.sends);
        self.tell(Order::SEARCHES, &searches.word(self.receives).0)?;
        // It hands over all the beacons.
        self.tell(Order::BEACONS, &[0; 60])
    }

    /// It finds out in which country it is by what the networks nearby say, and so it is not told any.
    pub(crate) fn ask_laws(&mut self, at: usize) -> Result<()> {
        const ANY: &[u8; 2] = b"ZZ";
        const WHAT_IS_KNOWN: u8 = 0x10;
        let body = Body::new(ANY).bytes(&[WHAT_IS_KNOWN, 0]).zeros(24);
        let answer = self.ask(Order::COUNTRY, &body.0)?;
        // How many channels there are, and just afterwards, how each one is.
        let count = word(&answer, at)? as usize;
        self.know_channels(allowed(&answer[at + 4..]).take(count))
    }

    pub fn tell(&mut self, order: Order, data: &[u8]) -> Result<()> {
        self.ask(order, data).map(|_| ())
    }

    /// Tells it to do something, and returns what it answers.
    pub fn ask(&mut self, order: Order, data: &[u8]) -> Result<Vec<u8>> {
        self.card.order(order.0, order.1, data)
    }

    /// Tells it to do something that it can refuse, and then it answers another number.
    pub fn ask_for(&mut self, order: Order, data: &[u8], expected: u32) -> Result<()> {
        let answer = self.ask(order, data)?;
        match word(&answer, 0)? & 0xFF == expected {
            true => Ok(()),
            false => Err(Failure::Nonsense),
        }
    }

    /// Goes to where a network is, or changes with how many antennas it listens there.
    pub fn go_to(&mut self, place: Place, action: orders::Do, count: u32) -> Result<()> {
        let half = self.half(place.channel);
        self.tell(Order::PLACE, &orders::place(place, half, action))?;
        self.tell(Order::RECEPTION, &orders::reception(self.receives, count))
    }

    /// Which half of it takes care of that channel: a double one has another one for the 5 GHz band.
    pub fn half(&self, channel: Channel) -> u32 {
        (self.is_double && channel.band != Band::Two).into()
    }

    /// The bands where it can be.
    pub fn bands(&self) -> impl Iterator<Item = Band> {
        let bands = [Some(Band::Two), self.has_five.then_some(Band::Five)];
        bands.into_iter().flatten()
    }
}

/// Which channels are allowed, in the order in which the card has them.
fn allowed(flags: &[u8]) -> impl Iterator<Item = bool> {
    const IS_ALLOWED: u8 = 1;
    let flags = flags.as_chunks::<4>().0.iter();
    flags.map(|one| one[0] & IS_ALLOWED != 0)
}

/// Whether it can be the address of a card.
pub(crate) fn is_mac(mac: Mac) -> bool {
    /// The one that all those that nobody has given one to have.
    const NOBODY: Mac = [0x02, 0xCC, 0xAA, 0xFF, 0xEE, 0x00];
    mac != [0; 6] && mac[0] & 1 == 0 && mac != NOBODY
}

/// How the half that is in the processor's chip is woken up, which its program does on its own.
pub(crate) fn chip(kind: Kind) -> Vec<u8> {
    const IS_WHOLE: u32 = 1 << 0;
    const IS_QUICK: u32 = 1 << 1;
    let how = match kind.inside {
        None if kind.is_newest => IS_WHOLE | IS_QUICK,
        None => IS_WHOLE,
        Some(inside) => inside.delay << 2 | if inside.is_quick { IS_QUICK } else { 0 },
    };
    Body::default().word(how).word(kind.clock).0
}
