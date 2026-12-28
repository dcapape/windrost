//! Pipes: what is written at one end is read at the other. Here is a connection between two ends;
//! `named` has the names and the instances.
//!
//! What is written is kept in a queue of chunks. In a message pipe, each chunk is a message. A
//! write finishes when it and everything ahead of it fit in the space of the pipe, and a read, when
//! there is something to give it. Meanwhile it is recorded: if it was requested by a call that
//! waits, its thread stops; if not, its end is announced with an event, with a call in the thread
//! that requested it or on a port.

mod named;

pub use named::{Creation, anonymous, create, listen, open, wait};

use crate::object::Object;
use crate::port::{Link, Port};
use crate::process::{Apc, Process, UserThread};
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::Event;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, IoStatus, PipeLocalInformation, Status, pipe};
use core::sync::atomic::{
    AtomicBool,
    Ordering::{Acquire, Relaxed, Release},
};
use named::{Instance, Phase};

/// Who is told that an operation has finished, and how.
pub struct Completion {
    pub process: Arc<Process>,
    pub thread: Arc<UserThread>,
    /// Address of its `IO_STATUS_BLOCK`.
    pub io_status: u64,
    pub event: Option<Arc<Event>>,
    /// Function that is called and the data it receives. Zero if there is none.
    pub routine: u64,
    pub context: u64,
    /// Port that is notified, if there is no function, and with which key.
    port: Option<(Arc<Port>, u64)>,
    /// Do not notify the port if it finishes before returning from the call.
    skips: bool,
}

impl Completion {
    pub fn new(
        thread: &Arc<UserThread>,
        event: Option<Object>,
        link: Option<&Link>,
        [routine, context, io_status]: [u64; 3],
    ) -> Result<Self, Status> {
        let event = match event {
            None => None,
            Some(Object::Event(event)) => Some(event),
            Some(_) => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        Ok(Self {
            process: thread.process.clone(),
            thread: thread.clone(),
            io_status,
            event,
            routine,
            context,
            // Without `OVERLAPPED` there is nothing to notify.
            port: link.filter(|_| context != 0).and_then(Link::target),
            skips: link.is_some_and(Link::skips),
        })
    }

    fn store(&self, status: Status, information: u64) -> Result<(), Status> {
        let value = IoStatus {
            status: status.0 as u64,
            information,
        };
        let space = self.process.space.lock();
        space.write_value(self.io_status, &value)
    }

    /// Records that the operation is under way.
    pub fn start(&self) -> Result<(), Status> {
        if let Some(event) = &self.event {
            event.set(false);
        }
        self.store(Status::PENDING, 0)
    }

    /// The operation has finished successfully before returning from the call.
    pub fn finish_now(self, information: u64) -> Result<(), Status> {
        self.finish_early(Status::SUCCESS, information).map(drop)
    }

    /// The operation has finished, successfully or with a warning, before returning from the call.
    /// Returns what the call must answer.
    pub fn finish_early(mut self, status: Status, information: u64) -> Result<Status, Status> {
        if status == Status::SUCCESS && self.skips {
            self.port = None;
        }
        self.finish(status, information)?;
        // Whoever uses a port only looks there for notifications, as in Windows.
        Ok(match self.port {
            Some(_) if status != Status::SUCCESS => Status::PENDING,
            _ => status,
        })
    }

    pub fn finish(&self, status: Status, information: u64) -> Result<(), Status> {
        self.store(status, information)?;
        if let Some(event) = &self.event {
            event.set(true);
        }
        if self.routine != 0 {
            self.thread.queue_apc(Apc {
                routine: self.routine,
                arguments: [self.context, self.io_status, 0],
            });
        } else if let Some((port, key)) = &self.port {
            port.post(CompletionPacket {
                key: *key,
                context: self.context,
                status: status.0 as u64,
                information,
            });
        }
        Ok(())
    }
}

/// How an operation has ended.
pub struct Outcome {
    pub status: Status,
    /// What has been read.
    pub data: Vec<u8>,
    /// How much has been read or written.
    pub count: usize,
}

impl Outcome {
    fn new(status: Status, count: usize) -> Self {
        Self {
            status,
            data: Vec::new(),
            count,
        }
    }

