//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::country::Allowed;
use crate::frames::{self, Frames, WITHOUT_PRIORITY};
use crate::link::{self, Link, Told};
use crate::pci::{Board, Family};
use crate::place;
use crate::start::Step;
use crate::wmi::{
    self, News, Order, Peer, Radio, SEARCHES, Services, Start, own, peer, peer_flag, service,
};
use crate::{Failure, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Mac, security};
use wifi_card::air::{Received, header, is_data};
use wifi_card::group::Order as Group;
use wifi_card::network::{Faster, ability, every, speeds, waits};
use wifi_card::wide::{Own, Place, Used, Width, ability as wide};
use wifi_card::{Due, Slot, State, ccmp};

/// What the program has said, for whoever was waiting for it.
#[derive(Default)]
pub(crate) struct Noted {
    pub services: Option<Services>,
    pub more: Vec<u32>,
    pub radios: [Option<Radio>; 2],
    pub has_radios: bool,
    pub has_all: bool,
    /// What the last family says that it can do, in its last message.
    pub more_flags: u32,
    pub ready: Option<Mac>,
    pub rules: Option<Vec<crate::country::Rule>>,
    pub version: Option<u8>,
    is_broken: bool,
    has_started: Option<bool>,
    has_stopped: bool,
    has_entered: bool,
    has_key: Option<bool>,
    has_deleted: bool,
    is_out: bool,
    /// The numbers with which the program knows the networks.
    peers: Vec<(u16, Mac)>,
}

impl Noted {
    /// Whether it has said, until now, that it can do something.
    pub fn has(&self, which: usize) -> bool {
        let services = Services {
            more: self.more.clone(),
            ..Services::default()
        };
        services.has(which)
    }
}

pub struct Chip<S> {
    pub(crate) link: Link<S>,
    /// It is there once the program works.
    pub(crate) frames: Option<Box<Frames>>,
    pub(crate) board: Board,
    pub(crate) family: Family,
    pub(crate) step: Step,
    pub(crate) services: Services,
    pub(crate) allowed: Vec<Allowed>,
    pub(crate) mac: Mac,
    pub(crate) noted: Noted,
    state: Box<State>,
    /// The number of the last search.
    turn: u32,
    /// Where it has been told to be.
    place: Option<Place>,
    /// How it uses it.
    mode: u32,
    /// What the network has been told that it is, even if it has not let this computer in.
    peer: Option<Mac>,
    /// The key of this computer is there, and so many frames that are not data have been encrypted with
    /// it: they are counted apart from the others.
    has_key: bool,
    count: u64,
    /// Since when nothing goes out.
    stuck: Option<u64>,
}

impl<S: Slot> Chip<S> {
    /// `None` if it is not one of these cards.
    pub fn new(slot: S, board: Board) -> Option<Self> {
        let family = Family::of(board.product)?;
        Some(Self {
            link: Link::new(slot, family),
            frames: None,
            board,
            family,
            step: Step::Identify,
            services: Services::default(),
            allowed: Vec::new(),
            mac: [0; 6],
            noted: Noted::default(),
            state: new_state(),
            turn: 0,
            place: None,
            mode: 0,
            peer: None,
            has_key: false,
            count: 0,
            stuck: None,
        })
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    pub(crate) fn antennas(&self) -> u8 {
        const MOST: u8 = 2;
        self.services.antennas.clamp(1, MOST)
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let two = self.services.two.map(|_| Band::Two);
        let five = self.services.five.map(|_| Band::Five);
        let bands = two.into_iter().chain(five);
        bands
            .map(|band| (band, self.own(band).elements()))
            .collect()
    }

    fn own(&self, band: Band) -> Own {
        /// That it corrects what it receives, or both what it receives and what it sends.
        const CORRECTS: u32 = 1 << 6;
        const CORRECTS_BOTH: u32 = 1 << 12 | 1 << 13;
        let radio = match band {
            Band::Two => self.services.two,
            _ => self.services.five,
        };
        let radio = radio.unwrap_or_default();
        let said = radio.faster;
        let corrects = said & CORRECTS != 0 || said & CORRECTS_BOTH == CORRECTS_BOTH;
        let antennas = radio.antennas.clamp(1, self.antennas());
        let faster = Faster::own(antennas, corrects);
        Own::new(band, faster, corrects, radio.fastest != 0)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.link.engines = None;
        self.frames = None;
        self.noted = Noted::default();
        self.state.forget();
        self.stuck = None;
        self.peer = None;
        self.forget_network();
    }

    fn forget_network(&mut self) {
        (self.place, self.has_key, self.count) = (None, false, 0);
    }

    fn now(&mut self) -> u64 {
        self.link.bus.slot.now()
    }

    /// The part of the frames, and the way to the card.
    fn frames(&mut self) -> Result<(&mut Frames, &mut Link<S>)> {
        let frames = self.frames.as_mut().ok_or(Failure::Silent)?;
        Ok((frames, &mut self.link))
    }

    /// Reads the next things that have arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool> {
        // What is not data goes first: a network lets this computer in, and then it sends data.
        let mut has_some = true;
        match self.link.next()? {
            None => has_some = false,
            Some(Told::Agreement(_) | Told::Nobody) => {}
            Some(Told::Orders(body)) => {
                if let Some((number, body)) = link::split(&body) {
                    self.listen(wmi::read(number, body));
                }
            }
            Some(Told::Frames(body)) => {
                let news = self.frames.as_mut().and_then(|one| one.read(&body));
                if let Some(news) = news {
                    self.take(news);
                }
            }
        }
        if !has_some && let Some(frames) = &mut self.frames {
            let mut heard = Vec::new();
            has_some = frames.look(&mut self.link.bus, &mut heard)?;
            let now = self.now();
            for received in heard {
                self.state.hear(received, now);
            }
        }
        Ok(has_some)
    }

