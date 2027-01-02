//! The names of the pipes (`\\.\pipe\…`) and their instances. Each instance serves one client, and
//! those with the same name share out the ones that arrive.
//!
//! The locks are always taken in this order: the names, the list of instances and the state of an
//! instance. That of a connection is not held together with any other.

use super::{Access, CLIENT, Connection, Ended, Outcome, PipeEnd, Request, SERVER, Started};
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::security;
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::{PipeLocalInformation, Status, file, integrity, pipe};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Space of those created by `CreatePipe`, in each direction.
const CAPACITY: u32 = 64 * 1024;

/// Those that exist, by their name in lowercase.
static NAMES: Mutex<BTreeMap<String, Arc<Family>>> = Mutex::new(BTreeMap::new());

/// What the instances of a name share.
struct Family {
    /// Which way the data goes, one of those in `comun::nt::pipe`.
    configuration: u32,
    messages: bool,
    maximum: u32,
    /// Timeout of `WaitNamedPipe` if no other is given, in milliseconds.
    timeout: u64,
    /// Whoever created the first one, see `security`.
    owner: security::Who,
    instances: Mutex<Vec<Arc<Instance>>>,
    /// It changes with each instance that becomes free or is closed.
    changes: AtomicUsize,
}

/// What a server sees.
pub struct Instance {
    family: Arc<Family>,
    phase: Mutex<Phase>,
    outgoing: u32,
    incoming: u32,
    /// Process that created it.
    pub process: u64,
}

pub enum Phase {
    /// Free, and who is waiting for a client to arrive.
    Listening(Vec<Request>),
    Connected(Arc<Connection>),
    /// It does not accept clients until it listens again.
    Disconnected,
}

/// What is requested on creating an instance.
pub struct Creation {
    pub access: Access,
    pub configuration: u32,
    /// It has to be the first one of its name.
    pub first: bool,
    pub messages: bool,
    pub by_message: bool,
    pub no_wait: bool,
    pub maximum: u32,
    pub incoming: u32,
    pub outgoing: u32,
    pub timeout: u64,
    pub process: u64,
}

impl Family {
    fn new(creation: &Creation) -> Arc<Self> {
        Arc::new(Self {
            configuration: creation.configuration,
            messages: creation.messages,
            maximum: creation.maximum,
            timeout: creation.timeout,
            owner: security::who(),
            instances: Mutex::new(Vec::new()),
            changes: AtomicUsize::new(0),
        })
    }

    fn key(&self) -> usize {
        &raw const self.changes as usize
    }

    /// Notifies those waiting for a free instance.
    fn announce(&self) {
        self.changes.fetch_add(1, Relaxed);
        scheduler::wake(self.key());
    }

    fn add(self: &Arc<Self>, creation: &Creation) -> Result<PipeEnd, Status> {
        let instance = Arc::new(Instance {
            family: self.clone(),
            phase: Mutex::new(Phase::Listening(Vec::new())),
            outgoing: creation.outgoing,
            incoming: creation.incoming,
            process: creation.process,
        });
        {
            let mut instances = self.instances.lock();
            if instances.len() >= self.maximum as usize {
                return Err(Status::INSTANCE_NOT_AVAILABLE);
            }
            instances.push(instance.clone());
        }
        self.announce();
        let end = PipeEnd::new(SERVER, instance, None, creation.access);
        // The type is that of the first instance, even if this one asks for another.
        let by_message = creation.by_message && self.messages;
        end.by_message.store(by_message, Relaxed);
        end.no_wait.store(creation.no_wait, Relaxed);
        Ok(end)
    }
}

fn check(creation: &Creation) -> Result<(), Status> {
    match creation.maximum == 0 || creation.by_message && !creation.messages {
        true => Err(Status::INVALID_PARAMETER),
        false => Ok(()),
    }
}

/// The name of a pipe for whoever asks for it. Those of a confined program, which start with
/// `LOCAL\\`, are its own; the others cannot be reached from inside.
fn own_name(name: &str) -> Result<String, Status> {
    const OWN: &str = r"local\";
    let name = name.to_lowercase();
    let Some(container) = security::container() else {
        return Ok(name);
    };
    if !name.starts_with(OWN) {
        return Err(Status::ACCESS_DENIED);
    }
    let package = container.what().package().iter();
    let package: String = package.map(|byte| alloc::format!("{byte:02x}")).collect();
    // No name has a null.
    Ok(alloc::format!("\0{package}\\{name}"))
}

