//! Ports. A server has one with a name, which gets all the messages of its clients, and another one
//! without it for each client. The clients have theirs.

mod carried;

pub use carried::{Carried, Given, Mapped, Security, code_of};

use crate::names::Extra;
use crate::port::{Port as Completion, Target};
use crate::process::{Process, UserThread};
use crate::section::Section;
use crate::security::Token;
use crate::sync::{Mutex, SpinLock};
use crate::wait::{self, Event, Waitable};
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::lpc::{Header, Options, View, kind};
use comun::nt::{self, CompletionPacket, Status, integrity};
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
    options: SpinLock<Options>,
    kept: carried::Kept,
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
    /// Where its request to connect is, and its number, until it is answered.
    asking: SpinLock<Option<(Weak<Queue>, u32)>>,
}

/// Messages that have arrived. A listener shares its own with the server's ports of its clients.
struct Queue {
    state: Mutex<Waiting>,
    /// It is on while there is something.
    filled: Arc<Event>,
    /// Who else is told of each message.
    completion: Mutex<Option<Target>>,
}

struct Waiting {
    messages: VecDeque<Message>,
    /// What has been received and has yet to be answered.
    asked: Vec<Message>,
    /// Why nothing else will arrive.
    closed: Option<Status>,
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
    pub carried: Arc<Carried>,
    /// Its view, for whoever has received it.
    mapped: Option<Arc<Mapped>>,
    /// Of an answer, what whoever asked had said.
    pub context: u64,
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
    client: Weak<Port>,
    /// Its answer is a message.
    is_asynchronous: bool,
    id: u32,
    /// What the client shows.
    pub shown: Option<Shown>,
    answer: Mutex<Option<Answer>>,
    done: Arc<Event>,
}

#[derive(Clone)]
pub struct Answer {
    /// The number of the request.
    pub id: u32,
    pub data: Vec<u8>,
    /// The views of the client and of the server, as the client sees them.
    pub views: [View; 2],
    pub largest: u32,
    pub carried: Arc<Carried>,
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
        let _ = self.close();
    }
}

impl Queue {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Waiting {
                messages: VecDeque::new(),
                asked: Vec::new(),
                closed: None,
            }),
            filled: Arc::new(Event::new(true, false)),
            completion: Mutex::new(None),
        })
    }

    fn add(&self, message: Message) -> Result<(), Status> {
        let mut state = self.state.lock();
        if state.closed.is_some() {
            return Err(DISCONNECTED);
        }
        if state.messages.len() >= MOST_WAITING {
            return Err(TOO_MUCH);
        }
        state.messages.push_back(message);
        self.filled.set(true);
        drop(state);
        self.tell(1);
        Ok(())
    }

    fn tell(&self, count: usize) {
        let target = self.completion.lock().clone();
        if let Some((port, key)) = target {
            for _ in 0..count {
                port.post(CompletionPacket {
                    key,
                    context: 0,
                    status: 0,
                    information: 0,
                });
            }
        }
    }

    /// Takes out those that are so. They are dropped without the lock: they may have handles.
    fn take_out(&self, mut is_it: impl FnMut(&Message) -> bool) -> Vec<Message> {
        let mut state = self.state.lock();
        let mut gone: Vec<Message> = state.asked.extract_if(.., |one| is_it(one)).collect();
        let mut index = 0;
        while index < state.messages.len() {
            if is_it(&state.messages[index]) {
                gone.extend(state.messages.remove(index));
            } else {
                index += 1;
            }
        }
        self.filled
            .set(state.closed.is_some() || !state.messages.is_empty());
        gone
    }

    /// Of those that are so, leaves only that there was something, or nothing if they had already
    /// been received. Returns how many there were.
    fn cancel(&self, is_it: impl Fn(&Message) -> bool, why: Status) -> usize {
        let mut gone = Vec::new();
        {
            let mut state = self.state.lock();
            for one in state.messages.iter_mut().filter(|one| is_it(one)) {
                let mut empty = one.clone();
                empty.header = Header {
                    kind: kind::CANCELED,
                    data: 0,
                    total: Header::SIZE as u16,
                    pieces: 0,
                    ..one.header
                };
                (empty.data, empty.carried) = (Vec::new(), Arc::default());
                (empty.reply, empty.is_asynchronous) = (None, false);
                gone.push(core::mem::replace(one, empty));
            }
            gone.extend(state.asked.extract_if(.., |one| is_it(one)));
        }
        let count = gone.len();
        gone.into_iter().for_each(|one| one.fail(why));
        count
    }

    /// Whoever waits for an answer does not want it any more.
    fn forget(&self, reply: &Arc<Reply>) {
        let is_its = |one: &Message| {
            let other = one.reply.as_ref();
            other.is_some_and(|other| Arc::ptr_eq(other, reply))
        };
        drop(self.take_out(is_its));
    }

    fn close(&self, why: Status) {
        let (messages, asked) = {
            let mut state = self.state.lock();
            if state.closed.is_some() {
                return;
            }
            state.closed = Some(why);
            let messages = core::mem::take(&mut state.messages);
            (messages, core::mem::take(&mut state.asked))
        };
        // Whoever waits for something sees that it is closed.
        self.filled.set(true);
        self.tell(1);
        for message in messages.into_iter().chain(asked) {
            message.fail(DISCONNECTED);
        }
    }
}

