//! Notices of changes (WNF). A name has some data and a stamp that grows each time it changes, and
//! the programs that subscribe to it are told, whether or not whoever writes it is running.

use crate::process::Process;
use crate::sync::Mutex;
use crate::wait::Event;
use crate::{kept, security};
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::access::{self, Rules};
use comun::notification::{
    DATA_CHANGED, Delivery, Guid, LARGEST, NUMBERS, Name, known, lifetime, question, scope,
};
use comun::nt::{Status, integrity};
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

type Result<T = ()> = core::result::Result<T, Status>;

/// The rights of a name.
mod right {
    pub const READ: u32 = 1;
    pub const WRITE: u32 = 2;
    pub const DELETE: u32 = 0x1_0000;
    pub const ALL: u32 = 0x1F_0003;
}

/// Where the permanent names and their data are kept.
const FILE: &str = "avisos";
/// Of the names that programs create.
const MOST_NAMES: usize = 16 << 10;

#[derive(Default)]
struct Instance {
    stamp: u32,
    data: Vec<u8>,
}

struct State {
    /// It is told to whoever subscribes. It is not known whether Windows looks at the one that is given
    /// afterwards, so it is not looked at.
    type_id: Option<Guid>,
    largest: u32,
    /// In a single block. Empty if everybody can use it.
    descriptor: Vec<u8>,
    /// Who created it, if it goes away with it.
    owner: Option<Weak<Process>>,
    /// By `place`.
    instances: BTreeMap<u64, Instance>,
}

struct Subscription {
    process: Weak<Process>,
    process_id: u64,
    name: u64,
    place: u64,
    /// The last one that it has been given.
    seen: u32,
    /// It has not been given what there is now.
    is_pending: bool,
    /// It has been given something, and has not said yet that it has dealt with it.
    is_busy: bool,
}

struct All {
    names: BTreeMap<u64, State>,
    subscriptions: BTreeMap<u64, Subscription>,
    events: BTreeMap<u64, (Weak<Process>, Arc<Event>)>,
    next_number: u32,
    next_subscription: u64,
}

static ALL: Mutex<All> = Mutex::new(All {
    names: BTreeMap::new(),
    subscriptions: BTreeMap::new(),
    events: BTreeMap::new(),
    next_number: 1,
    next_subscription: 1,
});
static IS_LOADED: AtomicBool = AtomicBool::new(false);
static HAS_CHANGED: AtomicBool = AtomicBool::new(false);

fn is_alive(process: &Weak<Process>) -> bool {
    process.upgrade().is_some_and(|one| !one.is_finished())
}

fn map_generic(rights: u32) -> u32 {
    use comun::nt::rights::{GENERIC, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE};
    let mut mapped = rights & !GENERIC;
    for (generic, meaning) in [
        (GENERIC_READ, right::READ),
        (GENERIC_WRITE, right::WRITE),
        (GENERIC_ALL, right::ALL),
    ] {
        if rights & generic != 0 {
            mapped |= meaning;
        }
    }
    mapped
}

impl State {
    /// One of the parts of its descriptor.
    fn part(&self, at: usize) -> Option<&[u8]> {
        let place = u32::from_le_bytes(*self.descriptor.get(at..)?.first_chunk()?);
        self.descriptor.get(place as usize..).filter(|_| place != 0)
    }

    /// Whether the current thread has that right.
    fn check(&self, process: &Arc<Process>, wanted: u32) -> Result {
        const OWNER: usize = 4;
        const LABELS: usize = 12;
        const LIST: usize = 16;
        let is_own = |owner: &Weak<Process>| Weak::ptr_eq(owner, &Arc::downgrade(process));
        if self.owner.as_ref().is_some_and(is_own) {
            return Ok(());
        }
        let by = security::who();
        let labels = self.part(LABELS).and_then(access::rules_of);
        let mut labels = Rules(labels.unwrap_or_default());
        let label = labels.find(|rule| rule.kind == access::LABEL);
        let needed = label.and_then(|rule| access::level_of(rule.who));
        // As with everything else, nobody writes what belongs to a higher level.
        if wanted != right::READ && by.level < needed.unwrap_or(integrity::MEDIUM) {
            return Err(Status::ACCESS_DENIED);
        }
        let container = security::container();
        let granted = match self.part(LIST) {
            Some(list) => {
                let rules = access::rules_of(list).ok_or(Status::INVALID_ACL)?;
                let owner = self.part(OWNER).and_then(access::sid).unwrap_or_default();
                let own = access::granted(Rules(rules), owner, by.identity(), map_generic);
                container.map_or(own, |container| {
                    own & container.what().granted(Rules(rules), map_generic)
                })
            }
            None => right::ALL,
        };
        match granted & wanted == wanted {
            true => Ok(()),
            false => Err(Status::ACCESS_DENIED),
        }
    }
}

