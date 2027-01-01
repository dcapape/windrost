//! What the chip does with the networks, whatever the way to it: what is prepared when it starts, and the
//! translation between what the system expects of a card and what this one does.

use crate::entry::{self, Can, Entry, Way};
use crate::found::{self, Found};
use crate::orders::{
    Answer, Carrier, Desk, Heard as Came, action, address, attached, half, halves, news, number,
};
use crate::packet::{self, Arrived, what};
use crate::places::{self, Place};
use crate::rows::Rows;
use crate::search::{Dialect, Search};
use crate::{Failure, Result, keys};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::security::Skills;
use wifi::station::{Action, Heard, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::air;

/// What each model is like, which its program does not say.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Traits {
    pub has_long_search: bool,
    /// The largest thing that it can be given to send.
    pub longest: u16,
    /// Its program may lend itself for WPA3.
    pub may_prove: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// It is known which one it is, and nothing has been said to it.
    Chosen,
    /// The chip is coming in, because of the order with that number.
    Entering(u32),
    In,
}

/// What has to wait until the chip finishes the piece of the search that it is doing.
enum Wish {
    /// This message of WPA3 has to go out.
    Prove(Vec<u8>),
    /// To come in, with those elements of security and those others.
    Enter(Vec<u8>, Vec<u8>),
}

struct Link {
    network: Network,
    state: State,
    wish: Option<Wish>,
    way: Way,
    /// Its data are encrypted.
    is_private: bool,
    has_pairwise: bool,
    has_group: bool,
    /// It uses 802.11n, and several frames can go in a row.
    is_fast: bool,
    /// What has arrived before the answer that it is in.
    held: Vec<Came>,
    signal: i8,
    /// When it was last asked how well it is heard.
    asked: u64,
    /// Why it is left, if it has been said to the network.
    reason: u16,
}

/// The piece of a search that the chip is doing.
struct Doing {
    id: u32,
    is_answered: bool,
    /// All that it has found has come.
    is_told: bool,
    /// It may not say that it has found nothing.
    until: u64,
}

/// What the chip has to be told of a network when it is come into.
struct Seen {
    mac: Mac,
    times: [u64; 2],
}

pub(crate) struct Wireless {
    pub mac: Mac,
    traits: Traits,
    can: Can,
    /// Its keys go in the new way.
    has_new_keys: bool,
    dialect: Dialect,
    longest: usize,
    places: Vec<Place>,
    desk: Desk,
    search: Option<Search>,
    doing: Option<Doing>,
    seen: VecDeque<Seen>,
    link: Option<Link>,
    /// The one where the chip still is, or may be, if nobody has told it to leave.
    inside: Option<Mac>,
    rows: Rows,
    reports: Vec<Report>,
    /// The number of the next frame that is given.
    order: u16,
    /// What is going to be sent, and whether it is about keys.
    waiting: VecDeque<(bool, Vec<u8>)>,
    /// Since when the network wants nothing to be sent to it.
    paused: Option<u64>,
    /// The kinds of traffic that cannot be used without permission, from the background to the voice.
    closed: [bool; 4],
    mark: u8,
    /// Until when the chip stays in the channel of the network, for WPA3.
    stays: Option<u64>,
    /// It gives the messages that are not of data.
    gives_orders: bool,
    /// When it was last seen that its program works.
    checked: u64,
}

/// The numbers with which a network says why it does not want somebody.
mod refusal {
    pub const UNKNOWN: u16 = 1;
    pub const WAY: u16 = 13;
    pub const KEYS: u16 = 43;
}

/// How an order about its settings is written.
fn setting(which: u16, value: u16) -> Vec<u8> {
    halves(&[action::SET, which, 2, value])
}

impl Wireless {
    pub fn new(traits: Traits) -> Self {
        Self {
            mac: [0; 6],
            traits,
            can: Can::default(),
            has_new_keys: false,
            dialect: Dialect {
                is_long: traits.has_long_search,
                has_pauses: false,
            },
            longest: traits.longest.into(),
            places: Vec::new(),
            desk: Desk::default(),
            search: None,
            doing: None,
            seen: VecDeque::new(),
            link: None,
            inside: None,
            rows: Rows::default(),
            reports: Vec::new(),
            order: 0,
            waiting: VecDeque::new(),
            paused: None,
            closed: [false; 4],
            mark: 0,
            stays: None,
            gives_orders: false,
            checked: 0,
        }
    }

