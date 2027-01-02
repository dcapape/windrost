//! The programs without the rights of an administrator cannot write the files of the registry, but
//! they can change what belongs to the user, and any other key whose permissions let them.
//! `regserver.exe` does it for them, after checking it: the kernel opens it above all the others the first time that it is needed.
//!
//! The changes are worked out by whoever asks for them, with the registry as it has read it. If in
//! the meantime someone else has changed something, it has to read it and work them out again.

use super::security::{self, Own};
use super::store::{Store, with_user};
use super::tree::{Change, Id, Tree, decode};
use super::{DELETE, MAX_KEY_NAME, MAX_VALUE_NAME, SET_VALUE};
use crate::error;
use crate::security::{level, who, who_of_process};
use crate::service::{self, Client, Parts, Reader, Result};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use comun::access::{Identity, LIST_PART};
use comun::keeper;
use comun::nt::integrity;

/// What it answers if something has changed in the meantime: `ERROR_RETRY`.
pub const CHANGED: u32 = 1237;

/// How many keys a key is inside of. As in Windows, there is a limit.
const DEEPEST: usize = 512;

fn depth_of(tree: &Tree, id: Id) -> usize {
    let start = Some(tree.actual(id));
    core::iter::successors(start, |&id| tree.parent(id)).count()
}

/// Whether a program of that account can make the whole of a batch of changes.
pub fn check(tree: &Tree, changes: &[Change], by: Identity) -> Result {
    // The ones it creates, with how deep they are, and those that it deletes and may create again:
    // this is how a key changes its name.
    let (mut created, mut deleted) = (BTreeMap::new(), BTreeSet::new());
    // The numbers are in order: there are no more than changes. And each part has its own.
    let is_next = |id: Id, parent: Id| {
        let (part, count) = (tree.part(parent), changes.len() as Id);
        let next = tree.next_in(part);
        tree.part(id) == part && (next..next.saturating_add(count)).contains(&id)
    };
    // The date only changes along with something else: the key itself or one inside.
    let mut touched = BTreeSet::new();
    for change in changes {
        match change {
            Change::Create { id, parent, .. } => touched.extend([*id, *parent]),
            Change::Set(id, _) | Change::DeleteValue(id, _) => _ = touched.insert(*id),
            Change::DeleteKey(id) => touched.extend(tree.parent(tree.actual(*id))),
            _ => {}
        }
    }
    // When the list of a key changes, those inside may keep what they inherited from it.
    let protected: BTreeSet<Id> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Protect(id, _) => Some(tree.actual(*id)),
            _ => None,
        })
        .collect();
    let keeps = |id: Id, own: &Own| {
        let id = tree.actual(id);
        tree.parent(id)
            .is_some_and(|parent| protected.contains(&parent))
            && security::kept(tree, id, LIST_PART).as_ref() == Some(own)
    };
    let grants = |id: Id, access: u32| security::granted(tree, id, by) & access == access;
    for change in changes {
        let may = |id: Id, access: u32| {
            created.contains_key(&id) || !deleted.contains(&id) && grants(id, access)
        };
        let is_allowed = match change {
            Change::Create {
                id, parent, name, ..
            } => {
                let is_back = deleted.contains(id) && tree.part(*id) == tree.part(*parent);
                let is_new = is_next(*id, *parent) || is_back;
                let depth = 1 + match created.get(parent) {
                    Some(depth) => *depth,
                    None => depth_of(tree, *parent),
                };
                let is_name = !name.is_empty()
                    && name.len() <= MAX_KEY_NAME
                    && !name.contains(&(b'\\' as u16));
                let is_allowed = may(*parent, security::CREATE_SUB_KEY)
                    && is_new
                    && !created.contains_key(id)
                    && depth <= DEEPEST
                    && is_name;
                if is_allowed {
                    created.insert(*id, depth);
                }
                is_allowed
            }
            Change::Set(id, value) => may(*id, SET_VALUE) && value.name.len() <= MAX_VALUE_NAME,
            Change::DeleteValue(id, _) => may(*id, SET_VALUE),
            Change::Touch(id, _) => touched.contains(id),
            Change::DeleteKey(id) => {
                let actual = tree.actual(*id);
                let mut is_allowed = !created.contains_key(id) && tree.can_delete(actual);
                let mut inside = alloc::vec![actual];
                while let Some(id) = inside.pop() {
                    is_allowed &= !deleted.contains(&id) && grants(id, DELETE);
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
            Change::Protect(id, own) => {
                let none = Own::default();
                let old = tree
                    .get(tree.actual(*id))
                    .map_or(&none, |key| &key.security);
                match deleted.contains(id) {
                    true => created.contains_key(id) && own == old,
                    false => {
                        keeps(*id, own)
                            || own.is_owner_allowed(old, by) && may(*id, old.needed(own))
                    }
                }
            }
            Change::Boot(_) | Change::Name(..) | Change::Author(_) => false,
        };
        if !is_allowed {
            return Err(error::ACCESS_DENIED);
        }
    }
    // One that is created again has to be as protected as it was.
    let is_kept = |id: &Id| {
        !deleted.contains(id)
            || tree.get(*id).is_none_or(|key| key.security.is_default())
            || changes
                .iter()
                .any(|change| matches!(change, Change::Protect(own, _) if own == id))
    };
    match created.keys().all(is_kept) {
        true => Ok(()),
        false => Err(error::ACCESS_DENIED),
    }
}

/// Not for those that have been confined.
pub fn may_ask() -> bool {
    level() >= integrity::MEDIUM
}

/// Asks for some changes, or only for what there is to be on the disk if there are none.
pub fn ask(store: &Store, changes: &[Change]) -> Result {
    if !may_ask() {
        return Err(error::ACCESS_DENIED);
    }
    check(&store.tree, changes, who().identity())?;
    let mut data = Vec::new();
    changes.iter().for_each(|change| change.encode(&mut data));
    let point = store.point().into_iter();
    let request = point.fold(Parts::default(), |request, number| request.number(number));
    let request = request.put(&data);
    service::ask(keeper::REGISTRY, request).map(drop)
}

fn serve(client: &Client, request: &mut Reader) -> Result<Parts> {
    let mut number = || request.number();
    let point = [number()?, number()?, number()?, number()?];
    let changes = decode(request.take()?).ok_or(error::INVALID_PARAMETER)?;
    let who = who_of_process(client.process.0)?;
    // `HKEY_CURRENT_USER` is that of whoever asks for it.
    with_user(&who.user, |store| {
        if changes.is_empty() {
            return store.flush();
        }
        if store.point() != point {
            return Err(CHANGED);
        }
        check(&store.tree, &changes, who.identity())?;
        store.commit_as(&client.path, &who.user, changes)
    })?;
    Ok(Parts::default())
}

/// What `regserver.exe` does. It only returns if it is not the one that the kernel has opened.
#[unsafe(no_mangle)]
pub extern "system" fn MiosServeRegistry() {
    super::noted::turn_off();
    service::serve(keeper::REGISTRY, serve);
}