    fn listen(&mut self, news: News) {
        match news {
            News::Services(services) => self.noted.services = Some(services),
            News::MoreServices(more) => self.noted.more = more,
            News::Radios(radios) => {
                (self.noted.radios, self.noted.has_radios) = (radios, true);
            }
            News::LastServices(flags) => {
                (self.noted.has_all, self.noted.more_flags) = (true, flags);
            }
            News::Ready(mac) => self.noted.ready = Some(mac),
            News::Rules(rules) => self.noted.rules = Some(rules),
            News::Searched(number) if number == SEARCHES | self.turn => {
                let now = self.now();
                self.state.finish_search(now);
            }
            News::Heard(heard) => {
                if let Some(received) = open(heard) {
                    let now = self.now();
                    self.state.hear(received, now);
                }
            }
            News::Started(is_right) => self.noted.has_started = Some(is_right),
            News::Stopped => self.noted.has_stopped = true,
            News::Entered => self.noted.has_entered = true,
            News::Key(is_right) => self.noted.has_key = Some(is_right),
            News::PeerDeleted => self.noted.has_deleted = true,
            News::PutOut => self.noted.is_out = true,
            News::Sent(number) => {
                if let Some(frames) = &mut self.frames {
                    frames.release(number);
                }
            }
            News::Broken => self.noted.is_broken = true,
            News::Searched(_) | News::Other => {}
        }
    }

    fn take(&mut self, news: frames::News) {
        match news {
            frames::News::Version(version) => self.noted.version = Some(version),
            frames::News::Peer { number, mac } => {
                self.noted.peers.retain(|one| one.0 != number);
                self.noted.peers.push((number, mac));
            }
            frames::News::PeerGone(number) => self.noted.peers.retain(|one| one.0 != number),
        }
    }

    /// Looks at what comes until it is so, and says whether it has been.
    pub(crate) fn until(
        &mut self,
        patience: u64,
        mut is_so: impl FnMut(&mut Self) -> bool,
    ) -> Result<bool> {
        let begun = self.now();
        loop {
            let has_more = self.look()?;
            if is_so(self) {
                return Ok(true);
            }
            if self.noted.is_broken && self.step != Step::Ready {
                return Err(Failure::Nonsense);
            }
            let waited = self.now().saturating_sub(begun);
            if waited >= patience {
                return Ok(false);
            }
            if !has_more {
                self.link.tidy()?;
                self.link.bus.slot.rest(waited);
            }
        }
    }

    pub(crate) fn wait(
        &mut self,
        patience: u64,
        is_so: impl FnMut(&mut Self) -> bool,
    ) -> Result<()> {
        match self.until(patience, is_so)? {
            true => Ok(()),
            false => Err(Failure::Silent),
        }
    }

