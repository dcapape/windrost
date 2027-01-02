//! What has to be noted in the security log about the keys: the list of a key says so (its `SACL`),
//! as with the files. As it is the program itself that uses the registry, it is also the one that
//! tells it to the kernel, which passes it on to `services.exe` saying who it is. That one looks at
//! whether it had to and writes it. A program that reads the file of the registry on its own is not
//! noted.
//!
//! It is told once this program no longer has the registry: until then it may have to try again.

use super::security::{self, audited};
use super::store::with;
use super::tree::{self, Id, Tree, Value};
use super::{BINARY, DWORD, KEY_DELETED, MULTI_SZ, QWORD, Result, find, is_text, units};
use crate::native::NtSecurityControl;
use crate::service::Parts;
use crate::text::wide;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access::{self, Identity};
use comun::audit::{LARGEST_KEY_NOTE, noted};
use comun::nt::security::NOTE_KEY;
use comun::user::Lock;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

#[derive(PartialEq)]
struct Note {
    kind: u64,
    path: Vec<u16>,
    key: u64,
    rights: u32,
    /// Only if a value has changed: its name, what it was and what it is.
    change: Option<(Vec<u16>, Option<Shown>, Option<Shown>)>,
}

/// The type of a value and what it has.
type Shown = (u32, Vec<u16>);

static NOTES: Lock<Vec<Note>> = Lock::new(Vec::new());
static HAS_NOTES: AtomicBool = AtomicBool::new(false);
/// It is one of the programs that this goes through.
static IS_OFF: AtomicBool = AtomicBool::new(false);

/// This program is one of those that the others need for the registry or the log.
pub fn turn_off() {
    IS_OFF.store(true, SeqCst);
}

/// `\REGISTRY\MACHINE\…`
pub fn path_of(tree: &Tree, mut id: Id) -> Result<Vec<u16>> {
    let mut parts = Vec::new();
    while let Some(parent) = tree.parent(id) {
        parts.push(tree.get(id).ok_or(KEY_DELETED)?.name.clone());
        id = parent;
    }
    let root = match id {
        tree::MACHINE => r"\REGISTRY\MACHINE",
        tree::USERS => r"\REGISTRY\USER",
        _ => return Err(KEY_DELETED),
    };
    parts.push(root.encode_utf16().collect());
    parts.reverse();
    Ok(parts.join(&(b'\\' as u16)))
}

fn add(note: Note) {
    let mut notes = NOTES.lock();
    // What is done may have been tried several times.
    if !notes.contains(&note) {
        notes.push(note);
        HAS_NOTES.store(true, SeqCst);
    }
}

/// Someone has asked for a key with those rights. If they have been given, `key` is its handle.
pub fn used(tree: &Tree, id: Id, rights: u32, key: Option<u64>) {
    if IS_OFF.load(SeqCst) {
        return;
    }
    let rights = audited(
        tree,
        id,
        crate::security::who().identity(),
        rights,
        key.is_some(),
    );
    if rights == 0 {
        return;
    }
    if let Ok(path) = path_of(tree, id) {
        add(Note {
            kind: if key.is_some() {
                noted::USED
            } else {
                noted::DENIED
            },
            path,
            key: key.unwrap_or(0),
            rights,
            change: None,
        });
    }
}

fn show(value: &Value) -> Shown {
    let data = &value.data;
    let number = || {
        let mut eight = [0; 8];
        let size = data.len().min(8);
        eight[..size].copy_from_slice(&data[..size]);
        alloc::format!("{}", u64::from_le_bytes(eight))
    };
    /// It is for reading it, not for having it again.
    const MOST: usize = 1024;
    let mut text = match value.kind {
        kind if is_text(kind) => {
            let mut text = units(data);
            while text.last() == Some(&0) {
                text.pop();
            }
            if kind == MULTI_SZ {
                text.iter_mut()
                    .filter(|unit| **unit == 0)
                    .for_each(|unit| *unit = b'\n' as u16);
            }
            text
        }
        DWORD | QWORD => number().encode_utf16().collect(),
        // Windows does not show these either.
        BINARY => Vec::new(),
        _ => Vec::new(),
    };
    text.truncate(MOST);
    (value.kind, text)
}

/// The value of a key changes. Without a new one, it goes away.
pub fn changed(tree: &Tree, id: Id, key: u64, old: Option<&Value>, new: Option<&Value>) {
    let Some(value) = new.or(old).filter(|_| !IS_OFF.load(SeqCst)) else {
        return;
    };
    let who = crate::security::who();
    let rights = audited(tree, id, who.identity(), super::SET_VALUE, true);
    if rights == 0 {
        return;
    }
    if let Ok(path) = path_of(tree, id) {
        add(Note {
            kind: noted::CHANGED,
            path,
            key,
            rights,
            change: Some((value.name.clone(), old.map(show), new.map(show))),
        });
    }
}

/// Tells what there is. Whatever cannot be told is lost: the program goes on.
pub fn flush() {
    if !HAS_NOTES.swap(false, SeqCst) {
        return;
    }
    for note in core::mem::take(&mut *NOTES.lock()) {
        let parts = Parts::default()
            .text(&note.path)
            .number(note.kind)
            .number(note.key)
            .number(note.rights.into());
        let parts = match &note.change {
            None => parts,
            Some((name, old, new)) => {
                let parts = parts.text(name);
                [old, new].into_iter().fold(parts, |parts, one| match one {
                    None => parts.number(0).number(0).text(&[]),
                    Some((kind, text)) => parts.number(1).number((*kind).into()).text(text),
                })
            }
        };
        let Parts(data) = parts;
        if data.len() <= LARGEST_KEY_NOTE {
            let (at, size) = (data.as_ptr() as u64, data.len() as u32);
            // SAFETY: the size is that of the block.
            _ = unsafe { NtSecurityControl(NOTE_KEY, at, size, 0, 0, null_mut()) };
        }
    }
}

/// For `services.exe`: which of those rights of a key have to be noted if someone asks for them: its
/// level, its identifier and then those of its groups.
///
/// # Safety
///
/// The path has to end in a null, and `who` has to have that size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosNotedOfKey(
    path: *const u16,
    level: u32,
    who: *const u8,
    size: u32,
    rights: u32,
    is_let: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let who = unsafe { core::slice::from_raw_parts(who, size as usize) };
    let Some(user) = access::sid(who) else {
        return 0;
    };
    let by = Identity {
        level,
        user,
        groups: &who[user.len()..],
    };
    // SAFETY: the same.
    let path = String::from_utf16_lossy(unsafe { wide(path) });
    let roots = [
        (r"\REGISTRY\MACHINE", tree::MACHINE),
        (r"\REGISTRY\USER", tree::USERS),
    ];
    let found = roots
        .iter()
        .find_map(|(name, id)| Some((*id, path.strip_prefix(name)?)));
    let Some((root, rest)) = found else {
        return 0;
    };
    let rest: Vec<u16> = rest.trim_start_matches('\\').encode_utf16().collect();
    with(|store| {
        let id = find(&store.tree, &[root], &rest)?[0];
        Ok(security::audited(&store.tree, id, by, rights, is_let != 0))
    })
    .unwrap_or(0)
}