    /// What it was doing no longer matters. Whoever was waiting for it has to know.
    pub fn forget(&mut self) {
        self.reports.retain(|one| !matches!(one, Report::Frame(..)));
        self.finish_search();
        if self.link.take().is_some() {
            self.reports.push(Report::Lost);
        }
        self.desk.forget();
        (self.doing, self.stays, self.gives_orders) = (None, None, false);
        self.seen.clear();
        self.clean();
    }

    /// What was of the network where it was.
    fn clean(&mut self) {
        self.rows = Rows::default();
        self.waiting.clear();
        (self.paused, self.closed) = (None, [false; 4]);
    }

    /// Prepares the program, in the order that is known to work. With PCI Express it is told first where
    /// the `rings` are. If it was working from before, it may be still in some network.
    pub fn prepare<C: Carrier>(
        &mut self,
        chip: &mut C,
        rings: Option<Vec<u8>>,
        was_working: bool,
    ) -> Result<(), C::Error> {
        const NO_SAVING: u16 = 0xFE;
        const ALL_SAVINGS: u16 = 1 << 4 | 1 << 0;
        const COUNTRY_OF_NETWORK: u16 = 9;
        /// It sends, it receives, with frames of Ethernet, with what is for any group and with the width that
        /// can be used each time.
        const SWITCHES: u32 = 0x0001_0013 | 1 << 8;
        /// 40 MHz, short pauses with both widths, and preambles without the old part.
        const FASTER: u16 = 0x72;
        if let Some(rings) = rings {
            self.desk.must(chip, number::RINGS, rings)?;
        }
        self.desk.must(chip, number::START, Vec::new())?;
        self.find_out(chip)?;
        self.find_longest(chip)?;
        // It is not known whether it begins saving power. If it does not, it may complain.
        let saving = halves(&[NO_SAVING, ALL_SAVINGS]);
        self.desk.ask(chip, number::SAVING, saving)?;
        let list = halves(&[action::READ]);
        let list = self.desk.ask(chip, number::CHANNELS, list)?;
        let list = list.is_right.then_some(&list.body[..]);
        self.places = places::read(list, self.can.has_five);
        if self.places.is_empty() {
            return Err(Failure::Nonsense);
        }
        let several = halves(&[action::SET, 1, 0]);
        self.desk.ask(chip, number::SEVERAL, several)?;
        let switches = SWITCHES.to_le_bytes().to_vec();
        self.desk.must(chip, number::SWITCHES, switches)?;
        let country = setting(COUNTRY_OF_NETWORK, 1);
        self.desk.ask(chip, number::SETTING, country)?;
        if self.can.fast.is_some() {
            let faster = halves(&[action::SET, FASTER, 0, 0]);
            self.desk.ask(chip, number::FASTER, faster)?;
        }
        if let (Some(network), true) = (self.inside.take(), was_working) {
            self.desk.ask(chip, number::LEAVE, leaving(network, 3))?;
        }
        self.inside = None;
        self.checked = chip.now();
        Ok(())
    }

