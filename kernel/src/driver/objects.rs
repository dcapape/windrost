//! What the drivers refer to by its address or by a handle: files, events, threads, processes. The
//! handles that they open are only valid in the kernel, and have the high bits set.

use super::io::DeviceFile;
use super::layout::{DeviceObject, DriverObject, FileObject, Header, waitable};
use crate::fs::OpenFile;
use crate::object::Object;
use crate::process::{Process, UserThread};
use crate::sync::{Mutex, SpinLock};
use crate::wait::Event;
use crate::{process, scheduler};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use comun::nt::{Status, rights};
use core::sync::atomic::AtomicBool;

type Result<T = ()> = core::result::Result<T, Status>;

/// A thread of a driver. What they know it by is where this is.
#[repr(C)]
pub struct DriverThread {
    /// Becomes active when it ends.
    pub header: Header,
    pub id: u64,
    pub start: u64,
    pub has_ended: AtomicBool,
}

// SAFETY: the header changes with the lock of the objects.
unsafe impl Send for DriverThread {}
// SAFETY: as above.
unsafe impl Sync for DriverThread {}

/// What a reference keeps alive.
#[derive(Clone)]
pub enum Held {
    File(Arc<DeviceFile>),
    Event(Arc<Event>),
    Thread(Arc<UserThread>),
    Process(Arc<Process>),
    DriverThread(Arc<DriverThread>),
    /// Devices, drivers and the types: they do not depend on who refers to them.
    Fixed,
}

impl Held {
    pub fn address(&self) -> u64 {
        match self {
            Self::File(file) => Arc::as_ptr(file) as u64,
            Self::Event(event) => Arc::as_ptr(event) as u64,
            Self::Thread(thread) => Arc::as_ptr(thread) as u64,
            Self::Process(process) => Arc::as_ptr(process) as u64,
            Self::DriverThread(thread) => Arc::as_ptr(thread) as u64,
            Self::Fixed => 0,
        }
    }

    /// The variable with its type (`exports`).
    fn kind(&self) -> Kind {
        match self {
            Self::File(_) => Kind::File,
            Self::Event(_) => Kind::Event,
            Self::Thread(_) | Self::DriverThread(_) => Kind::Thread,
            Self::Process(_) | Self::Fixed => Kind::Process,
        }
    }
}

/// The types that the drivers compare with.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Kind {
    File,
    Event,
    Thread,
    Process,
    Semaphore,
    Key,
    Section,
}

/// What `IoFileObjectType` and the others point to: each one, a different address.
pub static KINDS: [u64; 7] = [0; 7];

impl Kind {
    pub fn address(self) -> u64 {
        &raw const KINDS[self as usize] as u64
    }
}

/// How many times each one is referred to.
static REFERENCES: SpinLock<BTreeMap<u64, (usize, Held)>> = SpinLock::new(BTreeMap::new());

/// Notes down one more reference, and returns the address.
pub fn refer(held: Held) -> u64 {
    let address = held.address();
    let mut references = REFERENCES.lock();
    references.entry(address).or_insert((0, held)).0 += 1;
    address
}

/// The one that is there, if it is something that the drivers can know.
///
/// # Safety
/// The address must be that of an object that is still alive.
unsafe fn held_at(address: u64) -> Held {
    if let Some((_, held)) = REFERENCES.lock().get(&address) {
        return held.clone();
    }
    if let Some(thread) = scheduler::current_thread() {
        if Arc::as_ptr(&thread) as u64 == address {
            return Held::Thread(thread);
        }
        if Arc::as_ptr(&thread.process) as u64 == address {
            return Held::Process(thread.process.clone());
        }
    }
    // SAFETY: they all start with their type and their size, and the caller guarantees that it is
    // one of them.
    unsafe {
        let [kind, size]: [i16; 2] = (address as *const [i16; 2]).read();
        if kind == FileObject::TYPE && size as usize == size_of::<FileObject>() {
            let file = address as *const DeviceFile;
            Arc::increment_strong_count(file);
            return Held::File(Arc::from_raw(file));
        }
        let is_fixed = kind == DeviceObject::TYPE || kind == DriverObject::TYPE;
        if is_fixed {
            return Held::Fixed;
        }
        let header = &*(address as *const Header);
        if header.kind == waitable::THREAD && header.size as usize * 4 == size_of::<DriverThread>()
        {
            let thread = address as *const DriverThread;
            Arc::increment_strong_count(thread);
            return Held::DriverThread(Arc::from_raw(thread));
        }
    }
    Held::Fixed
}

