//! Transactions of the registry: what is changed through some keys is not seen by anyone else until
//! it is committed, and then it is all written at once.
//!
//! The kernel keeps the changes of each transaction, in batches: one for each operation. Whoever uses
//! a key of a transaction works on a copy of the registry to which they have been applied. The keys
//! that are created there have numbers of their own, which are changed for real ones when writing.
//!
//! Nothing is locked, but the kernel knows what each transaction touches (`Claim`). As in Windows,
//! whoever comes from outside and changes the same thing rolls it back at once, and cannot create a key
//! that a transaction has already created; and of two transactions, only the first one can change
//! something. Each batch also notes how what it touches was, in case it is no longer so when it is
//! committed.

use super::store::{SUM_START, Store, change, sum, with};
use super::tree::{Change, Id, Part, TRANSACTED, Tree, decode};
use super::{HANDLES, Result, broker, finish};
use crate::error;
use crate::file::Handle;
use crate::national::upper;
use crate::native::NtTransactionControl;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, integrity};
use comun::transaction::{Claim, Facts, claim, operation, point};
use comun::user::Lock;

const NOT_ACTIVE: u32 = 6701;
const CONFLICT: u32 = 6800;

/// The transaction of some open keys. With its own handle, which does not keep it from being rolled
/// back when the program closes its own.
pub struct Deal {
    handle: Handle,
    id: [u8; 16],
    /// Those that have already been read. They do not change.
    batches: Lock<Vec<Vec<u8>>>,
}

fn to_error(status: Status) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { crate::native::RtlNtStatusToDosError(status) }
}

fn control(operation: u32, handle: u64, a: u64, b: u64, c: u64, d: u64) -> Result {
    // SAFETY: the pointers of each operation are valid during the call.
    match unsafe { NtTransactionControl(operation, handle, a, b, c, d) } {
        Status::SUCCESS => Ok(()),
        Status::OBJECT_TYPE_MISMATCH => Err(error::INVALID_HANDLE),
        status => Err(to_error(status)),
    }
}

fn facts(handle: u64) -> Result<Facts> {
    let mut facts = Facts::default();
    let place = &raw mut facts as u64;
    control(operation::QUERY, handle, place, 0, 0, 0).map(|()| facts)
}

fn batch(handle: u64, which: usize) -> Result<Vec<u8>> {
    let mut data: Vec<u8> = Vec::new();
    loop {
        let mut needed = 0_u32;
        let (at, room) = (data.as_mut_ptr() as u64, data.len() as u64);
        let needed_at = &raw mut needed as u64;
        // SAFETY: there is as much room as it is told.
        let status = unsafe {
            let read = operation::READ_CHANGES;
            NtTransactionControl(read, handle, which as u64, at, room, needed_at)
        };
        match status {
            Status::INFO_LENGTH_MISMATCH => data.resize(needed as usize, 0),
            Status::SUCCESS => {
                data.truncate(needed as usize);
                return Ok(data);
            }
            other => return Err(to_error(other)),
        }
    }
}

// --- What a batch says ---

/// How something that a transaction touches was.
#[derive(Clone, Copy, PartialEq)]
struct Print {
    id: Id,
    /// Also what it has inside.
    is_whole: bool,
    sum: u64,
}

impl Print {
    const SIZE: usize = 17;

    fn of(tree: &Tree, id: Id, is_whole: bool) -> Self {
        let mut data = Vec::new();
        tree.describe_content(id, is_whole, &mut data);
        Self {
            id,
            is_whole,
            sum: sum(SUM_START, &data),
        }
    }
}

/// What some changes need to stay as it is.
fn prints(tree: &Tree, changes: &[Change]) -> Vec<Print> {
    let mut all: Vec<Print> = Vec::new();
    let mut add = |id: Id, is_whole: bool| {
        if !(TRANSACTED..super::tree::LATER).contains(&id) {
            let known = |one: &Print| one.id == id && one.is_whole == is_whole;
            if !all.iter().any(known) {
                all.push(Print::of(tree, id, is_whole));
            }
        }
    };
    for change in changes {
        match change {
            Change::DeleteKey(id) => add(*id, true),
            Change::Set(id, _) | Change::DeleteValue(id, _) | Change::Protect(id, _) => {
                add(*id, false);
            }
            _ => {}
        }
    }
    all
}

