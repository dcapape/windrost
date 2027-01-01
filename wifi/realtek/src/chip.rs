//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Arrival, Arrived, speed};
use crate::fuse::Fuse;
use crate::link::Link;
use crate::mac::{FILTER, ITS_BEACONS};
use crate::order::Orders;
use crate::start::Step;
use crate::turns::Turns;
use crate::watch::{Average, FARTHEST, Spoken, Watch};
use crate::{Model, Result, older, rtl8723d, rtl8814a, rtl8821c, rtl8822b, rtl8822c};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac};
use wifi_card::air::{Received, channels, header, is_data, priority};
use wifi_card::group::Order as Group;
use wifi_card::network::{self, Faster};
use wifi_card::wide::{Own, Place, Used, Width};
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

/// The keys that the chip does not have, or that it is not enough that it has.
#[derive(Default)]
struct Keys {
    pairwise: Option<([u8; 16], u8)>,
    /// How many frames have been encrypted with it.
    used: u64,
    /// Those of TKIP, for everyone.
    old: [Option<([u8; 16], [u8; 8])>; 4],
}

pub struct Chip<L> {
    pub(crate) link: L,
    pub(crate) model: Model,
    pub(crate) step: Step,
    /// Which version of the model it is, from 0.
    pub(crate) cut: u8,
    pub(crate) radios: u8,
    pub(crate) fuse: Fuse,
    /// The address for one that does not have its own.
    pub(crate) spare: Mac,
    /// What it has written inside has already been read.
    pub(crate) is_known: bool,
    pub(crate) orders: Orders,
    /// What Bluetooth has been told.
    pub(crate) said: u16,
    pub(crate) turns: Turns,
    /// Where the radio is, and where its network is.
    pub(crate) place: Option<Place>,
    home: Option<Place>,
    /// How the tables leave the filters of 802.11b.
    pub(crate) filters: [u32; 3],
    pub(crate) watch: Watch,
    pub(crate) care: rtl8822c::Care,
    pub(crate) older: older::Care,
    /// How the RTL8814A was before it went to a channel that needs something else.
    pub(crate) usual: Option<[u32; 2]>,
    pub(crate) spoken: Option<Spoken>,
    state: State,
    search: Option<Search>,
    keys: Keys,
    /// The number of the next frame of each priority, and of those without it.
    numbers: [u16; 17],
    /// How strongly the last thing was heard.
    signal: i8,
}

const NOT_HEARD: i8 = -100;

impl<L: Link> Chip<L> {
    /// `random` is for the address of one that does not have its own.
    pub fn new(mut link: L, model: Model, random: Mac) -> Self {
        const IS_FOR_MANY: u8 = 1 << 0;
        const IS_MADE_UP: u8 = 1 << 1;
        let mut spare = random;
        link.know(model);
        spare[0] = spare[0] & !IS_FOR_MANY | IS_MADE_UP;
        Self {
            link,
            model,
            step: Step::Identify,
            cut: 0,
            radios: 1,
            fuse: Fuse::EMPTY,
            spare,
            is_known: false,
            orders: Orders::default(),
            said: 0,
            turns: Turns::default(),
            place: None,
            home: None,
            filters: [0; 3],
            watch: Watch::default(),
            care: rtl8822c::Care::default(),
            older: older::Care::default(),
            usual: None,
            spoken: None,
            state: State::with_groups(),
            search: None,
            keys: Keys::default(),
            numbers: [0; 17],
            signal: NOT_HEARD,
        }
    }

    pub fn mac(&self) -> Mac {
        self.fuse.mac
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        let bands = [Band::Two, Band::Five].into_iter();
        bands
            .filter(|&band| band == Band::Two || self.model.has_five())
            .map(|band| (band, self.own_in(band).elements()))
            .collect()
    }

