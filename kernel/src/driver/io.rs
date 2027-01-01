//! The devices that the drivers create, and the requests (IRP) that reach them: from the programs,
//! from other drivers and from the kernel.
//!
//! What a program gives and receives always goes through memory of the kernel, also when the driver
//! asks for it "directly" with an MDL. Only `METHOD_NEITHER` gives it the addresses as they are.

use super::layout::{
    DeviceExtension, DeviceObject, DeviceQueue, DeviceQueueEntry, DriverObject, FileObject, Header,
    IoStatusBlock, Irp, ListEntry, Mdl, StackLocation, major, waitable,
};
use super::{dispatcher, memory, objects};
use crate::arch::cpu;
use crate::memory::PAGE_SIZE;
use crate::pipe::Completion;
use crate::port::Link;
use crate::process::{Process, UserThread};
use crate::scheduler::{self, WaitFor};
use crate::sync::{Mutex, SpinLock};
use crate::wait::Event;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString, file};
use core::sync::atomic::{
    AtomicBool, AtomicI32, AtomicPtr, AtomicU8, AtomicU64, AtomicUsize,
    Ordering::{Relaxed, SeqCst},
};

type Result<T = ()> = core::result::Result<T, Status>;

// Names.

enum Name {
    /// The address of the device, and its name as it was given.
    Device(u64, String),
    /// Another name.
    Link(String),
}

static NAMES: Mutex<BTreeMap<String, Name>> = Mutex::new(BTreeMap::new());
/// How many there are, so that opening a file costs nothing when there are no drivers.
static NAME_COUNT: AtomicUsize = AtomicUsize::new(0);

/// The folder of the names that programs see has several.
fn normalize(name: &str) -> String {
    let lower = name.to_lowercase();
    for folder in [
        r"\dosdevices\global\",
        r"\??\global\",
        r"\dosdevices\",
        r"\global??\",
    ] {
        if let Some(rest) = lower.strip_prefix(folder) {
            return alloc::format!(r"\??\{rest}");
        }
    }
    lower
}

