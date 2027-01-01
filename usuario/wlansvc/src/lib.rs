//! Whoever knows the passwords of the wifi networks: it keeps the profiles, chooses which network to
//! come into and gives the card what it needs. What touches the system is in `main.rs`.

use std::collections::VecDeque;
use wifi::Mac;
use wifi::profile::{Profile, Secret, Security};
use wifi::security::{Kind, Method, Skills};
use wifi::service::{Answer, Notice, Refusal, Request, Status, mode, notice, write_known};
use wifi::station::{Event, Network, Reason, Way};
use wifi_keys::guest::{Guest, Order};

/// The errors of Windows that are given to the programs.
pub mod error {
    pub const GEN_FAILURE: u32 = 31;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const ALREADY_EXISTS: u32 = 183;
    pub const NOT_FOUND: u32 = 1168;
    pub const BAD_PROFILE: u32 = 1206;
    pub const INVALID_STATE: u32 = 5023;
}

/// Why it has not come in, or why it has left (`WLAN_REASON_CODE_*`).
pub mod why {
    pub const FINE: u32 = 0;
    pub const NOT_COMPATIBLE: u32 = 131_073;
    pub const NOT_AVAILABLE: u32 = 163_851;
    pub const CANCELLED: u32 = 229_377;
    pub const REFUSED: u32 = 229_378;
    pub const SILENT: u32 = 229_379;
    pub const WITHOUT_KEYS: u32 = 229_383;
    pub const PUT_OUT: u32 = 229_387;
    pub const CHANGED: u32 = 294_922;
    pub const WRONG_PASSWORD: u32 = 294_932;
}

/// The card, through the kernel. What it is asked to do ends later, with an event.
pub trait Card {
    fn is_on(&self) -> bool;
    fn mac(&self) -> Mac;
    /// Most cards can do everything.
    fn skills(&self) -> Skills {
        Skills::ALL
    }
    fn networks(&self) -> Vec<Network>;
    /// A name makes the hidden network that has it answer.
    fn scan(&mut self, name: &[u8]);
    /// False if the network is no longer there.
    fn join(&mut self, mac: Mac, way: &Way) -> bool;
    fn obey(&mut self, order: Order);
    fn leave(&mut self);
}

/// Where the profiles are kept.
pub trait Store {
    fn load(&mut self) -> Saved;
    /// False if they cannot be kept.
    fn save(&mut self, saved: &Saved) -> bool;
    fn protect(&self, password: &str) -> Option<Vec<u8>>;
    fn unprotect(&self, password: &[u8]) -> Option<String>;
    fn random(&self) -> Random;
}

pub type Random = fn(&mut [u8; 32]) -> bool;

#[derive(Clone, PartialEq, Debug)]
pub struct Saved {
    /// The first ones are preferred. Their passwords are as they are.
    pub profiles: Vec<Profile>,
    pub is_automatic: bool,
}

/// What it has been told to do, or has decided to.
#[derive(Clone)]
struct Goal {
    profile: Profile,
    mode: u32,
    only: Option<Mac>,
    /// How many times it has been looked for.
    searches: u8,
}

struct Current {
    goal: Goal,
    guest: Option<Guest<Random>>,
    /// In WPA3, the network says that the password is wrong.
    has_proof: bool,
    /// It has signed something with the password, and waits to be believed.
    has_signed: bool,
    is_connected: bool,
}

/// A profile that has not been able to come in, and until when it is not tried again on its own.
struct Failed {
    name: String,
    until: u64,
    /// In a row, with a password that does not seem right.
    wrong: u32,
}

pub struct Keeper<C, S> {
    pub card: C,
    pub store: S,
    saved: Saved,
    current: Option<Current>,
    /// It waits for the current one to end, or to find its network.
    next: Option<Goal>,
    /// The user has disconnected: it does not come into any on its own until it is told to.
    is_held: bool,
    failed: Vec<Failed>,
    next_search: u64,
    /// How long the searches wait between them.
    pause: u64,
    notices: VecDeque<Notice>,
    last: u64,
}

