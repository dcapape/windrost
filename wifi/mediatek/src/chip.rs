//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Kind};
use crate::link::Link;
use crate::message::{News, Order, Told, Waited};
use crate::records::{self, Peer};
use crate::start::Step;
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::flag;
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::air::channels;
use wifi_card::network::{Body, Faster};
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
    state: State,
    is_fallen: bool,
    /// The number of the last search.
    search_turn: u8,
    /// The last key of the data for everyone.
    group: Option<(u8, [u8; 16])>,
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
            state: State::default(),
            is_fallen: false,
            search_turn: 0,
            group: None,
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
        self.state.forget();
        self.group = None;
    }

    /// Reads the next thing that has arrived. False if there is nothing.
    pub(crate) fn look(&mut self) -> Result<bool, L::Error> {
        let Some(packet) = self.link.receive()? else {
            return Ok(false);
        };
        match air::kind_of(&packet) {
            Kind::Frame => {
                if let Some(received) = air::read(&packet, self.antennas) {
                    let now = self.link.now();
                    self.state.hear(received, now);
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
        match self.state.due(self.link.now()) {
            Some(Due::StopSearch) => self.stop_search()?,
            Some(Due::Leave) => {
                self.leave()?;
                self.state.lost();
            }
            None => {}
        }
        Ok(self.state.take())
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
        self.state.search(self.link.now());
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), L::Error> {
        if self.state.is_searching() {
            self.tell(Order::CANCEL_SCAN, &[self.search_turn, 0, 0, 0])?;
            self.finish_search();
        }
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        self.stop_search()?;
        self.leave()?;
        self.go_to(network)?;
        self.state.join(network, self.link.now());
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
    ) -> Result<(), L::Error> {
        let Some(network) = &self.state.enter(self.link.now()) else {
            return Ok(());
        };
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

    fn install(&mut self, key: &Key) -> Result<(), L::Error> {
        let Some(record) = records::key(key, self.group) else {
            return Ok(());
        };
        self.ask(Order::STATION, &record)?;
        // That of the orders only goes with one of AES.
        if key.kind == KeyKind::Group && key.signing.is_none() {
            self.group = Some((key.number, key.key));
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let Some(joined) = self.state.joined() else {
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
        self.link.send(&before, &frame)
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        let Some(joined) = self.state.leave() else {
            return Ok(());
        };
        self.group = None;
        self.ask(Order::STATION, &records::forget(joined.network.mac))?;
        self.clear_counts(air::NETWORK.into())?;
        if joined.is_in {
            let left = records::own_network(&joined.network, false, false);
            self.ask(Order::NETWORK, &left)?;
        }
        Ok(())
    }
}
