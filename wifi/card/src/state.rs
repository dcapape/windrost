//! What is known of the network where the card is, of what it is doing and of what it has heard.

use crate::air::{Received, priority};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::frame::flag;
use wifi::station::{Heard, Key, KeyKind, Network};
use wifi::wire::Report;

/// The network that it is in, or that it is coming into.
pub struct Joined {
    pub network: Network,
    pub is_in: bool,
    /// When something of it was last heard.
    heard: u64,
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
}

impl State {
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
        self.joined.take()
    }

    pub fn lost(&mut self) {
        self.reports.push_back(Report::Lost);
    }

    /// From now on that key is used.
    pub fn install(&mut self, key: &Key) {
        self.seen.start(key);
    }

    pub fn hear(&mut self, received: Received, now: u64) {
        /// Those that nobody takes are lost.
        const MOST: usize = 2048;
        let from = &received.frame[10..16];
        if let Some(joined) = &mut self.joined
            && joined.network.mac == *from
        {
            joined.heard = now;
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

    pub fn due(&self, now: u64) -> Option<Due> {
        /// Several beacons are lost now and then, but not so many.
        const LOST: u64 = 7000;
        match (self.search, &self.joined) {
            (Some(until), _) => (now >= until).then_some(Due::StopSearch),
            (None, Some(joined)) => {
                let is_lost = joined.is_in && now.saturating_sub(joined.heard) > LOST;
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
