//! What is known of the network where the card is, of what it is doing and of what it has heard.

use crate::air::{Received, header, priority};
use crate::group::{Begin, Order, Sending, Sent, Windows};
use crate::wide::Place;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::Mac;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::security;
use wifi::station::{Heard, Key, KeyKind, Network};
use wifi::wire::Report;

/// The network that it is in, or that it is coming into.
pub struct Joined {
    pub network: Network,
    pub is_in: bool,
    /// When something of it was last heard.
    heard: u64,
    /// The key of this computer is there.
    has_pairwise: bool,
    /// Where it is, if more than its own channel is used, and how many times in a row it has said that
    /// it is no longer there.
    place: Option<Place>,
    moved: u8,
}

impl Joined {
    /// What is said to it that is not data goes encrypted, and so does what it says.
    pub fn protects_orders(&self) -> bool {
        self.has_pairwise && security::is_protected(&self.network.elements)
    }
}

/// What it is time to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Due {
    /// It has not said that its search has finished.
    StopSearch,
    /// Nothing has been heard of the network for too long.
    Leave,
}

#[derive(Default)]
pub struct State {
    reports: VecDeque<Report>,
    /// Until when its search is waited for.
    search: Option<u64>,
    joined: Option<Joined>,
    seen: Seen,
    /// The card can receive several frames in a row, and what the network has said of that.
    takes_groups: bool,
    orders: VecDeque<Order>,
    windows: Windows,
    sending: Sending,
}

impl State {
    /// For a card that can receive several frames in a row with a single answer: whoever uses this has
    /// to attend to `next_order`.
    pub fn with_groups() -> Self {
        Self {
            takes_groups: true,
            ..Self::default()
        }
    }

    /// What the network says of the frames that it sends in a row. Those that begin have to be told to
    /// the card, and then `begin` says what to answer.
    pub fn next_order(&mut self) -> Option<Order> {
        self.orders.pop_front()
    }

    /// From now on those of that priority are put in order. Returns the frame with which the network is
    /// answered, and whether it goes encrypted.
    pub fn begin(&mut self, begin: &Begin, own: Mac) -> Option<Sent> {
        self.joined.as_ref()?;
        let mut given = Vec::new();
        self.windows.end(begin.priority, &mut given);
        self.windows.begin(begin);
        self.give(given);
        self.order(own, &begin.answer())
    }

    fn order(&self, own: Mac, body: &[u8]) -> Option<Sent> {
        let joined = self.joined.as_ref()?;
        let network = joined.network.mac;
        let frame = frame::management(kind::ACTION, network, own, network, body);
        Some((frame, joined.protects_orders()))
    }

    /// The network takes several frames in a row, and the card knows how to send them. From now on
    /// everything that is sent has to go through `hold`.
    pub fn send_groups(&mut self) {
        self.sending.is_possible = true;
    }

    /// Before a frame goes out: true if it is kept, because the network has to answer first. Then there
    /// may be something that has to go out in its place.
    pub fn hold(
        &mut self,
        frame: &[u8],
        is_protected: bool,
        own: Mac,
        now: u64,
    ) -> (bool, Option<Sent>) {
        let (is_kept, asks) = self.sending.hold(frame, is_protected, now);
        (is_kept, asks.and_then(|body| self.order(own, &body)))
    }

    /// The card already knows whether it sends in a row. Returns what was waiting, which goes out
    /// without `hold`.
    pub fn go_on(&mut self, is_in_a_row: bool) -> Vec<Sent> {
        self.sending.go_on(is_in_a_row)
    }

    /// The network is in more than its own channel, and that is used. If it moves, it is left: whoever
    /// uses this comes in again, wherever it is.
    pub fn stay_in(&mut self, place: Place) {
        if let Some(joined) = &mut self.joined {
            joined.place = Some(place);
        }
    }

    fn look_at_place(&mut self, frame: &[u8]) {
        const ELEMENTS: usize = 36;
        let Some(joined) = &mut self.joined else {
            return;
        };
        let elements = frame.get(ELEMENTS..).unwrap_or(&[]);
        let has_it = element::find(elements, piece::HT_OPERATION).is_some();
        if let Some(place) = joined.place
            && frame[0] == kind::BEACON
            && has_it
        {
            let is_there = Place::read(place.channel, elements, place.width) == place;
            joined.moved = if is_there {
                0
            } else {
                joined.moved.saturating_add(1)
            };
        }
    }

    /// The network does not send again the ones before that one.
    pub fn skip(&mut self, from: Mac, priority: u8, first: u16, now: u64) {
        if self
            .joined
            .as_ref()
            .is_some_and(|one| one.network.mac == from)
        {
            let mut given = Vec::new();
            self.windows.skip(priority, first, now, &mut given);
            self.give(given);
        }
    }

