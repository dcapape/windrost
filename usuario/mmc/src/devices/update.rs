//! The assistant that gives a driver to a device: the best one of those that the computer has, or
//! that of a folder. Windows has its own one, `DiShowUpdateDevice`.

use super::model::{self, Device};
use super::window::{Outcome, tell_restart, why};
use super::words;
use crate::form::*;
use crate::native::*;
use ordenes::{drivers, either};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::null;

const SEARCH: u16 = 100;
const BROWSE: u16 = 101;
const FOLDER: u16 = 102;
const CHOOSE: u16 = 103;
const DEEP: u16 = 104;

/// `BROWSEINFOW`.
#[repr(C)]
struct Browse {
    owner: usize,
    root: *const u8,
    name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: usize,
    data: isize,
    image: i32,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHBrowseForFolderW(asked: *const Browse) -> *mut u8;
    fn SHGetPathFromIDListW(list: *const u8, path: *mut u16) -> i32;
    fn ILFree(list: *mut u8);
}

/// `None` if it is canceled.
fn choose_folder(owner: Window) -> Option<String> {
    const ONLY_FOLDERS: u32 = 1;
    const NEW_STYLE: u32 = 0x40;
    let title = ordenes::registry::wide(either!(
        "Elige la carpeta que tiene los controladores.",
        "Select the folder that contains the drivers."
    ));
    let mut path = vec![0; 260];
    let asked = Browse {
        owner: owner.0,
        root: null(),
        name: path.as_mut_ptr(),
        title: title.as_ptr(),
        flags: ONLY_FOLDERS | NEW_STYLE,
        callback: 0,
        data: 0,
        image: 0,
    };
    // SAFETY: the texts end in a null, the buffer has `MAX_PATH`, and the list is let go of.
    unsafe {
        let list = SHBrowseForFolderW(&asked);
        if list.is_null() {
            return None;
        }
        let is_done = SHGetPathFromIDListW(list, path.as_mut_ptr()) != 0;
        ILFree(list);
        is_done.then(|| ordenes::registry::until_null(&path))
    }
}

/// The `.inf` files of a folder.
fn files(folder: &Path, is_deep: bool) -> Vec<PathBuf> {
    let (mut found, mut folders) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(folder) = folders.pop() {
        for one in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = one.path();
            // Links could go round in circles.
            if one.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.extend(is_deep.then_some(path));
            } else if path
                .extension()
                .is_some_and(|end| end.eq_ignore_ascii_case("inf"))
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Tries all of them: each one only takes the place of a worse one.
fn install_from(
    window: Window,
    device: &Device,
    folder: &Path,
    is_deep: bool,
) -> Result<bool, u32> {
    let (mut result, mut has_one) = (Err(drivers::NO_DRIVER), false);
    for path in files(folder, is_deep) {
        match drivers::update_with(window.0, &device.id, &path.to_string_lossy()) {
            Ok(needs_restart) => {
                result = Ok(needs_restart || result == Ok(true));
                has_one = true;
            }
            // What is not for this device does not matter, but why the one that is has failed does.
            Err(drivers::FOR_NONE) => {}
            Err(code) if !has_one => result = Err(code),
            Err(_) => {}
        }
    }
    result
}

enum Way {
    Search,
    Browse,
}

fn choose_way(owner: Window, name: &str) -> Option<Way> {
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        label(name, [12, 10, 236, 10]),
        label(
            either!(
                "¿Cómo quieres buscar los controladores?",
                "How do you want to search for drivers?"
            ),
            [12, 24, 236, 10],
        ),
        button(
            SEARCH,
            either!(
                "Buscar controladores &automáticamente",
                "Search &automatically for drivers"
            ),
            [12, 42, 236, 20],
        ),
        label(
            either!(
                "Elige el mejor de los que ya se han añadido a este equipo.",
                "Chooses the best one of those already added to this computer."
            ),
            [20, 65, 228, 10],
        ),
        button(
            BROWSE,
            either!(
                "&Buscar controladores en mi equipo",
                "B&rowse my computer for drivers"
            ),
            [12, 84, 236, 20],
        ),
        label(
            either!(
                "Instala el de la carpeta que elijas.",
                "Installs the one of the folder that you choose."
            ),
            [20, 107, 228, 10],
        ),
        button(CANCEL, either!("Cancelar", "Cancel"), [194, 128, 54, 15]),
    ];
    let chosen = Cell::new(None);
    let mut act = |_: Window, id: u16| {
        let way = match id {
            SEARCH => Way::Search,
            BROWSE => Way::Browse,
            _ => return None,
        };
        chosen.set(Some(way));
        Some(1)
    };
    let title = either!("Actualizar controladores", "Update Drivers");
    open(owner, title, [260, 151], &items, &|_| {}, &mut act);
    chosen.into_inner()
}

