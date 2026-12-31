//! The dialogs with the permissions of a key: who owns it and its rules.

use crate::form::{self, *};
use crate::native::*;
use crate::system_error;
use comun::access::{
    ALLOW, DENY, FOLDERS, INHERITED, LIST_PART, ONLY_CHILDREN, ONLY_INHERITED, OWNER_PART, PROTECT,
    UNPROTECT, USER,
};
use ordenes::accounts::{account, name_of};
use ordenes::descriptor::{Descriptor, Entry};
use ordenes::registry::{Answer, Path, wide};
use std::cell::RefCell;

const RULES: u16 = 100;
const ADD: u16 = 101;
const CHANGE: u16 = 102;
const REMOVE: u16 = 103;
const INHERITS: u16 = 104;
const OWNER: u16 = 105;
const WHO: u16 = 110;
const KIND: u16 = 111;
const SCOPE: u16 = 112;
const EVERYTHING: u16 = 113;
const ONLY_READ: u16 = 114;
/// Plus the place in `RIGHTS`.
const RIGHT: u16 = 120;

const LIST_BOX: u16 = 0x83;
const COMBO: u16 = 0x85;
const DROP_DOWN: u32 = ws::TAB_STOP | ws::VSCROLL | 3;
/// With tab stops and only those rows that fit whole.
const RULE_LIST: u32 = ws::TAB_STOP | ws::BORDER | ws::VSCROLL | 0x80 | 0x100;
const COMBO_ADD: u32 = 0x143;
const COMBO_CHOSEN: u32 = 0x147;
const COMBO_CHOOSE: u32 = 0x14E;
const LIST_ADD: u32 = 0x180;
const LIST_CLEAR: u32 = 0x184;
const LIST_CHOOSE: u32 = 0x186;
const LIST_CHOSEN: u32 = 0x188;
const LIST_TABS: u32 = 0x192;

const READ_CONTROL: u32 = 0x2_0000;
const WRITE_DAC: u32 = 0x4_0000;
const WRITE_OWNER: u32 = 0x8_0000;
const ALL: u32 = 0xF_003F;
const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;

/// All those that a key has.
const RIGHTS: [(u32, &str); 10] = [
    (0x1, "Consultar valor"),
    (0x2, "Establecer valor"),
    (0x4, "Crear subclave"),
    (0x8, "Enumerar subclaves"),
    (0x10, "Notificar"),
    (0x20, "Crear vínculo"),
    (0x1_0000, "Eliminar"),
    (WRITE_DAC, "Escribir permisos"),
    (WRITE_OWNER, "Cambiar propietario"),
    (READ_CONTROL, "Leer permisos"),
];

/// What a rule applies to, with its flags.
const SCOPES: [(u8, &str); 3] = [
    (FOLDERS, "Esta clave y sus subclaves"),
    (0, "Solo esta clave"),
    (FOLDERS | ONLY_INHERITED, "Solo las subclaves"),
];

fn show_rights(rights: u32) -> String {
    match rights {
        ALL => "Control total".into(),
        READ => "Lectura".into(),
        WRITE => "Escritura".into(),
        _ => match RIGHTS.iter().find(|(one, _)| *one == rights) {
            Some((_, name)) => (*name).into(),
            None => "Especial".into(),
        },
    }
}

fn scope_of(flags: u8) -> usize {
    let flags = flags & (FOLDERS | ONLY_INHERITED);
    let at = SCOPES.iter().position(|(one, _)| *one == flags);
    at.unwrap_or(1)
}

fn show(rule: &Entry) -> String {
    let kind = if rule.kind == DENY {
        "Denegar"
    } else {
        "Permitir"
    };
    let inherited = if rule.is_inherited() { "Sí" } else { "No" };
    let scope = SCOPES[scope_of(rule.flags)].1;
    let (who, rights) = (name_of(&rule.who), show_rights(rule.rights));
    format!("{kind}\t{who}\t{rights}\t{inherited}\t{scope}")
}

/// What denies goes before, and its own rules before the inherited ones, as Windows puts them.
fn sort(rules: &mut [Entry]) {
    rules.sort_by_key(|rule| (rule.is_inherited(), rule.kind != DENY));
}

