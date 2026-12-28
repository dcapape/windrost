//! Lo que un programa deja pendiente en un socket (`OVERLAPPED`): recibir, enviar, aceptar una
//! conexión o hacerla. Su final se anuncia como el de cualquier otra operación.

use super::tcp::SEND_CAPACITY;
use super::{Kind, LARGEST_LONG_DATAGRAM, STACK, Socket, Stack, clean};
use crate::pipe::Completion;
use crate::process::Process;
use alloc::vec::Vec;
use comun::nt::{Endpoint, SocketRequest, Status, network};
use core::net::SocketAddr;

type Result<T = ()> = core::result::Result<T, Status>;

/// Un trozo de la memoria del programa: dónde está y cuánto mide.
pub type Part = (u64, usize);

pub enum Work {
    Receive {
        peek: bool,
    },
    Send {
        to: Option<SocketAddr>,
        sent: usize,
    },
    /// Con `is_done`, ya está en el otro socket y solo faltan sus primeros datos.
    Accept {
        into: u64,
        is_done: bool,
    },
    /// Al conectar se pueden enviar ya unos datos.
    Connect {
        to: SocketAddr,
        is_done: bool,
        sent: usize,
    },
}

pub struct Operation {
    completion: Completion,
    socket: u64,
    work: Work,
    parts: Vec<Part>,
    request: SocketRequest,
}

/// `sockaddr_in` o, si es de IPv6, `sockaddr_in6`.
fn raw(endpoint: Endpoint) -> Vec<u8> {
    let mut raw = Vec::with_capacity(28);
    raw.extend(endpoint.family.to_le_bytes());
    raw.extend(endpoint.port.to_be_bytes());
    if endpoint.family == Endpoint::V6 {
        raw.extend([0; 4]);
        raw.extend(endpoint.address);
        raw.extend(endpoint.scope.to_le_bytes());
    } else {
        raw.extend(&endpoint.address[..4]);
        raw.extend([0; 8]);
    }
    raw
}

/// Cómo ha acabado y cuántos bytes ha movido, o nada si sigue pendiente.
type Progress = Result<Option<(Status, usize)>>;

const DONE: Status = Status::SUCCESS;

impl Operation {
    pub fn socket(&self) -> u64 {
        self.socket
    }

    /// Las que se estorban: van por orden.
    fn lane(&self) -> (u64, bool) {
        let is_out = matches!(self.work, Work::Send { .. } | Work::Connect { .. });
        (self.socket, is_out)
    }

    fn total(&self) -> usize {
        self.parts.iter().map(|part| part.1).sum()
    }

    /// Lee lo que toca enviar, sin pasar de `most`.
    fn gather(&self, skipped: usize, most: usize) -> Result<Vec<u8>> {
        let space = self.completion.process.space.lock();
        let mut skipped = skipped;
        let mut data = Vec::new();
        for &(address, size) in &self.parts {
            let start = skipped.min(size);
            skipped -= start;
            let (at, count) = (data.len(), (size - start).min(most - data.len()));
            data.resize(at + count, 0);
            space.read(address + start as u64, &mut data[at..])?;
        }
        Ok(data)
    }

    /// Reparte lo recibido.
    fn scatter(&self, mut data: &[u8]) -> Result {
        let space = self.completion.process.space.lock();
        for &(address, size) in &self.parts {
            let (now, rest) = data.split_at(data.len().min(size));
            space.write(address, now)?;
            data = rest;
        }
        Ok(())
    }

    /// Lee de un socket en los trozos del programa, sin pasar de `most`.
    fn receive(&self, stack: &mut Stack, from: u64, most: usize, peek: bool) -> Progress {
        const LIMIT: usize = 256 * 1024;
        let mut data = alloc::vec![0; most.min(LIMIT)];
        let Some(received) = stack.receive_into(from, &mut data, peek)? else {
            return Ok(None);
        };
        self.scatter(&data[..received.count])?;
        if self.request.from != 0 {
            let space = self.completion.process.space.lock();
            let from = raw(received.from);
            space.write(self.request.from, &from)?;
            if self.request.from_length != 0 {
                space.write_value(self.request.from_length, &(from.len() as u32))?;
            }
        }
        if self.request.control != 0 {
            self.give_control(&received.control)?;
        }
        let status = match received.is_cut {
            true => Status::BUFFER_OVERFLOW,
            false => DONE,
        };
        Ok(Some((status, received.count)))
    }

