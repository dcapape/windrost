//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::engines::Engines;
use crate::files::{Dialect, feature};
use crate::frames::{self, Frames, Way};
use crate::link::{self, Link, Told};
use crate::pci::{Board, Family, Model};
use crate::start::Step;
use crate::wmi::{
    self, News, Order, Peer, SEARCHES, Search, Services, Start, own, peer, peer_flag, service,
};
use crate::{Failure, Result};
use alloc::string::String;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{flag, kind};
use wifi::security::Skills;
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac, security};
use wifi_card::air::{Received, channels, header, is_data};
use wifi_card::group::Order as Group;
use wifi_card::network::{Faster, ability, every, speeds, waits};
use wifi_card::wide::{Own, Place, Used, Width, ability as wide};
use wifi_card::{Due, Slot, State, ccmp};

/// What the program has said, for whoever was waiting for it.
#[derive(Default)]
pub(crate) struct Noted {
    pub services: Option<Services>,
    pub ready: Option<Mac>,
    pub version: Option<(u8, u8)>,
    pub is_broken: bool,
    /// The switch of the computer has turned the radio off.
    pub is_off: bool,
    has_started: Option<bool>,
    has_stopped: bool,
    pub has_echoed: bool,
    has_key: bool,
    has_deleted: bool,
    /// The numbers with which the program knows the networks.
    peers: Vec<(u16, Mac)>,
}

pub struct Chip<S> {
    pub(crate) link: Link<S>,
    pub(crate) frames: Frames,
    pub(crate) board: Board,
    pub(crate) family: Family,
    pub(crate) model: Option<&'static Model>,
    /// What its board is called in the file.
    pub(crate) name: Option<String>,
    pub(crate) step: Step,
    pub(crate) dialect: Dialect,
    /// What its program can do.
    pub(crate) features: u32,
    pub(crate) services: Services,
    pub(crate) mac: Mac,
    pub(crate) noted: Noted,
    pub(crate) state: State,
    /// The number of the last search.
    turn: u32,
    /// Where it has been told to be.
    place: Option<Place>,
    /// How it uses it.
    mode: u32,
    /// The key of this computer, and how many frames that are not data have been encrypted with it: they
    /// are counted apart from the others.
    key: Option<[u8; 16]>,
    count: u64,
    /// How many frames the network is going to send in a row of each priority, until the first one comes.
    rows: [Option<u8>; 8],
    /// Since when nothing goes out.
    stuck: Option<u64>,
}

impl<S: Slot> Chip<S> {
    /// `None` if it is not one of these cards.
    pub fn new(slot: S, board: Board) -> Option<Self> {
        let family = Family::of(board.product)?;
        Some(Self {
            link: Link::new(Engines::new(slot, family.places())),
            frames: Frames::new(),
            board,
            family,
            model: None,
            name: None,
            step: Step::Identify,
            dialect: Dialect::Tagged,
            features: 0,
            services: Services::default(),
            mac: [0; 6],
            noted: Noted::default(),
            state: State::default(),
            turn: 0,
            place: None,
            mode: 0,
            key: None,
            count: 0,
            rows: [None; 8],
            stuck: None,
        })
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    pub(crate) fn has_two(&self) -> bool {
        const IN_TWO: u32 = 1 << 1;
        self.services.phy & IN_TWO != 0
    }

    pub(crate) fn has_five(&self) -> bool {
        const IN_FIVE: u32 = 1 << 0;
        self.services.phy & IN_FIVE != 0
    }

    pub(crate) fn antennas(&self) -> u8 {
        let most = if self.family.is_old() { 3 } else { 2 };
        self.services.antennas.clamp(1, most)
    }

    /// The channels where it can be.
    pub(crate) fn channels(&self) -> impl Iterator<Item = Channel> + Clone + use<S> {
        let (has_two, has_five, five) = (self.has_two(), self.has_five(), self.services.five);
        channels(has_five).filter(move |one| match one.band {
            Band::Two => has_two,
            Band::Five => {
                // Some do not say it.
                five.contains(&0) || (five[0]..=five[1]).contains(&wmi::frequency(*one))
            }
            Band::Six => false,
        })
    }

    /// What it can do about how a network is protected: some programs do not protect the orders.
    pub fn skills(&self) -> Skills {
        Skills {
            protects: self.features & feature::PROTECTS_ORDERS != 0,
            ..Skills::ALL
        }
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let two = self.has_two().then_some(Band::Two);
        let five = self.has_five().then_some(Band::Five);
        let bands = two.into_iter().chain(five);
        bands
            .map(|band| (band, self.own(band).elements()))
            .collect()
    }

    fn own(&self, band: Band) -> Own {
        /// That it corrects what it receives, or both what it receives and what it sends.
        const CORRECTS: u32 = 1 << 6;
        const CORRECTS_BOTH: u32 = 1 << 12 | 1 << 13;
        let said = self.services.faster;
        let corrects = said & CORRECTS != 0 || said & CORRECTS_BOTH == CORRECTS_BOTH;
        let faster = Faster::own(self.antennas(), corrects);
        Own::new(band, faster, corrects, self.services.fastest != 0)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self, dialect: Dialect) {
        self.dialect = dialect;
        self.frames.forget(dialect);
        self.noted = Noted::default();
        self.state.forget();
        self.stuck = None;
        self.forget_network();
    }

    fn forget_network(&mut self) {
        (self.place, self.key, self.count) = (None, None, 0);
        self.rows = [None; 8];
    }

    pub(crate) fn now(&mut self) -> u64 {
        self.link.engines.slot.now()
    }

    /// Reads the next thing that has arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool> {
        match self.link.next() {
            None => return Ok(false),
            Some(Told::Agreement(_) | Told::Nobody) => {}
            Some(Told::Orders(body)) => {
                if let Some((number, body)) = link::split(&body) {
                    let is_long = self.features & feature::LONG_MANAGEMENT != 0;
                    let news = self.dialect.read(number, body, is_long);
                    self.listen(news);
                }
            }
            Some(Told::Frames(body)) => {
                let channel = self.state.joined().map(|one| one.network.channel);
                let engines = &mut self.link.engines;
                if let Some(news) = self.frames.read(engines, &body, channel)? {
                    self.take(news);
                }
            }
        }
        Ok(true)
    }

