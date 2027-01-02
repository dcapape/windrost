//! Calling. All the connections of this program to the same server are an association, which is what
//! the server keeps things for; each call uses one of them for itself.

use crate::error;
use crate::system::Result;
use crate::transport::Stream;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::user::Lock;
use rpc::Syntax;
use rpc::pdu::{self, Accepted, Bind, Context, LARGEST, Request, Response, Verdict, fault, kind};
use rpc::tower::Protocol;

struct Connection {
    stream: Stream,
    /// The interfaces that the server has accepted in it, each one with its place as its number.
    interfaces: Vec<Syntax>,
    /// The largest message that the server wants.
    most: u16,
    call: u32,
}

#[derive(Default)]
struct State {
    /// The number that the server has given to the association.
    group: u32,
    idle: Vec<Connection>,
    open: usize,
}

pub struct Association {
    pub protocol: Protocol,
    pub machine: String,
    pub endpoint: String,
    state: Lock<State>,
    /// So that two first connections do not become two associations.
    starting: Lock<()>,
}

/// What each thing that can go wrong is called in Windows.
fn error_of(status: u32) -> i32 {
    match status {
        fault::OPERATION_OUT_OF_RANGE => error::PROCNUM_OUT_OF_RANGE,
        fault::UNKNOWN_INTERFACE => error::UNKNOWN_INTERFACE,
        fault::PROTOCOL => error::PROTOCOL,
        status => status as i32,
    }
}

impl Connection {
    /// Asks for an interface: with the first one, the connection starts.
    fn add(&mut self, interface: &Syntax, group: u32) -> Result<u32> {
        let is_first = self.interfaces.is_empty();
        let (ask, good) = match is_first {
            true => (kind::BIND, kind::BIND_ACK),
            false => (kind::ALTER, kind::ALTER_ACK),
        };
        self.call += 1;
        let bind = Bind {
            most_sent: LARGEST,
            most_received: LARGEST,
            group,
            contexts: alloc::vec![Context {
                id: self.interfaces.len() as u16,
                interface: *interface,
                formats: alloc::vec![Syntax::NDR],
            }],
        };
        let message = bind.write(ask, self.call);
        self.stream.write(&message).ok_or(error::CALL_FAILED_DNE)?;
        let answer = self.stream.receive();
        let (header, body) = answer.ok_or(error::CALL_FAILED_DNE)?;
        match header.kind {
            kind::FAULT => return Err(error_of(pdu::read_fault(&body)?)),
            kind::BIND_NAK => return Err(error::ACCESS_DENIED),
            one if one != good => return Err(error::PROTOCOL),
            _ => {}
        }
        let accepted = Accepted::read(&body)?;
        match accepted.verdicts.first() {
            Some(Verdict::Accepted(_)) => {}
            Some(Verdict::Rejected(pdu::reason::UNKNOWN_INTERFACE)) => {
                return Err(error::UNKNOWN_INTERFACE);
            }
            _ => return Err(error::UNSUPPORTED_SYNTAX),
        }
        if is_first {
            self.most = accepted.most_received.min(LARGEST);
        }
        self.interfaces.push(*interface);
        Ok(accepted.group)
    }

    fn call(&mut self, request: &Request, is_maybe: bool) -> Result<Reply> {
        self.call += 1;
        let flags = if is_maybe { pdu::flag::MAYBE } else { 0 };
        for piece in request.write(self.call, self.most, flags) {
            self.stream.write(&piece).ok_or(error::CALL_FAILED_DNE)?;
        }
        if is_maybe {
            return Ok(Reply::Data(Vec::new()));
        }
        let mut data = Vec::new();
        loop {
            let answer = self.stream.receive();
            let (header, body) = answer.ok_or(error::CALL_FAILED)?;
            if header.call != self.call {
                return Err(error::PROTOCOL);
            }
            match header.kind {
                kind::RESPONSE => data.extend(Response::read(&body)?.data),
                kind::FAULT => return Ok(Reply::Fault(error_of(pdu::read_fault(&body)?))),
                _ => return Err(error::PROTOCOL),
            }
            if header.is_last() {
                return Ok(Reply::Data(data));
            }
        }
    }
}

