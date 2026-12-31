//! What can be changed of the devices. Reading them is in `ordenes::devices`.

use crate::native::{Window, lookup};
pub use ordenes::devices::*;
use ordenes::either;
use std::ptr::null;

/// `SP_PROPCHANGE_PARAMS`.
#[repr(C)]
struct Change {
    size: u32,
    function: u32,
    state: u32,
    scope: u32,
    profile: u32,
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiSetClassInstallParamsW(
        list: usize,
        info: *const Info,
        parameters: *const Change,
        size: u32,
    ) -> i32;
    fn SetupDiCallClassInstaller(function: u32, list: usize, info: *const Info) -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(device: *mut u32, id: *const u16, flags: u32) -> u32;
    fn CM_Reenumerate_DevNode(device: u32, flags: u32) -> u32;
    fn CM_MapCrToWin32Err(result: u32, other: u32) -> u32;
}

/// Looks again at everything.
pub fn scan() -> Result<(), u32> {
    let mut root = 0;
    // SAFETY: without an ID, it is the root.
    let result = unsafe {
        match CM_Locate_DevNodeW(&mut root, null(), 0) {
            0 => CM_Reenumerate_DevNode(root, 0),
            error => error,
        }
    };
    match result {
        0 => Ok(()),
        // SAFETY: it has no requirements.
        error => Err(unsafe { CM_MapCrToWin32Err(error, error) }),
    }
}

pub fn set_enabled(id: &str, is_enabled: bool) -> Result<(), u32> {
    const PROPERTY_CHANGE: u32 = 0x12;
    const ENABLE: u32 = 1;
    const DISABLE: u32 = 2;
    const EVERYWHERE: u32 = 1;
    /// Of what all these structures start with.
    const HEADER: u32 = 8;
    let (list, info) = List::with(id)?;
    let change = Change {
        size: HEADER,
        function: PROPERTY_CHANGE,
        state: if is_enabled { ENABLE } else { DISABLE },
        scope: EVERYWHERE,
        profile: 0,
    };
    let size = size_of::<Change>() as u32;
    // SAFETY: the structures say their sizes, and last until the end.
    let is_done = unsafe {
        SetupDiSetClassInstallParamsW(list.0, &info, &change, size) != 0
            && SetupDiCallClassInstaller(PROPERTY_CHANGE, list.0, &info) != 0
    };
    is_done.then_some(()).ok_or_else(last_error)
}

/// `DiUninstallDevice` and `DiShowUpdateDevice`, which are not in every Windows.
fn with_newdev(name: &std::ffi::CStr, window: Window, id: &str) -> Result<(), u32> {
    const NO_SUCH_FUNCTION: u32 = 127;
    type Function = unsafe extern "system" fn(usize, usize, *const Info, u32, *mut i32) -> i32;
    let function = lookup("newdev.dll", name);
    if function == 0 {
        return Err(NO_SUCH_FUNCTION);
    }
    let (list, info) = List::with(id)?;
    let mut needs_restart = 0;
    // SAFETY: both have this shape, and the structure says its size.
    let is_done = unsafe {
        let function: Function = std::mem::transmute(function);
        function(window.0, list.0, &info, 0, &mut needs_restart) != 0
    };
    if !is_done {
        return Err(last_error());
    }
    if needs_restart != 0 {
        window.inform(either!(
            "Reinicia el equipo para que el cambio termine de aplicarse.",
            "Restart the computer for the change to take full effect."
        ));
    }
    Ok(())
}

pub fn uninstall(window: Window, id: &str) -> Result<(), u32> {
    with_newdev(c"DiUninstallDevice", window, id)
}

/// Opens the assistant of Windows.
pub fn update(window: Window, id: &str) -> Result<(), u32> {
    with_newdev(c"DiShowUpdateDevice", window, id)
}
