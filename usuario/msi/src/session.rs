//! An installation as the packages see it: its properties, its folders, its features, and what it is
//! asked to do. A program opens one by itself to look at a package, and the DLLs of the packages get
//! the one that is running.

use crate::handles::{self, Object, close_all_handles, close_handle, keep, lock, session};
use crate::quiet;
use crate::record::Product;
use crate::text::{Letter, give, given, or_empty, put};
use crate::ui::{self, message};
use crate::{code, databases, engine, error, state};
use installer::Answer;
use installer::database::{Cell, Database, Form};
use installer::expression;
use installer::package::{Package, Row};
use installer::state::State;
use installer::view::Record;
use ordenes::registry::wide;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

/// When a DLL of a package runs.
#[derive(Clone, Copy, PartialEq)]
pub enum Moment {
    Now,
    /// While the changes are made: it only knows what was left for it.
    Scheduled,
    Rollback,
    Commit,
}

/// What a DLL that is running tells to whom is installing.
pub enum Said {
    /// And where the answer goes.
    Message(u32, Record, Sender<i32>),
    /// It has finished, with its code.
    Done(u32),
}

pub struct Work {
    pub package: Package,
    pub state: State,
    pub moment: Moment,
    /// For one that is scheduled, its text.
    pub data: String,
    /// Whether something is being installed, and it is not only being looked at.
    pub is_running: bool,
    pub talk: Option<Sender<Said>>,
    pub reboots_at_end: bool,
    pub reboots_now: bool,
    pub log: Vec<String>,
}

impl Work {
    pub fn new(package: Package, state: State) -> Self {
        Self {
            package,
            state,
            moment: Moment::Now,
            data: String::new(),
            is_running: false,
            talk: None,
            reboots_at_end: false,
            reboots_now: false,
            log: Vec::new(),
        }
    }

    fn rows(&mut self, table: &str) -> Answer<Vec<Row>> {
        self.package.rows(table).map_err(|stop| stop.code)
    }

    /// The costs and the folders are known after `CostFinalize`.
    fn resolved(&self) -> Answer<&State> {
        match self.state.is_resolved() {
            true => Ok(&self.state),
            false => Err(error::FUNCTION_NOT_CALLED),
        }
    }

    fn property(&self, name: &str) -> String {
        match self.moment {
            Moment::Now => self.state.get(name).into(),
            _ => match name {
                "CustomActionData" => self.data.clone(),
                "ProductCode" => self.state.get(name).into(),
                "UserSID" => crate::record::own_sid().into(),
                _ => String::new(),
            },
        }
    }
}

/// `None` while whoever is installing has it.
pub struct Session(Mutex<Option<Work>>);

impl Session {
    pub fn new(work: Work) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some(work))))
    }

    pub fn with<T>(&self, work: impl FnOnce(&mut Work) -> Answer<T>) -> Answer<T> {
        work(lock(&self.0).as_mut().ok_or(error::INVALID_HANDLE_STATE)?)
    }

    pub fn take(&self) -> Option<Work> {
        lock(&self.0).take()
    }
}

/// Does something with the installation of a handle.
fn with<T>(handle: u32, work: impl FnOnce(&mut Work) -> Answer<T>) -> Answer<T> {
    session(handle)?.with(work)
}

/// Looks up what there already is of the product of a package.
pub fn compare(package: &mut Package, state: &mut State) -> Answer {
    let Some(product) = Product::find(state.get("ProductCode")) else {
        return Ok(());
    };
    for feature in product.features() {
        state.recorded.insert(feature.name, feature.is_installed);
    }
    for row in package.rows("Component").map_err(|stop| stop.code)? {
        if product.component(row.text("ComponentId")).is_some() {
            state.present.insert(row.text("Component").into());
        }
    }
    for (name, value) in [("Installed", "1"), ("ProductState", "5")] {
        state.properties.insert(name.into(), value.into());
    }
    Ok(())
}

// --- Opening a package ---

pub unsafe fn open_package<L: Letter>(path: *const L, target: *mut u32) -> u32 {
    // SAFETY: the same as in the other one.
    unsafe { open_package_ex(path, 0, target) }
}

pub unsafe fn open_package_ex<L: Letter>(path: *const L, options: u32, target: *mut u32) -> u32 {
    const IGNORE_MACHINE: u32 = 1;
    // SAFETY: the caller guarantees the text.
    let path = unsafe { or_empty(path) };
    let open = || {
        if path.is_empty() || target.is_null() || options & !IGNORE_MACHINE != 0 {
            return Err(error::INVALID_PARAMETER);
        }
        // `#` and the number of a database that is already open.
        let package = match path.strip_prefix('#') {
            Some(number) => {
                let number = number.parse().map_err(|_| error::INVALID_HANDLE)?;
                let database = handles::database(number)?;
                let database = database.with(|database| Ok(database.clone()))?;
                let path = database.path.clone();
                Package { database, path }
            }
            None => Package::open(Path::new(&path)).map_err(|stop| stop.code)?,
        };
        let handle = open_session(package, options & IGNORE_MACHINE == 0)?;
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(handle) };
        Ok(())
    };
    code(open())
}

