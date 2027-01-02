//! Installing a driver for a device, and starting and stopping it. Drivers are only installed for those
//! of PCI and USB for which windrost has none: the others are of the kernel, which disables and enables
//! them itself, and remembers it.
//!
//! What is installed is in the registry, as in Windows: `Enum`, with a key for each device; `Class`,
//! with one for each installed driver; and `Services`.

use super::drivers::{self, Choice, Package};
use super::names::Guid;
use super::nodes::{self, Installed, Node};
use super::properties::id_text;
use super::saved::{self, Key, MACHINE, MULTI_SZ, Result, to_units};
use crate::file::CloseHandle;
use crate::native::{NtDriverControl, RtlInitUnicodeString};
use crate::services::{
    ChangeServiceConfigW, CloseServiceHandle, CreateServiceW, DeleteService, OpenSCManagerW,
    OpenServiceW,
};
use crate::sync::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use crate::{GetLastError, check, error};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::driver::{Place, WINUSB, control};
use comun::nt::UnicodeString;
use comun::user::Lock;
use core::ptr::{null, null_mut};
use inf::{Action, Change, Inf, Root, Service, When as Condition};

pub const ENUM: &str = r"SYSTEM\CurrentControlSet\Enum";
pub const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";

/// Of `ConfigFlags`.
pub const DISABLED: u32 = 1;
/// It stays there if the computer does not survive the start.
const ATTEMPT: &str = "StartAttempt";

const NO_ASSOCIATED_SERVICE: u32 = 0xE000_0219;
pub const NO_COMPATIBLE_DRIVERS: u32 = 0xE000_0228;
pub const NOT_DISABLEABLE: u32 = 0xE000_0231;
const IN_USE_BY_DEVICES: u32 = 0xE000_023D;

fn own_key(node: &Node) -> Result<Key> {
    Key::create(MACHINE, &format!(r"{ENUM}\{}", node.id))
}

fn is_running(node: &Node) -> bool {
    node.installed.is_some() && node.problem == 0
}

// --- One at a time ---

/// Several programs can change the devices, and `services.exe` starts what is plugged in meanwhile. The
/// same thread can have it more than once.
struct Turn(u64);