    /// Sends an order, when there is room for it.
    pub(crate) fn order(&mut self, order: Order) -> Result<()> {
        const PATIENCE: u64 = 3000;
        if !self.link.has_room(&order)? {
            // If it cannot be known, it is known when it is sent.
            self.wait(PATIENCE, |own| own.link.has_room(&order).unwrap_or(true))?;
        }
        self.link.order(&order)
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        if self.step != Step::Ready {
            return Err(Failure::Silent);
        }
        for _ in 0..MOST {
            if !self.look()? {
                break;
            }
        }
        self.link.tidy()?;
        let now = self.now();
        match self.state.due(now) {
            Some(Due::StopSearch) => self.stop_search()?,
            Some(Due::Leave) => self.lose()?,
            None => {}
        }
        if core::mem::take(&mut self.noted.is_out) && self.state.joined().is_some() {
            self.lose()?;
        }
        while let Some(order) = self.state.next_order() {
            self.arrange(order)?;
        }
        Ok(self.state.take())
    }

    fn lose(&mut self) -> Result<()> {
        self.leave()?;
        self.state.lost();
        Ok(())
    }

    /// The network is going to send several frames in a row, or it no longer is. What goes out in a row
    /// is arranged by the program.
    fn arrange(&mut self, order: Group) -> Result<()> {
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let (mac, is_protected) = (joined.network.mac, joined.protects_orders());
        let (priority, size, first) = match order {
            Group::Begin(begin) => (begin.priority, begin.size, Some(begin.first)),
            Group::End(priority) => (priority, 1, None),
            Group::Accept { .. } | Group::Refuse(_) => return Ok(()),
        };
        if priority >= 8 || self.peer != Some(mac) {
            return Ok(());
        }
        let (frames, link) = self.frames()?;
        let queue = frames.change(&mut link.bus, priority, size, first)?;
        self.order(wmi::queue(mac, priority, queue, size))?;
        if let Group::Begin(begin) = order {
            let answer = begin.answer();
            let answer = frame::management(kind::ACTION, mac, self.mac, mac, &answer);
            self.send(&answer, is_protected)?;
        }
        Ok(())
    }

    pub fn perform(&mut self, action: &Action) -> Result<()> {
        if self.step != Step::Ready {
            return Err(Failure::Silent);
        }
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
                const PATIENCE: u64 = 100;
                // The last thing that has been said to the network has to have gone out.
                self.until(PATIENCE, |own| {
                    own.frames.as_ref().is_none_or(|one| one.is_idle())
                })?;
                self.leave()
            }
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<()> {
        const TURNS: u32 = 0xFFF;
        const LONGEST: usize = 32;
        if !self.state.can_search() {
            return Ok(());
        }
        self.turn = (self.turn + 1) & TURNS;
        let name = if name.len() <= LONGEST { name } else { &[] };
        let mut elements = Vec::new();
        let band = match self.services.two {
            Some(_) => Band::Two,
            None => Band::Five,
        };
        element::write_rates(&mut elements, rates(band));
        elements.extend(self.own(band).elements());
        let number = SEARCHES | self.turn;
        let order = wmi::search(number, name, &self.allowed, &elements);
        // It could finish before this is over.
        let now = self.now();
        self.state.search(now);
        self.order(order)
    }

    fn stop_search(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        if !self.state.is_searching() {
            return Ok(());
        }
        self.order(wmi::stop_search(SEARCHES | self.turn))?;
        if !self.until(PATIENCE, |own| !own.state.is_searching())? {
            let now = self.now();
            self.state.finish_search(now);
        }
        Ok(())
    }

    /// Goes to where a network is.
    fn go_to(&mut self, network: &Network, used: &Used) -> Result<()> {
        const PATIENCE: u64 = 5000;
        let mut all = self.allowed.iter();
        let allowed = all.find(|one| one.channel == network.channel);
        let power = allowed.ok_or(Failure::Refused)?.power;
        let start = Start {
            interval: network.interval.max(1),
            every: every(network),
            is_faster: used.faster.is_some(),
            is_fastest: used.fastest.is_some(),
            protects_orders: security::is_protected(&network.elements),
            antennas: self.antennas(),
            power,
            is_again: self.place.is_some(),
        };
        self.noted.has_started = None;
        self.order(wmi::start(self.family, used.place, start))?;
        (self.place, self.mode) = (Some(used.place), mode(used));
        self.wait(PATIENCE, |own| own.noted.has_started.is_some())?;
        match self.noted.has_started {
            Some(true) => Ok(()),
            _ => Err(Failure::Refused),
        }
    }

