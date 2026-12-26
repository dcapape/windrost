//! Canalizaciones: lo que se escribe por un extremo se lee por el otro. Un extremo
//! asíncrono no bloquea a quien lo usa: la operación queda pendiente y su final se
//! anuncia con un suceso o con una llamada en el hilo que la pidió.

use crate::object::Object;
use crate::port::{Link, Port};
use crate::process::{Apc, Process, UserThread};
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::Event;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, IoStatus, Status};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

const CAPACITY: usize = 64 * 1024;

/// A quién y cómo se le dice que una operación ha terminado.
pub struct Completion {
    pub process: Arc<Process>,
    pub thread: Arc<UserThread>,
    /// Dirección de su `IO_STATUS_BLOCK`.
    pub io_status: u64,
    pub event: Option<Arc<Event>>,
    /// Función que se llama y el dato que recibe. Cero si no hay.
    pub routine: u64,
    pub context: u64,
    /// Puerto al que se avisa, si no hay función, y con qué clave.
    port: Option<(Arc<Port>, u64)>,
    /// No avisar al puerto si termina antes de volver de la llamada.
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
            // Sin `OVERLAPPED` no hay de qué avisar.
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

    /// Apunta que la operación queda en marcha.
    pub fn start(&self) -> Result<(), Status> {
        if let Some(event) = &self.event {
            event.set(false);
        }
        self.store(Status::PENDING, 0)
    }

