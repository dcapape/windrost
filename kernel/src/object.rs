//! Objects that a process accesses through a handle (`HANDLE`).

use crate::console::{Pseudo, Shared};
use crate::driver::io::DeviceHandle;
use crate::drm;
use crate::fs::OpenFile;
use crate::gpu;
use crate::job;
use crate::lpc::Port as Talk;
use crate::names::{self, Extra};
use crate::net::{Afd, Socket};
use crate::pe::Image;
use crate::pipe::PipeEnd;
use crate::port::{Port, WaitPacket};
use crate::process::{Process, UserThread};
use crate::section::Section;
use crate::security::{self, Token};
use crate::sound::{Recording, Stream};
use crate::sync::Mutex;
use crate::transaction::Handle as Deal;
use crate::wait::{Event, Mutant, Semaphore, Timer, Waitable};
use crate::window::Signal;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::object::DIRECTORY;
use comun::nt::{Status, integrity, rights};

/// Handles for input, output and errors in a new console.
pub const STANDARD: [u64; 3] = [4, 8, 12];

#[derive(Clone)]
pub enum Object {
    ConsoleInput(Shared),
    ConsoleOutput(Shared),
    /// A virtual console, for whoever shows it.
    PseudoConsole(Arc<Pseudo>),
    /// What is written is lost, and there is nothing to read.
    Null,
    Pipe(Arc<PipeEnd>),
    /// The pipe folder, from which unnamed ones are created.
    PipeFolder,
    File(Arc<OpenFile>),
    /// A device of a loaded driver.
    Device(Arc<DeviceHandle>),
    /// An already validated executable, ready to be mapped.
    Image(Arc<Image>),
    /// Memory that can be shared.
    Section(Arc<Section>),
    Event(Arc<Event>),
    Mutant(Arc<Mutant>),
    Semaphore(Arc<Semaphore>),
    Timer(Arc<Timer>),
    Thread(Arc<UserThread>),
    Process(Arc<Process>),
    Socket(Arc<Socket>),
    /// The network driver, which is asked for waits on sockets.
    Afd(Arc<Afd>),
    Port(Arc<Port>),
    WaitPacket(Arc<WaitPacket>),
    /// The message queue of a thread, to wait on it.
    Messages(Arc<Signal>),
    Job(Arc<job::Handle>),
    Token(Arc<Token>),
    /// Something that sounds.
    Sound(Arc<Stream>),
    Recording(Arc<Recording>),
    /// What is open to draw with the graphics card, and memory of it.
    Gpu(Arc<gpu::Context>),
    GpuMemory(Arc<gpu::Memory>),
    /// The same, with the driver of the Radeon.
    Drm(Arc<drm::File>),
    /// Folders, links and others that the rest of the kernel does not use.
    Extra(Arc<dyn Extra>),
}

