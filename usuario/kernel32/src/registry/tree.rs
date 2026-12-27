//! Las claves en memoria y los cambios que se les hacen, que es lo que se guarda en el
//! disco (ver `store.rs`).

use crate::national::upper;
use crate::security::USER_TEXT;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Número de una clave. No se repite aunque se borre: quien tuviera abierta la antigua
/// no debe encontrarse con otra del mismo nombre.
pub type Id = u64;

pub const MACHINE: Id = 1;
pub const USERS: Id = 2;
pub const USER: Id = 3;
pub const MACHINE_SOFTWARE: Id = 4;
const USER_SOFTWARE: Id = 5;
pub const MACHINE_CLASSES: Id = 6;
pub const USER_CLASSES: Id = 7;
const SYSTEM: Id = 8;
const CONTROL_SET: Id = 9;
const CONTROL: Id = 10;
/// La zona horaria (ver `zone.rs`).
pub const TIME_ZONE: Id = 11;
const LAYOUTS: Id = 12;
/// El teclado que hay (ver `GetKeyboardLayoutNameW`).
const LAYOUT: Id = 13;
/// La primera de las que crean los programas.
const FIRST: Id = 16;
/// Desde aquí, las fijas que se han añadido cuando ya había discos con claves de programas.
const LATER: Id = 1 << 62;
const MACHINE_MICROSOFT: Id = LATER;
const MACHINE_WINDOWS: Id = LATER + 1;
const CURRENT_VERSION: Id = LATER + 2;
const UNINSTALL: Id = LATER + 3;
/// El paquete de Visual C++, que piden muchos programas de `winget` y cuyo instalador, de 32
/// bits, no funciona en mi-os. Lo que casi siempre buscan en él, `VCRUNTIME140.dll`, ya está.
pub const VISUAL_C: Id = LATER + 4;
const ENVIRONMENT: Id = LATER + 5;
/// La vista de 32 bits de `HKLM\SOFTWARE`.
pub const SOFTWARE_32: Id = LATER + 6;

/// Las que existen siempre, que no se guardan ni se pueden borrar. `Software` tiene que
/// estar: hay programas que la abren sin crearla.
const FIXED: [(Id, Id, &str); 20] = [
    (MACHINE, 0, ""),
    (USERS, 0, ""),
    (USER, USERS, USER_TEXT),
    (MACHINE_SOFTWARE, MACHINE, "SOFTWARE"),
    (USER_SOFTWARE, USER, "Software"),
    (MACHINE_CLASSES, MACHINE_SOFTWARE, "Classes"),
    (USER_CLASSES, USER_SOFTWARE, "Classes"),
    (SYSTEM, MACHINE, "SYSTEM"),
    (CONTROL_SET, SYSTEM, "CurrentControlSet"),
    (CONTROL, CONTROL_SET, "Control"),
    (TIME_ZONE, CONTROL, "TimeZoneInformation"),
    (LAYOUTS, CONTROL, "Keyboard Layouts"),
    (LAYOUT, LAYOUTS, "0000040A"),
    (MACHINE_MICROSOFT, MACHINE_SOFTWARE, "Microsoft"),
    (MACHINE_WINDOWS, MACHINE_MICROSOFT, "Windows"),
    (CURRENT_VERSION, MACHINE_WINDOWS, "CurrentVersion"),
    (UNINSTALL, CURRENT_VERSION, "Uninstall"),
    // El código de una de sus versiones, por el que lo reconoce el catálogo de `winget`.
    (
        VISUAL_C,
        UNINSTALL,
        "{0e3bb569-69d6-4c34-bff9-c2f81db5e5f0}",
    ),
    (ENVIRONMENT, USER, "Environment"),
    (SOFTWARE_32, MACHINE_SOFTWARE, "WOW6432Node"),
];

fn is_fixed(id: Id) -> bool {
    !(FIRST..LATER).contains(&id)
}

/// Un programa o un usuario: su número en `Tree::names`. Cero si no se sabe.
type Name = u32;
/// El «programa» de lo que viene de fábrica.
const MIOS: Name = 1;

/// Cuándo se hizo algo y quién lo hizo. Todo a cero en lo que se escribió antes de que se
/// apuntara.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Mark {
    pub time: i64,
    pub program: Name,
    pub user: Name,
}

/// La de lo que viene de fábrica.
const FACTORY: Mark = Mark {
    time: 0,
    program: MIOS,
    user: 0,
};

/// De quién son una clave o un valor. Windows solo guarda la fecha del último cambio de las
/// claves.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Trace {
    pub created: Mark,
    pub modified: Mark,
}