fn add_name(name: &str, what: Name) -> Result {
    let name = normalize(name);
    if !name.starts_with('\\') || name.len() < 2 {
        return Err(Status::OBJECT_NAME_INVALID);
    }
    // Those that the kernel already has.
    let own = name.strip_prefix(r"\??\").unwrap_or("");
    let is_drive = |letter: char| {
        let drives = crate::fs::drives();
        drives
            .iter()
            .any(|&(one, _)| one.eq_ignore_ascii_case(&letter))
    };
    let is_taken = matches!(own, "nul" | "conin$" | "conout$" | "con" | "pipe")
        || own.len() == 2 && own.ends_with(':') && own.chars().next().is_some_and(is_drive)
        || matches!(&name[..], r"\device\afd" | r"\device\namedpipe");
    let mut names = NAMES.lock();
    if is_taken || names.contains_key(&name) {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    names.insert(name, what);
    NAME_COUNT.store(names.len(), SeqCst);
    Ok(())
}

fn remove_name(name: &str) -> Result {
    let mut names = NAMES.lock();
    let name = normalize(name);
    match names.get(&name) {
        Some(Name::Link(_)) => names.remove(&name),
        _ => return Err(Status::OBJECT_NAME_NOT_FOUND),
    };
    NAME_COUNT.store(names.len(), SeqCst);
    Ok(())
}

/// The name that a device was given, or that it has if it asked for one.
pub fn name_of(device: *mut DeviceObject) -> Option<String> {
    let names = NAMES.lock();
    names.values().find_map(|one| match one {
        Name::Device(own, name) if *own == device as u64 => Some(name.clone()),
        _ => None,
    })
}

/// `ObQueryNameString`. Of the objects that drivers see, only devices have a name here: of the others
/// it says that they have none.
pub unsafe extern "win64" fn query_name(
    object: u64,
    target: *mut UnicodeString,
    size: u32,
    needed: *mut u32,
) -> Status {
    const HEAD: usize = size_of::<UnicodeString>();
    let name = name_of(object as *mut DeviceObject);
    let units: Vec<u16> = name.map_or(Vec::new(), |name| name.encode_utf16().chain([0]).collect());
    let bytes = units.len() * 2;
    unsafe {
        if !needed.is_null() {
            *needed = (HEAD + bytes) as u32;
        }
        if (size as usize) < HEAD + bytes || target.is_null() {
            return Status::INFO_LENGTH_MISMATCH;
        }
        let buffer = target.add(1).cast::<u16>();
        buffer.copy_from_nonoverlapping(units.as_ptr(), units.len());
        target.write(UnicodeString {
            length: bytes.saturating_sub(2) as u16,
            maximum_length: bytes as u16,
            buffer: if bytes == 0 {
                core::ptr::null_mut()
            } else {
                buffer
            },
        });
    }
    Status::SUCCESS
}

/// The device of a path, and what is left of the path for it.
fn find_device(path: &str) -> Option<(*mut DeviceObject, String)> {
    const MOST_LINKS: usize = 16;
    if NAME_COUNT.load(SeqCst) == 0 {
        return None;
    }
    let names = NAMES.lock();
    // The part for the device keeps its letters as they are.
    let mut path: String = path.into();
    for _ in 0..MOST_LINKS {
        let whole = normalize(&path);
        // What `normalize` changes is at the start. Changing to lowercase may change the length of
        // some letter: then what is left is taken in lowercase.
        let rest_of = |length: usize| {
            let left = whole.len() - length;
            let at = path.len().checked_sub(left);
            let as_is = at.and_then(|at| path.get(at..));
            let same = as_is.filter(|rest| rest.to_lowercase() == whole[length..]);
            String::from(same.unwrap_or(&whole[length..]))
        };
        let ends = whole.match_indices('\\').map(|(at, _)| at);
        let ends = ends.chain([whole.len()]).filter(|&at| at > 0);
        let found = ends.rev_find(&whole, &names)?;
        match found {
            (Name::Device(device, _), length) => {
                return Some((*device as *mut DeviceObject, rest_of(length)));
            }
            (Name::Link(target), length) => path = target.clone() + &rest_of(length),
        }
    }
    None
}

/// The longest start of the path that has a name.
trait LongestName {
    fn rev_find<'a>(
        self,
        whole: &str,
        names: &'a BTreeMap<String, Name>,
    ) -> Option<(&'a Name, usize)>;
}

impl<I: Iterator<Item = usize>> LongestName for I {
    fn rev_find<'a>(
        self,
        whole: &str,
        names: &'a BTreeMap<String, Name>,
    ) -> Option<(&'a Name, usize)> {
        let found = self.filter_map(|end| Some((names.get(&whole[..end])?, end)));
        found.max_by_key(|&(_, end)| end)
    }
}

pub unsafe extern "win64" fn create_link(
    link: *const UnicodeString,
    target: *const UnicodeString,
) -> Status {
    let (link, target) = unsafe { (super::layout::text(link), super::layout::text(target)) };
    add_name(&link, Name::Link(target)).map_or_else(|error| error, |()| Status::SUCCESS)
}

pub unsafe extern "win64" fn delete_link(link: *const UnicodeString) -> Status {
    let link = unsafe { super::layout::text(link) };
    remove_name(&link).map_or_else(|error| error, |()| Status::SUCCESS)
}

/// The same, for the kernel.
pub fn link(name: &str, target: &str) -> Result {
    add_name(name, Name::Link(target.into()))
}

pub fn unlink(name: &str) {
    // If it was not there, there is nothing to do.
    _ = remove_name(name);
}

// Devices.

/// Serializes the lists of devices and what they are attached to.
static DEVICES: SpinLock<()> = SpinLock::new(());

pub unsafe extern "win64" fn create_device(
    driver: *mut DriverObject,
    extension_size: u32,
    name: *const UnicodeString,
    kind: u32,
    characteristics: u32,
    exclusive: u8,
    result: *mut *mut DeviceObject,
) -> Status {
    const AUTOMATIC_NAME: u32 = 0x80;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let own = size_of::<DeviceObject>().next_multiple_of(16);
    let extension = (extension_size as usize).next_multiple_of(16);
    let whole = own + extension + size_of::<DeviceExtension>();
    let block = memory::allocate(whole, true);
    if block.is_null() {
        return Status::INSUFFICIENT_RESOURCES;
    }
    let device = block.cast::<DeviceObject>();
    unsafe {
        (*device).kind = DeviceObject::TYPE;
        (*device).size = (own + extension_size as usize).min(u16::MAX as usize) as u16;
        (*device).driver = driver;
        (*device).flags = DeviceObject::INITIALIZING;
        if exclusive != 0 {
            (*device).flags |= DeviceObject::EXCLUSIVE;
        }
        (*device).characteristics = characteristics;
        (*device).device_type = kind;
        (*device).stack_size = 1;
        (*device).sector_size = 512;
        if extension_size > 0 {
            (*device).extension = block.add(own) as u64;
        }
        initialize_queue(&raw mut (*device).device_queue);
        dispatcher::initialize_event((&raw mut (*device).lock).cast(), 1, 1);
        let more = block.add(own + extension).cast::<DeviceExtension>();
        ((*more).kind, (*more).device) = (13, device);
        (*device).object_extension = more;

        let name = match super::layout::text(name) {
            name if !name.is_empty() => name,
            _ if characteristics & AUTOMATIC_NAME != 0 => {
                alloc::format!(r"\Device\{:08x}", NEXT.fetch_add(1, Relaxed))
            }
            name => name,
        };
        if !name.is_empty()
            && let Err(error) = add_name(&name, Name::Device(device as u64, name.clone()))
        {
            memory::free(block);
            return error;
        }
        let _guard = DEVICES.lock();
        (*device).next = (*driver).device;
        (*driver).device = device;
        *result = device;
    }
    Status::SUCCESS
}

/// It goes away when nothing uses it.
pub unsafe extern "win64" fn delete_device(device: *mut DeviceObject) {
    super::stop_device_timer(device);
    let mut names = NAMES.lock();
    names.retain(|_, name| !matches!(name, Name::Device(one, _) if *one == device as u64));
    NAME_COUNT.store(names.len(), SeqCst);
    drop(names);
    let is_free = unsafe {
        let _guard = DEVICES.lock();
        let mut place = &raw mut (*(*device).driver).device;
        while !(*place).is_null() && *place != device {
            place = &raw mut (**place).next;
        }
        if *place == device {
            *place = (*device).next;
        }
        (*(*device).object_extension).is_deleted = true;
        (*device).references == 0
    };
    if is_free {
        unsafe { memory::free(device.cast()) };
    }
}

/// One more file or driver uses it.
unsafe fn use_device(device: *mut DeviceObject) {
    let _guard = DEVICES.lock();
    unsafe { (*device).references += 1 };
}

unsafe fn leave_device(device: *mut DeviceObject) {
    let is_free = unsafe {
        let _guard = DEVICES.lock();
        (*device).references -= 1;
        (*device).references == 0 && (*(*device).object_extension).is_deleted
    };
    if is_free {
        unsafe { memory::free(device.cast()) };
    }
}

/// Whether some program has that device open, or something of the kernel does.
///
/// # Safety
/// Both must exist, and the second one, be on top of the first.
pub unsafe fn is_open(device: *mut DeviceObject) -> bool {
    let _guard = DEVICES.lock();
    unsafe {
        let mut device = device;
        while !device.is_null() {
            // Whoever is on top counts as one.
            let own = i32::from(!(*device).attached.is_null());
            if (*device).references > own {
                return true;
            }
            device = (*device).attached;
        }
    }
    false
}

/// Whether some of its devices is in use.
///
/// # Safety
/// The driver must be loaded.
pub unsafe fn is_used(driver: *mut DriverObject) -> bool {
    let _guard = DEVICES.lock();
    unsafe {
        let mut device = (*driver).device;
        while !device.is_null() {
            if (*device).references > 0 {
                return true;
            }
            device = (*device).next;
        }
    }
    false
}

/// The devices of a driver.
///
/// # Safety
/// The driver must be loaded.
pub unsafe fn devices(driver: *mut DriverObject) -> Vec<*mut DeviceObject> {
    let mut found = Vec::new();
    let _guard = DEVICES.lock();
    unsafe {
        let mut device = (*driver).device;
        while !device.is_null() {
            found.push(device);
            device = (*device).next;
        }
    }
    found
}

pub unsafe extern "win64" fn attached_device(device: *mut DeviceObject) -> *mut DeviceObject {
    let _guard = DEVICES.lock();
    unsafe { top_of(device) }
}

unsafe fn top_of(mut device: *mut DeviceObject) -> *mut DeviceObject {
    unsafe {
        while !(*device).attached.is_null() {
            device = (*device).attached;
        }
    }
    device
}

/// `IoGetAttachedDeviceReference`: it is left with `ObDereferenceObject`.
pub unsafe extern "win64" fn attached_device_referred(
    device: *mut DeviceObject,
) -> *mut DeviceObject {
    unsafe {
        let top = attached_device(device);
        objects::reference(top as u64);
        top
    }
}

pub unsafe extern "win64" fn attach_device(
    own: *mut DeviceObject,
    target: *mut DeviceObject,
) -> *mut DeviceObject {
    let _guard = DEVICES.lock();
    unsafe {
        let below = top_of(target);
        if (*(*below).object_extension).is_deleted {
            return core::ptr::null_mut();
        }
        (*below).attached = own;
        (*below).references += 1;
        (*(*own).object_extension).below = below;
        (*own).stack_size = (*below).stack_size + 1;
        (*own).alignment = (*below).alignment;
        (*own).sector_size = (*below).sector_size;
        below
    }
}

pub unsafe extern "win64" fn attach_device_safe(
    own: *mut DeviceObject,
    target: *mut DeviceObject,
    result: *mut *mut DeviceObject,
) -> Status {
    unsafe {
        *result = attach_device(own, target);
        match (*result).is_null() {
            true => Status::NO_SUCH_DEVICE,
            false => Status::SUCCESS,
        }
    }
}

/// `IoAttachDevice`: by its name.
pub unsafe extern "win64" fn attach_device_by_name(
    own: *mut DeviceObject,
    name: *const UnicodeString,
    result: *mut *mut DeviceObject,
) -> Status {
    let name = unsafe { super::layout::text(name) };
    match find_device(&name) {
        Some((device, _)) => unsafe { attach_device_safe(own, device, result) },
        None => Status::OBJECT_NAME_NOT_FOUND,
    }
}

pub unsafe extern "win64" fn detach_device(target: *mut DeviceObject) {
    unsafe {
        {
            let _guard = DEVICES.lock();
            let above = (*target).attached;
            if above.is_null() {
                return;
            }
            (*(*above).object_extension).below = core::ptr::null_mut();
            (*target).attached = core::ptr::null_mut();
        }
        leave_device(target);
    }
}

pub unsafe extern "win64" fn lower_device(device: *mut DeviceObject) -> *mut DeviceObject {
    let _guard = DEVICES.lock();
    unsafe { (*(*device).object_extension).below }
}

/// `IoGetDeviceObjectPointer`: opens it, and keeps it so with the file.
pub unsafe extern "win64" fn device_pointer(
    name: *const UnicodeString,
    access: u32,
    file: *mut *mut FileObject,
    device: *mut *mut DeviceObject,
) -> Status {
    let name = unsafe { super::layout::text(name) };
    let how = Opening {
        access,
        ..Opening::default()
    };
    match open(&name, &how) {
        Some(Ok((handle, _))) => unsafe {
            *file = objects::refer(objects::Held::File(handle.file().clone())) as *mut FileObject;
            *device = attached_device((**file).device);
            Status::SUCCESS
        },
        Some(Err(error)) => error,
        None => Status::OBJECT_NAME_NOT_FOUND,
    }
}

pub unsafe extern "win64" fn related_device(file: *const FileObject) -> *mut DeviceObject {
    unsafe { attached_device((*file).device) }
}

// The queue of requests of a device, for those that attend them one by one.

pub unsafe extern "win64" fn initialize_queue(queue: *mut DeviceQueue) {
    const DEVICE_QUEUE: i16 = 20;
    unsafe {
        ((*queue).kind, (*queue).size) = (DEVICE_QUEUE, size_of::<DeviceQueue>() as i16);
        ListEntry::init(&raw mut (*queue).entries);
        ((*queue).lock, (*queue).is_busy) = (0, 0);
    }
}

static QUEUES: SpinLock<()> = SpinLock::new(());

/// Whether it had to wait. If not, the device was free and now it is not.
unsafe fn insert_with(
    queue: *mut DeviceQueue,
    entry: *mut DeviceQueueEntry,
    key: Option<u32>,
) -> u8 {
    let _guard = QUEUES.lock();
    unsafe {
        let head = &raw mut (*queue).entries;
        (*entry).key = key.unwrap_or(0);
        let was_busy = core::mem::replace(&mut (*queue).is_busy, 1);
        (*entry).is_inserted = was_busy;
        if was_busy != 0 {
            let mut place = (*head).previous;
            if let Some(key) = key {
                while place != head && (*place.cast::<DeviceQueueEntry>()).key > key {
                    place = (*place).previous;
                }
            }
            ListEntry::insert_after(place, entry.cast());
        }
        was_busy
    }
}

pub unsafe extern "win64" fn insert_queue(
    queue: *mut DeviceQueue,
    entry: *mut DeviceQueueEntry,
) -> u8 {
    unsafe { insert_with(queue, entry, None) }
}

pub unsafe extern "win64" fn insert_queue_by_key(
    queue: *mut DeviceQueue,
    entry: *mut DeviceQueueEntry,
    key: u32,
) -> u8 {
    unsafe { insert_with(queue, entry, Some(key)) }
}

/// The next one, or null and the device is free. With a key, the first one from it on.
unsafe fn take_next(queue: *mut DeviceQueue, key: Option<u32>) -> *mut DeviceQueueEntry {
    let _guard = QUEUES.lock();
    unsafe {
        let head = &raw mut (*queue).entries;
        if ListEntry::is_empty(head) {
            (*queue).is_busy = 0;
            return core::ptr::null_mut();
        }
        let mut found = (*head).next;
        if let Some(key) = key {
            let mut place = found;
            while place != head && (*place.cast::<DeviceQueueEntry>()).key < key {
                place = (*place).next;
            }
            if place != head {
                found = place;
            }
        }
        ListEntry::remove(found);
        let found = found.cast::<DeviceQueueEntry>();
        (*found).is_inserted = 0;
        found
    }
}

pub unsafe extern "win64" fn remove_queue(queue: *mut DeviceQueue) -> *mut DeviceQueueEntry {
    unsafe { take_next(queue, None) }
}

pub unsafe extern "win64" fn remove_queue_by_key(
    queue: *mut DeviceQueue,
    key: u32,
) -> *mut DeviceQueueEntry {
    unsafe { take_next(queue, Some(key)) }
}

pub unsafe extern "win64" fn remove_queue_entry(
    _queue: *mut DeviceQueue,
    entry: *mut DeviceQueueEntry,
) -> u8 {
    let _guard = QUEUES.lock();
    unsafe {
        let was_inserted = core::mem::take(&mut (*entry).is_inserted);
        if was_inserted != 0 {
            ListEntry::remove(entry.cast());
        }
        was_inserted
    }
}

/// Where a request has its place in the queue of the device: it shares it with the driver's four
/// words.
unsafe fn queue_entry(irp: *mut Irp) -> *mut DeviceQueueEntry {
    unsafe { (&raw mut (*irp).driver_context).cast() }
}

unsafe fn start_io(device: *mut DeviceObject, irp: *mut Irp) {
    unsafe {
        (*device).current_irp = irp;
        if let Some(routine) = (*(*device).driver).start_io {
            routine(device, irp);
        }
    }
}

pub unsafe extern "win64" fn start_packet(
    device: *mut DeviceObject,
    irp: *mut Irp,
    key: *const u32,
    cancel: Option<super::layout::Cancel>,
) {
    let before = dispatcher::raise_irql(cpu::DISPATCH_LEVEL.max(cpu::irql()));
    unsafe {
        if cancel.is_some() {
            set_cancel_routine(irp, cancel);
        }
        let queue = &raw mut (*device).device_queue;
        if insert_with(queue, queue_entry(irp), key.as_ref().copied()) == 0 {
            start_io(device, irp);
        }
    }
    dispatcher::lower_irql(before);
}

unsafe fn start_next(device: *mut DeviceObject, key: Option<u32>) {
    unsafe {
        (*device).current_irp = core::ptr::null_mut();
        let entry = take_next(&raw mut (*device).device_queue, key);
        if !entry.is_null() {
            let place = core::mem::offset_of!(Irp, driver_context);
            start_io(device, entry.byte_sub(place).cast());
        }
    }
}

pub unsafe extern "win64" fn start_next_packet(device: *mut DeviceObject, _cancelable: u8) {
    unsafe { start_next(device, None) };
}

pub unsafe extern "win64" fn start_next_packet_by_key(
    device: *mut DeviceObject,
    _cancelable: u8,
    key: u32,
) {
    unsafe { start_next(device, Some(key)) };
}

// Requests.

fn irp_size(stack: i8) -> usize {
    size_of::<Irp>() + stack.max(1) as usize * size_of::<StackLocation>()
}

/// # Safety
/// The request must be valid.
unsafe fn location(irp: *mut Irp, number: i8) -> *mut StackLocation {
    // SAFETY: they come after the request, and the first one is the last to be used.
    unsafe {
        irp.add(1)
            .cast::<StackLocation>()
            .offset(number as isize - 1)
    }
}

pub unsafe extern "win64" fn initialize_irp(irp: *mut Irp, size: u16, stack: i8) {
    unsafe {
        irp.cast::<u8>().write_bytes(0, size as usize);
        ((*irp).kind, (*irp).size) = (Irp::TYPE, size);
        ((*irp).stack_count, (*irp).current_location) = (stack, stack + 1);
        (*irp).stack = location(irp, stack + 1);
        ListEntry::init(&raw mut (*irp).thread_link);
    }
}

pub unsafe extern "win64" fn reuse_irp(irp: *mut Irp, status: Status) {
    unsafe {
        let (size, stack, allocation) = ((*irp).size, (*irp).stack_count, (*irp).allocation);
        initialize_irp(irp, size, stack);
        (*irp).allocation = allocation;
        (*irp).io_status.status = status;
    }
}

pub extern "win64" fn allocate_irp(stack: i8, _quota: u8) -> *mut Irp {
    let size = irp_size(stack);
    let irp = memory::allocate(size, false).cast::<Irp>();
    if !irp.is_null() {
        unsafe { initialize_irp(irp, size as u16, stack.max(1)) };
    }
    irp
}

pub extern "win64" fn size_of_irp(stack: i8) -> u16 {
    irp_size(stack) as u16
}

pub unsafe extern "win64" fn free_irp(irp: *mut Irp) {
    unsafe { memory::free(irp.cast()) };
}

/// What `tail` has in those of `IoBuildDeviceIoControlRequest` and `IoBuildSynchronousFsdRequest`,
/// which the kernel frees at the end. In its own ones it has the address of an `Operation`.
const BUILT: u64 = 1;

/// Copies on ending, for those that are built: from the request to who asked for it.
struct Copy {
    system: *mut u8,
    size: usize,
}

/// `IofCallDriver`. The driver's function takes the place of this one: what goes wrong inside is
/// seen by whoever called it, as in Windows.
#[unsafe(naked)]
pub unsafe extern "win64" fn call_driver(device: *mut DeviceObject, irp: *mut Irp) -> Status {
    core::arch::naked_asm!(
        "mov [rsp + 8], rcx",
        "mov [rsp + 16], rdx",
        "sub rsp, 40",
        "call {prepare}",
        "add rsp, 40",
        "mov rcx, [rsp + 8]",
        "mov rdx, [rsp + 16]",
        "jmp rax",
        prepare = sym prepare_call,
    )
}

unsafe extern "win64" fn prepare_call(device: *mut DeviceObject, irp: *mut Irp) -> u64 {
    unsafe {
        (*irp).current_location -= 1;
        assert!(
            (*irp).current_location > 0,
            "una petición de un controlador pasa por más dispositivos de los que caben \
             (NO_MORE_IRP_STACK_LOCATIONS)"
        );
        (*irp).stack = (*irp).stack.sub(1);
        let stack = (*irp).stack;
        (*stack).device = device;
        let routine = (*(*device).driver).major.get((*stack).major as usize);
        let routine = routine.copied().flatten().unwrap_or(refuse);
        routine as *const () as u64
    }
}

/// What a driver answers to what it does not say how to do.
pub unsafe extern "win64" fn refuse(_device: *mut DeviceObject, irp: *mut Irp) -> Status {
    unsafe {
        (*irp).io_status.status = Status::INVALID_DEVICE_REQUEST;
        (*irp).io_status.information = 0;
        complete_request(irp, 0);
    }
    Status::INVALID_DEVICE_REQUEST
}

/// `IofCompleteRequest`: goes back through the drivers that it went through, which may stop it on
/// the way.
pub unsafe extern "win64" fn complete_request(irp: *mut Irp, _boost: i8) {
    unsafe {
        assert!(
            (*irp).current_location <= (*irp).stack_count + 1,
            "un controlador termina dos veces la misma petición (MULTIPLE_IRP_COMPLETE_REQUESTS)"
        );
        while (*irp).current_location <= (*irp).stack_count {
            let stack = (*irp).stack;
            (*irp).pending_returned = (*stack).control & StackLocation::PENDING;
            (*irp).current_location += 1;
            (*irp).stack = stack.add(1);
            let has_more = (*irp).current_location <= (*irp).stack_count;
            let device = match has_more {
                true => (*(*irp).stack).device,
                false => core::ptr::null_mut(),
            };
            let status = (*irp).io_status.status;
            let wanted = match status.is_success() {
                true => StackLocation::INVOKE_ON_SUCCESS,
                false => StackLocation::INVOKE_ON_ERROR,
            };
            let cancelled = match (*irp).cancel {
                0 => 0,
                _ => StackLocation::INVOKE_ON_CANCEL,
            };
            let is_called = (*stack).control & (wanted | cancelled) != 0;
            let routine = (*stack).completion.filter(|_| is_called);
            let context = (*stack).context;
            stack.write(core::mem::zeroed());
            match routine {
                Some(routine) => {
                    if routine(device, irp, context) == Status::MORE_PROCESSING_REQUIRED {
                        return;
                    }
                }
                None if (*irp).pending_returned != 0 && has_more => {
                    (*(*irp).stack).control |= StackLocation::PENDING;
                }
                None => {}
            }
        }
        match (*irp).tail {
            // The driver that made it should have kept it.
            0 => free_mdls(irp),
            BUILT => finish_built(irp),
            operation => {
                let operation = Arc::from_raw(operation as *const Operation);
                super::when_possible(move || operation.finish());
            }
        }
    }
}

unsafe fn free_mdls(irp: *mut Irp) {
    unsafe {
        let mut mdl = core::mem::replace(&mut (*irp).mdl, core::ptr::null_mut());
        while !mdl.is_null() {
            let next = (*mdl).next;
            if (*mdl).flags & Mdl::LOCKED != 0 {
                memory::unlock_pages(mdl);
            }
            memory::free_mdl(mdl);
            mdl = next;
        }
    }
}

unsafe fn finish_built(irp: *mut Irp) {
    unsafe {
        let status = (*irp).io_status;
        let copy = Copy {
            system: (*irp).system_buffer as *mut u8,
            size: (*irp).overlay[0] as usize,
        };
        if !copy.system.is_null() {
            if copy.size > 0 && !status.status.is_failure() {
                let size = copy.size.min(status.information as usize);
                ((*irp).user_buffer as *mut u8).copy_from_nonoverlapping(copy.system, size);
            }
            memory::free(copy.system);
        }
        free_mdls(irp);
        if !(*irp).user_iosb.is_null() {
            *(*irp).user_iosb = status;
        }
        let event = (*irp).user_event;
        free_irp(irp);
        if !event.is_null() {
            dispatcher::set_event(event, 0, 0);
        }
    }
}

/// Gives the request the memory that a device wants for reading or writing.
unsafe fn give_buffer(
    irp: *mut Irp,
    device: *mut DeviceObject,
    buffer: u64,
    length: u32,
    is_write: bool,
) -> bool {
    unsafe {
        let flags = (*device).flags;
        (*irp).user_buffer = buffer;
        if length == 0 {
            return true;
        }
        if flags & DeviceObject::BUFFERED_IO != 0 {
            let system = memory::allocate(length as usize, true);
            if system.is_null() {
                return false;
            }
            (*irp).system_buffer = system as u64;
            match is_write {
                true => system.copy_from_nonoverlapping(buffer as *const u8, length as usize),
                false => (*irp).overlay[0] = length as u64,
            }
        } else if flags & DeviceObject::DIRECT_IO != 0 {
            let mdl = memory::allocate_mdl(buffer, length, 0, 0, irp);
            if mdl.is_null() {
                return false;
            }
            memory::build_mdl(mdl);
            (*mdl).flags |= Mdl::MAPPED;
        }
    }
    true
}

/// Asks a device of the kernel for something and waits, at most some milliseconds. `status` is what
/// there is if nobody says anything.
///
/// # Safety
/// The device must last until it ends, and `parameters` must be those of that kind of request.
pub unsafe fn ask(
    device: *mut DeviceObject,
    [major, minor]: [u8; 2],
    parameters: [u64; 4],
    status: Status,
    limit_ms: Option<u64>,
) -> Result<u64> {
    struct Waiting {
        event: Header,
        outcome: IoStatusBlock,
    }
    unsafe {
        // If it is no longer waited for, it stays there for the driver.
        let waiting = Box::into_raw(Box::new(core::mem::zeroed::<Waiting>()));
        let event = &raw mut (*waiting).event;
        dispatcher::initialize_event(event, waitable::NOTIFICATION_EVENT as u32, 0);
        let irp = allocate_irp((*device).stack_size, 0);
        if irp.is_null() {
            drop(Box::from_raw(waiting));
            return Err(Status::INSUFFICIENT_RESOURCES);
        }
        let stack = (*irp).stack.sub(1);
        ((*stack).major, (*stack).minor, (*stack).parameters) = (major, minor, parameters);
        (*irp).io_status.status = status;
        ((*irp).user_event, (*irp).user_iosb) = (event, &raw mut (*waiting).outcome);
        (*irp).thread = dispatcher::processor_thread();
        (*irp).tail = BUILT;
        super::enter(|| call_driver(device, irp));
        let limit = limit_ms.map(scheduler::deadline);
        if dispatcher::wait(&[event], false, false, limit) == Status::TIMEOUT {
            return Err(Status::TIMEOUT);
        }
        let waiting = Box::from_raw(waiting);
        waiting.outcome.status.ok()?;
        Ok(waiting.outcome.information)
    }
}

pub unsafe extern "win64" fn build_control_request(
    code: u32,
    device: *mut DeviceObject,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    internal: u8,
    event: *mut Header,
    io_status: *mut IoStatusBlock,
) -> *mut Irp {
    unsafe {
        let irp = allocate_irp((*device).stack_size, 0);
        if irp.is_null() {
            return irp;
        }
        let stack = (*irp).stack.sub(1);
        (*stack).major = match internal {
            0 => major::DEVICE_CONTROL,
            _ => major::INTERNAL_DEVICE_CONTROL,
        };
        (*stack).parameters = [output_size as u64, input_size as u64, code as u64, 0];
        let method = code & 3;
        if method == METHOD_NEITHER {
            (*stack).parameters[3] = input as u64;
            (*irp).user_buffer = output as u64;
        } else {
            let is_buffered = method == METHOD_BUFFERED;
            let size = match is_buffered {
                true => input_size.max(output_size),
                false => input_size,
            };
            if size > 0 {
                let system = memory::allocate(size as usize, true);
                if system.is_null() {
                    free_irp(irp);
                    return core::ptr::null_mut();
                }
                if !input.is_null() {
                    system.copy_from_nonoverlapping(input, input_size as usize);
                }
                (*irp).system_buffer = system as u64;
            }
            (*irp).user_buffer = output as u64;
            if is_buffered {
                (*irp).overlay[0] = output_size as u64;
            } else if output_size > 0 {
                let mdl = memory::allocate_mdl(output as u64, output_size, 0, 0, irp);
                if mdl.is_null() {
                    memory::free((*irp).system_buffer as *mut u8);
                    free_irp(irp);
                    return core::ptr::null_mut();
                }
                memory::build_mdl(mdl);
                (*mdl).flags |= Mdl::MAPPED;
            }
        }
        ((*irp).user_event, (*irp).user_iosb) = (event, io_status);
        (*irp).thread = dispatcher::processor_thread();
        (*irp).tail = BUILT;
        irp
    }
}

unsafe fn build_request(
    kind: u32,
    device: *mut DeviceObject,
    buffer: u64,
    length: u32,
    offset: *const i64,
    io_status: *mut IoStatusBlock,
) -> *mut Irp {
    unsafe {
        let irp = allocate_irp((*device).stack_size, 0);
        if irp.is_null() {
            return irp;
        }
        let stack = (*irp).stack.sub(1);
        (*stack).major = kind as u8;
        if kind == major::READ as u32 || kind == major::WRITE as u32 {
            let offset = offset.as_ref().map_or(0, |&offset| offset as u64);
            (*stack).parameters = [length as u64, 0, offset, 0];
            if !give_buffer(irp, device, buffer, length, kind == major::WRITE as u32) {
                memory::free((*irp).system_buffer as *mut u8);
                free_mdls(irp);
                free_irp(irp);
                return core::ptr::null_mut();
            }
        }
        (*irp).user_iosb = io_status;
        (*irp).thread = dispatcher::processor_thread();
        irp
    }
}

pub unsafe extern "win64" fn build_synchronous_request(
    kind: u32,
    device: *mut DeviceObject,
    buffer: u64,
    length: u32,
    offset: *const i64,
    event: *mut Header,
    io_status: *mut IoStatusBlock,
) -> *mut Irp {
    unsafe {
        let irp = build_request(kind, device, buffer, length, offset, io_status);
        if !irp.is_null() {
            ((*irp).user_event, (*irp).tail) = (event, BUILT);
        }
        irp
    }
}

pub unsafe extern "win64" fn build_asynchronous_request(
    kind: u32,
    device: *mut DeviceObject,
    buffer: u64,
    length: u32,
    offset: *const i64,
    io_status: *mut IoStatusBlock,
) -> *mut Irp {
    unsafe { build_request(kind, device, buffer, length, offset, io_status) }
}

pub unsafe extern "win64" fn set_completion_routine(
    _device: *mut DeviceObject,
    irp: *mut Irp,
    routine: Option<super::layout::Completion>,
    context: u64,
    on_success: u8,
    on_error: u8,
    on_cancel: u8,
) -> Status {
    unsafe {
        let stack = (*irp).stack.sub(1);
        ((*stack).completion, (*stack).context) = (routine, context);
        let on = |wanted: u8, flag: u8| if wanted != 0 { flag } else { 0 };
        (*stack).control = on(on_success, StackLocation::INVOKE_ON_SUCCESS)
            | on(on_error, StackLocation::INVOKE_ON_ERROR)
            | on(on_cancel, StackLocation::INVOKE_ON_CANCEL);
    }
    Status::SUCCESS
}

// Cancelling.

/// Whoever cancels a request holds it until the function of the driver releases it.
static mut CANCEL_LOCK: u64 = 0;

pub unsafe extern "win64" fn acquire_cancel_lock(before: *mut u8) {
    unsafe { *before = dispatcher::acquire_spin_lock(&raw mut CANCEL_LOCK) };
}

pub extern "win64" fn release_cancel_lock(before: u8) {
    unsafe { dispatcher::release_spin_lock(&raw mut CANCEL_LOCK, before) };
}

/// The drivers change it with one instruction of the processor.
unsafe fn cancel_routine<'a>(irp: *mut Irp) -> &'a AtomicPtr<()> {
    unsafe { AtomicPtr::from_ptr((&raw mut (*irp).cancel_routine).cast()) }
}

unsafe fn set_cancel_routine(irp: *mut Irp, routine: Option<super::layout::Cancel>) {
    let routine = routine.map_or(core::ptr::null_mut(), |routine| routine as *mut ());
    unsafe { cancel_routine(irp) }.store(routine, SeqCst);
}

pub unsafe extern "win64" fn cancel_irp(irp: *mut Irp) -> u8 {
    let mut before = 0;
    unsafe {
        acquire_cancel_lock(&mut before);
        AtomicU8::from_ptr(&raw mut (*irp).cancel).store(1, SeqCst);
        let routine = cancel_routine(irp).swap(core::ptr::null_mut(), SeqCst);
        if routine.is_null() {
            release_cancel_lock(before);
            return 0;
        }
        (*irp).cancel_irql = before;
        let routine: super::layout::Cancel = core::mem::transmute(routine);
        let place = (*irp).current_location.min((*irp).stack_count);
        routine((*location(irp, place)).device, irp);
    }
    1
}

/// For those that keep requests without a queue of theirs. `false` if it has already been cancelled.
///
/// # Safety
/// The request must be valid, and belong to the caller.
pub unsafe fn allow_cancel(irp: *mut Irp, routine: super::layout::Cancel) -> bool {
    unsafe {
        set_cancel_routine(irp, Some(routine));
        let is_cancelled = AtomicU8::from_ptr(&raw mut (*irp).cancel).load(SeqCst) != 0;
        // If it is no longer there, whoever cancels it has seen it.
        !is_cancelled || !forbid_cancel(irp)
    }
}

/// `false` if someone is already cancelling it.
///
/// # Safety
/// As in `allow_cancel`.
pub unsafe fn forbid_cancel(irp: *mut Irp) -> bool {
    let before = unsafe { cancel_routine(irp) }.swap(core::ptr::null_mut(), SeqCst);
    !before.is_null()
}

/// One more name for a device. They go away with it.
///
/// # Safety
/// The device must exist.
pub unsafe fn name_device(name: &str, device: *mut DeviceObject) -> Result {
    add_name(name, Name::Device(device as u64, name.into()))
}

// What the programs ask for.

pub const METHOD_BUFFERED: u32 = 0;
pub const METHOD_IN_DIRECT: u32 = 1;
pub const METHOD_NEITHER: u32 = 3;

/// How something is opened, as in `NtCreateFile`.
#[derive(Default)]
pub struct Opening {
    pub access: u32,
    pub attributes: u32,
    pub share: u32,
    pub disposition: u32,
    pub options: u32,
}

/// An open device. The driver knows the first part.
#[repr(C)]
pub struct DeviceFile {
    pub object: FileObject,
    pub access: u32,
    options: u32,
    /// The driver has accepted it: it has to be told that it closes.
    is_open: AtomicBool,
    pub link: Link,
    /// Active when an operation without an event of its own has ended.
    pub done: Arc<Event>,
    name: Vec<u16>,
}

// SAFETY: the driver answers for what it changes there.
unsafe impl Send for DeviceFile {}
// SAFETY: as above.
unsafe impl Sync for DeviceFile {}

/// What the handles have: when the last one closes, the driver is told, although something may still
/// be using the file.
pub struct DeviceHandle(Arc<DeviceFile>);

impl DeviceHandle {
    pub fn file(&self) -> &Arc<DeviceFile> {
        &self.0
    }
}

impl Drop for DeviceHandle {
    fn drop(&mut self) {
        if self.0.is_open.load(SeqCst) {
            _ = self.0.simple(major::CLEANUP);
            cancel(&self.0, |_| true);
        }
    }
}

impl Drop for DeviceFile {
    fn drop(&mut self) {
        let device = self.object.device;
        if *self.is_open.get_mut() {
            // The driver sees it by its address, which is still this one, but nobody can keep it.
            let request = Request::new(major::CLOSE);
            // SAFETY: the device lasts until `leave_device`.
            unsafe { run_closing(device, &mut self.object, request) };
        }
        // SAFETY: `open` counted this file.
        unsafe { leave_device(device) };
        super::file_closed();
    }
}

/// What is asked of a device.
pub struct Request {
    major: u8,
    parameters: [u64; 4],
    /// What the driver receives in the memory of the kernel.
    system: Option<Vec<u8>>,
    /// The same with a description, and the address that it has for the program.
    direct: Option<(Vec<u8>, u64)>,
    user_buffer: u64,
    /// Where what comes back goes, and how much fits.
    output: Option<(u64, usize)>,
}

impl Request {
    pub fn new(major: u8) -> Self {
        Self {
            major,
            parameters: [0; 4],
            system: None,
            direct: None,
            user_buffer: 0,
            output: None,
        }
    }
}

fn buffer(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let error = Status::INSUFFICIENT_RESOURCES;
    data.try_reserve_exact(size).map_err(|_| error)?;
    data.resize(size, 0);
    Ok(data)
}

/// Memory with the same place inside its page as that of the program, and where it starts.
fn aligned(address: u64, size: usize) -> Result<(Vec<u8>, usize)> {
    const PAGE: usize = PAGE_SIZE as usize;
    let data = buffer(size + 2 * PAGE)?;
    let start = data.as_ptr() as usize;
    let place = start.next_multiple_of(PAGE) + address as usize % PAGE;
    Ok((data, place - start))
}

/// How an operation has ended.
struct Outcome {
    status: Status,
    information: u64,
}

/// A request of a program, until it ends.
pub struct Operation {
    irp: AtomicPtr<Irp>,
    file: Option<Arc<DeviceFile>>,
    process: Option<Arc<Process>>,
    thread: Option<Arc<UserThread>>,
    io_status: u64,
    /// Its memory. The driver uses it through the addresses of the request.
    system: Option<Vec<u8>>,
    direct: Option<(Vec<u8>, usize, u32)>,
    output: Option<(u64, usize)>,
    ended: AtomicBool,
    state: Mutex<State>,
}

enum State {
    /// Whoever asked for it still has to look.
    Running,
    /// They no longer wait: they are told this way.
    Left(Completion),
    Ended(Outcome),
    Taken,
}

// SAFETY: the memory of the request is only touched through its address, and belongs to this.
unsafe impl Send for Operation {}
// SAFETY: as above.
unsafe impl Sync for Operation {}

static IN_FLIGHT: Mutex<Vec<Arc<Operation>>> = Mutex::new(Vec::new());

impl Drop for Operation {
    fn drop(&mut self) {
        let irp = *self.irp.get_mut();
        // SAFETY: it was made here, and nobody else has it any more.
        unsafe {
            free_mdls(irp);
            free_irp(irp);
        }
    }
}

impl Operation {
    fn key(&self) -> usize {
        self.ended.as_ptr() as usize
    }

    /// The driver has ended it. It runs where it is possible to wait.
    fn finish(self: Arc<Self>) {
        IN_FLIGHT.lock().retain(|one| !Arc::ptr_eq(one, &self));
        // SAFETY: the driver no longer touches it.
        let status = unsafe { (*self.irp.load(SeqCst)).io_status };
        let mut outcome = Outcome {
            status: status.status,
            information: status.information,
        };
        if !outcome.status.is_failure()
            && let Err(error) = self.give_back(outcome.information)
        {
            outcome.status = error;
        }
        if let Some(event) = self.file.as_ref().map(|file| &file.done) {
            event.set(true);
        }
        let mut state = self.state.lock();
        match core::mem::replace(&mut *state, State::Taken) {
            State::Left(completion) => {
                drop(state);
                // If the process no longer exists, there is nobody to tell.
                _ = completion.finish(outcome.status, outcome.information);
            }
            _ => {
                *state = State::Ended(outcome);
                drop(state);
                self.ended.store(true, SeqCst);
                scheduler::wake(self.key());
            }
        }
    }

    /// Takes to the program what the driver has left.
    fn give_back(&self, information: u64) -> Result {
        let (Some(process), Some((address, room))) = (&self.process, self.output) else {
            return Ok(());
        };
        let data = match (&self.direct, &self.system) {
            // The driver does not always say how much: all of it goes, as if it were the same.
            (Some((data, start, length)), _) => &data[*start..*start + *length as usize],
            (None, Some(data)) => &data[..data.len().min(room).min(information as usize)],
            _ => return Ok(()),
        };
        if data.is_empty() {
            return Ok(());
        }
        // SAFETY: the driver has finished writing there.
        let data = unsafe { core::slice::from_raw_parts(data.as_ptr(), data.len()) };
        process.space.lock().write(address, data)
    }

    fn cancel(&self) -> bool {
        // SAFETY: the request lasts as long as this does.
        super::enter(|| unsafe { cancel_irp(self.irp.load(SeqCst)) != 0 })
    }

    fn take(&self) -> Option<Outcome> {
        let mut state = self.state.lock();
        match core::mem::replace(&mut *state, State::Taken) {
            State::Ended(outcome) => Some(outcome),
            other => {
                *state = other;
                None
            }
        }
    }

    /// Waits for its end. If the thread is told to end, or to give up, it cancels it.
    fn wait(&self) -> Outcome {
        /// How long a driver that does not let go is waited for once the program has ended.
        const PATIENCE_MS: u64 = 5000;
        let key = self.key();
        let guard = self.thread.as_ref().map(|thread| thread.wait_io(key));
        let gives_up = || {
            let is_doomed = self
                .thread
                .as_ref()
                .is_some_and(|thread| thread.is_doomed());
            is_doomed || guard.as_ref().is_some_and(|guard| guard.is_cancelled())
        };
        let mut limit = None;
        loop {
            if let Some(outcome) = self.take() {
                return outcome;
            }
            if limit.is_none() && gives_up() {
                self.cancel();
                limit = Some(scheduler::deadline(PATIENCE_MS));
            }
            if limit.is_some_and(|limit| scheduler::ticks() >= limit) {
                let is_doomed = self
                    .thread
                    .as_ref()
                    .is_some_and(|thread| thread.is_doomed());
                if is_doomed {
                    return Outcome {
                        status: Status::CANCELLED,
                        information: 0,
                    };
                }
                limit = Some(u64::MAX);
            }
            scheduler::block(WaitFor::Key(key), limit, || {
                !self.ended.load(SeqCst) && (limit.is_some() || !gives_up())
            });
        }
    }
}

/// Cancels the operations of that file that are chosen. Returns whether there was any.
pub fn cancel(file: &Arc<DeviceFile>, choose: impl Fn(&Operation) -> bool) -> bool {
    let found: Vec<_> = {
        let in_flight = IN_FLIGHT.lock();
        let own = in_flight.iter().filter(|operation| {
            let is_own = operation
                .file
                .as_ref()
                .is_some_and(|own| Arc::ptr_eq(own, file));
            is_own && choose(operation)
        });
        own.cloned().collect()
    };
    found.iter().for_each(|operation| _ = operation.cancel());
    !found.is_empty()
}

/// A thread of a program has ended: what it had asked for is cancelled.
pub fn thread_ended(thread: &Arc<UserThread>) {
    if NAME_COUNT.load(SeqCst) == 0 {
        return;
    }
    let found: Vec<_> = {
        let in_flight = IN_FLIGHT.lock();
        let own = in_flight.iter().filter(|operation| {
            let own = operation.thread.as_ref();
            own.is_some_and(|own| Arc::ptr_eq(own, thread))
        });
        own.cloned().collect()
    };
    found.iter().for_each(|operation| _ = operation.cancel());
}

/// Makes the request. The file is only missing when it is closing.
fn prepare(
    device: *mut DeviceObject,
    object: *mut FileObject,
    file: Option<Arc<DeviceFile>>,
    request: Request,
    io_status: u64,
) -> Result<Arc<Operation>> {
    let thread = scheduler::current_thread();
    // SAFETY: the device lasts as long as the file.
    let irp = allocate_irp(unsafe { (*device).stack_size }, 0);
    if irp.is_null() {
        return Err(Status::INSUFFICIENT_RESOURCES);
    }
    let direct = request.direct.map(|(data, address)| {
        let length = (data.len() - 2 * PAGE_SIZE as usize) as u32;
        let base = data.as_ptr() as u64;
        let start = base.next_multiple_of(PAGE_SIZE) + address % PAGE_SIZE - base;
        (data, start as usize, length, address)
    });
    let system = request.system;
    // SAFETY: the request is new, and what it points to lasts as long as the operation.
    unsafe {
        if let Some((data, start, length, address)) = &direct {
            let mdl = memory::allocate_mdl(*address, *length, 0, 0, irp);
            if mdl.is_null() {
                free_irp(irp);
                return Err(Status::INSUFFICIENT_RESOURCES);
            }
            let mapped = data.as_ptr().add(*start) as u64;
            memory::set_mapped(mdl, mapped, Mdl::MAPPED | Mdl::NONPAGED_POOL);
        }
        if let Some(data) = &system {
            (*irp).system_buffer = data.as_ptr() as u64;
        }
        (*irp).user_buffer = request.user_buffer;
        (*irp).requestor_mode = thread.is_some() as u8;
        (*irp).thread = dispatcher::processor_thread();
        (*irp).file = object;
        let stack = (*irp).stack.sub(1);
        (*stack).major = request.major;
        (*stack).parameters = request.parameters;
        ((*stack).device, (*stack).file) = (device, object);
    }
    let operation = Arc::new(Operation {
        irp: AtomicPtr::new(irp),
        file,
        process: thread.as_ref().map(|thread| thread.process.clone()),
        thread,
        io_status,
        system,
        direct: direct.map(|(data, start, length, _)| (data, start, length)),
        output: request.output,
        ended: AtomicBool::new(false),
        state: Mutex::new(State::Running),
    });
    // SAFETY: `complete_request` takes this reference back.
    unsafe { (*irp).tail = Arc::into_raw(operation.clone()) as u64 };
    IN_FLIGHT.lock().push(operation.clone());
    Ok(operation)
}

/// Takes it to the driver. It has ended if what comes back is not `PENDING`.
fn send(device: *mut DeviceObject, operation: &Operation) -> Status {
    let irp = operation.irp.load(SeqCst);
    // SAFETY: the device lasts as long as the file, and the request was made for it.
    super::enter(|| unsafe { call_driver(device, irp) })
}

unsafe fn run_closing(device: *mut DeviceObject, object: *mut FileObject, request: Request) {
    let top = unsafe { attached_device(device) };
    if let Ok(operation) = prepare(top, object, None, request, 0) {
        send(top, &operation);
        operation.wait();
    }
}

impl DeviceFile {
    fn is_synchronous(&self) -> bool {
        self.options & file::SYNCHRONOUS_ANY != 0
    }

    fn device(&self) -> *mut DeviceObject {
        // SAFETY: it lasts as long as the file.
        unsafe { attached_device(self.object.device) }
    }

    fn object_pointer(self: &Arc<Self>) -> *mut FileObject {
        Arc::as_ptr(self).cast_mut().cast()
    }

    /// Something with nothing to give or to receive.
    fn simple(self: &Arc<Self>, major: u8) -> Result<u64> {
        self.run(Request::new(major))
    }

    /// Asks for something and waits for it.
    pub fn run(self: &Arc<Self>, request: Request) -> Result<u64> {
        let device = self.device();
        let own = Some(self.clone());
        let operation = prepare(device, self.object_pointer(), own, request, 0)?;
        send(device, &operation);
        let outcome = operation.wait();
        outcome.status.ok().map(|_| outcome.information)
    }

    /// Asks for something on behalf of a program, which wants to know how it ends with
    /// `completion`. Returns what the call has to answer.
    pub fn start(self: &Arc<Self>, request: Request, completion: Completion) -> Result<Status> {
        let device = self.device();
        let own = Some(self.clone());
        let is_transfer = matches!(request.major, major::READ | major::WRITE);
        let offset = request.parameters[2];
        let at = completion.io_status;
        let operation = prepare(device, self.object_pointer(), own, request, at)?;
        self.done.set(false);
        completion.start()?;
        send(device, &operation);
        if !self.is_synchronous() {
            // If it has not ended yet, it is not waited for.
            let mut state = operation.state.lock();
            if matches!(*state, State::Running) {
                *state = State::Left(completion);
                return Ok(Status::PENDING);
            }
        }
        let Outcome {
            status,
            information,
        } = operation.wait();
        match status.is_failure() {
            true => {
                // Whoever waits for its event has to learn that there is nothing to wait for.
                if let Some(event) = &completion.event {
                    event.set(true);
                }
                Err(status)
            }
            false => {
                if self.is_synchronous() && is_transfer {
                    self.set_position(offset + information);
                }
                completion.finish_early(status, information)
            }
        }
    }

    /// The request to read or write there, as the device wants it.
    pub fn transfer(
        &self,
        process: &Process,
        is_write: bool,
        (address, length): (u64, u32),
        offset: u64,
    ) -> Result<Request> {
        // SAFETY: the device lasts as long as the file.
        let flags = unsafe { (*self.device()).flags };
        let mut request = Request::new(match is_write {
            true => major::WRITE,
            false => major::READ,
        });
        request.parameters = [length as u64, 0, offset, 0];
        request.user_buffer = address;
        if length == 0 {
            return Ok(request);
        }
        if flags & (DeviceObject::BUFFERED_IO | DeviceObject::DIRECT_IO) == 0 {
            return Ok(request);
        }
        let is_buffered = flags & DeviceObject::BUFFERED_IO != 0;
        let (mut data, start) = match is_buffered {
            true => (buffer(length as usize)?, 0),
            false => aligned(address, length as usize)?,
        };
        let part = &mut data[start..start + length as usize];
        if is_write || !is_buffered {
            process.space.lock().read(address, part)?;
        }
        if !is_write {
            request.output = Some((address, length as usize));
        }
        match is_buffered {
            true => request.system = Some(data),
            false => request.direct = Some((data, address)),
        }
        Ok(request)
    }

    /// The request of `NtDeviceIoControlFile`.
    pub fn control(
        &self,
        process: &Process,
        code: u32,
        (input, input_size): (u64, u32),
        (output, output_size): (u64, u32),
    ) -> Result<Request> {
        const NEEDS_READ: u32 = 1 << 14;
        const NEEDS_WRITE: u32 = 1 << 15;
        let may = |flag: u32, right: u32| code & flag == 0 || self.access & right != 0;
        if !may(NEEDS_READ, file::READ_DATA) || !may(NEEDS_WRITE, file::WRITE_DATA) {
            return Err(Status::ACCESS_DENIED);
        }
        let mut request = Request::new(major::DEVICE_CONTROL);
        request.parameters = [output_size as u64, input_size as u64, code as u64, 0];
        request.user_buffer = output;
        let method = code & 3;
        if method == METHOD_NEITHER {
            request.parameters[3] = input;
            return Ok(request);
        }
        let size = match method {
            METHOD_BUFFERED => input_size.max(output_size),
            _ => input_size,
        };
        if size > 0 {
            let mut data = buffer(size as usize)?;
            let part = &mut data[..input_size as usize];
            if !part.is_empty() {
                process.space.lock().read(input, part)?;
            }
            request.system = Some(data);
        }
        if output_size > 0 {
            if method != METHOD_BUFFERED {
                let (mut data, start) = aligned(output, output_size as usize)?;
                let part = &mut data[start..start + output_size as usize];
                process.space.lock().read(output, part)?;
                request.direct = Some((data, output));
            }
            if method != METHOD_IN_DIRECT {
                request.output = Some((output, output_size as usize));
            }
        }
        Ok(request)
    }

    fn position_place(&self) -> &AtomicU64 {
        // SAFETY: the driver may change it too, with one instruction.
        unsafe { AtomicU64::from_ptr((&raw const self.object.position).cast_mut().cast()) }
    }

    /// Where whoever does not say it reads or writes.
    pub fn position(&self) -> u64 {
        self.position_place().load(SeqCst)
    }

    pub fn set_position(&self, new: u64) {
        self.position_place().store(new, SeqCst);
    }

    /// What `NtQueryInformationFile` asks of the driver: at most `size` bytes.
    pub fn query(self: &Arc<Self>, class: u32, size: u32) -> Result<Vec<u8>> {
        let mut request = Request::new(major::QUERY_INFORMATION);
        request.parameters = [size as u64, class as u64, 0, 0];
        self.run_with_buffer(request, buffer(size as usize)?)
    }

    pub fn set(self: &Arc<Self>, class: u32, data: Vec<u8>) -> Result {
        let mut request = Request::new(major::SET_INFORMATION);
        request.parameters = [data.len() as u64, class as u64, 0, 0];
        self.run_with_buffer(request, data).map(drop)
    }

    fn run_with_buffer(self: &Arc<Self>, mut request: Request, data: Vec<u8>) -> Result<Vec<u8>> {
        request.system = Some(data);
        let device = self.device();
        let own = Some(self.clone());
        let operation = prepare(device, self.object_pointer(), own, request, 0)?;
        send(device, &operation);
        let outcome = operation.wait();
        outcome.status.ok()?;
        let data = operation.system.as_deref().unwrap_or_default();
        Ok(data[..data.len().min(outcome.information as usize)].to_vec())
    }

    pub fn flush(self: &Arc<Self>) -> Result {
        self.simple(major::FLUSH).map(drop)
    }

    /// For kernel requests: with addresses of the kernel.
    pub fn control_from_kernel(
        self: &Arc<Self>,
        code: u32,
        input: &[u8],
        output: &mut [u8],
    ) -> Result<u64> {
        let device = self.device();
        // SAFETY: both last until it ends, because it is waited for here.
        unsafe {
            let mut event: Header = core::mem::zeroed();
            dispatcher::initialize_event(&mut event, waitable::NOTIFICATION_EVENT as u32, 0);
            let mut io_status: IoStatusBlock = core::mem::zeroed();
            let irp = build_control_request(
                code,
                device,
                input.as_ptr(),
                input.len() as u32,
                output.as_mut_ptr(),
                output.len() as u32,
                0,
                &mut event,
                &mut io_status,
            );
            if irp.is_null() {
                return Err(Status::INSUFFICIENT_RESOURCES);
            }
            (*(*irp).stack.sub(1)).file = self.object_pointer();
            let mut status = super::enter(|| call_driver(device, irp));
            if status == Status::PENDING {
                dispatcher::wait(&[&raw mut event], false, false, None);
                status = io_status.status;
            }
            status.ok().map(|_| io_status.information)
        }
    }

    /// What kind of device it is, and what it is like.
    pub fn kind(&self) -> (u32, u32) {
        // SAFETY: the device lasts as long as the file.
        unsafe {
            let device = self.object.device;
            ((*device).device_type, (*device).characteristics)
        }
    }
}

impl Operation {
    pub fn is(&self, process: &Process, io_status: u64) -> bool {
        let is_own = self
            .process
            .as_ref()
            .is_some_and(|own| own.id == process.id);
        is_own && (io_status == 0 || io_status == self.io_status)
    }
}

/// The rights that the general ones mean.
fn expand(access: u32) -> u32 {
    let mut own = access & 0x0FFF_FFFF;
    if access & (file::GENERIC_READ | file::GENERIC_ALL) != 0 {
        own |= file::READ_DATA | file::READ_ATTRIBUTES;
    }
    if access & (file::GENERIC_WRITE | file::GENERIC_ALL) != 0 {
        own |= file::WRITE_DATA | file::APPEND_DATA | file::WRITE_ATTRIBUTES;
    }
    own
}

/// Opens the device that has that path, if there is one. The number is what it says that it has
/// done.
pub fn open(path: &str, how: &Opening) -> Option<Result<(Arc<DeviceHandle>, u64)>> {
    let (device, rest) = find_device(path)?;
    Some(open_device(device, &rest, how))
}

fn open_device(
    device: *mut DeviceObject,
    rest: &str,
    how: &Opening,
) -> Result<(Arc<DeviceHandle>, u64)> {
    // Programs that are not trusted (`security`) do not reach the drivers.
    crate::security::require(comun::nt::integrity::MEDIUM)?;
    // SAFETY: it had a name, and deleting it takes the names away first.
    unsafe {
        if super::is_ending((*device).driver) {
            return Err(Status::NO_SUCH_DEVICE);
        }
        let _guard = DEVICES.lock();
        let is_taken = (*device).flags & DeviceObject::EXCLUSIVE != 0 && (*device).references > 0;
        if is_taken || (*(*device).object_extension).is_deleted {
            return Err(Status::ACCESS_DENIED);
        }
        (*device).references += 1;
    }
    let access = expand(how.access);
    let has = |right: u32| (access & right != 0) as u8;
    let mut name: Vec<u16> = rest.encode_utf16().collect();
    let length = name.len() as u16 * 2;
    name.push(0);
    let mut event = Header {
        kind: waitable::NOTIFICATION_EVENT,
        absolute: 0,
        size: (size_of::<Header>() / 4) as u8,
        inserted: 0,
        signaled: 0,
        waiters: ListEntry::NONE,
    };
    let lock = Header {
        kind: waitable::SYNCHRONIZATION_EVENT,
        ..event
    };
    event.signaled = 0;
    let is_synchronous = how.options & file::SYNCHRONOUS_ANY != 0;
    let object = FileObject {
        kind: FileObject::TYPE,
        size: size_of::<FileObject>() as i16,
        device,
        vpb: 0,
        context: [0; 2],
        section: 0,
        cache: 0,
        final_status: Status::SUCCESS,
        related: core::ptr::null_mut(),
        lock_operation: 0,
        delete_pending: 0,
        read_access: has(file::READ_DATA),
        write_access: has(file::WRITE_DATA),
        delete_access: has(file::DELETE),
        shared: [1, 2, 4].map(|flag| (how.share & flag != 0) as u8),
        flags: if is_synchronous {
            FileObject::SYNCHRONOUS
        } else {
            0
        },
        name: UnicodeString {
            length,
            maximum_length: length + 2,
            buffer: name.as_mut_ptr(),
        },
        position: 0,
        waiters: 0,
        busy: 0,
        last_lock: 0,
        lock,
        event,
        completion: 0,
        irp_lock: 0,
        irps: ListEntry::NONE,
        extension: 0,
    };
    let opened = Arc::new(DeviceFile {
        object,
        access,
        options: how.options,
        is_open: AtomicBool::new(false),
        link: Link::new(),
        done: Arc::new(Event::new(true, false)),
        name,
    });
    debug_assert!(opened.name.len() * 2 == length as usize + 2);

    /// `IO_SECURITY_CONTEXT`.
    #[repr(C)]
    struct Context {
        quality: u64,
        state: u64,
        access: u32,
        options: u32,
    }
    let context = Context {
        quality: 0,
        state: 0,
        access,
        options: how.options,
    };
    let mut request = Request::new(major::CREATE);
    request.parameters = [
        &raw const context as u64,
        (how.options & 0xFF_FFFF | how.disposition << 24) as u64,
        how.attributes as u16 as u64 | (how.share as u16 as u64) << 16,
        0,
    ];
    let information = opened.run(request)?;
    opened.is_open.store(true, SeqCst);
    Ok((Arc::new(DeviceHandle(opened)), information))
}

/// Tells a device that the machine is about to be turned off.
///
/// # Safety
/// The device must exist.
pub unsafe fn tell_shutdown(device: *mut DeviceObject) {
    unsafe {
        use_device(device);
        run_closing(device, core::ptr::null_mut(), Request::new(major::SHUTDOWN));
        leave_device(device);
    }
}

/// Of a request, the process that made it.
pub unsafe extern "win64" fn requestor_process(irp: *const Irp) -> u64 {
    let tail = unsafe { (*irp).tail };
    if tail > BUILT {
        // SAFETY: it is one of the kernel, which lasts as long as the request.
        let operation = unsafe { &*(tail as *const Operation) };
        if let Some(process) = &operation.process {
            return Arc::as_ptr(process) as u64;
        }
    }
    objects::system_process()
}

pub unsafe extern "win64" fn requestor_process_id(irp: *const Irp) -> u32 {
    objects::process_id(unsafe { requestor_process(irp) }) as u32
}

/// `IoIs32bitProcess`: there are none.
pub extern "win64" fn is_32_bit_process(_irp: *const Irp) -> u8 {
    0
}

// `IO_REMOVE_LOCK`: whoever takes the device away waits for those that use it.

#[repr(C)]
pub struct RemoveLock {
    is_removed: u8,
    count: AtomicI32,
    event: Header,
}

pub unsafe extern "win64" fn initialize_remove_lock(
    lock: *mut RemoveLock,
    _tag: u32,
    _minutes: u32,
    _high: u32,
    _size: u32,
) {
    unsafe {
        ((*lock).is_removed, (*lock).count) = (0, AtomicI32::new(1));
        dispatcher::initialize_event(&raw mut (*lock).event, 1, 0);
    }
}

pub unsafe extern "win64" fn acquire_remove_lock(
    lock: *mut RemoveLock,
    _tag: u64,
    _file: u64,
    _line: u32,
    _size: u32,
) -> Status {
    unsafe {
        (*lock).count.fetch_add(1, SeqCst);
        if AtomicU8::from_ptr(&raw mut (*lock).is_removed).load(SeqCst) != 0 {
            release_remove_lock(lock, 0, 0);
            return Status::DELETE_PENDING;
        }
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn release_remove_lock(lock: *mut RemoveLock, _tag: u64, _size: u32) {
    unsafe {
        if (*lock).count.fetch_sub(1, SeqCst) == 1 {
            dispatcher::set_event(&raw mut (*lock).event, 0, 0);
        }
    }
}

pub unsafe extern "win64" fn release_remove_lock_and_wait(
    lock: *mut RemoveLock,
    tag: u64,
    size: u32,
) {
    unsafe {
        AtomicU8::from_ptr(&raw mut (*lock).is_removed).store(1, SeqCst);
        // Its own and that of the start.
        release_remove_lock(lock, tag, size);
        if (*lock).count.fetch_sub(1, SeqCst) > 1 {
            dispatcher::wait(&[&raw mut (*lock).event], false, false, None);
        }
    }
}

// `IO_CSQ`: a queue of the driver whose requests can be cancelled without its having to care.

type CsqInsert = unsafe extern "win64" fn(*mut Csq, *mut Irp);
type CsqInsertWith = unsafe extern "win64" fn(*mut Csq, *mut Irp, u64) -> Status;
type CsqPeek = unsafe extern "win64" fn(*mut Csq, *mut Irp, u64) -> *mut Irp;
type CsqAcquire = unsafe extern "win64" fn(*mut Csq, *mut u8);
type CsqRelease = unsafe extern "win64" fn(*mut Csq, u8);

#[repr(C)]
pub struct Csq {
    kind: u32,
    insert: u64,
    remove: CsqInsert,
    peek: CsqPeek,
    acquire: CsqAcquire,
    release: CsqRelease,
    complete_cancelled: CsqInsert,
    reserved: u64,
}

#[repr(C)]
pub struct CsqContext {
    kind: u32,
    irp: *mut Irp,
    queue: *mut Csq,
}

const CSQ_CONTEXT: u32 = 1;
const CSQ: u32 = 2;
const CSQ_WITH_ANSWER: u32 = 3;
/// Which of the four words of the driver is used, as in Windows.
const CSQ_PLACE: usize = 3;

#[expect(
    clippy::too_many_arguments,
    reason = "they are those of the function of Windows"
)]
unsafe fn initialize_csq_as(
    kind: u32,
    queue: *mut Csq,
    insert: u64,
    remove: CsqInsert,
    peek: CsqPeek,
    acquire: CsqAcquire,
    release: CsqRelease,
    complete_cancelled: CsqInsert,
) -> Status {
    unsafe {
        queue.write(Csq {
            kind,
            insert,
            remove,
            peek,
            acquire,
            release,
            complete_cancelled,
            reserved: 0,
        });
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn initialize_csq(
    queue: *mut Csq,
    insert: u64,
    remove: CsqInsert,
    peek: CsqPeek,
    acquire: CsqAcquire,
    release: CsqRelease,
    complete: CsqInsert,
) -> Status {
    unsafe { initialize_csq_as(CSQ, queue, insert, remove, peek, acquire, release, complete) }
}

pub unsafe extern "win64" fn initialize_csq_ex(
    queue: *mut Csq,
    insert: u64,
    remove: CsqInsert,
    peek: CsqPeek,
    acquire: CsqAcquire,
    release: CsqRelease,
    complete: CsqInsert,
) -> Status {
    let kind = CSQ_WITH_ANSWER;
    unsafe {
        initialize_csq_as(
            kind, queue, insert, remove, peek, acquire, release, complete,
        )
    }
}

/// The queue of a request, which has there the queue itself or what identifies it.
unsafe fn csq_of(irp: *mut Irp) -> (*mut Csq, *mut CsqContext) {
    unsafe {
        let place = (*irp).driver_context[CSQ_PLACE] as *mut CsqContext;
        match (*place).kind {
            CSQ_CONTEXT => ((*place).queue, place),
            _ => (place.cast(), core::ptr::null_mut()),
        }
    }
}

unsafe extern "win64" fn cancel_queued(_device: *mut DeviceObject, irp: *mut Irp) {
    unsafe {
        release_cancel_lock((*irp).cancel_irql);
        let (queue, context) = csq_of(irp);
        let mut before = 0;
        ((*queue).acquire)(queue, &mut before);
        ((*queue).remove)(queue, irp);
        if !context.is_null() {
            (*context).irp = core::ptr::null_mut();
        }
        ((*queue).release)(queue, before);
        ((*queue).complete_cancelled)(queue, irp);
    }
}

pub unsafe extern "win64" fn insert_csq_ex(
    queue: *mut Csq,
    irp: *mut Irp,
    context: *mut CsqContext,
    given: u64,
) -> Status {
    unsafe {
        let mut before = 0;
        ((*queue).acquire)(queue, &mut before);
        if context.is_null() {
            (*irp).driver_context[CSQ_PLACE] = queue as u64;
        } else {
            context.write(CsqContext {
                kind: CSQ_CONTEXT,
                irp,
                queue,
            });
            (*irp).driver_context[CSQ_PLACE] = context as u64;
        }
        if (*queue).kind == CSQ_WITH_ANSWER {
            let insert: CsqInsertWith = core::mem::transmute((*queue).insert);
            let status = insert(queue, irp, given);
            if !status.is_success() {
                if !context.is_null() {
                    (*context).irp = core::ptr::null_mut();
                }
                ((*queue).release)(queue, before);
                return status;
            }
        } else {
            let insert: CsqInsert = core::mem::transmute((*queue).insert);
            insert(queue, irp);
        }
        (*(*irp).stack).control |= StackLocation::PENDING;
        set_cancel_routine(irp, Some(cancel_queued));
        // It may have been cancelled before there was anyone to tell.
        let is_cancelled = AtomicU8::from_ptr(&raw mut (*irp).cancel).load(SeqCst) != 0;
        let is_late = is_cancelled
            && !cancel_routine(irp)
                .swap(core::ptr::null_mut(), SeqCst)
                .is_null();
        if is_late {
            ((*queue).remove)(queue, irp);
            if !context.is_null() {
                (*context).irp = core::ptr::null_mut();
            }
        }
        ((*queue).release)(queue, before);
        if is_late {
            ((*queue).complete_cancelled)(queue, irp);
        }
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn insert_csq(queue: *mut Csq, irp: *mut Irp, context: *mut CsqContext) {
    unsafe { insert_csq_ex(queue, irp, context, 0) };
}

pub unsafe extern "win64" fn remove_next_csq(queue: *mut Csq, given: u64) -> *mut Irp {
    unsafe {
        let mut before = 0;
        ((*queue).acquire)(queue, &mut before);
        let mut irp = ((*queue).peek)(queue, core::ptr::null_mut(), given);
        // Those that are being cancelled are left to whoever does it.
        while !irp.is_null()
            && cancel_routine(irp)
                .swap(core::ptr::null_mut(), SeqCst)
                .is_null()
        {
            irp = ((*queue).peek)(queue, irp, given);
        }
        if !irp.is_null() {
            ((*queue).remove)(queue, irp);
            let (_, context) = csq_of(irp);
            if !context.is_null() {
                (*context).irp = core::ptr::null_mut();
            }
        }
        ((*queue).release)(queue, before);
        irp
    }
}

pub unsafe extern "win64" fn remove_csq(queue: *mut Csq, context: *mut CsqContext) -> *mut Irp {
    unsafe {
        let mut before = 0;
        ((*queue).acquire)(queue, &mut before);
        let mut irp = (*context).irp;
        if !irp.is_null() {
            if cancel_routine(irp)
                .swap(core::ptr::null_mut(), SeqCst)
                .is_null()
            {
                irp = core::ptr::null_mut();
            } else {
                ((*queue).remove)(queue, irp);
                (*context).irp = core::ptr::null_mut();
            }
        }
        ((*queue).release)(queue, before);
        irp
    }
}

// Work items of a device (`IoAllocateWorkItem`).

pub struct Work {
    owner: u64,
}

type WorkRoutine = unsafe extern "win64" fn(u64, u64);
type WorkRoutineEx = unsafe extern "win64" fn(u64, u64, *mut Work);

pub extern "win64" fn size_of_work() -> u32 {
    size_of::<Work>() as u32
}

pub unsafe extern "win64" fn initialize_work(owner: u64, work: *mut Work) {
    unsafe { work.write(Work { owner }) };
}

pub unsafe extern "win64" fn allocate_work(owner: u64) -> *mut Work {
    let work = memory::allocate(size_of::<Work>(), true).cast::<Work>();
    if !work.is_null() {
        unsafe { initialize_work(owner, work) };
    }
    work
}

pub unsafe extern "win64" fn free_work(work: *mut Work) {
    unsafe { memory::free(work.cast()) };
}

pub unsafe extern "win64" fn uninitialize_work(_work: *mut Work) {}

pub unsafe extern "win64" fn queue_device_work(
    work: *mut Work,
    routine: WorkRoutine,
    _queue: u32,
    context: u64,
) {
    let owner = unsafe { (*work).owner };
    super::threads::WORK.push(Box::new(move || {
        // SAFETY: it is the function of the driver, which is still loaded.
        super::enter(|| unsafe { routine(owner, context) });
    }));
}

pub unsafe extern "win64" fn queue_device_work_ex(
    work: *mut Work,
    routine: WorkRoutineEx,
    _queue: u32,
    context: u64,
) {
    let (owner, own) = unsafe { ((*work).owner, work as u64) };
    super::threads::WORK.push(Box::new(move || {
        // SAFETY: as above.
        super::enter(|| unsafe { routine(owner, context, own as *mut Work) });
    }));
}
