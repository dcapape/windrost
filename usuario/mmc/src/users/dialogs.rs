//! The dialogs: a new user, a new group, another password, another name, and choosing accounts.

use super::model::{self, Group, Member, User};
use crate::form::*;
use crate::native::*;
use crate::paint::set_enabled;
use crate::properties::{LIST, LIST_ADD};
use ordenes::either;
use ordenes::registry::wide;
use std::cell::RefCell;

const NAME: u16 = 100;
const FULL_NAME: u16 = 101;
const COMMENT: u16 = 102;
const PASSWORD: u16 = 103;
const AGAIN: u16 = 104;
pub const MUST_CHANGE: u16 = 105;
pub const CANNOT_CHANGE: u16 = 106;
pub const IS_DISABLED: u16 = 107;
const MEMBERS: u16 = 108;
const ADD: u16 = 109;
const REMOVE: u16 = 110;

const HIDDEN: u32 = 0x20;
/// The most characters in a name.
const MOST_NAME: usize = 20;

const EMPTY_LIST: u32 = 0x184;
const IS_CHOSEN: u32 = 0x187;
const SEVERAL: u32 = 0x800;
const TELLS: u32 = 1;
const FREE_HEIGHT: u32 = 0x100;

pub fn button(id: u16, text: &str, area: [i16; 4]) -> Item<'_> {
    item(BUTTON, ws::TAB_STOP, id, text, area)
}

/// One in which several can be chosen.
pub fn list(id: u16, area: [i16; 4]) -> Item<'static> {
    let style = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | FREE_HEIGHT | SEVERAL | TELLS;
    item(LIST, style, id, "", area)
}

pub fn fill_list<'a>(list: Window, names: impl Iterator<Item = &'a str>) {
    list.quietly(|| {
        list.send(EMPTY_LIST, 0, 0);
        for name in names {
            list.send(LIST_ADD, 0, wide(name).as_ptr() as isize);
        }
    });
}

/// Which ones are chosen among the first `count`.
pub fn chosen_in(list: Window, count: usize) -> Vec<usize> {
    let is_chosen = |at: &usize| list.send(IS_CHOSEN, *at, 0) > 0;
    (0..count).filter(is_chosen).collect()
}

/// A password that has to change cannot be one that its user does not change.
pub fn agree(dialog: Window) {
    let must = is_checked(dialog, MUST_CHANGE);
    if must {
        set_checked(dialog, CANNOT_CHANGE, false);
    }
    let cannot = is_checked(dialog, CANNOT_CHANGE);
    set_enabled(dialog.item(CANNOT_CHANGE), !must);
    set_enabled(dialog.item(MUST_CHANGE), !cannot);
}

/// What the two fields say, if they are equal.
fn password(dialog: Window) -> Option<String> {
    let [first, again] = [PASSWORD, AGAIN].map(|id| dialog.item(id).text());
    if first == again {
        return Some(first);
    }
    dialog.error(either!(
        "Las contraseñas no son iguales.",
        "The passwords do not match."
    ));
    dialog.item(PASSWORD).set_text("");
    dialog.item(AGAIN).set_text("");
    dialog.item(PASSWORD).focus();
    None
}

/// The name that is written, if there is one.
fn name_in(dialog: Window) -> Option<String> {
    let name = dialog.item(NAME).text().trim().to_owned();
    if name.is_empty() {
        dialog.error(either!("Escribe un nombre.", "Write a name."));
        dialog.item(NAME).focus();
        return None;
    }
    Some(name)
}