    fn read(status: Status, data: Vec<u8>) -> Self {
        let count = data.len();
        Self {
            status,
            data,
            count,
        }
    }
}

/// Where a stopped thread finds the end of its operation.
struct Slot {
    process: u64,
    ended: AtomicBool,
    outcome: Mutex<Option<Outcome>>,
}

impl Slot {
    fn key(&self) -> usize {
        &raw const self.ended as usize
    }
}

/// Who has requested an operation and waits for its end.
enum Request {
    Thread(Arc<Slot>),
    /// A program that carries on with its work, and where it wants what is read.
    Program {
        completion: Completion,
        buffer: u64,
    },
}

impl Request {
    /// Ha terminado mientras quedaba pendiente.
    fn finish(self, outcome: Outcome) {
        match self {
            Self::Thread(slot) => {
                *slot.outcome.lock() = Some(outcome);
                slot.ended.store(true, Release);
                scheduler::wake(slot.key());
            }
            Self::Program { completion, buffer } => {
                let (status, count) = deliver(&completion, buffer, outcome);
                // If the process no longer exists or has freed the memory, there is nobody to
                // notify.
                let _ = completion.finish(status, count);
            }
        }
    }

    /// It has finished before returning from the call.
    fn finish_early(self, outcome: Outcome) -> Result<Status, Status> {
        match self {
            Self::Thread(_) => Ok(outcome.status),
            Self::Program { completion, buffer } => {
                let (status, count) = deliver(&completion, buffer, outcome);
                match status.is_failure() {
                    true => Err(status),
                    false => completion.finish_early(status, count),
                }
            }
        }
    }

    /// Does it belong to that process and, if one is given, is it that operation?
    fn is(&self, process: u64, io_status: u64) -> bool {
        match self {
            Self::Thread(slot) => slot.process == process && io_status == 0,
            Self::Program { completion, .. } => {
                completion.process.id == process
                    && (io_status == 0 || completion.io_status == io_status)
            }
        }
    }

    fn is_from(&self, wanted: &Arc<Slot>) -> bool {
        matches!(self, Self::Thread(slot) if Arc::ptr_eq(slot, wanted))
    }

    /// Is there anyone left to tell?
    fn is_alive(&self) -> bool {
        match self {
            Self::Thread(_) => true,
            Self::Program { completion, .. } => !completion.process.is_finished(),
        }
    }
}

/// Copies what has been read into the memory of the program.
fn deliver(completion: &Completion, buffer: u64, outcome: Outcome) -> (Status, u64) {
    if !outcome.data.is_empty() {
        let space = completion.process.space.lock();
        if let Err(error) = space.write(buffer, &outcome.data) {
            return (error, 0);
        }
    }
    (outcome.status, outcome.count as u64)
}

/// What has finished with the locks held and is announced on releasing them.
#[derive(Default)]
struct Ended(Vec<(Request, Outcome)>);

impl Ended {
    fn add(&mut self, request: Request, outcome: Outcome) {
        self.0.push((request, outcome));
    }

    fn fail(&mut self, requests: impl IntoIterator<Item = Request>, status: Status) {
        for request in requests {
            self.add(request, Outcome::new(status, 0));
        }
    }

