//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air;
use crate::link::{Arrival, Link, Outcome, Outgoing, Partner, WAYS, Way};
use crate::queue;
use crate::radio::{self, Radio};
use crate::rates::{self, Rates};
use crate::registers::AR_ENT_OTP;
use crate::row::{Limits, Row};
use crate::start::Step;
use crate::{Failure, Model, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::station::{self, Action, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac};
use wifi_card::air::{Received, channels, header, is_data, is_of_keys, priority};
use wifi_card::group::{self, Order};
use wifi_card::network::{self, Faster, ability};
use wifi_card::{Due, State, ccmp, tkip};

/// A search in progress. This computer goes from channel to channel on its own.
struct Search {
    name: Vec<u8>,
    /// How many channels it has already been in.
    done: usize,
    /// Until when it stays where it is.
    until: u64,
    is_away: bool,
    /// How many it has been in since it was last with its network.
    since_home: u32,
    /// Where it is, somebody has already been asked.
    has_asked: bool,
    /// And a network has been heard there.
    hears_network: bool,
}

/// The keys. The chip has none: everything is encrypted here.
#[derive(Default)]
struct Keys {
    pairwise: Option<([u8; 16], u8)>,
    /// How many frames have been encrypted with it.
    used: u64,
    group: [Option<[u8; 16]>; 4],
    /// Those of TKIP, for everyone.
    old: [Option<([u8; 16], [u8; 8])>; 4],
}

/// When each thing that has to be looked after is done again.
#[derive(Default)]
struct Turns {
    second: u64,
    noise: u64,
    samples: u64,
}

/// How to speak to the network.
struct Spoken {
    rates: Rates,
    has_correction: bool,
    /// There are old cards that would not hear the fast ones, and have to be warned.
    warns: bool,
    /// How much the network takes in a row.
    limits: Limits,
}

pub struct Chip<L> {
    pub(crate) radio: Radio<L>,
    pub(crate) step: Step,
    /// The address for one that does not have its own.
    pub(crate) spare: Mac,
    /// What its board has written has already been read.
    pub(crate) is_known: bool,
    spoken: Option<Spoken>,
    /// Those of the usual priority, once the network takes them in a row.
    row: Option<Row>,
    /// Those that were waiting for what the network said, and did not fit in the chip when they went on.
    late: VecDeque<(Vec<u8>, usize, bool)>,
    /// It has to be emptied before it goes on.
    is_muddled: bool,
    state: State,
    search: Option<Search>,
    keys: Keys,
    /// The number of the next frame of each priority, and of those without it.
    numbers: [u16; 17],
    /// How strongly the last thing was heard.
    signal: i8,
    turns: Turns,
    /// When something last arrived, and when something last went out or there was nothing to send.
    arrived: u64,
    sent: u64,
}

const NOT_HEARD: i8 = -100;

fn of(channel: Channel) -> radio::Channel {
    radio::Channel(channel.number)
}

impl<L: Link> Chip<L> {
    /// `random` is for the address of one that does not have its own.
    pub fn new(mut link: L, model: Model, random: Mac) -> Self {
        const IS_FOR_MANY: u8 = 1 << 0;
        const IS_MADE_UP: u8 = 1 << 1;
        let mut spare = random;
        spare[0] = spare[0] & !IS_FOR_MANY | IS_MADE_UP;
        link.is_for(model);
        Self {
            radio: Radio::new(link, model),
            step: Step::Identify,
            spare,
            is_known: false,
            spoken: None,
            row: None,
            late: VecDeque::new(),
            is_muddled: false,
            state: State::with_groups(),
            search: None,
            keys: Keys::default(),
            numbers: [0; 17],
            signal: NOT_HEARD,
            turns: Turns::default(),
            arrived: 0,
            sent: 0,
        }
    }

    pub fn model(&self) -> Model {
        self.radio.kind.announced()
    }

    pub fn mac(&self) -> Mac {
        self.radio.place.mac
    }

    pub fn link(&mut self) -> &mut L {
        &mut self.radio.link
    }

    fn has(&self, band: Band) -> bool {
        let (two, five) = self.radio.board.bands();
        match band {
            Band::Two => two,
            _ => five,
        }
    }

    /// The elements that say what it can do, in each band that its board has.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        // Without 802.11n there is nothing to say.
        let own = self.faster().map_or_else(Vec::new, |own| own.element());
        let both = [Band::Two, Band::Five].into_iter();
        both.filter(|&band| self.has(band))
            .map(|band| (band, own.clone()))
            .collect()
    }

    /// `None` if it does not have 802.11n.
    fn faster(&self) -> Option<Faster> {
        /// It takes 64 KB in a row, with 8 µs between two.
        const LIMITS: u8 = 3 | 6 << 2;
        let radio = &self.radio;
        let kind = radio.kind;
        if kind.model == Model::Ar2427 {
            return None;
        }
        let streams = radio.streams(radio.hears);
        let has_correction = !kind.is_old() && !kind.is_9485() && !kind.is_9565();
        let mut own = Faster {
            limits: LIMITS,
            ..Faster::own(streams, has_correction)
        };
        // The first ones only had it with twice the width.
        if kind.is_9285() || kind.has_whole_board() {
            own.abilities &= !ability::SHORT_PAUSE;
        }
        Some(own)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.state.forget();
        (self.search, self.spoken, self.row) = (None, None, None);
        self.late.clear();
        self.keys = Keys::default();
    }

    fn is_in(&self) -> bool {
        self.state.joined().is_some_and(|joined| joined.is_in)
    }

    fn channels(&self) -> impl Iterator<Item = Channel> + use<L> {
        let (two, five) = self.radio.board.bands();
        channels(five).filter(move |channel| two || channel.band != Band::Two)
    }

    /// Takes the radio to a channel. What had arrived is read first.
    pub(crate) fn go(&mut self, channel: radio::Channel, all: bool) -> Result<(), L::Error> {
        const TRIES: u32 = 3;
        let (two, five) = self.radio.board.bands();
        let channel = match channel.is_five() {
            // Only when it starts: from then on nobody asks for one that there is not.
            false if !two => radio::Channel(36),
            true if !five => return Ok(()),
            _ => channel,
        };
        self.look_at_everything()?;
        self.radio.quiet()?;
        self.is_muddled = false;
        if let Some(row) = &mut self.row {
            row.recover();
        }
        let mut tries = 1;
        loop {
            match self.radio.go(channel) {
                Err(Failure::Silent) if tries < TRIES => tries += 1,
                result => break result?,
            }
            // Whatever it had half done is emptied whole.
            self.radio.is_asleep = true;
        }
        let stays = self.radio.home == Some(channel);
        self.radio.listen(stays, all)?;
        let now = self.radio.link.now();
        (self.arrived, self.sent) = (now, now);
        self.turns = Turns {
            second: now + 1000,
            noise: now + 30_000,
            samples: self.turns.samples.max(now + 1000),
        };
        Ok(())
    }

    /// Reads what has arrived and what has happened to what was sent.
    fn look_at_everything(&mut self) -> Result<(), L::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        for _ in 0..MOST {
            let Some(arrival) = self.radio.link.receive()? else {
                break;
            };
            self.hear(arrival);
        }
        let now = self.radio.link.now();
        for _ in 0..MOST {
            let Some(outcome) = self.radio.link.outcome()? else {
                break;
            };
            self.sent = now;
            self.learn(&outcome);
        }
        if self.radio.link.waiting() == 0 {
            self.sent = now;
        }
        if let Some(spoken) = &mut self.spoken {
            spoken.rates.look(now);
        }
        Ok(())
    }

    /// What has happened to something that was sent.
    fn learn(&mut self, outcome: &Outcome) {
        if self.row.as_mut().is_some_and(|row| row.told(outcome)) {
            return;
        }
        let settled = self.row.as_mut().and_then(|row| row.settle(outcome));
        let Some(spoken) = &mut self.spoken else {
            return;
        };
        let Some(settled) = settled else {
            // Those of a row that is no longer there say nothing either.
            if rates::is_known(outcome.tag) {
                spoken.rates.learn(outcome);
            }
            return;
        };
        self.is_muddled |= settled.is_muddled;
        let outcome = Outcome {
            tag: settled.tag,
            is_sent: settled.is_sent,
            ..*outcome
        };
        spoken
            .rates
            .learn_row(&outcome, settled.count, settled.arrived);
    }

    fn hear(&mut self, arrival: Arrival) {
        const IS_CONTROL: u8 = 0x04;
        let Arrival {
            mut frame,
            strength,
        } = arrival;
        let now = self.radio.link.now();
        self.arrived = now;
        if let Some((from, priority, first)) = group::read_skip(&frame) {
            self.state.skip(from, priority, first, now);
            return;
        }
        if header(&frame).is_none() || frame[0] & 0x0C == IS_CONTROL {
            return;
        }
        air::join(&mut frame);
        let place = self.radio.channel;
        let channel = Channel {
            band: if place.is_five() {
                Band::Five
            } else {
                Band::Two
            },
            number: place.0,
        };
        if let Some(strength) = strength {
            let signal = self.radio.floor() + i32::from(strength);
            self.signal = signal.clamp(-127, 0) as i8;
        }
        let was_protected = frame[1] & flag::PROTECTED != 0;
        let (mut key, mut number) = (0, None);
        if was_protected {
            let Some(opened) = self.open_frame(&mut frame) else {
                return;
            };
            (key, number) = (opened.0, Some(opened.1));
        }
        let from_network = |one: &wifi_card::Joined| one.network.mac == frame[10..16];
        if frame[0] == kind::BEACON
            && let Some(strength) = strength
            && self.state.joined().is_some_and(from_network)
        {
            self.radio.follow_strength(strength.into());
        }
        if let Some(search) = &mut self.search
            && search.is_away
            && !search.name.is_empty()
            && says_channel(&frame, channel)
        {
            search.hears_network = true;
        }
        let received = Received {
            frame,
            channel,
            signal: self.signal,
            was_protected,
            key,
            number,
            is_next: false,
        };
        self.state.hear(received, now);
    }

    /// Takes away the encryption. Returns with which key it came, and its number.
    fn open_frame(&self, frame: &mut Vec<u8>) -> Option<(u8, u64)> {
        let size = header(frame)?;
        let key = frame.get(size + 3)? >> 6;
        if frame[4] & 1 == 0 {
            let (own, _) = self.keys.pairwise.as_ref()?;
            return Some((key, ccmp::open(own, frame)?));
        }
        let which = usize::from(key);
        if let Some((own, signing)) = &self.keys.old[which] {
            return Some((key, tkip::open(own, signing, frame)?));
        }
        // What is for everyone about the network itself does not go with this key.
        let own = self.keys.group[which].filter(|_| is_data(frame))?;
        Some((key, ccmp::open(&own, frame)?))
    }

    /// Everything that has happened. If the chip has failed, it has to be started again, and then this
    /// says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>, L::Error> {
        self.look_at_everything()?;
        match self.state.due(self.radio.link.now()) {
            Some(Due::StopSearch) => self.stop_search()?,
            Some(Due::Leave) => {
                self.leave()?;
                self.state.lost();
            }
            None => {}
        }
        while let Some(order) = self.state.next_order() {
            self.arrange(order)?;
        }
        if core::mem::take(&mut self.is_muddled) {
            // It says that the network has answered, but not what. After that it can stop hearing.
            let all = self.search.is_some();
            self.go(self.radio.channel, all)?;
        }
        if self.search.is_some() {
            self.go_on_searching()?;
        }
        self.look_after()?;
        self.feed()?;
        Ok(self.state.take())
    }

    /// What the network says of the frames that go in a row.
    fn arrange(&mut self, order: Order) -> Result<(), L::Error> {
        match order {
            // The chip says by itself which ones of those that come have arrived.
            Order::Begin(begin) => {
                if let Some((frame, is_protected)) = self.state.begin(&begin, self.mac()) {
                    self.send_now(&frame, is_protected)?;
                }
                return Ok(());
            }
            Order::End(_) => return Ok(()),
            Order::Accept {
                priority,
                first,
                size,
            } => {
                self.numbers[usize::from(priority & 7)] = first;
                let limits = self.spoken.as_ref().map(|spoken| spoken.limits);
                self.row = limits.map(|limits| Row::new(first, size, limits));
            }
            Order::Refuse(_) => {
                // Those that were waiting go out one by one.
                let left = self.row.take().map(Row::leftover);
                self.come_home()?;
                self.late.extend(left.into_iter().flatten());
            }
        }
        let held = self.state.go_on(self.row.is_some());
        if held.is_empty() && self.late.is_empty() {
            return Ok(());
        }
        self.come_home()?;
        for (frame, is_protected) in held {
            let Some(own) = self.dress(&frame, is_protected) else {
                continue;
            };
            match &mut self.row {
                Some(row) => row.add(own.number, own.frame, own.size, own.is_usual),
                None => self.late.push_back((own.frame, own.size, own.is_usual)),
            }
        }
        self.feed()
    }

    /// Gives the chip those that go in a row, if it is with its network.
    fn feed(&mut self) -> Result<(), L::Error> {
        if self.search.as_ref().is_some_and(|search| search.is_away) {
            return Ok(());
        }
        while let Some((frame, size, is_usual)) = self.late.pop_front() {
            if !self.give(&frame, size, is_usual)? {
                self.late.push_front((frame, size, is_usual));
                return Ok(());
            }
        }
        self.tell_first()?;
        let slowest = self.slowest(kind::PRIORITY_DATA);
        while let (Some(row), Some(spoken)) = (&mut self.row, &mut self.spoken) {
            let Some(is_usual) = row.next() else {
                break;
            };
            let room = self.radio.link.room(queue::NORMAL);
            if room == 0 {
                break;
            }
            let (ways, tag, is_row) = if is_usual && row.goes_alone() {
                let (ways, tag) = spoken.rates.choose();
                (ways, tag, false)
            } else if is_usual {
                spoken.rates.choose_row()
            } else {
                (alone(slowest, SLOW_TIMES), rates::UNCOUNTED, false)
            };
            let Some(ready) = row.take(&ways, !is_row, room) else {
                break;
            };
            let mut outgoing = Outgoing {
                queue: queue::NORMAL,
                frame: &[],
                size: ready.size,
                ways,
                is_answered: true,
                has_correction: is_usual && spoken.has_correction,
                warning: slowest,
                tag: row.next_tag(),
            };
            // The first chips cannot send so much after asking for silence.
            const FITS_AFTER: usize = 8 * 1024;
            let is_long = self.radio.kind.is_5416() && ready.size > FITS_AFTER;
            finish(
                &self.radio,
                &mut outgoing,
                is_usual && spoken.warns && !is_long,
            );
            if self.radio.link.send_row(&outgoing, &ready.parts())? {
                row.sent(ready, tag, &ways);
            } else {
                row.give_back(ready);
                break;
            }
        }
        Ok(())
    }

    /// If some have been lost for good, the network is told not to wait for them.
    fn tell_first(&mut self) -> Result<(), L::Error> {
        const ASKS_WHICH: u8 = 0x84;
        const HAS_THEM_AS_NUMBERS: u8 = 1 << 2;
        let own = self.radio.place.mac;
        let slowest = self.slowest(kind::PRIORITY_DATA);
        let (Some(row), Some(joined)) = (&mut self.row, self.state.joined()) else {
            return Ok(());
        };
        let Some(first) = row.owed() else {
            return Ok(());
        };
        let mut frame = Vec::from([ASKS_WHICH, 0, 0, 0]);
        frame.extend(joined.network.mac);
        frame.extend(own);
        frame.extend([HAS_THEM_AS_NUMBERS, 0]);
        frame.extend((first << 4).to_le_bytes());
        if self.radio.link.room(queue::NORMAL) == 0 {
            return Ok(());
        }
        let mut outgoing = Outgoing {
            queue: queue::NORMAL,
            frame: &frame,
            size: frame.len() + air::CHECK,
            ways: alone(slowest, SLOW_TIMES),
            is_answered: true,
            has_correction: false,
            warning: slowest,
            tag: row.telling(),
        };
        finish(&self.radio, &mut outgoing, false);
        self.radio.link.send(&outgoing)?;
        Ok(())
    }

    /// What nobody else looks after: how the radio is, and whether the chip goes on working.
    fn look_after(&mut self) -> Result<(), L::Error> {
        const SECOND: u64 = 1000;
        const NOISE: u64 = 30_000;
        const SAMPLES: u64 = 20 * 60 * 1000;
        const STUCK: u64 = 2000;
        const SILENT: u64 = 4000;
        let radio = &mut self.radio;
        radio.look_at_bluetooth()?;
        let now = radio.link.now();
        if now < self.turns.second {
            return Ok(());
        }
        self.turns.second = now + SECOND;
        if radio.is_switched_off()? {
            return Err(Failure::SwitchedOff);
        }
        let is_stuck = now.saturating_sub(self.sent) > STUCK;
        let is_away = self.search.as_ref().is_some_and(|search| search.is_away);
        let is_deaf = self.state.joined().is_some() && now.saturating_sub(self.arrived) > SILENT;
        if radio.is_dead()? || radio.has_stopped()? || is_stuck || is_deaf && !is_away {
            let all = self.search.is_some();
            let channel = self.radio.channel;
            return self.go(channel, all);
        }
        if radio.home == Some(radio.channel) {
            radio.look_at_ani()?;
            if now >= self.turns.samples {
                if radio.known.is_even {
                    // It changes with the heat.
                    radio.known.is_even = false;
                    radio.begin_samples()?;
                } else if radio.look_at_samples()? {
                    self.turns.samples = now + SAMPLES;
                }
            }
        }
        if now >= self.turns.noise {
            self.turns.noise = now + NOISE;
            radio.look_at_noise()?;
            if radio.kind.is_old() {
                radio.look_at_amplifier(false)?;
                radio.follow_heat()?;
            }
        }
        Ok(())
    }

    pub fn perform(&mut self, action: &Action) -> Result<(), L::Error> {
        match action {
            Action::Scan(name) => self.search(name),
            Action::Join(network) => self.join(network),
            Action::Send {
                frame,
                is_protected,
            } => self.send(frame, *is_protected),
            Action::Enter {
                number,
                elements,
                has_priorities,
            } => self.enter(*number, elements, *has_priorities),
            Action::Install(key) => self.install(key),
            Action::Leave => {
                // The last thing that has been said to the network has to have gone out.
                self.finish_sending(20)?;
                self.leave()
            }
        }
    }

    /// Waits for what is pending to go out.
    fn finish_sending(&mut self, most: u64) -> Result<(), L::Error> {
        let start = self.radio.link.now();
        loop {
            self.look_at_everything()?;
            let waited = self.radio.link.now().saturating_sub(start);
            if self.radio.link.waiting() == 0 || waited >= most {
                return Ok(());
            }
            self.radio.link.rest(waited);
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<(), L::Error> {
        if !self.state.can_search() {
            return Ok(());
        }
        let now = self.radio.link.now();
        self.search = Some(Search {
            name: name.get(..name.len().min(32)).unwrap_or(&[]).into(),
            done: 0,
            until: now,
            is_away: false,
            since_home: 0,
            has_asked: false,
            hears_network: false,
        });
        self.state.search(now);
        self.go_on_searching()
    }

    /// Goes to the next channel if it has already been long enough in this one.
    fn go_on_searching(&mut self) -> Result<(), L::Error> {
        /// How many channels it goes to before it goes back to its network.
        const AWAY: u32 = 2;
        const AT_HOME: u64 = 100;
        /// Where it asks, they answer at once; in the others it has to wait for the beacons, which
        /// come ten times each second.
        const ASKING: u64 = 60;
        const LISTENING: u64 = 115;
        /// How long it waits for what it has already given to the chip.
        const PATIENCE: u64 = 20;
        self.ask_by_name()?;
        let now = self.radio.link.now();
        let Some(search) = self.search.as_ref().filter(|search| now >= search.until) else {
            return Ok(());
        };
        let next = self.channels().nth(search.done);
        if next.is_some() && self.is_in() && search.since_home >= AWAY {
            self.come_home()?;
            let now = self.radio.link.now();
            if let Some(search) = &mut self.search {
                (search.until, search.since_home) = (now + AT_HOME, 0);
            }
            return Ok(());
        }
        let Some(channel) = next else {
            return self.stop_search();
        };
        if self.is_in() && !search.is_away {
            // What is still going out would tell it the opposite.
            self.finish_sending(PATIENCE)?;
            // The network keeps what is for this computer.
            self.say_awake(false)?;
        }
        self.go(of(channel), true)?;
        // In some countries nobody can speak in the last ones, or not before hearing a network.
        const LAST: u8 = 11;
        let asks = channel.band == Band::Two && channel.number <= LAST;
        if asks {
            self.ask_who_is_there(channel)?;
        }
        let now = self.radio.link.now();
        if let Some(search) = &mut self.search {
            search.is_away = true;
            search.done += 1;
            search.since_home += 1;
            (search.has_asked, search.hears_network) = (asks, false);
            search.until = now + if asks { ASKING } else { LISTENING };
        }
        Ok(())
    }

    /// Where nobody can speak before hearing a network, once one has been heard it is asked for the
    /// one that does not say its name.
    fn ask_by_name(&mut self) -> Result<(), L::Error> {
        const ASKING: u64 = 60;
        let now = self.radio.link.now();
        let Some(search) = &mut self.search else {
            return Ok(());
        };
        if search.has_asked || !search.hears_network {
            return Ok(());
        }
        search.has_asked = true;
        search.until = search.until.max(now + ASKING);
        let place = search.done.saturating_sub(1);
        match self.channels().nth(place) {
            Some(channel) => self.ask_who_is_there(channel),
            None => Ok(()),
        }
    }

    fn ask_who_is_there(&mut self, channel: Channel) -> Result<(), L::Error> {
        let mut body = Vec::new();
        let name = self.search.as_ref().map_or(&[][..], |search| &search.name);
        element::write(&mut body, piece::NAME, name);
        element::write_rates(&mut body, station::rates(channel.band));
        if let Some(faster) = self.faster() {
            body.extend(faster.element());
        }
        let asks = frame::management(kind::PROBE, EVERYONE, self.mac(), EVERYONE, &body);
        self.put_out(&asks, false)
    }

    /// Goes back to the channel of its network, if it was in another one.
    fn come_home(&mut self) -> Result<(), L::Error> {
        let is_away = self.search.as_mut().map(|search| &mut search.is_away);
        if !is_away.is_some_and(core::mem::take) {
            return Ok(());
        }
        let Some(channel) = self.state.joined().map(|joined| joined.network.channel) else {
            return Ok(());
        };
        self.go(of(channel), true)?;
        if self.is_in() {
            self.say_awake(true)?;
        }
        Ok(())
    }

    /// Tells the network whether it can send what it keeps for this computer.
    fn say_awake(&mut self, is_awake: bool) -> Result<(), L::Error> {
        const SLEEPS: u8 = 1 << 4;
        /// It has to have gone out before the channel changes.
        const PATIENCE: u64 = 20;
        let Some(to) = self.state.joined().map(|joined| joined.network.mac) else {
            return Ok(());
        };
        let mut empty = frame::management(kind::EMPTY, to, self.mac(), to, &[]);
        empty[1] = flag::TO | if is_awake { 0 } else { SLEEPS };
        self.put_out(&empty, false)?;
        if !is_awake {
            self.finish_sending(PATIENCE)?;
        }
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), L::Error> {
        if self.search.is_some() {
            self.come_home()?;
            self.search = None;
            if self.state.joined().is_some() {
                self.radio.set_filter(false)?;
            }
        }
        self.state.finish_search(self.radio.link.now());
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        if !self.has(network.channel.band) {
            return Ok(());
        }
        self.stop_search()?;
        self.leave()?;
        let channel = of(network.channel);
        self.radio.home = Some(channel);
        self.radio.place.network = network.mac;
        self.radio.limit = limit(network, self.radio.board.gain(channel.is_five()));
        self.go(channel, false)?;
        self.meet(network, None)?;
        self.state.join(network, self.radio.link.now());
        Ok(())
    }

    fn enter(
        &mut self,
        number: u16,
        elements: &[u8],
        has_priorities: bool,
    ) -> Result<(), L::Error> {
        const PROTECTION: u8 = 42;
        const USES_IT: u8 = 1 << 1;
        const HAS_SHORT_SLOTS: u16 = 1 << 10;
        let Some(network) = self.state.enter(self.radio.link.now()) else {
            return Ok(());
        };
        // The first number that is announced to it is how many it has been sent since here.
        self.numbers[0] = 0;
        self.row = None;
        self.late.clear();
        let known = [elements, &network.elements];
        // Without priorities there is none of this either.
        let own = self.faster();
        let faster = own.and_then(|own| known.iter().find_map(|one| own.shared(one)));
        let faster = faster.filter(|_| has_priorities);
        let is_two = network.channel.band == Band::Two;
        let warns = is_two
            && known.iter().any(|one| {
                let said = element::find(one, PROTECTION);
                said.is_some_and(|said| said.body.first().is_some_and(|how| how & USES_IT != 0))
            });

        let legacy = network::speeds(&network).all;
        let names = station::rates(network.channel.band).iter();
        let mut speeds: Vec<(u8, bool)> = names
            .enumerate()
            .filter(|&(at, _)| legacy >> at & 1 != 0)
            .filter_map(|(_, &speed)| Some((air::rate(speed)?, false)))
            .collect();
        let mut has_correction = false;
        if let Some(faster) = &faster {
            let streams = self.radio.streams(self.radio.speaks);
            let has_short_pause = faster.abilities & ability::SHORT_PAUSE != 0;
            has_correction = faster.abilities & ability::CORRECTION != 0;
            let all = (0..8 * streams)
                .filter(|which| faster.speeds[usize::from(which / 8)] >> (which % 8) & 1 != 0);
            let all: Vec<_> = all
                .map(|which| (air::faster(which), has_short_pause))
                .collect();
            if !all.is_empty() {
                speeds = all;
            }
        }
        self.meet(&network, faster.as_ref())?;
        self.spoken = Some(Spoken {
            rates: Rates::new(speeds, self.slowest(kind::DATA)),
            has_correction,
            warns,
            limits: Limits {
                network: faster.as_ref().map_or(0, |own| own.limits),
                longest: LONGEST,
                is_shared: self.radio.has_mci(),
                first_gaps: self.first_gaps()?,
            },
        });

        let radio = &mut self.radio;
        radio.place.number = number;
        radio.say_network()?;
        let is_short = !is_two || network.abilities & HAS_SHORT_SLOTS != 0;
        radio.set_slot(if is_short { 9 } else { 20 })?;
        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        // The usual traffic, that of the background, that of video and that of voice.
        const QUEUES: [usize; 4] = [queue::NORMAL, queue::BACKGROUND, queue::VIDEO, queue::VOICE];
        let waits = network::waits(said, has_priorities);
        for (queue, wait) in QUEUES.into_iter().zip(waits) {
            radio.waits[queue] = wait;
            radio.set_queue(queue as u32)?;
        }
        // The network may give less time to each one.
        let most = u32::from(radio.waits[queue::NORMAL].most) * 32;
        if let Some(spoken) = self.spoken.as_mut().filter(|_| most > 0) {
            spoken.limits.longest = most.min(LONGEST);
        }
        if faster.is_some() && radio.link.room(queue::NORMAL) > 0 {
            self.state.send_groups();
        }
        if radio.has_mci() {
            radio.say_channels()?;
        }
        Ok(())
    }

    /// How many gaps the chip needs after the first one of a row.
    fn first_gaps(&mut self) -> Result<u8, L::Error> {
        const NEEDS_THEM: u32 = 1 << 23;
        const MANY: u8 = 60;
        let radio = &mut self.radio;
        if radio.kind.is_old() || radio.kind.model == Model::Ar9580 {
            return Ok(0);
        }
        let how = radio.link.read(AR_ENT_OTP)?;
        Ok(if how & NEEDS_THEM != 0 { MANY } else { 0 })
    }

    /// Those that choose the speeds by themselves have to know which ones there are.
    fn meet(&mut self, network: &Network, faster: Option<&Faster>) -> Result<(), L::Error> {
        const IS_NEEDED: u8 = 0x80;
        let legacy = network::speeds(network).all;
        let names = station::rates(network.channel.band).iter().enumerate();
        let own = names.filter(|&(at, _)| legacy >> at & 1 != 0);
        let mut speeds: Vec<u8> = own.map(|(_, &speed)| speed & !IS_NEEDED).collect();
        if speeds.is_empty() {
            // The slowest one, which everyone understands.
            speeds.push(2);
        }
        let own = 8 * self.radio.streams(self.radio.speaks);
        let has = |which: &u8| {
            let part = usize::from(which / 8);
            faster.is_some_and(|own| own.speeds[part] >> (which % 8) & 1 != 0)
        };
        let has_short_pause = faster.is_some_and(|own| own.abilities & ability::SHORT_PAUSE != 0);
        self.radio.link.meet(&Partner {
            mac: network.mac,
            speeds,
            faster: (0..own).filter(has).collect(),
            has_short_pause,
        })
    }

    fn install(&mut self, key: &Key) -> Result<(), L::Error> {
        if self.state.joined().is_none() {
            return Ok(());
        }
        let which = usize::from(key.number & 3);
        match (key.kind, key.signing) {
            // They are not checked, and they are not believed.
            (KeyKind::Management, _) => return Ok(()),
            (KeyKind::Pairwise, _) => {
                self.keys.pairwise = Some((key.key, key.number & 3));
                self.keys.used = 0;
            }
            (KeyKind::Group, None) => {
                self.keys.old[which] = None;
                self.keys.group[which] = Some(key.key);
            }
            (KeyKind::Group, Some(signing)) => {
                let [ours, ..] = signing.as_chunks().0 else {
                    return Ok(());
                };
                self.keys.group[which] = None;
                self.keys.old[which] = Some((key.key, *ours));
            }
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        if self.state.joined().is_none() {
            return Ok(());
        }
        let now = self.radio.link.now();
        let (is_kept, asks) = self.state.hold(frame, is_protected, self.mac(), now);
        if let Some((frame, is_protected)) = asks {
            self.send_now(&frame, is_protected)?;
        }
        if is_kept {
            return Ok(());
        }
        self.send_now(frame, is_protected)
    }

    fn send_now(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        self.come_home()?;
        self.put_out(frame, is_protected)
    }

    /// The speed that everyone has to understand. Its network may not listen to those that it does not
    /// ask for, but the others are looked for without knowing how they are.
    fn slowest(&self, what: u8) -> u8 {
        const ONE: u8 = 0x1B;
        const SIX: u8 = 0x0B;
        let usual = if self.radio.channel.is_five() {
            SIX
        } else {
            ONE
        };
        let network = match self.state.joined() {
            Some(joined) if what != kind::PROBE => &joined.network,
            _ => return usual,
        };
        let needed = network::speeds(network).needed;
        let all = station::rates(network.channel.band);
        let first = all.get(needed.trailing_zeros() as usize);
        first.and_then(|&speed| air::rate(speed)).unwrap_or(usual)
    }

    /// Sends a frame as it is where the radio is now.
    fn put_out(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        /// The rest are lost, as in any other queue that is full.
        const MOST: usize = 256;
        let is_late = self.late.len() >= MOST && is_of_row(frame);
        let Some(own) = self.dress(frame, is_protected).filter(|_| !is_late) else {
            return Ok(());
        };
        match &mut self.row {
            Some(row) if is_of_row(frame) => {
                row.add(own.number, own.frame, own.size, own.is_usual);
                self.feed()
            }
            // Not before those that are already waiting.
            _ if is_of_row(frame) && !self.late.is_empty() => {
                self.late.push_back((own.frame, own.size, own.is_usual));
                self.feed()
            }
            _ => {
                // If there is no room, it is lost, as in the air.
                self.give(&own.frame, own.size, own.is_usual)?;
                Ok(())
            }
        }
    }

    /// Gives a frame its number, and closes it. `None` if it cannot go.
    fn dress(&mut self, frame: &[u8], is_protected: bool) -> Option<Dressed> {
        if header(frame).is_none_or(|size| size > frame.len()) {
            return None;
        }
        let mut frame = Vec::from(frame);
        let own = priority(&frame);
        let is_for_many = frame[4] & 1 != 0;
        let is_data = matches!(frame[0], kind::DATA | kind::PRIORITY_DATA);
        // The keys go slowly: without them there is nothing else.
        let is_usual = is_data && !is_for_many && !is_of_keys(&frame);
        let row = self.row.as_ref().filter(|_| is_of_row(&frame));
        if row.is_some_and(Row::is_full) || frame.len() + SPREAD > LONGEST_FRAME {
            // It is lost before it has a number: the network would wait for it.
            return None;
        }
        // Everything has its number: the chip does not give it.
        const WITHOUT: usize = 16;
        let which = own.filter(|_| is_data).map_or(WITHOUT, usize::from);
        let number = self.numbers[which];
        self.numbers[which] = (number + 1) & 0xFFF;
        frame[22..24].copy_from_slice(&(number << 4).to_le_bytes());
        if is_protected {
            let (key, _) = self.keys.pairwise.as_ref()?;
            self.keys.used += 1;
            ccmp::close(key, self.keys.used, &mut frame)?;
        }
        let size = frame.len() + air::CHECK;
        air::spread(&mut frame);
        Some(Dressed {
            number,
            frame,
            size,
            is_usual,
        })
    }

    /// Gives the chip a frame that already has everything. False if there is no room.
    fn give(&mut self, frame: &[u8], size: usize, is_usual: bool) -> Result<bool, L::Error> {
        let is_for_many = frame[4] & 1 != 0;
        let is_data = matches!(frame[0], kind::DATA | kind::PRIORITY_DATA);
        let slowest = self.slowest(frame[0]);
        let mut outgoing = Outgoing {
            queue: if is_data {
                queue::of(priority(frame))
            } else {
                queue::VOICE
            },
            frame,
            size,
            ways: alone(slowest, if is_for_many { 1 } else { SLOW_TIMES }),
            is_answered: !is_for_many,
            has_correction: false,
            warning: slowest,
            tag: rates::UNCOUNTED,
        };
        let mut warns = false;
        if let Some(spoken) = self.spoken.as_mut().filter(|_| is_usual) {
            (outgoing.ways, outgoing.tag) = spoken.rates.choose();
            outgoing.has_correction = spoken.has_correction;
            warns = spoken.warns;
        }
        finish(&self.radio, &mut outgoing, warns);
        self.radio.link.send(&outgoing)
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        if self.state.leave().is_none() {
            return Ok(());
        }
        self.spoken = None;
        self.row = None;
        self.late.clear();
        self.keys = Keys::default();
        self.radio.link.part()?;
        self.radio.leave()?;
        self.radio.set_filter(true)
    }
}

/// How many times one goes when it only goes with the slowest speed.
const SLOW_TIMES: u8 = 8;
/// How long one of those that go in a row can last, in microseconds.
const LONGEST: u32 = 4096;
/// What the chip can need between the header and the rest.
const SPREAD: usize = 3;
/// With what is added when it is encrypted, it fits in its place.
const LONGEST_FRAME: usize = crate::pci::LONGEST - 16;

/// A frame that is ready to go out.
struct Dressed {
    number: u16,
    frame: Vec<u8>,
    /// In the air, with its check.
    size: usize,
    /// Not so with those that go alone and slowly.
    is_usual: bool,
}

/// The data that can go in a row: that of the usual priority, for the network.
fn is_of_row(frame: &[u8]) -> bool {
    let is_data = frame.first() == Some(&kind::PRIORITY_DATA);
    is_data && frame.get(4).is_some_and(|to| to & 1 == 0) && priority(frame) == Some(0)
}

/// With only one speed.
fn alone(rate: u8, times: u8) -> [Way; WAYS] {
    let mut ways = [Way::default(); WAYS];
    (ways[0].rate, ways[0].times) = (rate, times);
    ways
}

/// What only depends on the speeds, and on how long it is.
fn finish<L: Link>(radio: &Radio<L>, outgoing: &mut Outgoing, warns: bool) {
    for way in outgoing.ways.iter_mut().filter(|way| way.times > 0) {
        let lasts = air::lasts(way.rate, outgoing.size, way.has_short_pause);
        way.lasts = lasts.min(0x7FFF) as u16;
        way.chains = radio.chains_for(way.rate);
        way.warns = warns && !air::is_old(way.rate);
    }
}

/// How much it can speak in a network, in half decibels over a milliwatt.
fn limit(network: &Network, gain: i32) -> u8 {
    /// What is allowed almost everywhere, in decibels.
    const USUAL: i32 = 20;
    const LESS: u8 = 32;
    /// With this it is not a channel, but other rules.
    const RULES: u8 = 201;
    let number = network.channel.number;
    let own = element::find(&network.elements, piece::COUNTRY).and_then(|country| {
        let rows = country.body.get(3..)?.as_chunks::<3>().0;
        let step = if number > 14 { 4 } else { 1 };
        let mut rows = rows.iter().filter(|row| row[0] < RULES);
        let row = rows.find(|&&[first, count, _]| {
            let last = u32::from(first) + u32::from(count.saturating_sub(1)) * step;
            number >= first && u32::from(number) <= last
        })?;
        Some(i32::from(row[2]))
    });
    let less = element::find(&network.elements, LESS).and_then(|one| one.body.first().copied());
    let most = own.unwrap_or(USUAL).min(USUAL) - i32::from(less.unwrap_or(0));
    // What the antenna adds counts too.
    (2 * most - gain.max(0)).clamp(0, 2 * USUAL) as u8
}

/// Whether it is the beacon of a network of that channel. In 2.4 GHz those of the ones next to it are
/// also heard.
fn says_channel(frame: &[u8], channel: Channel) -> bool {
    /// The header, and the time, how often it comes and what it can do.
    const BEFORE: usize = 24 + 12;
    let Some(elements) = frame.get(BEFORE..).filter(|_| frame[0] == kind::BEACON) else {
        return false;
    };
    let said = element::find(elements, piece::CHANNEL);
    said.is_none_or(|own| own.body == [channel.number])
}
