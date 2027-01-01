//! The card, for whoever uses it: it is told what to do and it says what it hears.

use crate::air::{self, Arrived};
use crate::card::{Card, sure};
use crate::link::{Link, Queue};
use crate::names::*;
use crate::order::{Group, Home, Why};
use crate::start::{Step, Turns};
use crate::watch::{Average, Spoken, Watch, first_speed, way};
use crate::{Model, Result, seven, signal};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, flag, kind};
use wifi::station::{Action, Key, KeyKind, Network, rates};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac};
use wifi_card::air::{Received, channels, header, is_of_keys, priority};
use wifi_card::group::Order;
use wifi_card::network::{self, Faster};
use wifi_card::wide::{Own, Place, Used};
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

/// One for everyone. The old ones, of TKIP, also have something to sign with.
type GroupKey = ([u8; 16], Option<[u8; 8]>);

/// The chip has none of them: everything is encrypted here.
#[derive(Default)]
struct Keys {
    pairwise: Option<([u8; 16], u8)>,
    /// How many frames have been encrypted with it.
    used: u64,
    group: [Option<GroupKey>; 4],
}

/// A frame of which it is not known yet how it arrived.
struct Heard {
    frame: Vec<u8>,
    speed: u16,
    is_for_us: bool,
}

/// Those that came together. How they arrived is said after them.
#[derive(Default)]
struct Waiting {
    turn: usize,
    since: u64,
    frames: Vec<Heard>,
}

pub struct Chip<L> {
    pub(crate) card: Card<L>,
    pub(crate) step: Step,
    /// The address for one that does not have its own.
    spare: Mac,
    /// Where the radio is, and where its network is.
    pub(crate) place: Option<Place>,
    home: Option<Place>,
    pub(crate) watch: Watch,
    pub(crate) spoken: Option<Spoken>,
    /// Which frames the network sends in a row, in each place that the chip has for it.
    rows: [Option<u8>; 8],
    waiting: Waiting,
    state: State,
    search: Option<Search>,
    keys: Keys,
    /// The number of the next frame of each priority, and of those without it.
    numbers: [u16; 17],
    /// Which one of its network this computer is.
    number: u16,
    /// How strongly the last thing was heard.
    signal: i8,
}

const NOT_HEARD: i8 = -100;

impl<L: Link> Chip<L> {
    /// `random` is for the address of one that does not have its own.
    pub fn new(link: L, model: Model, random: Mac) -> Self {
        const IS_FOR_MANY: u8 = 1 << 0;
        const IS_MADE_UP: u8 = 1 << 1;
        let mut spare = random;
        spare[0] = spare[0] & !IS_FOR_MANY | IS_MADE_UP;
        Self {
            card: Card::new(link, model),
            step: Step::Identify,
            spare,
            place: None,
            home: None,
            watch: Watch::default(),
            spoken: None,
            rows: [None; 8],
            waiting: Waiting::default(),
            state: State::with_groups(),
            search: None,
            keys: Keys::default(),
            numbers: [0; 17],
            number: 0,
            signal: NOT_HEARD,
        }
    }

    pub fn mac(&self) -> Mac {
        self.card.own.unwrap_or(self.spare)
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        [Band::Two, Band::Five]
            .map(|band| (band, self.own_in(band).elements()))
            .into()
    }

    fn antennas(&self) -> u8 {
        self.card.hal.rx_nss.min(self.card.hal.tx_nss).clamp(1, 2)
    }

    /// What it can do in a band beyond 802.11g.
    fn own_in(&self, band: Band) -> Own {
        Own::new(band, Faster::own(self.antennas(), true), true, true)
    }

    /// What it was doing no longer matters: it is going to start again. Whoever was waiting for it has
    /// to know.
    pub(crate) fn forget(&mut self) {
        self.state.forget();
        self.card.forget();
        (self.search, self.spoken) = (None, None);
        (self.place, self.home) = (None, None);
        (self.keys, self.waiting) = Default::default();
        self.rows = [None; 8];
        self.signal = NOT_HEARD;
    }

    pub(crate) fn is_in(&self) -> bool {
        self.state.joined().is_some_and(|joined| joined.is_in)
    }

    fn channel(&self) -> Option<Channel> {
        self.place.map(|place| place.channel)
    }

    /// Reads what has arrived. False if there is nothing.
    fn look(&mut self) -> Result<bool, L::Error> {
        let Some(packet) = self.card.next_packet()? else {
            return Ok(false);
        };
        let chip = self.card.chip.chip_id;
        let mut rest = &packet[..];
        while let Some((arrived, next)) = air::read(chip, rest) {
            match arrived.kind {
                air::Kind::Frame => self.hear(&arrived),
                air::Kind::Signal => self.measure(&arrived)?,
                _ => {}
            }
            rest = match rest.get(next..) {
                Some(more) if next > 0 => more,
                _ => break,
            };
        }
        Ok(true)
    }