    /// It must be called without holding any pipe lock.
    fn announce(self) {
        for (request, outcome) in self.0 {
            request.finish(outcome);
        }
    }
}

/// What an operation does when requested.
enum Started {
    Ended(Request, Outcome),
    Waiting,
}

/// What can be requested of an end and may have to wait.
pub enum Operation {
    /// Wait for a client.
    Listen,
    Read(usize),
    Write(Vec<u8>),
    /// Write a message and read the reply.
    Transact(Vec<u8>, usize),
    /// Wait until the other end has read everything.
    Flush,
}

/// A chunk of what has been written.
struct Entry {
    data: VecDeque<u8>,
    /// How large it was when written.
    size: usize,
    /// Who waits for it to fit or, if it is a `Flush` mark, for its turn to come.
    waiting: Option<Request>,
    mark: bool,
}

struct Reader {
    request: Request,
    size: usize,
    by_message: bool,
}

/// One direction of the pipe.
struct Queue {
    entries: VecDeque<Entry>,
    readers: VecDeque<Reader>,
    /// How many bytes there are in `entries`.
    length: usize,
    capacity: usize,
    /// How many writes are waiting to fit.
    stalled: usize,
}

impl Queue {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            readers: VecDeque::new(),
            length: 0,
            capacity,
            stalled: 0,
        }
    }

    /// Takes out what is due to a read, if there is anything.
    fn take(&mut self, size: usize, by_message: bool, ended: &mut Ended) -> Option<Outcome> {
        let mut data = Vec::new();
        let mut status = Status::SUCCESS;
        if by_message {
            let left = self.take_from_first(size, &mut data, ended)?;
            if left > 0 {
                status = Status::BUFFER_OVERFLOW;
            }
        } else if size == 0 {
            // It is used to wait until there is something.
            return (self.length > 0).then(|| Outcome::new(status, 0));
        } else {
            while data.len() < size {
                let room = size - data.len();
                if self.take_from_first(room, &mut data, ended).is_none() {
                    break;
                }
            }
            if data.is_empty() {
                return None;
            }
        }
        self.settle(ended);
        Some(Outcome::read(status, data))
    }

    /// Takes bytes out of the first chunk and returns how many it has left. If it runs out, it
    /// removes it.
    fn take_from_first(
        &mut self,
        size: usize,
        target: &mut Vec<u8>,
        ended: &mut Ended,
    ) -> Option<usize> {
        let first = self.entries.front_mut()?;
        let count = size.min(first.data.len());
        copy(&first.data, count, target);
        first.data.drain(..count);
        self.length -= count;
        let left = first.data.len();
        if left == 0 {
            self.drop_first(ended);
            self.drop_marks(ended);
        }
        Some(left)
    }

    /// A mark reaches its place when there is nothing left ahead of it.
    fn drop_marks(&mut self, ended: &mut Ended) {
        while self.entries.front().is_some_and(|entry| entry.mark) {
            self.drop_first(ended);
        }
    }

    fn drop_first(&mut self, ended: &mut Ended) {
        if let Some(entry) = self.entries.pop_front()
            && let Some(request) = entry.waiting
        {
            self.stalled -= !entry.mark as usize;
            ended.add(request, Outcome::new(Status::SUCCESS, entry.size));
        }
    }

    /// Finishes the writes that now fit.
    fn settle(&mut self, ended: &mut Ended) {
        if self.stalled == 0 {
            return;
        }
        let mut before = 0;
        for entry in &mut self.entries {
            before += entry.data.len();
            if before > self.capacity {
                break;
            }
            if !entry.mark
                && let Some(request) = entry.waiting.take()
            {
                self.stalled -= 1;
                ended.add(request, Outcome::new(Status::SUCCESS, entry.size));
            }
        }
    }

    /// Adds something written and gives it to whoever is waiting for it.
    fn add(&mut self, data: Vec<u8>, is_message: bool, ended: &mut Ended) {
        let size = data.len();
        self.length += size;
        let fits = self.length <= self.capacity;
        match self.entries.back_mut() {
            // Between loose bytes there is no separation: a chunk is saved.
            Some(last) if !is_message && fits && !last.mark && last.waiting.is_none() => {
                last.data.extend(data);
            }
            _ => self.entries.push_back(Entry {
                data: data.into(),
                size,
                waiting: None,
                mark: false,
            }),
        }
        while let Some(reader) = self.readers.pop_front() {
            match self.take(reader.size, reader.by_message, ended) {
                Some(outcome) => ended.add(reader.request, outcome),
                None => {
                    self.readers.push_front(reader);
                    break;
                }
            }
        }
    }

    /// Like `add`, for whoever wants to know when it finishes.
    fn write(
        &mut self,
        request: Request,
        data: Vec<u8>,
        is_message: bool,
        ended: &mut Ended,
    ) -> Started {
        let size = data.len();
        self.add(data, is_message, ended);
        match self.entries.back_mut() {
            // The last one, if there is anything left, is what has just been written.
            Some(last) if self.length > self.capacity => {
                last.waiting = Some(request);
                self.stalled += 1;
                Started::Waiting
            }
            _ => Started::Ended(request, Outcome::new(Status::SUCCESS, size)),
        }
    }

    /// Does it fit without having to wait?
    fn has_room(&self, size: usize) -> bool {
        let taken: usize = self.readers.iter().map(|reader| reader.size).sum();
        self.length + size.saturating_sub(taken) <= self.capacity
    }

    /// Removes the chosen pending operations. A write takes with it whatever of its own has not
    /// been read.
    fn remove(
        &mut self,
        chosen: impl Fn(&Request) -> bool,
        writers: bool,
        status: Status,
    ) -> Ended {
        let mut ended = Ended::default();
        if writers {
            for entry in core::mem::take(&mut self.entries) {
                match entry.waiting {
                    Some(request) if chosen(&request) => {
                        self.length -= entry.data.len();
                        self.stalled -= !entry.mark as usize;
                        ended.fail([request], status);
                    }
                    _ => self.entries.push_back(entry),
                }
            }
            self.drop_marks(&mut ended);
            self.settle(&mut ended);
        } else {
            for reader in core::mem::take(&mut self.readers) {
                match chosen(&reader.request) {
                    true => ended.fail([reader.request], status),
                    false => self.readers.push_back(reader),
                }
            }
        }
        ended
    }

    /// Throws away what there is: nobody is going to read it.
    fn clear(&mut self, status: Status, ended: &mut Ended) {
        let entries = core::mem::take(&mut self.entries);
        ended.fail(
            entries.into_iter().filter_map(|entry| entry.waiting),
            status,
        );
        (self.length, self.stalled) = (0, 0);
    }

    fn stop_reading(&mut self, status: Status, ended: &mut Ended) {
        let readers = core::mem::take(&mut self.readers);
        ended.fail(readers.into_iter().map(|reader| reader.request), status);
    }
}