fn open_session(mut package: Package, compares: bool) -> Answer<u32> {
    if package.property("ProductCode").is_empty() {
        return Err(error::PACKAGE_INVALID);
    }
    let level = ui::current_level().to_string();
    let mut state = State::new(&mut package, &[], &level).map_err(|stop| stop.code)?;
    if compares {
        compare(&mut package, &mut state)?;
    }
    let session = Session::new(Work::new(package, state));
    Ok(keep(Object::Session(session)))
}

pub unsafe fn open_product<L: Letter>(product: *const L, target: *mut u32) -> u32 {
    // SAFETY: the caller guarantees the text.
    let product = unsafe { or_empty(product) };
    let open = || {
        if target.is_null() {
            return Err(error::INVALID_PARAMETER);
        }
        let product = Product::known(&product)?;
        let path = product.get("LocalPackage");
        let package = Package::open(Path::new(&path)).map_err(|_| error::SOURCE_ABSENT)?;
        let handle = open_session(package, true)?;
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(handle) };
        Ok(())
    };
    code(open())
}

pub unsafe fn get_active_database(handle: u32) -> u32 {
    let Ok(session) = session(handle) else {
        return 0;
    };
    // Those that run while the changes are made do not have it.
    match session.with(|work| Ok(work.moment == Moment::Now)) {
        Ok(true) => databases::of_session(session),
        _ => 0,
    }
}

// --- Properties ---

unsafe fn give_answer<L: Letter>(text: Answer<String>, target: *mut L, size: *mut u32) -> u32 {
    match text {
        // SAFETY: the caller guarantees the room.
        Ok(text) => unsafe { give(&text, target, size) },
        Err(error) => error,
    }
}

pub unsafe fn get_property<L: Letter>(
    handle: u32,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(name) = given(name) else {
            return error::INVALID_PARAMETER;
        };
        let text = with(handle, |work| Ok(work.property(&name)));
        give_answer(text, target, size)
    }
}

/// That of the package, whatever the installation has changed.
pub unsafe fn get_product_property<L: Letter>(
    handle: u32,
    name: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(name) = given(name) else {
            return error::INVALID_PARAMETER;
        };
        let text = with(handle, |work| Ok(work.package.property(&name).to_string()));
        give_answer(text, target, size)
    }
}

pub unsafe fn set_property<L: Letter>(handle: u32, name: *const L, value: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (name, value) = unsafe { (given(name), or_empty(value)) };
    let set = || {
        let name = name.ok_or(error::INVALID_PARAMETER)?;
        with(handle, |work| match (name.is_empty(), value.is_empty()) {
            _ if work.moment != Moment::Now => Err(error::FUNCTION_FAILED),
            (true, true) => Ok(()),
            (true, false) => Err(error::FUNCTION_FAILED),
            (false, true) => {
                work.state.properties.remove(&name);
                Ok(())
            }
            (false, false) => {
                work.state.properties.insert(name, value);
                Ok(())
            }
        })
    };
    code(set())
}

pub unsafe fn get_language(handle: u32) -> u16 {
    const INVALID_HANDLE: u16 = error::INVALID_HANDLE as u16;
    let language = with(handle, |work| {
        Ok(work
            .package
            .property("ProductLanguage")
            .parse()
            .unwrap_or(0))
    });
    language.unwrap_or(INVALID_HANDLE)
}

pub unsafe fn evaluate_condition<L: Letter>(handle: u32, text: *const L) -> i32 {
    const FALSE: i32 = 0;
    const TRUE: i32 = 1;
    const NONE: i32 = 2;
    const ERROR: i32 = 3;
    // SAFETY: the caller guarantees the text.
    let text = unsafe { or_empty(text) };
    let result = with(handle, |work| {
        Ok(match text.trim().is_empty() {
            true => NONE,
            false => match expression::condition(&work.state, &text) {
                Some(true) => TRUE,
                Some(false) => FALSE,
                None => ERROR,
            },
        })
    });
    result.unwrap_or(ERROR)
}

/// `MSIRUNMODE`.
mod mode {
    pub const MAINTENANCE: i32 = 2;
    pub const CAN_UNDO: i32 = 3;
    pub const LOG: i32 = 4;
    pub const OPERATIONS: i32 = 5;
    pub const REBOOT_AT_END: i32 = 6;
    pub const REBOOT_NOW: i32 = 7;
    pub const CABINET: i32 = 8;
    pub const SCHEDULED: i32 = 16;
    pub const ROLLBACK: i32 = 17;
    pub const COMMIT: i32 = 18;
}

