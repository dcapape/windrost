//! The drivers of Windows (`.sys`): the kernel loads them, gives them its functions under the names
//! that `ntoskrnl.exe` has, and takes them what the programs ask of their devices.
//!
//! They run in the kernel, with nothing between them and the rest: only administrators load them,
//! and a wrong one stops the system, as in Windows. Everything here follows Microsoft's public
//! documentation of the driver kit. Those of devices are for the ones of PCI and USB.
//!
//! - `image` loads the file, and `exports` has the functions that it finds.
//! - `layout` has the structures that both sides share.
//! - `io` has the devices and the requests; `files`, `registry` and `objects`, what they open.
//! - `pnp` gives them their devices; `interrupts` and `hardware`, what they need to talk to them.
//! - `usb` understands what those of USB devices ask for.
//! - `network` has the cards that they offer, which `ndis.sys` brings.
//! - `direct` has those that the kernel itself offers in the same way.
//! - `dispatcher` has what they wait for, the timers and the priorities; `threads`, their threads.
//! - `memory` and `strings` are what their names say.
//! - `seh` has their exceptions, and `leaf`, what may cause them on their behalf.

pub mod direct;
mod disks;
mod dispatcher;
mod exports;
mod files;
mod format;
mod hardware;
mod image;
mod interrupts;
pub mod io;
mod layout;
mod leaf;
mod memory;
mod messages;
mod microphone;
mod network;
mod objects;
pub mod pnp;
mod registry;
mod seh;
mod strings;
mod support;
mod threads;
pub mod usb;
pub mod wireless;

pub use registry::HELPER;
pub use seh::fault;

use crate::arch::cpu;
use crate::memory::{SHARED_DATA, frames, paging, phys_to_virt};
use crate::println;
use crate::sync::{Mutex, SpinLock};
use crate::{fs, process, scheduler};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::driver::state;
use comun::nt::{Status, UnicodeString};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use image::Image;
use layout::{DeviceObject, DriverExtension, DriverObject, major};

type Result<T = ()> = core::result::Result<T, Status>;

/// Runs the code of a driver. The memory of the programs can be touched meanwhile, and so can the
/// registers that the kernel does not use.
fn enter<T>(action: impl FnOnce() -> T) -> T {
    scheduler::with_float(|| {
        let before = cpu::set_user_access(true);
        let result = action();
        cpu::set_user_access(before);
        result
    })
}

/// Now, if it is possible to wait here; if not, as soon as it is.
fn when_possible(job: impl FnOnce() + Send + 'static) {
    match scheduler::can_wait() {
        true => job(),
        false => threads::ENDS.push(Box::new(job)),
    }
}

/// The system has broken: some drivers want to know.
///
/// # Safety
/// Nothing else can be running.
pub unsafe fn tell_broken() {
    enter(|| unsafe { support::tell_broken() });
}

/// Says which driver has caused what comes next.
pub fn blame(address: u64) {
    if let Some((name, offset)) = image::owner(address) {
        println!("Ha sido el controlador {name}, en {name}+{offset:#x}.");
    }
}

/// What a driver has while it is loaded. Its object has pointers inside: it does not move.
struct Loaded {
    object: Box<DriverObject>,
    extension: Box<DriverExtension>,
    /// The key of its service, in lowercase.
    key: String,
    name: String,
    image: Image,
    texts: Vec<Vec<u16>>,
    state: State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Starting,
    Running,
    Ending,
}

// SAFETY: its addresses are those of its own boxes and of its image.
unsafe impl Send for Loaded {}

static LOADED: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());
/// Those that have been told to end while something used them, by the address of their object.
static ENDING: SpinLock<Vec<u64>> = SpinLock::new(Vec::new());
/// Serializes loading and unloading.
static CHANGING: Mutex<()> = Mutex::new(());

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn string(text: &mut [u16]) -> UnicodeString {
    let size = text.len() as u16 * 2;
    UnicodeString {
        length: size - 2,
        maximum_length: size,
        buffer: text.as_mut_ptr(),
    }
}