    fn is_known(&self, mac: Mac) -> bool {
        self.noted.peers.iter().any(|one| one.1 == mac)
    }

    fn join(&mut self, network: &Network) -> Result<()> {
        self.stop_search()?;
        self.leave()?;
        let mut all = self.allowed.iter();
        if !all.any(|one| one.channel == network.channel) {
            return Err(Failure::Refused);
        }
        self.noted.is_out = false;
        let own = self.own(network.channel.band);
        let used = own.shared(network.channel, [&[], &network.elements]);
        let interval = network.interval.max(1).into();
        self.order(wmi::set_own(own::INTERVAL, interval))?;
        self.set_speed(network)?;
        // In the last family, `ath12k` tells the program about the network before going there. `qwz`
        // goes first, because in another way the program failed for its author when the network let
        // the computer in. There is no way to know which one is right without a real card.
        let is_peer_first = self.family == Family::Wcn7850;
        if is_peer_first {
            self.create_peer(network.mac)?;
        }
        self.go_to(network, &used)?;
        // Some forget it when they move.
        self.set_speed(network)?;
        if !is_peer_first {
            self.create_peer(network.mac)?;
        }
        self.order(wmi::waits(waits(&network.elements, false)))?;
        let now = self.now();
        self.state.join(network, now);
        Ok(())
    }

    /// Tells the program about a network, and where what comes from it is noted.
    fn create_peer(&mut self, mac: Mac) -> Result<()> {
        const PATIENCE: u64 = 3000;
        /// The first ring, and that they are shared out among all of them.
        const FIRST: u32 = 1 | 1 << 1;
        self.peer = Some(mac);
        self.order(wmi::create_peer(self.family, mac))?;
        self.wait(PATIENCE, |own| own.is_known(mac))?;
        self.order(wmi::set_peer(mac, peer::WAY_IN, FIRST))?;
        for priority in 0..place::QUEUE_COUNT as u8 {
            let (frames, link) = self.frames()?;
            let queue = frames.begin(&mut link.bus, priority);
            self.order(wmi::queue(mac, priority, queue, 1))?;
        }
        Ok(())
    }

    /// With which speed what is not data goes: the slowest one of those that everyone there has to know.
    fn set_speed(&mut self, network: &Network) -> Result<()> {
        /// The numbers of the chip for each speed, first those of 802.11b.
        const OLD: [u32; 4] = [3, 2, 1, 0];
        const USUAL: [u32; 8] = [3, 7, 2, 6, 1, 5, 0, 4];
        const IS_OLD: u32 = 1 << 8;
        const VERSION: u32 = 1 << 28;
        let known = speeds(network);
        let known = if known.needed != 0 {
            known.needed
        } else {
            known.all
        };
        let first = known.trailing_zeros() as usize;
        let old = OLD.map(|one| one | IS_OLD);
        let speed = match network.channel.band {
            Band::Two => old.iter().chain(&USUAL).nth(first),
            _ => USUAL.get(first),
        };
        match speed {
            Some(speed) => self.order(wmi::set_own(own::SPEED, speed | VERSION)),
            None => Ok(()),
        }
    }