/// Which of the data of a name the current thread sees. There is only one session.
fn place(name: u64, process: &Process) -> u64 {
    match Name::read(name).map(|name| name.scope) {
        Some(scope::PROCESS) => process.id,
        Some(scope::USER) => user_number(),
        _ => 0,
    }
}

/// That of the user of the current thread: 0 for the one that windrost comes with, 1 for the system,
/// and for the others, that with which their identifier ends, which is higher.
fn user_number() -> u64 {
    let who = security::who();
    match who.identity().user {
        _ if who.level >= integrity::SYSTEM => 1,
        access::USER => 0,
        user => user
            .last_chunk()
            .map_or(0, |last| u32::from_le_bytes(*last))
            .into(),
    }
}

impl All {
    /// Takes out what programs that are no longer there have left.
    fn clean(&mut self) {
        let is_left = |state: &State| state.owner.as_ref().is_none_or(is_alive);
        self.names.retain(|_, state| is_left(state));
        self.subscriptions.retain(|_, one| is_alive(&one.process));
        self.events.retain(|_, (process, _)| is_alive(process));
    }

    fn find(&mut self, name: u64) -> Result<&mut State> {
        let state = self.names.get_mut(&name);
        state.ok_or(Status::OBJECT_NAME_NOT_FOUND)
    }

    fn wake(&self, process_id: u64) {
        if let Some((_, event)) = self.events.get(&process_id) {
            event.set(true);
        }
    }

    fn changed(&mut self, name: u64, place: u64) {
        let mut told = Vec::new();
        for one in self.subscriptions.values_mut() {
            if one.name == name && one.place == place {
                one.is_pending = true;
                told.push(one.process_id);
            }
        }
        told.into_iter().for_each(|process| self.wake(process));
    }
}

/// Something that is kept on disk is no longer as it was.
fn keep(name: u64) {
    if Name::read(name).is_some_and(|name| name.lifetime == lifetime::PERMANENT) {
        HAS_CHANGED.store(true, SeqCst);
        kept::changed();
    }
}

/// Everything, without what is gone and with what was on disk.
fn all() -> impl core::ops::DerefMut<Target = All> {
    if !IS_LOADED.load(SeqCst) {
        let saved = kept::read(FILE).unwrap_or_default();
        let mut all = ALL.lock();
        if !IS_LOADED.swap(true, SeqCst) {
            // If the file is wrong, only what is read until then is there.
            _ = load(&mut all, &mut saved.into_iter());
            let off = Instance {
                stamp: 1,
                data: Vec::from(0_u32.to_le_bytes()),
            };
            let quiet = State {
                type_id: None,
                largest: 4,
                descriptor: Vec::new(),
                owner: None,
                instances: BTreeMap::from([(0, off)]),
            };
            all.names.insert(known::QUIET_HOURS, quiet);
        }
    }
    let mut all = ALL.lock();
    all.clean();
    all
}

// --- On disk ---

fn load(all: &mut All, from: &mut impl Iterator<Item = u32>) -> Option<()> {
    const MOST: usize = 64 << 10;
    fn bytes(from: &mut impl Iterator<Item = u32>) -> Option<Vec<u8>> {
        let size = from.next()? as usize;
        if size > MOST {
            return None;
        }
        let mut bytes = Vec::with_capacity(size.next_multiple_of(4));
        for _ in 0..size.div_ceil(4) {
            bytes.extend_from_slice(&from.next()?.to_le_bytes());
        }
        bytes.truncate(size);
        Some(bytes)
    }
    loop {
        let name = u64::from(from.next()?) | u64::from(from.next()?) << 32;
        let largest = from.next()?;
        let type_id = Guid::try_from(bytes(from)?).ok();
        let descriptor = bytes(from)?;
        let mut instances = BTreeMap::new();
        for _ in 0..from.next()? {
            let place = from.next()?.into();
            let (stamp, data) = (from.next()?, bytes(from)?);
            instances.insert(place, Instance { stamp, data });
        }
        let facts = Name::read(name).filter(|one| one.lifetime == lifetime::PERMANENT)?;
        all.next_number = all.next_number.max(facts.number + 1);
        let state = State {
            type_id,
            largest,
            descriptor,
            owner: None,
            instances,
        };
        all.names.insert(name, state);
    }
}

fn add_bytes(to: &mut Vec<u32>, bytes: &[u8]) {
    to.push(bytes.len() as u32);
    for four in bytes.chunks(4) {
        let mut whole = [0; 4];
        whole[..four.len()].copy_from_slice(four);
        to.push(u32::from_le_bytes(whole));
    }
}