pub unsafe fn get_mode(handle: u32, what: i32) -> i32 {
    let is_it = with(handle, |work| {
        Ok(match what {
            mode::MAINTENANCE => !work.state.get("Installed").is_empty(),
            mode::CAN_UNDO | mode::OPERATIONS => work.is_running,
            mode::LOG => ui::current_log().is_some(),
            mode::REBOOT_AT_END => work.reboots_at_end,
            mode::REBOOT_NOW => work.reboots_now,
            mode::CABINET => {
                let mut media = work.rows("Media")?.into_iter();
                media.any(|row| !row.text("Cabinet").is_empty())
            }
            mode::SCHEDULED => work.moment == Moment::Scheduled,
            mode::ROLLBACK => work.moment == Moment::Rollback,
            mode::COMMIT => work.moment == Moment::Commit,
            _ => false,
        })
    });
    is_it.unwrap_or(false).into()
}

pub unsafe fn set_mode(handle: u32, what: i32, value: i32) -> u32 {
    code(with(handle, |work| {
        match what {
            mode::REBOOT_AT_END => work.reboots_at_end = value != 0,
            mode::REBOOT_NOW => work.reboots_now = value != 0,
            _ => return Err(error::ACCESS_DENIED),
        }
        Ok(())
    }))
}

// --- Folders ---

pub unsafe fn get_target_path<L: Letter>(
    handle: u32,
    folder: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(folder) = given(folder) else {
            return error::INVALID_PARAMETER;
        };
        let text = with(handle, |work| {
            let state = work.resolved()?;
            match state.sources.contains_key(&folder) {
                true => Ok(state.get(&folder).to_string()),
                false => Err(error::DIRECTORY),
            }
        });
        give_answer(text, target, size)
    }
}

pub unsafe fn get_source_path<L: Letter>(
    handle: u32,
    folder: *const L,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        let Some(folder) = given(folder) else {
            return error::INVALID_PARAMETER;
        };
        let text = with(handle, |work| {
            let state = work.resolved()?;
            let found = state.sources.get(&folder).cloned();
            found.ok_or(error::DIRECTORY)
        });
        give_answer(text, target, size)
    }
}

pub unsafe fn set_target_path<L: Letter>(handle: u32, folder: *const L, path: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (Some(folder), Some(path)) = (unsafe { (given(folder), given(path)) }) else {
        return error::INVALID_PARAMETER;
    };
    code(with(handle, |work| {
        if !work.resolved()?.sources.contains_key(&folder) {
            return Err(error::DIRECTORY);
        }
        let Work { package, state, .. } = work;
        let moved = state.move_folder(package, &folder, &path);
        moved.map_err(|stop| stop.code)
    }))
}

// --- Features and components ---

unsafe fn give_states(found: Answer<(i32, i32)>, now: *mut i32, then: *mut i32) -> u32 {
    // SAFETY: the caller guarantees the places.
    code(found.map(|(is, will_be)| unsafe {
        put(now, is);
        put(then, will_be);
    }))
}

pub unsafe fn get_feature_state<L: Letter>(
    handle: u32,
    feature: *const L,
    now: *mut i32,
    then: *mut i32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the places.
    unsafe {
        let feature = or_empty(feature);
        let found = with(handle, |work| {
            let found = work.resolved()?.feature_state(&feature);
            found.ok_or(error::UNKNOWN_FEATURE)
        });
        give_states(found, now, then)
    }
}

pub unsafe fn get_component_state<L: Letter>(
    handle: u32,
    component: *const L,
    now: *mut i32,
    then: *mut i32,
) -> u32 {
    // SAFETY: the caller guarantees the text and the places.
    unsafe {
        let component = or_empty(component);
        let found = with(handle, |work| {
            let found = work.resolved()?.component_state(&component);
            found.ok_or(error::UNKNOWN_COMPONENT)
        });
        give_states(found, now, then)
    }
}

fn is_state(asked: i32) -> bool {
    use installer::state::place::{ABSENT, DEFAULT, LOCAL, SOURCE, UNKNOWN};
    [ABSENT, DEFAULT, LOCAL, SOURCE, UNKNOWN].contains(&asked)
}

pub unsafe fn set_feature_state<L: Letter>(handle: u32, feature: *const L, asked: i32) -> u32 {
    // SAFETY: the caller guarantees the text.
    let feature = unsafe { or_empty(feature) };
    code(with(handle, |work| {
        if !is_state(asked) {
            return Err(error::INVALID_PARAMETER);
        }
        let known = &work.resolved()?.known;
        let names: Vec<String> = match feature.as_str() {
            "ALL" => known.keys().cloned().collect(),
            name if known.contains_key(name) => vec![name.into()],
            _ => return Err(error::UNKNOWN_FEATURE),
        };
        let Work { package, state, .. } = work;
        for name in names {
            state.ask(&name, asked);
        }
        state.resolve(package).map_err(|stop| stop.code)
    }))
}

