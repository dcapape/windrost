//! Where installed apps are recorded, so that other programs can list and remove them: the
//! `Uninstall` key of the registry, as `msiexec` and the classic installers do. The settings
//! window reads it for its page of applications.
//!
//! `advapi32.dll` is loaded when it is needed, so that this program keeps only `kernel32.dll` and
//! `ws2_32.dll` among its own. If it cannot be written, the app still works: it is only missing
//! from the lists of others, and that is said.

use crate::catalog::App;
use crate::store::{self, Installed};
use crate::{say, system};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

const MACHINE: u64 = 0x8000_0002;
const USER: u64 = 0x8000_0001;
const PRODUCTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// The value that says the entry is ours, and of which app.
const OURS: &str = "GestorApp";

type Create = unsafe extern "system" fn(
    u64,
    *const u16,
    u32,
    *const u16,
    u32,
    u32,
    *const u8,
    *mut u64,
    *mut u32,
) -> u32;
type Set = unsafe extern "system" fn(u64, *const u16, u32, u32, *const u8, u32) -> u32;
type Get =
    unsafe extern "system" fn(u64, *const u16, *const u16, u32, *mut u32, *mut u8, *mut u32) -> u32;
type DeleteTree = unsafe extern "system" fn(u64, *const u16) -> u32;
type Close = unsafe extern "system" fn(u64) -> u32;

struct Functions {
    create: Create,
    set: Set,
    get: Get,
    delete_tree: DeleteTree,
    close: Close,
}

fn functions() -> Option<Functions> {
    let module = system::library("advapi32.dll")?;
    let of = |name: &str| system::function(module, name);
    // SAFETY: they are the signatures of those functions of `advapi32.dll`.
    unsafe {
        Some(Functions {
            create: core::mem::transmute::<u64, Create>(of("RegCreateKeyExW")?),
            set: core::mem::transmute::<u64, Set>(of("RegSetValueExW")?),
            get: core::mem::transmute::<u64, Get>(of("RegGetValueW")?),
            delete_tree: core::mem::transmute::<u64, DeleteTree>(of("RegDeleteTreeW")?),
            close: core::mem::transmute::<u64, Close>(of("RegCloseKey")?),
        })
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn path(app: &App) -> String {
    alloc::format!(r"{PRODUCTS}\{}", app.id)
}

/// The name it is shown with: that of its program, with its first letter capital, as in the Start
/// menu. The settings window keeps its accent.
fn shown_name(app: &App) -> String {
    if app.id == "configuracion" {
        return "Configuración".into();
    }
    let program = app.program.unwrap_or(app.id);
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.strip_suffix(".exe").unwrap_or(name);
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + letters.as_str(),
        None => app.id.into(),
    }
}

/// Writes the entry of an app under one root. It says the error of Windows, if there is one.
fn write(functions: &Functions, root: u64, app: &App, installed: &Installed) -> u32 {
    const SET_VALUE: u32 = 2;
    const TEXT: u32 = 1;
    const NUMBER: u32 = 4;
    let folder = store::folder(app);
    let remove = alloc::format!("\"{}\" remove {}", system::own_path(), app.id);
    let publisher = app.repository.split('/').next().unwrap_or_default();
    let icon = match installed.program.ends_with(".exe") {
        true => installed.program.as_str(),
        false => "",
    };
    let texts = [
        ("DisplayName", shown_name(app)),
        ("DisplayVersion", installed.version.clone()),
        ("Publisher", publisher.into()),
        ("InstallDate", system::today()),
        ("InstallLocation", folder.clone()),
        ("UninstallString", remove.clone()),
        ("QuietUninstallString", remove),
        ("DisplayIcon", icon.into()),
        ("Comments", app.purpose.into()),
        (
            "URLInfoAbout",
            alloc::format!("https://github.com/{}", app.repository),
        ),
        (OURS, app.id.into()),
    ];
    let size = (system::folder_size(&folder) >> 10).min(u32::MAX as u64) as u32;
    let is_component = app.library.is_some() || app.is_font();
    let numbers = [
        ("EstimatedSize", size),
        ("NoModify", 1),
        ("NoRepair", 1),
        ("SystemComponent", is_component as u32),
        // It cannot remove itself while it is open.
        ("NoRemove", (app.id == "configuracion") as u32),
    ];
    let mut key = 0;
    // SAFETY: the texts end in a null, and the sizes are those of the data.
    unsafe {
        let error = (functions.create)(
            root,
            wide(&path(app)).as_ptr(),
            0,
            null(),
            0,
            SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        );
        if error != 0 {
            return error;
        }
        let mut failed = 0;
        for (name, text) in texts.iter().filter(|(_, text)| !text.is_empty()) {
            let data: Vec<u8> = wide(text).into_iter().flat_map(u16::to_le_bytes).collect();
            let error = (functions.set)(
                key,
                wide(name).as_ptr(),
                0,
                TEXT,
                data.as_ptr(),
                data.len() as u32,
            );
            if error != 0 && failed == 0 {
                failed = error;
            }
        }
        for (name, number) in numbers.iter().filter(|(_, number)| *number != 0) {
            let error = (functions.set)(
                key,
                wide(name).as_ptr(),
                0,
                NUMBER,
                number.to_le_bytes().as_ptr(),
                4,
            );
            if error != 0 && failed == 0 {
                failed = error;
            }
        }
        (functions.close)(key);
        failed
    }
}

/// Whether the entry under one root is ours, and of this app.
fn is_ours(functions: &Functions, root: u64, app: &App) -> bool {
    const ONLY_TEXT: u32 = 0x2;
    let mut data = [0_u16; 128];
    let mut size = (data.len() * 2) as u32;
    // SAFETY: the texts end in a null, and the size of the room is given.
    let error = unsafe {
        (functions.get)(
            root,
            wide(&path(app)).as_ptr(),
            wide(OURS).as_ptr(),
            ONLY_TEXT,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if error != 0 {
        return false;
    }
    let end = data
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(data.len());
    String::from_utf16_lossy(&data[..end]) == app.id
}

/// Deletes our entry under one root, if it is there.
fn delete(functions: &Functions, root: u64, app: &App) {
    if is_ours(functions, root, app) {
        // SAFETY: the text ends in a null.
        unsafe { (functions.delete_tree)(root, wide(&path(app)).as_ptr()) };
    }
}

/// Records an installed app where other programs look. For all users if it can, and for this one
/// if not, as the classic installers do. In a folder chosen to test `gestor` nothing is recorded:
/// it is not an installation of the system.
pub fn record(app: &App, installed: &Installed) {
    if store::is_chosen() {
        return;
    }
    let Some(functions) = functions() else {
        say!("  Aviso: no se ha podido apuntar en el registro, y no saldrá en Aplicaciones");
        return;
    };
    let other = match write(&functions, MACHINE, app, installed) {
        0 => USER,
        _ if write(&functions, USER, app, installed) == 0 => MACHINE,
        error => {
            say!(
                "  Aviso: no se ha podido apuntar en el registro (error {error}), \
                 y no saldrá en Aplicaciones"
            );
            return;
        }
    };
    // The one of before, under the other root, would be shown twice and with its old version.
    delete(&functions, other, app);
}

/// Takes the entry of an app away, from wherever it was written.
pub fn forget(app: &App) {
    if store::is_chosen() {
        return;
    }
    if let Some(functions) = functions() {
        delete(&functions, MACHINE, app);
        delete(&functions, USER, app);
    }
}
