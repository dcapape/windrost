//! The dialogs with the permissions of something: who owns it and its rules. They are those of the
//! keys, and `permissions.exe` also uses this file for those of the files.

use crate::form::{self, *};
use crate::native::*;
use crate::system_error;
use comun::access::{
    ALLOW, DENY, FILES, FOLDERS, INHERITED, LIST_PART, ONLY_CHILDREN, ONLY_INHERITED, OWNER_PART,
    PROTECT, UNPROTECT, USER,
};
use ordenes::accounts::{account, name_of};
use ordenes::descriptor::{Descriptor, Entry};
use ordenes::registry::{Answer, wide};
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
/// Plus the place in the rights of its kind.
const RIGHT: u16 = 120;
/// And in its presets.
const PRESET: u16 = 150;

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

/// What is different in what can have permissions: the keys, the files and the folders.
pub struct Kind {
    pub title: &'static str,
    /// Its name after "de" or "usar".
    pub this: &'static str,
    /// Where it inherits from.
    pub above: &'static str,
    /// All the rights that it has.
    pub rights: &'static [(u32, &'static str)],
    /// The usual groups of them.
    pub names: &'static [(u32, &'static str)],
    /// Those that have a button, with its text and its width.
    pub presets: &'static [(u32, &'static str, i16)],
    /// What a new rule has.
    pub usual: u32,
    /// What is always allowed, and never shown nor denied.
    pub hidden: u32,
    /// What a rule applies to, with its flags.
    pub scopes: &'static [(u8, &'static str)],
    /// How wide its two dialogs are.
    pub widths: [i16; 2],
    /// Where the columns of the list start.
    pub stops: [u32; 4],
    /// Changes the generic rights into its own.
    pub map: &'static (dyn Fn(u32) -> u32 + Sync),
    /// Whether its owner can be changed.
    pub has_owner: bool,
    /// Whether it can stop inheriting.
    pub has_inheritance: bool,
}

/// Something with permissions.
pub trait Object {
    fn kind(&self) -> &'static Kind;
    fn name(&self) -> String;
    fn read(&self) -> Answer<Descriptor>;
    /// Changes the owner or the list, whichever `parts` says.
    fn write(&self, parts: u32, new: &Descriptor) -> Answer;
    /// Whether it is several things that do not have the same ones: everything is saved, even if
    /// nothing is changed, so that they do.
    fn differs(&self) -> bool {
        false
    }
    /// Of several, the one that could not be changed.
    fn failed(&self) -> Option<String> {
        None
    }
}

const SCOPE_FLAGS: u8 = FILES | FOLDERS | ONLY_INHERITED;

impl Kind {
    pub fn everything(&self) -> u32 {
        self.rights.iter().fold(self.hidden, |all, one| all | one.0)
    }

    pub fn show_rights(&self, rights: u32) -> String {
        let rights = (self.map)(rights) | self.hidden;
        if rights == self.everything() {
            return "Control total".into();
        }
        let mut all = self.names.iter().chain(self.rights);
        match all.find(|(one, _)| one | self.hidden == rights) {
            Some((_, name)) => (*name).into(),
            None => "Especial".into(),
        }
    }

    pub fn scope_of(&self, flags: u8) -> usize {
        let find = |flags| self.scopes.iter().position(|(one, _)| *one == flags);
        find(flags & SCOPE_FLAGS).or_else(|| find(0)).unwrap_or(0)
    }

