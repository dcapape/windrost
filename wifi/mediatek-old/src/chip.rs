//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Manner, Outcome, Row, speed, version};
use crate::fuse::{Fuse, Hears};
use crate::link::Link;
use crate::mac::{Manners, NETWORK, NOBODY, register};
use crate::radio::Watch;
use crate::rates::{IS_OURS, Rates, Waiting};
use crate::start::Step;
use crate::x0::Single;
use crate::{Model, Result};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac};
use wifi_card::air::{Received, channels, header, is_data, is_of_keys, priority};
use wifi_card::group::{self, Order as Group};
use wifi_card::network::{self, Faster, ability};
use wifi_card::wide::{self, Own, Place, Used, Width};
use wifi_card::{Due, State, ccmp, tkip};

/// A search in progress. This computer goes from channel to channel on its own.
struct Search {
    name: Vec<u8>,
    /// How many channels it has already been in.
    done: usize,
    /// Until when it stays where it is.
    until: u64,
    is_away: bool,
    /// How many it has been in since it was last with its network.
    since_home: u32,
    /// Where it is, somebody has already been asked.
    has_asked: bool,
    /// And a network has been heard there.
    hears_network: bool,
}

/// The chip does not know any key: everything is encrypted and decrypted here.
#[derive(Default)]
struct Keys {
    pairwise: Option<([u8; 16], u8)>,
    /// How many frames have been encrypted with it.
    used: u64,
    /// Those for everyone, each one with its number.
    group: [Option<[u8; 16]>; 4],
    /// And those of TKIP, with what signs them.
    old: [Option<([u8; 16], [u8; 8])>; 4],
}

/// How it speaks with its network.
struct Spoken {
    rates: Rates,
    has_short_start: bool,
    /// How much time the network needs between two of a row.
    pause: u8,
    row: Option<Row>,
}

pub struct Chip<L> {
    pub(crate) link: L,
    pub(crate) step: Step,
    /// Its number, and which one of its versions it is.
    pub(crate) chip: u16,
    pub(crate) version: u16,
    pub(crate) mac: Mac,
    pub(crate) fuse: Fuse,
    /// Of the last order that was given to its program.
    pub(crate) turn: u8,
    /// What is only measured once has already been measured.
    pub(crate) was_tuned: bool,
    /// Where the radio is, and how what is heard there is amplified.
    pub(crate) place: Option<Place>,
    pub(crate) hears: Hears,
    /// It is not there only to look.
    pub(crate) is_adjusted: bool,
    pub(crate) watch: Watch,
    /// What the ones with a single antenna have measured.
    pub(crate) single: Single,
    /// Where its network is, with how wide it is.
    home: Option<Place>,
    state: State,
    search: Option<Search>,
    keys: Keys,
    spoken: Option<Spoken>,
    waiting: Waiting,
    /// The number of the next frame of each priority, and of those without it.
    numbers: [u16; 17],
    /// How strongly the last thing was heard.
    signal: i8,
}

const NOT_HEARD: i8 = -100;
/// Where the number of the frames that do not have a priority is.
const WITHOUT: usize = 16;

impl<L: Link> Chip<L> {
    pub fn new(link: L) -> Self {
        Self {
            link,
            step: Step::Identify,
            chip: 0,
            version: 0,
            mac: [0; 6],
            fuse: Fuse::EMPTY,
            turn: 0,
            was_tuned: false,
            place: None,
            hears: Hears::default(),
            is_adjusted: false,
            watch: Watch::default(),
            single: Single::default(),
            home: None,
            state: State::with_groups(),
            search: None,
            keys: Keys::default(),
            spoken: None,
            waiting: Waiting::default(),
            numbers: [0; 17],
            signal: NOT_HEARD,
        }
    }

    pub fn mac(&self) -> Mac {
        self.mac
    }

