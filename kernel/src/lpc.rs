//! Ports. A server has one with a name, which gets all the messages of its clients, and another one
//! without it for each client. The clients have theirs.

use crate::names::Extra;
use crate::process::{Process, UserThread};
use crate::section::Section;
use crate::security::Token;
use crate::sync::{Mutex, SpinLock};
use crate::wait::{self, Event, Waitable};
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::lpc::{Header, View, kind};
use comun::nt::{self, Status, integrity};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

pub const DISCONNECTED: Status = Status(0xC000_0037);
const REFUSED: Status = Status(0xC000_0041);
const TOO_LONG: Status = Status(0xC000_002F);
const MISMATCH: Status = Status(0xC000_021F);
const NOT_THIS_PORT: Status = Status(0xC000_0042);
const TOO_MUCH: Status = Status(0xC000_009A);
const MOST_WAITING: usize = 4096;

/// The largest message, with its header.
pub const LARGEST: usize = 0xFFFF;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The one with a name.
    Listener,
    Server,
    Client,
}

pub struct Port {
    pub role: Role,
    /// The largest message that it accepts, with its header.
    pub largest: AtomicU32,
    queue: Arc<Queue>,
    /// The one at the other end of a connection.
    peer: SpinLock<Weak<Port>>,
    pub context: AtomicU64,
    sequence: AtomicU32,
    /// The process that has it.
    owner: Weak<Process>,
    is_over: AtomicBool,
    /// Its client, until it is told to go on.
    pending: SpinLock<Option<Arc<Connection>>>,
}

/// Messages that have arrived. A listener shares its own with the server's ports of its clients.
struct Queue {
    state: Mutex<Waiting>,
    /// It is on while there is something.
    filled: Arc<Event>,
}

struct Waiting {
    messages: VecDeque<Message>,
    /// What has been received and has yet to be answered.
    asked: Vec<Message>,
    is_closed: bool,
}

#[derive(Clone)]
pub struct Message {
    pub header: Header,
    pub data: Vec<u8>,
    pub process: Weak<Process>,
    pub token: Arc<Token>,
    /// The port of whoever has sent it.
    from: Weak<Port>,
    /// The port that the server has for it.
    server: Weak<Port>,
    reply: Option<Arc<Reply>>,
    /// Its answer goes with the other messages.
    is_asynchronous: bool,
    connection: Option<Arc<Connection>>,
}

struct Reply {
    done: Arc<Event>,
    result: Mutex<Option<Result<Message, Status>>>,
}

impl Reply {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            done: Arc::new(Event::new(true, false)),
            result: Mutex::new(None),
        })
    }

    /// Only the first one counts.
    fn give(&self, result: Result<Message, Status>) {
        self.result.lock().get_or_insert(result);
        self.done.set(true);
    }
}

/// Part of a section that is offered to the other end, and whether it can write to it.
#[derive(Clone)]
pub struct Shown {
    pub section: Arc<Section>,
    pub offset: u64,
    pub size: u64,
    pub may_write: bool,
}

/// Someone who wants to connect.
pub struct Connection {
    client: Arc<Port>,
    /// What the client shows.
    pub shown: Option<Shown>,
    answer: Mutex<Option<Answer>>,
    done: Arc<Event>,
}

#[derive(Clone)]
pub struct Answer {
    pub data: Vec<u8>,
    /// The views of the client and of the server, as the client sees them.
    pub views: [View; 2],
    pub largest: u32,
    result: Result<(), Status>,
}

impl Extra for Port {
    fn type_name(&self) -> &'static str {
        "ALPC Port"
    }

    fn kind(&self) -> u32 {
        nt::object::PORT
    }

    fn rights(&self) -> Option<[u32; 5]> {
        // Anyone can connect.
        Some([0x2_0001, 0x1_0001, 0, 0x1F_0001, 0x2_0001])
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(Waitable::Event(self.queue.filled.clone()))
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        self.close();
    }
}