const FIRST_PAUSE: u64 = 5_000;
const LONGEST_PAUSE: u64 = 60_000;

/// Whether that profile is of that network, and there is a way of coming in.
fn fits(profile: &Profile, network: &Network) -> bool {
    // The key of WPA2 does not say the password that WPA3 needs.
    let is_key = matches!(&profile.secret, Secret::Plain(key) if key.len() == 64);
    profile.network == network.name
        && profile.security.accepts(network.kind)
        && !(is_key && network.kind == Kind::Password(Method::Sae))
}

/// The higher ones have less noise: a somewhat weaker signal is better there.
fn worth(network: &Network) -> i32 {
    const HIGHER: i32 = 8;
    let is_low = network.channel.band == wifi::Band::Two;
    i32::from(network.signal) + if is_low { 0 } else { HIGHER }
}

fn best(goal: &Goal, networks: &[Network]) -> Option<Network> {
    let fit = networks
        .iter()
        .filter(|one| fits(&goal.profile, one) && goal.only.is_none_or(|only| only == one.mac));
    fit.max_by_key(|one| worth(one)).cloned()
}

fn reason_code(reason: Reason) -> u32 {
    match reason {
        Reason::Asked => why::CANCELLED,
        Reason::Silent => why::SILENT,
        Reason::Refused(_) => why::REFUSED,
        Reason::PutOut(_) => why::PUT_OUT,
        Reason::WrongPassword => why::WRONG_PASSWORD,
        Reason::WithoutKeys => why::WITHOUT_KEYS,
        Reason::Changed => why::CHANGED,
        Reason::Lost => why::NOT_AVAILABLE,
    }
}

fn refuse<T>(error: u32) -> Result<T, Refusal> {
    Err(Refusal { error, reason: 0 })
}

impl<C: Card, S: Store> Keeper<C, S> {
    pub fn new(card: C, mut store: S) -> Self {
        Self {
            card,
            saved: store.load(),
            store,
            current: None,
            next: None,
            is_held: false,
            failed: Vec::new(),
            next_search: 0,
            pause: FIRST_PAUSE,
            notices: VecDeque::new(),
            last: 0,
        }
    }

    /// Those that come after that number, and the number of the last one.
    pub fn notices(&self, after: u64) -> (u64, Vec<Notice>) {
        let first = self.last - self.notices.len() as u64;
        // Another number: of a service that has been closed.
        let after = if after > self.last { first } else { after };
        let skipped = after.saturating_sub(first) as usize;
        let new = self.notices.iter().skip(skipped).cloned();
        (self.last, new.collect())
    }

    fn tell(&mut self, code: u32, reason: u32, goal: Option<&Goal>) {
        const MOST: usize = 128;
        let mut notice = Notice {
            code,
            reason,
            ..Notice::default()
        };
        if let Some(goal) = goal {
            notice.mode = goal.mode;
            notice.profile = goal.profile.name.clone();
            notice.network = goal.profile.network.clone();
            notice.is_secure = goal.profile.security != Security::Open;
        }
        if self.notices.len() == MOST {
            self.notices.pop_front();
        }
        self.notices.push_back(notice);
        self.last += 1;
    }

    /// The card has been turned on or off.
    pub fn switched(&mut self, is_on: bool) {
        self.tell(notice::RADIO, 0, None);
        self.is_held = false;
        if is_on {
            self.hurry();
        } else if let Some(goal) = self.next.take() {
            self.fail(&goal, why::NOT_AVAILABLE, 0);
        }
    }