/// The dialog of a single rule.
fn edit(owner: Window, old: Option<&Entry>) -> Option<Entry> {
    let mut items = vec![
        label("Usuario o grupo:", [7, 9, 70, 8]),
        field(ws::TAB_STOP, WHO, [80, 7, 165, 13]),
        label("Tipo:", [7, 27, 70, 8]),
        item(COMBO, DROP_DOWN, KIND, "", [80, 25, 165, 60]),
        label("Se aplica a:", [7, 45, 70, 8]),
        item(COMBO, DROP_DOWN, SCOPE, "", [80, 43, 165, 60]),
        item(BUTTON, GROUP_BOX, 0xFFFF, "Permisos", [7, 62, 238, 96]),
    ];
    for (at, (_, name)) in RIGHTS.iter().enumerate() {
        let area = [
            14 + 115 * (at / 5) as i16,
            74 + 12 * (at % 5) as i16,
            110,
            10,
        ];
        items.push(check(name, RIGHT + at as u16, area));
    }
    let button = |text, id, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    items.push(button("Control &total", EVERYTHING, [14, 138, 60, 14]));
    items.push(button("Solo &lectura", ONLY_READ, [79, 138, 60, 14]));
    items.push(accept("Aceptar", [140, 164, 50, 14]));
    items.push(cancel([195, 164, 50, 14]));

    let put = |dialog: Window, rights: u32| {
        for (at, (right, _)) in RIGHTS.iter().enumerate() {
            set_checked(dialog, RIGHT + at as u16, rights & right != 0);
        }
    };
    let start = |dialog: Window| {
        for (id, names, at) in [
            (
                KIND,
                vec!["Permitir", "Denegar"],
                old.is_some_and(|rule| rule.kind == DENY).into(),
            ),
            (
                SCOPE,
                SCOPES.map(|(_, name)| name).to_vec(),
                old.map_or(0, |rule| scope_of(rule.flags)),
            ),
        ] {
            let list = dialog.item(id);
            for name in names {
                list.send(COMBO_ADD, 0, wide(name).as_ptr() as isize);
            }
            list.send(COMBO_CHOOSE, at, 0);
        }
        if let Some(rule) = old {
            dialog.item(WHO).set_text(&name_of(&rule.who));
        }
        put(dialog, old.map_or(READ, |rule| rule.rights));
    };
    let mut result = None;
    let mut act = |dialog: Window, id| {
        match id {
            EVERYTHING => put(dialog, ALL),
            ONLY_READ => put(dialog, READ),
            OK => {
                let name = dialog.item(WHO).text();
                let who = find_account(dialog, &name)?;
                let chosen = |id| dialog.item(id).send(COMBO_CHOSEN, 0, 0).max(0) as usize;
                let all = RIGHTS.iter().enumerate();
                let rights = all
                    .filter(|(at, _)| is_checked(dialog, RIGHT + *at as u16))
                    .fold(0, |sum, (_, (right, _))| sum | right);
                if rights == 0 {
                    dialog.error("Marca algún permiso.");
                    return None;
                }
                // What it passes on only once is not lost.
                let once = old.map_or(0, |rule| rule.flags & ONLY_CHILDREN);
                let flags = SCOPES[chosen(SCOPE)].0;
                result = Some(Entry {
                    kind: if chosen(KIND) == 1 { DENY } else { ALLOW },
                    flags: if flags & FOLDERS == 0 {
                        0
                    } else {
                        flags | once
                    },
                    rights,
                    who,
                });
                return Some(1);
            }
            _ => {}
        }
        None
    };
    form::open(
        owner,
        "Entrada de permiso",
        [252, 185],
        &items,
        &start,
        &mut act,
    );
    result
}

/// Whoever is called that, or the notice that there is nobody.
fn find_account(dialog: Window, name: &str) -> Option<Vec<u8>> {
    let name = name.trim();
    // An identifier can be written too.
    let found = match name.starts_with("S-1-") {
        true => account(&format!("*{name}")),
        false => (!name.is_empty()).then(|| account(name)).flatten(),
    };
    if found.is_none() {
        dialog.error(&format!("No hay ningún usuario ni grupo llamado «{name}»."));
    }
    found
}

