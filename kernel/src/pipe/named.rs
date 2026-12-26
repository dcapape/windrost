//! Los nombres de las tuberías (`\\.\pipe\…`) y sus instancias. Cada instancia
//! atiende a un cliente, y las del mismo nombre se reparten los que llegan.
//!
//! Los cerrojos se toman siempre en este orden: los nombres, la lista de instancias y el
//! estado de una instancia. El de una conexión no se junta con ninguno.

use super::{Access, CLIENT, Connection, Ended, Outcome, PipeEnd, Request, SERVER, Started};
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{PipeLocalInformation, Status, file, pipe};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Sitio de las que crea `CreatePipe`, en cada sentido.
const CAPACITY: u32 = 64 * 1024;

/// Las que existen, por su nombre en minúsculas.
static NAMES: Mutex<BTreeMap<String, Arc<Family>>> = Mutex::new(BTreeMap::new());

/// Lo que comparten las instancias de un nombre.
struct Family {
    /// Hacia dónde van los datos, de los de `comun::nt::pipe`.
    configuration: u32,
    messages: bool,
    maximum: u32,
    /// Plazo de `WaitNamedPipe` si no se dice otro, en milisegundos.
    timeout: u64,
    instances: Mutex<Vec<Arc<Instance>>>,
    /// Cambia con cada instancia que queda libre o se cierra.
    changes: AtomicUsize,
}

/// Lo que ve un servidor.
pub struct Instance {
    family: Arc<Family>,
    phase: Mutex<Phase>,
    outgoing: u32,
    incoming: u32,
    /// Proceso que la creó.
    pub process: u64,
}

pub enum Phase {
    /// Libre, y quiénes esperan a que llegue un cliente.
    Listening(Vec<Request>),
    Connected(Arc<Connection>),
    /// No admite clientes hasta que se vuelva a escuchar.
    Disconnected,
}

/// Lo que se pide al crear una instancia.
pub struct Creation {
    pub access: Access,
    pub configuration: u32,
    /// Tiene que ser la primera de su nombre.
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
            instances: Mutex::new(Vec::new()),
            changes: AtomicUsize::new(0),
        })
    }

    fn key(&self) -> usize {
        &raw const self.changes as usize
    }

    /// Avisa a quienes esperan una instancia libre.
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
        // El tipo es el de la primera instancia, aunque esta pida otro.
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

/// Crea una instancia de una tubería con nombre.
pub fn create(name: &str, creation: &Creation) -> Result<PipeEnd, Status> {
    check(creation)?;
    let name = name.to_lowercase();
    let mut names = NAMES.lock();
    if let Some(family) = names.get(&name) {
        if creation.first || creation.configuration != family.configuration {
            return Err(Status::ACCESS_DENIED);
        }
        return family.add(creation);
    }
    let family = Family::new(creation);
    names.insert(name, family.clone());
    family.add(creation)
}

/// Crea una sin nombre, a la que solo se llega desde su identificador.
pub fn listen(creation: &Creation) -> Result<PipeEnd, Status> {
    check(creation)?;
    Family::new(creation).add(creation)
}

/// Crea una sin nombre y devuelve los extremos de lectura y de escritura.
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

/// Abre una tubería con nombre como cliente.
pub fn open(name: &str, access: Access, disposition: u32, process: u64) -> Result<PipeEnd, Status> {
    let family = NAMES.lock().get(&name.to_lowercase()).cloned();
    let family = family.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    if matches!(disposition, file::SUPERSEDE | file::OVERWRITE) {
        return Err(Status::INVALID_PARAMETER);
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

/// Espera a que haya una instancia libre. `until` es el tic en el que se rinde, o `None`
/// para el plazo que eligió el servidor.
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

    /// La conexión del servidor, si tiene cliente.
    pub fn connection(&self) -> Result<Arc<Connection>, Status> {
        match &*self.phase.lock() {
            Phase::Listening(_) => Err(Status::PIPE_LISTENING),
            Phase::Connected(connection) => Ok(connection.clone()),
            Phase::Disconnected => Err(Status::PIPE_DISCONNECTED),
        }
    }

    /// Llega un cliente.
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

    /// El servidor quiere un cliente.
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

    /// El servidor se va. Con la última instancia desaparece el nombre.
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

    /// Lo que no depende del extremo ni de la conexión.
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
    /// Abre el otro extremo de una sin nombre.
    pub fn connect(&self, access: Access, process: u64) -> Result<PipeEnd, Status> {
        self.instance.clone().accept(access, process)
    }
}