/// What some changes touch of what there already is. What is new in a transaction is only its own.
fn claims(tree: &Tree, changes: &[Change]) -> Vec<Claim> {
    let mut all = BTreeSet::new();
    for change in changes {
        let (kind, key, name) = match change {
            Change::Create { parent, name, .. } => (claim::NEW, *parent, &name[..]),
            Change::DeleteKey(id) => (claim::WHOLE, *id, &[][..]),
            Change::Set(id, _) | Change::DeleteValue(id, _) | Change::Protect(id, _) => {
                (claim::CONTENT, *id, &[][..])
            }
            _ => continue,
        };
        if (TRANSACTED..super::tree::LATER).contains(&key) {
            continue;
        }
        let name = name.iter().flat_map(|&unit| upper(unit).to_le_bytes());
        let name: Vec<u8> = name.collect();
        all.insert(Claim {
            key: tree.unique(key),
            kind,
            name: sum(SUM_START, &name),
        });
    }
    all.into_iter().collect()
}

/// Before writing some changes: the transactions that had touched the same are rolled back. It fails
/// if one of them has already created the same key.
pub fn announce(tree: &Tree, changes: &[Change]) -> Result {
    /// The kernel takes up to twice as many at once.
    const MOST: usize = 1 << 16;
    claims(tree, changes).chunks(MOST).try_for_each(|some| {
        let (at, count) = (some.as_ptr() as u64, some.len() as u64);
        control(operation::CLAIM, 0, at, count, 0, 0)
    })
}

fn encode(tree: &Tree, changes: &[Change]) -> Vec<u8> {
    let prints = prints(tree, changes);
    let mut data = (prints.len() as u32).to_le_bytes().to_vec();
    for one in prints {
        data.extend(one.id.to_le_bytes());
        data.push(one.is_whole as u8);
        data.extend(one.sum.to_le_bytes());
    }
    changes.iter().for_each(|change| change.encode(&mut data));
    data
}

fn parse(data: &[u8]) -> Option<(Vec<Print>, Vec<Change>)> {
    let (count, rest) = data.split_first_chunk()?;
    let size = (u32::from_le_bytes(*count) as usize).checked_mul(Print::SIZE)?;
    let (prints, changes) = rest.split_at_checked(size)?;
    let number = |data: &[u8]| data.first_chunk().map(|&all| u64::from_le_bytes(all));
    let prints = prints.chunks(Print::SIZE).map(|one| {
        Some(Print {
            id: number(one)?,
            is_whole: one[8] != 0,
            sum: number(&one[9..])?,
        })
    });
    Some((prints.collect::<Option<_>>()?, decode(changes)?))
}

// --- Using keys ---

impl Deal {
    /// The one of a handle of the program.
    pub fn of(handle: u64) -> Result<Arc<Self>> {
        let id = facts(handle)?.id;
        let mut own = 0_u64;
        control(operation::OBSERVE, handle, &raw mut own as u64, 0, 0, 0)?;
        let deal = Self {
            handle: Handle(own),
            id,
            batches: Lock::new(Vec::new()),
        };
        // It has to be a transaction, and still open.
        deal.read()?;
        Ok(Arc::new(deal))
    }

    /// Reads the batches that are missing, and returns how many there are.
    fn read(&self) -> Result<usize> {
        let facts = facts(self.handle.0)?;
        if facts.point != point::ACTIVE {
            return Err(NOT_ACTIVE);
        }
        let mut batches = self.batches.lock();
        while batches.len() < facts.changes as usize {
            let next = batch(self.handle.0, batches.len())?;
            batches.push(next);
        }
        Ok(facts.changes as usize)
    }

