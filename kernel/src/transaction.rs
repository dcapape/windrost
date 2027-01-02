//! Transactions: who takes part in each one, what each participant is asked and what it answers. It
//! is that of the documentation of the Kernel Transaction Manager, without the log files: when the
//! computer is turned off nothing is left.
//!
//! Everything is kept together, under a single lock. A handle only says which one it is, and when the
//! last one is closed it is noted here.

use crate::names::{self, Extra};
use crate::object::Object;
use crate::port::Port;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::security;
use crate::sync::Mutex;
use crate::wait::{self, Event, Waitable};
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, Status, integrity, object as kind};
use comun::random;
use comun::transaction::{Claim, Facts, Guid, New, Notice, action, notice, point, status, text};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

type Result<T = ()> = core::result::Result<T, Status>;

/// Of the changes that a transaction carries.
const MOST_CHANGES: usize = 16 << 20;
const MOST_TEXT: usize = 0x1_0000;

/// Up to where it goes on its own. The one that leads the others may want to stop halfway.
#[derive(Clone, Copy, PartialEq)]
enum Goal {
    PrePrepared,
    Prepared,
    Committed,
}

struct Transaction {
    point: u32,
    goal: Goal,
    enlistments: Vec<u64>,
    superior: Option<u64>,
    /// On when someone has to write its changes. Only one of those who wait finds out.
    writing: Arc<Event>,
    isolation: [u32; 2],
    timeout: u64,
    /// Tick at which it is rolled back.
    until: Option<u64>,
    changes: Vec<Vec<u8>>,
    /// What they touch.
    claims: BTreeSet<Claim>,
    /// The lowest of those who have made them.
    level: u32,
    /// Whose they are: all of the same one.
    account: Option<u32>,
}

#[derive(Default)]
struct Manager {
    notices: VecDeque<Notice>,
    port: Option<(Arc<Port>, u64)>,
    protocols: Vec<Vec<u8>>,
}

#[derive(Default)]
struct Enlistment {
    manager: u64,
    transaction: u64,
    key: u64,
    mask: u32,
    /// What it has been asked and has not answered.
    asked: u32,
    recovery: Vec<u8>,
}

enum What {
    Transaction(Transaction),
    /// Of transactions.
    Root,
    Manager(Manager),
    Enlistment(Enlistment),
}

struct One {
    kind: u32,
    id: Guid,
    handles: usize,
    parent: u64,
    description: Vec<u8>,
    /// On when a transaction has ended, or while there are notices for a manager.
    event: Arc<Event>,
    what: What,
}

/// A transaction that is in the way of someone.
struct Against {
    number: u64,
    /// It has created the same key.
    is_reserved: bool,
    /// Who made it cannot write in the registry, and whoever comes now can.
    is_weak: bool,
}

struct All {
    next: u64,
    clock: u64,
    all: BTreeMap<u64, One>,
}

static ALL: Mutex<All> = Mutex::new(All {
    next: 1,
    clock: 1,
    all: BTreeMap::new(),
});

/// What the handles of a program have.
pub struct Handle {
    number: u64,
    kind: u32,
    event: Arc<Event>,
    /// Whether it exists because of this one. Not so for the open keys of the registry.
    counts: bool,
}

impl Extra for Handle {
    fn type_name(&self) -> &'static str {
        match self.kind {
            kind::TRANSACTION => "TmTx",
            kind::TRANSACTION_MANAGER => "TmTm",
            kind::RESOURCE_MANAGER => "TmRm",
            kind::ENLISTMENT => "TmEn",
            _ => "RegistryTransaction",
        }
    }

    fn kind(&self) -> u32 {
        self.kind
    }

    fn rights(&self) -> Option<[u32; 5]> {
        Some(match self.kind {
            kind::TRANSACTION => [0x12_0001, 0x12_003E, 0x12_0018, 0x1F_003F, 0x12_0001],
            kind::TRANSACTION_MANAGER => [0x2_0001, 0x2_001E, 0x2_0000, 0xF_003F, 0x2_0001],
            kind::RESOURCE_MANAGER => [0x12_0001, 0x12_007E, 0x12_005C, 0x1F_007F, 0x12_0001],
            kind::ENLISTMENT => [0x2_0001, 0x2_001E, 0x2_001C, 0xF_001F, 0x2_0001],
            _ => [0x12_0001, 0x12_003E, 0x12_0018, 0x1F_003F, 0x12_0001],
        })
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(Waitable::Event(self.event.clone()))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.counts {
            return;
        }
        let mut all = ALL.lock();
        let Some(one) = all.all.get_mut(&self.number) else {
            return;
        };
        one.handles -= 1;
        if one.handles == 0 {
            all.closed(self.number);
        }
    }
}