impl Turn {
    /// Whoever may not have it may not change the devices either: that is told by what comes later.
    fn wait() -> Self {
        const FOREVER: u32 = u32::MAX;
        let name = to_units(r"Global\windrost-devices");
        // SAFETY: the name ends in a null.
        let mutex = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if mutex != 0 {
            WaitForSingleObject(mutex, FOREVER);
        }
        Self(mutex)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if self.0 != 0 {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}

/// As it is now: another one may have changed it before its turn came.
fn current(node: &Node) -> Node {
    nodes::refresh();
    let now = nodes::find(&node.id).and_then(nodes::get);
    now.map_or_else(|| node.clone(), |now| (*now).clone())
}

// --- Starting and stopping ---

/// The one that is part of the kernel.
fn is_winusb(service: &str) -> bool {
    service.eq_ignore_ascii_case(WINUSB)
}

/// What programs look for a device of WinUSB by, which its `.inf` says.
fn interface_id(node: &Node) -> String {
    /// `GUID_DEVINTERFACE_USB_DEVICE`.
    const ANY: &str = "{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
    let key = Key::open(MACHINE, &format!(r"{ENUM}\{}\Device Parameters", node.id));
    let Ok(key) = key else {
        return ANY.into();
    };
    let several = key.texts("DeviceInterfaceGUIDs").into_iter();
    let mut all = several.chain([key.text("DeviceInterfaceGUID")]);
    let found = all.find_map(|one| Guid::read(one.trim()));
    found.map_or_else(|| ANY.into(), |id| id_text(&id))
}

/// The driver takes charge of its device.
pub fn start(node: &Node) -> Result {
    let place = node.place.ok_or(NOT_DISABLEABLE)?;
    let installed = node.installed.as_ref().ok_or(NO_COMPATIBLE_DRIVERS)?;
    let key = own_key(node)?;
    key.set_number(ATTEMPT, 1)?;
    key.flush();
    let start = r"\Registry\Machine\";
    let texts = [
        format!(r"{start}{SERVICES}\{}", node.service),
        node.id.clone(),
        match is_winusb(&node.service) {
            true => interface_id(node),
            false => format!(r"{start}{CLASS}\{}", installed.key),
        },
    ];
    let texts = texts.map(|text| to_units(&text));
    let strings = texts.each_ref().map(|text| {
        // SAFETY: the texts end in a null, and last longer.
        unsafe {
            let mut string: UnicodeString = core::mem::zeroed();
            RtlInitUnicodeString(&mut string, text.as_ptr());
            string
        }
    });
    let [service, id, own] = strings.each_ref().map(|one| &raw const *one as u64);
    // SAFETY: the texts last until it returns.
    let status =
        unsafe { NtDriverControl(control::START_DEVICE, service, id, own, place.to_bits()) };
    let result = saved::worked(check(status));
    key.delete(ATTEMPT);
    result
}

fn stop(node: &Node) -> Result {
    let place = node.place.ok_or(NOT_DISABLEABLE)?;
    // SAFETY: it only takes a number.
    let status = unsafe { NtDriverControl(control::STOP_DEVICE, place.to_bits(), 0, 0, 0) };
    saved::worked(check(status))
}

/// One that windrost drives itself. The kernel is who remembers it: what is written in the registry is for
/// the programs that read it there.
fn switch(node: &Node, is_on: bool) -> Result {
    let [kind, place, controller] = node.own.ok_or(NOT_DISABLEABLE)?.map(u64::from);
    // SAFETY: it only takes numbers.
    let status = unsafe {
        let operation = control::SWITCH_DEVICE;
        NtDriverControl(operation, kind, place, controller, is_on.into())
    };
    match saved::worked(check(status)) {
        Err(error::NOT_SUPPORTED) => return Err(NOT_DISABLEABLE),
        result => result?,
    }
    let key = own_key(node)?;
    let flags = key.number("ConfigFlags") & !DISABLED;
    key.set_number("ConfigFlags", flags | if is_on { 0 } else { DISABLED })
}

pub fn disable(node: &Node) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    if node.installed.is_none() {
        return switch(node, false);
    }
    if is_running(node) {
        stop(node)?;
    }
    let key = own_key(node)?;
    key.set_number("ConfigFlags", key.number("ConfigFlags") | DISABLED)
}

/// If it was not disabled, only starts it if it was stopped.
pub fn enable(node: &Node) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    if node.installed.is_none() {
        // Those that cannot be disabled already are.
        return match node.own {
            Some(_) => switch(node, true),
            None => Ok(()),
        };
    }
    let key = own_key(node)?;
    let flags = key.number("ConfigFlags");
    if flags & DISABLED != 0 {
        key.set_number("ConfigFlags", flags & !DISABLED)?;
    }
    if is_running(node) {
        Ok(())
    } else {
        start(node)
    }
}

pub fn restart(node: &Node) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    if node.installed.is_none() {
        if node.problem != nodes::problem::DISABLED {
            switch(node, false)?;
        }
        return switch(node, true);
    }
    if !is_running(node) {
        return enable(node);
    }
    stop(node)?;
    start(node)
}

/// Which ones to start.
#[derive(Clone, Copy, PartialEq)]
pub enum When {
    /// The computer starts: all of them.
    Boot,
    /// Something may have been plugged in. What was already there without a driver goes on like that: it
    /// may have just been uninstalled.
    Plugged,
    /// Somebody asks to look again.
    Asked,
}