/// Creates an instance of a named pipe.
pub fn create(name: &str, creation: &Creation) -> Result<PipeEnd, Status> {
    check(creation)?;
    let name = own_name(name)?;
    // Whoever talks to one of these knows that the system is on the other side: for those that the kernel
    // opens, nothing less than them.
    if name.starts_with(keeper::PREFIX) {
        let is_of_system =
            name == keeper::NAMES || keeper::SERVICES.iter().any(|one| one.0 == name);
        security::require(match is_of_system {
            true => integrity::SYSTEM,
            false => integrity::HIGH,
        })?;
    }
    let mut names = NAMES.lock();
    if let Some(family) = names.get(&name) {
        if creation.first || creation.configuration != family.configuration {
            return Err(Status::ACCESS_DENIED);
        }
        // Nobody can pass itself off as a server that is trusted more, or that is of another user.
        family.owner.check()?;
        return family.add(creation);
    }
    let family = Family::new(creation);
    names.insert(name, family.clone());
    family.add(creation)
}

/// Creates an unnamed one, which can only be reached from its handle.
pub fn listen(creation: &Creation) -> Result<PipeEnd, Status> {
    check(creation)?;
    Family::new(creation).add(creation)
}

/// Creates an unnamed one and returns the read and write ends.
pub fn anonymous(process: u64) -> Result<(PipeEnd, PipeEnd), Status> {
    let access = |reads| Access {
        reads,
        writes: !reads,
        looks: true,
        changes: true,
        asynchronous: false,
    };
    let reader = listen(&Creation {
        access: access(true),
        configuration: pipe::INBOUND,
        first: true,
        messages: false,
        by_message: false,
        no_wait: false,
        maximum: 1,
        incoming: CAPACITY,
        outgoing: CAPACITY,
        timeout: 0,
        process,
    })?;
    let writer = reader.connect(access(false), process)?;
    Ok((reader, writer))
}

/// Opens a named pipe as a client.
pub fn open(name: &str, access: Access, disposition: u32, process: u64) -> Result<PipeEnd, Status> {
    let for_all = name.eq_ignore_ascii_case(keeper::NAMES);
    let name = match for_all {
        true => keeper::NAMES.into(),
        false => own_name(name)?,
    };
    let family = NAMES.lock().get(&name).cloned();
    let which = match for_all {
        true => Some(keeper::MANAGER_INDEX),
        false => keeper::SERVICES.iter().position(|one| one.0 == name),
    };
    if family.is_none()
        && let Some(which) = which
    {
        // Whoever asks for it tries again until it listens.
        crate::process::start_service(which)?;
    }
    let family = family.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    if matches!(disposition, file::SUPERSEDE | file::OVERWRITE) {
        return Err(Status::INVALID_PARAMETER);
    }
    if access.writes || access.changes {
        // Those are for being asked things, except by someone who has been confined. What others make
        // can only be read by the other users, as in Windows.
        match name.starts_with(keeper::PREFIX) {
            true if for_all => security::require(integrity::LOW)?,
            true => security::require(integrity::MEDIUM)?,
            false => family.owner.check()?,
        }
    }
    let instances = family.instances.lock().clone();
    for instance in instances {
        match instance.accept(access, process) {
            Err(Status::PIPE_NOT_AVAILABLE) => {}
            result => return result,
        }
    }
    Err(Status::PIPE_NOT_AVAILABLE)
}

/// Waits until there is a free instance. `until` is the tick at which it gives up, or `None` for
/// the timeout that the server chose.
pub fn wait(thread: &UserThread, name: &str, until: Option<u64>) -> Result<(), Status> {
    let family = NAMES.lock().get(&name.to_lowercase()).cloned();
    let family = family.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    let until = until.unwrap_or_else(|| scheduler::deadline(family.timeout));
    loop {
        let seen = family.changes.load(Relaxed);
        {
            let instances = family.instances.lock();
            if instances.is_empty() {
                return Err(Status::OBJECT_NAME_NOT_FOUND);
            }
            if instances.iter().any(|instance| instance.is_free()) {
                return Ok(());
            }
        }
        if thread.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        let expired = || scheduler::ticks() >= until;
        if expired() {
            return Err(Status::IO_TIMEOUT);
        }
        scheduler::block(WaitFor::Key(family.key()), Some(until), || {
            family.changes.load(Relaxed) == seen && !expired() && !thread.is_doomed()
        });
    }
}

impl Instance {
    pub fn has_messages(&self) -> bool {
        self.family.messages
    }

    fn is_free(&self) -> bool {
        matches!(*self.phase.lock(), Phase::Listening(_))
    }

