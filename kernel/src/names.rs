//! The tree of names of the objects: folders, links between them and private namespaces, and the
//! objects that only exist to be named or waited for in some way of their own.
//!
//! Almost every program uses `\BaseNamedObjects`, whose names are kept without that beginning. The
//! rest keep their whole path. The folders that Windows always has and the letters of the drives
//! are not kept: they are worked out.

use crate::debug::DebugObject;
use crate::fs;
use crate::lpc;
use crate::object::{self, Object};
use crate::process::UserThread;
use crate::scheduler;
use crate::security::{self, Who};
use crate::sync::Mutex;
use crate::wait::{self, Event, Waitable};
use alloc::borrow::ToOwned;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{Status, integrity, object as kind};
use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The objects that need nothing from the rest of the kernel.
pub trait Extra: Any + Send + Sync {
    fn type_name(&self) -> &'static str;

    /// One of the types of `comun::nt::object`.
    fn kind(&self) -> u32;

    /// What the generic rights mean (read, write, execute and all), and those that programs of a
    /// lower level can have. Without this, handles are not checked.
    fn rights(&self) -> Option<[u32; 5]> {
        None
    }

    fn waitable(&self) -> Option<Waitable> {
        None
    }
}

/// The object of a handle, if it is of that type.
pub fn cast<T: Extra>(object: Object) -> Result<Arc<T>, Status> {
    let Object::Extra(extra) = object else {
        return Err(Status::OBJECT_TYPE_MISMATCH);
    };
    let any: Arc<dyn Any + Send + Sync> = extra;
    any.downcast().map_err(|_| Status::OBJECT_TYPE_MISMATCH)
}

pub struct Directory {
    /// Its whole path.
    pub path: String,
    /// Whether someone has destroyed it, if it is a private namespace.
    pub is_gone: AtomicBool,
}

impl Directory {
    pub fn new(path: String) -> Self {
        Self {
            path,
            is_gone: AtomicBool::new(false),
        }
    }

    pub fn is_private(&self) -> bool {
        after(&self.path, PRIVATE).is_some()
    }
}

impl Extra for Directory {
    fn type_name(&self) -> &'static str {
        "Directory"
    }

    fn kind(&self) -> u32 {
        kind::DIRECTORY
    }

    fn rights(&self) -> Option<[u32; 5]> {
        let lower = match OPEN.contains(&self.path.as_str()) {
            true => 0xF,
            false => 3,
        };
        Some([0x2_0003, 0x2_000C, 0x2_0003, 0xF_000F, lower])
    }
}

pub struct Link {
    pub target: String,
}

impl Extra for Link {
    fn type_name(&self) -> &'static str {
        "SymbolicLink"
    }

    fn kind(&self) -> u32 {
        kind::SYMBOLIC_LINK
    }

    fn rights(&self) -> Option<[u32; 5]> {
        Some([0x2_0001, 0x2_0000, 0x2_0001, 0xF_0001, 1])
    }
}

/// Memory set aside for a notice that cannot fail. Here nothing has to be set aside.
pub struct Reserve {
    pub is_of_port: bool,
}

impl Extra for Reserve {
    fn type_name(&self) -> &'static str {
        match self.is_of_port {
            true => "IoCompletionReserve",
            false => "UserApcReserve",
        }
    }

    fn kind(&self) -> u32 {
        kind::RESERVE
    }
}

/// Where two threads of the same program meet, by a number that both know.
pub struct KeyedEvent {
    parties: Mutex<Vec<Party>>,
}

struct Party {
    key: u64,
    process: u64,
    is_release: bool,
    met: Arc<Event>,
}

impl Extra for KeyedEvent {
    fn type_name(&self) -> &'static str {
        "KeyedEvent"
    }

    fn kind(&self) -> u32 {
        kind::KEYED_EVENT
    }

    fn rights(&self) -> Option<[u32; 5]> {
        Some([0x2_0001, 0x2_0002, 0x2_0000, 0xF_0003, 1])
    }
}

impl KeyedEvent {
    pub fn new() -> Self {
        Self {
            parties: Mutex::new(Vec::new()),
        }
    }