/// Those that are installed start, and those that have no driver get the best one of the store.
pub fn start_all(when: When) {
    /// Those that there were the last time, for `When::Plugged`.
    static SEEN: Lock<Vec<u32>> = Lock::new(Vec::new());
    let _turn = Turn::wait();
    nodes::refresh();
    let all: Vec<u32> = nodes::all().into_iter().map(|(number, _)| number).collect();
    let seen = core::mem::replace(&mut *SEEN.lock(), all.clone());
    // They are only read if some device needs them.
    let mut store: Option<Vec<Package>> = None;
    for number in all {
        // The one before may have taken charge of the whole device that it was part of.
        let Some(node) = nodes::get(number) else {
            continue;
        };
        if node.place.is_none() || node.problem == 0 || node.problem == nodes::problem::DISABLED {
            continue;
        }
        // Whoever cannot is told by the state of the device.
        _ = match &node.installed {
            // The last time, the computer did not survive it.
            Some(_) if own_key(&node).is_ok_and(|key| key.number(ATTEMPT) != 0) => Ok(()),
            Some(installed) if when == When::Boot || node.is_new => {
                let result = match changed_with_system(installed) {
                    Some(package) => renew(&node, package),
                    None => start(&node).or_else(|error| {
                        // It may be for another version of windrost.
                        let store = store.get_or_insert_with(drivers::all);
                        let built_in = store.iter().filter(|one| one.is_built_in());
                        let built_in: Vec<Package> = built_in.cloned().collect();
                        let choice = drivers::best_of(&built_in, &node);
                        let is_other =
                            |one: &Choice| !one.package.name.eq_ignore_ascii_case(&installed.inf);
                        let choice = choice.filter(is_other).ok_or(error)?;
                        nodes::refresh();
                        install(&node, &choice)
                    }),
                };
                nodes::refresh();
                result
            }
            Some(_) => Ok(()),
            None if when == When::Plugged && seen.contains(&number) => Ok(()),
            None => match drivers::best_of(store.get_or_insert_with(drivers::all), &node) {
                Some(choice) => install(&node, &choice),
                None => Ok(()),
            },
        };
    }
    nodes::refresh();
}

/// The one that comes with windrost, if updating it has changed it since it was installed.
fn changed_with_system(installed: &Installed) -> Option<Package> {
    let package = drivers::find(&installed.inf).filter(Package::is_built_in)?;
    (package.inf.version().1 != installed.version).then_some(package)
}

fn renew(node: &Node, package: Package) -> Result {
    match drivers::choose(package, node) {
        Some(choice) => install(node, &choice),
        None => start(node),
    }
}

// --- Installing ---

/// Where the changes of a section go. `own`: the key of what is being installed.
fn place_of(change: &Change, own: &str) -> (u64, String) {
    const CLASSES: u64 = 0x8000_0000;
    const USER: u64 = 0x8000_0001;
    const USERS: u64 = 0x8000_0003;
    let key = &change.key;
    match change.root {
        Root::Own if key.is_empty() => (MACHINE, own.into()),
        Root::Own => (MACHINE, format!(r"{own}\{key}")),
        Root::Machine => (MACHINE, key.clone()),
        Root::Classes => (CLASSES, key.clone()),
        Root::User => (USER, key.clone()),
        Root::Users => (USERS, key.clone()),
    }
}

fn apply(inf: &Inf, section: &str, own: &str) -> Result {
    for change in inf.changes(section) {
        let (root, path) = place_of(&change, own);
        let name = change.name.as_str();
        match &change.action {
            // The whole key, unless it would be that of everything.
            Action::Delete if name.is_empty() && !change.key.is_empty() => {
                saved::delete_key(root, &path)?;
            }
            Action::Delete => {
                if let Ok(key) = Key::create(root, &path) {
                    key.delete(name);
                }
            }
            Action::Create => drop(Key::create(root, &path)?),
            Action::Append(texts) => {
                let key = Key::create(root, &path)?;
                let mut all = key.texts(name);
                for text in texts {
                    if !all.iter().any(|one| one.eq_ignore_ascii_case(text)) {
                        all.push(text.clone());
                    }
                }
                key.set(name, MULTI_SZ, &saved::list_data(&all))?;
            }
            Action::Set { kind, data, when } => {
                let key = Key::create(root, &path)?;
                let is_there = || key.value(name).is_some();
                let is_wanted = match when {
                    Condition::Always => true,
                    Condition::IfAbsent => !is_there(),
                    Condition::IfPresent => is_there(),
                };
                if is_wanted {
                    key.set(name, *kind, data)?;
                }
            }
        }
    }
    Ok(())
}