/// `ObfReferenceObject`.
pub unsafe extern "win64" fn reference(address: u64) -> i64 {
    let held = unsafe { held_at(address) };
    if !matches!(held, Held::Fixed) {
        refer(held);
    }
    1
}

/// `ObfDereferenceObject`.
pub unsafe extern "win64" fn dereference(address: u64) -> i64 {
    let last = {
        let mut references = REFERENCES.lock();
        let Some((count, _)) = references.get_mut(&address) else {
            // A device, a driver or what the kernel keeps on its own.
            return 0;
        };
        *count -= 1;
        match count {
            0 => references.remove(&address),
            _ => return *count as i64,
        }
    };
    // Closing something may take a while.
    super::when_possible(move || drop(last));
    0
}

/// What a handle of the kernel is.
#[derive(Clone)]
pub enum Kernel {
    File(Arc<OpenFile>),
    Device(Arc<super::io::DeviceHandle>),
    Event(Arc<Event>),
    Thread(Arc<DriverThread>),
    Key(String),
}

static HANDLES: Mutex<BTreeMap<u64, Kernel>> = Mutex::new(BTreeMap::new());

const FIRST: u64 = 0xFFFF_FFFF_8000_0004;
const CURRENT_PROCESS: u64 = u64::MAX;
const CURRENT_THREAD: u64 = u64::MAX - 1;

pub fn is_kernel(handle: u64) -> bool {
    (FIRST..CURRENT_THREAD).contains(&handle)
}

pub fn open(object: Kernel) -> u64 {
    let mut handles = HANDLES.lock();
    let mut handle = FIRST;
    for &used in handles.keys() {
        if used != handle {
            break;
        }
        handle += 4;
    }
    handles.insert(handle, object);
    handle
}

pub fn get(handle: u64) -> Result<Kernel> {
    let found = HANDLES.lock().get(&(handle & !3)).cloned();
    found.ok_or(Status::INVALID_HANDLE)
}

/// One of the program that has called the driver.
pub fn of_program(handle: u64, needed: u32) -> Result<Object> {
    let thread = scheduler::current_thread().ok_or(Status::INVALID_HANDLE)?;
    let mut handles = thread.process.handles.lock();
    handles.get_for(handle, needed)
}

pub extern "win64" fn close(handle: u64) -> Status {
    if is_kernel(handle) {
        let object = HANDLES.lock().remove(&(handle & !3));
        return match object {
            Some(_) => Status::SUCCESS,
            None => Status::INVALID_HANDLE,
        };
    }
    let Some(thread) = scheduler::current_thread() else {
        return Status::INVALID_HANDLE;
    };
    let object = thread.process.handles.lock().remove(handle);
    object.map_or_else(|error| error, |_| Status::SUCCESS)
}

fn find(handle: u64, access: u32, for_user: bool) -> Result<Held> {
    match handle {
        CURRENT_PROCESS | CURRENT_THREAD => {
            let thread = scheduler::current_thread().ok_or(Status::INVALID_HANDLE)?;
            return Ok(match handle {
                CURRENT_PROCESS => Held::Process(thread.process.clone()),
                _ => Held::Thread(thread),
            });
        }
        _ if is_kernel(handle) => {
            // A program cannot pass one of these.
            if for_user {
                return Err(Status::INVALID_HANDLE);
            }
            return Ok(match get(handle)? {
                Kernel::Device(device) => Held::File(device.file().clone()),
                Kernel::Event(event) => Held::Event(event),
                Kernel::Thread(thread) => Held::DriverThread(thread),
                Kernel::File(_) | Kernel::Key(_) => return Err(Status::OBJECT_TYPE_MISMATCH),
            });
        }
        _ => {}
    }
    let needed = if for_user { access } else { 0 };
    // Only the rights that these objects have here are looked at.
    let needed = match needed & rights::GENERIC_ALL {
        0 => needed,
        _ => 0,
    };
    Ok(match of_program(handle, needed)? {
        Object::Device(device) => Held::File(device.file().clone()),
        Object::Event(event) => Held::Event(event),
        Object::Thread(thread) => Held::Thread(thread),
        Object::Process(process) => Held::Process(process),
        _ => return Err(Status::OBJECT_TYPE_MISMATCH),
    })
}