    /// Deja los datos de control donde dice un `WSABUF`, con lo que ocupan.
    fn give_control(&self, control: &[u8]) -> Result {
        let space = self.completion.process.space.lock();
        let mut place = [0; 16];
        space.read(self.request.control, &mut place)?;
        let (length, data) = place.split_at(8);
        let length = u32::from_le_bytes(*length.first_chunk().expect("son ocho bytes"));
        let data = u64::from_le_bytes(*data.first_chunk().expect("son ocho bytes"));
        let count = if control.len() <= length as usize {
            control.len()
        } else {
            0
        };
        space.write(data, &control[..count])?;
        space.write_value(self.request.control, &(count as u32))
    }

    /// Envía lo que quepa desde `sent`. Dice si ya está todo.
    fn send(&self, stack: &mut Stack, to: Option<SocketAddr>, sent: &mut usize) -> Result<bool> {
        let total = self.total();
        let room = match &stack.entry(self.socket).0.kind {
            // Un mensaje va entero, y si no cabe lo dirá el envío.
            Kind::Udp { .. } => LARGEST_LONG_DATAGRAM + network::ECHO_HEADER + 1,
            Kind::Tcp(tcp) => tcp.send_room(),
            _ => SEND_CAPACITY,
        };
        let data = self.gather(*sent, room)?;
        if data.is_empty() && *sent < total {
            return Ok(false);
        }
        let Some(count) = stack.send(self.socket, &data, to)? else {
            return Ok(false);
        };
        *sent += count;
        Ok(*sent >= total)
    }

    /// Deja las dos direcciones detrás de los datos.
    fn write_addresses(&self, stack: &mut Stack, into: u64) -> Result {
        let entry = stack.entry(into).0;
        let Kind::Tcp(tcp) = &entry.kind else {
            return Err(Status::CONNECTION_INVALID);
        };
        let first = self.parts[0].0 + self.request.data_length as u64;
        let second = first + self.request.local_length as u64;
        let space = self.completion.process.space.lock();
        space.write(first, &raw(entry.show(tcp.local())))?;
        space.write(second, &raw(entry.show(tcp.peer())))
    }

    fn accept(&self, stack: &mut Stack, into: u64, is_done: &mut bool) -> Progress {
        if !*is_done {
            let Some(at) = stack.arrived(self.socket) else {
                return Ok(None);
            };
            // Mientras tanto lo han cerrado o usado para otra cosa.
            let entry = stack.sockets.get(&into);
            if !entry.is_some_and(|entry| matches!(entry.kind, Kind::Idle)) {
                return Err(Status::INVALID_PARAMETER);
            }
            stack.give(at, into);
            *is_done = true;
            self.write_addresses(stack, into)?;
        }
        match self.request.data_length as usize {
            0 => Ok(Some((DONE, 0))),
            _ if !stack.sockets.contains_key(&into) => Err(Status::CONNECTION_ABORTED),
            most => self.receive(stack, into, most, false),
        }
    }

    /// Avanza lo que pueda.
    fn advance(&mut self, stack: &mut Stack) -> Progress {
        // Lo que cambia sale un momento, para poder usar lo demás.
        let nothing = Work::Receive { peek: false };
        let mut work = core::mem::replace(&mut self.work, nothing);
        let progress = match &mut work {
            Work::Receive { peek } => self.receive(stack, self.socket, self.total(), *peek),
            Work::Send { to, sent } => self
                .send(stack, *to, sent)
                .map(|is_done| is_done.then_some((DONE, *sent))),
            Work::Accept { into, is_done } => self.accept(stack, *into, is_done),
            Work::Connect { to, is_done, sent } => (|| {
                if !*is_done {
                    *is_done = stack.connect(self.socket, *to)?.is_some();
                }
                let is_sent = *is_done && (self.total() == 0 || self.send(stack, None, sent)?);
                Ok(is_sent.then_some((DONE, *sent)))
            })(),
        };
        self.work = work;
        progress
    }

