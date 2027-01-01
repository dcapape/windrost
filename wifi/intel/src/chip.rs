//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Beat};
use crate::card::{Card, Line, Packet};
use crate::old::{self, Own};
use crate::orders::{self, Do, Entered, Order, news};
use crate::start::Step;
use crate::{Failure, Result, Slot};
use alloc::vec::Vec;
use wifi::frame::flag;
use wifi::security::Kind;
use wifi::station::{Action, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_card::air::priority;
use wifi_card::group::Order as Group;
use wifi_card::network::Faster;
use wifi_card::wide::{self, Place, Used, Width};
use wifi_card::{Due, State};

pub struct Chip<S> {
    pub(crate) card: Card<S>,
    pub(crate) step: Step,
    pub(crate) mac: Mac,
    /// With which antennas it sends and receives, as bits, and how many it can use at the same time.
    pub(crate) sends: u32,
    pub(crate) receives: u32,
    pub(crate) antennas: u8,
    pub(crate) has_five: bool,
    /// It knows 802.11n.
    pub(crate) is_faster: bool,
    /// It knows what is allowed in each country.
    pub(crate) has_laws: bool,
    /// It has a half for each band.
    pub(crate) is_double: bool,
    pub(crate) channels: Vec<Channel>,
    pub(crate) state: State,
    /// It is staying in the channel of a network that it is not in yet.
    pub(crate) stay: Stay,
    /// When the network sends its beacons.
    pub(crate) beat: Option<Beat>,
    /// What was last said of the access point, for those that are told it apart.
    pub(crate) peer: Vec<u8>,
    /// It sleeps when there is nothing to do.
    saves: bool,
    /// The network also protects its orders.
    pub(crate) protects_orders: bool,
    /// Which number it has given to what comes in a row with each priority.
    rows: [Option<u32>; 8],
    /// What the computer has to keep for the older ones.
    pub(crate) old: Own,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stay {
    No,
    Asked,
    Yes,
}

impl<S: Slot> Chip<S> {
    /// The card that has that product number. The bus may want to know how long each thing may wait.
    pub fn new(slot: S, product: u16, has_latency: bool) -> Self {
        let card = Card::new(slot, product, has_latency);
        let state = match card.kind.old {
            Some(_) => State::default(),
            None => State::with_groups(),
        };
        Self {
            card,
            step: Step::Identify,
            mac: [0; 6],
            sends: 1,
            receives: 1,
            antennas: 1,
            has_five: false,
            is_faster: false,
            has_laws: false,
            is_double: false,
            channels: Vec::new(),
            state,
            stay: Stay::No,
            beat: None,
            peer: Vec::new(),
            saves: false,
            protects_orders: false,
            rows: [None; 8],
            old: Own::default(),
        }
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    /// Why each of its processors says that it has failed, if the last failure was of its program.
    pub fn faults(&self) -> Option<[u32; 2]> {
        self.card.faults
    }

    /// Switches it off. To use it again it has to be started.
    pub fn stop(&mut self) {
        self.card.stop();
        self.forget();
    }

    /// The elements that say what it can do, in each band. It knows more than what is said: neither
    /// 802.11ax nor 160 MHz are used yet, nor in the older ones more than 20.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let own = |band| match self.is_faster {
            true => self.own(band).elements(),
            false => Vec::new(),
        };
        self.bands().map(|band| (band, own(band))).collect()
    }

    fn own(&self, band: Band) -> wide::Own {
        let is_wide = self.card.kind.old.is_none();
        wide::Own::new(band, self.faster(), is_wide, is_wide)
    }

    pub(crate) fn faster(&self) -> Faster {
        let has_correction = self.card.kind.old.is_none_or(|old| old.corrects);
        Faster::own(self.antennas, has_correction)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.state.forget();
        self.forget_network();
    }

    fn forget_network(&mut self) {
        self.stay = Stay::No;
        self.beat = None;
        self.peer = Vec::new();
        self.saves = false;
        self.protects_orders = false;
        self.rows = [None; 8];
        self.old = Own::default();
    }

    pub(crate) fn now(&self) -> u64 {
        self.card.slot.now()
    }

    /// Reads the next thing that has arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool> {
        let Some(packet) = self.card.next()? else {
            return Ok(false);
        };
        if self.card.kind.old.is_some() {
            return self.look_old(&packet).map(|()| true);
        }
        let is = |(group, code): (u8, u8)| packet.is(group, code);
        if is(news::FRAME) {
            self.hear(&packet);
        } else if is(news::SEARCHED) {
            let now = self.now();
            self.state.finish_search(now);
        } else if is(news::STAYS) {
            const STARTS: usize = 8;
            let starts = packet.data.get(STARTS).is_some_and(|&one| one != 0);
            self.stay = if starts { Stay::Yes } else { Stay::No };
        }
        Ok(true)
    }

    fn hear(&mut self, packet: &Packet) {
        const FROM: core::ops::Range<usize> = 10..16;
        let is_new = self.card.kind.is_new;
        let Some(received) = air::read(&packet.data, is_new, |_| None) else {
            return;
        };
        let joined = self.state.joined();
        if joined.is_some_and(|one| one.network.mac == received.frame[FROM])
            && let Some(beat) = air::beat(&packet.data, &received.frame, is_new)
        {
            self.beat = Some(beat);
        }
        let now = self.now();
        self.state.hear(received, now);
    }

    /// Looks at what arrives until something happens, for a while at most.
    pub(crate) fn look_until(
        &mut self,
        patience: u64,
        is_it: impl Fn(&Self) -> bool,
    ) -> Result<()> {
        let start = self.now();
        while !is_it(self) {
            let waited = self.now().saturating_sub(start);
            if waited >= patience {
                break;
            }
            if !self.look()? {
                self.card.slot.rest(waited);
            }
        }
        Ok(())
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
        match self.state.due(self.now()) {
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

    /// The network is going to send several frames in a row, or it no longer is. What goes out in a row
    /// is arranged by its program.
    fn arrange(&mut self, order: Group) -> Result<()> {
        match order {
            Group::Begin(begin) => {
                self.end_row(begin.priority)?;
                let row = orders::begin_row(begin.priority, begin.first, begin.size);
                // If it does not want it, the network is not answered, and it goes on as before.
                let row = match self.ask(Order::ROW, &row) {
                    Ok(answer) => answer.first_chunk().map(|one| u32::from_le_bytes(*one)),
                    Err(Failure::Nonsense) => None,
                    Err(failure) => return Err(failure),
                };
                const ROWS: u32 = 32;
                let Some(row) = row.filter(|&row| row < ROWS) else {
                    return Ok(());
                };
                self.rows[usize::from(begin.priority & 7)] = Some(row);
                if let Some((frame, is_protected)) = self.state.begin(&begin, self.mac) {
                    self.send(&frame, is_protected)?;
                }
                Ok(())
            }
            Group::End(priority) => self.end_row(priority),
            Group::Accept { .. } | Group::Refuse(_) => Ok(()),
        }
    }

    fn end_row(&mut self, priority: u8) -> Result<()> {
        let Some(row) = self.rows[usize::from(priority & 7)].take() else {
            return Ok(());
        };
        let by_number = self.card.kind.has_other_orders();
        self.ask(Order::ROW, &orders::end_row(priority, row, by_number))
            .map(|_| ())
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
                // The last thing that has been said to the network has to have gone out.
                self.card.slot.sleep(20);
                self.leave()
            }
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<()> {
        if !self.state.can_search() {
            return Ok(());
        }
        if let Some(old) = self.card.kind.old {
            self.search_old(name, old.age)?;
        } else {
            let is_in_network = self.state.joined().is_some();
            let faster = self.faster();
            let is_apart = self.card.kind.is_apart;
            let order = orders::search(
                &self.channels,
                name,
                self.mac,
                &faster,
                is_in_network,
                is_apart,
            );
            self.tell(Order::SEARCH, &order)?;
        }
        let now = self.now();
        self.state.search(now);
        Ok(())
    }

    pub(crate) fn stop_search(&mut self) -> Result<()> {
        /// It says when it has really stopped.
        const PATIENCE: u64 = 200;
        if self.state.is_searching() {
            let (order, body): (_, &[u8]) = match self.card.is_early() {
                true => (Order::STOP_SEARCH_OLD, &[]),
                false => (Order::STOP_SEARCH, &[0; 8]),
            };
            // If it had just finished, it says that there is nothing to stop, and that is fine.
            match self.tell(order, body) {
                Ok(()) | Err(Failure::Nonsense) => {}
                Err(failure) => return Err(failure),
            }
            self.look_until(PATIENCE, |chip| !chip.state.is_searching())?;
            let now = self.now();
            self.state.finish_search(now);
        }
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<()> {
        self.stop_search()?;
        self.leave()?;
        if let Some(old) = self.card.kind.old {
            return self.join_old(network, old.age);
        }
        self.go_to(Place::narrow(network.channel), Do::Add, 1)?;
        let now = self.now();
        self.state.join(network, now);
        match self.card.kind.is_apart {
            true => self.join_apart(network)?,
            false => self.join_together(network)?,
        }
        self.card.close_queues();
        self.open_queue(Line::Rest)?;
        self.stay(network)
    }

    fn join_together(&mut self, network: &Network) -> Result<()> {
        const TOGETHER: u32 = 0;
        const IS_THERE: u32 = 1;
        let own = orders::network(network, self.mac, Do::Add, false, false, None, false);
        self.tell(Order::NETWORK, &own)?;
        let together = orders::together(self.half(network.channel), Do::Add);
        self.ask_for(Order::TOGETHER, &together, TOGETHER)?;
        self.ask_for(
            Order::PEER,
            &orders::peer(Some(network.mac), &Used::little(network.channel)),
            IS_THERE,
        )
    }

    fn open_queue(&mut self, line: Line) -> Result<()> {
        let at = line.places().map(|one| self.card.address(one));
        let answer = match self.card.kind.has_other_orders() {
            true => self.ask(Order::NEW_QUEUE, &orders::open_new_queue(line, at))?,
            false => self.ask(Order::QUEUE, &orders::open_queue(line, at))?,
        };
        // Which one it is, something else, and where it starts.
        let &[a, b, _, _, c, d, ..] = &answer[..] else {
            return Err(Failure::Nonsense);
        };
        let queue = u16::from_le_bytes([a, b]);
        /// Those that there can be; the first one is that of the orders.
        const QUEUES: core::ops::Range<u16> = 1..31;
        if !QUEUES.contains(&queue) {
            return Err(Failure::Nonsense);
        }
        self.card
            .open_queue(line, queue, u16::from_le_bytes([c, d]));
        Ok(())
    }

    /// Until the network accepts, nothing makes it stay in its channel.
    fn stay(&mut self, network: &Network) -> Result<()> {
        /// It is there almost at once.
        const PATIENCE: u64 = 200;
        let time = time_to_stay(network);
        self.stay = Stay::Asked;
        self.tell(Order::STAY, &orders::stay(Do::Add, time))?;
        self.look_until(PATIENCE, |chip| chip.stay != Stay::Asked)
    }

    fn enter(&mut self, number: u16, elements: &[u8], has_priorities: bool) -> Result<()> {
        let now = self.now();
        let Some(network) = &self.state.enter(now) else {
            return Ok(());
        };
        // It wants to know when what is for everyone comes, which the beacons say.
        let patience = 3 * u64::from(network.interval.min(300));
        self.look_until(patience, |chip| chip.beat.is_some())?;
        let known = [elements, &network.elements];
        // Without priorities there is none of this either.
        let used = match has_priorities && self.is_faster {
            true => self
                .own(network.channel.band)
                .shared(network.channel, known),
            false => Used::little(network.channel),
        };
        let faster = used.faster;
        let has_two = self.antennas > 1 && faster.is_some();

        const IS_THERE: u32 = 1;
        let old = self.card.kind.old;
        match old {
            _ if !has_two && used.place.width == Width::Twenty => {}
            Some(_) => self.tell_place(orders::ONLY, network.channel, Do::Change, 2)?,
            None => self.go_to(used.place, Do::Change, 1 + u32::from(has_two))?,
        }
        if self.card.kind.is_apart {
            self.enter_apart(network, number, elements, has_priorities, &used)?;
        } else {
            let mut peer = orders::peer(None, &used);
            if let Some(old) = old {
                peer = old::orders::peer(old.age, peer, old::FRAMES);
            }
            self.ask_for(Order::PEER, &peer, IS_THERE)?;
            let entered = Entered {
                number,
                beat: self.beat.unwrap_or_default(),
                elements,
            };
            let own = orders::network(
                network,
                self.mac,
                Do::Change,
                has_priorities,
                faster.is_some(),
                Some(entered),
                old.is_some(),
            );
            self.tell(Order::NETWORK, &own)?;
        }
        self.tell(Order::KEPT, &orders::kept(true, has_two))?;
        self.tell(Order::GROUPS, &orders::groups(network.mac))?;
        self.tell(Order::NETWORK_POWER, &orders::network_power(network, false))?;
        if let Some(old) = old {
            self.tell_turns(old.age, true)?;
            self.start_speeds(network, faster)?;
        } else {
            let speeds = orders::speeds_of(network, &used, self.antennas);
            self.tell(Order::SPEEDS, &speeds)?;
            if faster.is_some() {
                self.open_queue(Line::Data)?;
            }
        }
        self.state.stay_in(used.place);
        self.protects_orders = wifi::security::is_protected(&network.elements);
        // If it has keys, they still have to be agreed on.
        match network.kind == Kind::Open {
            true => self.settle(),
            false => Ok(()),
        }
    }

    /// It is in the network, and there is nothing left to agree on: from now on it can sleep when there
    /// is nothing to do. Those from before the AX200 never do.
    fn settle(&mut self) -> Result<()> {
        self.trust()?;
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        if self.saves || self.card.kind.old.is_some() {
            return Ok(());
        }
        let order = orders::network_power(&joined.network, true);
        self.tell(Order::POWER, &orders::power(true))?;
        self.tell(Order::NETWORK_POWER, &order)?;
        self.saves = true;
        Ok(())
    }

    fn install(&mut self, key: &Key) -> Result<()> {
        if self.state.joined().is_none() {
            return Ok(());
        }
        if let Some(old) = self.card.kind.old {
            self.install_old(key, old.age)?;
            self.state.install(key);
            return Ok(());
        }
        const IS_THERE: u32 = 1;
        match key.kind {
            _ if !self.card.kind.has_other_orders() => {
                self.tell(Order::KEY, &orders::key(key, self.protects_orders))?;
            }
            KeyKind::Management => {
                self.tell(Order::NEW_MANAGEMENT_KEY, &orders::new_management_key(key))?;
            }
            KeyKind::Pairwise | KeyKind::Group => {
                let own = orders::new_key(key, self.protects_orders);
                self.ask_for(Order::NEW_KEY, &own, IS_THERE)?;
            }
        }
        // That of everyone is the last one that is agreed on.
        if key.kind == KeyKind::Group {
            self.settle()?;
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<()> {
        if self.card.kind.old.is_some() {
            return self.send_old(frame, is_protected);
        }
        let is_new = self.card.kind.is_new;
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let mut frame = Vec::from(frame);
        if is_protected && let Some(flags) = frame.get_mut(1) {
            *flags |= flag::PROTECTED;
        }
        let Some(about) = air::write(&frame, &joined.network, is_protected, is_new) else {
            return Ok(());
        };
        // Those of the usual priority have their own, if the network takes them in a row.
        let is_usual = priority(&frame) == Some(0) && frame[4] & 1 == 0;
        let line = match is_usual && self.card.is_open(Line::Data) {
            true => Line::Data,
            false => Line::Rest,
        };
        self.card.send(line, &about, &frame).map(|_| ())
    }

    /// Forgets the network, from the last thing that it was told to the first one.
    fn leave(&mut self) -> Result<()> {
        const TOGETHER: u32 = 0;
        const IS_THERE: u32 = 1;
        let Some(joined) = self.state.leave() else {
            return Ok(());
        };
        let network = &joined.network;
        if let Some(old) = self.card.kind.old {
            self.leave_old(network, joined.is_in, old.age)?;
            self.forget_network();
            return Ok(());
        }
        let stay = core::mem::replace(&mut self.stay, Stay::No);
        for priority in 0..8 {
            self.end_row(priority)?;
        }
        if core::mem::take(&mut self.saves) {
            let order = orders::network_power(network, false);
            self.tell(Order::NETWORK_POWER, &order)?;
            self.tell(Order::POWER, &orders::power(false))?;
        }
        let is_apart = self.card.kind.is_apart;
        if is_apart {
            self.tell(Order::EMPTY, &orders::empty())?;
        } else {
            self.ask_for(Order::PEER, &orders::drain(true), IS_THERE)?;
            self.tell(Order::EMPTY, &orders::empty())?;
            self.ask_for(Order::PEER, &orders::drain(false), IS_THERE)?;
        }
        if joined.is_in {
            self.tell(Order::KEPT, &orders::kept(false, false))?;
            if is_apart {
                self.go_out_apart()?;
            } else {
                let own = orders::network(network, self.mac, Do::Change, false, false, None, false);
                self.tell(Order::NETWORK, &own)?;
            }
        }
        // If it has already finished, there is nothing to take away.
        if stay != Stay::No {
            self.tell(Order::STAY, &orders::stay(Do::Remove, 0))?;
        }
        for line in [Line::Data, Line::Rest] {
            if !self.card.is_open(line) {
                continue;
            }
            match self.card.kind.has_other_orders() {
                true => self.tell(Order::NEW_QUEUE, &orders::close_new_queue(line))?,
                false => self.tell(Order::QUEUE, &orders::close_queue(line))?,
            }
        }
        self.card.close_queues();
        let half = self.half(network.channel);
        if is_apart {
            self.forget_apart(network)?;
        } else {
            self.tell(Order::FORGET_PEER, &orders::forget_peer())?;
            self.ask_for(
                Order::TOGETHER,
                &orders::together(half, Do::Remove),
                TOGETHER,
            )?;
            let own = orders::network(network, self.mac, Do::Remove, false, false, None, false);
            self.tell(Order::NETWORK, &own)?;
        }
        self.tell(
            Order::PLACE,
            &orders::place(Place::narrow(network.channel), half, Do::Remove),
        )?;
        self.forget_network();
        Ok(())
    }
}

/// How long it stays in the channel of a network that has not accepted yet.
pub(crate) fn time_to_stay(network: &Network) -> u32 {
    const BEACONS: u32 = 9;
    const USUAL: u32 = 900;
    match u32::from(network.interval) * BEACONS {
        0 => USUAL,
        time => time,
    }
}