impl Object {
    pub fn waitable(&self) -> Result<Waitable, Status> {
        Ok(match self {
            Self::ConsoleInput(console) => Waitable::ConsoleInput(console.clone()),
            Self::Pipe(pipe) if pipe.is_asynchronous() => Waitable::Event(pipe.done().clone()),
            Self::Device(device) => Waitable::Event(device.file().done.clone()),
            Self::File(file) if let Some(event) = file.changed() => Waitable::Event(event),
            Self::File(_) | Self::ConsoleOutput(_) | Self::Null | Self::Pipe(_) | Self::Afd(_) => {
                Waitable::Always
            }
            Self::Image(_)
            | Self::Section(_)
            | Self::PipeFolder
            | Self::Socket(_)
            | Self::Token(_)
            | Self::Sound(_)
            | Self::Recording(_)
            | Self::Gpu(_)
            | Self::GpuMemory(_)
            | Self::Drm(_)
            | Self::WaitPacket(_)
            | Self::PseudoConsole(_) => {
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
            Self::Job(job) => Waitable::Event(job.0.done.clone()),
            Self::Extra(extra) => return extra.waitable().ok_or(Status::OBJECT_TYPE_MISMATCH),
        })
    }

    /// Does anyone other than the name table use it?
    fn is_shared(&self) -> bool {
        match self {
            Self::Event(event) => Arc::strong_count(event) > 1,
            Self::Mutant(mutant) => Arc::strong_count(mutant) > 1,
            Self::Semaphore(semaphore) => Arc::strong_count(semaphore) > 1,
            Self::Timer(timer) => Arc::strong_count(timer) > 1,
            Self::Port(port) => Arc::strong_count(port) > 1,
            Self::Extra(extra) => Arc::strong_count(extra) > 1,
            _ => false,
        }
    }

    /// Whether they are the very same thing, reached through two handles.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ConsoleInput(a), Self::ConsoleInput(b))
            | (Self::ConsoleOutput(a), Self::ConsoleOutput(b)) => a == b,
            (Self::PseudoConsole(a), Self::PseudoConsole(b)) => Arc::ptr_eq(a, b),
            (Self::Null, Self::Null) | (Self::PipeFolder, Self::PipeFolder) => true,
            (Self::Pipe(a), Self::Pipe(b)) => Arc::ptr_eq(a, b),
            (Self::File(a), Self::File(b)) => Arc::ptr_eq(a, b),
            (Self::Image(a), Self::Image(b)) => Arc::ptr_eq(a, b),
            (Self::Section(a), Self::Section(b)) => Arc::ptr_eq(a, b),
            (Self::Event(a), Self::Event(b)) => Arc::ptr_eq(a, b),
            (Self::Mutant(a), Self::Mutant(b)) => Arc::ptr_eq(a, b),
            (Self::Semaphore(a), Self::Semaphore(b)) => Arc::ptr_eq(a, b),
            (Self::Timer(a), Self::Timer(b)) => Arc::ptr_eq(a, b),
            (Self::Thread(a), Self::Thread(b)) => Arc::ptr_eq(a, b),
            (Self::Process(a), Self::Process(b)) => Arc::ptr_eq(a, b),
            (Self::Socket(a), Self::Socket(b)) => Arc::ptr_eq(a, b),
            (Self::Afd(a), Self::Afd(b)) => Arc::ptr_eq(a, b),
            (Self::Port(a), Self::Port(b)) => Arc::ptr_eq(a, b),
            (Self::WaitPacket(a), Self::WaitPacket(b)) => Arc::ptr_eq(a, b),
            (Self::Messages(a), Self::Messages(b)) => Arc::ptr_eq(a, b),
            (Self::Job(a), Self::Job(b)) => Arc::ptr_eq(a, b),
            (Self::Token(a), Self::Token(b)) => Arc::ptr_eq(a, b),
            (Self::Sound(a), Self::Sound(b)) => Arc::ptr_eq(a, b),
            (Self::Recording(a), Self::Recording(b)) => Arc::ptr_eq(a, b),
            (Self::Gpu(a), Self::Gpu(b)) => Arc::ptr_eq(a, b),
            (Self::GpuMemory(a), Self::GpuMemory(b)) => Arc::ptr_eq(a, b),
            (Self::Drm(a), Self::Drm(b)) => Arc::ptr_eq(a, b),
            (Self::Extra(a), Self::Extra(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    /// The name of its type, as Windows calls it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::ConsoleInput(_)
            | Self::ConsoleOutput(_)
            | Self::Null
            | Self::Pipe(_)
            | Self::PipeFolder
            | Self::File(_)
            | Self::Device(_)
            | Self::Socket(_)
            | Self::Afd(_)
            | Self::Sound(_)
            | Self::Recording(_)
            | Self::Gpu(_)
            | Self::GpuMemory(_)
            | Self::Drm(_)
            | Self::PseudoConsole(_) => "File",
            Self::Image(_) | Self::Section(_) => "Section",
            Self::Event(_) | Self::Messages(_) => "Event",
            Self::Mutant(_) => "Mutant",
            Self::Semaphore(_) => "Semaphore",
            Self::Timer(_) => "Timer",
            Self::Thread(_) => "Thread",
            Self::Process(_) => "Process",
            Self::Port(_) => "IoCompletion",
            Self::WaitPacket(_) => "WaitCompletionPacket",
            Self::Job(_) => "Job",
            Self::Token(_) => "Token",
            Self::Extra(extra) => extra.type_name(),
        }
    }

    fn same_type(&self, other: &Self) -> bool {
        if let (Self::Extra(a), Self::Extra(b)) = (self, other) {
            return a.kind() == b.kind();
        }
        core::mem::discriminant(self) == core::mem::discriminant(other)
    }
}

/// Named objects, which several processes can share. An object ceases to exist when its last handle
/// is closed. With the level of whoever created each one.
static NAMED: Mutex<BTreeMap<String, (Object, u32)>> = Mutex::new(BTreeMap::new());

/// Those that have something to do as soon as their last handle is closed, and that in the other
/// table would not be closed: a job may terminate its processes, and a section frees its memory.
static NAMED_LIVE: Mutex<BTreeMap<String, (Live, u32)>> = Mutex::new(BTreeMap::new());

enum Live {
    Job(Weak<job::Handle>),
    Section(Weak<Section>),
    /// Whoever talks to it finds out that it has been closed.
    Talk(Weak<Talk>),
    /// It is rolled back.
    Deal(Weak<Deal>, &'static str),
}

impl Live {
    fn of(object: &Object) -> Option<Self> {
        match object {
            Object::Job(job) => Some(Self::Job(Arc::downgrade(job))),
            Object::Section(section) => Some(Self::Section(Arc::downgrade(section))),
            Object::Extra(_) => {
                if let Ok(deal) = names::cast::<Deal>(object.clone()) {
                    return Some(Self::Deal(Arc::downgrade(&deal), object.type_name()));
                }
                let port = names::cast::<Talk>(object.clone()).ok()?;
                Some(Self::Talk(Arc::downgrade(&port)))
            }
            _ => None,
        }
    }