/// Saves what has changed. The owner goes first: it may be what lets the rest be changed.
fn save(path: &Path, old: &Descriptor, new: &Descriptor) -> Answer {
    if new.owner != old.owner {
        path.open(WRITE_OWNER)?.set_security(OWNER_PART, new)?;
    }
    if (new.is_protected, &new.list) == (old.is_protected, &old.list) {
        return Ok(());
    }
    let mut sent = new.clone();
    let list = sent.list.get_or_insert_default();
    let part = match new.is_protected {
        true => PROTECT,
        // The key works out what it inherits.
        false => {
            list.retain(|rule| !rule.is_inherited());
            UNPROTECT
        }
    };
    path.open(WRITE_DAC)?.set_security(LIST_PART | part, &sent)
}

pub fn open(owner: Window, path: &Path) {
    // Whoever cannot read them can still take the key.
    let read = path.open(READ_CONTROL).and_then(|key| key.security());
    let is_readable = read.is_ok();
    if let Err(code) = &read {
        owner.error(&format!(
            "No se pueden leer los permisos de esta clave, pero se puede intentar cambiar su \
             propietario.\r\n{}",
            system_error(*code)
        ));
    }
    let mut old = read.unwrap_or_default();
    if is_readable && old.list.is_none() {
        // Without a list everybody can do everything.
        old.list = Some(vec![Entry {
            kind: ALLOW,
            flags: FOLDERS,
            rights: ALL,
            who: comun::access::EVERYONE.to_vec(),
        }]);
    }
    let new = RefCell::new(old.clone());

    let button = |text, id, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let title = path.to_string();
    let items = [
        label(&title, [7, 7, 346, 16]),
        label("Propietario:", [7, 29, 50, 8]),
        field(ws::TAB_STOP, OWNER, [60, 27, 293, 13]),
        label(
            "Tipo, usuario o grupo, permisos, si se hereda y a qué se aplica:",
            [7, 47, 346, 8],
        ),
        item(LIST_BOX, RULE_LIST, RULES, "", [7, 58, 346, 100]),
        button("A&gregar…", ADD, [7, 163, 55, 14]),
        button("&Modificar…", CHANGE, [67, 163, 55, 14]),
        button("&Quitar", REMOVE, [127, 163, 55, 14]),
        check(
            "&Heredar los permisos de la clave superior",
            INHERITS,
            [7, 184, 230, 10],
        ),
        accept("Aceptar", [248, 200, 50, 14]),
        cancel([303, 200, 50, 14]),
    ];
    let fill = |dialog: Window, at: usize| {
        let list = dialog.item(RULES);
        list.send(LIST_CLEAR, 0, 0);
        for rule in new.borrow().list.iter().flatten() {
            list.send(LIST_ADD, 0, wide(&show(rule)).as_ptr() as isize);
        }
        list.send(LIST_CHOOSE, at, 0);
        set_checked(dialog, INHERITS, !new.borrow().is_protected);
    };
    let start = |dialog: Window| {
        let stops = [40, 170, 235, 260];
        let list = dialog.item(RULES);
        list.send(LIST_TABS, stops.len(), stops.as_ptr() as isize);
        dialog.item(OWNER).set_text(&match is_readable {
            true => name_of(&old.owner),
            // What whoever opens this usually wants.
            false => name_of(USER),
        });
        fill(dialog, 0);
    };
    let mut act = |dialog: Window, id| {
        let at = dialog.item(RULES).send(LIST_CHOSEN, 0, 0);
        let chosen = usize::try_from(at).ok();
        let rule = chosen.and_then(|at| new.borrow().list.as_ref()?.get(at).cloned());
        match id {
            ADD | CHANGE => {
                if id == CHANGE && rule.is_none() {
                    return None;
                }
                if rule.as_ref().is_some_and(Entry::is_inherited) && id == CHANGE {
                    dialog.error("Viene de la clave superior: cámbialo allí, o deja de heredar.");
                    return None;
                }
                let edited = edit(dialog, rule.as_ref().filter(|_| id == CHANGE))?;
                {
                    let mut new = new.borrow_mut();
                    let list = new.list.get_or_insert_default();
                    match chosen.filter(|_| id == CHANGE) {
                        Some(at) => list[at] = edited.clone(),
                        None => list.push(edited.clone()),
                    }
                    sort(list);
                }
                let at = new.borrow();
                let at = at.list.iter().flatten().position(|rule| *rule == edited);
                fill(dialog, at.unwrap_or(0));
            }
            REMOVE => match rule {
                Some(rule) if rule.is_inherited() => {
                    dialog.error("Viene de la clave superior: quítalo allí, o deja de heredar.");
                }
                Some(_) => {
                    let at = chosen.unwrap_or(0);
                    new.borrow_mut().list.get_or_insert_default().remove(at);
                    fill(dialog, at.saturating_sub(1));
                }
                None => {}
            },
            INHERITS => {
                let inherits = is_checked(dialog, INHERITS);
                {
                    let mut new = new.borrow_mut();
                    new.is_protected = !inherits;
                    let list = new.list.get_or_insert_default();
                    match inherits {
                        // Those it had when it was opened. After saving, the ones there are.
                        true => {
                            let before = old.list.iter().flatten();
                            let inherited = before.filter(|rule| rule.is_inherited()).cloned();
                            let own: Vec<_> = inherited.collect();
                            // The copies of them that were made on ceasing to inherit go away.
                            list.retain(|rule| {
                                own.iter().all(|one| {
                                    let mut copy = one.clone();
                                    copy.flags &= !INHERITED;
                                    copy != *rule
                                })
                            });
                            list.extend(own);
                        }
                        // They stay as its own, and can now be changed.
                        false => list.iter_mut().for_each(|rule| rule.flags &= !INHERITED),
                    }
                    sort(list);
                }
                fill(dialog, 0);
            }
            OK => {
                let name = dialog.item(OWNER).text();
                let shown = if is_readable {
                    name_of(&old.owner)
                } else {
                    String::new()
                };
                if name.trim() != shown {
                    new.borrow_mut().owner = find_account(dialog, &name)?;
                }
                let is_empty = new.borrow().list.as_ref().is_none_or(Vec::is_empty);
                let question = "Sin ninguna entrada, nadie podrá usar esta clave salvo su \
                                propietario, que podrá cambiar los permisos. ¿Seguir?";
                if is_readable && is_empty && !dialog.ask(question) {
                    return None;
                }
                match save(path, &old, &new.borrow()) {
                    Ok(()) => return Some(1),
                    Err(code) => dialog.error(&format!(
                        "No se pueden cambiar los permisos.\r\n{}",
                        system_error(code)
                    )),
                }
            }
            _ => {}
        }
        None
    };
    let title = "Permisos de la clave";
    form::open(owner, title, [360, 221], &items, &start, &mut act);
}

