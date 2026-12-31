//! The folders of others, wherever they are: those that the computer shares with a virtual machine
//! (`host/folders.rs`) and those of other computers of the network. The kernel does not speak SMB:
//! what is asked of the latter waits here in a queue for `lanman.exe`, the program of the
//! `LanmanWorkstation` service, to do it and answer (`comun::redirector`).

use crate::host::folders;
pub use crate::host::folders::{Info, Outcome, Space};
use crate::process::Process;
use crate::scheduler::{self, WaitFor};
use crate::sync::Mutex;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::redirector::{self as protocol, MOST_DATA, Opened, Plain, Request, operation};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

type Result<T = ()> = core::result::Result<T, Status>;

/// What the roots of the network have. Those of VirtualBox are small numbers.
const NETWORK: u32 = 1 << 31;
/// How long an answer is waited for. The program gives up before.
const PATIENCE_MS: u64 = 90_000;
/// How often it is checked that someone is still going to answer.
const CHECK_MS: u64 = 500;
/// The most that waits to be taken: more means that nobody is taking it.
const MOST_WAITING: usize = 4096;

pub fn is_network(root: u32) -> bool {
    root & NETWORK != 0
}

pub fn root_of(number: u32) -> u32 {
    number | NETWORK
}

/// Where whoever asks waits.
struct Slot {
    done: AtomicBool,
    answer: Mutex<Result<Vec<u8>>>,
}

impl Slot {
    fn key(&self) -> usize {
        &raw const *self as usize
    }

    fn give(&self, answer: Result<Vec<u8>>) {
        *self.answer.lock() = answer;
        self.done.store(true, SeqCst);
        scheduler::wake(self.key());
    }
}

struct State {
    /// Whoever answers.
    server: Option<Weak<Process>>,
    last: u64,
    queue: VecDeque<(Request, Vec<u8>)>,
    slots: BTreeMap<u64, Arc<Slot>>,
}

static STATE: Mutex<State> = Mutex::new(State {
    server: None,
    last: 0,
    queue: VecDeque::new(),
    slots: BTreeMap::new(),
});
/// How many there are in the queue, for whoever waits for the next one.
static QUEUED: AtomicUsize = AtomicUsize::new(0);

fn queue_key() -> usize {
    &raw const QUEUED as usize
}

impl State {
    fn is_served(&self) -> bool {
        let server = self.server.as_ref().and_then(Weak::upgrade);
        server.is_some_and(|process| !process.has_ended())
    }

    /// Nobody is going to answer what was asked for.
    fn clear(&mut self) {
        self.server = None;
        self.queue.clear();
        QUEUED.store(0, SeqCst);
        for (_, slot) in core::mem::take(&mut self.slots) {
            slot.give(Err(Status::CONNECTION_DISCONNECTED));
        }
    }
}

/// Whether there is someone to ask. If it has just ended, what depended on it goes too.
pub fn is_served() -> bool {
    let mut state = STATE.lock();
    if state.server.is_none() {
        return false;
    }
    let is_served = state.is_served();
    if !is_served {
        state.clear();
        drop(state);
        crate::fs::forget_network();
    }
    is_served
}

/// Whether that process is the one that answers.
pub fn serves(process: &Arc<Process>) -> bool {
    let state = STATE.lock();
    let server = state.server.as_ref().and_then(Weak::upgrade);
    server.is_some_and(|server| Arc::ptr_eq(&server, process))
}

/// Leaves it in the queue. Without a slot, nobody waits for the answer.
fn put(
    operation: u32,
    root: u32,
    handle: u64,
    values: [u64; 3],
    data: Vec<u8>,
    slot: Option<Arc<Slot>>,
) -> Result<u64> {
    let mut state = STATE.lock();
    if state.queue.len() >= MOST_WAITING {
        return Err(Status::NO_MEMORY);
    }
    let mut request = Request {
        number: 0,
        operation,
        root: root & !NETWORK,
        handle,
        values,
        size: data.len() as u64,
    };
    if let Some(slot) = slot {
        state.last += 1;
        request.number = state.last;
        state.slots.insert(request.number, slot);
    }
    state.queue.push_back((request, data));
    QUEUED.fetch_add(1, SeqCst);
    drop(state);
    scheduler::wake_one(queue_key());
    Ok(request.number)
}