    /// The elements that say what it can do, in each band that it has.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let bands = [Band::Two, Band::Five].into_iter();
        let bands = bands.filter(|&band| self.has(band));
        bands
            .map(|band| (band, self.own(band).elements()))
            .collect()
    }

    pub(crate) fn is_7612(&self) -> bool {
        self.chip == 0x7612
    }

    /// Whether it is of those with a single antenna.
    pub(crate) fn is_single(&self) -> bool {
        self.model() == Some(Model::Mt76x0)
    }

    fn antennas(&self) -> u8 {
        if self.is_single() { 1 } else { 2 }
    }

    pub(crate) fn has(&self, band: Band) -> bool {
        /// It only has one of them, whatever is written in it.
        const ONLY_TWO: u16 = 0x7630;
        self.fuse.has(band) && (self.chip != ONLY_TWO || band == Band::Two)
    }

    /// What it can do beyond 802.11g.
    fn own(&self, band: Band) -> Own {
        /// The one that does not know 802.11ac.
        const WITHOUT_AC: (u16, u16) = (0x7632, 0x44);
        const PAUSES: u8 = 0b111 << 2;
        // It hears the good correction of errors from the third version on.
        let has_correction = !self.is_single() && self.version >= version::THIRD;
        let mut faster = Faster::own(self.antennas(), has_correction);
        // 4 µs between two of a row.
        faster.limits = faster.limits & !PAUSES | 5 << 2;
        let mut own = Own::new(band, faster, has_correction, true);
        if (self.chip, self.version) == WITHOUT_AC {
            own.fastest = None;
            own.width = own.width.min(Width::Forty);
        }
        own
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.state.forget();
        (self.search, self.spoken) = (None, None);
        (self.place, self.home, self.is_adjusted) = (None, None, false);
        self.watch = Watch::default();
        self.waiting = Waiting::default();
        self.keys = Keys::default();
    }

    pub(crate) fn is_in(&self) -> bool {
        self.state.joined().is_some_and(|joined| joined.is_in)
    }

    pub(crate) fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    /// Reads what has arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool, L::Error> {
        let Some(packet) = self.link.receive()? else {
            return Ok(false);
        };
        if let Some(arrival) = air::read(&packet, &self.hears) {
            self.hear(arrival.frame, arrival.signal);
        }
        Ok(true)
    }

    fn hear(&mut self, mut frame: Vec<u8>, signal: Option<i8>) {
        const IS_CONTROL: u8 = 0x04;
        let now = self.link.now();
        if let Some((from, priority, first)) = group::read_skip(&frame) {
            self.state.skip(from, priority, first, now);
            return;
        }
        let (Some(place), Some(_)) = (self.place, header(&frame)) else {
            return;
        };
        let channel = place.channel;
        if frame[0] & 0x0C == IS_CONTROL {
            return;
        }
        self.signal = signal.unwrap_or(self.signal);
        let was_protected = frame[1] & flag::PROTECTED != 0;
        let (mut key, mut number) = (0, None);
        if was_protected {
            let Some(opened) = self.open_frame(&mut frame) else {
                return;
            };
            (key, number) = (opened.0, Some(opened.1));
        }
        let from_network = |one: &wifi_card::Joined| one.network.mac == frame[10..16];
        if let Some(signal) = signal
            && self.state.joined().is_some_and(from_network)
        {
            self.watch.hear(signal);
        }
        let received = Received {
            frame,
            channel,
            signal: self.signal,
            was_protected,
            key,
            number,
            is_next: false,
        };
        if let Some(search) = &mut self.search
            && search.is_away
            && !search.name.is_empty()
            && says_channel(&received.frame, channel)
        {
            search.hears_network = true;
        }
        self.state.hear(received, now);
    }

    /// Takes away the encryption. Returns with which key it came, and its number.
    fn open_frame(&self, frame: &mut Vec<u8>) -> Option<(u8, u64)> {
        let size = header(frame)?;
        let start: [u8; 8] = *frame.get(size..)?.first_chunk()?;
        let key = start[3] >> 6;
        let which = usize::from(key);
        let is_for_many = frame[4] & 1 != 0;
        if !is_for_many {
            let (own, _) = self.keys.pairwise.as_ref()?;
            return Some((key, ccmp::open(own, frame)?));
        }
        if !is_data(frame) {
            // Those are signed, not encrypted.
            return None;
        }
        if let Some((own, signing)) = &self.keys.old[which] {
            return Some((key, tkip::open(own, signing, frame)?));
        }
        let own = self.keys.group[which].as_ref()?;
        Some((key, ccmp::open(own, frame)?))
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
        self.ask_what_became()?;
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
        if self.search.is_some() {
            self.go_on_searching()?;
        }
        self.look_after()?;
        Ok(self.state.take())
    }

    /// What became of what was sent, to choose the speed of what comes next.
    fn ask_what_became(&mut self) -> Result<(), L::Error> {
        const MOST: usize = 32;
        const ASKS_EACH: u64 = 10;
        let now = self.link.now();
        let is_soon = now.saturating_sub(self.waiting.asked) < ASKS_EACH;
        if self.waiting.count() == 0 || is_soon {
            return Ok(());
        }
        self.waiting.asked = now;
        for _ in 0..MOST {
            // This one belongs to what the other one is going to say, and it is lost with it.
            let more = self.link.read(register::SENT_MORE)?;
            let Some(outcome) = Outcome::read(self.link.read(register::SENT)?, more) else {
                break;
            };
            // Of the others it does not have to say anything.
            if outcome.tag & IS_OURS == 0 {
                continue;
            }
            if let Some(first) = self.waiting.find(&outcome)
                && let Some(spoken) = &mut self.spoken
            {
                spoken.rates.learn(first, outcome.speed, outcome.is_sent, 1);
            }
        }
        self.waiting.forget_old(now);
        if let Some(spoken) = &mut self.spoken {
            spoken.rates.look(now);
        }
        Ok(())
    }

    /// What the network says of the frames that go in a row. When they come, the chip answers them if it
    /// has been told to; when they go, it is told with each one.
    fn arrange(&mut self, order: Group) -> Result<(), L::Error> {
        let size = match order {
            Group::Begin(begin) => {
                let Some((frame, is_protected)) = self.state.begin(&begin, self.mac) else {
                    return Ok(());
                };
                self.set_row(begin.priority, true)?;
                return self.send_now(&frame, is_protected);
            }
            Group::End(priority) => return self.set_row(priority, false),
            Group::Accept { size, .. } => Some(size),
            Group::Refuse(_) => None,
        };
        if let Some(spoken) = &mut self.spoken {
            let pause = spoken.pause;
            spoken.row = size.map(|size| Row { size, pause });
        }
        for (frame, is_protected) in self.state.go_on(size.is_some()) {
            self.send_now(&frame, is_protected)?;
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
                elements,
                has_priorities,
                ..
            } => self.enter(elements, *has_priorities),
            Action::Install(key) => {
                self.install(key);
                Ok(())
            }
            Action::Leave => {
                // The last thing that has been said to the network has to have gone out.
                self.link.sleep(20);
                self.leave()
            }
        }
    }

    /// Goes to a channel. Meanwhile it does not hear.
    pub(crate) fn go(&mut self, place: Place, is_search: bool) -> Result<(), L::Error> {
        self.hold()?;
        self.place = None;
        if self.is_single() {
            self.tune_single(place, is_search)?;
        } else {
            self.tune(place, is_search)?;
            self.finish_tuning()?;
        }
        self.go_on()?;
        (self.place, self.is_adjusted) = (Some(place), !is_search);
        Ok(())
    }

    /// The next channel where it has to look.
    fn next_channel(&self, done: usize) -> Option<Channel> {
        let all = channels(self.has(Band::Five));
        all.filter(|channel| self.has(channel.band)).nth(done)
    }

    fn search(&mut self, name: &[u8]) -> Result<(), L::Error> {
        if !self.state.can_search() {
            return Ok(());
        }
        let now = self.link.now();
        self.search = Some(Search {
            name: name.get(..name.len().min(32)).unwrap_or(&[]).into(),
            done: 0,
            until: now,
            is_away: false,
            since_home: 0,
            has_asked: false,
            hears_network: false,
        });
        self.state.search(now);
        self.go_on_searching()
    }

    /// Goes to the next channel if it has already been long enough in this one.
    fn go_on_searching(&mut self) -> Result<(), L::Error> {
        /// How many channels it goes to before it goes back to its network.
        const AWAY: u32 = 2;
        const AT_HOME: u64 = 100;
        /// Where it asks, they answer at once; in the others it has to wait for the beacons, which
        /// come ten times each second.
        const ASKING: u64 = 60;
        const LISTENING: u64 = 115;
        self.ask_by_name()?;
        let now = self.link.now();
        let Some(search) = self.search.as_ref().filter(|search| now >= search.until) else {
            return Ok(());
        };
        let next = self.next_channel(search.done);
        if next.is_some() && self.is_in() && search.since_home >= AWAY {
            self.come_home()?;
            let now = self.link.now();
            if let Some(search) = &mut self.search {
                (search.until, search.since_home) = (now + AT_HOME, 0);
            }
            return Ok(());
        }
        let Some(channel) = next else {
            return self.stop_search();
        };
        if self.is_in() && !search.is_away {
            // The network keeps what is for this computer.
            self.say_awake(false)?;
        }
        if let Some(search) = &mut self.search {
            search.is_away = true;
        }
        self.go(Place::narrow(channel), true)?;
        // In some countries nobody can speak in the last ones, or not before hearing a network.
        const LAST: u8 = 11;
        let asks = channel.band == Band::Two && channel.number <= LAST;
        if asks {
            self.ask_who_is_there(channel)?;
        }
        let now = self.link.now();
        if let Some(search) = &mut self.search {
            search.done += 1;
            search.since_home += 1;
            (search.has_asked, search.hears_network) = (asks, false);
            search.until = now + if asks { ASKING } else { LISTENING };
        }
        Ok(())
    }

    /// Where nobody can speak before hearing a network, once one has been heard it is asked for the
    /// one that does not say its name.
    fn ask_by_name(&mut self) -> Result<(), L::Error> {
        const ASKING: u64 = 60;
        let now = self.link.now();
        let Some(search) = &mut self.search else {
            return Ok(());
        };
        if search.has_asked || !search.hears_network {
            return Ok(());
        }
        search.has_asked = true;
        search.until = search.until.max(now + ASKING);
        match self.place {
            Some(place) => self.ask_who_is_there(place.channel),
            None => Ok(()),
        }
    }

    fn ask_who_is_there(&mut self, channel: Channel) -> Result<(), L::Error> {
        let mut body = Vec::new();
        let name = self.search.as_ref().map_or(&[][..], |search| &search.name);
        element::write(&mut body, piece::NAME, name);
        element::write_rates(&mut body, rates(channel.band));
        body.extend(self.own(channel.band).elements());
        let asks = frame::management(kind::PROBE, EVERYONE, self.mac, EVERYONE, &body);
        self.put_out(&asks, channel.band, false)
    }

    /// Goes back to the channel of its network, if it was in another one.
    fn come_home(&mut self) -> Result<(), L::Error> {
        let is_away = self.search.as_mut().map(|search| &mut search.is_away);
        if !is_away.is_some_and(core::mem::take) {
            return Ok(());
        }
        let Some(home) = self.home else {
            return Ok(());
        };
        self.go(home, false)?;
        if self.is_in() {
            self.say_awake(true)?;
        }
        Ok(())
    }

    /// Tells the network whether it can send what it keeps for this computer.
    fn say_awake(&mut self, is_awake: bool) -> Result<(), L::Error> {
        const SLEEPS: u8 = 1 << 4;
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let (to, band) = (joined.network.mac, joined.network.channel.band);
        let mut empty = frame::management(kind::EMPTY, to, self.mac, to, &[]);
        empty[1] = flag::TO | if is_awake { 0 } else { SLEEPS };
        self.put_out(&empty, band, false)?;
        if !is_awake {
            // It has to have gone out before the channel changes.
            self.link.sleep(5);
        }
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), L::Error> {
        if self.search.is_some() {
            self.come_home()?;
            self.search = None;
        }
        self.state.finish_search(self.link.now());
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        self.stop_search()?;
        self.leave()?;
        let home = Place::narrow(network.channel);
        self.go(home, false)?;
        self.home = Some(home);
        self.set_network(Some(network.mac))?;
        self.watch.forget_network();
        self.state.join(network, self.link.now());
        Ok(())
    }

    fn enter(&mut self, elements: &[u8], has_priorities: bool) -> Result<(), L::Error> {
        const HAS_SHORT_START: u16 = 1 << 5;
        const HAS_SHORT_SLOTS: u16 = 1 << 10;
        let Some(network) = self.state.enter(self.link.now()) else {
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
        let Used {
            faster,
            fastest,
            place,
        } = used;
        let is_two = network.channel.band == Band::Two;
        let find = |kind| known.iter().find_map(|said| element::find(said, kind));

        const PROTECTION: u8 = 42;
        let warns = match find(PROTECTION).and_then(|one| one.body.first()) {
            Some(&byte) if is_two => byte,
            _ => 0,
        };
        let has_long_start = warns & 1 << 2 != 0;
        let has_short_start = is_two && !has_long_start && network.abilities & HAS_SHORT_START != 0;
        let rules = find(piece::HT_OPERATION).and_then(|one| one.body.get(2..4));
        let speeds = network::speeds(&network);
        let shift = if is_two { 0 } else { 4 };
        let is_short = !is_two || network.abilities & HAS_SHORT_SLOTS != 0;
        let manners = Manners {
            has_short_start,
            is_mixed: warns & 1 << 1 != 0,
            interval: network.interval,
            slot: if is_short { 9 } else { 20 },
            protection: rules.map_or(0, |two| u16::from_le_bytes([two[0], two[1]])),
        };
        self.set_manners(&manners)?;
        if self.place != Some(place) {
            self.go(place, false)?;
        }
        self.home = Some(place);
        self.state.stay_in(place);

        // With 802.11n only the oldest ones are kept, for when it is very far.
        let oldest = if faster.is_some() { 4 } else { 12 };
        let places = (0..oldest).filter(|place| speeds.all << shift & 1 << place != 0);
        let mut all: Vec<u16> = places.map(speed::legacy).collect();
        let mut pause = 0;
        if let Some(faster) = &faster {
            let short = match faster.abilities & ability::SHORT_PAUSE {
                0 => 0,
                _ => speed::SHORT_PAUSE,
            };
            let correction = match faster.abilities & ability::CORRECTION {
                0 => 0,
                _ => speed::CORRECTION,
            };
            let how = short | correction | speed::wide(place.width);
            if let Some(fastest) = &fastest {
                all.extend(fast(fastest, place.width, self.antennas()));
            } else {
                for (antenna, own) in (0..self.antennas()).zip(faster.speeds) {
                    let numbers = (0..8).filter(|number| own & 1 << number != 0);
                    let numbers = numbers.map(|number| u16::from(antenna * 8 + number));
                    all.extend(numbers.map(|number| speed::FASTER | how | number));
                }
            }
            pause = faster.limits >> 2 & 0b111;
            self.state.send_groups();
        }
        let slowest = self.slowest(network.channel.band, false);
        self.spoken = Some(Spoken {
            rates: Rates::new(all, slowest),
            has_short_start,
            pause,
            row: None,
        });
        self.numbers[..WITHOUT].fill(0);
        self.waiting = Waiting::default();

        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        let waits = network::waits(said, has_priorities);
        self.set_waits(waits)
    }

    fn install(&mut self, key: &Key) {
        if self.state.joined().is_none() {
            return;
        }
        let which = usize::from(key.number & 3);
        match (key.kind, key.signing) {
            // What is signed with it is not checked, and it is not believed.
            (KeyKind::Management, _) => return,
            (KeyKind::Pairwise, _) => {
                self.keys.pairwise = Some((key.key, key.number & 3));
                self.keys.used = 0;
            }
            (KeyKind::Group, None) => {
                self.keys.old[which] = None;
                self.keys.group[which] = Some(key.key);
            }
            (KeyKind::Group, Some(signing)) => {
                let [ours, ..] = signing.as_chunks().0 else {
                    return;
                };
                self.keys.old[which] = Some((key.key, *ours));
                self.keys.group[which] = None;
            }
        }
        self.state.install(key);
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let (now, mac) = (self.link.now(), self.mac);
        let (is_kept, asks) = self.state.hold(frame, is_protected, mac, now);
        if let Some((frame, is_protected)) = asks {
            self.send_now(&frame, is_protected)?;
        }
        match is_kept {
            true => Ok(()),
            false => self.send_now(frame, is_protected),
        }
    }

    fn send_now(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let band = joined.network.channel.band;
        self.come_home()?;
        self.put_out(frame, band, is_protected)
    }

    /// The speed that everyone hears. Its network may not listen to those that it does not ask for, but
    /// the others are looked for without knowing how they are.
    fn slowest(&self, band: Band, is_search: bool) -> u16 {
        let needed = match self.state.joined() {
            Some(joined) if !is_search => network::speeds(&joined.network).needed,
            _ => 0,
        };
        let first = if band == Band::Two { 0 } else { 4 };
        let more = if needed == 0 {
            0
        } else {
            needed.trailing_zeros() as u8
        };
        speed::legacy(first + more)
    }

    /// Sends a frame as it is where the radio is now.
    fn put_out(&mut self, frame: &[u8], band: Band, is_protected: bool) -> Result<(), L::Error> {
        /// With what is added, it has to fit where its size is said.
        const LARGEST: usize = 2400;
        let Some(size) = header(frame).filter(|&size| size <= frame.len()) else {
            return Ok(());
        };
        if frame.len() > LARGEST {
            return Ok(());
        }
        let mut frame = Vec::from(frame);
        let is_data = matches!(frame[0], kind::DATA | kind::PRIORITY_DATA);
        let priority = priority(&frame);
        let is_usual = is_data && !is_of_keys(&frame);
        // The chip does not give a number to anything.
        if frame.len() >= 24 {
            let which = priority.map_or(WITHOUT, usize::from);
            let number = self.numbers[which];
            self.numbers[which] = (number + 1) & 0xFFF;
            frame[22..24].copy_from_slice(&(number << 4).to_le_bytes());
        }
        if is_protected {
            /// Where it is said with which key, after the header.
            const WHICH: usize = 3;
            let Some((key, which)) = &self.keys.pairwise else {
                return Ok(());
            };
            self.keys.used += 1;
            if ccmp::close(key, self.keys.used, &mut frame).is_none() {
                return Ok(());
            }
            frame[size + WHICH] |= which << 6;
        }
        let queue = match priority {
            _ if !is_data => 3,
            Some(1 | 2) => 1,
            Some(4 | 5) => 2,
            Some(6 | 7) => 3,
            _ => 0,
        };
        let to_network = |joined: &wifi_card::Joined| joined.network.mac == frame[4..10];
        let is_known = self.state.joined().is_some_and(to_network);
        let mut manner = Manner {
            speed: self.slowest(band, frame[0] == kind::PROBE),
            row: None,
            to: if is_known { NETWORK } else { NOBODY },
            tag: 0,
        };
        let now = self.link.now();
        if let Some(spoken) = self.spoken.as_mut().filter(|_| is_usual) {
            let (speed, is_trial) = spoken.rates.choose();
            manner.speed = speed;
            let is_faster = speed & speed::KIND >= speed::FASTER;
            if is_faster && !is_trial && priority == Some(0) {
                manner.row = spoken.row;
            }
            let is_in_row = manner.row.is_some();
            manner.tag = self.waiting.add(queue, speed, is_in_row, now);
        }
        let has_short_start = self
            .spoken
            .as_ref()
            .is_some_and(|spoken| spoken.has_short_start && is_known);
        if has_short_start && matches!(manner.speed, 1..=3) {
            manner.speed |= speed::SHORT_START;
        }
        // Those with a single antenna are as the oldest ones: they are not told which one.
        let version = if self.is_single() { 0 } else { self.version };
        let (before, whole) = air::write(&frame, size, manner, version);
        self.link.send(queue, &before, &whole)?;
        // What it says is lost if it is not read.
        const MANY: usize = 8;
        match self.waiting.count() >= MANY {
            true => self.ask_what_became(),
            false => Ok(()),
        }
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        if self.state.leave().is_none() {
            return Ok(());
        }
        self.spoken = None;
        self.keys = Keys::default();
        self.waiting = Waiting::default();
        self.watch.forget_network();
        self.home = None;
        self.set_network(None)
    }
}