    pub fn receive(&mut self, event: &Event, now: u64) {
        if let Some(current) = &mut self.current
            && let Some(guest) = &mut current.guest
        {
            for order in guest.receive(event) {
                current.has_signed |= matches!(order, Order::SendKeyMessage(_));
                self.card.obey(order);
            }
        }
        match event {
            Event::Scanned => {
                self.tell(notice::SCAN_COMPLETE, 0, None);
                if self.current.is_none() {
                    self.proceed(now);
                }
            }
            Event::Connected => {
                let Some(current) = &mut self.current else {
                    return;
                };
                current.is_connected = true;
                let goal = current.goal.clone();
                self.failed.retain(|one| one.name != goal.profile.name);
                self.pause = FIRST_PAUSE;
                self.tell(notice::CONNECTION_COMPLETE, why::FINE, Some(&goal));
            }
            Event::Left(reason) => {
                let Some(current) = self.current.take() else {
                    return;
                };
                let code = reason_code(*reason);
                if current.is_connected {
                    let code = if *reason == Reason::Asked {
                        why::FINE
                    } else {
                        code
                    };
                    self.tell(notice::DISCONNECTED, code, Some(&current.goal));
                    self.hurry();
                } else {
                    // The one of WPA2 does not say it: it stops answering, or puts it out.
                    let is_doubt = matches!(reason, Reason::WithoutKeys | Reason::PutOut(_));
                    let is_wrong = is_doubt && current.has_signed && !current.has_proof;
                    let code = if is_wrong { why::WRONG_PASSWORD } else { code };
                    self.fail(&current.goal, code, now);
                }
                if self.next.is_some() {
                    self.proceed(now);
                }
            }
            Event::Proof { .. } | Event::Entered | Event::KeyMessage(_) => {}
        }
    }

    /// It has to be called every now and then, also if nothing happens.
    pub fn tick(&mut self, now: u64) {
        let is_idle = self.current.is_none() && self.next.is_none() && !self.is_held;
        let is_wanted = self.saved.is_automatic && self.has_automatic(now);
        if is_idle && is_wanted && now >= self.next_search && self.card.is_on() {
            self.next_search = now + self.pause;
            self.pause = (self.pause * 2).min(LONGEST_PAUSE);
            self.search();
        }
    }

    fn hurry(&mut self) {
        (self.next_search, self.pause) = (0, FIRST_PAUSE);
    }

    /// Looks around. A hidden network only answers if it is called by its name.
    fn search(&mut self) {
        let hidden = |one: &&Profile| one.is_hidden && one.is_automatic;
        let all = &self.saved.profiles;
        let count = all.iter().filter(hidden).count();
        // One each time.
        let turn = self.last as usize % (count + 1);
        let name = all.iter().filter(hidden).nth(turn);
        let name = name.map_or(Vec::new(), |one| one.network.clone());
        self.card.scan(&name);
    }

    fn may_try(&self, profile: &Profile, now: u64) -> bool {
        let is_failed = |one: &Failed| one.name == profile.name && now < one.until;
        profile.is_automatic && !self.failed.iter().any(is_failed)
    }

    fn has_automatic(&self, now: u64) -> bool {
        let mut all = self.saved.profiles.iter();
        all.any(|one| self.may_try(one, now))
    }

    /// With what there is around, goes on with what it was asked, or chooses.
    fn proceed(&mut self, now: u64) {
        /// The first one may have already begun when it was asked, and without the name.
        const SEARCHES: u8 = 2;
        let networks = self.card.networks();
        if let Some(mut goal) = self.next.take() {
            if let Some(network) = best(&goal, &networks) {
                return self.start(goal, network, now);
            }
            if goal.searches < SEARCHES {
                goal.searches += 1;
                let is_hidden = goal.profile.is_hidden;
                let name = if is_hidden {
                    &goal.profile.network[..]
                } else {
                    b""
                };
                self.card.scan(name);
                self.next = Some(goal);
                return;
            }
            let is_same = |one: &Network| one.name == goal.profile.network;
            let reason = match networks.iter().any(is_same) {
                true => why::NOT_COMPATIBLE,
                false => why::NOT_AVAILABLE,
            };
            self.tell(notice::CONNECTION_START, why::FINE, Some(&goal));
            return self.fail(&goal, reason, now);
        }
        if !self.saved.is_automatic || self.is_held || !self.card.is_on() {
            return;
        }
        let known = self.saved.profiles.iter();
        let found = known.filter(|one| self.may_try(one, now)).find_map(|one| {
            let goal = Goal {
                profile: one.clone(),
                mode: mode::AUTOMATIC,
                only: None,
                searches: 0,
            };
            let network = best(&goal, &networks)?;
            Some((goal, network))
        });
        if let Some((goal, network)) = found {
            self.start(goal, network, now);
        }
    }

