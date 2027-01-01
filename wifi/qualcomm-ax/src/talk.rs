//! The conversations that go through the bus itself, before there is any other way. There are lists in
//! the memory: one where the card is given orders, two where it says what has happened, and one more for
//! each side of the only conversation that is used.

use crate::boot::{at, program, state};
use crate::bus::Bus;
use crate::place;
use crate::{Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;
use wifi_card::Slot;

/// The size of each element of any list: an address and two numbers.
const ELEMENT: usize = 16;
/// How many elements there are in each one.
const NEWS: [usize; 2] = [32, 256];
const ORDERS: usize = 128;
const SAID: usize = 64;

/// What there is of a conversation, a list of news or that of orders. All of them have the same parts in
/// the same places.
const ABOUT: usize = 44;
mod part {
    pub const HOW: usize = 0;
    pub const KIND: usize = 4;
    pub const NEWS: usize = 8;
    pub const START: usize = 12;
    pub const SIZE: usize = 20;
    /// Until where the card has gone, and until where it can go.
    pub const THEIRS: usize = 28;
    pub const OWN: usize = 36;
}

/// The two sides of the conversation, that are two for the card.
const OUT: u32 = 20;
const IN: u32 = 21;

/// How each side is.
const WORKS: u32 = 1;
const ONE_BY_ONE: u32 = 2 << 8;

mod order {
    pub const STOP: u32 = 17;
    pub const START: u32 = 18;
}

pub struct Talk {
    /// Where the bells are, once it is known.
    bells: u32,
    news_bells: u32,
    /// The last thing that it has said of itself.
    pub state: u32,
    /// Where each list of news is being read, and where the next order goes.
    news: [usize; 2],
    order: usize,
    /// How the last order went.
    answer: Option<u32>,
    /// Where the next thing that is said goes, and how many are on their way.
    out: usize,
    waiting: usize,
    /// The next one that will be heard.
    heard: usize,
    all: VecDeque<Vec<u8>>,
    is_open: bool,
}

/// What there is of a conversation, and of a list of news.
fn conversation(which: u32) -> usize {
    place::CONVERSATIONS + which as usize * ABOUT
}

fn news(which: usize) -> usize {
    place::NEWS + which * ABOUT
}

impl Talk {
    pub fn new() -> Self {
        Self {
            bells: 0,
            news_bells: 0,
            state: 0,
            news: [0; 2],
            order: 0,
            answer: None,
            out: 0,
            waiting: 0,
            heard: 0,
            all: VecDeque::new(),
            is_open: false,
        }
    }

    /// Leaves the lists as they are at the beginning.
    pub fn lay<S: Slot>(&mut self, bus: &mut Bus<S>) {
        const COUNT: u32 = 128;
        const VALID: u32 = 1;
        const SENDS: u32 = 1;
        const RECEIVES: u32 = 2;
        *self = Self::new();
        bus.clear(place::CONVERSATIONS, place::SAID - place::CONVERSATIONS);
        for which in 0..COUNT {
            bus.slot
                .set_word(conversation(which) + part::HOW, ONE_BY_ONE);
        }
        for (which, kind) in [(OUT, SENDS), (IN, RECEIVES)] {
            let about = conversation(which);
            bus.slot.set_word(about + part::KIND, kind);
            // What happens with them goes to the second list.
            bus.slot.set_word(about + part::NEWS, 1);
        }
        for (which, count) in NEWS.into_iter().enumerate() {
            let about = news(which);
            // How long it can wait before it says it, in milliseconds.
            bus.slot.set_word(about + part::HOW, (which as u32) << 16);
            bus.slot.set_word(about + part::KIND, VALID);
            self.lay_list(bus, about, place::NEWS_LISTS[which], count);
            let last = bus.address(place::NEWS_LISTS[which] + (count - 1) * ELEMENT);
            bus.set_long(about + part::OWN, last);
        }
        self.lay_list(bus, place::ORDERS, place::ORDER_LIST, ORDERS);
    }

    fn lay_list<S: Slot>(&self, bus: &mut Bus<S>, about: usize, list: usize, count: usize) {
        let start = bus.address(list);
        for (part, value) in [
            (part::START, start),
            (part::SIZE, (count * ELEMENT) as u32),
            (part::THEIRS, start),
            (part::OWN, start),
        ] {
            bus.set_long(about + part, value);
        }
    }

    /// Says until where the card can go.
    fn ring<S: Slot>(&self, bus: &mut Bus<S>, bell: u32, value: u32) {
        bus.write(bell + 4, 0);
        bus.write(bell, value);
    }

    fn ring_news<S: Slot>(&self, bus: &mut Bus<S>, which: usize) {
        let count = NEWS[which];
        let last = (self.news[which] + count - 1) % count;
        let last = bus.address(place::NEWS_LISTS[which] + last * ELEMENT);
        bus.set_long(news(which) + part::OWN, last);
        self.ring(bus, self.news_bells + which as u32 * 8, last);
    }

    /// The card has started: it is told where everything is, and that it can work.
    fn tell<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        const IS_READY: u32 = 1;
        const PATIENCE: u64 = 2000;
        const HOW_MANY: u32 = 0xFFFF << 16;
        bus.is_calm()?;
        let is_ready = |bus: &mut Bus<S>| Ok(bus.read(at::STATUS)? & IS_READY != 0);
        if !bus.until(PATIENCE, is_ready)? {
            return Err(Failure::Silent);
        }
        let status = bus.read(at::STATUS)?;
        bus.write(at::STATUS, status & !IS_READY);

        self.bells = bus.whereabouts(at::BELLS)?;
        self.news_bells = bus.whereabouts(at::NEWS_BELLS)?;
        let places = [place::CONVERSATIONS, place::NEWS, place::ORDERS];
        for (register, place) in at::ABOUT.into_iter().zip(places) {
            let address = bus.address(place);
            bus.write(register + 4, 0);
            bus.write(register, address);
        }
        for (register, value) in [(at::FROM, 0), (at::TO, !0)] {
            for register in register {
                bus.write(register + 4, 0);
                bus.write(register, value);
            }
        }
        bus.change(at::LISTS, HOW_MANY, (NEWS.len() as u32) << 16)?;
        self.ring_news(bus, 0);
        self.ring_news(bus, 1);
        bus.set_state(state::WORKING)
    }

    /// Whether it has already been told where everything is.
    pub fn is_told(&self) -> bool {
        self.bells != 0
    }

    /// From now on it does not go to sleep, or else many of its registers could not be used.
    fn wake<S: Slot>(&self, bus: &mut Bus<S>) {
        const AWAKE: u32 = 127;
        self.ring(bus, self.bells + AWAKE * 8, 1);
    }

    fn change<S: Slot>(&mut self, bus: &mut Bus<S>, state: u32) -> Result<()> {
        if state == self.state {
            return Ok(());
        }
        self.state = state;
        match state {
            state::READY => self.tell(bus)?,
            state::WORKING if self.bells != 0 => {
                self.wake(bus);
                self.ring_news(bus, 0);
                self.ring_news(bus, 1);
            }
            state::RESTING => bus.set_state(state::HALF_ASLEEP)?,
            state::FAILED => return Err(Failure::Fallen),
            _ => {}
        }
        Ok(())
    }

    /// Sees how it is, and reads what has happened.
    pub fn look<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        let state = bus.state()?;
        self.change(bus, state)?;
        for which in 0..NEWS.len() {
            self.read(bus, which)?;
        }
        Ok(())
    }

    /// Whether its program is still working. It is only asked for when there is nothing else to do.
    pub fn check<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        bus.check()?;
        if bus.state()? == state::FAILED || bus.program()? == program::TELLS {
            return Err(Failure::Fallen);
        }
        Ok(())
    }

    /// Which element of a list that address is.
    fn element<S: Slot>(bus: &Bus<S>, address: u32, list: usize, count: usize) -> Option<usize> {
        let at = address.checked_sub(bus.address(list))? as usize;
        (at.is_multiple_of(ELEMENT) && at / ELEMENT < count).then_some(at / ELEMENT)
    }

    fn read<S: Slot>(&mut self, bus: &mut Bus<S>, which: usize) -> Result<()> {
        const STATE: u32 = 0x20;
        const ORDER: u32 = 0x21;
        const PASSED: u32 = 0x22;
        let (list, count) = (place::NEWS_LISTS[which], NEWS[which]);
        let last = bus.slot.word(news(which) + part::THEIRS);
        let Some(last) = Self::element(bus, last, list, count) else {
            return Ok(());
        };
        if last == self.news[which] {
            return Ok(());
        }
        while self.news[which] != last {
            let at = list + self.news[which] * ELEMENT;
            let [address, about, kind] = [0, 8, 12].map(|part| bus.slot.word(at + part));
            let code = about >> 24;
            self.news[which] = (self.news[which] + 1) % count;
            match kind >> 16 & 0xFF {
                STATE => self.change(bus, code)?,
                ORDER => self.answer = Some(code),
                PASSED => self.pass(bus, kind >> 24, address, code, about & 0xFFFF)?,
                _ => {}
            }
        }
        if self.news_bells != 0 {
            self.ring_news(bus, which);
        }
        Ok(())
    }

    /// Something has gone out, or has come in, until that address.
    fn pass<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        which: u32,
        address: u32,
        code: u32,
        size: u32,
    ) -> Result<()> {
        const WHOLE: u32 = 2;
        if code != WHOLE {
            return Ok(());
        }
        if which == OUT {
            self.waiting = 0;
            return Ok(());
        }
        if which != IN || !self.is_open {
            return Ok(());
        }
        let last = Self::element(bus, address, place::IN_LIST, place::HEARD_COUNT);
        let last = last.ok_or(Failure::Nonsense)?;
        let end = (last + 1) % place::HEARD_COUNT;
        while self.heard != end {
            let at = self.heard;
            // Only of the last one it says how long it is; the others say it inside.
            let size = match at == last {
                true => (size as usize).min(place::HEARD_SIZE),
                false => place::HEARD_SIZE,
            };
            let mut heard = vec![0; size];
            let place = place::HEARD + at * place::HEARD_SIZE;
            bus.slot.load(place, &mut heard);
            self.all.push_back(heard);
            self.offer(bus, at);
            self.heard = (at + 1) % place::HEARD_COUNT;
        }
        // One is always kept: if not, a full list would look like an empty one.
        let own = (self.heard + place::HEARD_COUNT - 1) % place::HEARD_COUNT;
        let own = bus.address(place::IN_LIST + own * ELEMENT);
        bus.set_long(conversation(IN) + part::OWN, own);
        self.ring(bus, self.bells + IN * 8, own);
        Ok(())
    }

    /// Room for something that will be heard.
    fn offer<S: Slot>(&self, bus: &mut Bus<S>, at: usize) {
        const WHOLE: u32 = 1 << 9;
        const QUIET: u32 = 1 << 10;
        const PASSES: u32 = 2 << 16;
        let element = place::IN_LIST + at * ELEMENT;
        let address = bus.address(place::HEARD + at * place::HEARD_SIZE);
        bus.set_long(element, address);
        bus.slot.set_word(element + 8, place::HEARD_SIZE as u32);
        bus.slot.set_word(element + 12, WHOLE | QUIET | PASSES);
    }

    /// Looks until it is so.
    pub fn wait<S: Slot>(
        &mut self,
        bus: &mut Bus<S>,
        patience: u64,
        mut is_so: impl FnMut(&mut Self, &mut Bus<S>) -> Result<bool>,
    ) -> Result<()> {
        let is_so = bus.until(patience, |bus| {
            self.look(bus)?;
            is_so(self, bus)
        })?;
        match is_so {
            true => Ok(()),
            false => {
                self.check(bus)?;
                Err(Failure::Silent)
            }
        }
    }

    fn order<S: Slot>(&mut self, bus: &mut Bus<S>, order: u32, which: u32) -> Result<()> {
        const DONE: u32 = 1;
        const PATIENCE: u64 = 5000;
        let element = place::ORDER_LIST + self.order * ELEMENT;
        bus.set_long(element, 0);
        bus.slot.set_word(element + 8, 0);
        bus.slot.set_word(element + 12, which << 24 | order << 16);
        self.order = (self.order + 1) % ORDERS;
        self.answer = None;
        let own = bus.address(place::ORDER_LIST + self.order * ELEMENT);
        bus.set_long(place::ORDERS + part::OWN, own);
        self.ring(bus, 0x70, own);
        self.wait(bus, PATIENCE, |own, _| Ok(own.answer.is_some()))?;
        match self.answer {
            Some(DONE) => Ok(()),
            _ => Err(Failure::Refused),
        }
    }

    /// Opens both sides of the conversation, once the last program is working.
    pub fn open<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        self.wake(bus);
        for (which, list, count) in [
            (OUT, place::OUT_LIST, SAID),
            (IN, place::IN_LIST, place::HEARD_COUNT),
        ] {
            let about = conversation(which);
            bus.slot.set_word(about + part::HOW, ONE_BY_ONE | WORKS);
            self.lay_list(bus, about, list, count);
            self.order(bus, order::START, which)?;
        }
        (self.out, self.waiting, self.heard) = (0, 0, 0);
        for at in 0..place::HEARD_COUNT {
            self.offer(bus, at);
        }
        self.is_open = true;
        let last = bus.address(place::IN_LIST + (place::HEARD_COUNT - 1) * ELEMENT);
        self.ring(bus, self.bells + IN * 8, last);
        Ok(())
    }

    /// Says something, when the previous thing has already gone out.
    pub fn say<S: Slot>(&mut self, bus: &mut Bus<S>, what: &[u8]) -> Result<()> {
        const WHOLE: u32 = 1 << 9;
        const PASSES: u32 = 2 << 16;
        const PATIENCE: u64 = 2000;
        if what.len() > place::SAID_SIZE {
            return Err(Failure::Nonsense);
        }
        self.wait(bus, PATIENCE, |own, _| Ok(own.waiting == 0))?;
        bus.slot.store(place::SAID, what);
        let element = place::OUT_LIST + self.out * ELEMENT;
        let address = bus.address(place::SAID);
        bus.set_long(element, address);
        bus.slot.set_word(element + 8, what.len() as u32);
        bus.slot.set_word(element + 12, WHOLE | PASSES);
        self.out = (self.out + 1) % SAID;
        self.waiting = 1;
        let own = bus.address(place::OUT_LIST + self.out * ELEMENT);
        bus.set_long(conversation(OUT) + part::OWN, own);
        self.ring(bus, self.bells + OUT * 8, own);
        Ok(())
    }

    /// The next thing that has been heard.
    pub fn next(&mut self) -> Option<Vec<u8>> {
        self.all.pop_front()
    }

    /// Asks it to leave everything as it should before it is restarted. It may no longer answer, and
    /// then it is restarted just the same.
    pub fn close<S: Slot>(&mut self, bus: &mut Bus<S>) -> Result<()> {
        const WAKE: u32 = 0x3004;
        const PATIENCE: u64 = 1000;
        bus.write(WAKE, 1);
        bus.slot.sleep(5);
        if self.is_open && bus.state()? == state::WORKING {
            let _ = self.order(bus, order::STOP, OUT);
            let _ = self.order(bus, order::STOP, IN);
        }
        self.is_open = false;
        if bus.state()? == state::WORKING {
            bus.set_state(state::ASLEEP)?;
            bus.until(PATIENCE, |bus| Ok(bus.state()? == state::ASLEEP))?;
        }
        bus.calm(true)
    }
}