fn ask(operation: u32, root: u32, handle: u64, values: [u64; 3], data: Vec<u8>) -> Result<Vec<u8>> {
    if !is_served() {
        return Err(Status::BAD_NETWORK_PATH);
    }
    let slot = Arc::new(Slot {
        done: AtomicBool::new(false),
        answer: Mutex::new(Err(Status::IO_TIMEOUT)),
    });
    let number = put(operation, root, handle, values, data, Some(slot.clone()))?;
    let deadline = scheduler::deadline(PATIENCE_MS);
    let thread = scheduler::current_thread();
    let is_doomed = || thread.as_ref().is_some_and(|thread| thread.is_doomed());
    while !slot.done.load(SeqCst) {
        let late = scheduler::ticks() >= deadline;
        if late || is_doomed() || !is_served() {
            // Whoever answers is told that nobody was waiting, so that it leaves nothing open.
            STATE.lock().slots.remove(&number);
            if slot.done.load(SeqCst) {
                break;
            }
            return Err(match late {
                true => Status::IO_TIMEOUT,
                false => Status::CONNECTION_DISCONNECTED,
            });
        }
        let check = scheduler::deadline(CHECK_MS).min(deadline);
        scheduler::block(WaitFor::Key(slot.key()), Some(check), || {
            !slot.done.load(SeqCst) && !is_doomed()
        });
    }
    core::mem::replace(&mut *slot.answer.lock(), Err(Status::UNSUCCESSFUL))
}

/// Gives the next request to whoever answers, once there is one. `take` says whether it has been
/// able to keep it; if not, it stays the first.
pub fn next(
    process: &Arc<Process>,
    is_doomed: impl Fn() -> bool,
    take: impl FnOnce(&Request, &[u8]) -> Result,
) -> Result {
    loop {
        {
            let mut state = STATE.lock();
            let server = state.server.as_ref().and_then(Weak::upgrade);
            match server {
                Some(server) if Arc::ptr_eq(&server, process) => {}
                Some(server) if !server.has_ended() => return Err(Status::ACCESS_DENIED),
                _ => {
                    state.clear();
                    state.server = Some(Arc::downgrade(process));
                    drop(state);
                    crate::fs::forget_network();
                    continue;
                }
            }
            if let Some((request, data)) = state.queue.pop_front() {
                let taken = take(&request, &data);
                match taken {
                    Ok(()) => _ = QUEUED.fetch_sub(1, SeqCst),
                    Err(_) => state.queue.push_front((request, data)),
                }
                return taken;
            }
        }
        if is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        scheduler::block(WaitFor::Key(queue_key()), None, || {
            QUEUED.load(SeqCst) == 0 && !is_doomed()
        });
    }
}

pub fn reply(number: u64, status: Status, data: Vec<u8>) -> Result {
    let slot = STATE.lock().slots.remove(&number);
    let slot = slot.ok_or(Status::NOT_FOUND)?;
    slot.give(match status.is_success() {
        true => Ok(data),
        false => Err(status),
    });
    Ok(())
}

const WRONG: Status = Status::IO_DEVICE_ERROR;

fn plain<T: Plain>(data: &[u8]) -> Result<T> {
    T::split(data).map(|(value, _)| value).ok_or(WRONG)
}

fn info_of(info: protocol::Info) -> Info {
    Info {
        attributes: info.attributes as u8,
        size: info.size,
        created: info.created,
        modified: info.modified,
    }
}

/// Starts using a folder of another computer.
pub fn connect(server: &str, share: &str) -> Result<u32> {
    let name = alloc::format!("{server}\\{share}");
    let answer = ask(operation::CONNECT, 0, 0, [0; 3], name.into_bytes())?;
    Ok(root_of(plain::<u64>(&answer)? as u32))
}

/// A machine that recovers its state is no longer in the same session of VirtualBox. With the
/// network, `lanman.exe` opens again what has to be.
pub fn session(root: u32) -> u64 {
    match is_network(root) {
        true => 0,
        false => folders::session(),
    }
}

/// Opens something, or only looks at it. The handle is only valid if it exists in the end.
pub fn create(root: u32, path: &str, flags: u32, attributes: u32) -> Result<(u64, Outcome, Info)> {
    if !is_network(root) {
        return folders::create(root, path, flags, attributes);
    }
    let values = [flags as u64, attributes as u64, 0];
    let answer = ask(operation::CREATE, root, 0, values, path.as_bytes().to_vec())?;
    let opened: Opened = plain(&answer)?;
    let outcome = match opened.outcome as u32 {
        protocol::outcome::NO_PATH => Outcome::NoPath,
        protocol::outcome::NO_FILE => Outcome::NoFile,
        protocol::outcome::EXISTS => Outcome::Exists,
        protocol::outcome::CREATED => Outcome::Created,
        protocol::outcome::REPLACED => Outcome::Replaced,
        _ => return Err(WRONG),
    };
    Ok((opened.handle, outcome, info_of(opened.info)))
}

pub fn close(root: u32, handle: u64) {
    if !is_network(root) {
        return folders::close(root, handle);
    }
    if is_served() {
        // There is nobody left to tell.
        _ = put(operation::CLOSE, root, handle, [0; 3], Vec::new(), None);
    }
}

pub fn flush(root: u32, handle: u64) -> Result {
    match is_network(root) {
        true => ask(operation::FLUSH, root, handle, [0; 3], Vec::new()).map(drop),
        false => folders::flush(root, handle),
    }
}

