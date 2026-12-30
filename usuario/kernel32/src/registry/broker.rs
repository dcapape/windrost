//! The programs without the rights of an administrator cannot write the files of the registry, but
//! they can change what belongs to the user. `regserver.exe` does it for them, after checking that
//! it does: the kernel opens it above all the others the first time that it is needed.
//!
//! The changes are worked out by whoever asks for them, with the registry as it has read it. If in
//! the meantime someone else has changed something, it has to read it and work them out again.

use super::store::{Store, with};
use super::tree::{Change, Id, TIME_ZONE, Tree, USER, decode};
use super::{MAX_KEY_NAME, MAX_VALUE_NAME};
use crate::error;
use crate::security;
use crate::service::{self, Client, Parts, Reader, Result};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::integrity;

/// What it answers if something has changed in the meantime: `ERROR_RETRY`.
pub const CHANGED: u32 = 1237;

/// Whether a key belongs to the user, who can also choose the time zone, as in Windows.
pub fn is_open(tree: &Tree, id: Id) -> bool {
    let mut at = Some(tree.actual(id));
    while let Some(id) = at {
        if id == USER || id == TIME_ZONE {
            return true;
        }
        at = tree.parent(id);
    }
    false
}

/// How many keys a key is inside of. As in Windows, there is a limit.
const DEEPEST: usize = 512;

fn depth_of(tree: &Tree, id: Id) -> usize {
    let start = Some(tree.actual(id));
    core::iter::successors(start, |&id| tree.parent(id)).count()
}

/// Whether the whole of a batch of changes is in what belongs to the user.
fn check(tree: &Tree, changes: &[Change]) -> Result {
    // The ones it creates, with how deep they are, and those that it deletes and may create again:
    // this is how a key changes its name.
    let (mut created, mut deleted) = (BTreeMap::new(), BTreeSet::new());
    // The numbers are in order: there are no more than changes.
    let new = tree.next()..tree.next().saturating_add(changes.len() as Id);
    for change in changes {
        let is_open =
            |id: Id| created.contains_key(&id) || !deleted.contains(&id) && is_open(tree, id);
        let is_allowed = match change {
            Change::Create {
                id, parent, name, ..
            } => {
                let is_new = new.contains(id) || deleted.contains(id);
                let depth = 1 + match created.get(parent) {
                    Some(depth) => *depth,
                    None => depth_of(tree, *parent),
                };
                let is_name = !name.is_empty()
                    && name.len() <= MAX_KEY_NAME
                    && !name.contains(&(b'\\' as u16));
                let is_allowed = is_open(*parent)
                    && is_new
                    && !created.contains_key(id)
                    && depth <= DEEPEST
                    && is_name;
                if is_allowed {
                    created.insert(*id, depth);
                }
                is_allowed
            }
            Change::Set(id, value) => is_open(*id) && value.name.len() <= MAX_VALUE_NAME,
            Change::Touch(id, _) | Change::DeleteValue(id, _) => is_open(*id),
            Change::DeleteKey(id) => {
                let is_allowed =
                    !created.contains_key(id) && is_open(*id) && tree.can_delete(tree.actual(*id));
                let mut inside = alloc::vec![*id];
                while let Some(id) = inside.pop() {
                    deleted.insert(id);
                    inside.extend(tree.get(id).iter().flat_map(|key| &key.children));
                }
                is_allowed
            }
            // Only to leave what is created again as it was.
            Change::SignKey(id, trace) => {
                created.contains_key(id) && tree.get(*id).is_some_and(|key| key.trace == *trace)
            }
            Change::SignValue(id, name, trace) => {
                let value = tree.get(*id).and_then(|key| key.value(name));
                created.contains_key(id) && value.is_some_and(|value| value.trace == *trace)
            }
            Change::Boot(_) | Change::Name(..) | Change::Author(_) => false,
        };
        if !is_allowed {
            return Err(error::ACCESS_DENIED);
        }
    }
    Ok(())
}

/// Not for those that have been confined.
pub fn may_ask() -> bool {
    security::level() >= integrity::MEDIUM
}

/// Asks for some changes, or only for what there is to be on the disk if there are none.
pub fn ask(store: &Store, changes: &[Change]) -> Result {
    if !may_ask() {
        return Err(error::ACCESS_DENIED);
    }
    check(&store.tree, changes)?;
    let mut data = Vec::new();
    changes.iter().for_each(|change| change.encode(&mut data));
    let [generation, end] = store.point();
    let request = Parts::default().number(generation).number(end).put(&data);
    service::ask(keeper::REGISTRY, request).map(drop)
}

fn serve(client: &Client, request: &mut Reader) -> Result<Parts> {
    let point = [request.number()?, request.number()?];
    let changes = decode(request.take()?).ok_or(error::INVALID_PARAMETER)?;
    with(|store| {
        if changes.is_empty() {
            return store.flush();
        }
        if store.point() != point {
            return Err(CHANGED);
        }
        check(&store.tree, &changes)?;
        store.commit_as(&client.path, changes)
    })?;
    Ok(Parts::default())
}

/// What `regserver.exe` does. It only returns if it is not the one that the kernel has opened.
#[unsafe(no_mangle)]
pub extern "system" fn MiosServeRegistry() {
    service::serve(keeper::REGISTRY, serve);
}