/// It stays open to create several. Returns the last one.
pub fn new_user(owner: Window, failed: &dyn Fn(Window, u32)) -> Option<String> {
    let close = either!("Cerrar", "Close");
    let items = [
        label(
            either!("&Nombre de usuario:", "&User name:"),
            [10, 12, 82, 10],
        ),
        field(ws::TAB_STOP, NAME, [94, 10, 158, 13]),
        label(
            either!("Nombre &completo:", "&Full name:"),
            [10, 29, 82, 10],
        ),
        field(ws::TAB_STOP, FULL_NAME, [94, 27, 158, 13]),
        label(either!("&Descripción:", "&Description:"), [10, 46, 82, 10]),
        field(ws::TAB_STOP, COMMENT, [94, 44, 158, 13]),
        label(either!("C&ontraseña:", "&Password:"), [10, 69, 82, 10]),
        field(ws::TAB_STOP | HIDDEN, PASSWORD, [94, 67, 158, 13]),
        label(
            either!("Con&firmar contraseña:", "&Confirm password:"),
            [10, 86, 82, 10],
        ),
        field(ws::TAB_STOP | HIDDEN, AGAIN, [94, 84, 158, 13]),
        check(must_change_text(), MUST_CHANGE, [10, 106, 242, 11]),
        check(cannot_change_text(), CANNOT_CHANGE, [10, 120, 242, 11]),
        check(disabled_text(), IS_DISABLED, [10, 134, 242, 11]),
        accept(either!("C&rear", "C&reate"), [139, 154, 54, 15]),
        button(CANCEL, close, [198, 154, 54, 15]),
    ];
    let start = |dialog: Window| {
        dialog.item(NAME).send(EM_SET_LIMIT, MOST_NAME, 0);
        set_checked(dialog, MUST_CHANGE, true);
        agree(dialog);
    };
    let created = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            MUST_CHANGE | CANNOT_CHANGE => agree(dialog),
            OK => {
                let text = |id: u16| dialog.item(id).text().trim().to_owned();
                let (name, password) = (name_in(dialog)?, password(dialog)?);
                let user = User {
                    name,
                    full_name: text(FULL_NAME),
                    comment: text(COMMENT),
                    is_disabled: is_checked(dialog, IS_DISABLED),
                    must_change: is_checked(dialog, MUST_CHANGE),
                    cannot_change: is_checked(dialog, CANNOT_CHANGE),
                    ..User::default()
                };
                if let Err(code) = model::create_user(&user, &password) {
                    failed(dialog, code);
                    return None;
                }
                *created.borrow_mut() = Some(user.name);
                for id in [NAME, FULL_NAME, COMMENT, PASSWORD, AGAIN] {
                    dialog.item(id).set_text("");
                }
                dialog.item(NAME).focus();
            }
            _ => {}
        }
        None
    };
    let title = either!("Usuario nuevo", "New User");
    open(owner, title, [262, 177], &items, &start, &mut act);
    created.into_inner()
}

pub fn must_change_text() -> &'static str {
    either!(
        "El usuario &debe cambiar la contraseña al iniciar sesión",
        "User &must change password at next logon"
    )
}

pub fn cannot_change_text() -> &'static str {
    either!(
        "El usuario no &puede cambiar la contraseña",
        "U&ser cannot change password"
    )
}

pub fn disabled_text() -> &'static str {
    either!("La cuenta está des&habilitada", "Account is disa&bled")
}

pub fn new_group(owner: Window, failed: &dyn Fn(Window, u32)) -> Option<String> {
    let items = [
        label(
            either!("&Nombre de grupo:", "&Group name:"),
            [10, 12, 82, 10],
        ),
        field(ws::TAB_STOP, NAME, [94, 10, 158, 13]),
        label(either!("&Descripción:", "&Description:"), [10, 29, 82, 10]),
        field(ws::TAB_STOP, COMMENT, [94, 27, 158, 13]),
        label(either!("&Miembros:", "&Members:"), [10, 47, 242, 10]),
        list(MEMBERS, [10, 58, 242, 70]),
        button(ADD, either!("&Agregar…", "&Add…"), [10, 133, 54, 15]),
        button(REMOVE, either!("&Quitar", "&Remove"), [69, 133, 54, 15]),
        accept(either!("C&rear", "C&reate"), [139, 156, 54, 15]),
        button(CANCEL, either!("Cerrar", "Close"), [198, 156, 54, 15]),
    ];
    let mut members: Vec<Member> = Vec::new();
    let created = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            ADD | REMOVE => change_members(dialog, id == ADD, MEMBERS, &mut members, failed),
            OK => {
                let group = Group {
                    name: name_in(dialog)?,
                    comment: dialog.item(COMMENT).text().trim().into(),
                };
                if let Err(code) = model::create_group(&group) {
                    failed(dialog, code);
                    return None;
                }
                for one in &members {
                    if let Err(code) = model::change_member(&group.name, &one.sid, true) {
                        failed(dialog, code);
                    }
                }
                *created.borrow_mut() = Some(group.name);
                members.clear();
                dialog.item(NAME).set_text("");
                dialog.item(COMMENT).set_text("");
                fill_list(dialog.item(MEMBERS), std::iter::empty());
                dialog.item(NAME).focus();
            }
            _ => {}
        }
        None
    };
    let title = either!("Grupo nuevo", "New Group");
    open(owner, title, [262, 179], &items, &|_| {}, &mut act);
    created.into_inner()
}