impl Trace {
    /// De algo que se acaba de crear.
    fn new(mark: Mark) -> Self {
        Self {
            created: mark,
            modified: mark,
        }
    }
}

#[derive(Default)]
pub struct Key {
    parent: Id,
    pub name: Vec<u16>,
    pub class: Vec<u16>,
    pub trace: Trace,
    /// Desaparece al reiniciar.
    pub volatile: bool,
    /// Ordenadas por su nombre en mayúsculas, como las enumera Windows.
    pub children: Vec<Id>,
    /// En el orden en que se crearon.
    pub values: Vec<Value>,
}

#[derive(Clone)]
pub struct Value {
    pub name: Vec<u16>,
    pub kind: u32,
    pub data: Vec<u8>,
    pub trace: Trace,
}

impl Value {
    /// Uno para guardarlo: de quién es lo pone `Tree::apply`.
    pub fn new(name: Vec<u16>, kind: u32, data: Vec<u8>) -> Self {
        Self {
            name,
            kind,
            data,
            trace: Trace::default(),
        }
    }

    pub fn holds(&self, other: &Self) -> bool {
        self.kind == other.kind && self.data == other.data
    }
}

impl Key {
    /// Añade los cambios que crean esta clave, con sus valores y sus autores.
    fn describe(&self, id: Id, name: &[u16], changes: &mut Vec<Change>) {
        if !is_fixed(id) {
            changes.push(Change::Create {
                id,
                parent: self.parent,
                volatile: self.volatile,
                modified: self.trace.modified.time,
                name: name.to_vec(),
                class: self.class.clone(),
            });
        }
        if !is_fixed(id) || self.trace != Trace::new(FACTORY) {
            changes.push(Change::SignKey(id, self.trace));
        }
        for value in &self.values {
            changes.push(Change::Set(id, value.clone()));
            changes.push(Change::SignValue(id, value.name.clone(), value.trace));
        }
    }

    pub fn value(&self, name: &[u16]) -> Option<&Value> {
        self.values.iter().find(|value| same(&value.name, name))
    }
}

/// Un cambio, tal como se guarda.
pub enum Change {
    /// Primer cambio desde que se encendió el equipo, en el segundo que se indica: las
    /// claves volátiles que hubiera son de la vez anterior.
    Boot(i64),
    /// Un programa o un usuario, y el número con el que se le cita desde aquí.
    Name(Name, Vec<u16>),
    /// Quién hace los cambios que vienen detrás, y cuándo.
    Author(Mark),
    Create {
        id: Id,
        parent: Id,
        volatile: bool,
        modified: i64,
        name: Vec<u16>,
        class: Vec<u16>,
    },
    /// Fecha del último cambio de una clave.
    Touch(Id, i64),
    Set(Id, Value),
    DeleteValue(Id, Vec<u16>),
    /// Con todo lo que tenga dentro.
    DeleteKey(Id),
    /// De quién es una clave. Este y el siguiente son para las copias y para `rename`.
    SignKey(Id, Trace),
    SignValue(Id, Vec<u16>, Trace),
}

pub struct Tree {
    keys: BTreeMap<Id, Key>,
    next: Id,
    pub boot: i64,
    /// Claves que creó un programa antes de que fueran fijas, y cuál es ahora cada una.
    replaced: Vec<(Id, Id)>,
    names: BTreeMap<Name, Vec<u16>>,
    /// De quién es lo que se está aplicando.
    author: Mark,
}

/// Orden de los nombres, sin distinguir mayúsculas.
pub fn compare(a: &[u16], b: &[u16]) -> Ordering {
    a.iter().map(|&c| upper(c)).cmp(b.iter().map(|&c| upper(c)))
}

pub fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && compare(a, b).is_eq()
}

impl Tree {
    /// Sin ninguna clave, ni las fijas: solo para antes de leer el disco.
    pub const fn empty() -> Self {
        Self {
            keys: BTreeMap::new(),
            next: FIRST,
            boot: 0,
            replaced: Vec::new(),
            names: BTreeMap::new(),
            author: FACTORY,
        }
    }

    /// Solo con lo fijo. Lo que se le aplique es también de fábrica, hasta `finish_factory`.
    pub fn new() -> Self {
        let mut tree = Self::empty();
        tree.names.insert(MIOS, "mi-os".encode_utf16().collect());
        for (id, parent, name) in FIXED {
            tree.insert(
                id,
                Key {
                    parent,
                    name: name.encode_utf16().collect(),
                    trace: Trace::new(FACTORY),
                    ..Key::default()
                },
            );
        }
        let name = "Layout Text".encode_utf16().collect();
        let data = super::to_bytes(&"Spanish\0".encode_utf16().collect::<Vec<_>>());
        tree.apply(Change::Set(LAYOUT, Value::new(name, super::SZ, data)));
        tree
    }