impl Queue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Waiting {
                messages: VecDeque::new(),
                asked: Vec::new(),
                is_closed: false,
            }),
            filled: Arc::new(Event::new(true, false)),
        })
    }

    fn add(&self, message: Message) -> Result<(), Status> {
        let mut state = self.state.lock();
        if state.is_closed {
            return Err(DISCONNECTED);
        }
        if state.messages.len() >= MOST_WAITING {
            return Err(TOO_MUCH);
        }
        state.messages.push_back(message);
        self.filled.set(true);
        Ok(())
    }

    /// Whoever waits for an answer does not want it any more.
    fn forget(&self, reply: &Arc<Reply>) {
        let mut state = self.state.lock();
        let is_other = |one: &Message| {
            !one.reply
                .as_ref()
                .is_some_and(|other| Arc::ptr_eq(other, reply))
        };
        state.messages.retain(is_other);
        state.asked.retain(is_other);
        self.filled.set(!state.messages.is_empty());
    }

    fn close(&self) {
        let (messages, asked) = {
            let mut state = self.state.lock();
            state.is_closed = true;
            let messages = core::mem::take(&mut state.messages);
            (messages, core::mem::take(&mut state.asked))
        };
        // Whoever waits for something sees that it is closed.
        self.filled.set(true);
        for message in messages.into_iter().chain(asked) {
            message.fail(DISCONNECTED);
        }
    }
}

impl Message {
    /// Whoever sent it expects something back.
    fn is_answered(&self) -> bool {
        self.reply.is_some() || self.is_asynchronous
    }

    fn fail(self, status: Status) {
        if let Some(reply) = &self.reply {
            reply.give(Err(status));
        }
        if let Some(connection) = &self.connection {
            connection.refuse(REFUSED, Vec::new());
        }
    }
}

impl Connection {
    fn refuse(&self, status: Status, data: Vec<u8>) {
        self.answer.lock().get_or_insert(Answer {
            data,
            views: [View::default(); 2],
            largest: 0,
            result: Err(status),
        });
        self.done.set(true);
    }
}

fn next_id() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    loop {
        match NEXT.fetch_add(1, Relaxed) {
            0 => {}
            id => return id,
        }
    }
}

fn message_of(thread: &UserThread, header: Header, data: Vec<u8>) -> Message {
    Message {
        header: Header {
            who: [thread.process.id, thread.id],
            data: data.len() as u16,
            total: (data.len() + Header::SIZE) as u16,
            id: next_id(),
            ..header
        },
        data,
        process: Arc::downgrade(&thread.process),
        token: token_of(thread),
        from: Weak::new(),
        server: Weak::new(),
        reply: None,
        is_asynchronous: false,
        connection: None,
    }
}

fn token_of(thread: &UserThread) -> Arc<Token> {
    let own = thread.token.lock().clone();
    own.unwrap_or_else(|| thread.process.token.clone())
}

impl Port {
    pub fn new(role: Role, largest: u32, owner: Weak<Process>) -> Arc<Self> {
        Self::with_queue(role, largest, owner, Queue::new())
    }

    fn with_queue(role: Role, largest: u32, owner: Weak<Process>, queue: Arc<Queue>) -> Arc<Self> {
        Arc::new(Self {
            role,
            largest: AtomicU32::new(largest),
            queue,
            peer: SpinLock::new(Weak::new()),
            context: AtomicU64::new(0),
            sequence: AtomicU32::new(0),
            owner,
            is_over: AtomicBool::new(false),
            pending: SpinLock::new(None),
        })
    }

    pub fn sequence(&self) -> u32 {
        self.sequence.load(Relaxed)
    }

    pub fn is_connected(&self) -> bool {
        !self.is_over.load(Relaxed) && self.peer.lock().strong_count() > 0
    }