    fn enter(&mut self, number: u16, elements: &[u8], has_priorities: bool) -> Result<()> {
        const PATIENCE: u64 = 1000;
        const LONG: u32 = 1;
        const SHORT: u32 = 2;
        const HAS_SHORT_PREAMBLE: u16 = 1 << 5;
        const HAS_SHORT_SLOTS: u16 = 1 << 10;
        let now = self.now();
        let Some(network) = &self.state.enter(now) else {
            return Ok(());
        };
        let known = [elements, &network.elements];
        let own = self.own(network.channel.band);
        // Without priorities there is none of this either.
        let used = match has_priorities {
            true => own.shared(network.channel, known),
            false => Used::little(network.channel),
        };
        // It can do more than what is told of the network, but not less.
        if self.place != Some(used.place) || self.mode < mode(&used) {
            self.go_to(network, &used)?;
        }
        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        let is_two = network.channel.band == Band::Two;
        let how = |bit: u16, is_always: bool| match network.abilities & bit != 0 || is_always {
            true => SHORT,
            false => LONG,
        };
        let slots = how(HAS_SHORT_SLOTS, !is_two);
        let preamble = how(HAS_SHORT_PREAMBLE, false);
        let has_old = is_two && has_old_ones(&network.elements);
        // It asks for room before the frames that are sent again, or before all of them if there are
        // others that do not understand these.
        let asks = if has_old { 0x21 } else { 0x11 };
        let settings = [
            (own::SLOTS, slots),
            (own::PREAMBLE, preamble),
            (own::ASKS_FIRST, asks),
            (own::PROTECTION, has_old.into()),
        ];
        let peer = self.peer(network, number, &used, has_priorities);
        self.order(wmi::waits(waits(said, has_priorities)))?;
        for (setting, value) in settings {
            self.order(wmi::set_own(setting, value))?;
        }
        self.noted.has_entered = false;
        self.order(wmi::enter(self.family, &peer))?;
        self.wait(PATIENCE, |own| own.noted.has_entered)?;
        self.order(wmi::set_peer(network.mac, peer::SAVES_ANTENNAS, 0))?;
        self.order(wmi::up(number, network.mac))?;
        self.order(wmi::set_peer(network.mac, peer::IS_ALLOWED, 1))?;
        self.state.stay_in(used.place);
        Ok(())
    }

    /// What is said of the network when it lets this computer in.
    fn peer(&self, network: &Network, number: u16, used: &Used, has_priorities: bool) -> Peer {
        /// Those of 802.11b, that go first in 2.4 GHz.
        const OLD: usize = 4;
        const IS_OLD: u8 = 1 << 7;
        const ONLY_OLD: u32 = 2;
        /// With each number, in µs.
        const PAUSES: [u32; 8] = [0, 1, 1, 1, 2, 4, 8, 16];
        const WITH_SHORT_PAUSE: u16 = 0b11 << 5;
        mod speed {
            pub const TWICE: u32 = 1 << 0;
            pub const FORTY: u32 = 1 << 1;
            pub const SHORT_PAUSE: u32 = 1 << 2;
            pub const FASTER: u32 = 1 << 3;
            pub const THRICE: u32 = 1 << 9;
        }
        let is_two = network.channel.band == Band::Two;
        let all = rates(network.channel.band).iter().enumerate();
        let known = speeds(network).all;
        let speeds = all.filter(|(at, _)| known >> at & 1 != 0);
        let speeds: Vec<u8> = speeds
            .map(|(at, &one)| one | if is_two && at < OLD { IS_OLD } else { 0 })
            .collect();
        let is_only_old = speeds.iter().all(|one| one & IS_OLD != 0) && is_two;

        let mut flags = peer_flag::IS_ALLOWED;
        if has_priorities {
            flags |= peer_flag::HAS_PRIORITIES;
        }
        let elements = &network.elements;
        let is_old_wpa = element::read(elements)
            .any(|one| one.kind == piece::VENDOR && one.body.starts_with(&[0, 0x50, 0xF2, 1]));
        if is_old_wpa || element::find(elements, piece::SECURITY).is_some() {
            flags |= peer_flag::WAITS_FOR_KEY;
        }
        if is_old_wpa {
            flags |= peer_flag::WAITS_FOR_GROUP_KEY;
        }
        if security::is_protected(elements) {
            flags |= peer_flag::PROTECTS_ORDERS;
        }

        let width = used.place.width;
        let mode = match used.faster {
            None if is_only_old => ONLY_OLD,
            _ => mode(used),
        };
        let mut peer = Peer {
            mac: network.mac,
            number,
            flags,
            abilities: network.abilities,
            faster: 0,
            fastest: 0,
            in_a_row: 0,
            pause: 0,
            speed_flags: 0,
            antennas: 1,
            mode,
            speeds,
            faster_speeds: Vec::new(),
            fastest_receives: 0,
            fastest_sends: 0,
        };
        let Some(faster) = used.faster else {
            return peer;
        };
        peer.flags |= peer_flag::IS_FASTER;
        peer.faster = faster.abilities;
        peer.in_a_row = (1 << (13 + u32::from(faster.limits & 0b11))) - 1;
        peer.pause = PAUSES[usize::from(faster.limits >> 2 & 0b111)];
        peer.speed_flags = speed::FASTER;
        peer.faster_speeds = (0..32)
            .filter(|at| faster.speeds[usize::from(at / 8)] >> (at % 8) & 1 != 0)
            .collect();
        if peer.faster_speeds.is_empty() {
            peer.faster_speeds = (0..8).collect();
        }
        peer.antennas = peer.faster_speeds.last().map_or(1, |last| last / 8 + 1);
        if faster.abilities & ability::CORRECTION != 0 {
            peer.flags |= peer_flag::CORRECTION;
        }
        if faster.abilities & WITH_SHORT_PAUSE != 0 {
            peer.speed_flags |= speed::SHORT_PAUSE;
        }
        if width != Width::Twenty {
            peer.flags |= peer_flag::FORTY;
            peer.speed_flags |= speed::FORTY;
        }
        if let Some(fastest) = &used.fastest {
            peer.flags |= peer_flag::IS_FASTEST;
            if width == Width::Eighty {
                peer.flags |= peer_flag::EIGHTY;
            }
            peer.fastest = fastest.abilities;
            let more = (fastest.abilities & wide::IN_A_ROW) >> 23;
            peer.in_a_row = peer.in_a_row.max((1 << (13 + more)) - 1);
            // Here they are those of the network: what it receives is what this computer sends.
            peer.fastest_receives = fastest.sends;
            peer.fastest_sends = fastest.receives;
            peer.antennas = fastest.antennas();
        }
        match peer.antennas {
            0 | 1 => {}
            2 => {
                peer.flags |= peer_flag::TWICE;
                peer.speed_flags |= speed::TWICE;
            }
            _ => {
                peer.flags |= peer_flag::TWICE;
                peer.speed_flags |= speed::THRICE;
            }
        }
        peer
    }

