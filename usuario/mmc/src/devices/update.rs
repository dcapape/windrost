//! The assistant that gives a driver to a device: the best one of the Internet and of those that the
//! computer has, one chosen among the latter, or that of a folder. Windows has its own one, `DiShowUpdateDevice`.

use super::model::{self, Device};
use super::online::{self, Package, Problem, Progress};
use super::window::{Outcome, tell_restart, why};
use super::words;
use crate::form::*;
use crate::native::*;
use crate::properties::{LIST, LIST_ADD};
use ordenes::drivers::{Available, Driver};
use ordenes::{drivers, either};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::Arc;
use std::sync::mpsc::{TryRecvError, channel};
use std::thread;

const SEARCH: u16 = 100;
const BROWSE: u16 = 101;
const FOLDER: u16 = 102;
const CHOOSE: u16 = 103;
const DEEP: u16 = 104;
const PICK: u16 = 105;
const DRIVERS: u16 = 106;
const SIGNED: u16 = 107;
const STATE: u16 = 108;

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
            Err(drivers::CANCELLED) => return Err(drivers::CANCELLED),
            Err(code) if !has_one => result = Err(code),
            Err(_) => {}
        }
    }
    result
}

enum Way {
    Search,
    Browse,
    Pick,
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
                "Busca el mejor en Internet y entre los que ya tiene este equipo.",
                "Looks for the best one on the Internet and among those of this computer."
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
        button(
            PICK,
            either!(
                "Elegir en una &lista de controladores disponibles",
                "&Let me pick from a list of available drivers"
            ),
            [12, 126, 236, 20],
        ),
        label(
            either!(
                "Los que se han añadido a este equipo y son para el dispositivo.",
                "Those added to this computer that are for the device."
            ),
            [20, 149, 228, 10],
        ),
        button(CANCEL, either!("Cancelar", "Cancel"), [194, 170, 54, 15]),
    ];
    let chosen = Cell::new(None);
    let mut act = |_: Window, id: u16| {
        let way = match id {
            SEARCH => Way::Search,
            BROWSE => Way::Browse,
            PICK => Way::Pick,
            _ => return None,
        };
        chosen.set(Some(way));
        Some(1)
    };
    let title = either!("Actualizar controladores", "Update Drivers");
    open(owner, title, [260, 193], &items, &|_| {}, &mut act);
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

/// The one of the list that is chosen.
fn ask_which(owner: Window, all: &[Driver]) -> Option<usize> {
    const TELLS: u32 = 1;
    const FREE_HEIGHT: u32 = 0x100;
    const SIDEWAYS: u32 = 0x10_0000;
    const CHOSEN: u32 = 0x188;
    const CHOOSE: u32 = 0x186;
    const SET_WIDTH: u32 = 0x194;
    let style = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | TELLS | FREE_HEIGHT | SIDEWAYS;
    let items = [
        label(
            either!(
                "&Controladores compatibles con el dispositivo:",
                "&Drivers that are compatible with the device:"
            ),
            [12, 12, 276, 10],
        ),
        item(LIST, style, DRIVERS, "", [12, 24, 276, 74]),
        item(STATIC, 0, SIGNED, "", [12, 104, 276, 18]),
        accept(either!("Siguiente", "Next"), [174, 128, 54, 15]),
        button_of_cancel([234, 128, 54, 15]),
    ];
    let chosen = |dialog: Window| dialog.item(DRIVERS).send(CHOSEN, 0, 0) as usize;
    let tell = |dialog: Window| {
        let Some(one) = all.get(chosen(dialog)) else {
            return;
        };
        let text = match drivers::signer(&one.inf) {
            Ok(name) => either!(
                format!("Este controlador está firmado digitalmente por {name}."),
                format!("This driver is digitally signed by {name}.")
            ),
            Err(code) => why(code),
        };
        dialog.item(SIGNED).set_text(&text);
    };
    let begin = |dialog: Window| {
        let list = dialog.item(DRIVERS);
        let mut widest = 0;
        for one in all {
            let line = format!(
                "{} — {} — {} ({})",
                one.description,
                one.provider,
                one.version,
                words::date(one.date, false)
            );
            widest = widest.max(line.chars().count());
            let line = ordenes::registry::wide(&line);
            list.send(LIST_ADD, 0, line.as_ptr() as isize);
        }
        list.send(SET_WIDTH, widest * 7, 0);
        list.send(CHOOSE, 0, 0);
        tell(dialog);
    };
    let found = Cell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            DRIVERS => tell(dialog),
            OK => {
                found.set(Some(chosen(dialog)).filter(|&at| at < all.len()));
                return found.get().map(|_| 1);
            }
            _ => {}
        }
        None
    };
    let title = either!("Actualizar controladores", "Update Drivers");
    open(owner, title, [300, 151], &items, &begin, &mut act);
    found.into_inner()
}