    fn show(&self, rule: &Entry) -> String {
        let kind = match rule.kind {
            DENY => "Denegar",
            _ => "Permitir",
        };
        let inherited = if rule.is_inherited() { "Sí" } else { "No" };
        let scope = self.scopes[self.scope_of(rule.flags)].1;
        let (who, rights) = (name_of(&rule.who), self.show_rights(rule.rights));
        // Windows shows these without what goes in front, which is long and says the same.
        let who = who.trim_start_matches(r"APPLICATION PACKAGE AUTHORITY\");
        format!("{kind}\t{who}\t{rights}\t{inherited}\t{scope}")
    }
}

/// What denies goes before, and its own rules before the inherited ones, as Windows puts them.
fn sort(rules: &mut [Entry]) {
    rules.sort_by_key(|rule| (rule.is_inherited(), rule.kind != DENY));
}

/// The dialog of a single rule.
fn edit(owner: Window, object: &'static Kind, old: Option<&Entry>) -> Option<Entry> {
    let width = object.widths[1];
    let rows = object.rights.len().div_ceil(2);
    let (column, wide_field) = ((width - 22) / 2, width - 87);
    let below = 74 + 12 * rows as i16;
    let mut items = vec![
        label("Usuario o grupo:", [7, 9, 70, 8]),
        field(ws::TAB_STOP, WHO, [80, 7, wide_field, 13]),
        label("Tipo:", [7, 27, 70, 8]),
        item(COMBO, DROP_DOWN, KIND, "", [80, 25, wide_field, 60]),
        label("Se aplica a:", [7, 45, 70, 8]),
        item(COMBO, DROP_DOWN, SCOPE, "", [80, 43, wide_field, 110]),
        item(
            BUTTON,
            GROUP_BOX,
            0xFFFF,
            "Permisos",
            [7, 62, width - 14, below - 38],
        ),
    ];
    for (at, (_, name)) in object.rights.iter().enumerate() {
        let area = [
            14 + column * (at / rows) as i16,
            74 + 12 * (at % rows) as i16,
            column - 5,
            10,
        ];
        items.push(check(name, RIGHT + at as u16, area));
    }
    let button = |text, id, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let mut left = 14;
    for (at, (_, name, size)) in object.presets.iter().enumerate() {
        items.push(button(
            name,
            PRESET + at as u16,
            [left, below + 4, *size, 14],
        ));
        left += size + 5;
    }
    items.push(accept("Aceptar", [width - 112, below + 30, 50, 14]));
    items.push(cancel([width - 57, below + 30, 50, 14]));

    let put = |dialog: Window, rights: u32| {
        for (at, (right, _)) in object.rights.iter().enumerate() {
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
                object.scopes.iter().map(|(_, name)| *name).collect(),
                old.map_or(0, |rule| object.scope_of(rule.flags)),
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
        put(
            dialog,
            old.map_or(object.usual, |rule| (object.map)(rule.rights)),
        );
    };
    let mut result = None;
    let mut act = |dialog: Window, id| {
        match id {
            PRESET.. => {
                if let Some(preset) = object.presets.get(usize::from(id - PRESET)) {
                    put(dialog, preset.0);
                }
            }
            OK => {
                let name = dialog.item(WHO).text();
                let who = find_account(dialog, &name)?;
                let chosen = |id| dialog.item(id).send(COMBO_CHOSEN, 0, 0).max(0) as usize;
                let all = object.rights.iter().enumerate();
                let rights = all
                    .filter(|(at, _)| is_checked(dialog, RIGHT + *at as u16))
                    .fold(0, |sum, (_, (right, _))| sum | right);
                if rights == 0 {
                    dialog.error("Marca algún permiso.");
                    return None;
                }
                // What it passes on only once is not lost.
                let once = old.map_or(0, |rule| rule.flags & ONLY_CHILDREN);
                let flags = object.scopes[chosen(SCOPE)].0;
                let denies = chosen(KIND) == 1;
                result = Some(Entry {
                    kind: if denies { DENY } else { ALLOW },
                    flags: if flags == 0 { 0 } else { flags | once },
                    rights: if denies {
                        rights
                    } else {
                        rights | object.hidden
                    },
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
        [width, below + 51],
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
fn save(object: &dyn Object, old: &Descriptor, new: &Descriptor) -> Answer {
    if new.owner != old.owner || object.differs() {
        object.write(OWNER_PART, new)?;
    }
    let is_same = (new.is_protected, &new.list) == (old.is_protected, &old.list);
    if is_same && !object.differs() {
        return Ok(());
    }
    let mut sent = new.clone();
    let list = sent.list.get_or_insert_default();
    let part = match new.is_protected {
        true => PROTECT,
        // It works out what it inherits.
        false => {
            list.retain(|rule| !rule.is_inherited());
            UNPROTECT
        }
    };
    object.write(LIST_PART | part, &sent)
}

/// Whether something has been saved.
pub fn open(owner: Window, object: &dyn Object) -> bool {
    let kind = object.kind();
    // Whoever cannot read them can still take it.
    let read = object.read();
    let is_readable = read.is_ok();
    if let Err(code) = &read {
        owner.error(&format!(
            "No se pueden leer los permisos de {}, pero se puede intentar cambiar su \
             propietario.\r\n{}",
            kind.this,
            system_error(*code)
        ));
    }
    let mut old = read.unwrap_or_default();
    if is_readable && old.list.is_none() {
        // Without a list everybody can do everything.
        old.list = Some(vec![Entry {
            kind: ALLOW,
            flags: kind.scopes[0].0,
            rights: kind.everything(),
            who: comun::access::EVERYONE.to_vec(),
        }]);
    }
    let new = RefCell::new(old.clone());

    let button = |text, id, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let width = kind.widths[0];
    let title = object.name();
    let inherit = format!("&Heredar los permisos de {}", kind.above);
    const DISABLED: u32 = 0x0800_0000;
    let style = |can: bool, if_not| if can { ws::TAB_STOP } else { if_not };
    let owner_style = style(kind.has_owner, READ_ONLY);
    let inherit_style = style(kind.has_inheritance, DISABLED);
    let items = [
        label(&title, [7, 7, width - 14, 16]),
        label("Propietario:", [7, 29, 50, 8]),
        field(owner_style, OWNER, [60, 27, width - 67, 13]),
        label(
            "Tipo, usuario o grupo, permisos, si se hereda y a qué se aplica:",
            [7, 47, width - 14, 8],
        ),
        item(LIST_BOX, RULE_LIST, RULES, "", [7, 58, width - 14, 100]),
        button("A&gregar…", ADD, [7, 163, 55, 14]),
        button("&Modificar…", CHANGE, [67, 163, 55, 14]),
        button("&Quitar", REMOVE, [127, 163, 55, 14]),
        item(
            BUTTON,
            AUTO_CHECK | inherit_style,
            INHERITS,
            &inherit,
            [7, 184, width - 14, 10],
        ),
        accept("Aceptar", [width - 112, 200, 50, 14]),
        cancel([width - 57, 200, 50, 14]),
    ];
    let fill = |dialog: Window, at: usize| {
        let list = dialog.item(RULES);
        list.send(LIST_CLEAR, 0, 0);
        for rule in new.borrow().list.iter().flatten() {
            list.send(LIST_ADD, 0, wide(&kind.show(rule)).as_ptr() as isize);
        }
        list.send(LIST_CHOOSE, at, 0);
        set_checked(dialog, INHERITS, !new.borrow().is_protected);
    };
    let start = |dialog: Window| {
        let stops = &kind.stops;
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
                    dialog.error(&format!(
                        "Viene de {}: cámbialo allí, o deja de heredar.",
                        kind.above
                    ));
                    return None;
                }
                let edited = edit(dialog, kind, rule.as_ref().filter(|_| id == CHANGE))?;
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
                    dialog.error(&format!(
                        "Viene de {}: quítalo allí, o deja de heredar.",
                        kind.above
                    ));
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
                let question = format!(
                    "Sin ninguna entrada, nadie podrá usar {} salvo su propietario, que podrá \
                     cambiar los permisos. ¿Seguir?",
                    kind.this
                );
                if is_readable && is_empty && !dialog.ask(&question) {
                    return None;
                }
                match save(object, &old, &new.borrow()) {
                    Ok(()) => return Some(1),
                    Err(code) => {
                        const ACCESS_DENIED: u32 = 5;
                        // An administrator can always take it.
                        let advice = match code == ACCESS_DENIED && name.trim() == shown {
                            true => "\r\n\r\nPrueba a poner Administrators como propietario.",
                            false => "",
                        };
                        let failed = object.failed().map(|name| format!("{name}\r\n"));
                        dialog.error(&format!(
                            "No se pueden cambiar los permisos.\r\n{}{}{advice}",
                            failed.unwrap_or_default(),
                            system_error(code)
                        ));
                    }
                }
            }
            _ => {}
        }
        None
    };
    form::open(owner, kind.title, [width, 221], &items, &start, &mut act) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use comun::access::ADMINISTRATORS;

    fn rule(kind: u8, flags: u8) -> Entry {
        Entry {
            kind,
            flags,
            rights: 1,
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
}