fn copy(source: &VecDeque<u8>, count: usize, target: &mut Vec<u8>) {
    let (first, second) = source.as_slices();
    let from_first = count.min(first.len());
    target.extend_from_slice(&first[..from_first]);
    target.extend_from_slice(&second[..count - from_first]);
}

/// The end that creates the pipe and the one that opens it.
pub const SERVER: usize = 0;
pub const CLIENT: usize = 1;

/// A connection between a server and a client.
struct Connection {
    traffic: Mutex<Traffic>,
    /// Process that opened it.
    client: u64,
}

struct Traffic {
    /// What each end writes.
    queues: [Queue; 2],
    open: [bool; 2],
    /// The server has thrown the client out.
    cut: bool,
}

impl Connection {
    fn new(outgoing: usize, incoming: usize, client: u64) -> Self {
        Self {
            traffic: Mutex::new(Traffic {
                queues: [Queue::new(outgoing), Queue::new(incoming)],
                open: [true; 2],
                cut: false,
            }),
            client,
        }
    }

    /// One end leaves. What it had written can be read; what had been written to it, no longer.
    fn close(&self, side: usize) {
        let mut ended = Ended::default();
        // Dropping a process closes what it owns, which may be another pipe: it is done afterwards.
        let mut forgotten = Vec::new();
        {
            let mut traffic = self.traffic.lock();
            traffic.open[side] = false;
            let [own, other] = [side, 1 - side];
            traffic.queues[other].clear(Status::PIPE_BROKEN, &mut ended);
            for queue in &mut traffic.queues {
                queue.stop_reading(Status::PIPE_BROKEN, &mut ended);
            }
            // If the process has finished, it must not be kept in order to notify it.
            for entry in &mut traffic.queues[own].entries {
                if entry
                    .waiting
                    .as_ref()
                    .is_some_and(|request| !request.is_alive())
                {
                    forgotten.extend(entry.waiting.take());
                }
            }
            let entries = traffic.queues[own].entries.iter();
            let stalled = entries.filter(|entry| entry.waiting.is_some() && !entry.mark);
            traffic.queues[own].stalled = stalled.count();
        }
        drop(forgotten);
        ended.announce();
    }

    /// The server disconnects: everything is lost.
    fn cut(&self) {
        let mut ended = Ended::default();
        {
            let mut traffic = self.traffic.lock();
            traffic.cut = true;
            for queue in &mut traffic.queues {
                queue.clear(Status::PIPE_DISCONNECTED, &mut ended);
                queue.stop_reading(Status::PIPE_DISCONNECTED, &mut ended);
            }
        }
        ended.announce();
    }
}

