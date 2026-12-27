//! Objetos a los que un proceso accede por un identificador (`HANDLE`).

use crate::console::Shared;
use crate::fs::OpenFile;
use crate::net::{Afd, Socket};
use crate::pe::Image;
use crate::pipe::PipeEnd;
use crate::port::Port;
use crate::process::{Process, UserThread};
use crate::sync::Mutex;
use crate::wait::{Event, Mutant, Semaphore, Timer, Waitable};
use crate::window::Signal;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

/// Identificadores de la entrada, la salida y los errores en una consola nueva.
pub const STANDARD: [u64; 3] = [4, 8, 12];

#[derive(Clone)]
pub enum Object {
    ConsoleInput(Shared),
    ConsoleOutput(Shared),
    /// Lo que se escribe se pierde, y no hay nada que leer.
    Null,
    Pipe(Arc<PipeEnd>),
    /// La carpeta de las canalizaciones, desde la que se crean las que no tienen
    /// nombre.
    PipeFolder,
    File(Arc<OpenFile>),
    /// Un ejecutable ya validado, listo para mapearlo.
    Image(Arc<Image>),
    Event(Arc<Event>),
    Mutant(Arc<Mutant>),
    Semaphore(Arc<Semaphore>),
    Timer(Arc<Timer>),
    Thread(Arc<UserThread>),
    Process(Arc<Process>),
    Socket(Arc<Socket>),
    /// El controlador de la red, al que se le piden esperas por sockets.
    Afd(Arc<Afd>),
    Port(Arc<Port>),
    /// La cola de mensajes de un hilo, para esperar por ella.
    Messages(Arc<Signal>),
}

impl Object {
    pub fn waitable(&self) -> Result<Waitable, Status> {
        Ok(match self {
            Self::ConsoleInput(console) => Waitable::ConsoleInput(console.clone()),
            Self::Pipe(pipe) if pipe.is_asynchronous() => Waitable::Event(pipe.done().clone()),
            Self::File(file) if let Some(event) = file.changed() => Waitable::Event(event),
            Self::File(_) | Self::ConsoleOutput(_) | Self::Null | Self::Pipe(_) | Self::Afd(_) => {
                Waitable::Always
            }
            Self::Image(_) | Self::PipeFolder | Self::Socket(_) => {
                return Err(Status::OBJECT_TYPE_MISMATCH);
            }
            Self::Event(event) => Waitable::Event(event.clone()),
            Self::Mutant(mutant) => Waitable::Mutant(mutant.clone()),
            Self::Semaphore(semaphore) => Waitable::Semaphore(semaphore.clone()),
            Self::Timer(timer) => Waitable::Timer(timer.clone()),
            Self::Thread(thread) => Waitable::Thread(thread.clone()),
            Self::Process(process) => Waitable::Process(process.clone()),
            Self::Port(port) => Waitable::Port(port.clone()),
            Self::Messages(signal) => Waitable::Messages(signal.clone()),
        })
    }

    /// ¿Lo usa alguien más que la tabla de nombres?
    fn is_shared(&self) -> bool {
        match self {
            Self::Event(event) => Arc::strong_count(event) > 1,
            Self::Mutant(mutant) => Arc::strong_count(mutant) > 1,
            Self::Semaphore(semaphore) => Arc::strong_count(semaphore) > 1,
            Self::Timer(timer) => Arc::strong_count(timer) > 1,
            _ => false,
        }
    }

    fn same_type(&self, other: &Self) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(other)
    }
}

/// Objetos con nombre, que varios procesos pueden compartir. Un objeto deja de
/// existir cuando se cierra su último identificador.
static NAMED: Mutex<BTreeMap<String, Object>> = Mutex::new(BTreeMap::new());

/// Da nombre a un objeto o devuelve el que ya lo tuviera, y si existía.
pub fn name(name: String, object: Object) -> Result<(Object, bool), Status> {
    let mut named = NAMED.lock();
    named.retain(|_, object| object.is_shared());
    match named.get(&name) {
        Some(existing) if existing.same_type(&object) => Ok((existing.clone(), true)),
        Some(_) => Err(Status::OBJECT_TYPE_MISMATCH),
        None => {
            named.insert(name, object.clone());
            Ok((object, false))
        }
    }
}

/// Busca un objeto con nombre de un tipo de los de `comun::nt::object`.
pub fn find(name: &str, kind: u32) -> Result<Object, Status> {
    let mut named = NAMED.lock();
    named.retain(|_, object| object.is_shared());
    let object = named.get(name).ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    let same = match object {
        Object::Event(_) => kind == comun::nt::object::EVENT,
        Object::Mutant(_) => kind == comun::nt::object::MUTANT,
        Object::Semaphore(_) => kind == comun::nt::object::SEMAPHORE,
        Object::Timer(_) => kind == comun::nt::object::TIMER,
        _ => false,
    };
    same.then(|| object.clone())
        .ok_or(Status::OBJECT_TYPE_MISMATCH)
}