    /// The connection of the server, if it has a client.
    pub fn connection(&self) -> Result<Arc<Connection>, Status> {
        match &*self.phase.lock() {
            Phase::Listening(_) => Err(Status::PIPE_LISTENING),
            Phase::Connected(connection) => Ok(connection.clone()),
            Phase::Disconnected => Err(Status::PIPE_DISCONNECTED),
        }
    }

    /// A client arrives.
    fn accept(self: Arc<Self>, access: Access, process: u64) -> Result<PipeEnd, Status> {
        let mut ended = Ended::default();
        let connection = {
            let mut phase = self.phase.lock();
            let Phase::Listening(waiting) = &mut *phase else {
                return Err(Status::PIPE_NOT_AVAILABLE);
            };
            let denied = match self.family.configuration {
                pipe::INBOUND => access.reads,
                pipe::OUTBOUND => access.writes,
                _ => false,
            };
            if denied {
                return Err(Status::ACCESS_DENIED);
            }
            for request in waiting.drain(..) {
                ended.add(request, Outcome::new(Status::SUCCESS, 0));
            }
            let (outgoing, incoming) = (self.outgoing as usize, self.incoming as usize);
            let connection = Arc::new(Connection::new(outgoing, incoming, process));
            *phase = Phase::Connected(connection.clone());
            connection
        };
        ended.announce();
        Ok(PipeEnd::new(CLIENT, self, Some(connection), access))
    }

    /// The server wants a client.
    pub fn listen(&self, request: Request, no_wait: bool) -> Result<Started, Status> {
        let connected = {
            let mut phase = self.phase.lock();
            if let Phase::Disconnected = *phase {
                *phase = Phase::Listening(Vec::new());
                self.family.announce();
            }
            match &mut *phase {
                Phase::Connected(connection) => connection.clone(),
                Phase::Listening(_) if no_wait => return Err(Status::PIPE_LISTENING),
                Phase::Listening(waiting) => {
                    waiting.push(request);
                    return Ok(Started::Waiting);
                }
                Phase::Disconnected => return Err(Status::PIPE_DISCONNECTED),
            }
        };
        let is_open = connected.traffic.lock().open[CLIENT];
        Err(match is_open {
            true => Status::PIPE_CONNECTED,
            false => Status::PIPE_CLOSING,
        })
    }

    pub fn stop_listening(&self, chosen: impl Fn(&Request) -> bool) -> Vec<Request> {
        match &mut *self.phase.lock() {
            Phase::Listening(waiting) => {
                let all = core::mem::take(waiting).into_iter();
                let (stopped, left) = all.partition(chosen);
                *waiting = left;
                stopped
            }
            _ => Vec::new(),
        }
    }

    pub fn disconnect(&self) -> Result<(), Status> {
        let before = core::mem::replace(&mut *self.phase.lock(), Phase::Disconnected);
        match before {
            Phase::Connected(connection) => connection.cut(),
            Phase::Listening(waiting) => {
                let mut ended = Ended::default();
                ended.fail(waiting, Status::PIPE_DISCONNECTED);
                ended.announce();
            }
            Phase::Disconnected => return Err(Status::PIPE_DISCONNECTED),
        }
        Ok(())
    }

    /// The server leaves. With the last instance the name disappears.
    pub fn close(&self) -> Phase {
        {
            let mut names = NAMES.lock();
            let mut instances = self.family.instances.lock();
            instances.retain(|instance| !core::ptr::eq(&**instance, self));
            if instances.is_empty() {
                names.retain(|_, family| !Arc::ptr_eq(family, &self.family));
            }
        }
        self.family.announce();
        core::mem::replace(&mut *self.phase.lock(), Phase::Disconnected)
    }

    /// What does not depend on the end or on the connection.
    pub fn describe(&self) -> PipeLocalInformation {
        PipeLocalInformation {
            messages: self.family.messages as u32,
            configuration: self.family.configuration,
            maximum: self.family.maximum,
            instances: self.family.instances.lock().len() as u32,
            incoming: self.incoming,
            outgoing: self.outgoing,
            state: match *self.phase.lock() {
                Phase::Listening(_) => pipe::LISTENING,
                _ => pipe::DISCONNECTED,
            },
            ..PipeLocalInformation::default()
        }
    }
}

impl PipeEnd {
    /// Opens the other end of an unnamed one.
    pub fn connect(&self, access: Access, process: u64) -> Result<PipeEnd, Status> {
        self.instance.clone().accept(access, process)
    }
}