/// Returns how much there was.
pub fn read(root: u32, handle: u64, offset: u64, buffer: &mut [u8]) -> Result<usize> {
    if !is_network(root) {
        return folders::read(root, handle, offset, buffer);
    }
    let mut done = 0;
    while done < buffer.len() {
        let part = &mut buffer[done..];
        let wanted = part.len().min(MOST_DATA);
        let values = [offset + done as u64, wanted as u64, 0];
        let data = ask(operation::READ, root, handle, values, Vec::new())?;
        let count = data.len().min(wanted);
        part[..count].copy_from_slice(&data[..count]);
        done += count;
        if count < wanted {
            break;
        }
    }
    Ok(done)
}

pub fn write(root: u32, handle: u64, offset: u64, data: &[u8]) -> Result {
    if !is_network(root) {
        return folders::write(root, handle, offset, data);
    }
    let mut done = 0;
    while done < data.len() {
        let part = &data[done..][..(data.len() - done).min(MOST_DATA)];
        let values = [offset + done as u64, 0, 0];
        let answer = ask(operation::WRITE, root, handle, values, part.to_vec())?;
        let count = plain::<u64>(&answer)? as usize;
        if count == 0 || count > part.len() {
            return Err(Status::DISK_FULL);
        }
        done += count;
    }
    Ok(())
}

/// What there is in a folder that is open. `all` is its path, ending in `\*`.
pub fn list(root: u32, handle: u64, all: &str) -> Result<Vec<(String, Info)>> {
    if !is_network(root) {
        return folders::list(root, handle, all);
    }
    let answer = ask(
        operation::LIST,
        root,
        handle,
        [0; 3],
        all.as_bytes().to_vec(),
    )?;
    let (mut found, mut rest) = (Vec::new(), &answer[..]);
    while !rest.is_empty() {
        let (info, after) = protocol::Info::split(rest).ok_or(WRONG)?;
        let (size, after) = u64::split(after).ok_or(WRONG)?;
        let (name, after) = after.split_at_checked(size as usize).ok_or(WRONG)?;
        let name = core::str::from_utf8(name).map_err(|_| WRONG)?;
        found.push((name.into(), info_of(info)));
        rest = after;
    }
    Ok(found)
}

pub fn info(root: u32, handle: u64) -> Result<Info> {
    if !is_network(root) {
        return folders::info(root, handle);
    }
    let answer = ask(operation::INFO, root, handle, [0; 3], Vec::new())?;
    plain(&answer).map(info_of)
}

/// Changes the attributes and the dates; a zero keeps the existing value. Returns how it is left.
pub fn set_info(
    root: u32,
    handle: u64,
    attributes: u32,
    created: i64,
    modified: i64,
) -> Result<Info> {
    if !is_network(root) {
        return folders::set_info(root, handle, attributes, created, modified);
    }
    let values = [
        attributes as u64,
        created.max(0) as u64,
        modified.max(0) as u64,
    ];
    let answer = ask(operation::SET_INFO, root, handle, values, Vec::new())?;
    plain(&answer).map(info_of)
}

pub fn set_size(root: u32, handle: u64, size: u64) -> Result {
    match is_network(root) {
        true => ask(operation::SET_SIZE, root, handle, [size, 0, 0], Vec::new()).map(drop),
        false => folders::set_size(root, handle, size),
    }
}

/// How much fits, and what the volume is called if it is known.
pub fn space(root: u32, handle: u64) -> Result<(Space, Option<String>)> {
    if !is_network(root) {
        return Ok((folders::space(root, handle)?, None));
    }
    let answer = ask(operation::SPACE, root, handle, [0; 3], Vec::new())?;
    let (space, name) = protocol::Space::split(&answer).ok_or(WRONG)?;
    let name = core::str::from_utf8(name).map_err(|_| WRONG)?;
    let space = Space {
        total: space.total,
        free: space.free,
        unit: space.unit,
        sector: space.sector,
        serial: space.serial,
    };
    Ok((space, Some(name.into())))
}

/// Deletes a file or an empty folder.
pub fn remove(root: u32, path: &str, is_directory: bool) -> Result {
    if !is_network(root) {
        return folders::remove(root, path, is_directory);
    }
    let values = [is_directory as u64, 0, 0];
    ask(operation::REMOVE, root, 0, values, path.as_bytes().to_vec()).map(drop)
}

pub fn rename(root: u32, from: &str, to: &str, is_directory: bool, replace: bool) -> Result {
    if !is_network(root) {
        return folders::rename(root, from, to, is_directory, replace);
    }
    let values = [is_directory as u64, replace as u64, 0];
    let both = alloc::format!("{from}\0{to}").into_bytes();
    ask(operation::RENAME, root, 0, values, both).map(drop)
}
