//! What the chip does with the networks, whatever the way to it: what is prepared when it starts, and the
//! translation between what the system expects of a card and what this one does.

use crate::entry::{Entry, Told, Wanted};
use crate::event::{self, Event, status, what};
use crate::orders::{Came, Carrier, Orders, UNKNOWN, half, number, word};
use crate::search::{Dialect, Found, Search, Stage, Way};
use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::security::Skills;
use wifi::station::{Action, Heard, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_card::air::{self, channels};
use wifi_card::network::Faster;
use wifi_card::wide::Own;

/// Where it can be, and whether it has to listen there before saying anything.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    channel: Channel,
    is_quiet: bool,
}

/// What its program can do.
struct Can {
    dialect: Dialect,
    search: Way,
    /// The newest programs are told in another way what network they have to come into.
    has_new_join: bool,
    /// It protects the orders of the network.
    protects_orders: bool,
    antennas: u8,
    is_fast: bool,
    is_faster: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// It is known which one it is, and nothing has been said to it.
    Chosen,
    /// The chip is coming in, since then.
    Entering(u64),
    In,
}

struct Link {
    network: Network,
    state: State,
    /// Its data are encrypted.
    is_private: bool,
    /// The chip has been told something of it.
    has_begun: bool,
    has_pairwise: bool,
    has_group: bool,
    /// Which numbers have a key of everyone.
    keys: Vec<u8>,
    /// What has arrived before the answer that it is in.
    held: Vec<Vec<u8>>,
    signal: i8,
    /// When it was last asked how well it is heard.
    asked: u64,
    /// Why it is left, if it has been said to the network.
    reason: u16,
}

pub(crate) struct Wireless {
    pub mac: Mac,
    can: Can,
    places: Vec<Place>,
    search: Option<Search>,
    link: Option<Link>,
    reports: Vec<Report>,
    /// The number of the next frame that is given.
    order: u16,
}

/// The numbers with which a network says why it does not want somebody.
mod refusal {
    pub const UNKNOWN: u16 = 1;
    pub const WAY: u16 = 13;
    pub const PROTECTION: u16 = 31;
    pub const KEYS: u16 = 43;
}

impl Wireless {
    pub fn new() -> Self {
        Self {
            mac: [0; 6],
            can: Can {
                dialect: Dialect::New,
                search: Way(1),
                has_new_join: false,
                protects_orders: false,
                antennas: 1,
                is_fast: false,
                is_faster: false,
            },
            places: Vec::new(),
            search: None,
            link: None,
            reports: Vec::new(),
            order: 0,
        }
    }

    /// What it was doing no longer matters. Whoever was waiting for it has to know.
    pub fn forget(&mut self) {
        self.reports.retain(|one| !matches!(one, Report::Frame(..)));
        if self.search.take().is_some() {
            self.reports.push(Report::Scanned);
        }
        if self.link.take().is_some() {
            self.reports.push(Report::Lost);
        }
    }

    /// Prepares the program, that has just started. `limits` are those of each country, and `spare` is
    /// the address that it takes if it does not have one of its own.
    pub fn prepare<C: Carrier>(
        &mut self,
        chip: &mut C,
        limits: Option<&[u8]>,
        spare: Mac,
    ) -> Result<(), C::Error> {
        self.find_mac(chip, spare)?;
        if let Some(limits) = limits {
            bring_limits(chip, limits)?;
        }
        // It rests when it has nothing to do.
        chip.must_set("mpc", &1u32.to_le_bytes())?;
        prefer(chip)?;
        chip.must(number::SEARCH_TIME, 40)?;
        chip.must(number::SEARCH_TIME_OUT, 40)?;
        // It aims at the network when it speaks to it, if it knows how.
        chip.set_number("txbf", 1)?.ok();
        self.find_out(chip)?;
        listen(chip)?;
        self.find_places(chip)?;
        self.set_up(chip)
    }