    /// Whether it is about the frames in a row, and then it is not for anyone else.
    fn is_order(&mut self, received: &Received) -> bool {
        let frame = &received.frame;
        let Some(joined) = self.joined.as_ref().filter(|_| self.takes_groups) else {
            return false;
        };
        let is_believed = received.was_protected || !joined.protects_orders();
        let is_for_us = frame[4] & 1 == 0 && frame[10..16] == joined.network.mac;
        if frame[0] != kind::ACTION || !joined.is_in || !is_believed || !is_for_us {
            return false;
        }
        let body = header(frame).and_then(|size| frame.get(size..));
        let read = |body: &[u8]| self.sending.answered(body).or_else(|| Order::read(body));
        let Some(order) = body.and_then(read) else {
            return false;
        };
        // One that comes without having asked says that what it took before is over.
        const BLOCKS: [u8; 2] = [3, 2];
        let is_over =
            matches!(order, Order::Refuse(_)) && body.is_some_and(|one| one.starts_with(&BLOCKS));
        if is_over && !self.sending.stop() {
            return true;
        }
        self.orders.push_back(order);
        if let Order::End(priority) = order {
            let mut given = Vec::new();
            self.windows.end(priority, &mut given);
            self.give(given);
        }
        true
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub fn forget(&mut self) {
        // Perhaps nobody has been told yet of the last time.
        let is_awaited = |one: &Report| matches!(one, Report::Scanned | Report::Lost);
        self.reports.retain(is_awaited);
        if self.search.take().is_some() {
            self.reports.push_back(Report::Scanned);
        }
        if self.leave().is_some() {
            self.reports.push_back(Report::Lost);
        }
    }

    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    /// Whether it can begin to search. Coming into a network, it cannot leave its channel, and it is
    /// as if it had already finished.
    pub fn can_search(&mut self) -> bool {
        if self.is_searching() {
            return false;
        }
        let is_joining = self.joined.as_ref().is_some_and(|one| !one.is_in);
        if is_joining {
            self.reports.push_back(Report::Scanned);
        }
        !is_joining
    }

    pub fn search(&mut self, now: u64) {
        const PATIENCE: u64 = 15_000;
        self.search = Some(now + PATIENCE);
    }

    pub fn finish_search(&mut self, now: u64) {
        if self.search.take().is_some() {
            self.reports.push_back(Report::Scanned);
        }
        // Meanwhile it was in other channels.
        if let Some(joined) = &mut self.joined {
            joined.heard = now;
        }
    }

    pub fn joined(&self) -> Option<&Joined> {
        self.joined.as_ref()
    }

    pub fn join(&mut self, network: &Network, now: u64) {
        self.joined = Some(Joined {
            network: network.clone(),
            is_in: false,
            heard: now,
            has_pairwise: false,
            place: None,
            moved: 0,
        });
    }

    /// The network has accepted. `None` if there was none.
    pub fn enter(&mut self, now: u64) -> Option<Network> {
        let joined = self.joined.as_mut()?;
        (joined.is_in, joined.heard) = (true, now);
        Some(joined.network.clone())
    }

    /// Forgets the network, and says which one it was.
    pub fn leave(&mut self) -> Option<Joined> {
        self.seen = Seen::default();
        self.windows = Windows::default();
        self.sending = Sending::default();
        self.orders.clear();
        self.joined.take()
    }

    pub fn lost(&mut self) {
        self.reports.push_back(Report::Lost);
    }

    /// From now on that key is used.
    pub fn install(&mut self, key: &Key) {
        if let Some(joined) = &mut self.joined {
            joined.has_pairwise |= key.kind == KeyKind::Pairwise;
        }
        self.seen.start(key);
    }

    pub fn hear(&mut self, received: Received, now: u64) {
        let from = &received.frame[10..16];
        if let Some(joined) = &mut self.joined
            && joined.network.mac == *from
        {
            joined.heard = now;
            self.look_at_place(&received.frame);
        }
        let mut given = Vec::new();
        self.windows.take(received, now, &mut given);
        self.give(given);
    }

    fn give(&mut self, given: Vec<Received>) {
        given.into_iter().for_each(|one| self.give_one(one));
    }

    fn give_one(&mut self, received: Received) {
        /// Those that nobody takes are lost.
        const MOST: usize = 2048;
        if !self.seen.is_new(&received) || self.reports.len() >= MOST || self.is_order(&received) {
            return;
        }
        let heard = Heard {
            channel: received.channel,
            signal: received.signal,
            was_protected: received.was_protected,
        };
        self.reports.push_back(Report::Frame(received.frame, heard));
    }

    pub fn due(&mut self, now: u64) -> Option<Due> {
        /// Several beacons are lost now and then, but not so many.
        const LOST: u64 = 7000;
        let mut given = Vec::new();
        self.windows.release(now, &mut given);
        self.give(given);
        if self.sending.is_late(now) {
            self.orders.push_back(Order::Refuse(0));
        }
        const MOVED: u8 = 3;
        match (self.search, &self.joined) {
            (Some(until), _) => (now >= until).then_some(Due::StopSearch),
            (None, Some(joined)) => {
                let is_silent = now.saturating_sub(joined.heard) > LOST;
                let is_lost = joined.is_in && (is_silent || joined.moved >= MOVED);
                is_lost.then_some(Due::Leave)
            }
            (None, None) => None,
        }
    }

    /// Everything that has happened.
    pub fn take(&mut self) -> Vec<Report> {
        self.reports.drain(..).collect()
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
            2 => priority(frame).unwrap_or(0).into(),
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