/// The object of a driver that is part of the kernel. It is for good.
fn built_in(name: &str, dispatch: layout::Dispatch) -> *mut DriverObject {
    let text = |text: &str| string(Box::leak(wide(text).into_boxed_slice()));
    let extension = Box::leak(Box::new(DriverExtension {
        driver: null_mut(),
        add_device: None,
        count: 0,
        key: text(name),
    }));
    let object = Box::leak(Box::new(DriverObject {
        kind: DriverObject::TYPE,
        size: size_of::<DriverObject>() as i16,
        device: null_mut(),
        flags: 0,
        start: 0,
        image_size: 0,
        section: 0,
        extension: null_mut(),
        name: text(&alloc::format!(r"\Driver\{name}")),
        hardware: core::ptr::null(),
        fast_io: 0,
        init: 0,
        start_io: None,
        unload: None,
        major: [Some(dispatch); major::COUNT],
    }));
    object.extension = extension;
    extension.driver = object;
    object
}

/// `KUSER_SHARED_DATA`: the drivers read the time there.
static SHARED_FRAME: AtomicU64 = AtomicU64::new(0);

/// Gets ready the first time that there is a driver.
fn prepare() -> Result {
    static IS_READY: AtomicBool = AtomicBool::new(false);
    const WORKERS: usize = 4;
    if IS_READY.load(SeqCst) {
        return Ok(());
    }
    let no_memory = |_| Status::NO_MEMORY;
    support::note_processors();
    exports::prepare();
    if SHARED_FRAME.load(SeqCst) == 0 {
        let frame = frames::allocate().map_err(no_memory)?;
        paging::map(
            paging::kernel_root(),
            SHARED_DATA,
            frame,
            paging::NO_EXECUTE,
        )
        .map_err(no_memory)?;
        support::fill_shared(phys_to_virt(frame));
        SHARED_FRAME.store(frame, SeqCst);
    }
    let above = scheduler::NORMAL + 4;
    scheduler::spawn("DPC", 31, dispatcher::attend).map_err(no_memory)?;
    scheduler::spawn("fin de E/S", above, || threads::ENDS.attend()).map_err(no_memory)?;
    scheduler::spawn("retirada", above, || threads::GONE.attend()).map_err(no_memory)?;
    for _ in 0..WORKERS {
        scheduler::spawn("trabajo", above, || threads::WORK.attend()).map_err(no_memory)?;
    }
    IS_READY.store(true, SeqCst);
    Ok(())
}

/// From the interrupt of the clock, on the first processor.
pub fn tick(now: u64) {
    let frame = SHARED_FRAME.load(SeqCst);
    if frame != 0 {
        support::update_shared(phys_to_virt(frame), now);
        crate::arch::lines::poll();
        if dispatcher::tick(now) {
            dispatcher::wake_deferred();
        }
    }
}

/// The name of the service, which is the end of its key, if it is a key of a service.
fn service_of(key: &str) -> Result<&str> {
    const SERVICES: &str = r"\registry\machine\system\currentcontrolset\services\";
    let start = key.get(..SERVICES.len());
    let is_service = start.is_some_and(|start| start.eq_ignore_ascii_case(SERVICES));
    let name = is_service.then(|| &key[SERVICES.len()..]);
    let name = name.filter(|name| !name.is_empty() && !name.contains('\\'));
    name.ok_or(Status::OBJECT_NAME_INVALID)
}

/// Loads and starts the driver of that service.
pub fn load(key: &str) -> Result {
    const KERNEL: u32 = 1;
    const FILE_SYSTEM: u32 = 2;
    let service = service_of(key)?;
    let _changing = CHANGING.lock();
    let lower = key.to_lowercase();
    if LOADED.lock().iter().any(|driver| driver.key == lower) {
        return Err(Status::IMAGE_ALREADY_LOADED);
    }
    prepare()?;
    let kind = registry::number(key, "Type")?.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    let path = match registry::string(key, "ImagePath")? {
        Some(path) if !path.is_empty() => image_path(&path),
        _ => alloc::format!(r"\??\C:\Windows\System32\drivers\{service}.sys"),
    };
    let folder = match kind {
        KERNEL => "Driver",
        FILE_SYSTEM => "FileSystem",
        _ => return Err(Status::INVALID_PARAMETER),
    };
    let file = read(&path)?;
    let base_name = path.rsplit('\\').next().unwrap_or(service);
    let image = Image::load(&file, base_name)?;
    drop(file);
    let name = alloc::format!(r"\{folder}\{service}");
    start(key, &name, base_name, image, lower)
}

fn read(path: &str) -> Result<Vec<u8>> {
    const MOST: u64 = 64 << 20;
    let (file, _) = fs::open(path, &fs::OpenOptions::read_only())?;
    let size = file.entry()?.size;
    if size > MOST {
        return Err(Status::INVALID_IMAGE_FORMAT);
    }
    let mut data = Vec::new();
    let no_memory = |_| Status::NO_MEMORY;
    data.try_reserve_exact(size as usize).map_err(no_memory)?;
    data.resize(size as usize, 0);
    let read = file.read(0, &mut data)?;
    data.truncate(read);
    Ok(data)
}