    fn finish(self, status: Status, count: usize) {
        // Si el proceso ya no existe o ha liberado la memoria, no hay a quién avisar.
        let _ = self.completion.finish(status, count as u64);
    }
}

impl Stack {
    /// Termina las que ya puedan. En cada socket, por orden.
    pub fn finish_operations(&mut self) {
        let operations = core::mem::take(&mut self.operations);
        let mut blocked = Vec::new();
        for mut operation in operations {
            let lane = operation.lane();
            if blocked.contains(&lane) {
                self.operations.push(operation);
                continue;
            }
            match operation.advance(self) {
                Ok(None) => {
                    blocked.push(lane);
                    self.operations.push(operation);
                }
                Ok(Some((status, count))) => operation.finish(status, count),
                Err(error) => operation.finish(error, 0),
            }
        }
    }

    /// Anula las elegidas y dice si había alguna.
    pub fn cancel_operations(&mut self, chosen: impl Fn(&Operation) -> bool) -> bool {
        let gone: Vec<_> = self
            .operations
            .extract_if(.., |operation| chosen(operation))
            .collect();
        let any = !gone.is_empty();
        for operation in gone {
            operation.finish(Status::CANCELLED, 0);
        }
        any
    }
}

impl Socket {
    /// Empieza una operación: si no puede terminar ya, queda pendiente.
    pub fn start(
        &self,
        completion: Completion,
        kind: u32,
        parts: Vec<Part>,
        request: SocketRequest,
        to: Option<SocketAddr>,
        accepting: Option<&Socket>,
    ) -> Result<Status> {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        // Quizá ya haya llegado, sin esperar al siguiente tic.
        stack.poll();
        let to = to.map(clean);
        let entry = stack.entry(self.id).0;
        let work = match kind {
            network::RECEIVE => Work::Receive {
                peek: request.options & network::PEEK != 0,
            },
            network::SEND => Work::Send { to, sent: 0 },
            network::FINISHED => {
                // La ha hecho ya el programa: solo falta decirlo, a quien sea que espere.
                let count = request.data_length as u64;
                completion.finish(Status(request.local_length), count)?;
                return Ok(DONE);
            }
            network::ACCEPT => {
                let into = accepting.ok_or(Status::INVALID_PARAMETER)?.id;
                let is_listening = matches!(entry.kind, Kind::Listening(_));
                let is_free = matches!(stack.entry(into).0.kind, Kind::Idle);
                if !is_listening || !is_free || parts.len() != 1 {
                    return Err(Status::INVALID_PARAMETER);
                }
                Work::Accept {
                    into,
                    is_done: false,
                }
            }
            network::CONNECT => {
                let to = to.ok_or(Status::INVALID_PARAMETER)?;
                match entry.kind {
                    Kind::Idle if entry.port != 0 => {}
                    Kind::Tcp(_) | Kind::Waiting(_) => return Err(Status::CONNECTION_ACTIVE),
                    _ => return Err(Status::INVALID_PARAMETER),
                }
                Work::Connect {
                    to,
                    is_done: false,
                    sent: 0,
                }
            }
            _ => return Err(Status::INVALID_PARAMETER),
        };
        let mut operation = Operation {
            completion,
            socket: self.id,
            work,
            parts,
            request,
        };
        let lane = operation.lane();
        let is_first = !stack.operations.iter().any(|other| other.lane() == lane);
        let progress = match is_first {
            true => operation.advance(stack)?,
            false => None,
        };
        let status = match progress {
            Some((status, count)) => operation.completion.finish_early(status, count as u64)?,
            None => {
                operation.completion.start()?;
                stack.operations.push(operation);
                Status::PENDING
            }
        };
        stack.settle(false);
        Ok(status)
    }

    /// Anula lo que un proceso tenga pendiente, o solo lo que tenga ese `IO_STATUS_BLOCK`.
    /// Dice si había algo.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        let mut stack = STACK.lock();
        let Some(stack) = stack.as_mut() else {
            return false;
        };
        stack.cancel_operations(|operation| {
            let owner = &operation.completion;
            operation.socket == self.id
                && owner.process.id == process.id
                && (io_status == 0 || owner.io_status == io_status)
        })
    }
}
