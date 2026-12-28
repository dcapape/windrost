//! Tuberías: lo que se escribe por un extremo se lee por el otro. Aquí está una
//! conexión entre dos extremos; `named` lleva los nombres y las instancias.
//!
//! Lo escrito se guarda en una cola de trozos. En una de mensajes, cada trozo es un
//! mensaje. Una escritura termina cuando ella y todo lo que tiene delante caben en el
//! sitio de la tubería, y una lectura, cuando hay algo que darle. Mientras tanto queda
//! apuntada: si la pidió una llamada que espera, su hilo se para; si no, su final se
//! anuncia con un suceso, con una llamada en el hilo que la pidió o en un puerto.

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
    pub fn finish_now(self, information: u64) -> Result<(), Status> {
        self.finish_early(Status::SUCCESS, information).map(drop)
    }

    /// La operación ha terminado, bien o con un aviso, antes de volver de la llamada.
    /// Devuelve lo que debe responder esta.
    pub fn finish_early(mut self, status: Status, information: u64) -> Result<Status, Status> {
        if status == Status::SUCCESS && self.skips {
            self.port = None;
        }
        self.finish(status, information)?;
        // Quien usa un puerto solo mira allí los avisos, como en Windows.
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

/// Cómo ha acabado una operación.
pub struct Outcome {
    pub status: Status,
    /// Lo leído.
    pub data: Vec<u8>,
    /// Cuánto se ha leído o escrito.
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

/// Donde un hilo parado encuentra el final de su operación.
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

/// Quién ha pedido una operación y espera su final.
enum Request {
    Thread(Arc<Slot>),
    /// Un programa que sigue a lo suyo, y dónde quiere lo leído.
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
                // Si el proceso ya no existe o ha liberado la memoria, no hay a quién
                // avisar.
                let _ = completion.finish(status, count);
            }
        }
    }

    /// Ha terminado antes de volver de la llamada.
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

    /// ¿Es de ese proceso y, si se dice cuál, esa operación?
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

    /// ¿Queda alguien a quien contárselo?
    fn is_alive(&self) -> bool {
        match self {
            Self::Thread(_) => true,
            Self::Program { completion, .. } => !completion.process.is_finished(),
        }
    }
}

/// Copia lo leído en la memoria del programa.
fn deliver(completion: &Completion, buffer: u64, outcome: Outcome) -> (Status, u64) {
    if !outcome.data.is_empty() {
        let space = completion.process.space.lock();
        if let Err(error) = space.write(buffer, &outcome.data) {
            return (error, 0);
        }
    }
    (outcome.status, outcome.count as u64)
}

/// Lo que ha terminado con los cerrojos tomados y se anuncia al soltarlos.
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

    /// Hay que llamarla sin ningún cerrojo de las tuberías.
    fn announce(self) {
        for (request, outcome) in self.0 {
            request.finish(outcome);
        }
    }
}

/// Lo que hace una operación al pedirla.
enum Started {
    Ended(Request, Outcome),
    Waiting,
}

/// Lo que se le puede pedir a un extremo y que quizá haya que esperar.
pub enum Operation {
    /// Esperar a un cliente.
    Listen,
    Read(usize),
    Write(Vec<u8>),
    /// Escribir un mensaje y leer la respuesta.
    Transact(Vec<u8>, usize),
    /// Esperar a que el otro extremo haya leído todo.
    Flush,
}

/// Un trozo de lo escrito.
struct Entry {
    data: VecDeque<u8>,
    /// Cuánto medía al escribirlo.
    size: usize,
    /// Quien espera a que quepa o, si es una marca de `Flush`, a que le toque.
    waiting: Option<Request>,
    mark: bool,
}

struct Reader {
    request: Request,
    size: usize,
    by_message: bool,
}

/// Un sentido de la tubería.
struct Queue {
    entries: VecDeque<Entry>,
    readers: VecDeque<Reader>,
    /// Cuántos bytes hay en `entries`.
    length: usize,
    capacity: usize,
    /// Cuántas escrituras esperan a caber.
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

