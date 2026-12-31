//! `\\Device\\Afd`: the driver that `mio`, and with it `tokio`, asks to be notified when a socket
//! can be read from or written to. The wait stays pending and its end is announced like that of any
//! other operation, normally on a port. `libuv`, and with it Node and Bun, asks another socket
//! instead, which works too.

use super::{Entry, Kind, STACK, Socket, Stack};
use crate::pipe::Completion;
use crate::port::Link;
use crate::process::Process;
use crate::scheduler::ticks;
use comun::nt::{AfdPollInfo, Status, afd};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What the answer takes up when nothing has happened: only the header.
const HEADER: u64 = core::mem::offset_of!(AfdPollInfo, socket) as u64;

/// The open driver. Closing it cancels its waits.
pub struct Afd {
    id: u64,
    pub link: Link,
}

/// What a wait was requested with. Closing it cancels the wait.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Driver(u64),
    Socket(u64),
}

pub struct Poll {
    completion: Completion,
    via: Via,
    socket: u64,
    info: AfdPollInfo,
    /// Where the answer is left.
    output: u64,
    until: Option<u64>,
}

impl Entry {
    /// The events that can be seen right now and, if it could not connect, why.
    fn events(&self, network_ready: bool) -> (u32, Status) {
        match &self.kind {
            Kind::Idle | Kind::Waiting(_) | Kind::Listening(_) => (0, Status::SUCCESS),
            Kind::Tcp(tcp) => tcp.events(),
            Kind::Udp { queue, .. } => {
                let receive = if queue.is_empty() { 0 } else { afd::RECEIVE };
                // Without an address nothing can be sent.
                let send = if network_ready { afd::SEND } else { 0 };
                (receive | send, Status::SUCCESS)
            }
        }
    }
}

impl Poll {
    /// Writes what has happened and returns how much it takes up.
    fn answer(&self, events: u32, status: Status) -> Result<u64, Status> {
        let info = AfdPollInfo {
            count: 1,
            events,
            status: status.0,
            ..self.info
        };
        let space = self.completion.process.space.lock();
        space.write_value(self.output, &info)?;
        Ok(size_of::<AfdPollInfo>() as u64)
    }

    /// If the process no longer exists or has freed the memory, there is nobody to notify.
    fn finish(self, events: u32, status: Status) {
        let _ = match self.answer(events, status) {
            Ok(size) => self.completion.finish(Status::SUCCESS, size),
            Err(error) => self.completion.finish(error, 0),
        };
    }
}

impl Stack {
    /// Of what it waits for, what has already happened.
    fn seen(&self, poll: &Poll) -> Option<(u32, Status)> {
        let Some(entry) = self.sockets.get(&poll.socket) else {
            return Some((afd::LOCAL_CLOSE, Status::SUCCESS));
        };
        let (mut events, status) = entry.events(self.link.reaches(entry.address) != Ok(false));
        if self.arrived(poll.socket).is_some() {
            events |= afd::ACCEPT;
        }
        let events = events & poll.info.events;
        (events != 0).then_some((events, status))
    }

    /// When the first of the waits ends.
    pub fn polls_end(&self) -> Option<u64> {
        self.polls.iter().filter_map(|poll| poll.until).min()
    }

    /// Finishes the waits whose time has come and, if there is news, those that already have what
    /// they were waiting for.
    pub fn finish_polls(&mut self, news: bool) {
        let now = ticks();
        let mut index = 0;
        while let Some(poll) = self.polls.get(index) {
            let seen = if news { self.seen(poll) } else { None };
            if let Some((events, status)) = seen {
                self.polls.remove(index).finish(events, status);
            } else if poll.until.is_some_and(|until| now >= until) {
                let poll = self.polls.remove(index);
                let _ = poll.completion.finish(Status::TIMEOUT, 0);
            } else {
                index += 1;
            }
        }
    }

    /// Cancels the waits requested with something that is being closed.
    pub fn close_polls(&mut self, via: Via) {
        self.cancel_polls(|poll| poll.via == via);
    }

    /// Cancels the chosen waits and returns whether there was any.
    fn cancel_polls(&mut self, chosen: impl Fn(&Poll) -> bool) -> bool {
        let mut any = false;
        for poll in self.polls.extract_if(.., |poll| chosen(poll)) {
            let _ = poll.completion.finish(Status::CANCELLED, 0);
            any = true;
        }
        any
    }
}

impl Afd {
    /// Each program appends the name it wants, which means nothing.
    pub fn is_path(path: &str) -> bool {
        const DEVICE: &str = r"\Device\Afd";
        path.split_at_checked(DEVICE.len())
            .is_some_and(|(device, name)| {
                device.eq_ignore_ascii_case(DEVICE) && (name.is_empty() || name.starts_with('\\'))
            })
    }

    pub fn open() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Relaxed),
            link: Link::new(),
        }
    }

    pub fn via(&self) -> Via {
        Via::Driver(self.id)
    }
}

impl Via {
    /// Waits on a socket: it finishes now if something requested has happened or if no waiting is
    /// wanted, and otherwise it stays pending.
    pub fn start_poll(
        self,
        completion: Completion,
        socket: &Socket,
        info: AfdPollInfo,
        output: u64,
        until: Option<u64>,
    ) -> Result<Status, Status> {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        // It may have arrived already, without waiting for the next tick.
        stack.poll();
        let poll = Poll {
            completion,
            via: self,
            socket: socket.id,
            info,
            output,
            until,
        };
        // It takes the place of the previous one, which is how `libuv` changes what it waits for.
        if info.exclusive != 0 {
            stack.cancel_polls(|old| old.info.exclusive != 0 && old.socket == socket.id);
        }
        if let Some((events, status)) = stack.seen(&poll) {
            let size = poll.answer(events, status)?;
            poll.completion.finish_now(size)?;
            return Ok(Status::SUCCESS);
        }
        if info.timeout == 0 {
            let empty = AfdPollInfo { count: 0, ..info };
            let space = poll.completion.process.space.lock();
            space.write_value(output, &empty)?;
            drop(space);
            poll.completion.finish_now(HEADER)?;
            return Ok(Status::SUCCESS);
        }
        poll.completion.start()?;
        stack.polls.push(poll);
        // The thread may be resting for longer than that.
        if until.is_some_and(|until| until < ticks() + super::REST) {
            super::look_now();
        }
        Ok(Status::PENDING)
    }

    /// Cancels the waits of a process, or only the one with that `IO_STATUS_BLOCK`. Returns whether
    /// there was any.
    pub fn cancel(self, process: &Process, io_status: u64) -> bool {
        self.cancel_where(|poll| {
            let owner = &poll.completion;
            owner.process.id == process.id && (io_status == 0 || owner.io_status == io_status)
        })
    }

    fn cancel_where(self, chosen: impl Fn(&Poll) -> bool) -> bool {
        STACK
            .lock()
            .as_mut()
            .is_some_and(|stack| stack.cancel_polls(|poll| poll.via == self && chosen(poll)))
    }
}

impl Drop for Afd {
    fn drop(&mut self) {
        self.via().cancel_where(|_| true);
    }
}