fn is_transaction(one: u32) -> bool {
    matches!(one, kind::TRANSACTION | kind::REGISTRY_TRANSACTION)
}

fn not_found(wanted: u32) -> Status {
    match wanted {
        kind::TRANSACTION_MANAGER => status::MANAGER_NOT_FOUND,
        kind::RESOURCE_MANAGER => status::RESOURCE_MANAGER_NOT_FOUND,
        kind::ENLISTMENT => status::ENLISTMENT_NOT_FOUND,
        _ => status::TRANSACTION_NOT_FOUND,
    }
}

impl All {
    fn one(&mut self, number: u64) -> Result<&mut One> {
        self.all.get_mut(&number).ok_or(status::NOT_ACTIVE)
    }

    fn set_event(&mut self, number: u64, is_on: bool) {
        if let Ok(one) = self.one(number) {
            one.event.set(is_on);
        }
    }

    fn transaction(&mut self, number: u64) -> Result<&mut Transaction> {
        match self.all.get_mut(&number).map(|one| &mut one.what) {
            Some(What::Transaction(found)) => Ok(found),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    fn manager(&mut self, number: u64) -> Result<&mut Manager> {
        match self.all.get_mut(&number).map(|one| &mut one.what) {
            Some(What::Manager(found)) => Ok(found),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    fn enlistment(&mut self, number: u64) -> Result<&mut Enlistment> {
        match self.all.get_mut(&number).map(|one| &mut one.what) {
            Some(What::Enlistment(found)) => Ok(found),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    /// The transaction of a handle, which may be that of one of its participants.
    fn transaction_of(&mut self, number: u64) -> Result<u64> {
        match self.enlistment(number) {
            Ok(one) => Ok(one.transaction),
            Err(_) => self.transaction(number).map(|_| number),
        }
    }

    fn handle(&mut self, number: u64, counts: bool) -> Result<Object> {
        let one = self.one(number)?;
        one.handles += counts as usize;
        Ok(Object::Extra(Arc::new(Handle {
            number,
            kind: one.kind,
            event: one.event.clone(),
            counts,
        })))
    }

    /// Nobody has it open.
    fn closed(&mut self, number: u64) {
        let Some(one) = self.all.get(&number) else {
            return;
        };
        match one.what {
            // Nobody can commit it any more.
            What::Transaction(_) => {
                _ = self.roll_back(number);
                self.forget_if_unused(number);
            }
            What::Root => _ = self.all.remove(&number),
            What::Manager(_) => {
                let of_it = self.all.iter().filter_map(|(&at, one)| match &one.what {
                    What::Enlistment(one) if one.manager == number => Some(at),
                    _ => None,
                });
                for enlistment in of_it.collect::<Vec<_>>() {
                    self.leave(enlistment);
                }
                self.all.remove(&number);
            }
            What::Enlistment(_) => self.leave(number),
        }
    }

    /// A participant goes away. If it had not said that it was ready, nothing is done.
    fn leave(&mut self, number: u64) {
        let Ok(one) = self.enlistment(number) else {
            return;
        };
        let transaction = one.transaction;
        let had_to_answer = one.asked != 0;
        let Ok(whole) = self.transaction(transaction) else {
            self.forget_if_unused(number);
            return;
        };
        let was_in = whole.enlistments.contains(&number) || whole.superior == Some(number);
        whole.enlistments.retain(|&one| one != number);
        if whole.superior == Some(number) {
            whole.superior = None;
        }
        let point = whole.point;
        self.forget_if_unused(number);
        if !was_in {
            return;
        }
        if point < point::WRITING || point == point::SINGLE_PHASE && had_to_answer {
            _ = self.roll_back(transaction);
        } else {
            self.advance(transaction);
        }
    }

    fn forget_if_unused(&mut self, number: u64) {
        let Some(one) = self.all.get(&number) else {
            return;
        };
        let is_used = match &one.what {
            What::Transaction(one) => {
                !one.enlistments.is_empty()
                    || one.superior.is_some()
                    || ![point::COMMITTED, point::ROLLED_BACK].contains(&one.point)
            }
            What::Enlistment(own) => match self.all.get(&own.transaction).map(|one| &one.what) {
                Some(What::Transaction(whole)) => {
                    whole.enlistments.contains(&number) || whole.superior == Some(number)
                }
                _ => false,
            },
            _ => true,
        };
        if one.handles == 0 && !is_used {
            self.all.remove(&number);
        }
    }

    // --- What participants are asked ---

    /// Tells a participant something, if it wants to know it, and notes whether it has to answer.
    fn ask(&mut self, number: u64, what: u32, needs_answer: bool) -> bool {
        self.clock += 1;
        let clock = self.clock;
        let Ok(one) = self.enlistment(number) else {
            return false;
        };
        if one.mask & what == 0 {
            return false;
        }
        if needs_answer {
            one.asked = what;
        }
        let (key, manager) = (one.key, one.manager);
        let Ok(queue) = self.manager(manager) else {
            return false;
        };
        queue.notices.push_back(Notice {
            key,
            what,
            fill: 0,
            clock,
        });
        if let Some((port, port_key)) = &queue.port {
            port.post(CompletionPacket {
                key: *port_key,
                context: key,
                status: 0,
                information: what as u64,
            });
        }
        self.set_event(manager, true);
        true
    }

    fn ask_all(&mut self, transaction: u64, what: u32) {
        let all = self.transaction(transaction);
        let all = all.map_or(Vec::new(), |one| one.enlistments.clone());
        for one in all {
            self.ask(one, what, true);
        }
    }

    fn tell_superior(&mut self, transaction: u64, what: u32) -> bool {
        let superior = self.transaction(transaction).ok();
        match superior.and_then(|one| one.superior) {
            Some(superior) => self.ask(superior, what, false),
            None => false,
        }
    }

    fn set_point(&mut self, transaction: u64, point: u32) {
        if let Ok(one) = self.transaction(transaction) {
            one.point = point;
        }
    }

    /// Goes on up to where it has to wait for someone.
    fn advance(&mut self, number: u64) {
        loop {
            let Ok(one) = self.transaction(number) else {
                return;
            };
            let (at, goal, has_changes) = (one.point, one.goal, !one.changes.is_empty());
            let all = one.enlistments.clone();
            let is_waiting =
                |all_of: &mut Self, one| all_of.enlistment(one).is_ok_and(|one| one.asked != 0);
            if all.into_iter().any(|one| is_waiting(self, one)) {
                return;
            }
            match at {
                point::PRE_PREPARING if goal == Goal::PrePrepared => {
                    self.set_point(number, point::PRE_PREPARED);
                    self.tell_superior(number, notice::PRE_PREPARE_COMPLETE);
                    return;
                }
                point::PRE_PREPARING => {
                    self.set_point(number, point::PREPARING);
                    self.ask_all(number, notice::PREPARE);
                }
                point::PREPARING if goal == Goal::Prepared => {
                    self.set_point(number, point::PREPARED);
                    self.tell_superior(number, notice::PREPARE_COMPLETE);
                    return;
                }
                point::PREPARING | point::PREPARED if has_changes => {
                    self.set_point(number, point::WRITING);
                    if let Ok(one) = self.transaction(number) {
                        one.writing.set(true);
                    }
                    return;
                }
                point::PREPARING | point::PREPARED => {
                    self.set_point(number, point::COMMITTING);
                    self.ask_all(number, notice::COMMIT);
                }
                point::SINGLE_PHASE | point::COMMITTING => {
                    self.end(number, point::COMMITTED, notice::COMMIT_COMPLETE);
                    return;
                }
                point::ROLLING_BACK => {
                    self.end(number, point::ROLLED_BACK, notice::ROLLBACK_COMPLETE);
                    return;
                }
                _ => return,
            }
        }
    }

    fn end(&mut self, number: u64, point: u32, what: u32) {
        self.tell_superior(number, what);
        let Ok(one) = self.transaction(number) else {
            return;
        };
        one.point = point;
        one.until = None;
        (one.changes, one.claims) = (Vec::new(), BTreeSet::new());
        let mut all = core::mem::take(&mut one.enlistments);
        all.extend(one.superior.take());
        for one in all {
            self.forget_if_unused(one);
        }
        self.set_event(number, true);
        self.forget_if_unused(number);
    }

    // --- What is asked of a transaction ---

    /// Whether it can still be decided what happens with it.
    fn check_active(&mut self, number: u64) -> Result {
        match self.transaction(number)?.point {
            point::ACTIVE => Ok(()),
            point::ROLLING_BACK | point::ROLLED_BACK => Err(status::ALREADY_ABORTED),
            point::COMMITTED => Err(status::ALREADY_COMMITTED),
            _ => Err(status::REQUEST_NOT_VALID),
        }
    }

    /// The transactions that have touched something that someone is going to touch, and still do not
    /// write it.
    fn against(&self, claims: &[Claim], except: u64) -> Vec<Against> {
        // What a program says that it touches is not checked here: whoever can write in the registry
        // does not stop because of one that cannot.
        let is_strong = security::level() >= integrity::HIGH;
        let found = self.all.iter().filter_map(|(&number, one)| {
            let What::Transaction(one) = &one.what else {
                return None;
            };
            if number == except || one.point >= point::WRITING || one.claims.is_empty() {
                return None;
            }
            let of_key = |claim: &Claim| one.claims.range(Claim::of_key(claim.key));
            let is_reserved = claims
                .iter()
                .any(|claim| of_key(claim).any(|held| claim.is_same_new(held)));
            let is_touched = claims
                .iter()
                .any(|claim| of_key(claim).any(|held| claim.disturbs(held)));
            (is_reserved || is_touched).then_some(Against {
                number,
                is_reserved,
                is_weak: is_strong && one.level < integrity::HIGH,
            })
        });
        found.collect()
    }

    fn commit(&mut self, number: u64) -> Result {
        self.check_active(number)?;
        if self.transaction(number)?.superior.is_some() {
            return match self.tell_superior(number, notice::COMMIT_REQUEST) {
                true => Ok(()),
                false => Err(status::SUPERIOR_EXISTS),
            };
        }
        let one = self.transaction(number)?;
        let has_changes = !one.changes.is_empty();
        let alone = match one.enlistments[..] {
            [only] if !has_changes => Some(only),
            _ => None,
        };
        // With a single one, it decides.
        if let Some(only) = alone
            && self.ask(only, notice::SINGLE_PHASE_COMMIT, true)
        {
            self.set_point(number, point::SINGLE_PHASE);
            return Ok(());
        }
        self.pre_prepare(number);
        Ok(())
    }

    fn pre_prepare(&mut self, number: u64) {
        self.set_point(number, point::PRE_PREPARING);
        self.ask_all(number, notice::PRE_PREPARE);
        self.advance(number);
    }

    fn roll_back(&mut self, number: u64) -> Result {
        let one = self.transaction(number)?;
        match one.point {
            point::ROLLING_BACK | point::ROLLED_BACK => return Err(status::ALREADY_ABORTED),
            point::COMMITTING | point::COMMITTED => return Err(status::ALREADY_COMMITTED),
            _ => {}
        }
        one.point = point::ROLLING_BACK;
        one.writing.set(false);
        (one.changes, one.claims) = (Vec::new(), BTreeSet::new());
        for one in one.enlistments.clone() {
            if let Ok(one) = self.enlistment(one) {
                one.asked = 0;
            }
        }
        self.ask_all(number, notice::ROLLBACK);
        self.advance(number);
        Ok(())
    }

    /// The answer of a participant.
    fn answer(&mut self, number: u64, action: u32) -> Result {
        let one = self.enlistment(number)?;
        let (transaction, asked) = (one.transaction, one.asked);
        let accepted = match action {
            action::PRE_PREPARED => notice::PRE_PREPARE,
            action::PREPARED => notice::PREPARE,
            action::COMMITTED => notice::COMMIT | notice::SINGLE_PHASE_COMMIT,
            action::ROLLED_BACK => notice::ROLLBACK,
            action::NO_SINGLE_PHASE => notice::SINGLE_PHASE_COMMIT,
            _ => notice::PRE_PREPARE | notice::PREPARE,
        };
        if asked & accepted == 0 {
            return Err(match asked {
                0 => status::NOT_REQUESTED,
                _ => status::REQUEST_NOT_VALID,
            });
        }
        one.asked = 0;
        match action {
            action::NO_SINGLE_PHASE => {
                self.pre_prepare(transaction);
                return Ok(());
            }
            // It does not matter to it how it ends.
            action::READ_ONLY => {
                let whole = self.transaction(transaction)?;
                whole.enlistments.retain(|&one| one != number);
                self.forget_if_unused(number);
            }
            _ => {}
        }
        self.advance(transaction);
        Ok(())
    }

    /// What the one that leads the others asks for.
    fn lead(&mut self, number: u64, action: u32) -> Result {
        let transaction = self.enlistment(number)?.transaction;
        let whole = self.transaction(transaction)?;
        if whole.superior != Some(number) {
            return Err(status::NOT_SUPERIOR);
        }
        let at = whole.point;
        whole.goal = match action {
            action::PRE_PREPARE => Goal::PrePrepared,
            action::PREPARE => Goal::Prepared,
            _ => Goal::Committed,
        };
        match (action, at) {
            (action::PRE_PREPARE | action::PREPARE, point::ACTIVE) => self.pre_prepare(transaction),
            (action::PREPARE, point::PRE_PREPARED) => {
                self.set_point(transaction, point::PRE_PREPARING);
                self.advance(transaction);
            }
            (action::COMMIT_ALL, point::PREPARED) => self.advance(transaction),
            (_, point::ROLLING_BACK | point::ROLLED_BACK) => return Err(status::ALREADY_ABORTED),
            _ => return Err(status::REQUEST_NOT_VALID),
        }
        Ok(())
    }

    /// When the next one that is left halfway is rolled back, after doing it with those whose time
    /// has come.
    fn give_up(&mut self) -> u64 {
        let now = scheduler::ticks();
        let (mut late, mut next) = (Vec::new(), u64::MAX);
        for (&number, one) in &self.all {
            if let What::Transaction(one) = &one.what
                && let Some(until) = one.until
                && one.point < point::WRITING
            {
                match until <= now {
                    true => late.push(number),
                    false => next = next.min(until),
                }
            }
        }
        for number in late {
            _ = self.roll_back(number);
        }
        next
    }
}

// --- The ones that take too long ---

/// Tick at which the next one is rolled back.
static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
static IS_WATCHED: AtomicBool = AtomicBool::new(false);

fn next_key() -> usize {
    &raw const NEXT as usize
}

/// Notes until when one waits. The thread that looks at it is created the first time.
fn watch(until: u64) -> Result {
    NEXT.fetch_min(until, SeqCst);
    if !IS_WATCHED.swap(true, SeqCst) {
        let started = scheduler::spawn("transacciones", scheduler::NORMAL, || {
            loop {
                let next = NEXT.load(SeqCst);
                let until = Some(next).filter(|&next| next != u64::MAX);
                scheduler::block(WaitFor::Key(next_key()), until, || {
                    NEXT.load(SeqCst) == next && scheduler::ticks() < next
                });
                if scheduler::ticks() >= NEXT.load(SeqCst) {
                    NEXT.store(u64::MAX, SeqCst);
                    let next = ALL.lock().give_up();
                    NEXT.fetch_min(next, SeqCst);
                }
            }
        });
        if started.is_err() {
            IS_WATCHED.store(false, SeqCst);
            return Err(Status::NO_MEMORY);
        }
    }
    scheduler::wake(next_key());
    Ok(())
}

// --- From the calls ---

/// Creates one. The handles that it needs are those of its manager and its transaction.
pub fn create(new: &New, parent: Option<&Handle>, other: Option<&Handle>) -> Result<Object> {
    let mut id = new.id;
    if id == Guid::default() {
        random::fill(&mut id);
        // Of the random kind.
        id[7] = id[7] & 0x0F | 0x40;
        id[8] = id[8] & 0x3F | 0x80;
    }
    let of_kind = |one: Option<&Handle>, wanted: u32| match one {
        Some(one) if one.kind == wanted => Ok(one.number),
        _ => Err(Status::INVALID_HANDLE),
    };
    let what = match new.kind {
        kind::TRANSACTION | kind::REGISTRY_TRANSACTION => {
            if let Some(parent) = parent {
                of_kind(Some(parent), kind::TRANSACTION_MANAGER)?;
            }
            What::Transaction(Transaction {
                point: point::ACTIVE,
                goal: Goal::Committed,
                enlistments: Vec::new(),
                superior: None,
                writing: Arc::new(Event::new(false, false)),
                isolation: new.isolation,
                timeout: 0,
                until: None,
                changes: Vec::new(),
                claims: BTreeSet::new(),
                level: u32::MAX,
                account: None,
            })
        }
        kind::TRANSACTION_MANAGER => What::Root,
        kind::RESOURCE_MANAGER => {
            of_kind(parent, kind::TRANSACTION_MANAGER)?;
            What::Manager(Manager::default())
        }
        kind::ENLISTMENT => What::Enlistment(Enlistment {
            manager: of_kind(parent, kind::RESOURCE_MANAGER)?,
            transaction: of_kind(other, kind::TRANSACTION)?,
            key: new.key,
            mask: new.mask,
            ..Enlistment::default()
        }),
        _ => return Err(Status::INVALID_PARAMETER),
    };
    let mut all = ALL.lock();
    if all
        .all
        .values()
        .any(|one| one.kind == new.kind && one.id == id)
    {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    let number = all.next;
    if let (What::Enlistment(_), Some(other)) = (&what, other) {
        all.check_active(other.number)?;
        let whole = all.transaction(other.number)?;
        match new.is_superior {
            0 => whole.enlistments.push(number),
            _ if whole.superior.is_some() => return Err(status::SUPERIOR_EXISTS),
            _ => whole.superior = Some(number),
        }
    }
    all.next += 1;
    let one = One {
        kind: new.kind,
        id,
        handles: 0,
        parent: parent.map_or(0, |one| one.number),
        description: Vec::new(),
        event: Arc::new(Event::new(true, false)),
        what,
    };
    all.all.insert(number, one);
    let object = all.handle(number, true)?;
    drop(all);
    if is_transaction(new.kind) && new.timeout != 0 {
        names::cast::<Handle>(object.clone())?.set_timeout(new.timeout)?;
    }
    Ok(object)
}

/// One that exists, by its identifier. Enlistments and managers are looked for in the one that they
/// belong to.
pub fn open(wanted: u32, id: Guid, parent: Option<&Handle>) -> Result<Object> {
    let mut all = ALL.lock();
    let is_it = |one: &One| {
        one.kind == wanted && one.id == id && parent.is_none_or(|it| it.number == one.parent)
    };
    let found = all.all.iter().find(|(_, one)| is_it(one));
    let number = found.map(|(&number, _)| number).ok_or(not_found(wanted))?;
    all.handle(number, true)
}

/// The identifiers of those of a type: those of an object, or all.
pub fn list(wanted: u32, parent: Option<&Handle>) -> Vec<Guid> {
    let all = ALL.lock();
    let is_of_it = |one: &One| match (parent, &one.what) {
        (None, _) => true,
        (Some(it), What::Enlistment(own)) if is_transaction(it.kind) => {
            own.transaction == it.number
        }
        (Some(it), _) => one.parent == it.number,
    };
    let found = all.all.values();
    let found = found.filter(|one| one.kind == wanted && is_of_it(one));
    found.map(|one| one.id).collect()
}

/// Someone is going to write that in the registry, without a transaction or when committing one.
pub fn claim(claims: &[Claim]) -> Result {
    let mut all = ALL.lock();
    let against = all.against(claims, 0);
    // Nobody else can create a key that a transaction has already created.
    if against.iter().any(|one| one.is_reserved && !one.is_weak) {
        return Err(Status::OBJECT_NAME_NOT_FOUND);
    }
    // Only whoever can write in the registry can spoil what others are doing.
    if security::level() >= integrity::HIGH {
        for one in against {
            _ = all.roll_back(one.number);
        }
    }
    Ok(())
}

impl Handle {
    /// Another handle that does not make it stay.
    pub fn observer(&self) -> Result<Object> {
        ALL.lock().handle(self.number, false)
    }

    pub fn facts(&self) -> Result<Facts> {
        let mut all = ALL.lock();
        let clock = all.clock;
        let one = all.one(self.number)?;
        let (id, parent) = (one.id, one.parent);
        let mut facts = Facts {
            id,
            clock,
            ..Facts::default()
        };
        let mut transaction = None;
        match &one.what {
            What::Transaction(one) => {
                facts.point = one.point;
                facts.changes = one.changes.len() as u32;
                facts.level = one.level;
                facts.account = one.account.unwrap_or(0);
                facts.isolation = one.isolation;
                facts.timeout = one.timeout;
            }
            What::Enlistment(one) => transaction = Some(one.transaction),
            _ => {}
        }
        let id_of = |number: u64| all.all.get(&number).map_or(Guid::default(), |one| one.id);
        facts.manager = id_of(parent);
        if let Some(number) = transaction {
            facts.transaction = id_of(number);
            if let Ok(one) = all.transaction(number) {
                facts.point = one.point;
                facts.changes = one.changes.len() as u32;
                facts.level = one.level;
                facts.account = one.account.unwrap_or(0);
            }
        }
        Ok(facts)
    }

    pub fn read(&self, which: u32) -> Result<Vec<u8>> {
        let mut all = ALL.lock();
        let pair = |all: &mut All, number: u64| {
            let one = all.one(number)?;
            let (id, manager) = (one.id, one.parent);
            Ok([id, all.one(manager)?.id].concat())
        };
        Ok(match which {
            text::DESCRIPTION => all.one(self.number)?.description.clone(),
            text::RECOVERY => all.enlistment(self.number)?.recovery.clone(),
            text::ENLISTMENTS => {
                let numbers = all.transaction(self.number)?.enlistments.clone();
                let pairs = numbers.into_iter().map(|one| pair(&mut all, one));
                pairs.collect::<Result<Vec<_>>>()?.concat()
            }
            text::SUPERIOR => {
                let superior = all.transaction(self.number)?.superior;
                superior.map_or(Ok(Vec::new()), |one| pair(&mut all, one))?
            }
            _ => return Err(Status::INVALID_PARAMETER),
        })
    }

    pub fn write(&self, which: u32, data: Vec<u8>) -> Result {
        if data.len() > MOST_TEXT {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut all = ALL.lock();
        match which {
            text::DESCRIPTION => all.one(self.number)?.description = data,
            text::RECOVERY => all.enlistment(self.number)?.recovery = data,
            text::PROTOCOL => {
                const MOST: usize = 64;
                let known = &mut all.manager(self.number)?.protocols;
                let id: Guid = *data.first_chunk().ok_or(Status::INVALID_PARAMETER)?;
                if known.iter().any(|one| one.starts_with(&id)) {
                    return Err(status::PROTOCOL_EXISTS);
                }
                if known.len() == MOST {
                    return Err(Status::QUOTA_EXCEEDED);
                }
                known.push(data);
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(())
    }

    fn set_timeout(&self, ms: u64) -> Result {
        let until = (ms != 0).then(|| scheduler::deadline(ms));
        {
            let mut all = ALL.lock();
            all.check_active(self.number)?;
            let one = all.transaction(self.number)?;
            (one.timeout, one.until) = (ms, until);
        }
        until.map_or(Ok(()), watch)
    }

    pub fn act(&self, what: u32, value: u64) -> Result {
        if what == action::SET_TIMEOUT {
            return self.set_timeout(value);
        }
        let mut all = ALL.lock();
        match what {
            action::COMMIT => {
                all.transaction(self.number)?;
                all.commit(self.number)
            }
            action::ROLLBACK => {
                all.transaction(self.number)?;
                all.roll_back(self.number)
            }
            action::WRITTEN => {
                let number = all.transaction_of(self.number)?;
                if all.transaction(number)?.point != point::WRITING {
                    return Err(status::REQUEST_NOT_VALID);
                }
                if value == 0 {
                    return all.roll_back(number);
                }
                // They are already done: nobody can say no.
                all.transaction(number)?.changes = Vec::new();
                all.set_point(number, point::COMMITTING);
                all.ask_all(number, notice::COMMIT);
                all.advance(number);
                Ok(())
            }
            action::SET_ISOLATION => {
                all.check_active(self.number)?;
                let given = [value as u32, (value >> 32) as u32];
                all.transaction(self.number)?.isolation = given;
                Ok(())
            }
            action::PRE_PREPARED..=action::NO_SINGLE_PHASE => all.answer(self.number, what),
            action::REFUSE => {
                let number = all.enlistment(self.number)?.transaction;
                all.roll_back(number)
            }
            action::RECOVER => {
                let one = all.enlistment(self.number)?;
                if value != 0 {
                    one.key = value;
                }
                let asked = one.asked;
                if asked != 0 {
                    all.ask(self.number, asked, true);
                }
                Ok(())
            }
            action::PRE_PREPARE..=action::COMMIT_ALL => all.lead(self.number, what),
            _ => Err(Status::INVALID_PARAMETER),
        }
    }

    /// Waits until it ends, or until its changes have to be written by the one that waits. Returns at
    /// which point it is.
    pub fn wait(&self, thread: &Arc<UserThread>, until: Option<u64>) -> Result<u32> {
        let events = {
            let mut all = ALL.lock();
            let number = all.transaction_of(self.number)?;
            let writing = all.transaction(number)?.writing.clone();
            [all.one(number)?.event.clone(), writing].map(Waitable::Event)
        };
        match wait::wait(thread, &events, false, false, until) {
            Status::SUCCESS => Ok(self.facts()?.point),
            Status(1) => Ok(point::WRITING),
            other => Err(other),
        }
    }

    pub fn next_notice(&self, thread: &Arc<UserThread>, until: Option<u64>) -> Result<Notice> {
        loop {
            {
                let mut all = ALL.lock();
                let queue = &mut all.manager(self.number)?.notices;
                let next = queue.pop_front();
                if queue.is_empty() {
                    self.event.set(false);
                }
                if let Some(next) = next {
                    return Ok(next);
                }
            }
            let event = [Waitable::Event(self.event.clone())];
            match wait::wait(thread, &event, false, false, until) {
                Status::SUCCESS => {}
                other => return Err(other),
            }
        }
    }

    pub fn set_port(&self, port: Option<(Arc<Port>, u64)>) -> Result {
        let old = {
            let mut all = ALL.lock();
            core::mem::replace(&mut all.manager(self.number)?.port, port)
        };
        drop(old);
        Ok(())
    }

    /// Adds changes to it. Whoever has worked them out has to know all the previous ones.
    pub fn add_changes(&self, data: Vec<u8>, known: usize, claims: Vec<Claim>) -> Result {
        let mut all = ALL.lock();
        all.check_active(self.number)?;
        let one = all.transaction(self.number)?;
        if one.changes.len() != known {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let account = security::who().account_number();
        if one.account.is_some_and(|known| known != account) {
            return Err(Status::ACCESS_DENIED);
        }
        let size: usize = one.changes.iter().map(Vec::len).sum();
        if size + data.len() > MOST_CHANGES {
            return Err(Status::QUOTA_EXCEEDED);
        }
        // Between two transactions, the first one that touches something keeps it.
        let against = all.against(&claims, self.number);
        if let Some(one) = against.iter().find(|one| !one.is_weak) {
            return Err(match one.is_reserved {
                true => Status::OBJECT_NAME_NOT_FOUND,
                false => status::CONFLICT,
            });
        }
        for one in against {
            _ = all.roll_back(one.number);
        }
        let one = all.transaction(self.number)?;
        one.claims.extend(claims);
        one.changes.push(data);
        one.level = one.level.min(security::level());
        one.account = Some(account);
        Ok(())
    }

    pub fn changes(&self, which: usize) -> Result<Vec<u8>> {
        let mut all = ALL.lock();
        let number = all.transaction_of(self.number)?;
        let one = all.transaction(number)?.changes.get(which);
        one.cloned().ok_or(Status::NO_MORE_ENTRIES)
    }
}