/// What can be done with an end.
#[derive(Clone, Copy)]
pub struct Access {
    pub reads: bool,
    pub writes: bool,
    /// Query what it is like and change how it is read.
    pub looks: bool,
    pub changes: bool,
    pub asynchronous: bool,
}

/// An end. It is closed when dropped.
pub struct PipeEnd {
    side: usize,
    instance: Arc<Instance>,
    /// The client's. The server's changes: it is in `instance`.
    connection: Option<Arc<Connection>>,
    access: Access,
    by_message: AtomicBool,
    /// Instead of waiting, operations finish without doing anything.
    no_wait: AtomicBool,
    /// It is signaled on finishing each operation that does not bring its own event.
    done: Arc<Event>,
    pub link: Link,
}

/// What is seen of a pipe without taking it out.
pub struct Peek {
    pub data: Vec<u8>,
    pub available: usize,
    /// What is left of the first message, or zero if they are loose bytes.
    pub message: usize,
}

impl PipeEnd {
    fn new(
        side: usize,
        instance: Arc<Instance>,
        connection: Option<Arc<Connection>>,
        access: Access,
    ) -> Self {
        Self {
            side,
            instance,
            connection,
            access,
            by_message: AtomicBool::new(false),
            no_wait: AtomicBool::new(false),
            done: Arc::new(Event::new(true, false)),
            link: Link::new(),
        }
    }

    pub fn is_asynchronous(&self) -> bool {
        self.access.asynchronous
    }

    /// Event waited on by whoever waits on the end itself.
    pub fn done(&self) -> &Arc<Event> {
        &self.done
    }

    /// Must each write be delivered whole, instead of in pieces?
    pub fn wants_whole_writes(&self) -> bool {
        self.instance.has_messages() || self.no_wait.load(Relaxed)
    }

    fn connection(&self) -> Result<Arc<Connection>, Status> {
        match &self.connection {
            Some(connection) => Ok(connection.clone()),
            None => self.instance.connection(),
        }
    }

    /// Does something with the connection, if it still stands, and then announces what has
    /// finished.
    fn with_traffic<T>(
        &self,
        action: impl FnOnce(&mut Traffic, &mut Ended) -> Result<T, Status>,
    ) -> Result<T, Status> {
        let connection = self.connection()?;
        let mut ended = Ended::default();
        let result = {
            let mut traffic = connection.traffic.lock();
            match traffic.cut {
                true => Err(Status::PIPE_DISCONNECTED),
                false => action(&mut traffic, &mut ended),
            }
        };
        ended.announce();
        result
    }