    /// What it can do in a band beyond 802.11g.
    fn own_in(&self, band: Band) -> Own {
        let has_correction = self.model.traits().has_correction;
        let faster = Faster::own(self.fuse.streams, has_correction);
        let (width, is_fastest) = (self.fuse.width, self.fuse.is_fastest);
        let mut faster = faster;
        if self.model.has_small_processor() {
            /// It needs 16 µs between two that come in a row.
            const PAUSE: u8 = 7 << 2;
            faster.limits = faster.limits & 0b11 | PAUSE;
        }
        let mut own = Own::new(band, faster, has_correction, width > Width::Twenty);
        own.width = own.width.min(width);
        if !is_fastest || own.width < Width::Eighty {
            own.fastest = None;
        }
        own
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.state.forget();
        (self.search, self.spoken) = (None, None);
        (self.place, self.home) = (None, None);
        (self.keys, self.said, self.turns) = Default::default();
        self.forget_orders();
    }

    pub(crate) fn is_in(&self) -> bool {
        self.state.joined().is_some_and(|joined| joined.is_in)
    }

    pub(crate) fn joined(&self) -> Option<&wifi_card::Joined> {
        self.state.joined()
    }

    pub(crate) fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    pub(crate) fn is_in_two(&self) -> bool {
        self.channel()
            .is_none_or(|channel| channel.band == Band::Two)
    }

