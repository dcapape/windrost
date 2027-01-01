//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Kind};
use crate::link::Link;
use crate::message::{News, Order, Told, Waited};
use crate::newer::{self, Family, Known};
use crate::records::{self, Peer, Row};
use crate::start::Step;
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::flag;
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::air::channels;
use wifi_card::group::Order as Group;
use wifi_card::network::{Body, Faster};
use wifi_card::wide::{Own, Place, Used};
use wifi_card::{Due, State};

pub struct Chip<L> {
    pub(crate) link: L,
    pub(crate) step: Step,
    /// The number of the last order, from 1 to 15.
    pub(crate) turn: u8,
    pub(crate) waited: Option<Waited>,
    /// How many times it has not wanted to take note of something.
    pub(crate) refusals: u32,
    pub(crate) mac: Mac,
    pub(crate) antennas: u8,
    pub(crate) has_correction: bool,
    pub(crate) has_five: bool,
    /// It is spoken to in the way of the newer ones, and what is known of those.
    pub(crate) is_newer: bool,
    pub(crate) family: Family,
    pub(crate) known: Known,
    state: State,
    pub(crate) is_fallen: bool,
    /// The number of the last search.
    search_turn: u8,
    /// The last key of the data for everyone.
    group: Option<(u8, [u8; 16])>,
    /// Where it has been told to be.
    pub(crate) place: Option<Place>,
    /// It sleeps when there is nothing to do.
    saves: bool,
}

