//! Wifi: what the library of the same name does, with the card that there is. The network uses it as
//! any other card. The passwords are not here: a service has them, `wlansvc.exe`, which is told what
//! happens and answers what has to be done.

mod atheros;
mod broadcom;
mod intel;
mod marvell;
mod mediatek;
mod mediatek_7601;
mod mediatek_old;
mod port;
mod qualcomm;
mod qualcomm_ax;
mod ralink;
pub mod real;
mod realtek;
mod realtek_ax;
pub mod slot;
pub mod tests;

use crate::kept;
use crate::limine;
use crate::net::{self, Mac, Nic};
use crate::power;
use crate::process::{self, UserThread};
use crate::report;
use crate::scheduler::{self, TICKS_PER_SECOND, WaitFor, ticks};
use crate::second::Second;
use crate::sync::Mutex;
use ::wifi::Band;
use ::wifi::element::{self, kind as piece};
use ::wifi::security::{Kind, Method, Skills};
use ::wifi::station::{
    Action, Event, Key, KeyKind, Network, Reason, State as Moment, Station, Way,
};
use ::wifi::wire::Report;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    Status, Traffic, WifiEvent, WifiInformation, WifiJoin, WifiKey, WifiNetwork, integrity, wifi,
};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use port::Port;

type Result<T = ()> = core::result::Result<T, Status>;

/// Like that of the network.
const PRIORITY: u8 = 16;
/// Where what has been chosen is kept.
const NAME: &str = "wifi";
const SERVICE: &str = r"C:\Windows\System32\wlansvc.exe";

/// What each card has to know how to do. The real ones may take a few milliseconds.
pub trait Card: Send {
    fn name(&self) -> &'static str;
    fn mac(&self) -> Mac;
    /// The elements that say what it can do, in each band.
    fn abilities(&self) -> Vec<(Band, Vec<u8>)>;
    /// What it can do about how a network is protected.
    fn skills(&self) -> Skills {
        Skills::ALL
    }
    /// It comes in by itself, and that takes it a while.
    fn is_slow(&self) -> bool {
        false
    }
    fn receive(&mut self) -> Vec<Report>;
    fn perform(&mut self, action: &Action);
    /// It has been unplugged, or no longer works.
    fn is_gone(&self) -> bool {
        false
    }
}