    fn hear(&mut self, arrived: &Arrived) {
        const IS_CONTROL: u8 = 0x04;
        /// The sum of the frame, that the chip has already checked.
        const SUM: usize = 4;
        /// They do not come without end with nothing said of them.
        const MOST: usize = 256;
        let size = arrived.data.len().saturating_sub(SUM);
        let frame = &arrived.data[..size];
        let is_right = header(frame).is_some_and(|header| header <= size);
        if arrived.is_broken || !is_right || frame[0] & 0x0C == IS_CONTROL {
            return;
        }
        if self.waiting.turn != arrived.turn || self.waiting.frames.len() >= MOST {
            self.give(None);
        }
        if self.waiting.frames.is_empty() {
            self.waiting.since = self.card.wire.now();
        }
        self.waiting.turn = arrived.turn;
        self.waiting.frames.push(Heard {
            frame: frame.into(),
            speed: arrived.speed,
            is_for_us: arrived.is_for_us,
        });
        if !arrived.is_long {
            // Nothing is going to be said of this one.
            self.give(None);
        }
    }

    /// How the last ones arrived.
    fn measure(&mut self, arrived: &Arrived) -> Result<(), L::Error> {
        let is_first = self.card.chip.chip_id != RTL8852A && self.card.chip.chip_id != RTL8852C;
        let read = match self.card.chip.is_seven() {
            true => seven::signal::read(arrived.data, arrived.speed, arrived.is_for_us),
            false => signal::read(arrived.data, arrived.has_more, is_first),
        };
        let Some(read) = read else {
            return Ok(());
        };
        if self.waiting.turn != arrived.turn {
            return Ok(());
        }
        let network = self.state.joined().filter(|joined| joined.is_in);
        let network = network.map(|joined| joined.network.mac);
        let is_own =
            |one: &Heard| one.is_for_us && network.is_some_and(|mac| one.frame[10..16] == mac);
        let own = self.waiting.frames.iter().find(|one| is_own(one));
        let own = own.map(|one| one.speed);
        self.give(Some(read.strength()));
        let Some(speed) = own else {
            return Ok(());
        };
        const WEIGHT: u32 = 16;
        self.watch.signal.add(read.average, WEIGHT);
        if let Some(drift) = read.drift
            && speed >= first_speed(Band::Five)
        {
            self.card.hear_drift(drift)?;
        }
        Ok(())
    }

    /// Those that waited no longer do.
    fn give(&mut self, signal: Option<i8>) {
        self.signal = signal.unwrap_or(self.signal);
        for heard in core::mem::take(&mut self.waiting.frames) {
            self.take_frame(heard.frame);
        }
    }