pub unsafe fn set_component_state<L: Letter>(handle: u32, component: *const L, asked: i32) -> u32 {
    // SAFETY: the caller guarantees the text.
    let component = unsafe { or_empty(component) };
    code(with(handle, |work| {
        if !is_state(asked) {
            return Err(error::INVALID_PARAMETER);
        }
        if !work.resolved()?.components.contains_key(&component) {
            return Err(error::UNKNOWN_COMPONENT);
        }
        let Work { package, state, .. } = work;
        state.asked_components.insert(component, asked);
        state.resolve(package).map_err(|stop| stop.code)
    }))
}

pub unsafe fn set_install_level(handle: u32, level: i32) -> u32 {
    const MOST: i32 = 32767;
    code(with(handle, |work| {
        if level > MOST {
            return Err(error::INVALID_PARAMETER);
        }
        work.resolved()?;
        let Work { package, state, .. } = work;
        // With zero or less it stays as it is, and only what is chosen is worked out again.
        if level > 0 {
            let level = level.to_string();
            state.properties.insert("INSTALLLEVEL".into(), level);
            state.asked.clear();
        }
        state.resolve(package).map_err(|stop| stop.code)
    }))
}

/// The attributes of a feature, as the package has them and as the functions give them.
const ATTRIBUTES: [(i32, u32); 4] = [(2, 4), (4, 8), (8, 0x10), (32, 0x20)];
const FROM_SOURCE: i32 = 1;
const PREFERS_LOCAL: u32 = 1;
const PREFERS_SOURCE: u32 = 2;

pub unsafe fn get_feature_info<L: Letter>(
    handle: u32,
    feature: *const L,
    attributes: *mut u32,
    title: *mut L,
    title_size: *mut u32,
    help: *mut L,
    help_size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text, the places and the room.
    unsafe {
        let feature = or_empty(feature);
        let found = with(handle, |work| {
            let mut rows = work.rows("Feature")?.into_iter();
            let row = rows.find(|row| row.text("Feature") == feature);
            row.ok_or(error::UNKNOWN_FEATURE)
        });
        let row = match found {
            Ok(row) => row,
            Err(error) => return error,
        };
        let kept = row.number("Attributes").unwrap_or(0);
        let mut given = match kept & FROM_SOURCE {
            0 => PREFERS_LOCAL,
            _ => PREFERS_SOURCE,
        };
        for (own, other) in ATTRIBUTES {
            if kept & own != 0 {
                given |= other;
            }
        }
        put(attributes, given);
        let first = give(row.text("Title"), title, title_size);
        let second = give(row.text("Description"), help, help_size);
        first.max(second)
    }
}

pub unsafe fn set_feature_attributes<L: Letter>(
    handle: u32,
    feature: *const L,
    attributes: u32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let feature = unsafe { or_empty(feature) };
    code(with(handle, |work| {
        // Afterwards they are no longer looked at.
        if work.state.is_resolved() {
            return Err(error::FUNCTION_FAILED);
        }
        let table = work.package.database.table_mut("Feature");
        let table = table.map_err(|_| error::UNKNOWN_FEATURE)?;
        let column = table.column("Attributes").ok_or(error::FUNCTION_FAILED)?;
        let id = table.find(&[Cell::text(&feature)]);
        let id = id.ok_or(error::UNKNOWN_FEATURE)?;
        let at = table.position(id).ok_or(error::UNKNOWN_FEATURE)?;
        let mut cells = table.rows[at].cells.clone();
        /// Without the level, it cannot be unchecked: nobody asks for it here.
        const KEPT: i32 = 16;
        let mut kept = cells[column].as_number().unwrap_or(0) & KEPT;
        if attributes & PREFERS_SOURCE != 0 {
            kept |= FROM_SOURCE;
        }
        for (own, other) in ATTRIBUTES {
            if attributes & other != 0 {
                kept |= own;
            }
        }
        cells[column] = Cell::Int(kept);
        table.change(id, &cells)
    }))
}