    /// La operación ha terminado bien antes de volver de la llamada.
    pub fn finish_now(mut self, information: u64) -> Result<(), Status> {
        if self.skips {
            self.port = None;
        }
        self.finish(Status::SUCCESS, information)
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

/// Una operación pendiente.
struct Request {
    completion: Completion,
    /// Extremo desde el que se pidió.
    side: usize,
    /// Dónde dejar lo leído.
    buffer: u64,
    length: usize,
    /// Lo que queda por escribir.
    data: Vec<u8>,
}

impl Request {
    /// Si el proceso ya no existe o ha liberado la memoria, no hay a quién avisar.
    fn finish(self, status: Status, information: usize) {
        let _ = self.completion.finish(status, information as u64);
    }
}

/// Un sentido de la canalización.
struct Channel {
    data: Mutex<Contents>,
    /// Cuánto hay en `data`, para mirarlo sin tomar el cerrojo.
    length: AtomicUsize,
}

struct Contents {
    bytes: VecDeque<u8>,
    readers: VecDeque<Request>,
    writers: VecDeque<Request>,
}

struct Pipe {
    /// Lo que escribe cada extremo.
    channels: [Channel; 2],
    open: [AtomicBool; 2],
}

/// Un extremo. Se cierra al soltarlo.
pub struct PipeEnd {
    pipe: Arc<Pipe>,
    side: usize,
    reads: bool,
    writes: bool,
    pub asynchronous: bool,
    pub link: Link,
}

/// Lo que se puede hacer con un extremo.
#[derive(Clone, Copy)]
pub struct Access {
    pub reads: bool,
    pub writes: bool,
    pub asynchronous: bool,
}

/// Crea una canalización con un solo extremo abierto.
pub fn listen(access: Access) -> PipeEnd {
    let channel = || Channel {
        data: Mutex::new(Contents {
            bytes: VecDeque::new(),
            readers: VecDeque::new(),
            writers: VecDeque::new(),
        }),
        length: AtomicUsize::new(0),
    };
    let pipe = Arc::new(Pipe {
        channels: [channel(), channel()],
        open: [AtomicBool::new(true), AtomicBool::new(false)],
    });
    PipeEnd {
        pipe,
        side: 0,
        reads: access.reads,
        writes: access.writes,
        asynchronous: access.asynchronous,
        link: Link::new(),
    }
}

/// Crea una canalización y devuelve los extremos de lectura y de escritura.
pub fn create() -> Result<(PipeEnd, PipeEnd), Status> {
    let access = |reads| Access {
        reads,
        writes: !reads,
        asynchronous: false,
    };
    let reader = listen(access(true));
    let writer = reader.connect(access(false))?;
    Ok((reader, writer))
}

impl Channel {
    fn key(&self) -> usize {
        &raw const self.length as usize
    }

    fn is_empty(&self) -> bool {
        self.length.load(Relaxed) == 0
    }

    /// Pasa lo que se pueda de las escrituras pendientes a las lecturas pendientes
    /// y despierta a quien espere.
    fn advance(&self, contents: &mut Contents) {
        loop {
            while let Some(writer) = contents.writers.front_mut() {
                let room = CAPACITY.saturating_sub(contents.bytes.len());
                let count = room.min(writer.data.len());
                contents.bytes.extend(writer.data.drain(..count));
                if !writer.data.is_empty() {
                    break;
                }
                if let Some(writer) = contents.writers.pop_front() {
                    let length = writer.length;
                    writer.finish(Status::SUCCESS, length);
                }
            }
            if contents.bytes.is_empty() {
                break;
            }
            let Some(reader) = contents.readers.pop_front() else {
                break;
            };
            let count = reader.length.min(contents.bytes.len());
            let taken: Vec<u8> = contents.bytes.drain(..count).collect();
            let space = reader.completion.process.space.lock();
            let copied = space.write(reader.buffer, &taken);
            drop(space);
            match copied {
                Ok(()) => reader.finish(Status::SUCCESS, count),
                Err(error) => reader.finish(error, 0),
            }
        }
        self.length.store(contents.bytes.len(), Relaxed);
        scheduler::wake(self.key());
    }
}

impl PipeEnd {
    /// Abre el otro extremo.
    pub fn connect(&self, access: Access) -> Result<PipeEnd, Status> {
        let side = 1 - self.side;
        if self.pipe.open[side].swap(true, Relaxed) {
            return Err(Status::ACCESS_DENIED);
        }
        Ok(PipeEnd {
            pipe: self.pipe.clone(),
            side,
            reads: access.reads,
            writes: access.writes,
            asynchronous: access.asynchronous,
            link: Link::new(),
        })
    }

    fn incoming(&self) -> Result<&Channel, Status> {
        match self.reads {
            true => Ok(&self.pipe.channels[1 - self.side]),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    fn outgoing(&self) -> Result<&Channel, Status> {
        match self.writes {
            true => Ok(&self.pipe.channels[self.side]),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    fn other_is_open(&self) -> bool {
        self.pipe.open[1 - self.side].load(Relaxed)
    }

    /// Espera a que haya datos y devuelve los que quepan.
    pub fn read(&self, thread: &UserThread, size: usize) -> Result<Vec<u8>, Status> {
        let channel = self.incoming()?;
        loop {
            {
                let mut contents = channel.data.lock();
                if !contents.bytes.is_empty() || size == 0 {
                    let count = size.min(contents.bytes.len());
                    let taken = contents.bytes.drain(..count).collect();
                    channel.advance(&mut contents);
                    return Ok(taken);
                }
                if !self.other_is_open() {
                    return Err(Status::PIPE_BROKEN);
                }
            }
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(channel.key(), || {
                channel.is_empty() && self.other_is_open() && !thread.is_doomed()
            });
        }
    }

    /// Lee sin esperar: si no hay nada, la lectura queda pendiente.
    pub fn start_read(
        &self,
        completion: Completion,
        buffer: u64,
        length: usize,
    ) -> Result<Status, Status> {
        let channel = self.incoming()?;
        let mut contents = channel.data.lock();
        if contents.bytes.is_empty() && !self.other_is_open() {
            return Err(Status::PIPE_BROKEN);
        }
        if !contents.bytes.is_empty() && contents.readers.is_empty() || length == 0 {
            let count = length.min(contents.bytes.len());
            let taken: Vec<u8> = contents.bytes.drain(..count).collect();
            completion.process.space.lock().write(buffer, &taken)?;
            completion.finish_now(count as u64)?;
            channel.advance(&mut contents);
            return Ok(Status::SUCCESS);
        }
        completion.start()?;
        contents.readers.push_back(Request {
            completion,
            side: self.side,
            buffer,
            length,
            data: Vec::new(),
        });
        Ok(Status::PENDING)
    }

    /// Lo que hay por leer, sin sacarlo, y cuánto es en total.
    pub fn peek(&self, size: usize) -> Result<(Vec<u8>, usize), Status> {
        let contents = self.incoming()?.data.lock();
        let bytes = &contents.bytes;
        if bytes.is_empty() && !self.other_is_open() {
            return Err(Status::PIPE_BROKEN);
        }
        Ok((bytes.iter().take(size).copied().collect(), bytes.len()))
    }

    /// Escribe todo, esperando a que haya sitio.
    pub fn write(&self, thread: &UserThread, mut bytes: &[u8]) -> Result<(), Status> {
        let channel = self.outgoing()?;
        let full = || channel.length.load(Relaxed) >= CAPACITY;
        loop {
            if !self.other_is_open() {
                return Err(Status::PIPE_CLOSING);
            }
            if bytes.is_empty() {
                return Ok(());
            }
            if thread.is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            if !full() {
                let mut contents = channel.data.lock();
                let count = bytes
                    .len()
                    .min(CAPACITY.saturating_sub(contents.bytes.len()));
                contents.bytes.extend(&bytes[..count]);
                bytes = &bytes[count..];
                channel.advance(&mut contents);
                continue;
            }
            scheduler::block_while(channel.key(), || {
                full() && self.other_is_open() && !thread.is_doomed()
            });
        }
    }

    /// Escribe sin esperar: lo que no quepa queda pendiente.
    pub fn start_write(&self, completion: Completion, data: Vec<u8>) -> Result<Status, Status> {
        let channel = self.outgoing()?;
        let mut contents = channel.data.lock();
        if !self.other_is_open() {
            return Err(Status::PIPE_CLOSING);
        }
        completion.start()?;
        // Aunque se escriba ya, se avisa al puerto: no se puede dar por terminada.
        let announced = completion.port.is_some() && completion.skips;
        let length = data.len();
        contents.writers.push_back(Request {
            completion,
            side: self.side,
            buffer: 0,
            length,
            data,
        });
        channel.advance(&mut contents);
        Ok(match contents.writers.is_empty() && !announced {
            true => Status::SUCCESS,
            false => Status::PENDING,
        })
    }

    /// Anula las operaciones pendientes de este extremo, o solo la que tenga ese
    /// `IO_STATUS_BLOCK`. Devuelve si había alguna.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        let chosen = |request: &Request| {
            let owner = &request.completion;
            request.side == self.side
                && owner.process.id == process.id
                && (io_status == 0 || owner.io_status == io_status)
        };
        self.end_requests(Status::CANCELLED, chosen)
    }

    fn end_requests(&self, status: Status, chosen: impl Fn(&Request) -> bool) -> bool {
        let mut any = false;
        for channel in &self.pipe.channels {
            let mut contents = channel.data.lock();
            let contents = &mut *contents;
            for queue in [&mut contents.readers, &mut contents.writers] {
                for request in core::mem::take(queue) {
                    if chosen(&request) {
                        let done = request.length - request.data.len();
                        let done = if request.buffer == 0 { done } else { 0 };
                        request.finish(status, done);
                        any = true;
                    } else {
                        queue.push_back(request);
                    }
                }
            }
        }
        any
    }
}

impl Drop for PipeEnd {
    fn drop(&mut self) {
        self.pipe.open[self.side].store(false, Relaxed);
        let side = self.side;
        self.end_requests(Status::CANCELLED, |request| request.side == side);
        // Lo ya escrito se puede leer; lo demás no llegará nunca.
        self.end_requests(Status::PIPE_BROKEN, |_| true);
        for channel in &self.pipe.channels {
            scheduler::wake(channel.key());
        }
    }
}