/// The speeds of 802.11ac that both know, as they are said to the chip.
fn fast(fastest: &wide::Fastest, width: Width, antennas: u8) -> impl Iterator<Item = u16> {
    let bit = |has: u32, how: u16| if fastest.abilities & has != 0 { how } else { 0 };
    let how = speed::FASTEST
        | speed::wide(width)
        | bit(wide::ability::SHORT_PAUSE, speed::SHORT_PAUSE)
        | bit(wide::ability::CORRECTION, speed::CORRECTION);
    (1..=antennas).flat_map(move |antennas| {
        let more = u16::from(antennas - 1) * speed::SECOND;
        let known = fastest.speeds(antennas, width);
        let numbers = (0..10).filter(move |number| known & 1 << number != 0);
        numbers.map(move |number| how | more | number)
    })
}

/// Whether it is the beacon of a network of that channel. In 2.4 GHz those of the ones next to it are
/// also heard.
fn says_channel(frame: &[u8], channel: Channel) -> bool {
    /// The header, and the time, how often it comes and what it can do.
    const BEFORE: usize = 24 + 12;
    let Some(elements) = frame.get(BEFORE..).filter(|_| frame[0] == kind::BEACON) else {
        return false;
    };
    let said = element::find(elements, piece::CHANNEL);
    said.is_none_or(|own| own.body == [channel.number])
}