/// Writes the permanent names, if any has changed.
pub fn save() {
    if !HAS_CHANGED.swap(false, SeqCst) {
        return;
    }
    let mut numbers = Vec::new();
    {
        let all = ALL.lock();
        for (&name, state) in &all.names {
            let Some(facts) = Name::read(name) else {
                continue;
            };
            if facts.lifetime != lifetime::PERMANENT {
                continue;
            }
            numbers.extend([name as u32, (name >> 32) as u32, state.largest]);
            add_bytes(&mut numbers, state.type_id.as_ref().map_or(&[], |id| id));
            add_bytes(&mut numbers, &state.descriptor);
            // The data of a process does not mean anything the next time.
            let is_kept = facts.is_kept && facts.scope != scope::PROCESS;
            let count = if is_kept { state.instances.len() } else { 0 };
            numbers.push(count as u32);
            for (&place, one) in state.instances.iter().take(count) {
                numbers.extend([place as u32, one.stamp]);
                add_bytes(&mut numbers, &one.data);
            }
        }
    }
    if kept::write(FILE, &numbers).is_err() {
        // It is tried again the next time that something changes, or when powering off.
        HAS_CHANGED.store(true, SeqCst);
    }
}

// --- What is asked ---

pub struct Wanted {
    pub lifetime: u32,
    pub scope: u32,
    pub is_kept: bool,
    pub largest: u32,
    pub type_id: Option<Guid>,
    pub descriptor: Vec<u8>,
}

pub fn create(process: &Arc<Process>, new: Wanted) -> Result<u64> {
    let is_known = matches!(
        new.lifetime,
        lifetime::PERMANENT | lifetime::PERSISTENT | lifetime::TEMPORARY
    );
    let is_wrong = !is_known
        || new.scope > scope::PHYSICAL_MACHINE
        || new.largest > LARGEST
        || new.is_kept && new.lifetime != lifetime::PERMANENT;
    if is_wrong {
        return Err(Status::INVALID_PARAMETER);
    }
    let is_temporary = new.lifetime == lifetime::TEMPORARY;
    if !is_temporary {
        security::need(comun::privilege::CREATE_PERMANENT)?;
    }
    let name = {
        let mut all = all();
        if all.names.len() >= MOST_NAMES {
            return Err(Status::INSUFFICIENT_RESOURCES);
        }
        let name = loop {
            let number = all.next_number % NUMBERS;
            all.next_number = number + 1;
            let name = Name {
                lifetime: new.lifetime,
                scope: new.scope,
                is_kept: new.is_kept,
                number,
            };
            if !all.names.contains_key(&name.write()) {
                break name.write();
            }
        };
        let state = State {
            type_id: new.type_id,
            largest: new.largest,
            descriptor: new.descriptor,
            owner: is_temporary.then(|| Arc::downgrade(process)),
            instances: BTreeMap::new(),
        };
        all.names.insert(name, state);
        name
    };
    keep(name);
    Ok(name)
}

pub fn delete(process: &Arc<Process>, name: u64) -> Result {
    if Name::read(name).is_some_and(|name| name.lifetime == lifetime::WELL_KNOWN) {
        return Err(Status::INVALID_PARAMETER);
    }
    {
        let mut all = all();
        all.find(name)?.check(process, right::DELETE)?;
        all.names.remove(&name);
        all.subscriptions.retain(|_, one| one.name != name);
    }
    keep(name);
    Ok(())
}

pub fn update(process: &Arc<Process>, name: u64, data: Vec<u8>, expected: Option<u32>) -> Result {
    let place = place(name, process);
    {
        let mut all = all();
        let state = all.find(name)?;
        state.check(process, right::WRITE)?;
        if data.len() > state.largest as usize {
            return Err(Status::INVALID_PARAMETER);
        }
        let instance = state.instances.entry(place).or_default();
        if expected.is_some_and(|expected| expected != instance.stamp) {
            return Err(Status::UNSUCCESSFUL);
        }
        // Without having been written, it is 0.
        instance.stamp = instance.stamp.checked_add(1).unwrap_or(1);
        instance.data = data;
        all.changed(name, place);
    }
    keep(name);
    Ok(())
}

/// Leaves a name without data, as if nobody had written it.
pub fn delete_data(process: &Arc<Process>, name: u64) -> Result {
    let place = place(name, process);
    {
        let mut all = all();
        let state = all.find(name)?;
        state.check(process, right::WRITE)?;
        state.instances.remove(&place);
        for one in all.subscriptions.values_mut() {
            if one.name == name && one.place == place {
                (one.seen, one.is_pending) = (0, false);
            }
        }
    }
    keep(name);
    Ok(())
}