    fn begin(&self, operation: Operation, request: Request) -> Result<Started, Status> {
        let other = 1 - self.side;
        let no_wait = self.no_wait.load(Relaxed);
        let by_message = self.by_message.load(Relaxed);
        match operation {
            Operation::Listen if self.side == SERVER => self.instance.listen(request, no_wait),
            Operation::Listen => Err(Status::ILLEGAL_FUNCTION),
            Operation::Read(size) => {
                if !self.access.reads {
                    return Err(Status::ACCESS_DENIED);
                }
                self.with_traffic(|traffic, ended| {
                    let queue = &mut traffic.queues[other];
                    match queue.take(size, by_message, ended) {
                        Some(outcome) => Ok(Started::Ended(request, outcome)),
                        None if !traffic.open[other] => Err(Status::PIPE_BROKEN),
                        None if no_wait => Err(Status::PIPE_EMPTY),
                        None => {
                            queue.readers.push_back(Reader {
                                request,
                                size,
                                by_message,
                            });
                            Ok(Started::Waiting)
                        }
                    }
                })
            }
            Operation::Write(data) => {
                if !self.access.writes {
                    return Err(Status::ACCESS_DENIED);
                }
                let is_message = self.instance.has_messages();
                self.with_traffic(|traffic, ended| {
                    if !traffic.open[other] {
                        return Err(Status::PIPE_CLOSING);
                    }
                    let queue = &mut traffic.queues[self.side];
                    // A message can be empty; a list of bytes cannot.
                    let is_nothing = data.is_empty() && !is_message;
                    if is_nothing || no_wait && !queue.has_room(data.len()) {
                        return Ok(Started::Ended(request, Outcome::new(Status::SUCCESS, 0)));
                    }
                    Ok(queue.write(request, data, is_message, ended))
                })
            }
            Operation::Transact(data, size) => {
                if !self.access.reads || !self.access.writes {
                    return Err(Status::ACCESS_DENIED);
                }
                if !by_message {
                    return Err(Status::INVALID_READ_MODE);
                }
                self.with_traffic(|traffic, ended| {
                    if !traffic.open[other] {
                        return Err(Status::PIPE_CLOSING);
                    }
                    if !traffic.queues[other].entries.is_empty() {
                        return Err(Status::PIPE_BUSY);
                    }
                    traffic.queues[self.side].add(data, true, ended);
                    traffic.queues[other].readers.push_back(Reader {
                        request,
                        size,
                        by_message,
                    });
                    Ok(Started::Waiting)
                })
            }
            Operation::Flush => {
                if !self.access.writes {
                    return Err(Status::ACCESS_DENIED);
                }
                self.with_traffic(|traffic, _| {
                    let entries = &mut traffic.queues[self.side].entries;
                    if entries.is_empty() || !traffic.open[other] {
                        return Ok(Started::Ended(request, Outcome::new(Status::SUCCESS, 0)));
                    }
                    entries.push_back(Entry {
                        data: VecDeque::new(),
                        size: 0,
                        waiting: Some(request),
                        mark: true,
                    });
                    Ok(Started::Waiting)
                })
            }
        }
    }

    /// Performs an operation and waits for it to finish.
    pub fn run(&self, thread: &UserThread, operation: Operation) -> Result<Outcome, Status> {
        let slot = Arc::new(Slot {
            process: thread.process.id,
            ended: AtomicBool::new(false),
            outcome: Mutex::new(None),
        });
        let outcome = match self.begin(operation, Request::Thread(slot.clone()))? {
            Started::Ended(_, outcome) => Some(outcome),
            Started::Waiting => {
                let waiting = thread.wait_io(slot.key());
                let going =
                    || !slot.ended.load(Acquire) && !thread.is_doomed() && !waiting.is_cancelled();
                while going() {
                    scheduler::block_while(slot.key(), going);
                }
                if waiting.is_cancelled() && !thread.is_doomed() {
                    // If it had not finished just before, its end is that it has been abandoned.
                    self.stop(|request| request.is_from(&slot));
                }
                let outcome = slot.outcome.lock().take();
                if outcome.is_none() {
                    self.stop(|request| request.is_from(&slot));
                }
                outcome
            }
        };
        match outcome {
            None => Err(Status::THREAD_IS_TERMINATING),
            Some(outcome) if outcome.status.is_failure() => Err(outcome.status),
            Some(outcome) => Ok(outcome),
        }
    }

    /// Performs an operation without waiting: if it does not finish at once, it stays pending.
    pub fn start(
        &self,
        mut completion: Completion,
        buffer: u64,
        operation: Operation,
    ) -> Result<Status, Status> {
        completion.event.get_or_insert_with(|| self.done.clone());
        completion.start()?;
        match self.begin(operation, Request::Program { completion, buffer })? {
            Started::Ended(request, outcome) => request.finish_early(outcome),
            Started::Waiting => Ok(Status::PENDING),
        }
    }

    /// What there is to read, without taking it out.
    pub fn peek(&self, size: usize) -> Result<Peek, Status> {
        if !self.access.reads {
            return Err(Status::ACCESS_DENIED);
        }
        if self.side == SERVER && self.connection().is_err() {
            return Err(Status::INVALID_PIPE_STATE);
        }
        self.with_traffic(|traffic, _| {
            let queue = &traffic.queues[1 - self.side];
            if queue.entries.is_empty() && !traffic.open[1 - self.side] {
                return Err(Status::PIPE_BROKEN);
            }
            let first = queue.entries.front().map_or(0, |entry| entry.data.len());
            let is_message = self.instance.has_messages();
            let visible = if is_message { 1 } else { usize::MAX };
            let mut data = Vec::new();
            for entry in queue.entries.iter().take(visible) {
                let count = entry.data.len().min(size - data.len());
                copy(&entry.data, count, &mut data);
                if data.len() == size {
                    break;
                }
            }
            Ok(Peek {
                data,
                available: queue.length,
                message: if is_message { first } else { 0 },
            })
        })
    }