impl Message {
    /// Whoever sent it expects something back.
    pub fn is_answered(&self) -> bool {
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

    /// Whoever has received it has to say something, or to let go of what it has.
    pub fn stays(&self) -> bool {
        self.is_answered() || self.connection.is_some() || self.carried.stays()
    }

    /// The credentials with which the server can act, and how far.
    pub fn credentials(&self, level: u32) -> Result<Arc<Token>, Status> {
        const IMPERSONATION: u32 = 2;
        const BAD_LEVEL: Status = Status(0xC000_00A5);
        let (token, level) = match &self.carried.security {
            Some(one) if one.is_revoked.load(Relaxed) => return Err(Status::ACCESS_DENIED),
            Some(one) => (&one.token, one.level),
            None => (&self.token, level),
        };
        match level >= IMPERSONATION {
            true => Ok(token.clone()),
            false => Err(BAD_LEVEL),
        }
    }

    pub fn is_connection(&self) -> bool {
        self.connection.is_some()
    }

    /// The port of whoever has sent it.
    pub fn sender(&self) -> Option<Arc<Port>> {
        self.from.upgrade()
    }

    /// How far the port of the client lets the server go. A server has to say it in each message.
    pub fn impersonation(&self) -> u32 {
        let client = self.sender().filter(|port| port.role == Role::Client);
        client.map_or(0, |port| port.options().impersonation())
    }
}

impl Connection {
    fn refuse(&self, status: Status, data: Vec<u8>) {
        self.answer.lock().get_or_insert(Answer {
            data,
            id: self.id,
            views: [View::default(); 2],
            largest: 0,
            carried: Arc::default(),
            result: Err(status),
        });
        self.done.set(true);
        if self.is_asynchronous
            && let Some(client) = self.client.upgrade()
        {
            client.queue.close(status);
        }
    }
}

fn largest_of(options: &Options) -> u32 {
    match options.largest {
        0 => LARGEST as u32,
        largest => largest.min(LARGEST as u64) as u32,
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

fn message_of(
    thread: &UserThread,
    header: Header,
    data: Vec<u8>,
    carried: Arc<Carried>,
) -> Message {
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
        carried,
        mapped: None,
        context: 0,
    }
}

pub fn token_of(thread: &UserThread) -> Arc<Token> {
    let own = thread.token.lock().clone();
    own.unwrap_or_else(|| thread.process.token.clone())
}

impl Port {
    pub fn new(role: Role, options: Options, owner: Weak<Process>) -> Arc<Self> {
        Self::with_queue(role, options, owner, Queue::new())
    }

    fn with_queue(
        role: Role,
        options: Options,
        owner: Weak<Process>,
        queue: Arc<Queue>,
    ) -> Arc<Self> {
        Arc::new(Self {
            role,
            largest: AtomicU32::new(largest_of(&options)),
            options: SpinLock::new(options),
            kept: carried::Kept::new(),
            queue,
            peer: SpinLock::new(Weak::new()),
            context: AtomicU64::new(0),
            sequence: AtomicU32::new(0),
            owner,
            is_over: AtomicBool::new(false),
            pending: SpinLock::new(None),
            asking: SpinLock::new(None),
        })
    }

    pub fn options(&self) -> Options {
        *self.options.lock()
    }

    pub fn set_options(&self, options: Options) {
        self.largest.store(largest_of(&options), Relaxed);
        *self.options.lock() = options;
    }

    /// Those of the port at the other end, which says what can arrive there.
    pub fn other_options(&self) -> Result<Options, Status> {
        let peer = self.peer.lock().upgrade();
        let peer = peer.filter(|_| !self.is_over.load(Relaxed));
        Ok(peer.ok_or(DISCONNECTED)?.options())
    }

    /// The process at the other end.
    pub fn other_process(&self) -> Option<Arc<Process>> {
        self.peer.lock().upgrade()?.owner.upgrade()
    }

    /// Each message is also told there, with that number. So are those that have already arrived.
    pub fn associate(&self, port: Arc<Completion>, key: u64) {
        *self.queue.completion.lock() = Some((port, key));
        let count = self.queue.state.lock().messages.len();
        self.queue.tell(count);
    }

    pub fn sequence(&self) -> u32 {
        self.sequence.load(Relaxed)
    }

    pub fn is_connected(&self) -> bool {
        !self.is_over.load(Relaxed) && self.peer.lock().strong_count() > 0
    }

    /// The other end finds out.
    pub fn close(&self) -> Result<(), Status> {
        if self.is_over.swap(true, Relaxed) {
            return Err(DISCONNECTED);
        }
        let asking = self.asking.lock().take();
        if let Some((queue, id)) = asking
            && let Some(queue) = queue.upgrade()
        {
            drop(queue.take_out(|one| one.header.id == id));
        }
        let peer = core::mem::take(&mut *self.peer.lock()).upgrade();
        match self.role {
            Role::Listener => self.queue.close(DISCONNECTED),
            Role::Client => {
                self.queue.close(DISCONNECTED);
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
                        carried: Arc::default(),
                        mapped: None,
                        context: 0,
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
                    client.queue.close(DISCONNECTED);
                    self.leave_unanswered(&client);
                }
            }
        }
        Ok(())
    }

    /// Its client will get no answer to what it had asked.
    fn leave_unanswered(&self, client: &Port) {
        let place = ptr::from_ref(client);
        if !client.is_old() && !self.is_old() {
            // The server finds out that there was something.
            self.queue
                .cancel(|one| one.from.as_ptr() == place, DISCONNECTED);
        }
        let is_its = |one: &Message| one.from.as_ptr() == place && one.is_answered();
        let gone = self.queue.take_out(is_its);
        gone.into_iter().for_each(|one| one.fail(DISCONNECTED));
    }

    pub fn is_old(&self) -> bool {
        self.options.lock().flags & Options::IS_OLD != 0
    }

    /// Takes back something that has been sent and has not been answered.
    pub fn cancel(&self, id: u32) -> Result<(), Status> {
        const MESSAGE_NOT_FOUND: Status = Status(0xC000_0109);
        let place = ptr::from_ref(self);
        let is_it = |one: &Message| one.from.as_ptr() == place && one.header.id == id;
        match self.target()?.cancel(is_it, Status::CANCELLED) {
            0 => Err(MESSAGE_NOT_FOUND),
            _ => Ok(()),
        }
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
        carried: Arc<Carried>,
        is_asynchronous: bool,
    ) -> Result<u32, Status> {
        self.check_size(&data)?;
        let mut message = message_of(thread, header, data, carried);
        let id = message.header.id;
        message.from = Arc::downgrade(self);
        message.server = self.peer.lock().clone();
        message.is_asynchronous = is_asynchronous;
        self.sequence.fetch_add(1, Relaxed);
        self.target()?.add(message)?;
        Ok(id)
    }

    /// Waits for the answer.
    pub fn ask(
        self: &Arc<Self>,
        thread: &Arc<UserThread>,
        header: Header,
        data: Vec<u8>,
        carried: Arc<Carried>,
        until: Option<u64>,
    ) -> Result<Message, Status> {
        self.check_size(&data)?;
        let target = self.target()?;
        let reply = Reply::new();
        let mut message = message_of(thread, header, data, carried);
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
        let message = result.unwrap_or(Err(DISCONNECTED))?;
        if message.carried.stays() {
            self.queue.state.lock().asked.push(message.clone());
        }
        Ok(message)
    }

    /// Answers something that has been received. Only whoever asked gets it. If nobody did, it only
    /// lets go of what the message had. Its view stays unless it is told otherwise.
    pub fn answer(
        &self,
        thread: &UserThread,
        header: Header,
        data: Vec<u8>,
        carried: Arc<Carried>,
        removes_view: bool,
    ) -> Result<(), Status> {
        self.check_size(&data)?;
        let mut asked = {
            let mut state = self.queue.state.lock();
            let is_it = |one: &Message| {
                // The new functions only say which one it is.
                let is_its = header.who == [0; 2] || one.header.who == header.who;
                one.header.id == header.id && is_its && one.connection.is_none()
            };
            let at = state.asked.iter().position(is_it).ok_or(MISMATCH)?;
            state.asked.remove(at)
        };
        if let Some(view) = asked.mapped.take_if(|_| !removes_view) {
            self.keep_view(view);
        }
        if !asked.is_answered() {
            return Ok(());
        }
        let mut message = message_of(thread, header, data, carried);
        message.header.kind = kind::REPLY;
        (message.header.id, message.header.who) = (asked.header.id, asked.header.who);
        message.context = asked.carried.context;
        match (&asked.reply, asked.from.upgrade()) {
            (Some(reply), _) => reply.give(Ok(message)),
            (None, Some(from)) => from.queue.add(message)?,
            (None, None) => {}
        }
        Ok(())
    }

    /// The view of something that has been received, in the memory of whoever has done it.
    pub fn show_view(
        &self,
        process: &Arc<Process>,
        id: u32,
        carried: &Carried,
    ) -> Result<Option<(Arc<Mapped>, bool)>, Status> {
        let Some(offered) = &carried.view else {
            return Ok(None);
        };
        let view = offered.show(process)?;
        let mut state = self.queue.state.lock();
        // Whoever sent it may have left meanwhile.
        let asked = state.asked.iter_mut().find(|one| one.header.id == id);
        asked.ok_or(DISCONNECTED)?.mapped = Some(view.clone());
        drop(state);
        Ok(Some((view, offered.is_secure)))
    }

    /// Nothing is left to do with something that expected no answer.
    pub fn let_go(&self, id: u32) {
        let is_it =
            |one: &Message| one.header.id == id && !one.is_answered() && one.connection.is_none();
        let gone = {
            let mut state = self.queue.state.lock();
            let at = state.asked.iter().position(is_it);
            at.map(|at| state.asked.remove(at))
        };
        drop(gone);
    }

    /// The next message and what the server gave to whoever it comes from. If it does not fit, it
    /// stays there.
    pub fn receive(
        &self,
        thread: &Arc<UserThread>,
        room: usize,
        is_alertable: bool,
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
                    let mut old = None;
                    if message.stays() {
                        // Nobody waits for the oldest ones of a server that never answers.
                        if state.asked.len() >= MOST_WAITING {
                            let is_old =
                                |one: &Message| one.reply.is_none() && one.connection.is_none();
                            let at = state.asked.iter().position(is_old);
                            old = at.map(|at| state.asked.remove(at));
                        }
                        state.asked.push(message.clone());
                    }
                    drop(state);
                    drop(old);
                    let context = self.context_for(&message);
                    return Ok((message, context));
                }
                if let Some(why) = state.closed {
                    return Err((why, 0));
                }
            }
            let filled = [Waitable::Event(self.queue.filled.clone())];
            match wait::wait(thread, &filled, false, is_alertable, until) {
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
        let connection = pending.ok_or(Status::INVALID_PARAMETER)?;
        connection.done.set(true);
        if connection.is_asynchronous
            && let Some(client) = connection.client.upgrade()
            && let Some(answer) = connection.answer.lock().take()
        {
            client.asking.lock().take();
            let who = self.owner.upgrade();
            let size = answer.data.len();
            client.queue.add(Message {
                header: Header {
                    kind: kind::CONNECTION_REPLY,
                    who: [who.map_or(0, |process| process.id), 0],
                    data: size as u16,
                    total: (size + Header::SIZE) as u16,
                    id: connection.id,
                    ..Header::default()
                },
                data: answer.data,
                process: self.owner.clone(),
                token: Token::new(0),
                from: Weak::new(),
                server: Weak::new(),
                reply: None,
                is_asynchronous: false,
                connection: None,
                carried: answer.carried,
                mapped: None,
                context: 0,
            })?;
        }
        Ok(())
    }