/// The path that a service has, as those of the kernel are written.
fn image_path(path: &str) -> String {
    let path = path.trim().trim_matches('"');
    let after = |start: &str| {
        let own = path.get(..start.len())?;
        own.eq_ignore_ascii_case(start)
            .then(|| &path[start.len()..])
    };
    if let Some(rest) = after(r"\SystemRoot\").or(after(r"%SystemRoot%\")) {
        return alloc::format!(r"\??\C:\Windows\{rest}");
    }
    if path.starts_with(r"\??\") {
        return path.into();
    }
    match path.as_bytes().get(1) {
        Some(b':') => alloc::format!(r"\??\{path}"),
        _ => alloc::format!(r"\??\C:\Windows\{}", path.trim_start_matches('\\')),
    }
}

fn start(key: &str, name: &str, base_name: &str, image: Image, lower: String) -> Result {
    static HARDWARE: &str = r"\REGISTRY\MACHINE\HARDWARE\DESCRIPTION\SYSTEM";
    let service = key.rsplit('\\').next().unwrap_or(key);
    let mut texts = alloc::vec![wide(name), wide(key), wide(service), wide(HARDWARE)];
    let [own_name, registry_path, service_name, hardware] = &mut texts[..] else {
        unreachable!("son cuatro");
    };
    // The driver keeps the path only while it starts, but it costs nothing to keep it longer.
    let (own_name, mut registry_path) = (string(own_name), string(registry_path));
    let (service_name, hardware) = (string(service_name), string(hardware));
    let mut extension = Box::new(DriverExtension {
        driver: null_mut(),
        add_device: None,
        count: 0,
        key: service_name,
    });
    let hardware: &'static UnicodeString = {
        // It is asked for by its address: one for all.
        static KEPT: AtomicU64 = AtomicU64::new(0);
        if KEPT.load(SeqCst) == 0 {
            let own = Box::leak(Box::new(hardware));
            let text = Box::leak(wide(HARDWARE).into_boxed_slice());
            *own = string(text);
            KEPT.store(&raw const *own as u64, SeqCst);
        }
        // SAFETY: it is never freed.
        unsafe { &*(KEPT.load(SeqCst) as *const UnicodeString) }
    };
    let mut object = Box::new(DriverObject {
        kind: DriverObject::TYPE,
        size: size_of::<DriverObject>() as i16,
        device: null_mut(),
        flags: 0,
        start: image.base,
        image_size: image.size,
        section: 0,
        extension: &mut *extension,
        name: own_name,
        hardware,
        fast_io: 0,
        init: image.entry,
        start_io: None,
        unload: None,
        major: [Some(io::refuse); major::COUNT],
    });
    let driver = &raw mut *object;
    extension.driver = driver;
    LOADED.lock().push(Loaded {
        object,
        extension,
        key: lower,
        name: base_name.into(),
        image,
        texts,
        state: State::Starting,
    });
    // SAFETY: it is the function that the file says, which has this form.
    let status = enter(|| unsafe {
        let entry: unsafe extern "win64" fn(*mut DriverObject, *mut UnicodeString) -> Status =
            core::mem::transmute(image.entry);
        entry(driver, &mut registry_path)
    });
    if !status.is_success() {
        println!(
            "Controlador {base_name}: no arranca, error {:#x}.",
            status.0
        );
        // It should have left nothing.
        // SAFETY: it is still in the list.
        unsafe { take_out(driver) };
        return Err(status);
    }
    support::reinitialize(driver);
    // SAFETY: they belong to it, and it is loaded.
    unsafe {
        for device in io::devices(driver) {
            (*device).flags &= !DeviceObject::INITIALIZING;
        }
    }
    with(driver, |loaded| loaded.state = State::Running);
    Ok(())
}

fn with<T>(driver: *mut DriverObject, action: impl FnOnce(&mut Loaded) -> T) -> Option<T> {
    let mut loaded = LOADED.lock();
    let mut all = loaded.iter_mut();
    let found = all.find(|one| core::ptr::eq(&*one.object, driver))?;
    Some(action(found))
}

/// Whether it no longer lets anyone open its devices.
fn is_ending(driver: *mut DriverObject) -> bool {
    ENDING.lock().contains(&(driver as u64))
}