impl<L: Link> Chip<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            step: Step::Identify,
            turn: 0,
            waited: None,
            refusals: 0,
            mac: [0; 6],
            antennas: 1,
            has_correction: false,
            has_five: false,
            is_newer: false,
            family: Family::First,
            known: Known::default(),
            state: State::with_groups(),
            is_fallen: false,
            search_turn: 0,
            group: None,
            place: None,
            saves: false,
        }
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    /// How many times it has not wanted to take note of something. It should be none.
    pub fn refusals(&self) -> u32 {
        self.refusals
    }

    /// The elements that say what it can do, in each band. It knows more than what is said: 6 GHz,
    /// 802.11ax and 160 MHz are not used yet.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let bands = [Some(Band::Two), self.has_five.then_some(Band::Five)];
        let bands = bands.into_iter().flatten();
        bands
            .map(|band| (band, self.own(band).elements()))
            .collect()
    }

    fn own(&self, band: Band) -> Own {
        let faster = Faster::own(self.antennas, self.has_correction);
        Own::new(band, faster, self.has_correction, true)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.waited = None;
        self.is_fallen = false;
        self.state.forget();
        (self.group, self.place, self.saves) = (None, None, false);
        self.known = Known::default();
    }

    /// Reads the next thing that has arrived. False if there is nothing.
    pub(crate) fn look(&mut self) -> Result<bool, L::Error> {
        let Some(packet) = self.link.receive()? else {
            return Ok(false);
        };
        match air::kind_of(&packet) {
            Kind::Frame => {
                let read = if self.is_newer {
                    newer::read
                } else {
                    air::read
                };
                if let Some(received) = read(&packet, self.antennas) {
                    let now = self.link.now();
                    self.state.hear(received, now);
                }
            }
            Kind::Told => {
                if let Some(told) = Told::read(&packet, self.is_newer) {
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
            Some(News::Stays { number, most }) => {
                let now = self.link.now();
                self.known.stay.begin(number, most, now);
            }
            Some(News::Other) => {}
            None => {
                if let Some(waited) = &mut self.waited {
                    waited.take(told);
                }
            }
        }
    }

    fn finish_search(&mut self) {
        let now = self.link.now();
        self.state.finish_search(now);
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>, L::Error> {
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
        if self.known.stay.is_over(self.link.now()) {
            self.stop_staying()?;
        }
        match self.state.due(self.link.now()) {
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
        Ok(self.state.take())
    }

    /// What the network says of the frames that go in a row. The chip has to know it before anything
    /// else goes out.
    fn arrange(&mut self, order: Group) -> Result<(), L::Error> {
        let Some(network) = self.state.joined().map(|one| one.network.mac) else {
            return Ok(());
        };
        let row = match order {
            Group::Begin(begin) => Row::receive(begin.priority, begin.first, begin.size),
            Group::End(priority) => Row::receive(priority, 0, 0),
            Group::Accept {
                priority,
                first,
                size,
            } => Row::send(priority, first, size),
            Group::Refuse(priority) => Row::send(priority, 0, 0),
        };
        let records = match self.is_newer {
            true => Vec::from([newer::row(&row)]),
            false => row.records(network).into(),
        };
        for record in records {
            self.ask(Order::STATION, &record)?;
        }
        match order {
            Group::Begin(begin) => {
                if let Some((frame, is_protected)) = self.state.begin(&begin, self.mac) {
                    self.send_now(&frame, is_protected)?;
                }
            }
            Group::End(_) => {}
            Group::Accept { .. } | Group::Refuse(_) => {
                let is_in_a_row = matches!(order, Group::Accept { .. });
                for (frame, is_protected) in self.state.go_on(is_in_a_row) {
                    self.send_now(&frame, is_protected)?;
                }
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
                self.link.sleep(20);
                self.leave()
            }
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<(), L::Error> {
        const FIRST: usize = 32;
        const PIECES: usize = 600;
        if !self.state.can_search() {
            return Ok(());
        }
        self.search_turn = (self.search_turn + 1) & 0x7F;
        if self.is_newer {
            // It may finish before it is known that it has begun.
            self.state.search(self.link.now());
            return self.search_newer(self.search_turn, name);
        }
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
        pieces.extend(self.own(Band::Two).elements());
        body = body.half(pieces.len() as u16).bytes(&pieces);
        body = body.zeros(PIECES - pieces.len());
        body = list(body.bytes(&[more.len() as u8, 0]).zeros(2), more);
        body = body.zeros(6 * 36).bytes(&wifi::EVERYONE).zeros(6 + 63);
        body = body.bytes(&[has_name.into()]);
        self.tell(Order::SCAN, &body.0)?;
        self.state.search(self.link.now());
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), L::Error> {
        if self.state.is_searching() {
            match self.is_newer {
                true => self.stop_search_newer(self.search_turn)?,
                false => _ = self.tell(Order::CANCEL_SCAN, &[self.search_turn, 0, 0, 0])?,
            }
            self.finish_search();
        }
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        self.stop_search()?;
        self.leave()?;
        let used = self.own(network.channel.band);
        let used = used.shared(network.channel, [&[], &network.elements]);
        if !self.is_newer {
            self.go_to(network, used.place)?;
        }
        self.place = Some(used.place);
        self.state.join(network, self.link.now());
        let peer = Peer {
            network,
            number: None,
            has_priorities: false,
            used: Used::little(network.channel),
        };
        if self.is_newer {
            return self.join_newer(&peer);
        }
        self.clear_counts(air::NETWORK.into())?;
        self.ask(Order::STATION, &peer.record())?;
        Ok(())
    }

    fn enter(
        &mut self,
        number: u16,
        elements: &[u8],
        has_priorities: bool,
    ) -> Result<(), L::Error> {
        let Some(network) = &self.state.enter(self.link.now()) else {
            return Ok(());
        };
        let known = [elements, &network.elements];
        // Without priorities there is none of this either.
        let used = match has_priorities {
            true => self
                .own(network.channel.band)
                .shared(network.channel, known),
            false => Used::little(network.channel),
        };
        if self.place != Some(used.place) {
            if !self.is_newer {
                self.go_to(network, used.place)?;
            }
            self.place = Some(used.place);
        }
        let peer = Peer {
            network,
            number: Some(number),
            has_priorities,
            used,
        };
        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        // If it has keys, they still have to be agreed on, and that is better done awake.
        self.saves = network.kind == wifi::security::Kind::Open;
        if self.is_newer {
            self.enter_newer(&peer, said, self.saves)?;
        } else {
            self.tell_all(&peer, said)?;
        }
        self.state.stay_in(used.place);
        if used.faster.is_some() {
            self.state.send_groups();
        }
        Ok(())
    }

    /// Tells it of the network where it is now, and of who is in it.
    fn tell_all(&mut self, peer: &Peer, said: &[u8]) -> Result<(), L::Error> {
        let Peer {
            network,
            has_priorities,
            used,
            ..
        } = *peer;
        let records = [
            records::own_network(network, has_priorities, true),
            records::own_channel(used.place, self.antennas),
        ];
        let (peer, everyone) = (peer.record(), records::everyone(network.mac));
        let priorities = records::priorities(said, has_priorities);
        for record in records {
            self.ask(Order::NETWORK, &record)?;
        }
        self.clear_counts(air::NETWORK.into())?;
        self.ask(Order::STATION, &peer)?;
        self.tell(Order::PRIORITIES, &priorities)?;
        self.ask(Order::STATION, &everyone)?;
        self.ask(Order::NETWORK, &records::power(self.saves))?;
        Ok(())
    }

    fn install(&mut self, key: &Key) -> Result<(), L::Error> {
        let network = match self.state.joined() {
            Some(joined) if self.is_newer => Some(joined.network.clone()),
            None if self.is_newer => return Ok(()),
            _ => None,
        };
        let record = match &network {
            Some(network) => newer::key(key, network.mac, self.group),
            None => records::key(key, self.group),
        };
        let Some(record) = record else {
            return Ok(());
        };
        if let Some(network) = &network {
            self.protect(network)?;
        }
        self.ask(Order::STATION, &record)?;
        // That of the orders only goes with one of AES.
        if key.kind == KeyKind::Group && key.signing.is_none() {
            self.group = Some((key.number, key.key));
        }
        self.state.install(key);
        // That of everyone is the last one that is agreed on.
        if key.kind == KeyKind::Group && !self.saves {
            self.stop_staying()?;
            self.ask(Order::NETWORK, &records::power(true))?;
            self.saves = true;
        }
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let now = self.link.now();
        let (is_kept, asks) = self.state.hold(frame, is_protected, self.mac, now);
        if let Some((frame, is_protected)) = asks {
            self.send_now(&frame, is_protected)?;
        }
        match is_kept {
            true => Ok(()),
            false => self.send_now(frame, is_protected),
        }
    }

    fn send_now(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        // Before it is in, it has to be there each time that it speaks.
        if self.is_newer && self.state.joined().is_some_and(|one| !one.is_in) {
            self.stay()?;
        }
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let mut frame = Vec::from(frame);
        if is_protected && let Some(flags) = frame.get_mut(1) {
            *flags |= flag::PROTECTED;
        }
        let band = joined.network.channel.band;
        let before = match self.is_newer {
            true => newer::write(&frame, band, is_protected, self.family),
            false => air::write(&frame, band, self.antennas, is_protected),
        };
        let Some(before) = before else {
            return Ok(());
        };
        self.link.send(&before, &frame)
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        let Some(joined) = self.state.leave() else {
            return Ok(());
        };
        (self.group, self.place, self.saves) = (None, None, false);
        if self.is_newer {
            return self.leave_newer(&joined);
        }
        self.ask(Order::STATION, &records::forget(joined.network.mac))?;
        self.clear_counts(air::NETWORK.into())?;
        if joined.is_in {
            let left = records::own_network(&joined.network, false, false);
            self.ask(Order::NETWORK, &left)?;
        }
        Ok(())
    }
}