/// Its stamp and its data.
pub fn query(process: &Arc<Process>, name: u64) -> Result<(u32, Vec<u8>)> {
    let place = place(name, process);
    let mut all = all();
    let state = all.find(name)?;
    state.check(process, right::READ)?;
    let instance = state.instances.get(&place);
    Ok(instance.map_or((0, Vec::new()), |one| (one.stamp, one.data.clone())))
}

pub fn ask(process: &Arc<Process>, name: u64, what: u32) -> Result<bool> {
    let place = place(name, process);
    let mut all = all();
    if what == question::EXISTS {
        return Ok(all.names.contains_key(&name));
    }
    all.find(name)?.check(process, right::READ)?;
    let own = all.subscriptions.values();
    let mut own = own.filter(|one| one.name == name && one.place == place);
    match what {
        question::HAS_SUBSCRIBERS => Ok(own.next().is_some()),
        question::IS_QUIET => Ok(own.all(|one| !one.is_pending && !one.is_busy)),
        _ => Err(Status::INVALID_PARAMETER),
    }
}

/// A program has a subscription to each name at most. Asking for it again changes what it has seen.
pub fn subscribe(process: &Arc<Process>, name: u64, seen: u32) -> Result<u64> {
    let place = place(name, process);
    let mut all = all();
    let state = all.find(name)?;
    state.check(process, right::READ)?;
    let stamp = state.instances.get(&place).map_or(0, |one| one.stamp);
    let is_pending = stamp > seen;
    let mut own = all.subscriptions.iter_mut();
    let own = own.find(|(_, one)| one.name == name && one.process_id == process.id);
    let number = match own {
        Some((&number, one)) => {
            one.seen = seen;
            one.is_pending |= is_pending;
            number
        }
        None => {
            let number = all.next_subscription;
            all.next_subscription += 1;
            let new = Subscription {
                process: Arc::downgrade(process),
                process_id: process.id,
                name,
                place,
                seen,
                is_pending,
                is_busy: false,
            };
            all.subscriptions.insert(number, new);
            number
        }
    };
    if is_pending {
        all.wake(process.id);
    }
    Ok(number)
}

pub fn unsubscribe(process: &Process, name: u64) -> Result {
    let mut all = all();
    let before = all.subscriptions.len();
    let is_it = |one: &Subscription| one.name == name && one.process_id == process.id;
    all.subscriptions.retain(|_, one| !is_it(one));
    match all.subscriptions.len() == before {
        true => Err(Status::OBJECT_NAME_NOT_FOUND),
        false => Ok(()),
    }
}

/// Says that a subscription has been dealt with, and how, and gives the next one with something
/// new, if it fits.
pub fn next(
    process: &Process,
    done: u64,
    result: Status,
    room: usize,
) -> Result<(Delivery, Vec<u8>)> {
    let mut all = all();
    let own = all.subscriptions.get_mut(&done);
    if let Some(own) = own.filter(|one| one.process_id == process.id) {
        own.is_busy = false;
        if result == Status::RETRY {
            own.is_pending = true;
            all.wake(process.id);
            // Whoever asks for it again gets it, but not right now.
            return Err(Status::NO_MORE_ENTRIES);
        }
    }
    let all = &mut *all;
    let (names, subscriptions) = (&all.names, &mut all.subscriptions);
    let own = subscriptions.iter_mut();
    let own = own.filter(|(_, one)| one.process_id == process.id && one.is_pending);
    for (&number, one) in own {
        let state = names.get(&one.name);
        let instance = state.and_then(|state| state.instances.get(&one.place));
        let (Some(state), Some(instance)) = (state, instance) else {
            one.is_pending = false;
            continue;
        };
        if size_of::<Delivery>() + instance.data.len() > room {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        (one.is_pending, one.is_busy, one.seen) = (false, true, instance.stamp);
        let delivery = Delivery {
            subscription: number,
            name: one.name,
            stamp: instance.stamp,
            size: instance.data.len() as u32,
            mask: DATA_CHANGED,
            type_id: state.type_id.unwrap_or_default(),
            data_at: size_of::<Delivery>() as u32,
        };
        return Ok((delivery, instance.data.clone()));
    }
    Err(Status::NO_MORE_ENTRIES)
}

/// A program has only one. If it already has something to be told, the event is set.
pub fn set_event(process: &Arc<Process>, event: Arc<Event>) {
    let mut all = all();
    let new = (Arc::downgrade(process), event);
    all.events.insert(process.id, new);
    let mut own = all.subscriptions.values();
    if own.any(|one| one.process_id == process.id && one.is_pending) {
        all.wake(process.id);
    }
}