    fn take_frame(&mut self, mut frame: Vec<u8>) {
        let Some(channel) = self.channel() else {
            return;
        };
        let was_protected = frame[1] & flag::PROTECTED != 0;
        let (mut key, mut number) = (0, None);
        if was_protected {
            let Some(opened) = self.open_frame(&mut frame) else {
                return;
            };
            (key, number) = (opened.0, Some(opened.1));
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
        let now = self.card.wire.now();
        self.state.hear(received, now);
    }

    /// Takes away the encryption. Returns with which key it came, and its number.
    fn open_frame(&self, frame: &mut Vec<u8>) -> Option<(u8, u64)> {
        let size = header(frame)?;
        let start: [u8; 8] = *frame.get(size..)?.first_chunk()?;
        let key = start[3] >> 6;
        if frame[4] & 1 == 0 {
            let (own, _) = self.keys.pairwise.as_ref()?;
            return Some((key, ccmp::open(own, frame)?));
        }
        let (own, signing) = self.keys.group[usize::from(key)].as_ref()?;
        let number = match signing {
            Some(signing) => tkip::open(own, signing, frame)?,
            None => ccmp::open(own, frame)?,
        };
        Some((key, number))
    }

    /// Everything that has happened. If its program has failed, it has to be started again, and then
    /// this says what has been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>, L::Error> {
        /// So that the others also have their turn.
        const MOST: usize = 256;
        /// What is said of a frame comes just after it. In milliseconds.
        const PATIENCE: u64 = 10;
        for _ in 0..MOST {
            if !self.look()? {
                break;
            }
        }
        let now = self.card.wire.now();
        if now >= self.waiting.since + PATIENCE {
            self.give(None);
        }
        match self.state.due(now) {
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
        self.look_at_failure()?;
        self.share_antennas()?;
        Ok(self.state.take())
    }

    /// What the network says of the frames that go in a row. When they come, the chip answers them by
    /// itself; when they go, it is told with each one.
    fn arrange(&mut self, order: Order) -> Result<(), L::Error> {
        let size = match order {
            Order::Begin(begin) => {
                self.take_row(begin.priority, begin.first)?;
                let own = self.mac();
                return match self.state.begin(&begin, own) {
                    Some((frame, is_protected)) => self.send_now(&frame, is_protected),
                    None => Ok(()),
                };
            }
            Order::End(priority) => return self.end_row(priority),
            Order::Accept { size, .. } => Some(size),
            Order::Refuse(_) => None,
        };
        if let Some(spoken) = &mut self.spoken {
            spoken.send_in_a_row(size);
        }
        if self.card.chip.is_seven() {
            self.card.order_row(size)?;
        }
        for (frame, is_protected) in self.state.go_on(size.is_some()) {
            self.send_now(&frame, is_protected)?;
        }
        Ok(())
    }

    /// The chip has few places to know which ones it has to answer. The usual traffic goes first, and
    /// what has no place it answers from what it hears.
    fn take_row(&mut self, priority: u8, first: u16) -> Result<(), L::Error> {
        self.end_row(priority)?;
        let is_first = |priority: u8| matches!(priority, 0 | 5);
        let most = match self.card.chip.bacam_ver {
            RTW89_BACAM_V0_EXT | RTW89_BACAM_V1 => self.rows.len(),
            _ => 2,
        };
        let rows = &self.rows[..most];
        let free = rows.iter().position(Option::is_none);
        let lesser = || {
            rows.iter()
                .position(|row| row.is_some_and(|one| !is_first(one)))
        };
        let Some(place) = free.or_else(|| lesser().filter(|_| is_first(priority))) else {
            return Ok(());
        };
        self.rows[place] = Some(priority);
        self.card.order_group(Group {
            place: place as u8,
            priority,
            first: Some(first),
        })
    }

    fn end_row(&mut self, priority: u8) -> Result<(), L::Error> {
        let Some(place) = self.rows.iter().position(|row| *row == Some(priority)) else {
            return Ok(());
        };
        self.rows[place] = None;
        self.card.order_group(Group {
            place: place as u8,
            priority,
            first: None,
        })
    }

    pub fn perform(&mut self, action: &Action) -> Result<(), L::Error> {
        self.obey(action)?;
        self.share_antennas()
    }

    /// Bluetooth can use the antennas when it does not disturb: while there is no network, and while it
    /// is in one of 5 GHz. What changes the radio takes them back first.
    fn share_antennas(&mut self) -> Result<(), L::Error> {
        let is_home = |home: Place| self.is_in() && self.place == Some(home);
        let turns = match (&self.search, self.home) {
            (None, None) => Turns::Theirs,
            (None, Some(home)) if home.channel.band != Band::Two && is_home(home) => Turns::Both,
            _ => Turns::Ours,
        };
        self.card.give_antennas(turns)
    }

    fn obey(&mut self, action: &Action) -> Result<(), L::Error> {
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
                self.card.wire.sleep(20);
                self.leave()
            }
        }
    }

    fn search(&mut self, name: &[u8]) -> Result<(), L::Error> {
        if !self.state.can_search() {
            return Ok(());
        }
        let now = self.card.wire.now();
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
        self.card.give_antennas(Turns::Ours)?;
        self.listen_to_all(true)?;
        self.go_on_searching()
    }

    /// In a search everything is heard, and the signal is not calibrated in each channel.
    fn listen_to_all(&mut self, starts: bool) -> Result<(), L::Error> {
        const ONLY_OURS: u32 = B_AX_A_BCN_CHK_EN | B_AX_A_BC | B_AX_A_A1_MATCH;
        let card = &mut self.card;
        if starts {
            card.calibrate_for_search(true)?;
            card.set_search_care(true)?;
            card.hal.rx_fltr &= !ONLY_OURS;
        } else {
            card.hal.rx_fltr |= ONLY_OURS;
        }
        card.filter()?;
        let mut home = self.whose();
        if starts {
            home.network = [0; 6];
        }
        self.card.order_addresses(&home, Why::Changes)?;
        if !starts {
            self.card.calibrate_for_search(false)?;
            self.card.set_search_care(false)?;
            self.card.bb.dig.bypass_dig = true;
        }
        Ok(())
    }

    /// Its network, if it has one.
    fn whose(&self) -> Home {
        let joined = self.state.joined();
        Home {
            own: self.mac(),
            network: joined.map_or([0; 6], |joined| joined.network.mac),
            number: self.number,
            is_in: self.is_in(),
        }
    }

    /// Takes the radio to another place.
    fn go(&mut self, place: Place) -> Result<(), L::Error> {
        if self.place != Some(place) {
            // What has been heard until now was in the other one.
            self.give(None);
            self.place = Some(place);
            self.card.give_antennas(Turns::Ours)?;
            self.card.go(place, false)?;
        }
        Ok(())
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
        let now = self.card.wire.now();
        let Some(search) = self.search.as_ref().filter(|search| now >= search.until) else {
            return Ok(());
        };
        let next = channels(true).nth(search.done);
        if next.is_some() && self.is_in() && search.since_home >= AWAY {
            self.come_home()?;
            let now = self.card.wire.now();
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
        // In some countries nobody can speak in the last ones, or not before hearing a network.
        const LAST: u8 = 11;
        let asks = channel.band == Band::Two && channel.number <= LAST;
        if asks {
            self.ask_who_is_there(channel)?;
        }
        let now = self.card.wire.now();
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
        let now = self.card.wire.now();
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
        let asks = frame::management(kind::PROBE, EVERYONE, self.mac(), EVERYONE, &body);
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
        let (to, own) = (network.mac, self.mac());
        let mut empty = frame::management(kind::EMPTY, to, own, to, &[]);
        empty[1] = flag::TO | if is_awake { 0 } else { SLEEPS };
        self.put_out(&empty, network.channel.band, false)?;
        if !is_awake {
            // It has to have gone out before the channel changes.
            self.card.wire.sleep(5);
        }
        Ok(())
    }

    fn stop_search(&mut self) -> Result<(), L::Error> {
        if self.search.is_some() {
            self.come_home()?;
            self.search = None;
            self.listen_to_all(false)?;
        }
        self.state.finish_search(self.card.wire.now());
        Ok(())
    }

    fn join(&mut self, network: &Network) -> Result<(), L::Error> {
        self.stop_search()?;
        self.leave()?;
        self.card.give_antennas(Turns::Ours)?;
        // Since the first thing that is said to it, everything goes where it says that it is.
        let own = self.own_in(network.channel.band);
        let place = own.shared(network.channel, [&[], &network.elements]).place;
        self.home = Some(place);
        self.go(place)?;
        self.card.calibrate()?;
        self.card.stop_hearing_less()?;
        self.watch.signal = Average::default();
        self.state.join(network, self.card.wire.now());
        let whose = self.whose();
        self.card.order_addresses(&whose, Why::Changes)
    }

    /// Whether the chip follows the beacons of a network.
    fn set_in(&mut self, network: Option<&Network>) -> Result<(), L::Error> {
        let kind = match network {
            Some(_) => RTW89_NET_TYPE_INFRA,
            None => RTW89_NET_TYPE_NO_LINK,
        };
        self.card.link.net_type = kind as u8;
        self.card.total_sta_assoc = network.is_some().into();
        let interval = network.map_or(0, |network| network.interval);
        self.card.network.beacon_int = if interval == 0 { 100 } else { interval };
        Ok(())
    }

    fn enter(
        &mut self,
        number: u16,
        elements: &[u8],
        has_priorities: bool,
    ) -> Result<(), L::Error> {
        let Some(network) = self.state.enter(self.card.wire.now()) else {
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
            self.card.calibrate()?;
        }
        let is_two = network.channel.band == Band::Two;
        let legacy = network::speeds(&network).all;
        // Those of 802.11b are counted even where there are none.
        let legacy = if is_two { legacy } else { legacy << 4 };
        self.spoken = Some(Spoken::new(legacy, &used, self.antennas(), is_two));
        self.numbers = [0; 17];
        self.state.stay_in(used.place);
        if used.faster.is_some() {
            self.state.send_groups();
        }

        self.number = number;
        self.set_in(Some(&network))?;
        self.card.order_network(!is_two, number)?;
        let whose = self.whose();
        self.card.order_joined(&whose)?;
        self.card.order_addresses(&whose, Why::ComesOrGoes)?;
        self.say_speeds(true)?;
        self.card.hear_less_again()?;
        sure(self.card.update_port()?)?;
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
        const HAS_SHORT_SLOTS: u16 = 1 << 10;
        let is_two = network.channel.band == Band::Two;
        let is_short = !is_two || network.abilities & HAS_SHORT_SLOTS != 0;
        let slot = if is_short { 9 } else { 20 };
        let pause = if is_two { 10 } else { 16 };
        let waits = network::waits(said, has_priorities);
        for (kind, wait) in (0..).zip(waits) {
            let first = u32::from(wait.slots) * slot + pause;
            let least = (u32::from(wait.least) + 1).ilog2();
            let longest = (u32::from(wait.longest) + 1).ilog2();
            let most = u32::from(wait.most) & 0x7FF;
            let word = most << 16 | longest << 12 | least << 8 | first.min(0xFF);
            self.card.order_waits(kind, word)?;
        }
        Ok(())
    }

    fn install(&mut self, key: &Key) -> Result<(), L::Error> {
        if self.state.joined().is_none() {
            return Ok(());
        }
        match key.kind {
            // They are not checked, and they are not believed.
            KeyKind::Management => return Ok(()),
            KeyKind::Pairwise => {
                self.keys.pairwise = Some((key.key, key.number & 3));
                self.keys.used = 0;
            }
            KeyKind::Group => {
                let signing = match key.signing {
                    None => None,
                    Some(signing) => match signing.as_chunks().0 {
                        [ours, ..] => Some(*ours),
                        _ => return Ok(()),
                    },
                };
                self.keys.group[usize::from(key.number & 3)] = Some((key.key, signing));
            }
        }
        self.state.install(key);
        Ok(())
    }

    fn send(&mut self, frame: &[u8], is_protected: bool) -> Result<(), L::Error> {
        let (now, mac) = (self.card.wire.now(), self.mac());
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
        let is_keys = is_of_keys(&frame);
        // The newer ones do not number the others by themselves.
        let counts_all = matches!(self.card.chip.chip_id, RTL8852C | RTL8922A);
        if is_data || counts_all {
            const WITHOUT: usize = 16;
            let which = priority(&frame).filter(|_| is_data);
            let which = which.map_or(WITHOUT, usize::from);
            let number = self.numbers[which];
            self.numbers[which] = (number + 1) & 0xFFF;
            frame[22..24].copy_from_slice(&(number << 4).to_le_bytes());
        }
        if is_protected {
            let Some((key, _)) = &self.keys.pairwise else {
                return Ok(());
            };
            self.keys.used += 1;
            if ccmp::close(key, self.keys.used, &mut frame).is_none() {
                return Ok(());
            }
        }
        let first = first_speed(band);
        // Its network may not listen to those that it does not ask for, but the others are looked for
        // without knowing how they are.
        let needed = match self.state.joined() {
            Some(joined) if frame[0] != kind::PROBE => network::speeds(&joined.network).needed,
            _ => 0,
        };
        let slowest = match needed {
            0 => first,
            _ => first + needed.trailing_zeros() as u16,
        };
        let said = priority(&frame).unwrap_or(0) & 7;
        let queue = match said {
            _ if !is_data => Queue::Management,
            0 | 3 => Queue::Usual,
            1 | 2 => Queue::Background,
            4 | 5 => Queue::Video,
            _ => Queue::Voice,
        };
        let mut way = way(queue, said, slowest);
        way.number = u16::from_le_bytes([frame[22], frame[23]]) >> 4;
        way.is_for_all = frame[4] & 1 != 0;
        way.is_slow = is_keys;
        if is_data && !is_keys && priority(&frame) == Some(0) {
            way.group = self.spoken.as_ref().and_then(Spoken::group);
        }
        let chip = self.card.chip.chip_id;
        let before = air::before_frame(chip, L::WAY, frame.len(), size, &way);
        self.card.wire.send(queue, &before, &frame)
    }

    /// Tells the program with which speeds it can speak to the network.
    fn say_speeds(&mut self, is_new: bool) -> Result<(), L::Error> {
        let signal = self.watch.signal.read();
        match &self.spoken {
            Some(spoken) => {
                let speeds = spoken.worth_trying(signal);
                self.card.order_speeds(&speeds, is_new)
            }
            None => Ok(()),
        }
    }

    fn leave(&mut self) -> Result<(), L::Error> {
        let Some(joined) = self.state.leave() else {
            return Ok(());
        };
        (self.spoken, self.home) = (None, None);
        self.keys = Keys::default();
        for priority in 0..8 {
            self.end_row(priority)?;
        }
        self.watch.signal = Average::default();
        self.number = 0;
        self.set_in(None)?;
        let nobody = self.whose();
        if joined.is_in {
            self.card.order_network(false, 0)?;
            self.card.order_joined(&nobody)?;
        }
        let why = match joined.is_in {
            true => Why::ComesOrGoes,
            false => Why::Changes,
        };
        self.card.order_addresses(&nobody, why)?;
        if joined.is_in {
            sure(self.card.update_port()?)?;
        }
        Ok(())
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