    fn start(&mut self, goal: Goal, network: Network, now: u64) {
        self.tell(notice::CONNECTION_START, why::FINE, Some(&goal));
        let mac = network.mac;
        let (guest, way, orders) = match &goal.profile.secret {
            Secret::Plain(password) => {
                let own = self.card.mac();
                let guest = Guest::with_skills(
                    password.as_bytes(),
                    network,
                    own,
                    self.card.skills(),
                    self.store.random(),
                );
                match guest {
                    Ok((guest, way, orders)) => (Some(guest), way, orders),
                    Err(_) => return self.fail(&goal, why::NOT_COMPATIBLE, now),
                }
            }
            _ => (None, Way::Open, Vec::new()),
        };
        if !self.card.join(mac, &way) {
            return self.fail(&goal, why::NOT_AVAILABLE, now);
        }
        self.current = Some(Current {
            goal,
            guest,
            has_proof: matches!(
                way,
                Way::Protected {
                    has_proof: true,
                    ..
                }
            ),
            has_signed: false,
            is_connected: false,
        });
        orders.into_iter().for_each(|order| self.card.obey(order));
    }

    fn fail(&mut self, goal: &Goal, reason: u32, now: u64) {
        const REST: u64 = 30_000;
        self.tell(notice::CONNECTION_FAILED, reason, Some(goal));
        self.tell(notice::CONNECTION_COMPLETE, reason, Some(goal));
        let name = &goal.profile.name;
        let before = self.failed.iter().find(|one| one.name == *name);
        let wrong = match reason {
            why::WRONG_PASSWORD => before.map_or(0, |one| one.wrong) + 1,
            _ => 0,
        };
        // The first time it may be that something has got lost. Insisting more does not make a wrong
        // password right.
        let until = if wrong > 1 { u64::MAX } else { now + REST };
        self.failed.retain(|one| one.name != *name);
        self.failed.push(Failed {
            name: name.clone(),
            until,
            wrong,
        });
        self.next_search = 0;
    }

    fn position(&self, name: &str) -> Result<usize, Refusal> {
        let mut all = self.saved.profiles.iter();
        let found = all.position(|one| one.name == name);
        found.map_or(refuse(error::NOT_FOUND), Ok)
    }

    /// Changes what is kept. If it cannot be written, everything stays as it was.
    fn change(&mut self, what: impl FnOnce(&mut Saved)) -> Result<(), Refusal> {
        let mut new = self.saved.clone();
        what(&mut new);
        if !self.store.save(&new) {
            return refuse(error::GEN_FAILURE);
        }
        self.saved = new;
        Ok(())
    }

    /// One that a program gives, with its password as it is.
    fn read(&self, xml: &str) -> Result<Profile, Refusal> {
        let bad = |reason| Refusal {
            error: error::BAD_PROFILE,
            reason,
        };
        let mut profile = Profile::read(xml).map_err(bad)?;
        if let Secret::Protected(password) = &profile.secret {
            let password = self.store.unprotect(password);
            let password = password.ok_or(bad(wifi::profile::wrong::CHARACTER))?;
            wifi::profile::check_password(&password).map_err(bad)?;
            profile.secret = Secret::Plain(password);
        }
        Ok(profile)
    }