    fn is_open(&self) -> bool {
        match self {
            Self::Job(job) => job.strong_count() > 0,
            Self::Section(section) => section.strong_count() > 0,
            Self::Talk(port) => port.strong_count() > 0,
            Self::Deal(deal, _) => deal.strong_count() > 0,
        }
    }

    fn with_level((live, level): &(Self, u32)) -> Option<(Object, u32)> {
        Some((live.open()?, *level))
    }

    fn open(&self) -> Option<Object> {
        match self {
            Self::Job(job) => job.upgrade().map(Object::Job),
            Self::Section(section) => section.upgrade().map(Object::Section),
            Self::Talk(port) => Some(Object::Extra(port.upgrade()?)),
            Self::Deal(deal, _) => Some(Object::Extra(deal.upgrade()?)),
        }
    }
}

/// Those that stay even if nobody has them open.
static KEPT: Mutex<Vec<Object>> = Mutex::new(Vec::new());

/// Makes an object stay, or no longer.
pub fn keep(object: Object, is_kept: bool) {
    let mut kept = KEPT.lock();
    let gone = kept.extract_if(.., |one| one.is_same(&object));
    let gone: Vec<Object> = gone.collect();
    if is_kept {
        kept.push(object);
    }
    drop(kept);
    // It may be the last one, and closing it can do more things.
    drop(gone);
}

/// Takes out those that nobody has open. A folder stays while there is something in it.
fn clean(named: &mut BTreeMap<String, (Object, u32)>) {
    let mut folders = Vec::new();
    named.retain(|name, (object, _)| {
        let is_folder = matches!(object, Object::Extra(one) if one.kind() == DIRECTORY);
        if is_folder && !object.is_shared() {
            folders.push(alloc::format!(r"{name}\"));
        }
        is_folder || object.is_shared()
    });
    // The inner ones first.
    for folder in folders.iter().rev() {
        if !named.keys().any(|name| name.starts_with(folder)) {
            named.remove(folder.trim_end_matches('\\'));
        }
    }
}

/// Takes away the name of a folder and those of everything that is inside.
pub fn forget(folder: &str) {
    let is_inside = |name: &str| {
        let rest = name.strip_prefix(folder);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    };
    let mut gone = Vec::new();
    NAMED.lock().retain(|name, (object, _)| {
        let goes = is_inside(name);
        if goes {
            gone.push(object.clone());
        }
        !goes
    });
    NAMED_LIVE.lock().retain(|name, _| !is_inside(name));
}

/// All the names that there are, with the type of each object.
pub fn names() -> Vec<(String, &'static str)> {
    let mut named = NAMED.lock();
    clean(&mut named);
    let mut all: Vec<_> = named
        .iter()
        .map(|(name, (object, _))| (name.clone(), object.type_name()))
        .collect();
    drop(named);
    let live = NAMED_LIVE.lock();
    let open = live.iter().filter(|(_, (one, _))| one.is_open());
    all.extend(open.map(|(name, (one, _))| {
        let kind = match one {
            Live::Job(_) => "Job",
            Live::Section(_) => "Section",
            Live::Talk(_) => "ALPC Port",
            Live::Deal(_, kind) => kind,
        };
        (name.clone(), kind)
    }));
    all
}

/// Names an object or returns the one that already had the name, and whether it existed. Whoever
/// finds it already made gets all the rights over it, or none.
pub fn name(name: String, object: Object) -> Result<(Object, bool), Status> {
    let own = match &name[..] {
        // The programs above the others use the registry too, and may be the first ones.
        keeper::REGISTRY_MUTEX => {
            security::require(integrity::HIGH)?;
            integrity::HIGH
        }
        name if keeper::SHARED.contains(&name) => security::level().min(integrity::MEDIUM),
        _ => security::level(),
    };
    let existing = |object: Object, owner| {
        security::grant(&object, rights::GENERIC_ALL, owner)?;
        Ok((object, true))
    };
    let mut named = NAMED.lock();
    clean(&mut named);
    let mut live = NAMED_LIVE.lock();
    live.retain(|_, (one, _)| one.is_open());
    if let Some(new) = Live::of(&object) {
        if named.contains_key(&name) {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        }
        return match live.get(&name).and_then(Live::with_level) {
            Some((found, owner)) if found.same_type(&object) => existing(found, owner),
            Some(_) => Err(Status::OBJECT_TYPE_MISMATCH),
            None => {
                live.insert(name, (new, own));
                Ok((object, false))
            }
        };
    }
    if live.contains_key(&name) {
        return Err(Status::OBJECT_TYPE_MISMATCH);
    }
    match named.get(&name) {
        Some((found, owner)) if found.same_type(&object) => existing(found.clone(), *owner),
        Some(_) => Err(Status::OBJECT_TYPE_MISMATCH),
        None => {
            named.insert(name, (object.clone(), own));
            Ok((object, false))
        }
    }
}

/// The name that an object was given, if it has one.
pub fn name_of(object: &Object) -> Option<String> {
    if let Ok(folder) = names::cast::<names::Directory>(object.clone()) {
        return Some(folder.path.clone());
    }
    if Live::of(object).is_some() {
        let live = NAMED_LIVE.lock();
        let mut all = live.iter();
        let is_it = |one: &Live| one.open().is_some_and(|one| one.is_same(object));
        return all
            .find(|(_, (one, _))| is_it(one))
            .map(|(name, _)| name.clone());
    }
    let named = NAMED.lock();
    let mut all = named.iter();
    all.find(|(_, (one, _))| one.is_same(object))
        .map(|(name, _)| name.clone())
}

/// Looks up a named object of one of the types in `comun::nt::object`, and the level of whoever
/// created it.
pub fn find(name: &str, kind: u32) -> Result<(Object, u32), Status> {
    if matches!(
        kind,
        comun::nt::object::JOB | comun::nt::object::SECTION | comun::nt::object::PORT
            ..=comun::nt::object::REGISTRY_TRANSACTION
    ) {
        let found = NAMED_LIVE.lock().get(name).and_then(Live::with_level);
        return match found.ok_or(Status::OBJECT_NAME_NOT_FOUND)? {
            job @ (Object::Job(_), _) if kind == comun::nt::object::JOB => Ok(job),
            section @ (Object::Section(_), _) if kind == comun::nt::object::SECTION => Ok(section),
            (Object::Extra(one), owner) if kind == one.kind() => Ok((Object::Extra(one), owner)),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        };
    }
    if let Some(fixed) = names::find_fixed(name, kind) {
        return Ok(fixed);
    }
    let mut named = NAMED.lock();
    clean(&mut named);
    let (object, owner) = named.get(name).ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    let same = match object {
        Object::Event(_) => kind == comun::nt::object::EVENT,
        Object::Mutant(_) => kind == comun::nt::object::MUTANT,
        Object::Semaphore(_) => kind == comun::nt::object::SEMAPHORE,
        Object::Timer(_) => kind == comun::nt::object::TIMER,
        Object::Port(_) => kind == comun::nt::object::IO_COMPLETION,
        Object::Extra(extra) => kind == extra.kind(),
        _ => false,
    };
    same.then(|| (object.clone(), *owner))
        .ok_or(Status::OBJECT_TYPE_MISMATCH)
}

#[derive(Clone)]
struct Entry {
    object: Object,
    /// What can be done with it through this handle.
    access: u32,
    /// Whether child processes receive it.
    inherit: bool,
}

/// Handles are multiples of four, as in NT.
pub struct HandleTable {
    entries: Vec<Option<Entry>>,
    closed: bool,
}

impl HandleTable {
    /// Table with input, output and errors on the console.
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
                access: rights::EVERYTHING,
                inherit: true,
            })
        };
        Self {
            entries: objects.map(entry).into(),
            closed: false,
        }
    }