/// What the buttons under a list of members do.
pub fn change_members(
    dialog: Window,
    is_added: bool,
    list: u16,
    members: &mut Vec<Member>,
    failed: &dyn Fn(Window, u32),
) {
    let list = dialog.item(list);
    if is_added {
        let others = model::candidates().map(|mut all| {
            all.retain(|one| !members.iter().any(|member| member.sid == one.sid));
            all
        });
        let others = match others {
            Ok(others) => others,
            Err(code) => return failed(dialog, code),
        };
        let names: Vec<&str> = others.iter().map(|one| one.name.as_str()).collect();
        let title = either!("Seleccionar usuarios", "Select Users");
        let chosen = choose(dialog, title, &names);
        members.extend(chosen.into_iter().map(|at| others[at].clone()));
        members.sort_by_key(|one| one.name.to_lowercase());
    } else {
        for at in chosen_in(list, members.len()).into_iter().rev() {
            members.remove(at);
        }
    }
    fill_list(list, members.iter().map(|one| one.name.as_str()));
}

/// Which ones of these are chosen.
pub fn choose(owner: Window, title: &str, names: &[&str]) -> Vec<usize> {
    if names.is_empty() {
        owner.inform(either!(
            "No queda ninguno por agregar.",
            "There are none left to add."
        ));
        return Vec::new();
    }
    let items = [
        list(NAME, [10, 10, 180, 110]),
        accept(either!("Aceptar", "OK"), [77, 127, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [136, 127, 54, 15]),
    ];
    let start = |dialog: Window| fill_list(dialog.item(NAME), names.iter().copied());
    let found = RefCell::new(Vec::new());
    let mut act = |dialog: Window, id: u16| {
        if id != OK {
            return None;
        }
        *found.borrow_mut() = chosen_in(dialog.item(NAME), names.len());
        Some(1)
    };
    open(owner, title, [200, 150], &items, &start, &mut act);
    found.into_inner()
}

/// Says whether it has changed.
pub fn set_password(owner: Window, name: &str, failed: &dyn Fn(Window, u32)) -> bool {
    let items = [
        label(
            either!(
                "La contraseña nueva vale desde la próxima vez que esa cuenta inicie sesión. Si la \
                 dejas vacía, la cuenta no tendrá contraseña.",
                "The new password counts from the next time that account signs in. If you leave it \
                 empty, the account will have no password."
            ),
            [10, 10, 242, 28],
        ),
        label(
            either!("&Contraseña nueva:", "&New password:"),
            [10, 45, 82, 10],
        ),
        field(ws::TAB_STOP | HIDDEN, PASSWORD, [94, 43, 158, 13]),
        label(
            either!("Con&firmar contraseña:", "&Confirm password:"),
            [10, 62, 82, 10],
        ),
        field(ws::TAB_STOP | HIDDEN, AGAIN, [94, 60, 158, 13]),
        accept(either!("Aceptar", "OK"), [139, 83, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [198, 83, 54, 15]),
    ];
    let mut act = |dialog: Window, id: u16| {
        if id != OK {
            return None;
        }
        match model::set_password(name, &password(dialog)?) {
            Ok(()) => Some(1),
            Err(code) => {
                failed(dialog, code);
                None
            }
        }
    };
    let title = either!(
        format!("Establecer contraseña para {name}"),
        format!("Set Password for {name}")
    );
    open(owner, &title, [262, 106], &items, &|_| {}, &mut act) == 1
}

/// The new name, if it is another one.
pub fn rename(owner: Window, old: &str) -> Option<String> {
    let items = [
        label(either!("&Nombre:", "&Name:"), [10, 12, 40, 10]),
        field(ws::TAB_STOP, NAME, [52, 10, 140, 13]),
        accept(either!("Aceptar", "OK"), [79, 32, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [138, 32, 54, 15]),
    ];
    let start = |dialog: Window| {
        let name = dialog.item(NAME);
        name.set_text(old);
        name.send(EM_SET_SELECTION, 0, -1);
    };
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        if id != OK {
            return None;
        }
        *found.borrow_mut() = Some(name_in(dialog)?);
        Some(1)
    };
    let title = either!("Cambiar nombre", "Rename");
    open(owner, title, [202, 55], &items, &start, &mut act);
    found.into_inner().filter(|name| name != old)
}
