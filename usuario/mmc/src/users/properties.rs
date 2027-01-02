//! The properties of an account, in three pages, and those of a group.

use super::dialogs::*;
use super::model::{self, Group, Member, Result, User};
use crate::form::*;
use crate::native::*;
use crate::properties::{show_page, text};
use crate::tabs::Tabs;
use ordenes::either;
use std::cell::Cell;

const TABS: u16 = 50;
const APPLY: u16 = 51;
const GENERAL: u16 = 200;
const FULL_NAME: u16 = GENERAL + 10;
const COMMENT: u16 = GENERAL + 11;
const MEMBER_OF: u16 = 300;
const GROUPS: u16 = MEMBER_OF + 10;
const ADD: u16 = MEMBER_OF + 11;
const REMOVE: u16 = MEMBER_OF + 12;
const PROFILE: u16 = 400;
const SCRIPT: u16 = PROFILE + 10;
const HOME: u16 = PROFILE + 11;

const SIZE: [i16; 2] = [262, 222];

fn buttons() -> [Item<'static>; 3] {
    [
        accept(either!("Aceptar", "OK"), [80, 201, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [139, 201, 54, 15]),
        button(APPLY, either!("A&plicar", "&Apply"), [198, 201, 54, 15]),
    ]
}

fn general(name: &str) -> Vec<Item<'_>> {
    vec![
        text(GENERAL, name, [10, 28, 242, 10]),
        text(
            GENERAL + 1,
            either!("Nombre &completo:", "&Full name:"),
            [10, 46, 78, 10],
        ),
        field(ws::TAB_STOP, FULL_NAME, [90, 44, 162, 13]),
        text(
            GENERAL + 2,
            either!("&Descripción:", "&Description:"),
            [10, 63, 78, 10],
        ),
        field(ws::TAB_STOP, COMMENT, [90, 61, 162, 13]),
        check(must_change_text(), MUST_CHANGE, [10, 84, 242, 11]),
        check(cannot_change_text(), CANNOT_CHANGE, [10, 99, 242, 11]),
        check(disabled_text(), IS_DISABLED, [10, 114, 242, 11]),
    ]
}

fn member_of() -> Vec<Item<'static>> {
    vec![
        text(
            MEMBER_OF,
            either!("&Miembro de:", "&Member of:"),
            [10, 28, 242, 10],
        ),
        list(GROUPS, [10, 39, 242, 110]),
        button(ADD, either!("&Agregar…", "A&dd…"), [10, 154, 54, 15]),
        button(REMOVE, either!("&Quitar", "&Remove"), [69, 154, 54, 15]),
        text(MEMBER_OF + 1, next_time(), [10, 174, 242, 20]),
    ]
}

/// The credentials of a session are those that there were when it started.
fn next_time() -> &'static str {
    either!(
        "Los cambios en los grupos valen desde la próxima vez que el usuario inicie sesión.",
        "Changes to group membership count from the next time the user signs in."
    )
}

fn profile() -> Vec<Item<'static>> {
    vec![
        text(
            PROFILE,
            either!("&Script de inicio:", "&Logon script:"),
            [10, 30, 78, 10],
        ),
        field(ws::TAB_STOP, SCRIPT, [90, 28, 162, 13]),
        text(
            PROFILE + 1,
            either!("&Carpeta particular:", "&Home folder:"),
            [10, 47, 78, 10],
        ),
        field(ws::TAB_STOP, HOME, [90, 45, 162, 13]),
        text(
            PROFILE + 2,
            either!(
                "windrost guarda estos datos para los programas que los leen, pero no ejecuta el \
                 script ni usa la carpeta al iniciar sesión.",
                "windrost keeps these for the programs that read them, but it does not run the \
                 script or use the folder when signing in."
            ),
            [10, 66, 242, 30],
        ),
    ]
}

/// Puts it in the groups that are new and takes it out of those that are missing.
fn save_groups(name: &str, old: &mut Vec<String>, new: &[String]) -> Result {
    let sid = ordenes::accounts::account(name).unwrap_or_default();
    for group in new {
        if !old.contains(group) {
            model::change_member(group, &sid, true)?;
            old.push(group.clone());
        }
    }
    while let Some(at) = old.iter().position(|one| !new.contains(one)) {
        model::change_member(&old[at], &sid, false)?;
        old.remove(at);
    }
    Ok(())
}