fn button_of_cancel(area: [i16; 4]) -> Item<'static> {
    let text = either!("Cancelar", "Cancel");
    item(BUTTON, ws::TAB_STOP, CANCEL, text, area)
}

/// `None` if it is canceled.
fn pick(owner: Window, device: &Device) -> Option<Result<bool, u32>> {
    let available = match Available::of(&device.id) {
        Ok(available) if available.drivers.is_empty() => return Some(Err(drivers::NO_DRIVER)),
        Ok(available) => available,
        Err(code) => return Some(Err(code)),
    };
    let at = ask_which(owner, &available.drivers)?;
    Some(available.install(owner.0, at))
}

/// Looks on the Internet, showing how it goes. `None` if it is canceled.
fn look_online(owner: Window, device: &Device) -> Option<Result<Option<Package>, Problem>> {
    const PERIOD: u32 = 100;
    let progress = Arc::new(Progress::default());
    let (sender, receiver) = channel();
    let (id, own) = (device.id.clone(), progress.clone());
    // If it is canceled, it ends on its own, and lets go of what it had downloaded.
    thread::spawn(move || _ = sender.send(online::search(&id, &own)));
    let items = [
        label(&device.name, [12, 10, 236, 10]),
        item(
            STATIC,
            0,
            STATE,
            either!(
                "Buscando controladores en Internet…",
                "Searching for drivers on the Internet…"
            ),
            [12, 26, 236, 10],
        ),
        button_of_cancel([194, 46, 54, 15]),
    ];
    let begin = |dialog: Window| {
        // SAFETY: it has no requirements.
        unsafe { SetTimer(dialog.0, 1, PERIOD, 0) };
    };
    let (mut found, mut shown) = (None, None);
    let mut act = |dialog: Window, id: u16| {
        if id != TICK {
            return None;
        }
        match receiver.try_recv() {
            Ok(result) => found = Some(result),
            Err(TryRecvError::Empty) => {
                let percent = progress.percent();
                if percent != shown
                    && let Some(percent) = percent
                {
                    dialog.item(STATE).set_text(&either!(
                        format!("Descargando el controlador: {percent} %"),
                        format!("Downloading the driver: {percent}%")
                    ));
                }
                shown = percent;
                return None;
            }
            Err(TryRecvError::Disconnected) => found = Some(Err(Problem::Damaged)),
        }
        Some(1)
    };
    let title = either!("Actualizar controladores", "Update Drivers");
    open(owner, title, [260, 69], &items, &begin, &mut act);
    if found.is_none() {
        progress.stop();
    }
    found
}