    /// Table of a child process: what is inheritable, if requested, and the three standard ones.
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

    /// Leaves only the ones given, besides the three standard ones.
    pub fn keep(&mut self, handles: &[u64], standard: &[u64; 3]) {
        for (index, entry) in self.entries.iter_mut().enumerate() {
            let handle = (index as u64 + 1) * 4;
            if !handles.contains(&handle) && !standard.contains(&handle) {
                *entry = None;
            }
        }
    }

    /// Does any of the three standard ones go to a console, or nowhere?
    pub fn needs_console(&mut self, standard: &[u64; 3]) -> bool {
        standard.iter().any(|&handle| self.is_console(handle))
    }

    fn is_console(&mut self, handle: u64) -> bool {
        matches!(
            self.get(handle),
            Err(_) | Ok(Object::ConsoleInput(_) | Object::ConsoleOutput(_))
        )
    }

    /// Takes to another console the standard ones that went to one, or nowhere.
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
                // The table of a new process is open: it always fits.
                _ => *handle = self.insert(object, true).unwrap_or(0),
            }
        }
    }

    /// For whoever has just created the object, who can do everything with it.
    pub fn insert(&mut self, object: Object, inherit: bool) -> Result<u64, Status> {
        self.insert_with(object, rights::EVERYTHING, inherit)
    }

    pub fn insert_with(
        &mut self,
        object: Object,
        access: u32,
        inherit: bool,
    ) -> Result<u64, Status> {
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
        self.entries[index] = Some(Entry {
            object,
            access,
            inherit,
        });
        Ok((index as u64 + 1) * 4)
    }

    fn slot(&mut self, handle: u64) -> Result<&mut Option<Entry>, Status> {
        // The two low bits belong to the program: NT does not look at them.
        (handle as usize / 4)
            .checked_sub(1)
            .and_then(|index| self.entries.get_mut(index))
            .ok_or(Status::INVALID_HANDLE)
    }

    /// Without looking at what the handle allows: for the types that have no rights, or that check
    /// them on their own.
    pub fn get(&mut self, handle: u64) -> Result<Object, Status> {
        Ok(self.get_with(handle)?.0)
    }

    /// The object and what the handle allows.
    pub fn get_with(&mut self, handle: u64) -> Result<(Object, u32), Status> {
        let entry = self.slot(handle)?.as_ref().ok_or(Status::INVALID_HANDLE)?;
        Ok((entry.object.clone(), entry.access))
    }

    /// The object, if the handle allows all of that.
    pub fn get_for(&mut self, handle: u64, needed: u32) -> Result<Object, Status> {
        let (object, access) = self.get_with(handle)?;
        match access & needed == needed || !security::is_checked(&object) {
            true => Ok(object),
            false => Err(Status::ACCESS_DENIED),
        }
    }

    /// Reads and, if requested, changes whether it is inheritable.
    pub fn inherit(&mut self, handle: u64, new: Option<bool>) -> Result<bool, Status> {
        let entry = self.slot(handle)?.as_mut().ok_or(Status::INVALID_HANDLE)?;
        if let Some(inherit) = new {
            entry.inherit = inherit;
        }
        Ok(entry.inherit)
    }

    /// Takes the object out of the table; it is closed when dropped.
    pub fn remove(&mut self, handle: u64) -> Result<Object, Status> {
        let entry = self.slot(handle)?.take().ok_or(Status::INVALID_HANDLE)?;
        Ok(entry.object)
    }

    /// Whether another handle has the same object.
    pub fn has(&self, object: &Object) -> bool {
        self.count_of(object) != 0
    }

    /// How many handles an object has here.
    pub fn count_of(&self, object: &Object) -> usize {
        let entries = self.entries.iter().flatten();
        entries.filter(|entry| entry.object.is_same(object)).count()
    }

    /// Those that are of a type, once for each handle.
    pub fn of_type(&self, name: &str) -> Vec<Object> {
        let objects = self.entries.iter().flatten().map(|entry| &entry.object);
        let is_it = |object: &&Object| object.type_name() == name;
        objects.filter(is_it).cloned().collect()
    }

    /// How many are open.
    pub fn count(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Empties it, and it accepts nothing else. What it had is closed on dropping the returned
    /// value: without the lock by then, because it may terminate other processes.
    #[must_use]
    pub fn close_all(&mut self) -> impl Drop + use<> {
        self.closed = true;
        core::mem::take(&mut self.entries)
    }
}