struct Handle(u64);

impl Handle {
    fn new(handle: u64) -> Result<Self> {
        match handle {
            0 => Err(GetLastError()),
            handle => Ok(Self(handle)),
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        CloseServiceHandle(self.0);
    }
}

fn manager() -> Result<Handle> {
    const CONNECT_AND_CREATE: u32 = 3;
    // SAFETY: this computer, and its list of always.
    Handle::new(unsafe { OpenSCManagerW(null(), null(), CONNECT_AND_CREATE) })
}

fn add_service(inf: &Inf, service: &Service) -> Result {
    const ALREADY_EXISTS: u32 = 1073;
    const EVERYTHING: u32 = 0xF_01FF;
    // As the kernel looks for it, wherever Windows is.
    let binary = match service.binary.strip_prefix(r"C:\Windows\") {
        Some(rest) => format!(r"\SystemRoot\{rest}"),
        None if service.binary.is_empty() || service.binary.contains('%') => {
            return Err(error::NOT_SUPPORTED);
        }
        None => format!(r"\??\{}", service.binary),
    };
    let texts = [&service.name, &service.shown, &binary, &service.group];
    let texts = texts.map(|text| to_units(text));
    let [name, shown, path, group] = texts.each_ref().map(|text| match text.len() {
        1 => null(),
        _ => text.as_ptr(),
    });
    let (kind, start, on_error) = (service.kind, service.start, service.on_error);
    let manager = manager()?;
    // SAFETY: the texts end in a null.
    let handle = Handle::new(unsafe {
        CreateServiceW(
            manager.0,
            name,
            shown,
            EVERYTHING,
            kind,
            start,
            on_error,
            path,
            group,
            null_mut(),
            null(),
            null(),
            null(),
        )
    });
    match handle {
        Ok(_) => {}
        Err(ALREADY_EXISTS) => {
            // SAFETY: as above.
            unsafe {
                let handle = Handle::new(OpenServiceW(manager.0, name, EVERYTHING))?;
                saved::worked(ChangeServiceConfigW(
                    handle.0,
                    kind,
                    start,
                    on_error,
                    path,
                    group,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    shown,
                ))?;
            }
        }
        Err(error) => return Err(error),
    }
    let own = format!(r"{SERVICES}\{}", service.name);
    if !service.description.is_empty() {
        Key::create(MACHINE, &own)?.set_text("Description", &service.description)?;
    }
    apply(inf, &service.section, &own)
}

/// The class of the device, which may be a new one.
fn add_class(inf: &Inf, id: &str) -> Result {
    let own = format!(r"{CLASS}\{id}");
    let key = Key::create(MACHINE, &own)?;
    if key.text("Class").is_empty() {
        key.set_text("Class", inf.class())?;
    }
    match inf.decorated("ClassInstall32", drivers::SYSTEM) {
        Some(section) => apply(inf, section, &own),
        None => Ok(()),
    }
}

/// A free key inside that of the class. The first ones are for the drivers of windrost, which are not
/// in the registry.
fn new_key(class: &str) -> Result<String> {
    const FIRST: usize = 100;
    let used = Key::open(MACHINE, &format!(r"{CLASS}\{class}"))?.children();
    let mut names = (FIRST..).map(|number| format!("{number:04}"));
    let free = names.find(|name| !used.contains(name));
    Ok(format!(r"{class}\{}", free.unwrap_or_default()))
}

/// What the device was called without a driver: it is written down again on its own.
const OF_DRIVER: [&str; 6] = [
    "Driver",
    "Service",
    "Class",
    "ClassGUID",
    "Mfg",
    "DeviceDesc",
];

/// In the key of the class, to go back: the folder in the store of the driver that it had before, its
/// section and its description.
const PREVIOUS: [&str; 3] = ["PreviousDriver", "PreviousSection", "PreviousDesc"];
const NO_PREVIOUS: u32 = error::NO_MORE_ITEMS;

/// What `PREVIOUS` has to say once a device has another driver.
fn previous(node: &Node, choice: &Choice) -> Option<[String; 3]> {
    let installed = node.installed.as_ref()?;
    let key = Key::open(MACHINE, &format!(r"{CLASS}\{}", installed.key)).ok()?;
    let package = drivers::find(&installed.inf)?;
    let description = key.text("DriverDesc");
    let is_same = package.folder == choice.package.folder
        && installed.section == choice.model.section
        && description == choice.model.description;
    if is_same {
        // Putting it again does not change what there was before.
        let before = PREVIOUS.map(|name| key.text(name));
        return (!before[0].is_empty()).then_some(before);
    }
    let folder = package.folder.rsplit('\\').next()?;
    Some([folder.into(), installed.section.clone(), description])
}

/// Gives back to the device the driver that it had before. Only once: there is not one before that.
pub fn roll_back(node: &Node) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    let installed = node.installed.as_ref().ok_or(NO_PREVIOUS)?;
    let key = Key::open(MACHINE, &format!(r"{CLASS}\{}", installed.key))?;
    let [folder, section, description] = PREVIOUS.map(|name| key.text(name));
    drop(key);
    // It may have been taken out of the store.
    let package = drivers::in_folder(&folder).ok_or(NO_PREVIOUS)?;
    let choice = drivers::choose_model(package, node, &section, &description);
    install(node, &choice.ok_or(NO_PREVIOUS)?)?;
    let node = nodes::find(&node.id).and_then(nodes::get);
    if let Some(installed) = node.as_ref().and_then(|node| node.installed.as_ref()) {
        let key = Key::create(MACHINE, &format!(r"{CLASS}\{}", installed.key))?;
        PREVIOUS.iter().for_each(|name| key.delete(name));
    }
    Ok(())
}