fn why_not(problem: Problem) -> String {
    let text = match problem {
        Problem::Connection(code) => {
            return either!(
                format!("no hay conexión con el servidor (error {code})."),
                format!("the server cannot be reached (error {code}).")
            );
        }
        Problem::Status(code) => {
            return either!(
                format!("el servidor responde con el error {code}."),
                format!("the server answers with error {code}.")
            );
        }
        Problem::Disk(code) => {
            return either!(
                format!("no se puede guardar en el disco (error {code})."),
                format!("it cannot be saved to the disk (error {code}).")
            );
        }
        Problem::Later([major, minor, patch, _]) => {
            return either!(
                format!(
                    "En Internet hay un controlador, pero necesita windrost {major}.{minor}.{patch} \
                     o posterior. Este es {}.",
                    env!("CARGO_PKG_VERSION")
                ),
                format!(
                    "There is a driver on the Internet, but it needs windrost \
                     {major}.{minor}.{patch} or later. This is {}.",
                    env!("CARGO_PKG_VERSION")
                )
            );
        }
        Problem::Cancelled => either!("se ha cancelado.", "it has been canceled."),
        Problem::NoCatalogue => either!(
            "lo que hay en su dirección no es un catálogo de controladores.",
            "what is at its address is not a catalog of drivers."
        ),
        Problem::Insecure => either!(
            "la dirección de la descarga no es segura.",
            "the address of the download is not secure."
        ),
        Problem::Changed => either!(
            "lo que se ha descargado no es lo que dice el catálogo, y no se ha instalado.",
            "what has been downloaded is not what the catalog says, and it has not been installed."
        ),
        Problem::Damaged => either!("el paquete está dañado.", "the package is damaged."),
    };
    text.into()
}

/// The best one of the Internet and of this computer, and why the Internet could not be looked at.
fn search(owner: Window, device: &Device) -> Option<(Result<bool, u32>, Option<Problem>)> {
    let own = || drivers::update(owner.0, &device.id);
    let package = match look_online(owner, device)? {
        Ok(Some(package)) => package,
        Ok(None) => return Some((own(), None)),
        Err(problem) => return Some((own(), Some(problem))),
    };
    let result = match install_from(owner, device, &package.folder(), true) {
        Err(drivers::CANCELLED) => Err(drivers::CANCELLED),
        // This computer may have a better one.
        result => match own() {
            Ok(needs_restart) => Ok(needs_restart || result == Ok(true)),
            Err(_) if result.is_ok() => result,
            Err(code @ (drivers::ALREADY_BEST | drivers::NO_DRIVER)) => match result {
                Err(drivers::NO_DRIVER) => Err(code),
                result => result,
            },
            Err(code) => Err(code),
        },
    };
    Some((result, None))
}

pub fn ask(owner: Window, device: &Device) -> Outcome {
    let mut problem = None;
    let result = match choose_way(owner, &device.name) {
        Some(Way::Search) => match search(owner, device) {
            Some((result, found)) => {
                problem = found;
                result
            }
            None => return Outcome::Nothing,
        },
        Some(Way::Browse) => match ask_folder(owner) {
            Some((folder, is_deep)) => install_from(owner, device, &folder, is_deep),
            None => return Outcome::Nothing,
        },
        Some(Way::Pick) => match pick(owner, device) {
            Some(result) => result,
            None => return Outcome::Nothing,
        },
        None => return Outcome::Nothing,
    };
    let is_without = matches!(result, Err(drivers::NO_DRIVER));
    let say = |text: &str| {
        let text = format!("{}\r\n\r\n{text}", device.name);
        let Some(problem) = problem else {
            return owner.inform(&text);
        };
        let reason = why_not(problem);
        if let Problem::Later(_) = problem {
            // Without any in this computer, that is all that there is to say.
            return owner.inform(&match is_without {
                true => format!("{}\r\n\r\n{reason}", device.name),
                false => format!("{text}\r\n\r\n{reason}"),
            });
        }
        owner.error(&either!(
            format!("{text}\r\n\r\nSolo se ha buscado en este equipo. En Internet no se ha podido: {reason}"),
            format!("{text}\r\n\r\nOnly this computer has been searched. The Internet could not be: {reason}")
        ));
    };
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
        Err(drivers::CANCELLED) => Outcome::Nothing,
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