    fn find_mac<C: Carrier>(&mut self, chip: &mut C, spare: Mac) -> Result<(), C::Error> {
        /// The one of the example that many makers have copied.
        const COPIED: Mac = [0x00, 0x90, 0x4C, 0xC5, 0x12, 0x38];
        const NAME: &str = "cur_etheraddr";
        let answer = chip.get(NAME, &[0; 6], 6)?;
        let answer = answer.map_err(|_| Failure::Nonsense)?;
        let mac: Mac = *answer.first_chunk().ok_or(Failure::Nonsense)?;
        let is_right = |mac: Mac| mac[0] & 1 == 0 && mac != [0; 6];
        self.mac = if is_right(mac) && mac != COPIED {
            mac
        } else if is_right(spare) {
            chip.must_set(NAME, &spare)?;
            spare
        } else {
            return Err(Failure::Nonsense);
        };
        Ok(())
    }

    fn find_out<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        let protects_orders = !matches!(chip.get_number("mfp", 0)?, Err(UNKNOWN));
        let way = search_way(chip)?;
        let dialect = chip.ask(number::DIALECT, false, &[0; 4], 4)?;
        let dialect = dialect.map_err(|_| Failure::Nonsense)?;
        let dialect = word(&dialect, 0).ok_or(Failure::Nonsense)?;
        let says = |chip: &mut C, name| -> Result<u32, C::Error> {
            Ok(chip.get_number(name, 0)?.unwrap_or_default())
        };
        self.can = Can {
            // Only the lower part is its number.
            dialect: Dialect::of(dialect & 0xFF),
            search: way,
            has_new_join: has_new_join(chip)?,
            protects_orders,
            antennas: (says(chip, "rxchain")? & 0xFF).count_ones().clamp(1, 4) as u8,
            is_fast: says(chip, "nmode")? != 0,
            is_faster: says(chip, "vhtmode")? != 0,
        };
        Ok(())
    }

    /// Asks where it can be, which is what its board and its country allow.
    fn find_places<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const SIZE: usize = 1536;
        const HAS_RADAR: u32 = 1 << 3;
        const ONLY_LISTENS: u32 = 1 << 5;
        let list = chip.get("chanspecs", &[], SIZE)?;
        let list = list.map_err(|_| Failure::Nonsense)?;
        let count = word(&list, 0).ok_or(Failure::Nonsense)? as usize;
        self.places.clear();
        for one in list[4..].as_chunks::<4>().0.iter().take(count) {
            let number = u16::from_le_bytes([one[0], one[1]]);
            let Some((channel, true)) = self.can.dialect.read(number) else {
                continue;
            };
            let is_new = self.places.iter().all(|place| place.channel != channel);
            if !is_new || !channels(true).any(|one| one == channel) {
                continue;
            }
            let how = chip.get_number("per_chan_info", number.into())?;
            let how = how.unwrap_or(ONLY_LISTENS);
            // The country may not be the one that the board says.
            let is_quiet = channel.band != Band::Two
                || channel.number > 11
                || how & (HAS_RADAR | ONLY_LISTENS) != 0;
            self.places.push(Place { channel, is_quiet });
        }
        match self.places.is_empty() {
            true => Err(Failure::Nonsense),
            false => Ok(()),
        }
    }

    fn set_up<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        chip.change(number::UP, &[0; 4])?.ok();
        for (order, time) in [
            (number::SEARCH_TIME, 40),
            (number::SEARCH_TIME_OUT, 40),
            (number::LISTEN_TIME, 120),
        ] {
            chip.change(order, &u32::to_le_bytes(time))?.ok();
        }
        chip.must(number::SAVE_POWER, 0)?;
        // In seconds: without hearing the network for this long, it is lost. And it does not go to
        // another one without being told.
        chip.must_set("bcn_timeout", &4u32.to_le_bytes())?;
        chip.must_set("roam_off", &1u32.to_le_bytes())?;
        chip.must(number::IS_IN_NETWORKS, 1)?;
        // It does not answer for the computer, whose addresses it does not know.
        for name in ["arp_ol", "arpoe", "ndoe"] {
            chip.set_number(name, 0)?.ok();
        }
        // The system chooses among what is for groups.
        chip.set_number("allmulti", 1)?.ok();
        chip.must(number::FAST_FRAMES, 1)
    }

    /// None of its programs lets the messages of WPA3 through, and some do not protect the orders.
    pub fn skills(&self) -> Skills {
        Skills {
            has_proof: false,
            protects: self.can.protects_orders,
            doubts_proof: false,
        }
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let has = |band| self.places.iter().any(|one| one.channel.band == band);
        let bands = [Band::Two, Band::Five]
            .into_iter()
            .filter(|band| has(*band));
        bands
            .map(|band| {
                let own = Faster::own(self.can.antennas, false);
                let own = Own::new(band, own, false, self.can.is_faster);
                let elements = if self.can.is_fast {
                    own.elements()
                } else {
                    Vec::new()
                };
                (band, elements)
            })
            .collect()
    }

    /// Everything that has happened.
    pub fn receive<C: Carrier>(&mut self, chip: &mut C) -> Result<Vec<Report>, C::Error> {
        chip.look()?;
        self.take(chip)?;
        self.keep_watch(chip)?;
        Ok(core::mem::take(&mut self.reports))
    }

    fn take<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 1024;
        for _ in 0..MOST {
            match chip.next() {
                None => break,
                Some(Came::Frame(data)) => self.hear(data),
                Some(Came::News(data)) => {
                    if let Some(event) = Event::read(&data) {
                        self.listen(chip, &event)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// What has to be done after some time.
    fn keep_watch<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const SEARCH: u64 = 10_000;
        const ENTRY: u64 = 8000;
        const SIGNAL: u64 = 5000;
        let now = chip.now();
        let is_long = |since: u64, most| now.saturating_sub(since) >= most;
        if self
            .search
            .as_ref()
            .is_some_and(|one| is_long(one.since, SEARCH))
        {
            self.stop_search(chip)?;
        }
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        match link.state {
            State::Entering(since) if is_long(since, ENTRY) => {
                self.refuse(refusal::UNKNOWN);
                self.disconnect(chip)?;
            }
            // A chip that has stopped working does not answer this.
            State::In if is_long(link.asked, SIGNAL) => {
                link.asked = now;
                let answer = chip.ask(number::SIGNAL, false, &[0; 12], 12)?;
                if let Some(signal) = answer.ok().and_then(|data| word(&data, 0)) {
                    let signal = (signal as i32).clamp(-128, 0) as i8;
                    // Zero is that it does not know.
                    if signal != 0 {
                        link.signal = signal;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn listen<C: Carrier>(&mut self, chip: &mut C, event: &Event) -> Result<(), C::Error> {
        if event.what == what::FOUND {
            return self.listen_to_search(chip, event);
        }
        let Some(link) = &self.link else {
            return Ok(());
        };
        match (link.state, event.what) {
            (State::Entering(_), what::NAME) => {
                if event.status == status::RIGHT && event.mac == link.network.mac {
                    return self.enter(chip);
                }
                self.refuse(refusal::UNKNOWN);
                self.disconnect(chip)
            }
            (State::Entering(_), what::LINK) if event.status == status::NO_NETWORK => {
                self.refuse(refusal::UNKNOWN);
                self.disconnect(chip)
            }
            (State::In, what::PUT_OUT_BY_NETWORK | what::LEFT_BY_NETWORK) => {
                // The chip only believes those that it has to, so it is given as if it were protected.
                let body = (event.reason as u16).to_le_bytes();
                self.say(kind::PUT_OUT, &body, true);
                self.disconnect(chip)
            }
            (State::In, what::PUT_OUT) => {
                self.reports.push(Report::Lost);
                self.disconnect(chip)
            }
            (State::In, what::LINK) if !event.is_up => {
                self.reports.push(Report::Lost);
                self.disconnect(chip)
            }
            _ => Ok(()),
        }
    }

    fn listen_to_search<C: Carrier>(
        &mut self,
        chip: &mut C,
        event: &Event,
    ) -> Result<(), C::Error> {
        let Some(search) = &mut self.search else {
            return Ok(());
        };
        if event.status != status::PART {
            return self.go_on(chip);
        }
        if let Some(found) = Found::read(&event.data, self.can.dialect) {
            if !search.heard.contains(&found.channel) {
                search.heard.push(found.channel);
            }
            let heard = Heard {
                channel: found.channel,
                signal: found.signal,
                was_protected: false,
            };
            self.reports.push(Report::Frame(found.beacon(), heard));
        }
        Ok(())
    }

    fn begin_search<C: Carrier>(&mut self, chip: &mut C, name: &[u8]) -> Result<(), C::Error> {
        if self.search.is_some() {
            return Ok(());
        }
        // The chip only does one thing at a time.
        if self
            .link
            .as_ref()
            .is_some_and(|link| link.state != State::In)
        {
            self.reports.push(Report::Scanned);
            return Ok(());
        }
        self.search = Some(Search {
            name: name.to_vec(),
            stage: Stage::Ask,
            since: chip.now(),
            heard: Vec::new(),
        });
        self.search_part(chip)
    }

    /// Does the part of the search where it is, or the first one after it that has some channel.
    fn search_part<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        while let Some(search) = &mut self.search {
            let is_there = |place: &&Place| match search.stage {
                Stage::Ask => !place.is_quiet,
                Stage::Listen => place.is_quiet,
                Stage::AskThere => place.is_quiet && search.heard.contains(&place.channel),
            };
            let own = self.places.iter().filter(is_there);
            let own: Vec<u16> = own.map(|one| self.can.dialect.write(one.channel)).collect();
            let hidden = &search.name[..];
            let names: &[&[u8]] = match search.stage {
                Stage::Ask if hidden.is_empty() => &[b""],
                Stage::Ask => &[b"", hidden],
                Stage::Listen => &[],
                Stage::AskThere => &[hidden],
            };
            if !own.is_empty() {
                let order = self.can.search.begin(&own, names);
                search.since = chip.now();
                match chip.set("escan", &order)? {
                    Ok(_) => return Ok(()),
                    // It is busy with something of its own.
                    Err(_) => break,
                }
            }
            if !search.advance() {
                break;
            }
        }
        self.finish_search();
        Ok(())
    }

    fn go_on<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        if self.search.as_mut().is_some_and(Search::advance) {
            return self.search_part(chip);
        }
        self.finish_search();
        Ok(())
    }

    fn stop_search<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        if self.search.is_some() {
            let stop = self.can.search.stop();
            chip.change(number::SEARCH, &stop)?.ok();
        }
        self.finish_search();
        Ok(())
    }

    fn finish_search(&mut self) {
        if self.search.take().is_some() {
            self.reports.push(Report::Scanned);
        }
    }

    pub fn perform<C: Carrier>(&mut self, chip: &mut C, action: &Action) -> Result<(), C::Error> {
        match action {
            Action::Scan(name) => self.begin_search(chip, name),
            Action::Join(network) => {
                self.stop_search(chip)?;
                self.leave(chip)?;
                self.link = Some(Link {
                    network: network.clone(),
                    state: State::Chosen,
                    is_private: false,
                    has_begun: false,
                    has_pairwise: false,
                    has_group: false,
                    keys: Vec::new(),
                    held: Vec::new(),
                    signal: network.signal,
                    asked: 0,
                    reason: 0,
                });
                Ok(())
            }
            Action::Send { frame, .. } => self.send(chip, frame),
            // The chip already knows everything that it says.
            Action::Enter { .. } => Ok(()),
            Action::Install(key) => self.install(chip, key),
            Action::Leave => self.leave(chip),
        }
    }

    /// What the computer wants to say to the network. What is not data is not sent: the chip says it on
    /// its own.
    fn send<C: Carrier>(&mut self, chip: &mut C, frame: &[u8]) -> Result<(), C::Error> {
        const HEADER: usize = 24;
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let Some(body) = frame.get(HEADER..) else {
            return Ok(());
        };
        match frame[0] {
            kind::PROVE => {
                let numbers = [half(body, 0), half(body, 2)].map(Option::unwrap_or_default);
                // The open one proves nothing, and the chip does it when it comes in. For the one of
                // WPA3 it would have to lend itself, and none does.
                let status = if numbers == [0, 1] { 0 } else { refusal::WAY };
                let numbers = [numbers[0], numbers[1] + u16::from(status == 0), status];
                let body: Vec<u8> = numbers.into_iter().flat_map(u16::to_le_bytes).collect();
                self.say(kind::PROVE, &body, false);
                Ok(())
            }
            // While it is coming in, it is asked for again.
            kind::ASK_IN if link.state == State::Chosen => {
                let security = body
                    .get(4..)
                    .and_then(|all| element::find(all, piece::SECURITY));
                let security = security.map(|one| one.whole.to_vec());
                self.begin_entry(chip, security.as_deref())
            }
            kind::PUT_OUT | kind::LEAVE => {
                link.reason = half(body, 0).unwrap_or_default();
                Ok(())
            }
            kind::DATA | kind::PRIORITY_DATA if link.state == State::In => {
                let Some(ethernet) = to_chip(frame) else {
                    return Ok(());
                };
                let is_of_keys = air::is_of_keys(frame);
                if link.is_private && !link.has_pairwise && !is_of_keys || is_of_points(&ethernet) {
                    return Ok(());
                }
                let priority = air::priority(frame).unwrap_or_default();
                chip.send(&ethernet, priority)
            }
            _ => Ok(()),
        }
    }

    /// Makes the chip come into the network, with those elements of security.
    fn begin_entry<C: Carrier>(
        &mut self,
        chip: &mut C,
        security: Option<&[u8]>,
    ) -> Result<(), C::Error> {
        let wanted = match security.map(Wanted::read) {
            None => Wanted::default(),
            Some(Some(wanted)) => wanted,
            Some(None) => {
                self.refuse(refusal::KEYS);
                return Ok(());
            }
        };
        if wanted.protection != 0 && !self.can.protects_orders {
            self.refuse(refusal::PROTECTION);
            return Ok(());
        }
        // What it had to say of the previous one is not of this one.
        chip.look()?;
        self.take(chip)?;
        let now = chip.now();
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        (link.is_private, link.has_begun) = (security.is_some(), true);
        link.state = State::Entering(now);
        let order = Entry {
            name: &link.network.name,
            mac: link.network.mac,
            place: self.can.dialect.write(link.network.channel),
        };
        chip.set("wpaie", security.unwrap_or_default())?.ok();
        /// Those of WPA2, before saying which one.
        const ANY: u32 = 0xC0;
        let any = if wanted.methods == 0 { 0 } else { ANY };
        let mut steps = Vec::from([
            ("wpa_auth", any),
            // The open proof, which is also that of WPA2.
            ("auth", 0),
            ("wsec", wanted.ciphers),
        ]);
        if self.can.protects_orders {
            steps.push(("mfp", wanted.protection));
        }
        steps.push(("wpa_auth", wanted.methods));
        let mut is_right = true;
        for (name, value) in steps {
            is_right &= chip.set_number(name, value)?.is_ok();
        }
        // The keys are agreed on by the computer. Some do not even know how to do it.
        chip.set_number("sup_wpa", 0)?.ok();
        is_right = is_right && order_entry(chip, &order, self.can.has_new_join)?;
        if !is_right {
            self.refuse(refusal::UNKNOWN);
        }
        Ok(())
    }

    /// The chip says that it is in.
    fn enter<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const MOST: usize = 512;
        const IS_NUMBER: u16 = 0xC000;
        let sizes = chip.get("assoc_info", &[], MOST)?;
        let size = sizes
            .ok()
            .and_then(|data| word(&data, 4))
            .unwrap_or_default() as usize;
        let mut elements = Vec::new();
        if (1..=MOST).contains(&size) {
            let answer = chip.get("assoc_resp_ies", &[], MOST)?;
            elements = answer.unwrap_or_default();
            elements.truncate(size);
        }
        let now = chip.now();
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        (link.state, link.asked) = (State::In, now);
        let held = core::mem::take(&mut link.held);
        let mut body = Vec::from(link.network.abilities.to_le_bytes());
        body.extend([0; 2]);
        // The chip keeps the number that the network has given it for itself.
        body.extend((IS_NUMBER | 1).to_le_bytes());
        body.extend(elements);
        self.say(kind::ANSWER_IN, &body, false);
        for frame in held {
            self.hear(frame);
        }
        Ok(())
    }

    /// Answers that it cannot come in.
    fn refuse(&mut self, status: u16) {
        let Some(link) = &mut self.link else {
            return;
        };
        link.state = State::Chosen;
        let mut body = Vec::from(link.network.abilities.to_le_bytes());
        body.extend(status.to_le_bytes());
        body.extend([0; 2]);
        self.say(kind::ANSWER_IN, &body, false);
    }

    /// Something that the network would have said.
    fn say(&mut self, kind: u8, body: &[u8], was_protected: bool) {
        let Some(link) = &self.link else {
            return;
        };
        let network = link.network.mac;
        let heard = Heard {
            channel: link.network.channel,
            signal: link.signal,
            was_protected,
        };
        let mut frame = frame::management(kind, self.mac, network, network, body);
        self.count(&mut frame);
        self.reports.push(Report::Frame(frame, heard));
    }

    /// Each one has a number, so that it is not taken for a repetition.
    fn count(&mut self, frame: &mut [u8]) {
        self.order = self.order.wrapping_add(1);
        frame[22..24].copy_from_slice(&(self.order << 4).to_le_bytes());
    }

    /// An Ethernet frame of the network.
    fn hear(&mut self, ethernet: Vec<u8>) {
        /// The first messages of the keys and little more.
        const HELD: usize = 16;
        const LEAST_PROTOCOL: u16 = 0x600;
        let Some(link) = &mut self.link else {
            return;
        };
        match link.state {
            State::Chosen => return,
            State::Entering(_) => {
                if link.held.len() < HELD {
                    link.held.push(ethernet);
                }
                return;
            }
            State::In => {}
        }
        let Some((header, body)) = ethernet.split_first_chunk::<14>() else {
            return;
        };
        let is_for_all = header[0] & 1 != 0;
        if !is_for_all && header[..6] != self.mac || is_of_points(&ethernet) {
            return;
        }
        let mut frame = Vec::with_capacity(ethernet.len() + 18);
        frame.extend([kind::DATA, flag::FROM, 0, 0]);
        frame.extend(&header[..6]);
        frame.extend(link.network.mac);
        frame.extend(&header[6..12]);
        frame.extend([0; 2]);
        let protocol = u16::from_be_bytes([header[12], header[13]]);
        if protocol >= LEAST_PROTOCOL {
            frame.extend([0xAA, 0xAA, 3, 0, 0, 0]);
            frame.extend(&header[12..]);
            frame.extend(body);
        } else {
            // It is a size, and what comes after may be there only to fill.
            frame.extend(&body[..body.len().min(protocol.into())]);
        }
        let has_key = if is_for_all {
            link.has_group
        } else {
            link.has_pairwise
        };
        let heard = Heard {
            channel: link.network.channel,
            signal: link.signal,
            was_protected: has_key,
        };
        self.count(&mut frame);
        self.reports.push(Report::Frame(frame, heard));
    }

    fn install<C: Carrier>(&mut self, chip: &mut C, key: &Key) -> Result<(), C::Error> {
        const AES: u32 = 4;
        const TKIP: u32 = 2;
        let Some(link) = &self.link else {
            return Ok(());
        };
        if link.state != State::In {
            return Ok(());
        }
        let is_pairwise = key.kind == KeyKind::Pairwise;
        let mut data = key.key.to_vec();
        if let Some(signing) = key.signing {
            // First that of what is sent.
            let (network, computers) = signing.split_at(8);
            data.extend(computers);
            data.extend(network);
        }
        // The same number names how it is encrypted and the bit that allows it.
        let cipher = if key.signing.is_some() { TKIP } else { AES };
        let order = Told {
            number: key.number,
            data: &data,
            cipher,
            is_for_all: !is_pairwise,
            sequence: Some(key.sequence),
            mac: if is_pairwise {
                link.network.mac
            } else {
                [0; 6]
            },
        };
        // The last message has to go out without being encrypted with it.
        wait(chip, 950, |chip| !chip.has_keys_to_send())?;
        chip.must_set("wsec_key", &order.write())?;
        if !is_pairwise {
            let ciphers = chip.get_number("wsec", 0)?.map_err(|_| Failure::Refused)?;
            chip.must_set("wsec", &(ciphers | cipher).to_le_bytes())?;
        }
        if let Some(link) = &mut self.link {
            match key.kind {
                KeyKind::Pairwise => link.has_pairwise = true,
                KeyKind::Group => link.has_group = true,
                KeyKind::Management => {}
            }
            if !link.keys.contains(&key.number) {
                link.keys.push(key.number);
            }
        }
        Ok(())
    }

    fn leave<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        if self
            .link
            .as_ref()
            .is_some_and(|link| link.state == State::In)
        {
            // The last thing that has been said has to have gone out.
            wait(chip, 100, |chip| chip.is_idle())?;
        }
        self.disconnect(chip)
    }

    /// Makes the chip forget the network and its keys.
    fn disconnect<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const LEAVING: u16 = 3;
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let has_begun = link.has_begun;
        let keys = core::mem::take(&mut link.keys);
        let reason = if link.reason == 0 {
            LEAVING
        } else {
            link.reason
        };
        let mut order = Vec::from(u32::from(reason).to_le_bytes());
        order.extend(link.network.mac);
        order.extend([0; 2]);
        self.link = None;
        if !has_begun {
            return Ok(());
        }
        // It may already be out.
        chip.change(number::LEAVE, &order)?.ok();
        for number in keys {
            let nothing = Told {
                number,
                data: &[],
                cipher: 0,
                is_for_all: true,
                sequence: None,
                mac: [0; 6],
            };
            chip.set("wsec_key", &nothing.write())?.ok();
        }
        Ok(())
    }
}

/// Looks at what comes until it is so, or until it has been long enough.
fn wait<C: Carrier>(
    chip: &mut C,
    patience: u64,
    is_so: impl Fn(&C) -> bool,
) -> Result<(), C::Error> {
    let begun = chip.now();
    while !is_so(chip) {
        let waited = chip.now().saturating_sub(begun);
        if waited >= patience {
            break;
        }
        if !chip.look()? {
            chip.rest(waited);
        }
    }
    Ok(())
}

/// Gives the chip what is allowed in each country.
fn bring_limits<C: Carrier>(chip: &mut C, limits: &[u8]) -> Result<(), C::Error> {
    const MOST: usize = 1400;
    const VERSION: u16 = 1 << 12;
    const IS_FIRST: u16 = 1 << 1;
    const IS_LAST: u16 = 1 << 2;
    const LIMITS: u16 = 2;
    let last = limits.len().div_ceil(MOST) - 1;
    for (number, part) in limits.chunks(MOST).enumerate() {
        let first = if number == 0 { IS_FIRST } else { 0 };
        let end = if number == last { IS_LAST } else { 0 };
        let mut order = Vec::from((VERSION | first | end).to_le_bytes());
        order.extend(LIMITS.to_le_bytes());
        order.extend((part.len() as u32).to_le_bytes());
        order.extend([0; 4]);
        order.extend(part);
        chip.must_set("clmload", &order)?;
    }
    Ok(())
}

/// Which network it prefers of those with the same name: the one that is heard best, and a little more
/// those of 5 GHz.
fn prefer<C: Carrier>(chip: &mut C) -> Result<(), C::Error> {
    const IN_FIVE: [u8; 4] = [4, 2, 8, 1];
    const BY_SIGNAL: [u8; 4] = [1, 2, 0, 0];
    let both = [IN_FIVE, BY_SIGNAL].concat();
    if chip.set("join_pref", &both)?.is_err() {
        chip.set("join_pref", &BY_SIGNAL)?.ok();
    }
    Ok(())
}

fn search_way<C: Carrier>(chip: &mut C) -> Result<Way, C::Error> {
    let answer = chip.get("scan_ver", &[], 6)?.unwrap_or_default();
    // Some say it in another place.
    let said = [4, 0].map(|at| half(&answer, at).unwrap_or_default());
    let version = said.into_iter().find(|one| *one != 0).unwrap_or(1).into();
    let is_known = Way::KNOWN.contains(&version);
    Ok(Way(if is_known { version } else { 1 }))
}

/// Whether it has to be told of the networks in the new way.
fn has_new_join<C: Carrier>(chip: &mut C) -> Result<bool, C::Error> {
    if let Ok(answer) = chip.get("join_ver", &[], 8)? {
        return match half(&answer, 4).unwrap_or_default() {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(Failure::Model(other.into())),
        };
    }
    let answer = chip.get("wlc_ver", &[], 16)?.unwrap_or_default();
    let version = (half(&answer, 12), half(&answer, 14));
    let (Some(major), Some(minor)) = version else {
        return Ok(false);
    };
    Ok(matches!(
        (major, minor),
        (17.., _) | (16, 1..) | (14, 2 | 4)
    ))
}

fn order_entry<C: Carrier>(chip: &mut C, entry: &Entry, is_new: bool) -> Result<bool, C::Error> {
    if chip.set("join", &entry.long(is_new))?.is_ok() {
        return Ok(true);
    }
    Ok(chip.change(number::NAME, &entry.short())?.is_ok())
}

/// Tells the chip what it has to say of all that happens to it.
fn listen<C: Carrier>(chip: &mut C) -> Result<(), C::Error> {
    const VERSION: u8 = 1;
    const LOOK: u8 = 0;
    const CHANGE: u8 = 3;
    let mask = event::wanted();
    let size = mask.len() as u8;
    let order = |what, most| [&[VERSION, what, size, most][..], &mask].concat();
    let known = [VERSION, LOOK, size, size];
    if chip.get("event_msgs_ext", &known, 4 + mask.len())?.is_ok() {
        return chip.must_set("event_msgs_ext", &order(CHANGE, 0));
    }
    chip.must_set("event_msgs", &mask)
}

/// The Ethernet frame that a frame of data of 802.11 for the network has inside.
fn to_chip(frame: &[u8]) -> Option<Vec<u8>> {
    const PROTOCOL: [u8; 6] = [0xAA, 0xAA, 3, 0, 0, 0];
    let body = frame.get(air::header(frame)?..)?;
    let mut ethernet = Vec::with_capacity(14 + body.len());
    ethernet.extend(&frame[16..22]);
    ethernet.extend(&frame[10..16]);
    match body.strip_prefix(&PROTOCOL) {
        Some(rest) if rest.len() >= 2 => ethernet.extend(rest),
        _ => {
            ethernet.extend(u16::try_from(body.len()).ok()?.to_be_bytes());
            ethernet.extend(body);
        }
    }
    Some(ethernet)
}

/// Whether it is what the access points say among themselves, which some chips make up when they come
/// into a network.
fn is_of_points(ethernet: &[u8]) -> bool {
    const SAID: [u8; 8] = [0, 6, 0, 1, 0xAF, 0x81, 1, 0];
    ethernet.first().is_some_and(|byte| byte & 1 != 0)
        && ethernet
            .get(12..)
            .is_some_and(|rest| rest.starts_with(&SAID))
}