/// Whether there is one to go back to.
pub fn has_previous(node: &Node) -> bool {
    let key = node.installed.as_ref().map(|own| &own.key);
    let key = key.and_then(|own| Key::open(MACHINE, &format!(r"{CLASS}\{own}")).ok());
    key.is_some_and(|key| drivers::in_folder(&key.text(PREVIOUS[0])).is_some())
}

/// Leaves the device with that driver, started if it can.
pub fn install(node: &Node, choice: &Choice) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    if node.place.is_none() {
        return Err(error::NOT_SUPPORTED);
    }
    let (package, model) = (&choice.package, &choice.model);
    let (section, services) = drivers::sections(choice);
    let inf = &package.inf;
    let services = inf.services(&services);
    let service = services.iter().find(|service| service.is_own);
    let service = service.ok_or(NO_ASSOCIATED_SERVICE)?;
    if is_winusb(&service.name) && !matches!(node.place, Some(Place::Usb(..))) {
        return Err(error::NOT_SUPPORTED);
    }
    let class = Guid::read(inf.class_id()).ok_or(error::INVALID_DATA)?;
    let class = id_text(&class);
    let previous = previous(node, choice);
    if is_running(node) {
        stop(node)?;
    }
    for copy in inf.copies(&section) {
        let target = drivers::place_of(&copy, &package.folder)?;
        // Those that go to the store are already there.
        if target.starts_with(&package.folder) && saved::exists(&target) {
            continue;
        }
        saved::copy(&format!(r"{}\{}", package.folder, copy.source), &target)?;
    }
    add_class(inf, &class)?;
    let known = node.installed.as_ref().map(|installed| &installed.key);
    let own = match known {
        Some(key) if key.starts_with(&class) => key.clone(),
        known => {
            if let Some(key) = known {
                saved::delete_key(MACHINE, &format!(r"{CLASS}\{key}"))?;
            }
            new_key(&class)?
        }
    };
    let path = format!(r"{CLASS}\{own}");
    let key = Key::create(MACHINE, &path)?;
    let (date, version) = inf.version();
    let extension = section.get(model.section.len()..).unwrap_or_default();
    for (name, text) in [
        ("DriverDesc", model.description.as_str()),
        ("ProviderName", inf.provider()),
        ("DriverDate", date),
        ("DriverVersion", version),
        ("InfPath", &package.name),
        ("InfSection", &model.section),
        ("InfSectionExt", extension),
        ("MatchingDeviceId", &choice.matching),
    ] {
        key.set_text(name, text)?;
    }
    for (at, name) in PREVIOUS.into_iter().enumerate() {
        match &previous {
            Some(texts) => key.set_text(name, &texts[at])?,
            None => key.delete(name),
        }
    }
    apply(inf, &section, &path)?;
    let of_device = format!(r"{ENUM}\{}\Device Parameters", node.id);
    apply(inf, &format!("{section}.HW"), &of_device)?;
    for service in services.iter().filter(|one| !is_winusb(&one.name)) {
        add_service(inf, service)?;
    }
    let key = own_key(node)?;
    let texts = [
        &own,
        &service.name,
        inf.class(),
        &class,
        &model.maker,
        &model.description,
    ];
    for (name, text) in OF_DRIVER.into_iter().zip(texts) {
        key.set_text(name, text)?;
    }
    for (name, texts) in [
        ("HardwareID", &node.hardware),
        ("CompatibleIDs", &node.compatible),
    ] {
        key.set(name, MULTI_SZ, &saved::list_data(texts))?;
    }
    key.set_number("ConfigFlags", 0)?;
    // If it does not start, it is installed all the same, and its state says it.
    nodes::refresh();
    if let Some(node) = nodes::find(&node.id).and_then(nodes::get) {
        _ = start(&node);
    }
    nodes::refresh();
    Ok(())
}