/// The folder, and whether those inside also count.
fn ask_folder(owner: Window) -> Option<(PathBuf, bool)> {
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        label(
            either!(
                "Buscar controladores en esta &ubicación:",
                "&Search for drivers in this location:"
            ),
            [12, 12, 236, 10],
        ),
        field(ws::TAB_STOP, FOLDER, [12, 26, 176, 13]),
        button(CHOOSE, either!("E&xaminar…", "B&rowse…"), [194, 25, 54, 15]),
        check(
            either!("&Incluir subcarpetas", "&Include subfolders"),
            DEEP,
            [12, 46, 176, 11],
        ),
        accept(either!("Siguiente", "Next"), [134, 70, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [194, 70, 54, 15]),
    ];
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            CHOOSE => {
                if let Some(folder) = choose_folder(dialog) {
                    dialog.item(FOLDER).set_text(&folder);
                }
            }
            OK => {
                let folder = dialog.item(FOLDER).text();
                let folder = PathBuf::from(folder.trim().trim_matches('"'));
                if !folder.is_dir() {
                    dialog.error(either!(
                        "Esa carpeta no existe.",
                        "That folder does not exist."
                    ));
                    return None;
                }
                *found.borrow_mut() = Some((folder, is_checked(dialog, DEEP)));
                return Some(1);
            }
            _ => {}
        }
        None
    };
    let begin = |dialog: Window| set_checked(dialog, DEEP, true);
    let title = either!("Actualizar controladores", "Update Drivers");
    open(owner, title, [260, 93], &items, &begin, &mut act);
    found.into_inner()
}

pub fn ask(owner: Window, device: &Device) -> Outcome {
    let result = match choose_way(owner, &device.name) {
        Some(Way::Search) => drivers::update(owner.0, &device.id),
        Some(Way::Browse) => match ask_folder(owner) {
            Some((folder, is_deep)) => install_from(owner, device, &folder, is_deep),
            None => return Outcome::Nothing,
        },
        None => return Outcome::Nothing,
    };
    let say = |text: &str| owner.inform(&format!("{}\r\n\r\n{text}", device.name));
    match result {
        Ok(needs_restart) => {
            let now = model::list(false)
                .into_iter()
                .find(|one| one.id == device.id);
            let now = now.unwrap_or_else(|| device.clone());
            let name = &now.name;
            // It may be installed and not start.
            match now.problem {
                0 => owner.inform(&either!(
                    format!("Se ha actualizado el controlador.\r\n\r\n{name}"),
                    format!("Your drivers have been updated.\r\n\r\n{name}")
                )),
                _ => owner.error(&either!(
                    format!(
                        "El controlador se ha instalado, pero:\r\n\r\n{name}\r\n{}",
                        words::state(&now)
                    ),
                    format!(
                        "The driver has been installed, but:\r\n\r\n{name}\r\n{}",
                        words::state(&now)
                    )
                )),
            }
            tell_restart(owner, needs_restart);
            Outcome::Done
        }
        Err(drivers::ALREADY_BEST) => {
            say(either!(
                "Los mejores controladores para el dispositivo ya están instalados.",
                "The best drivers for your device are already installed."
            ));
            Outcome::Nothing
        }
        Err(drivers::NO_DRIVER) => {
            say(either!(
                "No se ha encontrado ningún controlador para este dispositivo.",
                "No drivers were found for this device."
            ));
            Outcome::Nothing
        }
        Err(code) => {
            owner.error(&format!("{}\r\n\r\n{}", device.name, why(code)));
            Outcome::Nothing
        }
    }
}