enum Reply {
    Data(Vec<u8>),
    /// The call has failed, and the connection is still good.
    Fault(i32),
}

impl Association {
    /// The one that there is with that server, or a new one.
    pub fn with(protocol: Protocol, machine: &str, endpoint: &str) -> Arc<Self> {
        static ALL: Lock<Vec<Weak<Association>>> = Lock::new(Vec::new());
        let mut all = ALL.lock();
        all.retain(|one| one.strong_count() != 0);
        let is_it = |one: &Arc<Self>| {
            one.protocol == protocol
                && one.endpoint == endpoint
                && one.machine.eq_ignore_ascii_case(machine)
        };
        // What is released outside the list cannot be released while it is locked.
        let known: Vec<_> = all.iter().filter_map(Weak::upgrade).collect();
        if let Some(known) = known.iter().find(|one| is_it(one)) {
            let known = known.clone();
            drop(all);
            return known;
        }
        let new = Arc::new(Self {
            protocol,
            machine: machine.into(),
            endpoint: endpoint.into(),
            state: Lock::default(),
            starting: Lock::default(),
        });
        all.push(Arc::downgrade(&new));
        drop(all);
        new
    }

    /// One that nobody is using, better if it already has that interface.
    fn idle(&self, interface: &Syntax) -> Option<Connection> {
        let mut state = self.state.lock();
        let ready = state
            .idle
            .iter()
            .position(|one| one.interfaces.contains(interface));
        let at = ready.or_else(|| state.idle.len().checked_sub(1))?;
        Some(state.idle.swap_remove(at))
    }

    fn open(&self) -> Result<Connection> {
        let stream = Stream::connect(self.protocol, &self.machine, &self.endpoint)?;
        self.state.lock().open += 1;
        Ok(Connection {
            stream,
            interfaces: Vec::new(),
            most: pdu::SMALLEST,
            call: 0,
        })
    }

    fn close(&self, connection: Connection) {
        drop(connection);
        let mut state = self.state.lock();
        state.open -= 1;
        if state.open == 0 {
            // The server has forgotten it.
            state.group = 0;
        }
    }

    fn prepare(&self, connection: &mut Connection, interface: &Syntax) -> Result {
        if connection.interfaces.contains(interface) {
            return Ok(());
        }
        let known = self.state.lock().group;
        let _first = (known == 0).then(|| self.starting.lock());
        let group = self.state.lock().group;
        let group = connection.add(interface, group)?;
        self.state.lock().group = group;
        Ok(())
    }

    pub fn call(
        &self,
        interface: &Syntax,
        object: Option<[u8; 16]>,
        operation: u16,
        data: &[u8],
        is_maybe: bool,
    ) -> Result<Vec<u8>> {
        loop {
            let (mut connection, is_used) = match self.idle(interface) {
                Some(connection) => (connection, true),
                None => (self.open()?, false),
            };
            let result = self.prepare(&mut connection, interface).and_then(|()| {
                let at = connection
                    .interfaces
                    .iter()
                    .position(|one| one == interface);
                let request = Request {
                    context: at.ok_or(error::UNKNOWN_INTERFACE)? as u16,
                    operation,
                    object,
                    data,
                };
                connection.call(&request, is_maybe)
            });
            match result {
                Ok(reply) => {
                    self.state.lock().idle.push(connection);
                    return match reply {
                        Reply::Data(data) => Ok(data),
                        Reply::Fault(error) => Err(error),
                    };
                }
                // The server may have been closed and opened again since the last time.
                Err(error::CALL_FAILED_DNE) if is_used => self.close(connection),
                // It is still good for the others, and the server keeps things for it.
                Err(error::UNKNOWN_INTERFACE) if !connection.interfaces.is_empty() => {
                    self.state.lock().idle.push(connection);
                    return Err(error::UNKNOWN_INTERFACE);
                }
                Err(error) => {
                    self.close(connection);
                    return Err(error);
                }
            }
        }
    }
}