    /// Lo que se aplique desde ahora no se sabe de quién es, mientras no se diga.
    pub fn finish_factory(&mut self) {
        self.author = Mark::default();
    }

    /// El texto de un programa o de un usuario, vacío si no se sabe.
    pub fn name(&self, name: Name) -> &[u16] {
        self.names.get(&name).map_or(&[], |text| text)
    }

    /// Lo que hay que poner delante de unos cambios para que se sepa de quién son.
    pub fn sign(&self, time: i64, program: &[u16], user: &[u16]) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut next = self.names.keys().next_back().map_or(MIOS, |&last| last) + 1;
        let mut number = |text: &[u16]| {
            if text.is_empty() {
                return 0;
            }
            if let Some((&name, _)) = self.names.iter().find(|(_, known)| *known == text) {
                return name;
            }
            changes.push(Change::Name(next, text.to_vec()));
            next += 1;
            next - 1
        };
        let (program, user) = (number(program), number(user));
        changes.push(Change::Author(Mark {
            time,
            program,
            user,
        }));
        changes
    }

    /// Olvida los programas y los usuarios de los que ya no queda nada.
    pub fn forget_names(&mut self) {
        let mut used = BTreeSet::from([MIOS]);
        for key in self.keys.values() {
            let values = key.values.iter().map(|value| value.trace);
            for trace in values.chain([key.trace]) {
                for mark in [trace.created, trace.modified] {
                    used.extend([mark.program, mark.user]);
                }
            }
        }
        self.names.retain(|name, _| used.contains(name));
    }

    pub fn get(&self, id: Id) -> Option<&Key> {
        self.keys.get(&id)
    }

    /// La que contiene a otra, si no es una de las raíces.
    pub fn parent(&self, id: Id) -> Option<Id> {
        self.get(id).map(|key| key.parent).filter(|&id| id != 0)
    }

    /// Número para la siguiente clave.
    pub fn next(&self) -> Id {
        self.next
    }

    /// Dónde está una clave entre las de su madre, o dónde debería estar.
    fn position(&self, parent: &Key, name: &[u16]) -> Result<usize, usize> {
        parent
            .children
            .binary_search_by(|id| compare(&self.keys[id].name, name))
    }

    pub fn child(&self, parent: Id, name: &[u16]) -> Option<Id> {
        let parent = self.get(parent)?;
        let at = self.position(parent, name).ok()?;
        Some(parent.children[at])
    }

    /// ¿Se puede borrar, con todo lo que tiene dentro?
    pub fn can_delete(&self, id: Id) -> bool {
        !is_fixed(id)
            && self
                .get(id)
                .is_some_and(|key| key.children.iter().all(|&child| self.can_delete(child)))
    }

    fn insert(&mut self, id: Id, key: Key) {
        if let Some(parent) = self.keys.get(&key.parent)
            && let Err(at) = self.position(parent, &key.name)
        {
            let parent = key.parent;
            self.keys.insert(id, key);
            if let Some(parent) = self.keys.get_mut(&parent) {
                parent.children.insert(at, id);
            }
        } else if key.parent == 0 {
            self.keys.insert(id, key);
        }
    }

    fn remove(&mut self, id: Id) {
        let Some(key) = self.keys.remove(&id) else {
            return;
        };
        if let Some(parent) = self.keys.get_mut(&key.parent) {
            parent.children.retain(|&child| child != id);
        }
        for child in key.children {
            self.remove(child);
        }
    }

    pub fn remove_volatile(&mut self) {
        let volatile = self.keys.iter().filter(|(_, key)| key.volatile);
        let volatile: Vec<Id> = volatile.map(|(&id, _)| id).collect();
        for id in volatile {
            self.remove(id);
        }
    }

    fn actual(&self, id: Id) -> Id {
        let replaced = self.replaced.iter().find(|(old, _)| *old == id);
        replaced.map_or(id, |(_, new)| *new)
    }

    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Boot(boot) => {
                if self.boot != boot {
                    self.remove_volatile();
                }
                self.boot = boot;
            }
            Change::Name(name, text) => {
                self.names.insert(name, text);
            }
            Change::Author(author) => self.author = author,
            Change::Create {
                id,
                parent,
                volatile,
                modified,
                name,
                class,
            } => {
                self.next = self.next.max(id + 1);
                let parent = self.actual(parent);
                if let Some(fixed) = self.child(parent, &name).filter(|&id| is_fixed(id)) {
                    self.replaced.push((id, fixed));
                    return;
                }
                let mark = Mark {
                    time: modified,
                    ..self.author
                };
                // En los diarios antiguos, la fecha puede ser la de un cambio posterior.
                let created = if self.author.time == 0 {
                    Mark::default()
                } else {
                    mark
                };
                self.insert(
                    id,
                    Key {
                        parent,
                        name,
                        class,
                        trace: Trace {
                            created,
                            modified: mark,
                        },
                        volatile,
                        ..Key::default()
                    },
                );
            }
            Change::Touch(id, time) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.trace.modified = Mark {
                        time,
                        ..self.author
                    };
                }
            }
            Change::Set(id, mut new) => {
                let id = self.actual(id);
                let Some(key) = self.keys.get_mut(&id) else {
                    return;
                };
                match key.values.iter_mut().find(|old| same(&old.name, &new.name)) {
                    // Escribir lo que ya había no es cambiarlo.
                    Some(old) if old.holds(&new) => {}
                    // Las mayúsculas del nombre son las de la primera vez.
                    Some(old) => {
                        (old.kind, old.data) = (new.kind, new.data);
                        old.trace.modified = self.author;
                    }
                    None => {
                        new.trace = Trace::new(self.author);
                        key.values.push(new);
                    }
                }
            }
            Change::DeleteValue(id, name) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.values.retain(|value| !same(&value.name, &name));
                }
            }
            // De una que ahora es fija se va solo lo que tenía dentro.
            Change::DeleteKey(id) => match self.actual(id) {
                fixed if fixed != id => {
                    self.replaced.retain(|(old, _)| *old != id);
                    let children = self.get(fixed).map(|key| key.children.clone());
                    let mut children = children.unwrap_or_default();
                    children.retain(|&child| !is_fixed(child));
                    children.into_iter().for_each(|child| self.remove(child));
                }
                id => self.remove(id),
            },
            Change::SignKey(id, trace) => {
                let id = self.actual(id);
                if let Some(key) = self.keys.get_mut(&id) {
                    key.trace = trace;
                }
            }
            Change::SignValue(id, name, trace) => {
                let id = self.actual(id);
                let values = self.keys.get_mut(&id).map(|key| key.values.iter_mut());
                let found = values.and_then(|mut all| all.find(|v| same(&v.name, &name)));
                if let Some(value) = found {
                    value.trace = trace;
                }
            }
        }
    }

    /// Los cambios que, aplicados a un registro nuevo, dan este.
    pub fn snapshot(&self) -> Vec<Change> {
        let mut changes = alloc::vec![Change::Boot(self.boot)];
        let names = self.names.iter().filter(|(name, _)| **name != MIOS);
        changes.extend(names.map(|(&name, text)| Change::Name(name, text.clone())));
        // Las madres van antes que las hijas porque su número es menor.
        for (&id, key) in &self.keys {
            key.describe(id, &key.name, &mut changes);
        }
        changes
    }

    /// Los cambios que dan otro nombre a una clave: se quita y se vuelve a poner con lo que
    /// tiene dentro. Siguen siendo las mismas, con sus números y sus autores.
    pub fn rename(&self, id: Id, name: &[u16]) -> Vec<Change> {
        let mut changes = alloc::vec![Change::DeleteKey(id)];
        let mut pending = Vec::from([id]);
        while let Some(next) = pending.pop() {
            if let Some(key) = self.get(next) {
                let name = if next == id { name } else { &key.name };
                key.describe(next, name, &mut changes);
                pending.extend(&key.children);
            }
        }
        changes
    }
}