    /// The server throws the client out.
    pub fn disconnect(&self) -> Result<(), Status> {
        match self.side {
            SERVER => self.instance.disconnect(),
            _ => Err(Status::ILLEGAL_FUNCTION),
        }
    }

    /// A client that has been thrown out cannot even query any more.
    fn check_client(&self) -> Result<(), Status> {
        match self.side {
            SERVER => Ok(()),
            _ => self.with_traffic(|_, _| Ok(())),
        }
    }

    /// Whether it reads by messages and whether it does not wait.
    pub fn mode(&self) -> Result<(bool, bool), Status> {
        if !self.access.looks {
            return Err(Status::ACCESS_DENIED);
        }
        self.check_client()?;
        Ok((self.by_message.load(Relaxed), self.no_wait.load(Relaxed)))
    }

    pub fn set_mode(&self, by_message: bool, no_wait: bool) -> Result<(), Status> {
        if !self.access.changes {
            return Err(Status::ACCESS_DENIED);
        }
        self.check_client()?;
        if by_message && !self.instance.has_messages() {
            return Err(Status::INVALID_PARAMETER);
        }
        if no_wait && !self.no_wait.load(Relaxed) && self.connection().is_ok() {
            // With something half done, it is not possible to stop waiting.
            self.with_traffic(|traffic, _| {
                let reading = !traffic.queues[1 - self.side].readers.is_empty();
                match reading || !traffic.queues[self.side].entries.is_empty() {
                    true => Err(Status::PIPE_BUSY),
                    false => Ok(()),
                }
            })?;
        }
        self.by_message.store(by_message, Relaxed);
        self.no_wait.store(no_wait, Relaxed);
        Ok(())
    }

    pub fn information(&self) -> Result<PipeLocalInformation, Status> {
        if !self.access.looks {
            return Err(Status::ACCESS_DENIED);
        }
        self.check_client()?;
        let mut information = self.instance.describe();
        information.end = self.side as u32 ^ 1;
        if let Ok(connection) = self.connection() {
            let traffic = connection.traffic.lock();
            let outgoing = &traffic.queues[self.side];
            information.available = traffic.queues[1 - self.side].length as u32;
            information.room = outgoing.capacity.saturating_sub(outgoing.length) as u32;
            information.state = match traffic.open {
                [true, true] => pipe::CONNECTED,
                _ => pipe::CLOSING,
            };
        }
        Ok(information)
    }

    /// The processes of the client, if there is one, and of the server.
    pub fn processes(&self) -> (Option<u64>, u64) {
        let client = self.connection().ok().map(|connection| connection.client);
        (client, self.instance.process)
    }

    /// Cancels the pending operations of this end, or only the one with that `IO_STATUS_BLOCK`.
    /// Returns whether there was any.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        self.stop(|request| request.is(process.id, io_status))
    }

    fn stop(&self, chosen: impl Fn(&Request) -> bool) -> bool {
        let status = Status::CANCELLED;
        let mut ended = Ended::default();
        if self.side == SERVER {
            ended.fail(self.instance.stop_listening(&chosen), status);
        }
        if let Ok(connection) = self.connection() {
            let mut traffic = connection.traffic.lock();
            let reads = traffic.queues[1 - self.side].remove(&chosen, false, status);
            let writes = traffic.queues[self.side].remove(&chosen, true, status);
            ended.0.extend(reads.0);
            ended.0.extend(writes.0);
        }
        let any = !ended.0.is_empty();
        ended.announce();
        any
    }
}

impl Drop for PipeEnd {
    fn drop(&mut self) {
        match &self.connection {
            Some(connection) => connection.close(CLIENT),
            None => match self.instance.close() {
                Phase::Connected(connection) => connection.close(SERVER),
                Phase::Listening(requests) => {
                    let mut ended = Ended::default();
                    ended.fail(requests, Status::PIPE_BROKEN);
                    ended.announce();
                }
                Phase::Disconnected => {}
            },
        }
    }
}
