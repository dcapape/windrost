//! Small dialogs of the tasks: the program that one opens, and the name of a folder.

use crate::form::*;
use crate::native::*;
use ordenes::either;
use ordenes::tasks::definition::Action;
use std::cell::RefCell;

const PROGRAM: u16 = 100;
const BROWSE: u16 = 101;
const ARGUMENTS: u16 = 102;
const FOLDER: u16 = 103;
const NAME: u16 = 104;

/// The file that is chosen for the field of a program.
pub fn browse(dialog: Window, id: u16) {
    let title = either!("Elegir programa", "Choose Program");
    let filter = either!(
        "Programas\0*.exe;*.bat;*.cmd\0Todos los archivos\0*.*\0",
        "Programs\0*.exe;*.bat;*.cmd\0All files\0*.*\0"
    );
    if let Some(file) = dialog.ask_file(title, (filter, "exe"), false) {
        dialog.item(id).set_text(&file);
    }
}

/// Changes one, or makes another one. `None` if it is canceled.
pub fn ask(owner: Window, old: Option<&Action>) -> Option<Action> {
    let is_new = old.is_none();
    let old = old.cloned().unwrap_or_default();
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        label(either!("&Programa:", "&Program:"), [10, 12, 66, 10]),
        field(ws::TAB_STOP, PROGRAM, [78, 10, 116, 13]),
        button(BROWSE, either!("E&xaminar…", "B&rowse…"), [198, 9, 54, 15]),
        label(either!("&Argumentos:", "&Arguments:"), [10, 29, 66, 10]),
        field(ws::TAB_STOP, ARGUMENTS, [78, 27, 174, 13]),
        label(either!("&Iniciar en:", "&Start in:"), [10, 46, 66, 10]),
        field(ws::TAB_STOP, FOLDER, [78, 44, 174, 13]),
        accept(either!("Aceptar", "OK"), [139, 67, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [198, 67, 54, 15]),
    ];
    let start = |dialog: Window| {
        dialog.item(PROGRAM).set_text(&old.program);
        dialog.item(ARGUMENTS).set_text(&old.arguments);
        dialog.item(FOLDER).set_text(&old.folder);
    };
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        let text = |id: u16| dialog.item(id).text().trim().to_owned();
        match id {
            BROWSE => browse(dialog, PROGRAM),
            OK if text(PROGRAM).trim_matches('"').is_empty() => dialog.error(either!(
                "Escribe qué programa tiene que abrir.",
                "Write which program it has to start."
            )),
            OK => {
                *found.borrow_mut() = Some(Action {
                    id: old.id.clone(),
                    program: text(PROGRAM).trim_matches('"').into(),
                    arguments: text(ARGUMENTS),
                    folder: text(FOLDER),
                });
                return Some(1);
            }
            _ => {}
        }
        None
    };
    let title = match is_new {
        true => either!("Nueva acción", "New Action"),
        false => either!("Editar acción", "Edit Action"),
    };
    open(owner, title, [262, 90], &items, &start, &mut act);
    found.into_inner()
}

/// The name of a new folder.
pub fn ask_folder(owner: Window) -> Option<String> {
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        label(either!("&Nombre:", "&Name:"), [10, 12, 40, 10]),
        field(ws::TAB_STOP, NAME, [52, 10, 140, 13]),
        accept(either!("Aceptar", "OK"), [79, 32, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [138, 32, 54, 15]),
    ];
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        if id == OK {
            let name = dialog.item(NAME).text().trim().to_owned();
            if name.is_empty() || name.contains(['\\', '/']) {
                dialog.error(either!(
                    "Escribe un nombre para la carpeta, sin barras.",
                    "Write a name for the folder, without slashes."
                ));
                return None;
            }
            *found.borrow_mut() = Some(name);
            return Some(1);
        }
        None
    };
    let title = either!("Nueva carpeta", "New Folder");
    open(owner, title, [202, 55], &items, &|_| {}, &mut act);
    found.into_inner()
}