    /// The other end finds out.
    pub fn close(&self) {
        if self.is_over.swap(true, Relaxed) {
            return;
        }
        let peer = core::mem::take(&mut *self.peer.lock()).upgrade();
        match self.role {
            Role::Listener => self.queue.close(),
            Role::Client => {
                self.queue.close();
                if let Some(server) = peer {
                    server.leave_unanswered(self);
                    server.is_over.store(true, Relaxed);
                    let who = self.owner.upgrade();
                    let header = Header {
                        kind: kind::PORT_CLOSED,
                        who: [who.map_or(0, |process| process.id), 0],
                        total: Header::SIZE as u16,
                        id: next_id(),
                        ..Header::default()
                    };
                    _ = server.queue.add(Message {
                        header,
                        data: Vec::new(),
                        process: Weak::new(),
                        token: Token::new(0),
                        from: Weak::new(),
                        server: Arc::downgrade(&server),
                        reply: None,
                        is_asynchronous: false,
                        connection: None,
                    });
                }
            }
            Role::Server => {
                if let Some(connection) = self.pending.lock().take() {
                    *connection.answer.lock() = None;
                    connection.done.set(true);
                }
                if let Some(client) = peer {
                    client.is_over.store(true, Relaxed);
                    client.queue.close();
                    self.leave_unanswered(&client);
                }
            }
        }
    }

    /// Its client will get no answer to what it had asked.
    fn leave_unanswered(&self, client: &Port) {
        let place = ptr::from_ref(client);
        let mut state = self.queue.state.lock();
        let is_its = |one: &mut Message| one.from.as_ptr() == place && one.is_answered();
        let mut gone: Vec<Message> = state.asked.extract_if(.., is_its).collect();
        let mut index = 0;
        while index < state.messages.len() {
            if is_its(&mut state.messages[index]) {
                gone.extend(state.messages.remove(index));
            } else {
                index += 1;
            }
        }
        self.queue.filled.set(!state.messages.is_empty());
        drop(state);
        gone.into_iter().for_each(|one| one.fail(DISCONNECTED));
    }

    /// Where what is sent from here goes.
    fn target(&self) -> Result<Arc<Queue>, Status> {
        if self.role == Role::Listener {
            return Err(NOT_THIS_PORT);
        }
        let peer = self.peer.lock().upgrade();
        let peer = peer.filter(|_| !self.is_over.load(Relaxed));
        Ok(peer.ok_or(DISCONNECTED)?.queue.clone())
    }

    fn check_size(&self, data: &[u8]) -> Result<(), Status> {
        match data.len() + Header::SIZE > self.largest.load(Relaxed) as usize {
            true => Err(TOO_LONG),
            false => Ok(()),
        }
    }

    /// Does not wait for an answer, although there may be one.
    pub fn send(
        self: &Arc<Self>,
        thread: &UserThread,
        header: Header,
        data: Vec<u8>,
        is_asynchronous: bool,
    ) -> Result<(), Status> {
        self.check_size(&data)?;
        let mut message = message_of(thread, header, data);
        message.from = Arc::downgrade(self);
        message.server = self.peer.lock().clone();
        message.is_asynchronous = is_asynchronous;
        self.sequence.fetch_add(1, Relaxed);
        self.target()?.add(message)
    }

    /// Waits for the answer.
    pub fn ask(
        self: &Arc<Self>,
        thread: &Arc<UserThread>,
        header: Header,
        data: Vec<u8>,
        until: Option<u64>,
    ) -> Result<Message, Status> {
        self.check_size(&data)?;
        let target = self.target()?;
        let reply = Reply::new();
        let mut message = message_of(thread, header, data);
        message.from = Arc::downgrade(self);
        message.server = self.peer.lock().clone();
        message.reply = Some(reply.clone());
        self.sequence.fetch_add(1, Relaxed);
        target.add(message)?;
        let done = [Waitable::Event(reply.done.clone())];
        match wait::wait(thread, &done, false, false, until) {
            Status::SUCCESS => {}
            other => {
                target.forget(&reply);
                return Err(other);
            }
        }
        let result = reply.result.lock().take();
        result.unwrap_or(Err(DISCONNECTED))
    }