struct State {
    station: Station,
    skills: Skills,
    mac: Mac,
    /// The user wants it to be on.
    is_on: bool,
    /// The network it was in the last time that it was told, if it was in one. It is also left and
    /// entered from outside the thread of the card.
    told: Option<(Mac, u64)>,
    /// How many times it has gone into one.
    entries: u64,
    /// What the network has not read yet.
    arrived: VecDeque<Vec<u8>>,
    traffic: Traffic,
    /// What the service has not read yet.
    events: VecDeque<WifiEvent>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// They change when there is something for the card or for the service. Their address is also the
/// wait key.
static WORK: AtomicU64 = AtomicU64::new(0);
static NEWS: AtomicU64 = AtomicU64::new(0);
/// Whether it has to be on, if that has not been written yet.
static IS_PENDING: AtomicBool = AtomicBool::new(false);
static IS_ON: AtomicBool = AtomicBool::new(true);
/// How many cards there have been, and whether someone takes care of the service.
static CARDS: AtomicU64 = AtomicU64::new(0);
static IS_KEPT: Mutex<bool> = Mutex::new(false);

fn now() -> u64 {
    ticks() * 1000 / TICKS_PER_SECOND
}

fn notify(what: &AtomicU64) {
    what.fetch_add(1, Relaxed);
    scheduler::wake(what.as_ptr() as usize);
}

/// Looks for a card. Returns its name and its address, and the serial port if it is not on it. The
/// disk and the network have to be there already.
pub fn init(serial: Option<Second>) -> (Option<(&'static str, Mac)>, Option<Second>) {
    let card = match serial.map(Port::find) {
        Some(Ok(card)) => card,
        Some(Err(serial)) => return (None, Some(serial)),
        None => return (None, None),
    };
    let found = (card.name(), card.mac());
    match plug(Box::new(card)) {
        true => (Some(found), None),
        false => (None, None),
    }
}

/// Whether there is a card.
pub fn is_there() -> bool {
    STATE.lock().is_some()
}

/// Starts to use a card. False if there is already one, or no memory for it.
pub fn plug(mut card: Box<dyn Card>) -> bool {
    let (mac, skills) = (card.mac(), card.skills());
    let station = Station::new(mac, card.abilities());
    let new = State {
        station: station.with_skills(skills).with_slow_entry(card.is_slow()),
        skills,
        mac,
        is_on: match IS_PENDING.load(Relaxed) {
            true => IS_ON.load(Relaxed),
            false => kept::read(NAME).is_none_or(|numbers| numbers != [0]),
        },
        told: None,
        entries: 0,
        arrived: VecDeque::new(),
        traffic: Traffic::default(),
        events: VecDeque::new(),
    };
    {
        let mut state = STATE.lock();
        if state.is_some() {
            return false;
        }
        *state = Some(new);
    }
    CARDS.fetch_add(1, Relaxed);
    // With a cable as well, only the cable is used: there is a single card for the network.
    net::attach(Box::new(Wireless { mac }));
    let leave = || {
        // The network goes first: otherwise it would keep this one when there is another.
        net::detach(net::Owner::Wireless);
        *STATE.lock() = None;
        // Whoever was waiting for something of it, no longer does.
        notify(&NEWS);
    };
    let serving = scheduler::spawn("wifi", PRIORITY, move || {
        while serve(&mut *card) {}
        leave();
    });
    if serving.is_err() {
        leave();
        return false;
    }
    if !limine::command_line().starts_with("prueba=") {
        // Without it, no network with a password can be used.
        let mut is_kept = IS_KEPT.lock();
        if !*is_kept {
            *is_kept = scheduler::spawn("wlansvc", scheduler::NORMAL, keep_service).is_ok();
        }
    }
    true
}

/// Searches once and returns how many access points there are in 2.4 GHz and in 5 GHz. `None` if it is
/// off or does not finish.
pub fn look_around() -> Option<[usize; 2]> {
    /// In milliseconds. A card may take several seconds.
    const PATIENCE: u64 = 20_000;
    control(wifi::SCAN, 0, &[]).ok()?;
    let start = now();
    while information().is_scanning != 0 {
        if now() - start >= PATIENCE {
            return None;
        }
        scheduler::sleep_ms(50);
    }
    let state = STATE.lock();
    let all = state.as_ref()?.station.networks();
    let count = |band| all.iter().filter(|one| one.channel.band == band).count();
    Some([count(Band::Two), count(Band::Five)])
}

/// Opens the service again each time it closes, while there is a card. It stops if it closes right
/// after opening: it has failed, and would do so again.
fn keep_service() {
    const TOO_SOON: u64 = 10 * TICKS_PER_SECOND;
    loop {
        {
            let mut is_kept = IS_KEPT.lock();
            if !is_there() {
                *is_kept = false;
                return;
            }
        }
        let (start, card) = (ticks(), CARDS.load(Relaxed));
        let result = process::run(SERVICE, "", false, integrity::HIGH);
        // It is one of the programs that are closed.
        if power::is_ending() {
            return;
        }
        // Without a card it also closes, as it should.
        let is_same = is_there() && CARDS.load(Relaxed) == card;
        if is_same && ticks() - start < TOO_SOON {
            // It is tried again with the next card.
            *IS_KEPT.lock() = false;
            crate::println!("Wifi: el servicio se ha cerrado nada más abrirse: {result:x?}");
            return;
        }
    }
}

/// A turn. False if there is no longer a card.
fn serve(card: &mut dyn Card) -> bool {
    let seen = WORK.load(Relaxed);
    let reports = card.receive();
    if card.is_gone() {
        return false;
    }
    let (mut actions, mut news, mut link) = (Vec::new(), false, None);
    let mut story = Vec::new();
    if let Some(state) = STATE.lock().as_mut() {
        let now = now();
        for report in reports {
            state.receive(report, now);
        }
        state.station.tick(now);
        actions.extend(core::iter::from_fn(|| state.station.next_action()));
        while let Some(event) = state.station.next_event() {
            state.entries += u64::from(matches!(event, Event::Connected));
            story.extend(tell_story(&event));
            state.tell(describe(&event));
            news = true;
        }
        let own = state.station.current().filter(|_| state.is_up());
        let own = own.map(|network| (network.mac, state.entries));
        if state.told != own {
            // What arrived before is of the other one.
            state.arrived.clear();
            state.told = own;
            link = Some(own.is_some());
        }
    }
    if report::is_on() {
        for action in &actions {
            if let Action::Join(network) = action {
                let (channel, signal) = (network.channel, network.signal);
                let (band, number, kind) = (channel.band, channel.number, &network.kind);
                crate::println!(
                    "Wifi: va a entrar en una red: {band:?}, canal {number}, {kind:?}, {signal} dBm"
                );
            }
        }
        story.iter().for_each(|one| crate::println!("Wifi: {one}"));
    }
    actions.iter().for_each(|action| card.perform(action));
    if news {
        notify(&NEWS);
    }
    // The network looks at the card with its own lock: this one must not be held.
    if let Some(is_up) = link {
        net::link_changed(net::Owner::Wireless, is_up);
    }
    let next = ticks() + 1;
    let key = WaitFor::Key(WORK.as_ptr() as usize);
    scheduler::block(key, Some(next), || {
        ticks() < next && WORK.load(Relaxed) == seen
    });
    true
}

impl State {
    fn is_up(&self) -> bool {
        self.station.state() == Moment::Connected
    }

    fn receive(&mut self, report: Report, now: u64) {
        /// Frames that wait to be read by the network, which does it on every tick.
        const MOST: usize = 1024;
        match report {
            Report::Hello(_) => {}
            Report::Scanned => self.station.scanned(now),
            Report::Lost => self.station.lost(),
            Report::Frame(frame, heard) => {
                let (arrived, traffic) = (&mut self.arrived, &mut self.traffic);
                self.station.receive(&frame, heard, now, |ethernet| {
                    if arrived.len() < MOST {
                        traffic.received += 1;
                        traffic.received_bytes += ethernet.len() as u64;
                        arrived.push_back(ethernet.into());
                    }
                });
            }
        }
    }

    /// If nobody reads them, the oldest ones are lost.
    fn tell(&mut self, event: WifiEvent) {
        const MOST: usize = 64;
        if self.events.len() == MOST {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
}

fn event(kind: u32, a: u32, b: u32, data: &[u8]) -> WifiEvent {
    let mut event = WifiEvent {
        kind,
        a,
        b,
        size: data.len().min(wifi::LONGEST) as u32,
        data: [0; wifi::LONGEST],
    };
    let size = event.size as usize;
    event.data[..size].copy_from_slice(&data[..size]);
    event
}

/// How coming into a network goes, for the records of a real computer: nothing in it says which one
/// it is.
fn tell_story(what: &Event) -> Option<String> {
    Some(match what {
        Event::Scanned => return None,
        Event::Proof { step, status, .. } => {
            format!("la red contesta a WPA3, paso {step}, estado {status}")
        }
        Event::Entered => "la red acepta este ordenador, y faltan las claves".into(),
        Event::KeyMessage(message) => {
            format!("llega un mensaje de claves de {} bytes", message.len())
        }
        Event::Connected => "está dentro de la red".into(),
        Event::Left(reason) => format!("está fuera de la red: {reason:?}"),
    })
}

fn describe(what: &Event) -> WifiEvent {
    match what {
        Event::Scanned => event(wifi::SCANNED, 0, 0, &[]),
        Event::Proof { step, status, body } => {
            event(wifi::PROOF, (*step).into(), (*status).into(), body)
        }
        Event::Entered => event(wifi::ENTERED, 0, 0, &[]),
        Event::KeyMessage(message) => event(wifi::KEY_MESSAGE, 0, 0, message),
        Event::Connected => event(wifi::JOINED, 0, 0, &[]),
        Event::Left(reason) => {
            let (reason, number) = match *reason {
                Reason::Asked => (wifi::ASKED, 0),
                Reason::Silent => (wifi::SILENT, 0),
                Reason::Refused(number) => (wifi::REFUSED, number),
                Reason::PutOut(number) => (wifi::PUT_OUT, number),
                Reason::WrongPassword => (wifi::WRONG_PASSWORD, 0),
                Reason::WithoutKeys => (wifi::WITHOUT_KEYS, 0),
                Reason::Changed => (wifi::CHANGED, 0),
                Reason::Lost => (wifi::LOST, 0),
            };
            event(wifi::LEFT, reason, number.into(), &[])
        }
    }
}

/// What the network sees.
struct Wireless {
    mac: Mac,
}

impl Nic for Wireless {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        let state = STATE.lock();
        state.as_ref().map_or(Traffic::default(), |one| one.traffic)
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        let mut state = STATE.lock();
        let frame = state.as_mut().and_then(|state| state.arrived.pop_front());
        let is_there = frame.is_some();
        if let Some(frame) = frame {
            *target = frame;
        }
        is_there
    }

    fn send(&mut self, frame: &[u8]) {
        let is_sent = STATE.lock().as_mut().is_some_and(|state| {
            let is_sent = state.station.send(frame);
            if is_sent {
                state.traffic.sent += 1;
                state.traffic.sent_bytes += frame.len() as u64;
            }
            is_sent
        });
        if is_sent {
            notify(&WORK);
        }
    }

    fn is_wireless(&self) -> bool {
        true
    }

    fn is_up(&self) -> bool {
        STATE.lock().as_ref().is_some_and(State::is_up)
    }
}

// What the programs ask.

pub fn information() -> WifiInformation {
    let state = STATE.lock();
    let Some(State {
        station,
        skills,
        mac,
        is_on,
        ..
    }) = state.as_ref()
    else {
        return WifiInformation::default();
    };
    WifiInformation {
        is_present: 1,
        is_on: (*is_on).into(),
        state: match station.state() {
            Moment::Out => wifi::OUT,
            Moment::Proving => wifi::PROVING,
            Moment::Asking => wifi::ASKING,
            Moment::Waiting => wifi::WAITING,
            Moment::Connected => wifi::CONNECTED,
        },
        is_scanning: station.is_scanning().into(),
        mac: *mac,
        network: station.current().map_or([0; 6], |network| network.mac),
        lacks_proof: match (skills.has_proof, skills.doubts_proof) {
            (false, _) => 1,
            (true, true) => 2,
            (true, false) => 0,
        },
        lacks_protection: (!skills.protects).into(),
    }
}

/// The first ones, and how many there are.
pub fn networks(most: usize) -> (Vec<WifiNetwork>, usize) {
    let state = STATE.lock();
    let Some(state) = state.as_ref().filter(|state| state.is_on) else {
        return (Vec::new(), 0);
    };
    let (all, now) = (state.station.networks(), now());
    let first = all.iter().take(most);
    (first.map(|one| picture(one, now)).collect(), all.len())
}

fn picture(network: &Network, now: u64) -> WifiNetwork {
    let mut picture = WifiNetwork {
        mac: network.mac,
        band: network.channel.band as u8,
        channel: network.channel.number,
        kind: match network.kind {
            Kind::Open => wifi::IS_OPEN,
            Kind::Password(Method::Password) => wifi::IS_PASSWORD,
            Kind::Password(Method::PasswordSha256) => wifi::IS_PASSWORD_SHA256,
            Kind::Password(Method::Sae) => wifi::IS_SAE,
            Kind::Enhanced => wifi::IS_ENHANCED,
            Kind::Company => wifi::IS_COMPANY,
            Kind::Old => wifi::IS_OLD,
            Kind::Unknown => wifi::IS_UNKNOWN,
        },
        signal: network.signal.into(),
        abilities: network.abilities,
        interval: network.interval,
        age: now.saturating_sub(network.seen).min(u32::MAX.into()) as u32,
        name_size: network.name.len() as u32,
        ..WifiNetwork::default()
    };
    // No name has more than 32 bytes.
    picture.name[..network.name.len()].copy_from_slice(&network.name);
    let is_needed = |kind| [piece::SECURITY, piece::MORE_SECURITY].contains(&kind);
    let all = || element::read(&network.elements);
    let needed = all().filter(|one| is_needed(one.kind));
    let mut kept: usize = needed.map(|one| one.whole.len()).sum();
    let mut size = 0;
    for one in all() {
        let own = one.whole.len();
        if is_needed(one.kind) {
            kept -= own;
        }
        if size + own + kept <= picture.elements.len() {
            picture.elements[size..size + own].copy_from_slice(one.whole);
            size += own;
        }
    }
    picture.elements_size = size as u32;
    picture
}

fn read<T: Copy>(data: &[u8]) -> Result<T> {
    if data.len() != size_of::<T>() {
        return Err(Status::INVALID_PARAMETER);
    }
    // SAFETY: it is of that size, and it is only used with structures of integers.
    Ok(unsafe { data.as_ptr().cast::<T>().read_unaligned() })
}

pub fn control(action: u32, value: u64, data: &[u8]) -> Result {
    let mut guard = STATE.lock();
    let state = guard.as_mut().ok_or(Status::INVALID_DEVICE_REQUEST)?;
    let now = now();
    if action == wifi::POWER {
        let is_on = value != 0;
        if core::mem::replace(&mut state.is_on, is_on) != is_on {
            // Whoever connects again is told apart from a network that has been lost.
            state.station.leave();
            state.tell(event(wifi::SWITCHED, is_on.into(), 0, &[]));
            drop(guard);
            IS_ON.store(is_on, Relaxed);
            IS_PENDING.store(true, Relaxed);
            kept::changed();
            notify(&NEWS);
            notify(&WORK);
        }
        return Ok(());
    }
    if !state.is_on {
        return Err(Status::INVALID_DEVICE_STATE);
    }
    let station = &mut state.station;
    match action {
        wifi::SCAN if data.len() <= 32 => station.scan(data),
        wifi::JOIN => {
            let join: WifiJoin = read(data)?;
            let asked = join.asked.get(..join.asked_size.into());
            let asked = asked.ok_or(Status::INVALID_PARAMETER)?;
            let way = match asked {
                [] => Way::Open,
                _ => Way::Protected {
                    asked: asked.into(),
                    has_proof: join.has_proof != 0,
                },
            };
            if !station.join(join.mac, way, now) {
                return Err(Status::NOT_FOUND);
            }
        }
        wifi::PROVE => station.prove(value as u16, (value >> 16) as u16, data, now),
        wifi::PROVED => station.proved(now),
        wifi::SEND_KEY_MESSAGE => station.send_key_message(data),
        wifi::INSTALL => {
            let key: WifiKey = read(data)?;
            let kinds = [KeyKind::Pairwise, KeyKind::Group, KeyKind::Management];
            let kind = kinds.get(usize::from(key.kind));
            station.install(Key {
                kind: *kind.ok_or(Status::INVALID_PARAMETER)?,
                number: key.number,
                key: key.key,
                signing: (key.is_old != 0).then_some(key.signing),
                sequence: key.sequence,
            });
        }
        wifi::OPEN => station.open(),
        wifi::LEAVE => station.give_up(match value as u32 & 0xFFFF {
            wifi::ASKED => Reason::Asked,
            wifi::REFUSED => Reason::Refused((value >> 16) as u16),
            wifi::WRONG_PASSWORD => Reason::WrongPassword,
            wifi::WITHOUT_KEYS => Reason::WithoutKeys,
            wifi::CHANGED => Reason::Changed,
            _ => return Err(Status::INVALID_PARAMETER),
        }),
        _ => return Err(Status::INVALID_PARAMETER),
    }
    drop(guard);
    notify(&WORK);
    Ok(())
}

/// The next thing that happens, or `TIMEOUT`.
pub fn wait(thread: &UserThread, until: Option<u64>) -> Result<WifiEvent> {
    loop {
        let seen = NEWS.load(Relaxed);
        {
            let mut state = STATE.lock();
            let state = state.as_mut().ok_or(Status::INVALID_DEVICE_REQUEST)?;
            if let Some(event) = state.events.pop_front() {
                return Ok(event);
            }
        }
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        if until.is_some_and(|until| ticks() >= until) {
            return Err(Status::TIMEOUT);
        }
        let key = WaitFor::Key(NEWS.as_ptr() as usize);
        scheduler::block(key, until, || {
            NEWS.load(Relaxed) == seen && !thread.is_doomed()
        });
    }
}

/// Writes whether it has to be on.
pub fn save() {
    if IS_PENDING.swap(false, Relaxed) {
        let is_on = IS_ON.load(Relaxed);
        // Without a disk, or with a full one, the next time it is on.
        _ = kept::write(NAME, &[is_on.into()]);
    }
}
