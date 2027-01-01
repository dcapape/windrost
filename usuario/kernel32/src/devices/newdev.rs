//! `newdev`, and what `setupapi` has to add drivers to the store and take them out.

use super::NO_SUCH_DEVICE;
use super::choosing;
use super::drivers::{self, Choice, Package};
use super::install::{self, NO_COMPATIBLE_DRIVERS};
use super::nodes::{self, Node};
use super::saved::{Result, to_units};
use super::setup::{Info, member};
use super::signature::{self, Asking};
use crate::file::GetFullPathNameW;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr::null_mut;

fn finished(result: Result) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(code) => fail(code),
    }
}

/// Never: everything is done at once, or fails.
unsafe fn say_restart(target: *mut Bool) {
    if !target.is_null() {
        // SAFETY: the caller gives one, or nothing.
        unsafe { *target = FALSE };
    }
}

unsafe fn whole_path(path: *const u16) -> Result<String> {
    if path.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let get = |size, target| unsafe { GetFullPathNameW(path, size, target, null_mut()) };
    crate::text::collect(get).ok_or(error::INVALID_PARAMETER)
}

fn asked_by(window: u64) -> Asking {
    Asking {
        window,
        is_silent: false,
    }
}

/// Those that can have a driver, and for which that one is good.
fn fitting(name: &str) -> Vec<(Arc<Node>, Choice)> {
    nodes::refresh();
    let free = nodes::all()
        .into_iter()
        .filter(|(_, node)| node.place.is_some());
    let fitting = free.filter_map(|(_, node)| {
        let choice = drivers::choose(drivers::find(name)?, &node)?;
        Some((node, choice))
    });
    fitting.collect()
}

/// Whether it is better than the one that the device has.
fn is_better(node: &Node, choice: &Choice) -> bool {
    let Some(installed) = &node.installed else {
        return true;
    };
    let current = drivers::find(&installed.inf).and_then(|one| drivers::choose(one, node));
    current.is_none_or(|current| choice.is_better(&current))
}

