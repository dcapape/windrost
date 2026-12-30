//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Kind, Received};
use crate::message::{News, Order, Told, Waited, output, wrap};
use crate::records::{self, Body, Faster, Peer};
use crate::start::channels;
use crate::{Bus, Failure, Result};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::flag;
use wifi::station::{Action, Heard, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Mac};

/// The network that it is in, or that it is coming into.
struct Joined {
    network: Network,
    is_in: bool,
    /// When something of it was last heard.
    heard: u64,
}

pub struct Chip<B> {
    pub(crate) bus: B,
    /// The number of the last order, from 1 to 15.
    pub(crate) turn: u8,
    pub(crate) waited: Option<Waited>,
    /// How many times it has not wanted to take note of something.
    pub(crate) refusals: u32,
    pub(crate) mac: Mac,
    pub(crate) antennas: u8,
    pub(crate) has_correction: bool,
    pub(crate) has_five: bool,
    reports: VecDeque<Report>,
    is_fallen: bool,
    /// Until when its search is waited for, and the number of the last one.
    search: Option<u64>,
    search_turn: u8,
    joined: Option<Joined>,
    /// The last key of the data for everyone.
    group: Option<(u8, [u8; 16])>,
    seen: Seen,
}

impl<B: Bus> Chip<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            turn: 0,
            waited: None,
            refusals: 0,
            mac: [0; 6],
            antennas: 1,
            has_correction: false,
            has_five: false,
            reports: VecDeque::new(),
            is_fallen: false,
            search: None,
            search_turn: 0,
            joined: None,
            group: None,
            seen: Seen::default(),
        }
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    /// How many times it has not wanted to take note of something. It should be none.
    pub fn refusals(&self) -> u32 {
        self.refusals
    }

    /// The elements that say what it can do, in each band. It knows more than what is said: 6 GHz and
    /// more width are not used yet.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let own = self.faster().element();
        let bands = [Some(Band::Two), self.has_five.then_some(Band::Five)];
        let bands = bands.into_iter().flatten();
        bands.map(|band| (band, own.clone())).collect()
    }

    fn faster(&self) -> Faster {
        Faster::own(self.antennas, self.has_correction)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.waited = None;
        self.is_fallen = false;
        self.reports.clear();
        if self.search.take().is_some() {
            self.reports.push_back(Report::Scanned);
        }
        if self.joined.take().is_some() {
            self.reports.push_back(Report::Lost);
        }
        self.group = None;
        self.seen = Seen::default();
    }

    /// Reads the next thing that has arrived. False if there is nothing.
    pub(crate) fn look(&mut self) -> Result<bool, B::Error> {
        let Some(packet) = self.bus.receive()? else {
            return Ok(false);
        };
        match air::kind_of(&packet) {
            Kind::Frame => {
                if let Some(received) = air::read(&packet, self.antennas) {
                    self.hear(received);
                }
            }
            Kind::Told => {
                if let Some(told) = Told::read(&packet) {
                    self.listen(&told);
                }
            }
            Kind::Other => {}
        }
        Ok(true)
    }

    fn listen(&mut self, told: &Told) {
        match told.news() {
            Some(News::Scanned) => self.finish_search(),
            Some(News::Fallen) => self.is_fallen = true,
            Some(News::Other) => {}
            None => {
                if let Some(waited) = &mut self.waited {
                    waited.take(told);
                }
            }
        }
    }

    fn finish_search(&mut self) {
        if self.search.take().is_some() {
            self.reports.push_back(Report::Scanned);
        }
        // Meanwhile it was in other channels.
        let now = self.bus.now();
        if let Some(joined) = &mut self.joined {
            joined.heard = now;
        }
    }

    fn hear(&mut self, received: Received) {
        /// Those that nobody takes are lost.
        const MOST: usize = 2048;
        let from = &received.frame[10..16];
        if let Some(joined) = &mut self.joined
            && joined.network.mac == *from
        {
            joined.heard = self.bus.now();
        }
        if !self.seen.is_new(&received) || self.reports.len() >= MOST {
            return;
        }
        let heard = Heard {
            channel: received.channel,
            signal: received.signal,
            was_protected: received.was_protected,
        };
        self.reports.push_back(Report::Frame(received.frame, heard));
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>, B::Error> {
        /// Several beacons are lost now and then, but not so many.
        const LOST: u64 = 7000;
        /// So that the others also have their turn.
        const MOST: usize = 256;
        for _ in 0..MOST {
            if !self.look()? {
                break;
            }
        }
        if self.is_fallen {
            return Err(Failure::Fallen);
        }
        let now = self.bus.now();
        match self.search {
            Some(until) if now >= until => self.stop_search()?,
            Some(_) => {}
            None => {
                let is_lost = |one: &&Joined| one.is_in && now.saturating_sub(one.heard) > LOST;
                if self.joined.as_ref().is_some_and(|one| is_lost(&one)) {
                    self.leave()?;
                    self.reports.push_back(Report::Lost);
                }
            }
        }
        Ok(self.reports.drain(..).collect())
    }

    pub fn perform(&mut self, action: &Action) -> Result<(), B::Error> {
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
                self.bus.sleep(20);
                self.leave()
            }
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<(), B::Error> {
        const PATIENCE: u64 = 15_000;
        const FIRST: usize = 32;
        const PIECES: usize = 600;
        if self.search.is_some() {
            return Ok(());
        }
        if self.joined.as_ref().is_some_and(|one| !one.is_in) {
            // It cannot leave the channel in the middle of that.
            self.reports.push_back(Report::Scanned);
            return Ok(());
        }
        self.search_turn = (self.search_turn + 1) & 0x7F;
        let has_name = !name.is_empty() && name.len() <= 32;
        const ASKS: u8 = 1;
        const TIMES: u8 = 2;
        // Any network, or only that one, which is said in two places.
        let which = if has_name { 1 << 2 } else { 1 << 0 };
        // It goes back now and then to the network where it is.
        const IN_PARTS: u8 = 1 << 5;
        const HAS_MORE: u8 = 1;
        const THESE: u8 = 4;
        let start = [self.search_turn, 0, ASKS, which, has_name.into(), TIMES];
        let mut body = Body::new(&start).bytes(&[IN_PARTS, HAS_MORE]);
        let name = if has_name { name } else { &[] };
        body = body.word(name.len() as u32).bytes(name);
        body = body.zeros(32 - name.len() + 3 * 36);
        // It already knows how long it has to be in each one.
        body = body.zeros(2 + 2 + 2);

        let all: Vec<[u8; 2]> = channels(self.has_five)
            .map(|one| [one.band as u8 + 1, one.number])
            .collect();
        let (first, more) = all.split_at(all.len().min(FIRST));
        let list = |body: Body, some: &[[u8; 2]]| {
            let body = body.bytes(some.as_flattened());
            body.zeros((FIRST - some.len()) * 2)
        };
        body = list(body.bytes(&[THESE, first.len() as u8]), first);
        // It is only in 2.4 GHz where it speaks first.
        let mut pieces = Vec::new();
        element::write_rates(&mut pieces, rates(Band::Two));
        pieces.extend(self.faster().element());
        body = body.half(pieces.len() as u16).bytes(&pieces);
        body = body.zeros(PIECES - pieces.len());
        body = list(body.bytes(&[more.len() as u8, 0]).zeros(2), more);
        body = body.zeros(6 * 36).bytes(&wifi::EVERYONE).zeros(6 + 63);
        body = body.bytes(&[has_name.into()]);
        self.tell(Order::SCAN, &body.0)?;
        self.search = Some(self.bus.now() + PATIENCE);
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), B::Error> {
        if self.search.is_some() {
            self.tell(Order::CANCEL_SCAN, &[self.search_turn, 0, 0, 0])?;
            self.finish_search();
        }
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), B::Error> {
        self.stop_search()?;
        self.leave()?;
        self.go_to(network)?;
        self.joined = Some(Joined {
            network: network.clone(),
            is_in: false,
            heard: self.bus.now(),
        });
        self.clear_counts(air::NETWORK.into())?;
        let peer = Peer {
            network,
            number: None,
            has_priorities: false,
            faster: None,
        };
        self.ask(Order::STATION, &peer.record())?;
        Ok(())
    }

    fn enter(
        &mut self,
        number: u16,
        elements: &[u8],
        has_priorities: bool,
    ) -> Result<(), B::Error> {
        let Some(mut joined) = self.joined.take() else {
            return Ok(());
        };
        (joined.is_in, joined.heard) = (true, self.bus.now());
        let network = &joined.network;
        let known = [elements, &network.elements];
        // Without priorities there is none of this either.
        let own = self.faster();
        let faster = known.iter().find_map(|one| own.shared(one));
        let peer = Peer {
            network,
            number: Some(number),
            has_priorities,
            faster: faster.filter(|_| has_priorities),
        };
        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        let records = [
            records::own_network(network, has_priorities, true),
            records::own_channel(network, self.antennas),
        ];
        let (peer, everyone) = (peer.record(), records::everyone(network.mac));
        let priorities = records::priorities(said, has_priorities);
        self.joined = Some(joined);
        for record in records {
            self.ask(Order::NETWORK, &record)?;
        }
        self.clear_counts(air::NETWORK.into())?;
        self.ask(Order::STATION, &peer)?;
        self.tell(Order::PRIORITIES, &priorities)?;
        self.ask(Order::STATION, &everyone)?;
        self.ask(Order::NETWORK, &records::awake())?;
        Ok(())
    }

    fn install(&mut self, key: &Key) -> Result<(), B::Error> {
        let Some(record) = records::key(key, self.group) else {
            return Ok(());
        };
        self.ask(Order::STATION, &record)?;
        if key.kind == KeyKind::Group {
            self.group = Some((key.number, key.key));
        }
        self.seen.start(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), B::Error> {
        let Some(joined) = &self.joined else {
            return Ok(());
        };
        let mut frame = Vec::from(frame);
        if is_protected && let Some(flags) = frame.get_mut(1) {
            *flags |= flag::PROTECTED;
        }
        let band = joined.network.channel.band;
        let Some(before) = air::write(&frame, band, self.antennas, is_protected) else {
            return Ok(());
        };
        let output = match air::is_data(&frame) {
            true => output::DATA,
            false => output::MANAGEMENT,
        };
        let message = wrap(&[&before, &frame]);
        // No frame is so long: it would be a mistake of whoever writes it.
        if message.len() <= crate::LONGEST {
            self.bus.send(output, &message)?;
        }
        Ok(())
    }

    fn leave(&mut self) -> Result<(), B::Error> {
        let Some(joined) = self.joined.take() else {
            return Ok(());
        };
        self.group = None;
        self.seen = Seen::default();
        self.ask(Order::STATION, &records::forget(joined.network.mac))?;
        self.clear_counts(air::NETWORK.into())?;
        if joined.is_in {
            let left = records::own_network(&joined.network, false, false);
            self.ask(Order::NETWORK, &left)?;
        }
        Ok(())
    }
}

/// How many kinds of frames have their own count: one for each priority, and that of the orders.
const KINDS: usize = 17;
const ORDERS: usize = KINDS - 1;

/// What has already arrived, so as not to give the same thing twice: because the network has not heard
/// that it had arrived, or because someone repeats what they have heard.
#[derive(Default)]
struct Seen {
    /// The last number with the key of this computer, and with those of everyone.
    own: [u64; KINDS],
    group: [[u64; KINDS]; 4],
    /// The order number of the last one of each kind that was only for this computer.
    orders: [Option<u16>; KINDS],
    /// The first one of those that came together was not new.
    is_dropping: bool,
}

impl Seen {
    fn start(&mut self, key: &Key) {
        let used = key.sequence.iter().rev();
        let used = used.fold(0, |all, &byte| all << 8 | u64::from(byte));
        match key.kind {
            KeyKind::Pairwise => self.own = [used; KINDS],
            KeyKind::Group => self.group[usize::from(key.number & 3)] = [used; KINDS],
            // The chip does not check them, and they are not believed.
            KeyKind::Management => {}
        }
    }

    fn is_new(&mut self, received: &Received) -> bool {
        if received.is_next && self.is_dropping {
            return false;
        }
        let is_new = self.check(received);
        if !received.is_next {
            self.is_dropping = !is_new;
        }
        is_new
    }

    fn check(&mut self, received: &Received) -> bool {
        let frame = &received.frame;
        let is_for_all = frame[4] & 1 != 0;
        let kind = match frame[0] >> 2 & 3 {
            2 => air::priority(frame).unwrap_or(0).into(),
            _ => ORDERS,
        };
        if !is_for_all && !received.is_next {
            let order = u16::from_le_bytes([frame[22], frame[23]]);
            let is_again = frame[1] & flag::AGAIN != 0;
            if is_again && self.orders[kind] == Some(order) {
                return false;
            }
            self.orders[kind] = Some(order);
        }
        if !received.was_protected {
            return true;
        }
        let Some(number) = received.number else {
            // Without it, there is no way to know.
            return false;
        };
        let last = match is_for_all {
            true => &mut self.group[usize::from(received.key)][kind],
            false => &mut self.own[kind],
        };
        let is_new = number > *last || received.is_next && number == *last;
        if is_new {
            *last = number;
        }
        is_new
    }
}