    /// Waits for another thread that comes with the same number to do the opposite.
    pub fn meet(
        &self,
        thread: &Arc<UserThread>,
        key: u64,
        is_release: bool,
        alertable: bool,
        until: Option<u64>,
    ) -> Status {
        let process = thread.process.id;
        let own = Arc::new(Event::new(true, false));
        {
            let mut parties = self.parties.lock();
            let is_other =
                |one: &Party| (one.key, one.process, one.is_release) == (key, process, !is_release);
            if let Some(at) = parties.iter().position(is_other) {
                parties.remove(at).met.set(true);
                return Status::SUCCESS;
            }
            parties.push(Party {
                key,
                process,
                is_release,
                met: own.clone(),
            });
        }
        let object = [Waitable::Event(own.clone())];
        let status = wait::wait(thread, &object, false, alertable, until);
        if status == Status::SUCCESS {
            return status;
        }
        let mut parties = self.parties.lock();
        let before = parties.len();
        parties.retain(|one| !Arc::ptr_eq(&one.met, &own));
        // Someone may have arrived at the last moment.
        match parties.len() == before {
            true => Status::SUCCESS,
            false => status,
        }
    }
}

/// The one of those that do not say which.
pub fn default_event() -> Arc<KeyedEvent> {
    static DEFAULT: Mutex<Option<Arc<KeyedEvent>>> = Mutex::new(None);
    let mut event = DEFAULT.lock();
    event
        .get_or_insert_with(|| Arc::new(KeyedEvent::new()))
        .clone()
}

// --- Paths ---

const BASE: &str = r"\BaseNamedObjects";
const BASE_OF_SESSION: &str = r"\Sessions\1\BaseNamedObjects";
const LETTERS: &str = r"\GLOBAL??";
/// Where the private namespaces are. Nobody can reach them by their path.
const PRIVATE: &str = r"\Private";

/// The folders that are always there, and those that they are in.
const FOLDERS: [&str; 10] = [
    BASE,
    r"\Device",
    LETTERS,
    r"\KnownDlls",
    r"\RPC Control",
    r"\Security",
    r"\Sessions",
    r"\Sessions\1",
    r"\Sessions\1\Windows",
    r"\Windows",
];

/// Those in which any program can put its names.
const OPEN: [&str; 2] = [BASE, r"\RPC Control"];

/// What follows a folder, or nothing if the path is the folder.
fn after<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let (start, rest) = path.split_at_checked(folder.len())?;
    if !start.eq_ignore_ascii_case(folder) {
        return None;
    }
    match rest {
        "" => Some(""),
        rest => rest.strip_prefix('\\'),
    }
}

fn whole(path: &str) -> String {
    match path.starts_with('\\') {
        true => path.to_owned(),
        false => format!(r"{BASE}\{path}"),
    }
}

/// How a path is kept.
fn key_of(path: &str) -> &str {
    let mut rest = match [BASE, BASE_OF_SESSION]
        .iter()
        .find_map(|base| after(path, base))
    {
        Some("") => return BASE,
        Some(rest) => rest,
        None if path.starts_with('\\') => return path,
        None => path,
    };
    // There is only one session.
    for prefix in ["Global", "Local", r"Session\0", r"Session\1"] {
        if let Some(inner) = after(rest, prefix).filter(|inner| !inner.is_empty()) {
            rest = inner;
            break;
        }
    }
    rest
}