    /// Does something with the registry as this transaction sees it. What it changes is left in the
    /// transaction.
    fn with<T>(self: &Arc<Self>, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        with(|real| {
            let known = self.read()?;
            let mut tree = real.tree.clone();
            tree.start_transacted();
            for data in self.batches.lock().iter().take(known) {
                let (_, changes) = parse(data).ok_or(error::INVALID_DATA)?;
                changes.into_iter().for_each(|change| tree.apply(change));
            }
            let mut store = Store::of_deal(tree, self.clone());
            let result = action(&mut store)?;
            let changes = store.take_pending();
            if !changes.is_empty() {
                let data = encode(&real.tree, &changes);
                let (at, size) = (data.as_ptr() as u64, data.len() as u64);
                let claims = claims(&real.tree, &changes);
                let counts = known as u64 | (claims.len() as u64) << 32;
                let (add, claims_at) = (operation::ADD_CHANGES, claims.as_ptr() as u64);
                // SAFETY: the pointers are valid during the call.
                let status = unsafe {
                    NtTransactionControl(add, self.handle.0, at, size, counts, claims_at)
                };
                match status {
                    Status::SUCCESS => {}
                    // Another thread or another program has added something.
                    Status::INFO_LENGTH_MISMATCH => return Err(broker::CHANGED),
                    status => return Err(to_error(status)),
                }
            }
            Ok(result)
        })
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// The transaction that a key was opened in.
pub fn deal_of(key: u64) -> Option<Arc<Deal>> {
    HANDLES.lock().open.get(&key)?.deal.clone()
}

/// Like `store::with`, with the registry as that key sees it.
pub fn with_key<T>(key: u64, action: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
    match deal_of(key) {
        None => with(action),
        Some(deal) => deal.with(action),
    }
}

/// Like `store::change`, likewise.
pub fn change_key<T>(key: u64, action: impl FnMut(&mut Store) -> Result<T>) -> Result<T> {
    change_in(deal_of(key), action)
}

pub fn change_in<T>(
    deal: Option<Arc<Deal>>,
    mut action: impl FnMut(&mut Store) -> Result<T>,
) -> Result<T> {
    const TRIES: u32 = 1000;
    let Some(deal) = deal else {
        return change(action);
    };
    for _ in 0..TRIES {
        match deal.with(&mut action) {
            Err(broker::CHANGED) => {}
            result => return result,
        }
    }
    Err(error::TIMEOUT)
}

/// The transaction for something that a key and a handle are given for: both have to be the same one.
pub fn choose(key: u64, transaction: u64) -> Result<Option<Arc<Deal>>> {
    let new = Deal::of(transaction)?;
    match deal_of(key) {
        Some(old) if !old.is_same(&new) => Err(CONFLICT),
        _ => Ok(Some(new)),
    }
}

// --- Writing it ---

/// Leaves only what is needed to go from the real registry to what is wanted: what is created and
/// deleted again is taken out.
fn simplify(tree: &Tree, all: Vec<Change>) -> Vec<Change> {
    let mut changes: Vec<Change> = Vec::new();
    // Those created so far, and where.
    let mut created: BTreeMap<Id, Id> = BTreeMap::new();
    for change in all {
        match &change {
            Change::DeleteKey(id) => {
                let parent = |one: Id| created.get(&one).copied().or_else(|| tree.parent(one));
                let is_in = |one: Id| {
                    let mut up = core::iter::successors(Some(one), |&one| parent(one));
                    // Whoever wrote it may have made a circle.
                    up.by_ref().take(created.len() + 1024).any(|one| one == *id)
                };
                let gone = created.keys().copied().filter(|&one| is_in(one));
                let gone: BTreeSet<Id> = gone.collect();
                let was_new = gone.contains(id);
                let mut seen = BTreeSet::new();
                changes.retain(|change| {
                    if let Change::Create { id, .. } = change
                        && gone.contains(id)
                    {
                        seen.insert(*id);
                    }
                    change.subject().is_none_or(|id| !seen.contains(&id))
                });
                created.retain(|one, _| !gone.contains(one));
                if !was_new {
                    changes.push(change);
                }
            }
            Change::Create { id, parent, .. } => {
                created.insert(*id, *parent);
                changes.push(change);
            }
            // Who it belongs to only stays if it has not been touched.
            Change::SignKey(id, trace) => {
                if tree.get(*id).is_some_and(|key| key.trace == *trace) {
                    changes.push(change);
                }
            }
            Change::SignValue(id, name, trace) => {
                let value = tree.get(*id).and_then(|key| key.value(name));
                if value.is_some_and(|value| value.trace == *trace) {
                    changes.push(change);
                }
            }
            _ => changes.push(change),
        }
    }
    // The date of what is left without any change does not change either.
    let mut touched = BTreeSet::new();
    for change in &changes {
        match change {
            Change::Create { id, parent, .. } => touched.extend([*id, *parent]),
            Change::DeleteKey(id) => touched.extend(tree.parent(tree.actual(*id))),
            Change::Touch(..) => {}
            other => touched.extend(other.subject()),
        }
    }
    changes.retain(|change| !matches!(change, Change::Touch(id, _) if !touched.contains(id)));
    changes
}

/// Gives real numbers to the new keys.
fn renumber(tree: &Tree, changes: &mut [Change]) {
    let mut next = [Part::Machine, Part::User].map(|part| tree.next_in(part));
    // Their number, and where they are.
    let mut numbers: BTreeMap<Id, (Id, Part)> = BTreeMap::new();
    for change in changes.iter() {
        if let Change::Create { id, parent, .. } = change
            && (TRANSACTED..super::tree::LATER).contains(id)
            && !numbers.contains_key(id)
        {
            let known = numbers.get(parent).map(|one| one.1);
            let part = known.unwrap_or_else(|| tree.part(*parent));
            numbers.insert(*id, (next[part as usize], part));
            next[part as usize] += 1;
        }
    }
    let renamed = |id: Id| numbers.get(&id).map_or(id, |one| one.0);
    changes
        .iter_mut()
        .for_each(|change| change.renumber(&renamed));
}

/// Whether the keys that are created still have where to go, and their names are free.
fn check_places(tree: &Tree, changes: &[Change]) -> Result {
    let mut after = tree.clone();
    let mut data = Vec::new();
    changes.iter().for_each(|change| change.encode(&mut data));
    for change in decode(&data).ok_or(error::INVALID_DATA)? {
        if let Change::Create { parent, name, .. } = &change {
            let parent = after.actual(*parent);
            if after.get(parent).is_none() || after.child(parent, name).is_some() {
                return Err(CONFLICT);
            }
        }
        after.apply(change);
    }
    Ok(())
}

fn write(handle: u64) -> Result {
    let facts = facts(handle)?;
    let batches = (0..facts.changes as usize).map(|which| batch(handle, which));
    let batches = batches.collect::<Result<Vec<_>>>()?;
    // What belongs to the user of one is not what belongs to the user of another.
    let own = accounts::id_of(&crate::security::who().user).unwrap_or(0);
    if facts.changes > 0 && facts.account != own {
        return Err(error::ACCESS_DENIED);
    }
    change(|store| {
        let mut all = Vec::new();
        for data in &batches {
            let (prints, changes) = parse(data).ok_or(error::INVALID_DATA)?;
            for print in prints {
                if Print::of(&store.tree, print.id, print.is_whole) != print {
                    return Err(CONFLICT);
                }
            }
            all.extend(changes);
        }
        let mut changes = simplify(&store.tree, all);
        if changes.is_empty() {
            return Ok(());
        }
        renumber(&store.tree, &mut changes);
        check_places(&store.tree, &changes)?;
        // Whoever commits it may be able to do more than those who made the changes.
        if facts.level < integrity::HIGH {
            let who = crate::security::Who {
                level: facts.level,
                ..crate::security::who()
            };
            broker::check(&store.tree, &changes, who.identity())?;
        }
        store.commit(changes)
    })
}

/// Specific to windrost, for `NtCommitTransaction`: writes the changes of a transaction.
#[unsafe(no_mangle)]
pub extern "system" fn MiosWriteTransaction(handle: u64) -> u32 {
    finish(write(handle))
}