    /// `Notices` does not wait here: whoever calls does.
    pub fn answer(&mut self, request: Request, now: u64) -> Answer {
        match request {
            Request::Status => {
                let current = self.current.as_ref().map(|one| &one.goal);
                let goal = current.or(self.next.as_ref());
                let status = Status {
                    is_automatic: self.saved.is_automatic,
                    mode: goal.map_or(mode::PROFILE, |goal| goal.mode),
                    profile: goal.map_or(String::new(), |goal| goal.profile.name.clone()),
                    last: self.last,
                };
                return Ok(status.write());
            }
            Request::Profiles => {
                return Ok(write_known(self.saved.profiles.iter()));
            }
            Request::Profile { name, is_plain } => {
                let mut profile = self.saved.profiles[self.position(&name)?].clone();
                if let (Secret::Plain(password), false) = (&profile.secret, is_plain) {
                    let password = self.store.protect(password);
                    let password = password.map_or(refuse(error::GEN_FAILURE), Ok)?;
                    profile.secret = Secret::Protected(password);
                }
                return Ok(profile.write().into_bytes());
            }
            Request::SetProfile { xml, overwrites } => {
                let profile = self.read(&xml)?;
                let place = self.position(&profile.name).ok();
                if place.is_some() && !overwrites {
                    return refuse(error::ALREADY_EXISTS);
                }
                let name = profile.name.clone();
                self.change(|saved| match place {
                    Some(place) => saved.profiles[place] = profile,
                    None => saved.profiles.insert(0, profile),
                })?;
                self.failed.retain(|one| one.name != name);
                self.hurry();
                self.tell(notice::PROFILE_CHANGE, 0, None);
            }
            Request::DeleteProfile(name) => {
                let place = self.position(&name)?;
                self.change(|saved| _ = saved.profiles.remove(place))?;
                self.tell(notice::PROFILE_CHANGE, 0, None);
                self.next.take_if(|goal| goal.profile.name == name);
                let current = self.current.as_ref();
                if current.is_some_and(|one| one.goal.profile.name == name) {
                    self.card.leave();
                }
            }
            Request::RenameProfile { old, new } => {
                let place = self.position(&old)?;
                if !(1..=255).contains(&new.encode_utf16().count()) {
                    return refuse(error::INVALID_PARAMETER);
                }
                if self.position(&new).is_ok_and(|other| other != place) {
                    return refuse(error::ALREADY_EXISTS);
                }
                self.change(|saved| saved.profiles[place].name.clone_from(&new))?;
                self.failed.retain(|one| one.name != old);
                if let Some(current) = &mut self.current
                    && current.goal.profile.name == old
                {
                    current.goal.profile.name = new;
                }
                self.tell(notice::PROFILE_RENAMED, 0, None);
            }
            Request::SetPosition { name, position } => {
                let (from, to) = (self.position(&name)?, position as usize);
                if to >= self.saved.profiles.len() {
                    return refuse(error::INVALID_PARAMETER);
                }
                self.change(|saved| {
                    let profile = saved.profiles.remove(from);
                    saved.profiles.insert(to, profile);
                })?;
                self.tell(notice::PROFILE_CHANGE, 0, None);
            }
            Request::Connect {
                profile,
                is_temporary,
                only,
            } => {
                let (profile, mode) = match is_temporary {
                    true => (self.read(&profile)?, mode::TEMPORARY),
                    false => {
                        let place = self.position(&profile)?;
                        (self.saved.profiles[place].clone(), mode::PROFILE)
                    }
                };
                if !self.card.is_on() {
                    return refuse(error::INVALID_STATE);
                }
                self.is_held = false;
                self.next = Some(Goal {
                    profile,
                    mode,
                    only,
                    searches: 0,
                });
                match self.current {
                    // It goes on when that one ends.
                    Some(_) => self.card.leave(),
                    None => self.proceed(now),
                }
            }
            Request::Disconnect => {
                self.is_held = true;
                self.next = None;
                if self.current.is_some() {
                    self.card.leave();
                }
            }
            Request::SetAutomatic(is_automatic) => {
                self.change(|saved| saved.is_automatic = is_automatic)?;
                self.is_held = false;
                self.hurry();
                let code = match is_automatic {
                    true => notice::AUTOMATIC_ON,
                    false => notice::AUTOMATIC_OFF,
                };
                self.tell(code, 0, None);
            }
            Request::Notices(after) => {
                let (last, notices) = self.notices(after);
                return Ok(wifi::service::write_notices(last, &notices));
            }
        }
        Ok(Vec::new())
    }
}