#[cfg(test)]
mod tests {
    use super::*;
    use comun::access::ADMINISTRATORS;

    fn rule(kind: u8, flags: u8) -> Entry {
        Entry {
            kind,
            flags,
            rights: READ,
            who: ADMINISTRATORS.to_vec(),
        }
    }

    #[test]
    fn order() {
        let mut rules = [
            rule(ALLOW, INHERITED),
            rule(DENY, INHERITED),
            rule(ALLOW, 0),
            rule(DENY, 0),
        ];
        sort(&mut rules);
        let order = rules.map(|rule| (rule.kind, rule.flags));
        let expected = [(DENY, 0), (ALLOW, 0), (DENY, INHERITED), (ALLOW, INHERITED)];
        assert_eq!(order, expected);
    }

    #[test]
    fn names() {
        assert_eq!(show_rights(ALL), "Control total");
        assert_eq!(show_rights(2), "Establecer valor");
        assert_eq!(show_rights(3), "Especial");
        assert_eq!(RIGHTS.iter().fold(0, |sum, (right, _)| sum | right), ALL);
        assert_eq!(scope_of(FOLDERS | ONLY_CHILDREN | INHERITED), 0);
        assert_eq!(scope_of(FOLDERS | ONLY_INHERITED), 2);
    }
}