pub unsafe fn get_feature_valid_states<L: Letter>(
    handle: u32,
    feature: *const L,
    target: *mut u32,
) -> u32 {
    const ONLY_SOURCE: i32 = 1;
    const OPTIONAL: i32 = 2;
    const NEVER_ABSENT: i32 = 16;
    /// In `File` and in the word count of the summary.
    const COMPRESSED: i32 = 0x4000;
    const ALL_COMPRESSED: i32 = 2;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the text.
    let feature = unsafe { or_empty(feature) };
    let found = with(handle, |work| {
        let mut features = work.rows("Feature")?.into_iter();
        let row = features.find(|row| row.text("Feature") == feature);
        let row = row.ok_or(error::UNKNOWN_FEATURE)?;
        let pairs = work.rows("FeatureComponents")?;
        let own = pairs.iter().filter(|pair| pair.text("Feature_") == feature);
        let own: Vec<&str> = own.map(|pair| pair.text("Component_")).collect();
        let (mut local, mut source) = (true, true);
        for component in work.rows("Component")? {
            if own.contains(&component.text("Component")) {
                let attributes = component.number("Attributes").unwrap_or(0);
                local &= attributes & ONLY_SOURCE == 0;
                source &= attributes & (ONLY_SOURCE | OPTIONAL) != 0;
            }
        }
        let words = work
            .package
            .database
            .summary
            .number(installer::summary::id::WORD_COUNT);
        let all = words.unwrap_or(0) & ALL_COMPRESSED != 0;
        for file in work.rows("File")? {
            let is_packed = all || file.number("Attributes").unwrap_or(0) & COMPRESSED != 0;
            source &= !(own.contains(&file.text("Component_")) && is_packed);
        }
        let absent = row.number("Attributes").unwrap_or(0) & NEVER_ABSENT == 0;
        let bit = |is_valid: bool, state: i32| (is_valid as u32) << state;
        // Nothing is only advertised here.
        Ok(bit(absent, state::ABSENT) | bit(local, state::LOCAL) | bit(source, state::SOURCE))
    });
    // SAFETY: it is not null, and the caller guarantees it.
    code(found.map(|states| unsafe { target.write(states) }))
}

// --- How much it takes up, in units of 512 bytes ---

const UNIT: i64 = 512;
/// What the disk gives at least to a file.
const CLUSTER: i64 = 4096;

/// That of each component.
fn sizes(work: &mut Work) -> Answer<HashMap<String, i64>> {
    let mut sizes = HashMap::new();
    for file in work.rows("File")? {
        let size = i64::from(file.number("FileSize").unwrap_or(0).max(0));
        let units = (size as u64).next_multiple_of(CLUSTER as u64) as i64 / UNIT;
        *sizes
            .entry(file.text("Component_").to_string())
            .or_insert(0) += units;
    }
    Ok(sizes)
}