// --- Cómo se escriben los cambios ---
//
// Un byte que dice cuál es y sus datos seguidos. Los números van en «little endian», y
// los textos y los datos llevan delante su tamaño en bytes, con cuatro bytes.

const BOOT: u8 = 1;
const CREATE: u8 = 2;
const TOUCH: u8 = 3;
const SET: u8 = 4;
const DELETE_VALUE: u8 = 5;
const DELETE_KEY: u8 = 6;
// Desde aquí, solo en los diarios de la versión 2.
const NAME: u8 = 7;
const AUTHOR: u8 = 8;
const SIGN_KEY: u8 = 9;
const SIGN_VALUE: u8 = 10;

fn put_bytes(target: &mut Vec<u8>, data: &[u8]) {
    target.extend((data.len() as u32).to_le_bytes());
    target.extend(data);
}

fn put_text(target: &mut Vec<u8>, text: &[u16]) {
    target.extend((text.len() as u32 * 2).to_le_bytes());
    target.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
}

fn put_mark(target: &mut Vec<u8>, mark: &Mark) {
    target.extend(mark.time.to_le_bytes());
    target.extend(mark.program.to_le_bytes());
    target.extend(mark.user.to_le_bytes());
}

fn put_trace(target: &mut Vec<u8>, trace: &Trace) {
    put_mark(target, &trace.created);
    put_mark(target, &trace.modified);
}