    /// Answers something that has been received. Only whoever asked gets it.
    pub fn answer(&self, thread: &UserThread, header: Header, data: Vec<u8>) -> Result<(), Status> {
        self.check_size(&data)?;
        let asked = {
            let mut state = self.queue.state.lock();
            let is_it = |one: &Message| {
                one.header.id == header.id && one.header.who == header.who && one.is_answered()
            };
            let at = state.asked.iter().position(is_it).ok_or(MISMATCH)?;
            state.asked.remove(at)
        };
        let mut message = message_of(thread, header, data);
        message.header.kind = kind::REPLY;
        (message.header.id, message.header.who) = (asked.header.id, asked.header.who);
        match (asked.reply, asked.from.upgrade()) {
            (Some(reply), _) => reply.give(Ok(message)),
            (None, Some(from)) => from.queue.add(message)?,
            (None, None) => {}
        }
        Ok(())
    }

    /// The next message and what the server gave to whoever it comes from. If it does not fit, it
    /// stays there.
    pub fn receive(
        &self,
        thread: &Arc<UserThread>,
        room: usize,
        until: Option<u64>,
    ) -> Result<(Message, u64), (Status, usize)> {
        loop {
            {
                let mut state = self.queue.state.lock();
                if let Some(message) = state.messages.front() {
                    let size = message.header.total as usize;
                    if size > room {
                        return Err((Status::BUFFER_TOO_SMALL, size));
                    }
                }
                if let Some(message) = state.messages.pop_front() {
                    self.queue.filled.set(!state.messages.is_empty());
                    if message.is_answered() || message.connection.is_some() {
                        // Nobody waits for the oldest ones of a server that never answers.
                        if state.asked.len() >= MOST_WAITING {
                            let is_old = |one: &Message| one.is_asynchronous;
                            if let Some(old) = state.asked.iter().position(is_old) {
                                state.asked.remove(old);
                            }
                        }
                        state.asked.push(message.clone());
                    }
                    let context = self.context_for(&message);
                    return Ok((message, context));
                }
                if state.is_closed {
                    return Err((DISCONNECTED, 0));
                }
            }
            let filled = [Waitable::Event(self.queue.filled.clone())];
            match wait::wait(thread, &filled, false, false, until) {
                Status::SUCCESS => {}
                other => return Err((other, 0)),
            }
        }
    }

    fn context_for(&self, message: &Message) -> u64 {
        if self.role == Role::Client {
            return self.context.load(Relaxed);
        }
        let server = message.server.upgrade();
        server.map_or(0, |server| server.context.load(Relaxed))
    }

    /// Something that has been received here and has not been answered.
    pub fn asked(&self, id: u32) -> Result<Message, Status> {
        let state = self.queue.state.lock();
        let found = state.asked.iter().find(|one| one.header.id == id);
        found.cloned().ok_or(MISMATCH)
    }

    // --- Connections ---

    /// The client that is waiting at the other end goes on.
    pub fn complete(&self) -> Result<(), Status> {
        let pending = self.pending.lock().take();
        pending.ok_or(Status::INVALID_PARAMETER)?.done.set(true);
        Ok(())
    }

    pub fn is_of_system(&self) -> bool {
        let owner = self.owner.upgrade();
        owner.is_some_and(|owner| owner.level() >= integrity::SYSTEM)
    }