    fn install(&mut self, key: &Key) -> Result<()> {
        const PATIENCE: u64 = 3000;
        let Some(mac) = self.state.joined().map(|one| one.network.mac) else {
            return Ok(());
        };
        // Those of what is not data for everyone are not for the chip.
        if let Some(order) = wmi::key(mac, key) {
            self.noted.has_key = None;
            self.order(order)?;
            self.wait(PATIENCE, |own| own.noted.has_key.is_some())?;
            if self.noted.has_key != Some(true) {
                return Err(Failure::Refused);
            }
        }
        match key.kind {
            KeyKind::Pairwise => {
                let (frames, link) = self.frames()?;
                frames.check_numbers(&mut link.bus)?;
                (self.has_key, self.count) = (true, 0);
            }
            KeyKind::Group => {
                self.frames()?.0.has_old_keys = key.signing.is_some();
                self.order(wmi::set_own(own::GROUP_KEY, key.number.into()))?;
            }
            KeyKind::Management => {}
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<()> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        const PRIORITY: usize = 24;
        const HAS_PRIORITY: u8 = 1 << 7;
        let Some(size) = header(frame) else {
            return Ok(());
        };
        if self.state.joined().is_none() || frame.len() < size {
            return Ok(());
        }
        let mut frame = Vec::from(frame);
        let is_data = is_data(&frame);
        let mut priority = WITHOUT_PRIORITY;
        if is_data {
            if is_protected {
                frame[1] |= flag::PROTECTED;
            }
            // It writes on its own what is said of the priority.
            if frame[0] & HAS_PRIORITY != 0 && size >= PRIORITY + 2 {
                priority = frame[PRIORITY] & 0xF;
                frame.drain(PRIORITY..PRIORITY + 2);
                frame[0] &= !HAS_PRIORITY;
            }
        } else if is_protected && can_be_protected(&frame) {
            if !self.has_key {
                return Ok(());
            }
            // The room for what the encryption puts has to be there.
            self.count += 1;
            frame[1] |= flag::PROTECTED;
            frame.splice(size..size, ccmp::start(0, self.count));
            frame.extend([0; ccmp::SIGNATURE]);
        }
        let mut is_wrong = None;
        let has_room = self.until(PATIENCE, |own| {
            let has_room = own
                .frames()
                .and_then(|(frames, link)| frames.has_room(&mut link.bus, is_data));
            has_room.unwrap_or_else(|failure| {
                is_wrong = Some(failure);
                true
            })
        })?;
        if let Some(failure) = is_wrong {
            return Err(failure);
        }
        if !has_room {
            let now = self.now();
            let since = *self.stuck.get_or_insert(now);
            // Those that do not fit are lost, but not forever.
            return match now.saturating_sub(since) >= TOO_LONG {
                true => Err(Failure::Silent),
                false => Ok(()),
            };
        }
        self.stuck = None;
        let (frames, link) = self.frames()?;
        if is_data {
            return frames.send(&mut link.bus, &frame, priority);
        }
        match frames.leave(&mut link.bus, &frame) {
            Some((number, place)) => self.order(wmi::send(number, place, &frame)),
            None => Ok(()),
        }
    }

    fn leave(&mut self) -> Result<()> {
        let joined = self.state.leave();
        let peer = self.peer.take();
        if let Some(mac) = peer
            && joined.is_some_and(|one| one.is_in)
        {
            self.order(wmi::set_peer(mac, peer::IS_ALLOWED, 0))?;
            self.order(wmi::down())?;
        }
        // The other way round than when coming in.
        match self.family {
            Family::Qca6390 | Family::Wcn6855 => {
                self.delete_peer(peer)?;
                self.leave_place()?;
            }
            Family::Wcn7850 => {
                self.leave_place()?;
                self.delete_peer(peer)?;
            }
        }
        self.forget_network();
        Ok(())
    }

    fn delete_peer(&mut self, peer: Option<Mac>) -> Result<()> {
        const PATIENCE: u64 = 3000;
        const LONGER: u64 = 5000;
        if let Some(mac) = peer {
            let (frames, link) = self.frames()?;
            frames.end(&mut link.bus)?;
            self.noted.has_deleted = false;
            self.order(wmi::delete_peer(mac))?;
            self.wait(PATIENCE, |own| !own.is_known(mac))?;
            if self.services.has(service::SAYS_DELETED) {
                self.wait(LONGER, |own| own.noted.has_deleted)?;
            }
        }
        Ok(())
    }

    fn leave_place(&mut self) -> Result<()> {
        const PATIENCE: u64 = 5000;
        if self.place.is_some() {
            self.noted.has_stopped = false;
            self.order(wmi::stop())?;
            self.wait(PATIENCE, |own| own.noted.has_stopped)?;
        }
        Ok(())
    }
}

/// Apart, so that what it takes up is not in the stack of whoever makes the card.
#[inline(never)]
fn new_state() -> Box<State> {
    Box::new(State::with_groups())
}

/// Something that is not data, which comes without being decrypted at all or with what the encryption
/// puts still there.
fn open(heard: wmi::Heard) -> Option<Received> {
    const HEADER: usize = 24;
    let wmi::Heard {
        channel,
        signal,
        mut frame,
    } = heard;
    if frame.len() < HEADER || is_data(&frame) {
        return None;
    }
    let was_protected = frame[1] & flag::PROTECTED != 0;
    let (mut key, mut number) = (0, None);
    if was_protected {
        if !can_be_protected(&frame) {
            return None;
        }
        let size = frame.len().checked_sub(ccmp::SIGNATURE)?;
        let start: [u8; ccmp::START] = *frame.get(HEADER..size)?.first_chunk()?;
        frame.truncate(size);
        frame.drain(HEADER..HEADER + ccmp::START);
        (key, number) = (start[3] >> 6, Some(ccmp::number(start)));
    }
    Some(Received {
        frame,
        channel,
        signal,
        was_protected,
        key,
        number,
        is_next: false,
    })
}

fn mode(used: &Used) -> u32 {
    wmi::mode(used.place, used.faster.is_some(), used.fastest.is_some())
}

/// Of what is not data, only the orders and what is said when leaving are encrypted.
fn can_be_protected(frame: &[u8]) -> bool {
    matches!(frame[0], kind::LEAVE | kind::PUT_OUT | kind::ACTION)
}

/// Whether there are cards of 802.11b around, as the network says.
fn has_old_ones(elements: &[u8]) -> bool {
    const OLD_ONES: u8 = 42;
    const PROTECTS: u8 = 1 << 1;
    let said = element::find(elements, OLD_ONES).and_then(|one| one.body.first());
    said.is_some_and(|said| said & PROTECTS != 0)
}