/// Ends the driver of that service. With something still using it, it ends when it stops.
pub fn unload(key: &str) -> Result {
    service_of(key)?;
    let _changing = CHANGING.lock();
    let lower = key.to_lowercase();
    let driver = {
        let mut loaded = LOADED.lock();
        let mut all = loaded.iter_mut();
        let found = all.find(|driver| driver.key == lower);
        let found = found.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
        // Those of devices end when there are none left for them.
        if pnp::drives(&*found.object) {
            return Err(Status::INVALID_DEVICE_REQUEST);
        }
        // Without a way to end it, or if others use its functions, it stays until the machine is turned
        // off.
        if found.object.unload.is_none() || found.image.is_used() {
            return Err(Status::INVALID_DEVICE_REQUEST);
        }
        if found.state == State::Ending {
            return Ok(());
        }
        found.state = State::Ending;
        &raw mut *found.object
    };
    ENDING.lock().push(driver as u64);
    try_unload(driver);
    Ok(())
}

/// A file of a device has been closed: if its driver was waiting for that, it ends.
fn file_closed() {
    pnp::file_closed();
    if ENDING.lock().is_empty() {
        return;
    }
    threads::ENDS.push(Box::new(|| {
        let _changing = CHANGING.lock();
        let waiting = ENDING.lock().clone();
        waiting
            .into_iter()
            .for_each(|driver| try_unload(driver as *mut DriverObject));
    }));
}

/// With `CHANGING` held.
fn try_unload(driver: *mut DriverObject) {
    // SAFETY: those that are ending are still loaded.
    unsafe {
        if io::is_used(driver) {
            return;
        }
        if let Some(unload) = (*driver).unload {
            enter(|| unload(driver));
        }
        take_out(driver);
    }
}

/// Takes it out of memory, unless something may still run its code.
///
/// # Safety
/// It must be in the list.
unsafe fn take_out(driver: *mut DriverObject) {
    support::driver_ended(driver);
    // What it had left for later has to end before.
    let until = scheduler::deadline(2000);
    // A thread of the kernel is one of those that attend the second queue.
    let is_own = scheduler::current_thread().is_none();
    let is_busy = || !threads::WORK.is_empty() || !is_own && !threads::ENDS.is_empty();
    while is_busy() && scheduler::ticks() < until {
        scheduler::sleep_ms(10);
    }
    // SAFETY: it is still loaded.
    let range = unsafe { (*driver).start..(*driver).start + u64::from((*driver).image_size) };
    interrupts::driver_ended(&range);
    dispatcher::flush_dpcs();
    let loaded = {
        let mut all = LOADED.lock();
        let at = all
            .iter()
            .position(|one| core::ptr::eq(&*one.object, driver));
        at.map(|at| all.remove(at))
    };
    ENDING.lock().retain(|&one| one != driver as u64);
    let Some(loaded) = loaded else { return };
    while threads::uses(&range) && scheduler::ticks() < until {
        scheduler::sleep_ms(10);
    }
    // SAFETY: the object is still whole.
    let has_devices = unsafe { !io::devices(driver).is_empty() };
    if has_devices || threads::uses(&range) || dispatcher::uses(&range) {
        println!(
            "Controlador {}: ha terminado y se ha dejado algo en marcha. Su memoria no se libera \
             (DRIVER_UNLOADED_WITHOUT_CANCELLING_PENDING_OPERATIONS).",
            loaded.name
        );
        core::mem::forget(loaded);
        return;
    }
    let Loaded {
        object,
        extension,
        image,
        texts,
        ..
    } = loaded;
    // SAFETY: nothing of it is left.
    unsafe { image.unload() };
    drop((object, extension, texts));
}

/// How the driver of that service is (`comun::driver::state`).
pub fn query(key: &str) -> u32 {
    let lower = key.to_lowercase();
    let loaded = LOADED.lock();
    let Some(driver) = loaded.iter().find(|driver| driver.key == lower) else {
        return 0;
    };
    let mut bits = state::LOADED;
    if driver.object.unload.is_some() {
        bits |= state::CAN_UNLOAD;
    }
    if driver.state == State::Ending {
        bits |= state::ENDING;
    }
    bits
}

/// A thread of a program has ended.
pub fn thread_ended(thread: &alloc::sync::Arc<process::UserThread>) {
    io::thread_ended(thread);
}

/// The machine is about to be turned off: it is told to those that have asked for it.
pub fn shut_down() {
    support::shut_down();
    pnp::shut_down();
}

use support::stop_device_timer;