    pub fn is_of_system(&self) -> bool {
        let owner = self.owner.upgrade();
        owner.is_some_and(|owner| owner.level() >= integrity::SYSTEM)
    }

    /// Asks a port with a name for a connection. Without `until`, it does not wait for its answer,
    /// which will be a message.
    pub fn connect(
        self: Arc<Self>,
        thread: &Arc<UserThread>,
        data: Vec<u8>,
        carried: Arc<Carried>,
        shown: Option<Shown>,
        options: Option<Options>,
        until: Option<Option<u64>>,
    ) -> (Result<Arc<Port>, Status>, Option<Answer>) {
        if self.role != Role::Listener {
            return (Err(NOT_THIS_PORT), None);
        }
        if let Err(status) = self.check_size(&data) {
            return (Err(status), None);
        }
        let owner = Arc::downgrade(&thread.process);
        // Whoever says nothing allows nothing.
        let mut options = options.unwrap_or_default();
        options.largest = match options.largest {
            0 => self.largest.load(Relaxed).into(),
            own => own.min(self.largest.load(Relaxed).into()),
        };
        let client = Self::new(Role::Client, options, owner);
        let header = Header {
            kind: kind::CONNECTION,
            view: shown.as_ref().map_or(0, |shown| shown.size),
            ..Header::default()
        };
        let mut message = message_of(thread, header, data, carried);
        let id = message.header.id;
        // To know how far the server can go before there is a port for it.
        message.from = Arc::downgrade(&client);
        let connection = Arc::new(Connection {
            client: Arc::downgrade(&client),
            is_asynchronous: until.is_none(),
            id,
            shown,
            answer: Mutex::new(None),
            done: Arc::new(Event::new(true, false)),
        });
        message.connection = Some(connection.clone());
        if until.is_none() {
            *client.asking.lock() = Some((Arc::downgrade(&self.queue), id));
        }
        if let Err(status) = self.queue.add(message) {
            return (Err(status), None);
        }
        // Waiting for it does not keep it open.
        let queue = self.queue.clone();
        drop(self);
        let Some(until) = until else {
            return (Ok(client), None);
        };
        let done = [Waitable::Event(connection.done.clone())];
        let waited = wait::wait(thread, &done, false, false, until);
        if waited != Status::SUCCESS {
            drop(queue.take_out(|one| one.header.id == id));
            return (Err(waited), None);
        }
        let Some(answer) = connection.answer.lock().take() else {
            return (Err(REFUSED), None);
        };
        match answer.result {
            Ok(()) => {
                if answer.carried.stays() {
                    let mut message = message_of(
                        thread,
                        Header::default(),
                        Vec::new(),
                        answer.carried.clone(),
                    );
                    message.header.id = id;
                    message.header.kind = kind::CONNECTION_REPLY;
                    client.queue.state.lock().asked.push(message);
                }
                (Ok(client), Some(answer))
            }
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

pub fn listen(process: &Arc<Process>, options: Options) -> Arc<Port> {
    let port = Port::new(Role::Listener, options, Arc::downgrade(process));
    LISTENERS.lock().push(Arc::downgrade(&port));
    port
}

impl Connection {
    pub fn client(&self) -> Option<Arc<Process>> {
        self.client.upgrade()?.owner.upgrade()
    }

    /// What can be sent with the answer.
    pub fn client_options(&self) -> Option<Options> {
        Some(self.client.upgrade()?.options())
    }

    pub fn reject(&self, data: Vec<u8>) {
        self.refuse(REFUSED, data);
    }

    /// The port that the server will use with this client. It goes on at `complete`.
    pub fn accept(
        self: &Arc<Self>,
        listener: &Arc<Port>,
        context: u64,
        (data, carried): (Vec<u8>, Arc<Carried>),
        views: [View; 2],
        options: Option<Options>,
    ) -> Result<Arc<Port>, Status> {
        let client = self.client.upgrade().ok_or(DISCONNECTED)?;
        let usual = listener.largest.load(Relaxed);
        let mut options = options.unwrap_or_else(|| listener.options());
        let largest = match options.largest {
            0 => usual,
            own => usual.min(own.min(usual.into()) as u32),
        };
        options.largest = largest.into();
        let queue = listener.queue.clone();
        let port = Port::with_queue(Role::Server, options, listener.owner.clone(), queue);
        port.context.store(context, Relaxed);
        *port.peer.lock() = Arc::downgrade(&client);
        *client.peer.lock() = Arc::downgrade(&port);
        client.largest.store(largest, Relaxed);
        self.answer.lock().get_or_insert(Answer {
            data,
            id: self.id,
            views,
            largest,
            carried,
            result: Ok(()),
        });
        *port.pending.lock() = Some(self.clone());
        Ok(port)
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
                Arc::default(),
                false,
            );
        }
    }
}