#[derive(Clone)]
struct Entry {
    object: Object,
    /// Si lo reciben los procesos hijos.
    inherit: bool,
}

/// Los identificadores son múltiplos de cuatro, como en NT.
pub struct HandleTable {
    entries: Vec<Option<Entry>>,
    closed: bool,
}

impl HandleTable {
    /// Tabla con la entrada, la salida y los errores en la consola.
    pub fn with_console(interactive: bool) -> Self {
        let input = match interactive {
            true => Object::ConsoleInput(Shared::MAIN),
            false => Object::Null,
        };
        let output = Object::ConsoleOutput(Shared::MAIN);
        let objects = [input, output.clone(), output];
        let entry = |object| {
            Some(Entry {
                object,
                inherit: true,
            })
        };
        Self {
            entries: objects.map(entry).into(),
            closed: false,
        }
    }

    /// Tabla de un proceso hijo: lo heredable, si se pide, y los tres estándar.
    pub fn for_child(&self, inherit: bool, standard: &[u64; 3]) -> Self {
        let entries = self.entries.iter().enumerate().map(|(index, entry)| {
            let handle = (index as u64 + 1) * 4;
            let entry = entry.as_ref()?;
            (inherit && entry.inherit || standard.contains(&handle)).then(|| entry.clone())
        });
        Self {
            entries: entries.collect(),
            closed: false,
        }
    }

    /// ¿Va alguno de los tres estándar a una consola, o a ningún sitio?
    pub fn needs_console(&mut self, standard: &[u64; 3]) -> bool {
        standard.iter().any(|&handle| self.is_console(handle))
    }

    fn is_console(&mut self, handle: u64) -> bool {
        matches!(
            self.get(handle),
            Err(_) | Ok(Object::ConsoleInput(_) | Object::ConsoleOutput(_))
        )
    }

    /// Lleva a otra consola los estándar que iban a alguna, o a ningún sitio.
    pub fn use_console(&mut self, standard: &mut [u64; 3], console: &Shared) {
        for (index, handle) in standard.iter_mut().enumerate() {
            if !self.is_console(*handle) {
                continue;
            }
            let object = match index {
                0 => Object::ConsoleInput(console.clone()),
                _ => Object::ConsoleOutput(console.clone()),
            };
            match self.slot(*handle) {
                Ok(Some(entry)) => entry.object = object,
                // La tabla de un proceso nuevo está abierta: siempre cabe.
                _ => *handle = self.insert(object, true).unwrap_or(0),
            }
        }
    }

    pub fn insert(&mut self, object: Object, inherit: bool) -> Result<u64, Status> {
        if self.closed {
            return Err(Status::PROCESS_IS_TERMINATING);
        }
        let index = match self.entries.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                self.entries.push(None);
                self.entries.len() - 1
            }
        };
        self.entries[index] = Some(Entry { object, inherit });
        Ok((index as u64 + 1) * 4)
    }

    fn slot(&mut self, handle: u64) -> Result<&mut Option<Entry>, Status> {
        // Los dos bits bajos son del programa: NT no los mira.
        (handle as usize / 4)
            .checked_sub(1)
            .and_then(|index| self.entries.get_mut(index))
            .ok_or(Status::INVALID_HANDLE)
    }

    pub fn get(&mut self, handle: u64) -> Result<Object, Status> {
        let entry = self.slot(handle)?.as_ref().ok_or(Status::INVALID_HANDLE)?;
        Ok(entry.object.clone())
    }

    /// Lee y, si se pide, cambia si es heredable.
    pub fn inherit(&mut self, handle: u64, new: Option<bool>) -> Result<bool, Status> {
        let entry = self.slot(handle)?.as_mut().ok_or(Status::INVALID_HANDLE)?;
        if let Some(inherit) = new {
            entry.inherit = inherit;
        }
        Ok(entry.inherit)
    }

    /// Saca el objeto de la tabla; se cierra al soltarlo.
    pub fn remove(&mut self, handle: u64) -> Result<Object, Status> {
        let entry = self.slot(handle)?.take().ok_or(Status::INVALID_HANDLE)?;
        Ok(entry.object)
    }

    /// Cuántos hay abiertos.
    pub fn count(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Cierra todo y no admite nada más.
    pub fn close_all(&mut self) {
        self.closed = true;
        self.entries.clear();
    }
}