fn fits(number: i64) -> i32 {
    number.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

/// What leaving something in a state adds to the disk.
fn cost(size: i64, is_there: bool, asked: i32) -> i64 {
    match asked {
        state::LOCAL | state::DEFAULT if !is_there => size,
        state::ABSENT | state::SOURCE if is_there => -size,
        _ => 0,
    }
}

pub unsafe fn get_feature_cost<L: Letter>(
    handle: u32,
    feature: *const L,
    tree: i32,
    asked: i32,
    target: *mut i32,
) -> u32 {
    const ONLY_IT: i32 = 0;
    const CHILDREN: i32 = 1;
    const PARENTS: i32 = 2;
    if target.is_null() || !(ONLY_IT..=PARENTS).contains(&tree) || !is_state(asked) {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the text.
    let feature = unsafe { or_empty(feature) };
    let found = with(handle, |work| {
        let known = &work.resolved()?.known;
        if !known.contains_key(&feature) {
            return Err(error::UNKNOWN_FEATURE);
        }
        let parent = |name: &str| known.get(name).map_or("", |one| one.parent.as_str());
        // With as many steps as features there are, a wrong chain ends.
        let is_under = |name: &str, other: &str| {
            let mut at = name.to_string();
            (0..known.len()).any(|_| {
                let is_it = at == other;
                at = parent(&at).to_string();
                is_it
            })
        };
        let names = known.keys().filter(|name| match tree {
            CHILDREN => is_under(name, &feature),
            PARENTS => is_under(&feature, name),
            _ => **name == feature,
        });
        let names: Vec<String> = names.cloned().collect();
        let sizes = sizes(work)?;
        let mut all: Vec<String> = Vec::new();
        for pair in work.rows("FeatureComponents")? {
            if names.iter().any(|name| name == pair.text("Feature_")) {
                all.push(pair.text("Component_").into());
            }
        }
        all.sort();
        all.dedup();
        let one = |name: &String| {
            let size = sizes.get(name).copied().unwrap_or(0);
            cost(size, work.state.present.contains(name), asked)
        };
        Ok(fits(all.iter().map(one).sum()))
    });
    // SAFETY: it is not null, and the caller guarantees it.
    code(found.map(|cost| unsafe { target.write(cost) }))
}

/// `C:`.
fn drive(path: &str) -> String {
    path.get(..2).unwrap_or("C:").to_uppercase()
}

pub unsafe fn enum_component_costs<L: Letter>(
    handle: u32,
    component: *const L,
    index: u32,
    asked: i32,
    target: *mut L,
    size: *mut u32,
    cost_target: *mut i32,
    temporary: *mut i32,
) -> u32 {
    // SAFETY: the caller guarantees the text, the places and the room.
    unsafe {
        let component = or_empty(component);
        if target.is_null() || size.is_null() || !component.is_empty() && !is_state(asked) {
            return error::INVALID_PARAMETER;
        }
        let found = with(handle, |work| {
            work.resolved()?;
            let sizes = sizes(work)?;
            let size = |name: &str| sizes.get(name).copied().unwrap_or(0);
            let mut drives: Vec<(String, i64)> = Vec::new();
            if component.is_empty() {
                // What installing needs besides the files, which here is nothing.
                for one in work.state.components.values().filter(|one| one.chosen) {
                    let drive = drive(&one.folder);
                    if !drives.iter().any(|(known, _)| *known == drive) {
                        drives.push((drive, 0));
                    }
                }
                drives.sort();
            } else {
                let one = work.state.components.get(&component);
                let one = one.ok_or(error::UNKNOWN_COMPONENT)?;
                let is_there = work.state.present.contains(&component);
                drives.push((drive(&one.folder), cost(size(&component), is_there, asked)));
            }
            drives
                .into_iter()
                .nth(index as usize)
                .ok_or(error::NO_MORE_ITEMS)
        });
        match found {
            Ok((drive, cost)) => {
                put(cost_target, fits(cost));
                put(temporary, 0);
                give(&drive, target, size)
            }
            Err(error) => error,
        }
    }
}

pub unsafe fn verify_disk_space(handle: u32) -> u32 {
    code(with(handle, |work| {
        if !work.state.is_resolved() {
            return Err(error::INVALID_HANDLE_STATE);
        }
        let sizes = sizes(work)?;
        let mut drives: HashMap<String, i64> = HashMap::new();
        for (name, one) in &work.state.components {
            let (_, asked) = work.state.component_state(name).unwrap_or((0, 0));
            let size = sizes.get(name).copied().unwrap_or(0);
            let cost = cost(size, work.state.present.contains(name), asked);
            *drives.entry(drive(&one.folder)).or_insert(0) += cost;
        }
        for (drive, cost) in drives {
            let free = engine::install::free_space(&format!(r"{drive}\"));
            if free.is_some_and(|free| (free as i64) < cost.saturating_mul(UNIT)) {
                return Err(error::DISK_FULL);
            }
        }
        Ok(())
    }))
}

// --- Messages ---

/// The text of an error, which the package may have with its number.
fn fill_template(work: &Work, kind: u32, record: &mut Record) {
    let is_error = matches!(
        kind & message::KIND,
        message::ERROR | message::WARNING | message::USER
    );
    let Cell::Int(number) = *record.get(1) else {
        return;
    };
    if !is_error || !record.get(0).is_null() {
        return;
    }
    let find = || {
        let table = work.package.database.tables.get("Error")?;
        let at = table.position(table.find(&[Cell::Int(number)])?)?;
        table.rows[at].cells.get(1).cloned()
    };
    if let Some(text) = find() {
        record.cells[0] = text;
    }
}

pub unsafe fn process_message(handle: u32, kind: i32, record: u32) -> i32 {
    const FAILED: i32 = -1;
    let say = || {
        let mut record = lock(&*handles::record(record)?).record.clone();
        let kind = kind as u32;
        let talk = with(handle, |work| {
            fill_template(work, kind, &mut record);
            let text = crate::records::format(&record, Some(&work.state));
            work.log.push(format!("  {text}"));
            if work.is_running {
                crate::engine::flush(&mut work.log);
            }
            // From here on it is only a text, with its properties already in.
            if !record.get(0).is_null() {
                record.cells[0] = Cell::text(&text.replace('[', r"[\[]"));
            }
            Ok(work.talk.clone())
        })?;
        let Some(talk) = talk else {
            return Ok(ui::say(kind, &record));
        };
        let (answer, answered) = channel();
        let sent = talk.send(Said::Message(kind, record, answer));
        sent.map_err(|_| error::FUNCTION_FAILED)?;
        answered.recv().map_err(|_| error::FUNCTION_FAILED)
    };
    say().unwrap_or(FAILED)
}

// --- Actions ---

/// What the type of an action of a package says.
pub mod kind {
    pub const SOURCE: i32 = 0x3F;
    pub const LIBRARY: i32 = 1;
    pub const INSTALLED_LIBRARY: i32 = 17;
    pub const CONTINUE: i32 = 0x40;
    pub const ASYNCHRONOUS: i32 = 0x80;
    pub const ROLLBACK: i32 = 0x100;
    pub const COMMIT: i32 = 0x200;
    pub const SCHEDULED: i32 = 0x400;
}

/// Why a DLL has not run.
pub enum Failed {
    /// It is for another processor, or what it needs is missing.
    CannotLoad,
    NoFunction,
}

/// A file that goes away with it.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Starts a function of a DLL of a package, in a thread of its own, as on Windows. What it says and
/// how it ends arrives at the channel.
pub fn start(
    session: &Arc<Session>,
    source: &str,
    is_installed: bool,
    entry: &str,
    talk: Sender<Said>,
) -> Answer {
    let (path, temporary, quiet) = session.with(|work| {
        if is_installed {
            let path = work.state.files.get(source).cloned();
            return Ok((path.ok_or(error::INSTALL_FAILURE)?, None, None));
        }
        let data = work.package.database.stream(&format!("Binary.{source}"));
        let data = data.and_then(|data| data.read().ok());
        let data = data.ok_or(error::INSTALL_FAILURE)?;
        if quiet::is_32_bits(&data)
            && let Some(quiet) = quiet::find(entry, work)
        {
            return Ok((String::new(), None, Some(quiet)));
        }
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("MSI{}-{count}.tmp", std::process::id());
        // With the rights of an administrator, not where any program could change it.
        let folder = match ordenes::elevation::is_elevated() {
            true => r"C:\Windows\Installer".into(),
            false => std::env::temp_dir(),
        };
        let path = folder.join(name);
        let write = || {
            std::fs::create_dir_all(&folder)?;
            let mut file = std::fs::File::options();
            let mut file = file.write(true).create_new(true).open(&path)?;
            std::io::Write::write_all(&mut file, &data)
        };
        write().map_err(|_| error::INSTALL_FAILURE)?;
        let name = path.to_string_lossy().into_owned();
        Ok((name, Some(Temporary(path)), None))
    })?;
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let (entry, session) = (format!("{entry}\0"), session.clone());
    std::thread::spawn(move || {
        let result = match quiet {
            Some(quiet) => {
                let (code, mut log) = quiet::run(&quiet);
                let _ = session.with(|work| {
                    work.log.append(&mut log);
                    Ok(())
                });
                Ok(code)
            }
            None => run_library(&session, &path, &entry),
        };
        drop(temporary);
        // Nobody else has it from here on, and whoever waits can take the installation back.
        drop(session);
        let code = match result {
            Ok(code) => code,
            Err(Failed::CannotLoad | Failed::NoFunction) => NOT_RUN,
        };
        let _ = talk.send(Said::Done(code));
    });
    Ok(())
}

/// What `Done` says of a DLL that could not run.
pub const NOT_RUN: u32 = u32::MAX;

fn run_library(
    session: &Arc<Session>,
    path: &str,
    entry: &str,
) -> std::result::Result<u32, Failed> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(path: *const u16, file: usize, flags: u32) -> usize;
        fn GetProcAddress(library: usize, name: *const u8) -> usize;
        fn FreeLibrary(library: usize) -> i32;
    }
    /// What it needs is also looked for next to it.
    const BESIDE: u32 = 8;
    // SAFETY: the texts end in a null, and it is the signature that Windows asks of these functions.
    unsafe {
        let library = LoadLibraryExW(wide(path).as_ptr(), 0, BESIDE);
        if library == 0 {
            return Err(Failed::CannotLoad);
        }
        let function = GetProcAddress(library, entry.as_ptr());
        if function == 0 {
            FreeLibrary(library);
            return Err(Failed::NoFunction);
        }
        let function: unsafe extern "system" fn(u32) -> u32 = std::mem::transmute(function);
        let handle = keep(Object::Session(session.clone()));
        let code = function(handle);
        close_handle(handle);
        // Those that it has left open.
        close_all_handles();
        FreeLibrary(library);
        Ok(code)
    }
}

/// Waits for one that has just started, answering what it says.
pub fn wait(said: &Receiver<Said>, mut answer: impl FnMut(u32, &Record) -> i32) -> u32 {
    loop {
        match said.recv() {
            Ok(Said::Message(kind, record, reply)) => _ = reply.send(answer(kind, &record)),
            Ok(Said::Done(code)) => return code,
            Err(_) => return error::INSTALL_FAILURE,
        }
    }
}

pub unsafe fn do_action<L: Letter>(handle: u32, name: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let name = unsafe { given(name) };
    code(session(handle).and_then(|session| act(&session, name)))
}

/// Does an action by its name. Those that change the computer only go in their sequence.
fn act(session: &Arc<Session>, name: Option<String>) -> Answer {
    let name = match name.filter(|name| !name.is_empty()) {
        Some(name) => name,
        None => session.with(|work| Ok(work.state.get("ACTION").to_string()))?,
    };
    let custom = session.with(|work| {
        let mut rows = work.rows("CustomAction")?.into_iter();
        Ok(rows.find(|row| row.text("Action") == name))
    })?;
    if let Some(action) = custom {
        return act_custom(session, &name, &action);
    }
    match name.as_str() {
        "CostInitialize" | "FileCost" | "IsolateComponents" | "ValidateProductID" => Ok(()),
        "CostFinalize" => session.with(|work| {
            let Work { package, state, .. } = work;
            state.resolve(package).map_err(|stop| stop.code)
        }),
        "LaunchConditions" => session.with(|work| {
            let rows = work.rows("LaunchCondition")?;
            let mut all = rows.iter();
            match all.all(|row| work.state.is(row.text("Condition"))) {
                true => Ok(()),
                false => Err(error::INSTALL_FAILURE),
            }
        }),
        // The whole installation, with what has been set here.
        "INSTALL" => {
            let (path, given) = session.with(|work| match work.is_running {
                true => Err(error::FUNCTION_NOT_CALLED),
                false => Ok((work.package.path.clone(), chosen_properties(work))),
            })?;
            match engine::perform(engine::Order::install(&path.to_string_lossy(), given)) {
                error::SUCCESS => Ok(()),
                error => Err(error),
            }
        }
        _ => Err(error::FUNCTION_NOT_CALLED),
    }
}

/// What whoever has opened a package has changed in it, as it would be written in a command.
fn chosen_properties(work: &mut Work) -> Vec<(String, String)> {
    let database = &work.package.database;
    let own = Package {
        database: database.clone(),
        path: work.package.path.clone(),
    };
    let is_public = |name: &str| !name.chars().any(char::is_lowercase);
    let is_ours = |name: &str| {
        let fixed = ["ACTION", "DATABASE", "SOURCEDIR", "ROOTDRIVE", "ALLUSERS"];
        fixed.contains(&name)
    };
    let all = work.state.properties.iter();
    let all = all
        .filter(|(name, value)| is_public(name) && !is_ours(name) && own.property(name) != **value);
    let mut given: Vec<(String, String)> = all.map(|(a, b)| (a.clone(), b.clone())).collect();
    if !work.state.asked.is_empty() {
        let chosen: Vec<&str> = work.state.features.iter().map(String::as_str).collect();
        given.push(("ADDLOCAL".into(), chosen.join(",")));
    }
    given
}

fn act_custom(session: &Arc<Session>, name: &str, action: &Row) -> Answer {
    let how = action.number("Type").unwrap_or(0);
    let (source, target) = (action.text("Source"), action.text("Target"));
    let result = match how & kind::SOURCE {
        // A property, or a folder.
        what @ (51 | 35) => session.with(|work| {
            let value = work.state.text(target);
            let Work { package, state, .. } = work;
            match what == 35 || state.sources.contains_key(source) && !value.is_empty() {
                true => state
                    .move_folder(package, source, &value)
                    .map_err(|stop| stop.code),
                false => {
                    state.properties.insert(source.into(), value);
                    Ok(())
                }
            }
        }),
        19 => session.with(|work| {
            let text = work.state.text(target);
            work.log.push(format!("  {name}: {text}"));
            Err(error::INSTALL_FAILURE)
        }),
        what @ (kind::LIBRARY | kind::INSTALLED_LIBRARY) => {
            let (talk, said) = channel();
            let is_installed = what == kind::INSTALLED_LIBRARY;
            start(session, source, is_installed, target, talk)?;
            match wait(&said, |_, _| 0) {
                error::SUCCESS => Ok(()),
                NOT_RUN => Err(error::INSTALL_FAILURE),
                code => Err(code),
            }
        }
        _ => Err(error::FUNCTION_NOT_CALLED),
    };
    match how & kind::CONTINUE != 0 {
        true => Ok(()),
        false => result,
    }
}

pub unsafe fn sequence<L: Letter>(handle: u32, table: *const L, mode: i32) -> u32 {
    // SAFETY: the caller guarantees the text.
    let Some(table) = (unsafe { given(table) }).filter(|_| mode == 0) else {
        return error::INVALID_PARAMETER;
    };
    let run = || {
        let session = session(handle)?;
        let mut steps = session.with(|work| {
            if !work.package.has(&table) {
                return Err(error::FUNCTION_NOT_CALLED);
            }
            work.rows(&table)
        })?;
        steps.retain(|row| row.number("Sequence").is_some_and(|number| number > 0));
        steps.sort_by_key(|row| row.number("Sequence"));
        for step in steps {
            let is_met = session.with(|work| Ok(work.state.is(step.text("Condition"))))?;
            if is_met {
                match act(&session, Some(step.text("Action").into())) {
                    // It asks for the rest not to be done, and it is not a failure.
                    Err(error::NO_MORE_ITEMS) => return Ok(()),
                    result => result?,
                }
            }
        }
        Ok(())
    };
    code(run())
}

/// One that nobody has: whoever takes the package of an installation leaves it in its place.
pub fn no_package() -> Package {
    Package {
        database: Database::new(Path::new(""), Form::Installer),
        path: PathBuf::new(),
    }
}
