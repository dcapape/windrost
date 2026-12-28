//! `\\Device\\Afd`: el controlador al que `mio`, y con él `tokio`, le pide que avise
//! cuando se pueda leer de un socket o escribir en él. La espera queda pendiente y su
//! final se anuncia como el de cualquier otra operación, normalmente en un puerto.

use super::{Entry, Kind, STACK, Socket, Stack};
use crate::pipe::Completion;
use crate::port::Link;
use crate::process::Process;
use crate::scheduler::ticks;
use comun::nt::{AfdPollInfo, Status, afd};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Lo que ocupa la respuesta cuando no ha pasado nada: solo la cabecera.
const HEADER: u64 = core::mem::offset_of!(AfdPollInfo, socket) as u64;

/// El controlador abierto. Al cerrarlo se anulan sus esperas.
pub struct Afd {
    id: u64,
    pub link: Link,
}

pub struct Poll {
    completion: Completion,
    /// Con qué `Afd` se pidió.
    afd: u64,
    socket: u64,
    info: AfdPollInfo,
    /// Dónde se deja la respuesta.
    output: u64,
    until: Option<u64>,
}

impl Entry {
    /// Los sucesos que se ven ahora mismo y, si no se ha podido conectar, por qué.
    fn events(&self, network_ready: bool) -> (u32, Status) {
        match &self.kind {
            Kind::Idle | Kind::Waiting(_) | Kind::Listening(_) => (0, Status::SUCCESS),
            Kind::Tcp(tcp) => tcp.events(),
            Kind::Udp { queue, .. } => {
                let receive = if queue.is_empty() { 0 } else { afd::RECEIVE };
                // Sin dirección no se puede enviar nada.
                let send = if network_ready { afd::SEND } else { 0 };
                (receive | send, Status::SUCCESS)
            }
        }
    }
}

impl Poll {
    /// Escribe lo que ha pasado y devuelve cuánto ocupa.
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

    /// Si el proceso ya no existe o ha liberado la memoria, no hay a quién avisar.
    fn finish(self, events: u32, status: Status) {
        let _ = match self.answer(events, status) {
            Ok(size) => self.completion.finish(Status::SUCCESS, size),
            Err(error) => self.completion.finish(error, 0),
        };
    }
}

impl Stack {
    /// De lo que espera, lo que ya ha pasado.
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

    /// Termina las esperas a las que les ha llegado la hora y, si hay novedades, las
    /// que ya tienen lo que esperaban.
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

    /// Anula las esperas elegidas y devuelve si había alguna.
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
    /// Cada programa añade detrás el nombre que quiere, que no significa nada.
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

    /// Espera por un socket: termina ya si ha pasado algo de lo pedido o si no se
    /// quiere esperar, y si no queda pendiente.
    pub fn start_poll(
        &self,
        completion: Completion,
        socket: &Socket,
        info: AfdPollInfo,
        output: u64,
        until: Option<u64>,
    ) -> Result<Status, Status> {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        // Quizá ya haya llegado, sin esperar al siguiente tic.
        stack.poll();
        let poll = Poll {
            completion,
            afd: self.id,
            socket: socket.id,
            info,
            output,
            until,
        };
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
        Ok(Status::PENDING)
    }

    /// Anula las esperas de un proceso, o solo la que tenga ese `IO_STATUS_BLOCK`.
    /// Devuelve si había alguna.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        self.cancel_where(|poll| {
            let owner = &poll.completion;
            owner.process.id == process.id && (io_status == 0 || owner.io_status == io_status)
        })
    }

    fn cancel_where(&self, chosen: impl Fn(&Poll) -> bool) -> bool {
        STACK
            .lock()
            .as_mut()
            .is_some_and(|stack| stack.cancel_polls(|poll| poll.afd == self.id && chosen(poll)))
    }
}

impl Drop for Afd {
    fn drop(&mut self) {
        self.cancel_where(|_| true);
    }
}