    fn find_out<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const SIZE: usize = 63;
        const VERSION: u16 = 0x1C7;
        const OF_KEYS: u16 = 1;
        const NEW_KEYS: u8 = 2;
        const WITH_PAUSES: u8 = 15;
        const GENERATION: usize = 20;
        let mut who = Vec::from([0; SIZE]);
        who[8..14].fill(0xFF);
        let answer = self.desk.must(chip, number::WHO, who)?;
        self.can = Can::read(&answer).ok_or(Failure::Nonsense)?;
        self.mac = address(&answer, 8).ok_or(Failure::Nonsense)?;
        if self.mac[0] & 1 != 0 || self.mac == [0; 6] {
            return Err(Failure::Nonsense);
        }
        let versions = attached(&answer[SIZE..]).filter(|one| one.0 == VERSION);
        let of_keys = versions
            .filter(|(_, value)| half(value, 0) == Some(OF_KEYS))
            .find_map(|(_, value)| value.get(2).copied());
        self.has_new_keys = of_keys == Some(NEW_KEYS);
        self.dialect = Dialect {
            is_long: self.traits.has_long_search,
            has_pauses: answer[GENERATION] == WITH_PAUSES,
        };
        Ok(())
    }

    /// Comes to an agreement on the largest thing that is sent.
    fn find_longest<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        /// With less, not even the messages about keys would fit.
        const LEAST: u16 = 512;
        let most = self.traits.longest;
        let order = halves(&[action::SET, most, 0, 0]);
        let answer = self.desk.must(chip, number::LONGEST, order)?;
        let size = half(&answer, 2).ok_or(Failure::Nonsense)?;
        if size < LEAST {
            return Err(Failure::Nonsense);
        }
        self.longest = size.min(most).into();
        Ok(())
    }

    /// Only some lend themselves to carry the messages of WPA3, and nobody has seen them do it this way.
    pub fn skills(&self) -> Skills {
        Skills {
            has_proof: self.traits.may_prove && self.has_new_keys,
            doubts_proof: true,
            protects: true,
        }
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let has = |band| self.places.iter().any(|one| one.channel.band == band);
        let bands = [Band::Two, Band::Five]
            .into_iter()
            .filter(|band| has(*band));
        bands.map(|band| (band, self.can.elements(band))).collect()
    }

    /// Everything that has happened.
    pub fn receive<C: Carrier>(&mut self, chip: &mut C) -> Result<Vec<Report>, C::Error> {
        self.desk.pump(chip)?;
        self.take(chip)?;
        self.keep_watch(chip)?;
        self.go_on(chip)?;
        Ok(core::mem::take(&mut self.reports))
    }

    fn take<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 1024;
        for _ in 0..MOST {
            match self.desk.next() {
                None => break,
                Some(one) => self.listen(chip, one),
            }
        }
        Ok(())
    }

    fn listen<C: Carrier>(&mut self, chip: &C, one: Came) {
        match one {
            Came::Answer(answer) => self.answered(chip, &answer),
            Came::News(what, body) => self.listen_to_news(chip, what, body),
            Came::Frame(data) => self.hear(chip, data),
        }
    }

    /// What was waiting for something else to finish, and what is waiting to go out.
    fn go_on<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        self.go_on_searching(chip);
        if self.doing.is_none()
            && let Some(link) = &mut self.link
            && let Some(wish) = link.wish.take()
        {
            match wish {
                Wish::Prove(frame) => self.prove(chip, &frame)?,
                Wish::Enter(security, more) => self.begin_entry(&security, &more),
            }
        }
        self.flush(chip)?;
        self.desk.launch(chip)
    }

    /// What has to be done after some time.
    fn keep_watch<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const SIGNAL: u64 = 5000;
        const CHECK: u64 = 1000;
        /// The network may have forgotten to say that it can go on.
        const PAUSE: u64 = 5000;
        let now = chip.now();
        let is_long = |since: u64, most| now.saturating_sub(since) >= most;
        if is_long(self.checked, CHECK) {
            self.checked = now;
            chip.check()?;
        }
        if self.paused.is_some_and(|since| is_long(since, PAUSE)) {
            self.paused = None;
        }
        let mut given = Vec::new();
        self.rows.release(now, &mut given);
        self.give(given);
        if let Some(link) = &mut self.link
            && link.state == State::In
            && is_long(link.asked, SIGNAL)
        {
            // A chip that has stopped working does not answer this.
            link.asked = now;
            let mut order = halves(&[action::READ, 8, 8]);
            order.resize(32, 0);
            self.desk.later(number::SIGNAL, order);
        }
        Ok(())
    }

    fn answered<C: Carrier>(&mut self, chip: &C, answer: &Answer) {
        let body = &answer.body[..];
        match answer.number {
            number::SEARCH | number::LONG_SEARCH => {
                let is_long = answer.number == number::LONG_SEARCH;
                let Some(doing) = self.doing.as_mut().filter(|one| one.id == answer.id) else {
                    return;
                };
                doing.is_answered = true;
                // It may be busy with something of its own.
                doing.is_told |= !is_long || !answer.is_right;
                if !is_long && answer.is_right {
                    self.found(found::in_answer(body));
                }
            }
            number::ENTER => {
                let state = self.link.as_ref().map(|link| link.state);
                if state == Some(State::Entering(answer.id)) {
                    self.enter(chip, answer);
                }
            }
            number::SIGNAL if answer.is_right => {
                // Of the beacons: the usual one, and the last one.
                let said = [18, 14].map(|at| half(body, at).unwrap_or_default() as i16);
                let signal = said.into_iter().find(|&one| one != 0);
                if let (Some(link), Some(signal)) = (&mut self.link, signal) {
                    link.signal = signal.clamp(-128, 0) as i8;
                }
            }
            number::QUEUES if answer.is_right => self.read_queues(body),
            number::ANSWER_ROW => {
                let mut given = Vec::new();
                self.rows.began(answer.is_right, body, &mut given);
                self.give(given);
            }
            number::ASK_ROW => self.rows.answered(answer.is_right, body),
            _ => {}
        }
    }

    /// Which kinds of traffic can be sent.
    fn read_queues(&mut self, body: &[u8]) {
        const QUEUE: u16 = 0x110;
        for (_, value) in attached(body).filter(|one| one.0 == QUEUE) {
            if let &[class, is_off, _, _, needs, has, ..] = value
                && let Some(closed) = self.closed.get_mut(usize::from(class))
            {
                *closed = is_off != 0 || needs != 0 && has == 0;
            }
        }
    }

    /// The priority that can be used in place of that one.
    fn allowed(&self, priority: u8) -> u8 {
        const CLASSES: [usize; 8] = [1, 0, 0, 1, 2, 2, 3, 3];
        const USUAL: [u8; 4] = [1, 0, 4, 6];
        let own = CLASSES[usize::from(priority & 7)];
        match (0..=own).rev().find(|&one| !self.closed[one]) {
            Some(one) if one != own => USUAL[one],
            // The background never needs permission, whatever it says.
            None => USUAL[0],
            _ => priority & 7,
        }
    }

    fn listen_to_news<C: Carrier>(&mut self, chip: &C, what: u16, body: Vec<u8>) {
        match what {
            news::FOUND => {
                let (all, has_more) = found::in_news(&body);
                if let Some(doing) = &mut self.doing {
                    doing.is_told |= !has_more;
                }
                return self.found(all);
            }
            news::STAY_IS_OVER => {
                self.stays = None;
                return;
            }
            _ => {}
        }
        let Some(link) = &mut self.link else {
            return;
        };
        let network = link.network.mac;
        if let State::Entering(_) = link.state {
            /// The first ones and little more.
            const HELD: usize = 16;
            if matches!(what, news::QUEUES | news::ROW_BEGINS) && link.held.len() < HELD {
                link.held.push(Came::News(what, body));
            }
            return;
        }
        if link.state != State::In {
            return;
        }
        let mut given = Vec::new();
        match what {
            news::LOST => {
                self.reports.push(Report::Lost);
                self.is_out();
            }
            news::PUT_OUT | news::LEFT => {
                // The chip only believes those that it has to, so it is given as if it were protected.
                let reason = half(&body, 0).unwrap_or_default().to_le_bytes();
                self.say(kind::PUT_OUT, &reason, true);
                self.is_out();
            }
            // Whoever wants to be in it finds it wherever it goes.
            news::NETWORK_MOVES => {
                self.reports.push(Report::Lost);
                self.disconnect();
            }
            news::QUEUES if !self.desk.is_full() => {
                self.desk.later(number::QUEUES, [0; 92].into());
            }
            news::ROW_BEGINS if !self.desk.is_full() => {
                if let Some(answer) = self.rows.begin(&body, network, &mut given) {
                    self.desk.later(number::ANSWER_ROW, answer);
                }
            }
            news::ROW_ENDS => self.rows.ended(&body, network, &mut given),
            news::ROW_IS_IDLE if !self.desk.is_full() => {
                if let Some(order) = self.rows.is_idle(&body, network, &mut given) {
                    self.desk.later(number::END_ROW, order);
                }
            }
            news::PAUSE => {
                const PAUSE: u16 = 0x194;
                let own = attached(&body).filter(|one| one.0 == PAUSE);
                for (_, value) in own.filter(|one| one.1.starts_with(&network)) {
                    let is_paused = value.get(6).is_some_and(|&byte| byte != 0);
                    self.paused = is_paused.then(|| chip.now());
                }
            }
            news::NEVER_COME => {
                const THOSE: u16 = 0x199;
                for (_, value) in attached(&body).filter(|one| one.0 == THOSE) {
                    self.rows.never_come(value, network, chip.now(), &mut given);
                }
            }
            _ => {}
        }
        self.give(given);
    }

    /// The chip is already out of the network.
    fn is_out(&mut self) {
        (self.link, self.inside) = (None, None);
        self.clean();
    }

    fn found(&mut self, all: Vec<Found>) {
        /// More networks than there can be around, and than what is told at once.
        const MOST: usize = 256;
        const REPORTS: usize = 2048;
        for one in all {
            self.seen.retain(|seen| seen.mac != one.mac);
            if self.seen.len() >= MOST {
                self.seen.pop_front();
            }
            self.seen.push_back(Seen {
                mac: one.mac,
                times: [one.time, one.stamp],
            });
            let Some(search) = &mut self.search else {
                continue;
            };
            if one.is_hidden() && !search.hidden.contains(&one.channel) {
                search.hidden.push(one.channel);
            }
            if self.reports.len() < REPORTS {
                let heard = Heard {
                    channel: one.channel,
                    signal: one.signal,
                    was_protected: false,
                };
                self.reports.push(Report::Frame(one.beacon(), heard));
            }
        }
    }

    fn begin_search<C: Carrier>(&mut self, chip: &C, name: &[u8]) {
        if self.search.is_some() {
            return;
        }
        // Coming into a network it cannot go to other channels, nor until it has the keys.
        let is_ready = |link: &Link| link.state == State::In && link.is_open();
        if self.link.as_ref().is_some_and(|link| !is_ready(link)) {
            self.reports.push(Report::Scanned);
            return;
        }
        self.search = Some(Search::new(name, &self.places, self.link.is_some()));
        self.go_on_searching(chip);
    }

    /// Does the next piece of the search, if the previous one has finished.
    fn go_on_searching<C: Carrier>(&mut self, chip: &C) {
        /// Besides what it takes in the channels.
        const MARGIN: u64 = 500;
        let now = chip.now();
        let is_over = |one: &mut Doing| one.is_answered && (one.is_told || now >= one.until);
        self.doing.take_if(is_over);
        let Some(search) = self.search.as_mut().filter(|_| self.doing.is_none()) else {
            return;
        };
        let is_in = self.link.is_some();
        let Some(next) = search.next(&self.places, is_in) else {
            return self.finish_search();
        };
        let dialect = Dialect {
            has_pauses: self.dialect.has_pauses && is_in,
            ..self.dialect
        };
        let number = match dialect.is_long {
            true => number::LONG_SEARCH,
            false => number::SEARCH,
        };
        self.doing = Some(Doing {
            id: self.desk.later(number, next.write(dialect)),
            is_answered: false,
            is_told: false,
            until: now + next.length() + MARGIN,
        });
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
                // The piece that it is doing cannot be stopped, but no more are done.
                self.finish_search();
                self.flush(chip)?;
                self.disconnect();
                self.link = Some(Link {
                    network: network.clone(),
                    state: State::Chosen,
                    wish: None,
                    way: Way::Open,
                    is_private: false,
                    has_pairwise: false,
                    has_group: false,
                    is_fast: false,
                    held: Vec::new(),
                    signal: network.signal,
                    asked: 0,
                    reason: 0,
                });
            }
            Action::Send { frame, .. } => self.send(frame),
            // The chip already knows everything that it says.
            Action::Enter { .. } => {}
            Action::Install(key) => self.install(chip, key)?,
            Action::Leave => {
                self.flush(chip)?;
                self.disconnect();
            }
        }
        self.go_on(chip)
    }

    /// What the computer wants to say to the network. What is not data is not sent, except the messages of
    /// WPA3: the chip says it on its own.
    fn send(&mut self, frame: &[u8]) {
        const HEADER: usize = 24;
        let has_proof = self.skills().has_proof;
        let Some(link) = &mut self.link else {
            return;
        };
        let Some(body) = frame.get(HEADER..) else {
            return;
        };
        match frame[0] {
            kind::PROVE => {
                const PROOF: u16 = 3;
                let numbers = [half(body, 0), half(body, 2)].map(Option::unwrap_or_default);
                if numbers[0] == PROOF && has_proof {
                    if link.state == State::Chosen {
                        link.wish = Some(Wish::Prove(frame.to_vec()));
                    }
                    return;
                }
                // The open one proves nothing, and the chip does it when it comes in.
                let status = if numbers == [0, 1] { 0 } else { refusal::WAY };
                self.answer_proof(numbers, status);
            }
            // While it is coming in, it is asked for again.
            kind::ASK_IN if link.state == State::Chosen => {
                let elements = body.get(4..).unwrap_or(&[]);
                let find = |kind| element::find(elements, kind).map_or(&[][..], |one| one.whole);
                let security = find(piece::SECURITY).to_vec();
                let more = find(piece::MORE_SECURITY).to_vec();
                link.wish = Some(Wish::Enter(security, more));
            }
            kind::PUT_OUT | kind::LEAVE => link.reason = half(body, 0).unwrap_or_default(),
            kind::DATA | kind::PRIORITY_DATA if link.state == State::In => {
                self.send_data(frame);
            }
            _ => {}
        }
    }

    fn send_data(&mut self, frame: &[u8]) {
        /// Those of a while: the rest are lost, as in any other queue that is full. Those of the keys have
        /// their own room, because without them the network puts the computer out.
        const MOST: usize = 256;
        const MOST_OF_KEYS: usize = 16;
        const HEADER: usize = 20;
        let Some(link) = &self.link else {
            return;
        };
        let Some(ethernet) = packet::to_ethernet(frame) else {
            return;
        };
        let is_of_keys = air::is_of_keys(frame);
        let does_not_fit = HEADER + ethernet.len() > self.longest;
        let others = self.waiting.iter().take_while(|one| one.0).count();
        let is_full = match is_of_keys {
            true => others >= MOST_OF_KEYS,
            false => self.waiting.len() - others >= MOST,
        };
        if !link.is_open() && !is_of_keys || does_not_fit || is_full {
            return;
        }
        let (network, is_fast) = (link.network.mac, link.is_fast);
        let priority = self.allowed(air::priority(frame).unwrap_or_default());
        if is_of_keys {
            // Those with a mark are said to have gone out: the key that they bring is not put before.
            self.mark = self.mark % 15 + 1;
            if let Some(one) = packet::ethernet(&ethernet, priority, self.mark) {
                self.waiting.insert(others, (true, one));
            }
            return;
        }
        if is_fast
            && !self.desk.is_full()
            && let Some(order) = self.rows.sends(priority, network)
        {
            self.desk.later(number::ASK_ROW, order);
        }
        let one = packet::ethernet(&ethernet, priority, 0);
        self.waiting.extend(one.map(|one| (false, one)));
    }

    /// Gives the chip what is waiting, while it has room.
    fn flush<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const MARK: usize = 17;
        while let Some((is_of_keys, one)) = self.waiting.front() {
            if self.paused.is_some() && !is_of_keys || !chip.send(one)? {
                break;
            }
            if *is_of_keys {
                self.desk.marked = Some((one[MARK], chip.now()));
            }
            self.waiting.pop_front();
        }
        Ok(())
    }

    fn answer_proof(&mut self, numbers: [u16; 2], status: u16) {
        let step = numbers[1] + u16::from(status == 0);
        self.say(kind::PROVE, &halves(&[numbers[0], step, status]), false);
    }

    /// Makes a message of WPA3 go out, in the channel of the network.
    fn prove<C: Carrier>(&mut self, chip: &mut C, frame: &[u8]) -> Result<(), C::Error> {
        const STAY: u16 = 1;
        const TIME: u16 = 2400;
        /// The proof, that they leave, and that they put it out.
        const THOSE: u16 = 1 << 10 | 1 << 11 | 1 << 12;
        let Some(link) = &self.link else {
            return Ok(());
        };
        let channel = link.network.channel;
        if !self.gives_orders {
            let order = halves(&[action::SET, THOSE, 0]);
            self.gives_orders = self.desk.ask(chip, number::GIVE_FRAMES, order)?.is_right;
        }
        if self.stays.is_none_or(|until| chip.now() >= until) {
            let band = u8::from(channel.band == Band::Five);
            let mut order = halves(&[STAY, 0]);
            order.extend([band, channel.number]);
            order.extend(u32::from(TIME).to_le_bytes());
            let answer = self.desk.ask(chip, number::STAY, order)?;
            let is_there = answer.is_right && answer.body.get(2) == Some(&0);
            self.stays = is_there.then(|| chip.now() + u64::from(TIME));
        }
        match packet::order(frame) {
            Some(one) if self.gives_orders && self.stays.is_some() => {
                self.waiting.push_back((false, one));
            }
            _ => {
                // It does not lend itself.
                let numbers = [half(frame, 24), half(frame, 26)].map(Option::unwrap_or_default);
                self.answer_proof(numbers, refusal::WAY);
            }
        }
        Ok(())
    }

    fn stop_staying(&mut self) {
        const STOP: u16 = 4;
        if self.stays.take().is_some() {
            self.desk.later(number::STAY, halves(&[STOP, 0, 0, 0, 0]));
        }
    }

    /// Makes the chip come into the network, with those elements of security.
    fn begin_entry(&mut self, security: &[u8], more_security: &[u8]) {
        const HAS_RULES: u16 = 10;
        let has_proof = self.skills().has_proof;
        self.stop_staying();
        let Some(link) = &self.link else {
            return;
        };
        let way = match security {
            [] => Some(Way::Open),
            _ => entry::way(security).filter(|&way| way == Way::Open || has_proof),
        };
        let Some(way) = way else {
            return self.refuse(refusal::KEYS);
        };
        let network = &link.network;
        let place = self
            .places
            .iter()
            .find(|one| one.channel == network.channel);
        let Some(&place) = place else {
            return self.refuse(refusal::UNKNOWN);
        };
        let seen = self.seen.iter().find(|one| one.mac == network.mac);
        let entry = Entry {
            network,
            place,
            places: &self.places,
            can: self.can,
            way,
            security,
            more_security,
            times: seen.map_or([0; 2], |one| one.times),
        };
        if entry.is_moving() {
            return self.refuse(refusal::UNKNOWN);
        }
        let (mac, is_fast) = (network.mac, entry.is_fast());
        if way == Way::Open && self.gives_orders {
            let nothing = halves(&[action::SET, 0, 0]);
            self.desk.later(number::GIVE_FRAMES, nothing);
            self.gives_orders = false;
        }
        let rules = setting(HAS_RULES, entry.has_rules().into());
        self.desk.later(number::SETTING, rules);
        let id = self.desk.later(number::ENTER, entry.write());
        self.inside = Some(mac);
        if let Some(link) = &mut self.link {
            (link.state, link.way) = (State::Entering(id), way);
            (link.is_private, link.is_fast) = (!security.is_empty(), is_fast);
        }
    }

    /// The chip says how coming in has gone.
    fn enter<C: Carrier>(&mut self, chip: &C, answer: &Answer) {
        /// What the first number is when it is not of the network.
        const ITS_OWN: [u16; 4] = [0xFFFF, 0xFFFE, 0xFFFC, 0xFFFB];
        const WAS_REFUSED: u16 = 0xFFFD;
        const HEADER: usize = 24;
        let Some(link) = &mut self.link else {
            return;
        };
        let mut body = &answer.body[..];
        // It may come as it was in the air.
        if link.way == Way::Proof && address(body, 16) == Some(link.network.mac) {
            body = &body[HEADER.min(body.len())..];
        }
        let (Some(first), Some(status), Some(_)) = (half(body, 0), half(body, 2), half(body, 4))
        else {
            return self.refuse(refusal::UNKNOWN);
        };
        if !answer.is_right || status != 0 {
            let is_said = status != 0 && !ITS_OWN.contains(&first);
            return self.refuse(if is_said { status } else { refusal::UNKNOWN });
        }
        if ITS_OWN.contains(&first) || first == WAS_REFUSED {
            return self.refuse(refusal::UNKNOWN);
        }
        (link.state, link.asked) = (State::In, chip.now());
        let held = core::mem::take(&mut link.held);
        let body = body.to_vec();
        self.clean();
        self.say(kind::ANSWER_IN, &body, false);
        for one in held {
            self.listen(chip, one);
        }
    }

    /// Answers that it cannot come in.
    fn refuse(&mut self, status: u16) {
        self.inside = None;
        let Some(link) = &mut self.link else {
            return;
        };
        link.state = State::Chosen;
        link.held.clear();
        let body = halves(&[link.network.abilities, status, 0]);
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

    /// Something that comes from the air.
    fn hear<C: Carrier>(&mut self, chip: &C, data: Vec<u8>) {
        /// The first messages of the keys and little more.
        const HELD: usize = 16;
        let Some(link) = &mut self.link else {
            return;
        };
        let Some(arrived) = Arrived::read(&data) else {
            return;
        };
        if arrived.what == what::ORDER {
            return self.hear_order(&arrived);
        }
        match link.state {
            State::Chosen => {}
            State::Entering(_) => {
                if link.held.len() < HELD {
                    link.held.push(Came::Frame(data));
                }
            }
            State::In => {
                let (now, mut given) = (chip.now(), Vec::new());
                match arrived.what {
                    what::SKIP => {
                        self.rows
                            .skip(arrived.priority, arrived.number, now, &mut given);
                    }
                    _ => self.rows.take(arrived, now, &mut given),
                }
                self.give(given);
            }
        }
    }

    /// One that is not of data, which only come if they have been asked for because of WPA3.
    fn hear_order(&mut self, arrived: &Arrived) {
        let (Some(link), Some(mut frame)) = (&self.link, arrived.order()) else {
            return;
        };
        let network = link.network.mac;
        let is_for_all = frame[4] & 1 != 0;
        let is_ours = frame[10..16] == network && (is_for_all || frame[4..10] == self.mac);
        let is_wanted = match frame[0] {
            kind::PROVE => link.state == State::Chosen,
            kind::PUT_OUT | kind::LEAVE => link.state == State::In,
            _ => false,
        };
        if !self.gives_orders || !is_ours || !is_wanted {
            return;
        }
        let heard = Heard {
            channel: link.network.channel,
            signal: arrived.signal,
            was_protected: frame[1] & flag::PROTECTED != 0,
        };
        self.count(&mut frame);
        self.reports.push(Report::Frame(frame, heard));
    }

    /// What is already in order goes to the system, as if it came from the air.
    fn give(&mut self, given: Vec<Arrived>) {
        /// Those that nobody takes are lost.
        const MOST: usize = 2048;
        for one in given {
            let Some(link) = &self.link else {
                return;
            };
            let (network, channel) = (link.network.mac, link.network.channel);
            let (own, keys) = (self.mac, [link.has_pairwise, link.has_group]);
            let signal = if one.signal == 0 {
                link.signal
            } else {
                one.signal
            };
            let mut frames = Vec::new();
            one.frames(|to, from, body| {
                let is_for_all = to[0] & 1 != 0;
                if is_for_all || to == own {
                    let heard = Heard {
                        channel,
                        signal,
                        was_protected: keys[usize::from(is_for_all)],
                    };
                    frames.push((packet::from_network(network, to, from, body), heard));
                }
            });
            for (mut frame, heard) in frames {
                if self.reports.len() < MOST {
                    self.count(&mut frame);
                    self.reports.push(Report::Frame(frame, heard));
                }
            }
        }
    }

    fn install<C: Carrier>(&mut self, chip: &mut C, key: &Key) -> Result<(), C::Error> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        if link.state != State::In {
            return Ok(());
        }
        let (network, way) = (link.network.mac, link.way);
        let is_first = !link.has_group;
        self.wait_for_keys(chip)?;
        let order = match self.has_new_keys {
            true => keys::new(key, network, is_first),
            false => keys::old(key),
        };
        self.desk.must(chip, number::KEY, order)?;
        if key.kind == KeyKind::Management && self.has_new_keys && way == Way::Open {
            let choice = keys::choose(key.number);
            self.desk.ask(chip, number::KEY, choice)?;
        }
        if let Some(link) = &mut self.link {
            match key.kind {
                KeyKind::Pairwise => link.has_pairwise = true,
                KeyKind::Group => link.has_group = true,
                KeyKind::Management => {}
            }
        }
        Ok(())
    }

    /// The last message about keys has to go out without being encrypted with the one that is going to be
    /// put. The chip says when it does, but it is not waited for forever.
    fn wait_for_keys<C: Carrier>(&mut self, chip: &mut C) -> Result<(), C::Error> {
        const PATIENCE: u64 = 500;
        let begun = chip.now();
        loop {
            self.flush(chip)?;
            let has_to_go = self.waiting.front().is_some_and(|one| one.0);
            if !has_to_go && self.desk.marked.is_none() {
                break;
            }
            let waited = chip.now().saturating_sub(begun);
            if waited >= PATIENCE {
                self.desk.marked = None;
                break;
            }
            if !self.desk.pump(chip)? {
                chip.rest(waited);
            }
        }
        Ok(())
    }

    /// Makes the chip forget the network and its keys.
    fn disconnect(&mut self) {
        const LEAVING: u16 = 3;
        self.stop_staying();
        let reason = self.link.take().map_or(0, |link| link.reason);
        let reason = if reason == 0 { LEAVING } else { reason };
        // It may still be coming in: then it does this afterwards.
        if let Some(network) = self.inside.take() {
            self.desk.later(number::LEAVE, leaving(network, reason));
        }
        self.clean();
    }

    /// Leaves the network and stops what the program does. If it is no longer there, it is already stopped.
    pub fn stop<C: Carrier>(&mut self, chip: &mut C) {
        self.disconnect();
        let _ = self.desk.ask(chip, number::STOP, Vec::new());
    }
}

impl Link {
    /// Anything can be sent to it.
    fn is_open(&self) -> bool {
        !self.is_private || self.has_pairwise && self.has_group
    }
}

fn leaving(network: Mac, reason: u16) -> Vec<u8> {
    let mut order = Vec::from(network);
    order.extend(reason.to_le_bytes());
    order
}