    fn listen(&mut self, news: News) {
        match news {
            News::Services(services) => self.noted.services = Some(services),
            News::Ready(mac) => self.noted.ready = Some(mac),
            News::Search {
                number,
                state: Search::Finished,
            } if number == SEARCHES | self.turn => {
                let now = self.now();
                self.state.finish_search(now);
            }
            News::Heard(heard) => {
                if let Some(received) = self.open(heard) {
                    let now = self.now();
                    self.state.hear(received, now);
                }
            }
            News::Started(is_right) => self.noted.has_started = Some(is_right),
            News::Stopped => self.noted.has_stopped = true,
            News::PeerDeleted => self.noted.has_deleted = true,
            News::Echo => self.noted.has_echoed = true,
            News::Switch { is_on } => self.noted.is_off = !is_on,
            News::Broken => self.noted.is_broken = true,
            News::Search { .. } | News::Other => {}
        }
    }

    fn take(&mut self, news: frames::News) {
        match news {
            frames::News::Version { major, minor } => self.noted.version = Some((major, minor)),
            frames::News::Peer { number, mac } => {
                self.noted.peers.retain(|one| one.0 != number);
                self.noted.peers.push((number, mac));
            }
            frames::News::PeerGone(number) => self.noted.peers.retain(|one| one.0 != number),
            frames::News::Key => self.noted.has_key = true,
            frames::News::Begin { priority, size } => {
                // Some put them in order before giving them.
                let is_done = self.services.has(self.dialect, service::PUTS_IN_ORDER);
                let row = self.rows.get_mut(usize::from(priority));
                if let Some(row) = row.filter(|_| !is_done) {
                    *row = Some(size);
                }
            }
            frames::News::Frames(all) => {
                let now = self.now();
                for received in all {
                    self.begin_row(&received);
                    self.state.hear(received, now);
                }
            }
        }
    }

    /// The program has already told the network that it takes them, and does not say from which number:
    /// it is that of the first one that comes.
    fn begin_row(&mut self, received: &Received) {
        const ASKS: [u8; 3] = [3, 0, 0];
        const AT_ONCE: u16 = 1 << 1;
        const HAS_PRIORITY: u8 = 1 << 7;
        const PRIORITY: usize = 24;
        let frame = &received.frame;
        if frame[0] & HAS_PRIORITY == 0 || frame[4] & 1 != 0 {
            return;
        }
        let Some(&priority) = frame.get(PRIORITY).map(|byte| byte & 0xF).as_ref() else {
            return;
        };
        let row = self.rows.get_mut(usize::from(priority));
        let Some(size) = row.and_then(Option::take) else {
            return;
        };
        let mut body = Vec::from(ASKS);
        let how = AT_ONCE | u16::from(priority) << 2 | u16::from(size) << 6;
        body.extend(how.to_le_bytes());
        body.extend([0, 0, frame[22] & 0xF0, frame[23]]);
        if let Some(Group::Begin(begin)) = Group::read(&body) {
            // It has been answered already.
            let _ = self.state.begin(&begin, self.mac);
        }
    }