    /// Reads what has arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool, L::Error> {
        let Some(packet) = self.link.receive()? else {
            return Ok(false);
        };
        for arrived in air::read(&packet) {
            match arrived {
                Arrived::Frame(arrival) => self.hear(&arrival),
                Arrived::News(number, about) => self.listen(number, about),
            }
        }
        Ok(true)
    }

    fn listen(&mut self, number: u8, about: &[u8]) {
        /// With which speed it is sending.
        const SPEED: u8 = 0x0C;
        const BLUETOOTH: u8 = 0x09;
        match (number, about) {
            (SPEED, &[said, crate::order::OWN, ..]) => {
                let said = said & 0x7F;
                if matches!(said, speed::ONE..=speed::TWICE_LAST | speed::FASTEST..=speed::FASTEST_TWICE_LAST)
                {
                    self.watch.speed = Some(said);
                }
            }
            (BLUETOOTH, &[from, a, b, c, d, _, e]) if self.model == Model::Rtl8821a => {
                // The Bluetooth of this one does not say that byte as the others do.
                let about = [from, a, b, c, d, 0, e];
                self.turns.hear(&about, self.link.now());
            }
            (BLUETOOTH, about) => self.turns.hear(about, self.link.now()),
            _ => {}
        }
    }

    fn hear(&mut self, arrival: &Arrival) {
        const IS_CONTROL: u8 = 0x04;
        let (Some(channel), Some(_)) = (self.channel(), header(arrival.frame)) else {
            return;
        };
        if arrival.frame[0] & 0x0C == IS_CONTROL {
            return;
        }
        let heard = arrival.heard.and_then(|heard| match self.model {
            Model::Rtl8821c => rtl8821c::signal(heard, self.fuse.board),
            Model::Rtl8822b => rtl8822b::signal(heard),
            Model::Rtl8822c => rtl8822c::signal(heard, self.care.bounds),
            Model::Rtl8723d => rtl8723d::signal(heard),
            Model::Rtl8814a => Some(rtl8814a::signal(heard, arrival.speed)),
            Model::Rtl8812a | Model::Rtl8821a => {
                let is_high = self.older.is_high;
                older::signal(heard, arrival.speed, self.model, self.radios, is_high)
            }
        });
        self.signal = heard.unwrap_or(self.signal);
        let mut frame = Vec::from(arrival.frame);
        let was_protected = air::is_protected(&frame);
        let (mut key, mut number) = (0, None);
        if was_protected {
            let Some(opened) = self.open_frame(&mut frame, arrival.is_open) else {
                return;
            };
            (key, number) = (opened.0, Some(opened.1));
        }
        let from_network = |one: &wifi_card::Joined| one.network.mac == frame[10..16];
        if heard.is_some() && self.state.joined().is_some_and(from_network) {
            const WEIGHT: u32 = 16;
            let lost = match (self.model, arrival.heard) {
                (Model::Rtl8822b | Model::Rtl8822c, Some(heard)) => rtl8822b::lost(heard),
                // The other one has a single radio, and so do things of 802.11b.
                (Model::Rtl8812a, Some(heard))
                    if self.radios > 1 && arrival.speed > speed::ELEVEN =>
                {
                    rtl8822b::lost_between(heard[0] & 0x7F, heard[1] & 0x7F)
                }
                _ => 0,
            };
            let signal = i16::from(self.signal) - i16::from(lost);
            let signal = (100 + signal).clamp(0, 100) as u8;
            self.watch.signal.add(signal, WEIGHT);
        }
        if is_data(&frame) && frame[4] & 1 == 0 {
            self.turns.count(true);
            self.turns.is_old = arrival.speed <= speed::ELEVEN;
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
        let now = self.link.now();
        self.state.hear(received, now);
    }

    /// Takes away what the encryption added, or the encryption itself if the chip has not done it.
    /// Returns with which key it came, and its number.
    fn open_frame(&self, frame: &mut Vec<u8>, is_open: bool) -> Option<(u8, u64)> {
        let size = header(frame)?;
        let start: [u8; 8] = *frame.get(size..)?.first_chunk()?;
        let key = start[3] >> 6;
        let is_for_many = frame[4] & 1 != 0;
        if is_for_many && let Some((own, signing)) = &self.keys.old[usize::from(key)] {
            return Some((key, tkip::open(own, signing, frame)?));
        }
        if is_open {
            let end = frame.len().checked_sub(ccmp::SIGNATURE)?;
            if end < size + ccmp::START {
                return None;
            }
            frame.truncate(end);
            frame.drain(size..size + ccmp::START);
            return Some((key, ccmp::number(start)));
        }
        // What is about the network itself, it leaves to the computer.
        let (own, _) = self.keys.pairwise.as_ref()?;
        let is_for_here = !is_data(frame) && !is_for_many;
        is_for_here.then(|| Some((key, ccmp::open(own, frame)?)))?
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
        match self.search {
            Some(_) => self.go_on_searching()?,
            None => self.look_after()?,
        }
        self.take_turns()?;
        Ok(self.state.take())
    }

    /// What the network says of the frames that go in a row. When they come, the chip answers them by
    /// itself; when they go, it is told with each one.
    fn arrange(&mut self, order: Group) -> Result<(), L::Error> {
        let size = match order {
            Group::Begin(begin) => {
                return match self.state.begin(&begin, self.fuse.mac) {
                    Some((frame, is_protected)) => self.send_now(&frame, is_protected),
                    None => Ok(()),
                };
            }
            Group::End(_) => return Ok(()),
            Group::Accept { size, .. } => Some(size),
            Group::Refuse(_) => None,
        };
        if let Some(spoken) = &mut self.spoken {
            spoken.send_in_a_row(size);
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
        self.link.change(FILTER, ITS_BEACONS, 0)?;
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
        let next = channels(self.model.has_five()).nth(search.done);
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
        self.go(Place::narrow(channel))?;
        self.set_gain(FARTHEST)?;
        // In some countries nobody can speak in the last ones, or not before hearing a network.
        const LAST: u8 = 11;
        let asks = channel.band == Band::Two && channel.number <= LAST;
        if asks {
            self.ask_who_is_there(channel)?;
        }
        let now = self.link.now();
        if let Some(search) = &mut self.search {
            search.is_away = true;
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
        match self.channel() {
            Some(channel) => self.ask_who_is_there(channel),
            None => Ok(()),
        }
    }

    fn ask_who_is_there(&mut self, channel: Channel) -> Result<(), L::Error> {
        let mut body = Vec::new();
        let name = self.search.as_ref().map_or(&[][..], |search| &search.name);
        element::write(&mut body, piece::NAME, name);
        element::write_rates(&mut body, rates(channel.band));
        body.extend(self.own_in(channel.band).elements());
        let asks = frame::management(kind::PROBE, EVERYONE, self.fuse.mac, EVERYONE, &body);
        self.put_out(&asks, channel.band, false)
    }

    /// Goes back to the channel of its network, if it was in another one.
    fn come_home(&mut self) -> Result<(), L::Error> {
        let is_away = self.search.as_mut().map(|search| &mut search.is_away);
        if !is_away.is_some_and(core::mem::take) {
            return Ok(());
        }
        let Some(home) = self.home.filter(|_| self.state.joined().is_some()) else {
            return Ok(());
        };
        self.go(home)?;
        self.set_gain(self.watch.gain())?;
        if self.is_in() {
            self.say_awake(true)?;
        }
        Ok(())
    }

    /// Tells the network whether it can send what it keeps for this computer.
    fn say_awake(&mut self, is_awake: bool) -> Result<(), L::Error> {
        const SLEEPS: u8 = 1 << 4;
        let Some(network) = self.state.joined().map(|joined| joined.network.clone()) else {
            return Ok(());
        };
        let (to, own) = (network.mac, self.fuse.mac);
        let mut empty = frame::management(kind::EMPTY, to, own, to, &[]);
        empty[1] = flag::TO | if is_awake { 0 } else { SLEEPS };
        self.put_out(&empty, network.channel.band, false)?;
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
            self.set_gain(self.watch.gain())?;
            self.link.change(FILTER, 0, ITS_BEACONS)?;
        }
        self.state.finish_search(self.link.now());
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        self.check_band(network.channel.band)?;
        self.stop_search()?;
        self.leave()?;
        self.turns.start_joining(self.link.now());
        // Since the first thing that is said to it, everything goes where it says that it is.
        let own = self.own_in(network.channel.band);
        let place = own.shared(network.channel, [&[], &network.elements]).place;
        self.home = Some(place);
        self.go(place)?;
        self.take_turns()?;
        self.calibrate()?;
        self.set_network(network.mac)?;
        self.watch.forget_network();
        self.state.join(network, self.link.now());
        Ok(())
    }

    /// Whose frames it takes.
    fn set_network(&mut self, mac: Mac) -> Result<(), L::Error> {
        const NETWORK: u16 = 0x618;
        for (at, byte) in (NETWORK..).zip(mac) {
            self.link.write_byte(at, byte)?;
        }
        Ok(())
    }

    fn set_in(&mut self, is_in: bool) -> Result<(), L::Error> {
        const WORKS: u16 = 0x100;
        const KIND: u32 = 0b11 << 16;
        const IN_NETWORK: u32 = 2;
        self.link
            .put(WORKS, KIND, if is_in { IN_NETWORK } else { 0 })
    }

    fn enter(
        &mut self,
        number: u16,
        elements: &[u8],
        has_priorities: bool,
    ) -> Result<(), L::Error> {
        let Some(network) = self.state.enter(self.link.now()) else {
            return Ok(());
        };
        let known = [elements, &network.elements];
        // Without priorities there is none of this either.
        let own = self.own_in(network.channel.band);
        let used = match has_priorities {
            true => own.shared(network.channel, known),
            false => Used::little(network.channel),
        };
        if self.home != Some(used.place) {
            // It was not as it seemed.
            self.home = Some(used.place);
            self.go(used.place)?;
            self.calibrate()?;
        }
        let is_two = network.channel.band == Band::Two;
        let legacy = u32::from(network::speeds(&network).all);
        // Those of 802.11b are counted even where there are none.
        let legacy = if is_two { legacy } else { legacy << 4 };
        self.spoken = Some(Spoken::new(legacy, &used, self.fuse.streams));
        self.numbers = [0; 17];
        self.state.stay_in(used.place);
        if used.faster.is_some() {
            self.state.send_groups();
        }

        const NUMBER: u16 = 0x6A8;
        if self.model.is_older()
            && let Some(faster) = &used.faster
        {
            self.limit_older_rows(faster.limits)?;
        }
        if self.model.has_four()
            && let Some(faster) = &used.faster
        {
            self.limit_rows_8814a(faster.limits)?;
        }
        self.set_in(true)?;
        self.link.put(NUMBER, 0x7FF, number.into())?;
        self.say_connected(true)?;
        self.say_speeds(true)?;
        let signal = (100 + i16::from(self.signal)).clamp(0, 100) as u8;
        self.say_signal(self.watch.signal.read().unwrap_or(signal))?;
        self.turns.finish_joining();
        self.say_place(true)?;
        self.take_turns()?;
        self.set_answers()?;
        let has_said = |one: &&&[u8]| element::find(one, piece::VENDOR).is_some();
        let said = known.iter().find(has_said).copied().unwrap_or(&[]);
        self.set_waits(&network, said, has_priorities)
    }

    /// How long each kind of traffic waits.
    fn set_waits(
        &mut self,
        network: &Network,
        said: &[u8],
        has_priorities: bool,
    ) -> Result<(), L::Error> {
        // The usual traffic, that of the background, that of video and that of voice.
        const REGISTERS: [u16; 4] = [0x508, 0x50C, 0x504, 0x500];
        const HAS_SHORT_SLOTS: u16 = 1 << 10;
        let is_two = network.channel.band == Band::Two;
        let is_short = !is_two || network.abilities & HAS_SHORT_SLOTS != 0;
        let slot = if is_short { 9 } else { 20 };
        let pause = if is_two { 10 } else { 16 };
        let waits = network::waits(said, has_priorities);
        for (register, wait) in REGISTERS.into_iter().zip(waits) {
            let first = u32::from(wait.slots) * slot + pause;
            let least = (u32::from(wait.least) + 1).ilog2();
            let longest = (u32::from(wait.longest) + 1).ilog2();
            let most = u32::from(wait.most) & 0x7FF;
            self.link.write(
                register,
                most << 16 | longest << 12 | least << 8 | first.min(0xFF),
            )?;
        }
        Ok(())
    }

    fn install(&mut self, key: &Key) -> Result<(), L::Error> {
        /// The first ones are for the keys of everyone, each one with its number.
        const PAIRWISE: u8 = 4;
        let Some(network) = self.state.joined().map(|joined| joined.network.mac) else {
            return Ok(());
        };
        let which = usize::from(key.number & 3);
        match (key.kind, key.signing) {
            // The chip does not check them, and they are not believed.
            (KeyKind::Management, _) => return Ok(()),
            (KeyKind::Pairwise, _) => {
                self.keys.pairwise = Some((key.key, key.number & 3));
                self.keys.used = 0;
                self.write_key(PAIRWISE, Some((key, network)))?;
            }
            (KeyKind::Group, None) => {
                self.keys.old[which] = None;
                self.write_key(which as u8, Some((key, EVERYONE)))?;
            }
            (KeyKind::Group, Some(signing)) => {
                let [ours, ..] = signing.as_chunks().0 else {
                    return Ok(());
                };
                self.keys.old[which] = Some((key.key, *ours));
                self.write_key(which as u8, None)?;
            }
        }
        self.state.install(key);
        Ok(())
    }

    /// Writes one of the keys that the chip has, or takes it away.
    fn write_key(&mut self, place: u8, key: Option<(&Key, Mac)>) -> Result<(), L::Error> {
        const ORDER: u16 = 0x670;
        const VALUE: u16 = 0x674;
        const DOES: u32 = 1 << 31;
        const WRITES: u32 = 1 << 16;
        const AES: u32 = 4 << 2;
        const IS_FOR_MANY: u32 = 1 << 6;
        const COUNTS: u32 = 1 << 15;
        let mut words = [0; 8];
        if let Some((key, of)) = key {
            let kind = match key.kind {
                KeyKind::Group => IS_FOR_MANY,
                _ => 0,
            };
            let [a, b, rest @ ..] = of;
            let number = u32::from(key.number & 3);
            words[0] = number | AES | kind | COUNTS | u32::from_le_bytes([0, 0, a, b]);
            words[1] = u32::from_le_bytes(rest);
            for (word, four) in words[2..].iter_mut().zip(key.key.as_chunks().0) {
                *word = u32::from_le_bytes(*four);
            }
        }
        // The first one, which is the one that makes it count, at the end.
        for (at, word) in words.into_iter().enumerate().rev() {
            let place = u32::from(place) << 3 | at as u32;
            self.link.write(VALUE, word)?;
            self.link.write(ORDER, DOES | WRITES | place)?;
        }
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let (now, mac) = (self.link.now(), self.fuse.mac);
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

    /// Sends a frame as it is where the radio is now.
    fn put_out(&mut self, frame: &[u8], band: Band, is_protected: bool) -> Result<(), L::Error> {
        let Some(size) = header(frame).filter(|&size| size <= frame.len()) else {
            return Ok(());
        };
        let mut frame = Vec::from(frame);
        let is_data = matches!(frame[0], kind::DATA | kind::PRIORITY_DATA);
        if is_data {
            const WITHOUT: usize = 16;
            let which = priority(&frame).map_or(WITHOUT, usize::from);
            let number = self.numbers[which];
            self.numbers[which] = (number + 1) & 0xFFF;
            frame[22..24].copy_from_slice(&(number << 4).to_le_bytes());
        }
        if is_protected {
            let Some((key, number)) = &self.keys.pairwise else {
                return Ok(());
            };
            self.keys.used += 1;
            if is_data {
                // The chip does the rest.
                frame[1] |= flag::PROTECTED;
                frame.splice(size..size, ccmp::start(*number, self.keys.used));
            } else if ccmp::close(key, self.keys.used, &mut frame).is_none() {
                return Ok(());
            }
        }
        let manner = self.spoken.as_ref().map(|spoken| spoken.manner);
        let by_chip = is_protected && is_data;
        let first = match band {
            Band::Two => speed::ONE,
            _ => speed::SIX,
        };
        // Its network may not listen to those that it does not ask for, but the others are looked for
        // without knowing how they are.
        let needed = match self.state.joined() {
            Some(joined) if frame[0] != kind::PROBE => network::speeds(&joined.network).needed,
            _ => 0,
        };
        let slowest = match needed {
            0 => first,
            _ => first + needed.trailing_zeros() as u8,
        };
        let place = (band, slowest);
        let way = (L::WAY, self.model);
        let Some((queue, before)) = air::frame(&frame, place, manner, by_chip, way) else {
            return Ok(());
        };
        if is_data {
            self.turns.count(false);
        }
        self.link.send(queue, &before, &frame)
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        let Some(joined) = self.state.leave() else {
            return Ok(());
        };
        const PLACES: u8 = 5;
        (self.spoken, self.home) = (None, None);
        self.keys = Keys::default();
        self.turns.finish_joining();
        for place in 0..PLACES {
            self.write_key(place, None)?;
        }
        if joined.is_in {
            self.say_connected(false)?;
            self.set_in(false)?;
            self.say_place(false)?;
        }
        self.watch.signal = Average::default();
        self.set_network([0; 6])
    }
}

/// Whether it is the beacon of a network of that channel. In 2.4 GHz those of the ones next to it are
/// also heard.
fn says_channel(frame: &[u8], channel: Channel) -> bool {
    const BEACON: u8 = 0x80;
    /// The header, and the time, how often it comes and what it can do.
    const BEFORE: usize = 24 + 12;
    let Some(elements) = frame.get(BEFORE..).filter(|_| frame[0] == BEACON) else {
        return false;
    };
    let said = element::find(elements, piece::CHANNEL);
    said.is_none_or(|own| own.body == [channel.number])
}