/// Says whether something has changed.
pub fn open_user(
    owner: Window,
    name: &str,
    font: usize,
    failed: &dyn Fn(Window, u32),
) -> Result<bool> {
    let mut old = model::user(name)?;
    let mut old_groups = model::groups_of(name)?;
    let mut groups = old_groups.clone();
    let (first, first_groups) = (old.clone(), groups.clone());
    let pages = [general(name), member_of(), profile()];
    let ids: Vec<Vec<u16>> = pages
        .iter()
        .map(|page| page.iter().map(|one| one.id).collect())
        .collect();
    let mut items: Vec<Item> = pages.into_iter().flatten().collect();
    items.extend(buttons());
    let (row, changed) = (Cell::new(None::<Tabs>), Cell::new(false));
    let start = |dialog: Window| {
        let names = [
            either!("General", "General"),
            either!("Miembro de", "Member Of"),
            either!("Perfil", "Profile"),
        ];
        let tabs = Tabs::create(dialog, TABS, &names, false, font);
        tabs.0.place(Rect {
            left: 8,
            top: 6,
            right: dialog.client().right - 8,
            bottom: 32,
        });
        row.set(Some(tabs));
        for (id, text) in [
            (FULL_NAME, &first.full_name),
            (COMMENT, &first.comment),
            (SCRIPT, &first.script),
            (HOME, &first.home),
        ] {
            dialog.item(id).set_text(text);
        }
        set_checked(dialog, MUST_CHANGE, first.must_change);
        set_checked(dialog, CANNOT_CHANGE, first.cannot_change);
        set_checked(dialog, IS_DISABLED, first.is_disabled);
        agree(dialog);
        let names = first_groups.iter().map(String::as_str);
        fill_list(dialog.item(GROUPS), names);
        show_page(dialog, &ids, 0);
    };
    let mut act = |dialog: Window, id: u16| {
        match id {
            TABS => show_page(dialog, &ids, row.get()?.chosen()),
            MUST_CHANGE | CANNOT_CHANGE => agree(dialog),
            ADD => {
                let others = match model::groups() {
                    Ok(all) => all.into_iter().map(|one| one.name),
                    Err(code) => {
                        failed(dialog, code);
                        return None;
                    }
                };
                let mut others: Vec<String> = others.filter(|one| !groups.contains(one)).collect();
                others.sort_by_key(|one| one.to_lowercase());
                let names: Vec<&str> = others.iter().map(String::as_str).collect();
                let title = either!("Seleccionar grupos", "Select Groups");
                let chosen = choose(dialog, title, &names);
                groups.extend(chosen.into_iter().map(|at| others[at].clone()));
                groups.sort_by_key(|one| one.to_lowercase());
                fill_list(dialog.item(GROUPS), groups.iter().map(String::as_str));
            }
            REMOVE => {
                let chosen = chosen_in(dialog.item(GROUPS), groups.len());
                for at in chosen.into_iter().rev() {
                    groups.remove(at);
                }
                fill_list(dialog.item(GROUPS), groups.iter().map(String::as_str));
            }
            OK | APPLY => {
                let text = |id: u16| dialog.item(id).text().trim().to_owned();
                let new = User {
                    full_name: text(FULL_NAME),
                    comment: text(COMMENT),
                    script: text(SCRIPT),
                    home: text(HOME),
                    is_disabled: is_checked(dialog, IS_DISABLED),
                    must_change: is_checked(dialog, MUST_CHANGE),
                    cannot_change: is_checked(dialog, CANNOT_CHANGE),
                    ..old.clone()
                };
                let mut result = Ok(());
                if new != old {
                    result = model::set_user(&new);
                    if result.is_ok() {
                        changed.set(true);
                        old = new;
                    }
                }
                if result.is_ok() && groups != old_groups {
                    changed.set(true);
                    result = save_groups(name, &mut old_groups, &groups);
                    old_groups.sort_by_key(|one| one.to_lowercase());
                }
                match result {
                    Ok(()) if id == OK => return Some(1),
                    Ok(()) => {}
                    Err(code) => failed(dialog, code),
                }
            }
            _ => {}
        }
        None
    };
    let title = either!(format!("Propiedades: {name}"), format!("{name} Properties"));
    open(owner, &title, SIZE, &items, &start, &mut act);
    Ok(changed.get())
}

fn save_members(group: &str, old: &mut Vec<Member>, new: &[Member]) -> Result {
    for one in new {
        if !old.contains(one) {
            model::change_member(group, &one.sid, true)?;
            old.push(one.clone());
        }
    }
    while let Some(at) = old.iter().position(|one| !new.contains(one)) {
        model::change_member(group, &old[at].sid, false)?;
        old.remove(at);
    }
    Ok(())
}

pub fn open_group(owner: Window, name: &str, failed: &dyn Fn(Window, u32)) -> Result<bool> {
    let Group { mut comment, .. } = model::group(name)?;
    let mut old = model::members(name)?;
    let mut members = old.clone();
    let (first_comment, first) = (comment.clone(), members.clone());
    let mut items = vec![
        text(GENERAL, name, [10, 10, 242, 10]),
        text(
            GENERAL + 2,
            either!("&Descripción:", "&Description:"),
            [10, 28, 78, 10],
        ),
        field(ws::TAB_STOP, COMMENT, [90, 26, 162, 13]),
        text(
            MEMBER_OF,
            either!("&Miembros:", "&Members:"),
            [10, 46, 242, 10],
        ),
        list(GROUPS, [10, 57, 242, 92]),
        button(ADD, either!("&Agregar…", "A&dd…"), [10, 154, 54, 15]),
        button(REMOVE, either!("&Quitar", "&Remove"), [69, 154, 54, 15]),
        text(MEMBER_OF + 1, next_time(), [10, 174, 242, 20]),
    ];
    items.extend(buttons());
    let start = |dialog: Window| {
        dialog.item(COMMENT).set_text(&first_comment);
        let names = first.iter().map(|one| one.name.as_str());
        fill_list(dialog.item(GROUPS), names);
    };
    let changed = Cell::new(false);
    let mut act = |dialog: Window, id: u16| {
        match id {
            ADD | REMOVE => change_members(dialog, id == ADD, GROUPS, &mut members, failed),
            OK | APPLY => {
                let new = dialog.item(COMMENT).text().trim().to_owned();
                let mut result = Ok(());
                if new != comment {
                    result = model::set_group_comment(name, &new);
                    if result.is_ok() {
                        changed.set(true);
                        comment = new;
                    }
                }
                if result.is_ok() && members != old {
                    changed.set(true);
                    result = save_members(name, &mut old, &members);
                    old.sort_by_key(|one| one.name.to_lowercase());
                }
                match result {
                    Ok(()) if id == OK => return Some(1),
                    Ok(()) => {}
                    Err(code) => failed(dialog, code),
                }
            }
            _ => {}
        }
        None
    };
    let title = either!(format!("Propiedades: {name}"), format!("{name} Properties"));
    open(owner, &title, SIZE, &items, &start, &mut act);
    Ok(changed.get())
}