    /// Something that is not data, which comes without being decrypted at all or with what the
    /// encryption puts still there.
    fn open(&self, heard: wmi::Heard) -> Option<Received> {
        const HEADER: usize = 24;
        let wmi::Heard {
            channel,
            signal,
            mut frame,
        } = heard;
        if frame.len() < HEADER || is_data(&frame) {
            return None;
        }
        let was_protected = is_protected(&frame);
        let (mut key, mut number) = (0, None);
        if was_protected {
            if !can_be_protected(&frame) {
                return None;
            }
            key = *frame.get(HEADER + 3)? >> 6;
            if self.features & feature::PROTECTS_ORDERS != 0 {
                let size = frame.len().checked_sub(ccmp::SIGNATURE)?;
                let start = *frame.get(HEADER..size)?.first_chunk()?;
                frame.truncate(size);
                frame.drain(HEADER..HEADER + ccmp::START);
                number = Some(ccmp::number(start));
            } else {
                // This program knows nothing of it, and gives it as it was in the air.
                number = Some(ccmp::open(self.key.as_ref()?, &mut frame)?);
            }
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
                self.link.engines.check()?;
                self.link.engines.slot.rest(waited);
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
    pub(crate) fn order(&mut self, order: impl Into<Option<Order>>) -> Result<()> {
        const PATIENCE: u64 = 3000;
        let Some(order) = order.into() else {
            return Ok(());
        };
        if !self.link.has_room(&order) {
            self.wait(PATIENCE, |own| own.link.has_room(&order))?;
        }
        self.link.order(&order)
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        for _ in 0..MOST {
            if !self.look()? {
                break;
            }
        }
        self.link.engines.check()?;
        if self.noted.is_off {
            return Err(Failure::SwitchedOff);
        }
        let now = self.now();
        match self.state.due(now) {
            Some(Due::StopSearch) => self.stop_search()?,
            Some(Due::Leave) => {
                self.leave()?;
                self.state.lost();
            }
            None => {}
        }
        Ok(self.state.take())
    }

    pub fn perform(&mut self, action: &Action) -> Result<()> {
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
                self.until(PATIENCE, |own| own.frames.is_idle())?;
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
        let band = if self.has_two() {
            Band::Two
        } else {
            Band::Five
        };
        element::write_rates(&mut elements, rates(band));
        elements.extend(self.own(band).elements());
        let number = SEARCHES | self.turn;
        let order = self
            .dialect
            .search(number, name, self.channels(), &elements);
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
        self.order(self.dialect.stop_search(SEARCHES | self.turn))?;
        if !self.until(PATIENCE, |own| !own.state.is_searching())? {
            let now = self.now();
            self.state.finish_search(now);
        }
        Ok(())
    }

    /// Goes to where a network is.
    fn go_to(&mut self, network: &Network, used: &Used) -> Result<()> {
        const PATIENCE: u64 = 5000;
        let start = Start {
            interval: network.interval.max(1),
            every: every(network),
            is_fastest: used.fastest.is_some(),
            is_again: self.place.is_some(),
        };
        self.noted.has_started = None;
        let is_faster = used.faster.is_some();
        self.order(self.dialect.start(used.place, is_faster, start))?;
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
        const PATIENCE: u64 = 3000;
        self.stop_search()?;
        self.leave()?;
        self.forget_network();
        if !self.channels().any(|one| one == network.channel) {
            return Err(Failure::Refused);
        }
        let own = self.own(network.channel.band);
        let used = own.shared(network.channel, [&[], &network.elements]);
        self.go_to(network, &used)?;
        self.order(self.dialect.save_power(false))?;
        self.order(self.dialect.set_own(own::PROTECTION, 0))?;
        self.order(self.dialect.create_peer(network.mac))?;
        let mac = network.mac;
        self.wait(PATIENCE, |own| own.is_known(mac))?;
        self.order(self.dialect.waits(waits(&network.elements, false)))?;
        let now = self.now();
        self.state.join(network, now);
        Ok(())
    }

    fn enter(&mut self, number: u16, elements: &[u8], has_priorities: bool) -> Result<()> {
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
        let dialect = self.dialect;
        self.order(dialect.waits(waits(said, has_priorities)))?;
        for (setting, value) in settings {
            self.order(dialect.set_own(setting, value))?;
        }
        self.order(dialect.enter(&peer))?;
        self.order(dialect.set_peer(network.mac, peer::SAVES_ANTENNAS, 0))?;
        self.order(dialect.up(number, network.mac))?;
        self.order(dialect.set_peer(network.mac, peer::NOTHING, 1))?;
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
        let protects = self.features & feature::PROTECTS_ORDERS != 0;
        if protects && security::is_protected(elements) {
            flags |= match self.dialect {
                Dialect::Tagged => peer_flag::PROTECTS_ORDERS,
                Dialect::Plain => peer_flag::PLAIN_PROTECTS_ORDERS,
            };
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
        if let Some(order) = self.dialect.key(mac, key) {
            self.noted.has_key = false;
            self.order(order)?;
            self.wait(PATIENCE, |own| own.noted.has_key)?;
        }
        if key.kind == KeyKind::Pairwise {
            self.order(self.dialect.set_peer(mac, peer::IS_ALLOWED, 1))?;
            (self.key, self.count) = (Some(key.key), 0);
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<()> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        /// The two last ones are not of the standard.
        const WITHOUT_PRIORITY: u8 = 16;
        const NOT_DATA: u8 = 17;
        const PRIORITY: usize = 24;
        const HAS_PRIORITY: u8 = 1 << 7;
        const IS_EMPTY: u8 = 1 << 6;
        let Some(size) = header(frame) else {
            return Ok(());
        };
        if self.state.joined().is_none() || frame.len() < size {
            return Ok(());
        }
        let mut frame = Vec::from(frame);
        let is_data = is_data(&frame);
        if is_data && is_protected {
            frame[1] |= flag::PROTECTED;
        }
        let is_new = self.frames.is_new();
        let (way, priority, is_for_chip) = if is_data && (is_new || frame[0] & IS_EMPTY == 0) {
            // It writes on its own what is said of the priority.
            let priority = if frame[0] & HAS_PRIORITY != 0 && size >= PRIORITY + 2 {
                let priority = frame[PRIORITY] & 0xF;
                frame.drain(PRIORITY..PRIORITY + 2);
                frame[0] &= !HAS_PRIORITY;
                priority
            } else {
                WITHOUT_PRIORITY
            };
            (Way::Data, priority, is_protected)
        } else {
            let is_for_chip = match is_protected && can_be_protected(&frame) {
                true => {
                    let Some(is_for_chip) = self.close(&mut frame, size) else {
                        return Ok(());
                    };
                    is_for_chip
                }
                false => is_data && is_protected,
            };
            let way = if is_new { Way::Other } else { Way::OldOther };
            (way, NOT_DATA, is_for_chip)
        };
        if !self.until(PATIENCE, |own| own.frames.has_room())? {
            let now = self.now();
            let since = *self.stuck.get_or_insert(now);
            // Those that do not fit are lost, but not forever.
            return match now.saturating_sub(since) >= TOO_LONG {
                true => Err(Failure::Silent),
                false => Ok(()),
            };
        }
        self.stuck = None;
        self.frames
            .send(&mut self.link, &frame, way, priority, is_for_chip)
    }

    /// Protects something that is not data. Returns whether the chip has to encrypt it, or `None` if there
    /// is no key.
    fn close(&mut self, frame: &mut Vec<u8>, size: usize) -> Option<bool> {
        let key = self.key.as_ref()?;
        self.count += 1;
        if self.features & feature::PROTECTS_ORDERS == 0 {
            ccmp::close(key, self.count, frame)?;
            return Some(false);
        }
        // The room for what the encryption puts has to be there.
        frame[1] |= flag::PROTECTED;
        frame.splice(size..size, ccmp::start(0, self.count));
        frame.extend([0; ccmp::SIGNATURE]);
        Some(true)
    }

    fn leave(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        const LONGER: u64 = 5000;
        let joined = self.state.leave();
        if self.place.is_none() {
            return Ok(());
        }
        let dialect = self.dialect;
        if let Some(joined) = joined {
            let mac = joined.network.mac;
            if joined.is_in {
                self.order(dialect.down())?;
            }
            self.noted.has_deleted = false;
            self.order(dialect.delete_peer(mac))?;
            self.wait(PATIENCE, |own| !own.is_known(mac))?;
            if self.services.has(dialect, service::SAYS_DELETED) {
                self.wait(LONGER, |own| own.noted.has_deleted)?;
            }
        }
        self.noted.has_stopped = false;
        self.order(dialect.stop())?;
        self.wait(LONGER, |own| own.noted.has_stopped)?;
        self.forget_network();
        Ok(())
    }
}

fn mode(used: &Used) -> u32 {
    wmi::mode(used.place, used.faster.is_some(), used.fastest.is_some())
}

fn is_protected(frame: &[u8]) -> bool {
    frame[1] & flag::PROTECTED != 0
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