    /// Saca lo que le toca a una lectura, si hay algo.
    fn take(&mut self, size: usize, by_message: bool, ended: &mut Ended) -> Option<Outcome> {
        let mut data = Vec::new();
        let mut status = Status::SUCCESS;
        if by_message {
            let left = self.take_from_first(size, &mut data, ended)?;
            if left > 0 {
                status = Status::BUFFER_OVERFLOW;
            }
        } else if size == 0 {
            // Sirve para esperar a que haya algo.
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

    /// Saca bytes del primer trozo y devuelve cuántos le quedan. Si se acaba, lo quita.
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

    /// Una marca llega a su sitio cuando no queda nada delante.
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

    /// Termina las escrituras que ya caben.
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

    /// Añade algo escrito y se lo da a quien lo esté esperando.
    fn add(&mut self, data: Vec<u8>, is_message: bool, ended: &mut Ended) {
        let size = data.len();
        self.length += size;
        let fits = self.length <= self.capacity;
        match self.entries.back_mut() {
            // Entre bytes sueltos no hay separación: se ahorra un trozo.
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

    /// Como `add`, para quien quiere saber cuándo termina.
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
            // Lo último, si queda algo, es lo que se acaba de escribir.
            Some(last) if self.length > self.capacity => {
                last.waiting = Some(request);
                self.stalled += 1;
                Started::Waiting
            }
            _ => Started::Ended(request, Outcome::new(Status::SUCCESS, size)),
        }
    }

    /// ¿Cabe sin tener que esperar?
    fn has_room(&self, size: usize) -> bool {
        let taken: usize = self.readers.iter().map(|reader| reader.size).sum();
        self.length + size.saturating_sub(taken) <= self.capacity
    }

    /// Quita las operaciones pendientes que se elijan. Una escritura se lleva lo suyo
    /// que no se haya leído.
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

    /// Tira lo que hay: nadie lo va a leer.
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

/// El extremo que crea la tubería y el que la abre.
pub const SERVER: usize = 0;
pub const CLIENT: usize = 1;

/// Una conexión entre un servidor y un cliente.
struct Connection {
    traffic: Mutex<Traffic>,
    /// Proceso que la abrió.
    client: u64,
}

struct Traffic {
    /// Lo que escribe cada extremo.
    queues: [Queue; 2],
    open: [bool; 2],
    /// El servidor ha echado al cliente.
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

    /// Un extremo se va. Lo que había escrito se puede leer; lo que le habían escrito
    /// a él, ya no.
    fn close(&self, side: usize) {
        let mut ended = Ended::default();
        // Soltar un proceso cierra lo suyo, que puede ser otra tubería: se hace después.
        let mut forgotten = Vec::new();
        {
            let mut traffic = self.traffic.lock();
            traffic.open[side] = false;
            let [own, other] = [side, 1 - side];
            traffic.queues[other].clear(Status::PIPE_BROKEN, &mut ended);
            for queue in &mut traffic.queues {
                queue.stop_reading(Status::PIPE_BROKEN, &mut ended);
            }
            // Si el proceso ha terminado, no hay que guardarlo para avisarle.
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

    /// El servidor corta: se pierde todo.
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

/// Lo que se puede hacer con un extremo.
#[derive(Clone, Copy)]
pub struct Access {
    pub reads: bool,
    pub writes: bool,
    /// Preguntar cómo es y cambiar cómo se lee.
    pub looks: bool,
    pub changes: bool,
    pub asynchronous: bool,
}

/// Un extremo. Se cierra al soltarlo.
pub struct PipeEnd {
    side: usize,
    instance: Arc<Instance>,
    /// La del cliente. La del servidor cambia: está en `instance`.
    connection: Option<Arc<Connection>>,
    access: Access,
    by_message: AtomicBool,
    /// En vez de esperar, las operaciones terminan sin hacer nada.
    no_wait: AtomicBool,
    /// Se activa al terminar cada operación que no trae su propio suceso.
    done: Arc<Event>,
    pub link: Link,
}

/// Lo que se ve de una tubería sin sacarlo.
pub struct Peek {
    pub data: Vec<u8>,
    pub available: usize,
    /// Lo que queda del primer mensaje, o cero si son bytes sueltos.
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

    /// Suceso por el que espera quien espera por el propio extremo.
    pub fn done(&self) -> &Arc<Event> {
        &self.done
    }

    /// ¿Hay que entregar cada escritura entera, en vez de a trozos?
    pub fn wants_whole_writes(&self) -> bool {
        self.instance.has_messages() || self.no_wait.load(Relaxed)
    }

    fn connection(&self) -> Result<Arc<Connection>, Status> {
        match &self.connection {
            Some(connection) => Ok(connection.clone()),
            None => self.instance.connection(),
        }
    }

    /// Hace algo con la conexión, si sigue en pie, y luego anuncia lo que haya acabado.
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
                    // Un mensaje puede estar vacío; una lista de bytes, no.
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

    /// Hace una operación y espera a que acabe.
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
                    // Si no había acabado justo antes, su final es que se ha dejado.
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

    /// Hace una operación sin esperar: si no acaba al momento, queda pendiente.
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

    /// Lo que hay por leer, sin sacarlo.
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

    /// El servidor echa al cliente.
    pub fn disconnect(&self) -> Result<(), Status> {
        match self.side {
            SERVER => self.instance.disconnect(),
            _ => Err(Status::ILLEGAL_FUNCTION),
        }
    }

    /// Un cliente echado ya no puede ni preguntar.
    fn check_client(&self) -> Result<(), Status> {
        match self.side {
            SERVER => Ok(()),
            _ => self.with_traffic(|_, _| Ok(())),
        }
    }

    /// Si lee por mensajes y si no espera.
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
            // Con algo a medias no se puede dejar de esperar.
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

    /// Los procesos del cliente, si lo hay, y del servidor.
    pub fn processes(&self) -> (Option<u64>, u64) {
        let client = self.connection().ok().map(|connection| connection.client);
        (client, self.instance.process)
    }

    /// Anula las operaciones pendientes de este extremo, o solo la que tenga ese
    /// `IO_STATUS_BLOCK`. Devuelve si había alguna.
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