/// `ObReferenceObjectByHandle`.
pub unsafe extern "win64" fn reference_by_handle(
    handle: u64,
    access: u32,
    kind: u64,
    mode: u8,
    object: *mut u64,
    information: *mut u32,
) -> Status {
    let held = match find(handle, access, mode != 0) {
        Ok(held) => held,
        Err(error) => return error,
    };
    if kind != 0 && kind != held.kind().address() {
        return Status::OBJECT_TYPE_MISMATCH;
    }
    unsafe {
        if !information.is_null() {
            information.cast::<[u32; 2]>().write([0, access]);
        }
        *object = refer(held);
    }
    Status::SUCCESS
}

/// `ObReferenceObjectByPointer`.
pub unsafe extern "win64" fn reference_by_pointer(
    object: u64,
    _access: u32,
    _kind: u64,
    _mode: u8,
) -> Status {
    unsafe { reference(object) };
    Status::SUCCESS
}

/// What the threads that are not of a program belong to. Only its address matters.
static SYSTEM: u64 = 0;

pub fn system_process() -> u64 {
    &raw const SYSTEM as u64
}

pub extern "win64" fn current_process() -> u64 {
    scheduler::current_thread().map_or(system_process(), |thread| {
        Arc::as_ptr(&thread.process) as u64
    })
}

pub fn find_process(object: u64) -> Option<Arc<Process>> {
    let all = process::all();
    let own = scheduler::current_thread().map(|thread| thread.process.clone());
    let mut all = own.into_iter().chain(all);
    all.find(|process| Arc::as_ptr(process) as u64 == object)
}

pub extern "win64" fn process_id(object: u64) -> u64 {
    match object == system_process() {
        true => comun::nt::SYSTEM_PROCESS,
        false => find_process(object).map_or(0, |process| process.id),
    }
}

pub extern "win64" fn current_process_id() -> u64 {
    scheduler::current_thread().map_or(comun::nt::SYSTEM_PROCESS, |thread| thread.process.id)
}

pub extern "win64" fn thread_id(object: u64) -> u64 {
    match unsafe { held_at(object) } {
        Held::Thread(thread) => thread.id,
        Held::DriverThread(thread) => thread.id,
        _ => 0,
    }
}

pub extern "win64" fn current_thread_id() -> u64 {
    match scheduler::current_thread() {
        Some(thread) => thread.id,
        // The others are identified by where they are.
        None => super::threads::current().map_or(comun::nt::SYSTEM_PROCESS, |thread| thread.id),
    }
}

pub unsafe extern "win64" fn lookup_process(id: u64, object: *mut u64) -> Status {
    match process::find(id) {
        Some(process) => {
            unsafe { *object = refer(Held::Process(process)) };
            Status::SUCCESS
        }
        None => Status::INVALID_CID,
    }
}

pub unsafe extern "win64" fn lookup_thread(id: u64, object: *mut u64) -> Status {
    match scheduler::find(id) {
        Some(thread) => {
            unsafe { *object = refer(Held::Thread(thread)) };
            Status::SUCCESS
        }
        None => Status::INVALID_CID,
    }
}

/// Whether it can be waited for: events and the threads of the drivers.
///
/// # Safety
/// It must come from `reference_by_handle`.
pub unsafe fn is_waitable(object: u64) -> bool {
    matches!(
        unsafe { held_at(object) },
        Held::Event(_) | Held::DriverThread(_)
    )
}