/// Installs it in those devices, if it is better than what they have. Returns in how many.
fn install_in(all: Vec<(Arc<Node>, Choice)>, is_forced: bool) -> Result<usize> {
    let mut count = 0;
    for (node, choice) in all {
        if is_forced || is_better(&node, &choice) {
            install::install(&node, &choice)?;
            count += 1;
        }
    }
    Ok(count)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateDriverForPlugAndPlayDevicesW(
    window: u64,
    id: *const u16,
    path: *const u16,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    const FORCE: u32 = 1;
    const ASKS_NOTHING: u32 = 4;
    let update = || {
        let id = String::from_utf16_lossy(unsafe { wide(id) });
        let is_it = |node: &Node| {
            let mut ids = node.hardware.iter().chain(&node.compatible);
            ids.any(|one| one.eq_ignore_ascii_case(&id))
        };
        nodes::refresh();
        if !nodes::all().iter().any(|(_, node)| is_it(node)) {
            return Err(NO_SUCH_DEVICE);
        }
        let path = unsafe { whole_path(path)? };
        // What is not for it does not go to the store.
        let is_good = |node: &Node| {
            let package = drivers::outside(&path).ok();
            package.is_some_and(|package| drivers::choose(package, node).is_some())
        };
        drivers::outside(&path)?;
        let mut all = nodes::all().into_iter().map(|(_, node)| node);
        if !all.any(|node| node.place.is_some() && is_it(&node) && is_good(&node)) {
            return Err(NO_SUCH_DEVICE);
        }
        let is_silent = flags & ASKS_NOTHING != 0;
        let package = drivers::add(&path, Asking { window, is_silent })?;
        let mut all = fitting(&package.name);
        all.retain(|(node, _)| is_it(node));
        match install_in(all, flags & FORCE != 0)? {
            0 => Err(error::NO_MORE_ITEMS),
            _ => Ok(()),
        }
    };
    unsafe { say_restart(restart) };
    finished(update())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateDriverForPlugAndPlayDevicesA(
    window: u64,
    id: *const u8,
    path: *const u8,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    unsafe {
        let (id, path) = (to_wide(id), to_wide(path));
        UpdateDriverForPlugAndPlayDevicesW(window, pointer(&id), pointer(&path), flags, restart)
    }
}

/// Without any device for it, it stays in the store for when there is one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiInstallDriverW(
    window: u64,
    path: *const u16,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    const FORCE: u32 = 2;
    let add = || {
        let package = drivers::add(&unsafe { whole_path(path)? }, asked_by(window))?;
        let all = fitting(&package.name);
        let is_for_some = !all.is_empty();
        match install_in(all, flags & FORCE != 0)? {
            0 if is_for_some => Err(error::NO_MORE_ITEMS),
            _ => Ok(()),
        }
    };
    unsafe { say_restart(restart) };
    finished(add())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiInstallDriverA(
    window: u64,
    path: *const u8,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    unsafe { DiInstallDriverW(window, pointer(&to_wide(path)), flags, restart) }
}

/// The one of the store that has the same contents as that `.inf`, or that name.
fn known(path: &str) -> Result<Package> {
    if let Some(package) = drivers::find(path) {
        return Ok(package);
    }
    let data = super::saved::read(path)?;
    let is_same = |one: &Package| {
        let own = alloc::format!(r"{}\{}", one.folder, one.original());
        super::saved::read(&own).is_ok_and(|own| own == data)
    };
    let mut all = drivers::all().into_iter();
    all.find(is_same).ok_or(error::FILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiUninstallDriverW(
    _window: u64,
    path: *const u16,
    _flags: u32,
    restart: *mut Bool,
) -> Bool {
    let remove = || {
        let path = unsafe { whole_path(path)? };
        install::remove(&known(&path)?, true)
    };
    unsafe { say_restart(restart) };
    finished(remove())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiUninstallDriverA(
    window: u64,
    path: *const u8,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    unsafe { DiUninstallDriverW(window, pointer(&to_wide(path)), flags, restart) }
}

/// `chosen`: one of the list of the device. Without one, it is the best of the store.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiInstallDevice(
    window: u64,
    list: u64,
    info: *const Info,
    chosen: *mut u8,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    const NO_DRIVER: u32 = 4;
    let Some(node) = (unsafe { member(list, info) }) else {
        return FALSE;
    };
    unsafe { say_restart(restart) };
    if flags & NO_DRIVER != 0 {
        return finished(install::uninstall(&node));
    }
    if node.place.is_none() {
        return fail(error::NOT_SUPPORTED);
    }
    if !chosen.is_null() {
        // Whoever chooses one wants that one, even if it is worse.
        let found = unsafe { choosing::given(list, info, chosen) };
        let choice = found.and_then(|found| found.choice(&node, asked_by(window)));
        return finished(choice.and_then(|choice| install::install(&node, &choice)));
    }
    finished(match drivers::best(&node) {
        Some(choice) if is_better(&node, &choice) => install::install(&node, &choice),
        Some(_) => Err(error::NO_MORE_ITEMS),
        None => Err(NO_COMPATIBLE_DRIVERS),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiUninstallDevice(
    _window: u64,
    list: u64,
    info: *const Info,
    _flags: u32,
    restart: *mut Bool,
) -> Bool {
    let Some(node) = (unsafe { member(list, info) }) else {
        return FALSE;
    };
    unsafe { say_restart(restart) };
    finished(install::uninstall(&node))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DiRollbackDriver(
    list: u64,
    info: *const Info,
    window: u64,
    flags: u32,
    restart: *mut Bool,
) -> Bool {
    const ASKS_NOTHING: u32 = 1;
    const CANCELLED: u32 = 1223;
    let Some(node) = (unsafe { member(list, info) }) else {
        return FALSE;
    };
    unsafe { say_restart(restart) };
    if !install::has_previous(&node) {
        return fail(error::NO_MORE_ITEMS);
    }
    let (title, text) = match crate::ui_languages::is_spanish() {
        true => (
            "Revertir controlador",
            "¿Seguro que quieres volver al controlador que había antes?\r\n\r\nPuede tener menos \
             funciones y ser menos seguro que el de ahora.",
        ),
        false => (
            "Roll Back Driver",
            "Are you sure you would like to roll back to the previously installed \
             driver?\r\n\r\nIt may have fewer features and be less secure than the current one.",
        ),
    };
    if flags & ASKS_NOTHING == 0 && signature::ask(window, title, text) != Some(true) {
        return fail(CANCELLED);
    }
    finished(install::roll_back(&node))
}

// --- The store ---

/// `name`: where the path that it has been given goes, and `last`, its last part.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupCopyOEMInfW(
    path: *const u16,
    _from: *const u16,
    _kind: u32,
    style: u32,
    name: *mut u16,
    size: u32,
    needed: *mut u32,
    last: *mut *mut u16,
) -> Bool {
    const ONLY_IF_KNOWN: u32 = 0x8;
    const FOLDER: &str = r"C:\Windows\INF\";
    let result = unsafe { whole_path(path) }.and_then(|path| match style & ONLY_IF_KNOWN {
        0 => drivers::add(&path, asked_by(0)),
        _ => known(&path),
    });
    let package = match result {
        Ok(package) => package,
        Err(error) => return fail(error),
    };
    let whole = to_units(&alloc::format!("{FOLDER}{}", package.name));
    // SAFETY: the caller says how much fits.
    unsafe {
        if !needed.is_null() {
            *needed = whole.len() as u32;
        }
        if name.is_null() {
            return TRUE;
        }
        if (size as usize) < whole.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        name.copy_from_nonoverlapping(whole.as_ptr(), whole.len());
        if !last.is_null() {
            *last = name.add(FOLDER.len());
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupCopyOEMInfA(
    path: *const u8,
    _from: *const u8,
    kind: u32,
    style: u32,
    name: *mut u8,
    size: u32,
    needed: *mut u32,
    last: *mut *mut u8,
) -> Bool {
    let mut own = [0u16; 260];
    let (mut length, mut end) = (0, null_mut());
    // SAFETY: as above.
    unsafe {
        let (path, room) = (to_wide(path), own.len() as u32);
        let (target, none) = (own.as_mut_ptr(), core::ptr::null());
        let path = pointer(&path);
        if SetupCopyOEMInfW(path, none, kind, style, target, room, &mut length, &mut end) == FALSE {
            return FALSE;
        }
        if !needed.is_null() {
            *needed = length;
        }
        if name.is_null() {
            return TRUE;
        }
        if size < length {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        // They are only letters and numbers.
        for (at, unit) in own[..length as usize].iter().enumerate() {
            name.add(at).write(*unit as u8);
        }
        if !last.is_null() {
            *last = name.add(end.offset_from(own.as_ptr()) as usize);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupUninstallOEMInfW(
    name: *const u16,
    flags: u32,
    _reserved: u64,
) -> Bool {
    const FORCE: u32 = 1;
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    let package = drivers::find(&name).ok_or(error::FILE_NOT_FOUND);
    finished(package.and_then(|one| install::remove(&one, flags & FORCE != 0)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupUninstallOEMInfA(
    name: *const u8,
    flags: u32,
    reserved: u64,
) -> Bool {
    unsafe { SetupUninstallOEMInfW(pointer(&to_wide(name)), flags, reserved) }
}

/// For `services.exe`, when the computer starts, and when something has been plugged in.
#[unsafe(no_mangle)]
pub extern "system" fn MiosStartDevices(is_boot: Bool) {
    install::start_all(match is_boot {
        FALSE => install::When::Plugged,
        _ => install::When::Boot,
    });
}