impl Change {
    pub fn encode(&self, target: &mut Vec<u8>) {
        match self {
            Self::Boot(boot) => {
                target.push(BOOT);
                target.extend(boot.to_le_bytes());
            }
            Self::Create {
                id,
                parent,
                volatile,
                modified,
                name,
                class,
            } => {
                target.push(CREATE);
                target.extend(id.to_le_bytes());
                target.extend(parent.to_le_bytes());
                target.push(*volatile as u8);
                target.extend(modified.to_le_bytes());
                put_text(target, name);
                put_text(target, class);
            }
            Self::Touch(id, time) => {
                target.push(TOUCH);
                target.extend(id.to_le_bytes());
                target.extend(time.to_le_bytes());
            }
            Self::Set(id, value) => {
                target.push(SET);
                target.extend(id.to_le_bytes());
                target.extend(value.kind.to_le_bytes());
                put_text(target, &value.name);
                put_bytes(target, &value.data);
            }
            Self::DeleteValue(id, name) => {
                target.push(DELETE_VALUE);
                target.extend(id.to_le_bytes());
                put_text(target, name);
            }
            Self::DeleteKey(id) => {
                target.push(DELETE_KEY);
                target.extend(id.to_le_bytes());
            }
            Self::Name(name, text) => {
                target.push(NAME);
                target.extend(name.to_le_bytes());
                put_text(target, text);
            }
            Self::Author(mark) => {
                target.push(AUTHOR);
                put_mark(target, mark);
            }
            Self::SignKey(id, trace) => {
                target.push(SIGN_KEY);
                target.extend(id.to_le_bytes());
                put_trace(target, trace);
            }
            Self::SignValue(id, name, trace) => {
                target.push(SIGN_VALUE);
                target.extend(id.to_le_bytes());
                put_text(target, name);
                put_trace(target, trace);
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (data, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*data)
    }

    fn number(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let size = u32::from_le_bytes(self.array()?);
        let (data, rest) = self.0.split_at_checked(size as usize)?;
        self.0 = rest;
        Some(data)
    }

    fn text(&mut self) -> Option<Vec<u16>> {
        Some(crate::registry::units(self.bytes()?))
    }

    fn mark(&mut self) -> Option<Mark> {
        Some(Mark {
            time: self.number()? as i64,
            program: u32::from_le_bytes(self.array()?),
            user: u32::from_le_bytes(self.array()?),
        })
    }

    fn trace(&mut self) -> Option<Trace> {
        Some(Trace {
            created: self.mark()?,
            modified: self.mark()?,
        })
    }

    fn change(&mut self) -> Option<Change> {
        let [kind] = self.array()?;
        // Son los dos que no empiezan por un número de ocho bytes.
        match kind {
            NAME => {
                let name = u32::from_le_bytes(self.array()?);
                return Some(Change::Name(name, self.text()?));
            }
            AUTHOR => return self.mark().map(Change::Author),
            _ => {}
        }
        let number = self.number()?;
        Some(match kind {
            BOOT => Change::Boot(number as i64),
            CREATE => Change::Create {
                id: number,
                parent: self.number()?,
                volatile: self.array::<1>()? != [0],
                modified: self.number()? as i64,
                name: self.text()?,
                class: self.text()?,
            },
            TOUCH => Change::Touch(number, self.number()? as i64),
            SET => {
                let kind = u32::from_le_bytes(self.array()?);
                let name = self.text()?;
                Change::Set(number, Value::new(name, kind, self.bytes()?.to_vec()))
            }
            DELETE_VALUE => Change::DeleteValue(number, self.text()?),
            DELETE_KEY => Change::DeleteKey(number),
            SIGN_KEY => Change::SignKey(number, self.trace()?),
            SIGN_VALUE => Change::SignValue(number, self.text()?, self.trace()?),
            _ => return None,
        })
    }
}

/// Lo contrario de `encode`. `None` si no se entiende.
pub fn decode(data: &[u8]) -> Option<Vec<Change>> {
    let mut reader = Reader(data);
    let mut changes = Vec::new();
    while !reader.0.is_empty() {
        changes.push(reader.change()?);
    }
    Some(changes)
}