/// The links that are always there.
fn fixed_link(path: &str) -> Option<String> {
    for old in [r"\??", r"\DosDevices"] {
        if path.eq_ignore_ascii_case(old) {
            return Some(LETTERS.into());
        }
    }
    if path.eq_ignore_ascii_case(BASE_OF_SESSION) {
        return Some(BASE.into());
    }
    if path.eq_ignore_ascii_case(r"\KnownDlls\KnownDllPath") {
        return Some(r"C:\Windows\System32".into());
    }
    let name = after(path, LETTERS)?;
    if name.eq_ignore_ascii_case("Global") {
        return Some(LETTERS.into());
    }
    let letter = name.strip_suffix(':')?.to_ascii_uppercase();
    let mut drives = fs::drives().into_iter();
    let (letter, _) = drives.find(|(one, _)| letter.chars().eq([*one]))?;
    Some(fs::device(&format!(r"{letter}:\")).0)
}

/// Where a file path that goes through a name that a program has given to a folder (`subst`,
/// `DefineDosDevice`) really leads. The drives that there are go first.
pub fn through_device(path: &str) -> Option<String> {
    const START: &str = r"\??\";
    const MOST_LINKS: usize = 8;
    let mut found: Option<String> = None;
    for _ in 0..MOST_LINKS {
        let rest = found.as_deref().unwrap_or(path).strip_prefix(START)?;
        let (name, after) = rest.split_at(rest.find('\\').unwrap_or(rest.len()));
        // Almost always.
        if name.eq_ignore_ascii_case("C:") {
            return found;
        }
        let Some(target) = given_device(name) else {
            return found;
        };
        found = Some(format!("{}{after}", target.trim_end_matches('\\')));
    }
    None
}

fn given_device(name: &str) -> Option<String> {
    let path = format!(r"{LETTERS}\{}", name.to_ascii_uppercase());
    if name.is_empty() || fixed_link(&path).is_some() {
        return None;
    }
    let (object, _) = object::find(&path, kind::SYMBOLIC_LINK).ok()?;
    Some(cast::<Link>(object).ok()?.target.clone())
}

/// The letters that are not of a drive, but of the folder that a program has chosen.
pub fn given_letters() -> impl Iterator<Item = char> {
    ('A'..='Z').filter(|letter| is_given(*letter))
}

pub fn is_given(letter: char) -> bool {
    given_device(&format!("{letter}:")).is_some()
}

fn link(path: &str) -> Option<String> {
    fixed_link(path).or_else(|| {
        let (object, _) = object::find(key_of(path), kind::SYMBOLIC_LINK).ok()?;
        Some(cast::<Link>(object).ok()?.target.clone())
    })
}

fn is_folder(path: &str) -> bool {
    path.is_empty()
        || FOLDERS
            .iter()
            .any(|folder| path.eq_ignore_ascii_case(folder))
        || object::find(key_of(path), kind::DIRECTORY).is_ok()
}

/// The path that a name ends up in, after following the links that it goes through. `follow` says
/// whether the last part can also be one.
pub fn resolve(name: &str, follow: bool) -> Result<String, Status> {
    const MOST_LINKS: usize = 32;
    let mut path = whole(name);
    for _ in 0..MOST_LINKS {
        let ends = path.match_indices('\\').map(|(at, _)| at).skip(1);
        let ends = ends.chain(follow.then_some(path.len()));
        let found = ends
            .filter(|&at| at > 1)
            .find_map(|at| Some((link(&path[..at])?, at)));
        let Some((target, at)) = found else {
            return check(path);
        };
        path = target + &path[at..];
    }
    Err(Status::OBJECT_NAME_NOT_FOUND)
}

fn check(path: String) -> Result<String, Status> {
    const SYNTAX_BAD: Status = Status(0xC000_003B);
    if path.len() > 1 && path.ends_with('\\') || after(&path, PRIVATE).is_some() {
        return Err(SYNTAX_BAD);
    }
    let key = key_of(&path);
    // What the libraries put before the name of each object may have anything.
    if key.starts_with('\\') {
        let (folder, _) = key.rsplit_once('\\').unwrap_or_default();
        if !is_folder(folder) {
            return Err(Status::OBJECT_PATH_NOT_FOUND);
        }
    }
    Ok(key.to_owned())
}

/// A name inside a folder that is open.
pub fn inside(folder: &Directory, name: &str, follow: bool) -> Result<String, Status> {
    if name.starts_with('\\') {
        return Err(Status(0xC000_0033)); // STATUS_OBJECT_NAME_INVALID
    }
    if folder.is_gone.load(Relaxed) {
        return Err(Status::OBJECT_PATH_NOT_FOUND);
    }
    if folder.is_private() {
        return Ok(format!(r"{}\{name}", folder.path));
    }
    match folder.path == r"\" {
        true => resolve(&format!(r"\{name}"), follow),
        false => resolve(&format!(r"{}\{name}", folder.path), follow),
    }
}

/// Where the names of a confined program are, which only it reaches. The folders that are always
/// there and the private namespaces are the same for all.
pub fn confined(name: &str, package: &[u8]) -> String {
    let is_common = after(name, PRIVATE).is_some()
        || FOLDERS
            .iter()
            .chain(&[r"\"])
            .any(|one| name.eq_ignore_ascii_case(one));
    if is_common || after(name, LETTERS).is_some() {
        return name.to_owned();
    }
    let package: String = package.iter().map(|byte| format!("{byte:02x}")).collect();
    let name = name.strip_prefix('\\').unwrap_or(name);
    format!(r"{PRIVATE}\{package}\{name}")
}

/// The folder in which a name is, and whose it is. Private namespaces look at the handle.
pub fn parent(name: &str) -> Option<(Object, Who)> {
    if after(name, PRIVATE).is_some() {
        return None;
    }
    let (folder, _) = name.rsplit_once('\\')?;
    let folder = if folder.is_empty() { r"\" } else { folder };
    object::find(folder, kind::DIRECTORY).ok()
}

/// A folder or a link that is not kept, and its level: they are of nobody in particular.
pub fn find_fixed(path: &str, wanted: u32) -> Option<(Object, Who)> {
    let is_it = |folder: &&&str| path.eq_ignore_ascii_case(folder);
    match wanted {
        kind::DIRECTORY => {
            let folder = FOLDERS.iter().chain(&[r"\"]).find(is_it)?;
            let path = String::from(*folder);
            let level = match OPEN.contains(&path.as_str()) {
                true => integrity::LOW,
                false => integrity::HIGH,
            };
            Some((Object::Extra(Arc::new(Directory::new(path))), level.into()))
        }
        kind::SYMBOLIC_LINK => {
            let target = fixed_link(path)?;
            Some((
                Object::Extra(Arc::new(Link { target })),
                integrity::SYSTEM.into(),
            ))
        }
        _ => None,
    }
}

/// What there is in a folder: the names and their types, in order.
pub fn list(folder: &str) -> Vec<(String, &'static str)> {
    let mut all = BTreeMap::new();
    let mut add = |path: &str, kind: &'static str| {
        let (parent, name) = path.rsplit_once('\\').unwrap_or((BASE, path));
        let parent = if parent.is_empty() { r"\" } else { parent };
        if parent.eq_ignore_ascii_case(folder) && !name.is_empty() {
            all.insert(name.to_owned(), kind);
        }
    };
    for folder in FOLDERS {
        add(folder, "Directory");
    }
    for link in [
        r"\??",
        r"\DosDevices",
        BASE_OF_SESSION,
        r"\KnownDlls\KnownDllPath",
    ] {
        add(link, "SymbolicLink");
    }
    for (letter, _) in fs::drives() {
        add(&format!(r"{LETTERS}\{letter}:"), "SymbolicLink");
        let device = fs::device(&format!(r"{letter}:\")).0;
        add(&device, "Device");
    }
    add(&format!(r"{LETTERS}\Global"), "SymbolicLink");
    add(r"\Device\Null", "Device");
    let (complete, plain): (Vec<_>, Vec<_>) = object::names()
        .into_iter()
        .partition(|(name, _)| name.starts_with('\\'));
    for (name, kind) in &complete {
        add(name, kind);
    }
    let is_folder = |name: &str| {
        let is_it = |(other, kind): &(String, &str)| *kind == "Directory" && other == name;
        plain.iter().any(is_it)
    };
    for (name, kind) in &plain {
        // Without that folder, the backslash is one more letter.
        let (parent, own) = match name.rsplit_once('\\') {
            Some((parent, own)) if is_folder(parent) => (whole(parent), own),
            _ => (BASE.to_owned(), name.as_str()),
        };
        if parent.eq_ignore_ascii_case(folder) {
            all.insert(own.to_owned(), kind);
        }
    }
    all.into_iter().collect()
}

// --- Private namespaces ---

/// The path of the namespace that `OBJECT_BOUNDARY_DESCRIPTOR` describes, if this program is
/// inside of its limits: it has to belong to all of the groups, and have at least that level.
pub fn private(descriptor: &[u8]) -> Result<String, Status> {
    const HEADER: usize = 16;
    const NAME: u32 = 1;
    const GROUP: u32 = 2;
    const LEVEL: u32 = 3;
    let bad = Status::INVALID_PARAMETER;
    let number = |at: usize| {
        let four = descriptor.get(at..at + 4)?;
        four.try_into().ok().map(u32::from_le_bytes)
    };
    if number(0) != Some(1) || number(8).ok_or(bad)? as usize != descriptor.len() {
        return Err(bad);
    }
    let mut parts = Vec::new();
    let mut has_name = false;
    let mut at = HEADER;
    for _ in 0..number(4).ok_or(bad)? {
        let (kind, size) = (number(at).ok_or(bad)?, number(at + 4).ok_or(bad)? as usize);
        let data = descriptor.get(at + 8..at.saturating_add(size)).ok_or(bad)?;
        let own = security::who();
        match kind {
            NAME if !has_name && !data.is_empty() => has_name = true,
            GROUP | LEVEL => {
                let who = access::sid(data).ok_or(bad)?;
                let is_inside = match access::level_of(who) {
                    Some(level) => own.level >= level,
                    None => own.identity().is(who, access::ALLOW),
                };
                if !is_inside {
                    return Err(Status::ACCESS_DENIED);
                }
            }
            _ => return Err(bad),
        }
        // What fills the gap up to the next one does not count.
        let length = match kind {
            NAME => data.len(),
            _ => access::sid(data).map_or(0, <[u8]>::len),
        };
        let hexadecimal = data[..length].iter().map(|byte| format!("{byte:02x}"));
        parts.push(format!("{kind}-{}", hexadecimal.collect::<String>()));
        at = (at + size).next_multiple_of(8);
    }
    if !has_name {
        return Err(bad);
    }
    // The order in which they were added makes no difference.
    parts.sort();
    Ok(format!(r"{PRIVATE}\{}", parts.join(".")))
}

// --- Messages for whoever looks for errors ---

/// The levels that each component shows, for those that someone has changed.
static FILTERS: Mutex<BTreeMap<u32, u32>> = Mutex::new(BTreeMap::new());

/// Errors are always shown, whatever the component.
const ALWAYS: u32 = 1;

/// A small number is a position; a larger one, several at once.
fn mask(level: u32) -> u32 {
    if level < 32 { 1 << level } else { level }
}

pub fn set_filter(component: u32, level: u32, is_on: bool) -> Result<(), Status> {
    const MOST: usize = 0x1000;
    security::need(comun::privilege::DEBUG).map_err(|_| Status::ACCESS_DENIED)?;
    let mut filters = FILTERS.lock();
    if filters.len() >= MOST && !filters.contains_key(&component) {
        return Err(Status::INVALID_PARAMETER);
    }
    let shown = filters.entry(component).or_default();
    match is_on {
        true => *shown |= mask(level),
        false => *shown &= !mask(level),
    }
    Ok(())
}

pub fn is_shown(component: u32, level: u32) -> bool {
    let shown = FILTERS.lock().get(&component).copied().unwrap_or_default();
    (shown | ALWAYS) & mask(level) != 0
}

/// Creates one of these. `data` is what each type needs.
pub fn create(wanted: u32, path: Option<&str>, data: &[u8]) -> Result<Object, Status> {
    let object: Arc<dyn Extra> = match wanted {
        kind::DIRECTORY => Arc::new(Directory::new(whole(path.unwrap_or_default()))),
        kind::SYMBOLIC_LINK => {
            // It takes to another place whoever looks for a name.
            security::require(integrity::MEDIUM)?;
            let (units, _) = data.as_chunks();
            let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
            if units.is_empty() || path.is_none() {
                return Err(Status::INVALID_PARAMETER);
            }
            Arc::new(Link {
                target: String::from_utf16_lossy(&units),
            })
        }
        kind::KEYED_EVENT => Arc::new(KeyedEvent::new()),
        kind::RESERVE => Arc::new(Reserve {
            is_of_port: data.first() == Some(&1),
        }),
        kind::DEBUG => {
            let ends_with_it = data.first() == Some(&1);
            DebugObject::new(ends_with_it)
        }
        kind::PORT => {
            if data.len() != size_of::<comun::lpc::Options>() {
                return Err(Status::INVALID_PARAMETER);
            }
            // SAFETY: it is made of integers, and it is all there.
            let options = unsafe { data.as_ptr().cast::<comun::lpc::Options>().read_unaligned() };
            let thread = scheduler::current_thread().ok_or(Status::INVALID_PARAMETER)?;
            lpc::listen(&thread.process, options)
        }
        _ => return Err(Status::INVALID_PARAMETER),
    };
    Ok(Object::Extra(object))
}

/// The rights that are needed in a folder to put something new in it.
pub const CREATE_OBJECT: u32 = 4;
pub const TRAVERSE: u32 = 2;
