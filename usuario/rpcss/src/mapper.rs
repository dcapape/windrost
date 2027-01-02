//! `RpcEptMapper`: servers tell it where they attend each interface, and clients ask it. What a
//! program has said is forgotten when it ends.

use crate::server::{Message, listen, offer};
use rpc::error;
use rpc::mapper::{self, Answer, Entry, Lookup, Request, operation, status};
use rpc::tower::{Protocol, Tower};
use std::sync::{Mutex, PoisonError};

/// Somebody who has registered something.
struct Owner(usize);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherits: i32, id: u32) -> usize;
    fn WaitForSingleObject(handle: usize, ms: u32) -> u32;
    fn CloseHandle(handle: usize) -> i32;
}

impl Owner {
    fn new(id: u32) -> Option<Self> {
        const SYNCHRONIZE: u32 = 0x10_0000;
        // SAFETY: it has no requirements.
        let process = unsafe { OpenProcess(SYNCHRONIZE, 0, id) };
        (process != 0).then_some(Self(process))
    }

    fn is_there(&self) -> bool {
        const TIMEOUT: u32 = 258;
        // SAFETY: the handle is its own.
        unsafe { WaitForSingleObject(self.0, 0) == TIMEOUT }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { CloseHandle(self.0) };
    }
}

struct Known {
    entry: Entry,
    process: u32,
    owner: Owner,
}

/// The newest ones go first.
static KNOWN: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// More than a program can need.
const MOST_OF_ONE: usize = 4096;

fn with_known<T>(work: impl FnOnce(&mut Vec<Known>) -> T) -> T {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    known.retain(|one| one.owner.is_there());
    work(&mut known)
}

pub fn start() -> u32 {
    let functions = (0..operation::COUNT).map(|number| match number {
        operation::INSERT => attend::<{ operation::INSERT }> as crate::server::Function,
        operation::DELETE => attend::<{ operation::DELETE }>,
        operation::LOOKUP => attend::<{ operation::LOOKUP }>,
        operation::MAP => attend::<{ operation::MAP }>,
        _ => attend::<{ operation::FREE }>,
    });
    let error = offer(mapper::INTERFACE, functions.collect());
    if error != 0 {
        return error as u32;
    }
    let local = listen(Protocol::Local.name(), mapper::LOCAL);
    if local != 0 {
        return local as u32;
    }
    // Without a network, or with the port taken, this computer can still use it.
    listen(Protocol::Pipe.name(), mapper::PIPE);
    listen(Protocol::Tcp.name(), mapper::PORT);
    0
}

unsafe extern "system" fn attend<const NUMBER: u32>(message: *mut Message) {
    // SAFETY: the runtime gives the message.
    let message = unsafe { &mut *message };
    let client = message.client();
    let answer = Request::read(NUMBER, message.data()).and_then(|ask| attend_one(ask, client));
    message.answer(answer.map(|answer| answer.write()));
}

fn attend_one(request: Request, client: Option<u32>) -> Result<Answer, i32> {
    Ok(match request {
        Request::Insert { entries, replaces } => {
            let client = client.ok_or(error::ACCESS_DENIED)?;
            Answer::Done(insert(entries, replaces, client)?)
        }
        Request::Delete { entries } => {
            let client = client.ok_or(error::ACCESS_DENIED)?;
            Answer::Done(delete(&entries, client))
        }
        Request::Lookup(ask) => look(&ask),
        Request::Map {
            object,
            tower,
            handle,
            most,
        } => map(object, &tower, handle, most),
        Request::Free { .. } => Answer::Freed(status::OK),
    })
}

/// The same interface, for the same object and through the same protocol.
fn is_alike(one: &Entry, other: &Entry) -> bool {
    one.object == other.object
        && one.tower.interface == other.tower.interface
        && one.tower.protocol == other.tower.protocol
}

fn is_same(one: &Entry, other: &Entry) -> bool {
    is_alike(one, other) && one.tower.endpoint == other.tower.endpoint
}