/// The device is left without a driver, which stays in the store.
pub fn uninstall(node: &Node) -> Result {
    let _turn = Turn::wait();
    let node = &current(node);
    let installed: &Installed = node.installed.as_ref().ok_or(error::NOT_SUPPORTED)?;
    if is_running(node) {
        stop(node)?;
    }
    let key = own_key(node)?;
    for name in OF_DRIVER.into_iter().chain(["ConfigFlags", ATTEMPT]) {
        key.delete(name);
    }
    saved::delete_key(MACHINE, &format!(r"{CLASS}\{}", installed.key))?;
    nodes::refresh();
    Ok(())
}

/// Takes a driver out of the store, with its services. `is_forced`: also from the devices that use
/// it.
pub fn remove(package: &Package, is_forced: bool) -> Result {
    if package.is_built_in() {
        return Err(error::ACCESS_DENIED);
    }
    let _turn = Turn::wait();
    let uses = |node: &Node| {
        let own = node.installed.as_ref();
        own.is_some_and(|own| own.inf.eq_ignore_ascii_case(&package.name))
    };
    nodes::refresh();
    let all: Vec<_> = nodes::all().into_iter().map(|(_, node)| node).collect();
    if !is_forced && all.iter().any(|node| uses(node)) {
        return Err(IN_USE_BY_DEVICES);
    }
    for node in all.iter().filter(|node| uses(node)) {
        uninstall(node)?;
    }
    let mut services = Vec::new();
    for model in package.inf.models(drivers::SYSTEM) {
        let section = package.inf.decorated(&model.section, drivers::SYSTEM);
        let section = section.unwrap_or(&model.section);
        services.extend(package.inf.services(&format!("{section}.Services")));
    }
    let is_used = |name: &str| {
        let mut others = nodes::all().into_iter();
        others.any(|(_, node)| node.installed.is_some() && node.service.eq_ignore_ascii_case(name))
    };
    const DELETE: u32 = 0x1_0000;
    let manager = manager()?;
    for service in services.iter().filter(|service| !is_used(&service.name)) {
        let name = to_units(&service.name);
        // SAFETY: the name ends in a null. If it is not there, there is nothing to delete.
        if let Ok(handle) = Handle::new(unsafe { OpenServiceW(manager.0, name.as_ptr(), DELETE) }) {
            DeleteService(handle.0);
        }
    }
    drivers::remove(package)
}