    /// Asks a port with a name for a connection, and waits for its answer.
    pub fn connect(
        self: Arc<Self>,
        thread: &Arc<UserThread>,
        data: Vec<u8>,
        shown: Option<Shown>,
        until: Option<u64>,
    ) -> (Result<Arc<Port>, Status>, Option<Answer>) {
        if self.role != Role::Listener {
            return (Err(NOT_THIS_PORT), None);
        }
        let owner = Arc::downgrade(&thread.process);
        let client = Self::new(Role::Client, self.largest.load(Relaxed), owner);
        let header = Header {
            kind: kind::CONNECTION,
            view: shown.as_ref().map_or(0, |shown| shown.size),
            ..Header::default()
        };
        let connection = Arc::new(Connection {
            client: client.clone(),
            shown,
            answer: Mutex::new(None),
            done: Arc::new(Event::new(true, false)),
        });
        let mut message = message_of(thread, header, data);
        let id = message.header.id;
        message.connection = Some(connection.clone());
        if let Err(status) = self.queue.add(message) {
            return (Err(status), None);
        }
        // Waiting for it does not keep it open.
        let queue = self.queue.clone();
        drop(self);
        let done = [Waitable::Event(connection.done.clone())];
        let waited = wait::wait(thread, &done, false, false, until);
        if waited != Status::SUCCESS {
            let mut state = queue.state.lock();
            state.messages.retain(|one| one.header.id != id);
            state.asked.retain(|one| one.header.id != id);
            queue.filled.set(!state.messages.is_empty());
            return (Err(waited), None);
        }
        let Some(answer) = connection.answer.lock().take() else {
            return (Err(REFUSED), None);
        };
        match answer.result {
            Ok(()) => (Ok(client), Some(answer)),
            Err(status) => (Err(status), Some(answer)),
        }
    }
}

/// The server that has received a request to connect, and the request. Only the process that has
/// the port can answer it.
pub fn request(process: &Arc<Process>, id: u32) -> Result<(Arc<Port>, Arc<Connection>), Status> {
    let mut listeners = LISTENERS.lock();
    listeners.retain(|one| one.strong_count() > 0);
    let mut own = listeners.iter().filter_map(Weak::upgrade);
    let found = own.find_map(|port| {
        if port.owner.as_ptr() != Arc::as_ptr(process) {
            return None;
        }
        let connection = {
            let mut state = port.queue.state.lock();
            let is_it = |one: &Message| one.header.id == id && one.connection.is_some();
            let at = state.asked.iter().position(is_it)?;
            state.asked.remove(at).connection?
        };
        Some((port, connection))
    });
    found.ok_or(MISMATCH)
}

static LISTENERS: Mutex<Vec<Weak<Port>>> = Mutex::new(Vec::new());

pub fn listen(process: &Arc<Process>, largest: u32) -> Arc<Port> {
    let port = Port::new(Role::Listener, largest, Arc::downgrade(process));
    LISTENERS.lock().push(Arc::downgrade(&port));
    port
}

impl Connection {
    pub fn client(&self) -> Option<Arc<Process>> {
        self.client.owner.upgrade()
    }

    pub fn reject(&self, data: Vec<u8>) {
        self.refuse(REFUSED, data);
    }

    /// The port that the server will use with this client. It goes on at `complete`.
    pub fn accept(
        self: &Arc<Self>,
        listener: &Arc<Port>,
        context: u64,
        data: Vec<u8>,
        views: [View; 2],
        largest: u32,
    ) -> Arc<Port> {
        let usual = listener.largest.load(Relaxed);
        let largest = if largest == 0 {
            usual
        } else {
            largest.min(usual)
        };
        let queue = listener.queue.clone();
        let port = Port::with_queue(Role::Server, largest, listener.owner.clone(), queue);
        port.context.store(context, Relaxed);
        *port.peer.lock() = Arc::downgrade(&self.client);
        *self.client.peer.lock() = Arc::downgrade(&port);
        self.client.largest.store(largest, Relaxed);
        self.answer.lock().get_or_insert(Answer {
            data,
            views,
            largest,
            result: Ok(()),
        });
        *port.pending.lock() = Some(self.clone());
        port
    }
}

/// Tells the ports that a thread had chosen that it has ended.
pub fn thread_ended(thread: &Arc<UserThread>) {
    let ports = core::mem::take(&mut *thread.end_ports.lock());
    for port in ports {
        if let Some(port) = port.upgrade() {
            let header = Header {
                kind: kind::CLIENT_DIED,
                ..Header::default()
            };
            _ = port.send(
                thread,
                header,
                crate::time::now().to_le_bytes().to_vec(),
                false,
            );
        }
    }
}