fn insert(entries: Vec<Entry>, replaces: bool, process: u32) -> Result<u32, i32> {
    with_known(|known| {
        let own = known.iter().filter(|one| one.process == process).count();
        if own + entries.len() > MOST_OF_ONE {
            return Err(error::OUT_OF_MEMORY);
        }
        // Nobody can take the place of another program: only what is their own is replaced.
        known.retain(|one| {
            let is_gone = entries.iter().any(|new| match replaces {
                true => is_alike(&one.entry, new),
                false => is_same(&one.entry, new),
            });
            one.process != process || !is_gone
        });
        for entry in entries {
            let owner = Owner::new(process).ok_or(error::ACCESS_DENIED)?;
            let new = Known {
                entry,
                process,
                owner,
            };
            known.push(new);
        }
        Ok(status::OK)
    })
}

fn delete(entries: &[Entry], process: u32) -> u32 {
    with_known(|known| {
        let before = known.len();
        known.retain(|one| {
            one.process != process || !entries.iter().any(|old| is_same(&one.entry, old))
        });
        match known.len() == before {
            true => status::NOT_REGISTERED,
            false => status::OK,
        }
    })
}

/// Where the previous question ended is a number, which has to be kept nowhere.
fn place(handle: &[u8; 20]) -> usize {
    let bytes = [handle[4], handle[5], handle[6], handle[7]];
    u32::from_le_bytes(bytes) as usize
}

fn handle(place: Option<usize>) -> [u8; 20] {
    let mut handle = [0; 20];
    if let Some(place) = place {
        handle[4..8].copy_from_slice(&(place as u32).to_le_bytes());
        // It cannot be taken for an empty one.
        handle[8] = 1;
    }
    handle
}

/// Part of a list, and where the next part starts if there is more.
fn part<T>(all: Vec<T>, from: usize, most: usize) -> (Vec<T>, Option<usize>) {
    let left = all.len().saturating_sub(from);
    let part: Vec<T> = all.into_iter().skip(from).take(most).collect();
    let next = (left > most).then_some(from + most);
    (part, next)
}

fn status_of(is_empty: bool) -> u32 {
    match is_empty {
        true => status::NOT_REGISTERED,
        false => status::OK,
    }
}

const MOST: u32 = 100;

fn look(ask: &Lookup) -> Answer {
    const BY_INTERFACE: u32 = 1;
    const BY_OBJECT: u32 = 2;
    const BY_BOTH: u32 = 3;
    let is_version = |tower: &Tower| {
        let (own, wanted) = (&tower.interface, &ask.interface);
        let (own, wanted) = ((own.major, own.minor), (wanted.major, wanted.minor));
        match ask.version {
            1 => true,
            2 => own.0 == wanted.0 && own.1 >= wanted.1,
            3 => own == wanted,
            4 => own.0 == wanted.0,
            5 => own <= wanted,
            _ => false,
        }
    };
    let is_interface =
        |one: &Entry| one.tower.interface.id == ask.interface.id && is_version(&one.tower);
    let found: Vec<Entry> = with_known(|known| {
        let entries = known.iter().rev().map(|one| &one.entry);
        let wanted = entries.filter(|one| match ask.kind {
            BY_INTERFACE => is_interface(one),
            BY_OBJECT => one.object == ask.object,
            BY_BOTH => is_interface(one) && one.object == ask.object,
            _ => true,
        });
        wanted.cloned().collect()
    });
    let most = ask.most.min(MOST);
    let (entries, next) = part(found, place(&ask.handle), most as usize);
    Answer::Entries {
        handle: handle(next),
        most: ask.most,
        status: status_of(entries.is_empty()),
        entries,
    }
}

fn map(object: [u8; 16], wanted: &Tower, from: [u8; 20], most: u32) -> Answer {
    let found: Vec<Tower> = with_known(|known| {
        let fits = |one: &&Known| {
            one.entry.tower.protocol == wanted.protocol
                && one.entry.tower.interface.attends(&wanted.interface)
                && one.entry.tower.format == wanted.format
        };
        // The ones for that object go first, and then those for any.
        let all = || known.iter().rev().filter(fits);
        let own = all().filter(|one| one.entry.object == object);
        let any = all().filter(|one| object != [0; 16] && one.entry.object == [0; 16]);
        own.chain(any).map(|one| one.entry.tower.clone()).collect()
    });
    let (towers, next) = part(found, place(&from), most.min(MOST) as usize);
    Answer::Towers {
        handle: handle(next),
        most,
        status: status_of(towers.is_empty()),
        towers,
    }
}
