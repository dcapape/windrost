//! The databases of the packages, and the queries.

use crate::handles::{Object, database, keep, lock, record, view};
use crate::records::{explain, keep_record};
use crate::session::Session;
use crate::text::{Letter, give, given, or_empty, put};
use crate::{code, error};
use installer::database::{Cell, Database, Form};
use installer::validate::Problem;
use installer::view::{Change, Record, View};
use installer::{Answer, archive, transform};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    ReadOnly,
    /// What is changed is saved when asked to.
    Transact,
    /// It is saved in any case.
    Direct,
}

/// A database that is a file.
pub struct Opened {
    database: Mutex<Database>,
    mode: Mode,
}

impl Drop for Opened {
    fn drop(&mut self) {
        let mut database = lock(&self.database);
        if self.mode == Mode::Direct && database.is_changed {
            let _ = database.save();
        }
    }
}

/// Where a database is: open by itself, or that of an installation.
#[derive(Clone)]
pub enum Base {
    File(Arc<Opened>),
    Session(Arc<Session>),
}

impl Base {
    pub fn with<T>(&self, work: impl FnOnce(&mut Database) -> Answer<T>) -> Answer<T> {
        match self {
            Self::File(opened) => work(&mut lock(&opened.database)),
            Self::Session(session) => session.with(|one| work(&mut one.package.database)),
        }
    }

    fn can_save(&self) -> bool {
        matches!(self, Self::File(opened) if opened.mode != Mode::ReadOnly)
    }
}

/// A query that someone has open.
pub struct Query {
    base: Base,
    view: Mutex<View>,
    /// Those that are left to be said.
    problems: Mutex<Vec<Problem>>,
}

fn open(path: &str, how: usize, output: Option<String>) -> Answer<Base> {
    const PATCH: usize = 32;
    const CANNOT_OPEN: i32 = 2203;
    let form = match how & PATCH {
        0 => Form::Installer,
        _ => Form::Patch,
    };
    let path = match path {
        "" => PathBuf::new(),
        path => std::path::absolute(path).map_err(|_| error::OPEN_FAILED)?,
    };
    let (mode, is_new) = match how & !PATCH {
        0 => (Mode::ReadOnly, false),
        1 => (Mode::Transact, false),
        2 => (Mode::Direct, false),
        3 => (Mode::Transact, true),
        4 => (Mode::Direct, true),
        _ => return Err(error::INVALID_PARAMETER),
    };
    let mut database = match is_new {
        true => {
            let folder = path.parent().is_none_or(|one| one.is_dir());
            if !folder {
                return Err(error::CREATE_FAILED);
            }
            Database::new(&path, form)
        }
        false => {
            let opened = Database::open(&path).map_err(|failure| {
                let code = failure.raw_os_error().unwrap_or(0).to_string();
                explain(CANNOT_OPEN, &[&path.to_string_lossy(), &code]);
                error::OPEN_FAILED
            })?;
            if opened.form != form {
                return Err(error::OPEN_FAILED);
            }
            opened
        }
    };
    let mode = match output {
        Some(output) => {
            database.path = std::path::absolute(output).map_err(|_| error::CREATE_FAILED)?;
            database.is_changed = true;
            Mode::Transact
        }
        None => mode,
    };
    // One without a name is only for a while.
    let mode = if path.as_os_str().is_empty() && database.path.as_os_str().is_empty() {
        Mode::ReadOnly
    } else {
        mode
    };
    let database = Mutex::new(database);
    Ok(Base::File(Arc::new(Opened { database, mode })))
}

pub unsafe fn open_database<L: Letter>(path: *const L, persist: *const L, target: *mut u32) -> u32 {
    /// Lower than this, it is not a text but one of the ways of opening it.
    const WAYS: usize = 64;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let is_way = persist.addr() < WAYS;
    // SAFETY: the caller guarantees the texts.
    let (path, output) = unsafe {
        let output = (!is_way).then(|| or_empty(persist));
        (or_empty(path), output)
    };
    let opened = match output {
        Some(_) => open(&path, 0, output.clone()),
        None => open(&path, persist.addr(), None),
    };
    match opened {
        Ok(base) => {
            // SAFETY: it is not null, and the caller guarantees it.
            unsafe { target.write(keep(Object::Database(base))) };
            error::SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe fn database_commit(handle: u32) -> u32 {
    let commit = || {
        let base = database(handle)?;
        if !base.can_save() {
            return Ok(());
        }
        base.with(|database| match database.is_changed {
            true => database.save().map_err(|_| error::FUNCTION_FAILED),
            false => Ok(()),
        })
    };
    code(commit())
}

pub unsafe fn get_database_state(handle: u32) -> i32 {
    match database(handle) {
        Ok(base) => base.can_save().into(),
        Err(_) => -1,
    }
}

// --- Queries ---

pub unsafe fn database_open_view<L: Letter>(handle: u32, text: *const L, target: *mut u32) -> u32 {
    const UNKNOWN_TABLE: i32 = 2228;
    // SAFETY: the caller guarantees the text.
    let text = unsafe { given(text) };
    let open = || {
        let text = text.ok_or(error::INVALID_PARAMETER)?;
        if target.is_null() {
            return Err(error::INVALID_PARAMETER);
        }
        let base = database(handle)?;
        let view = base.with(|database| {
            View::open(database, &text).inspect_err(|_| {
                if let Some(name) = installer::view::missing_table(database, &text) {
                    let path = database.path.to_string_lossy();
                    explain(UNKNOWN_TABLE, &[&path, &name, &text]);
                }
            })
        })?;
        let query = Query {
            base,
            view: Mutex::new(view),
            problems: Mutex::new(Vec::new()),
        };
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(keep(Object::View(Arc::new(query)))) };
        Ok(())
    };
    code(open())
}

pub unsafe fn view_execute(handle: u32, given: u32) -> u32 {
    let execute = || {
        let query = view(handle)?;
        let given = match given {
            0 => Record::default(),
            given => lock(&*record(given)?).record.clone(),
        };
        query
            .base
            .with(|database| lock(&query.view).execute(database, &given))
    };
    code(execute())
}

pub unsafe fn view_fetch(handle: u32, target: *mut u32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let result = view(handle).and_then(|query| lock(&query.view).fetch());
    let (number, code) = match result {
        Ok(record) => (keep_record(record), error::SUCCESS),
        Err(error) => (0, error),
    };
    // SAFETY: it is not null, and the caller guarantees it.
    unsafe { target.write(number) };
    code
}

pub unsafe fn view_close(handle: u32) -> u32 {
    code(view(handle).map(|query| lock(&query.view).close()))
}

pub unsafe fn view_modify(handle: u32, how: i32, given: u32) -> u32 {
    let modify = || {
        let query = view(handle)?;
        let how = Change::from_number(how).ok_or(error::INVALID_PARAMETER)?;
        let held = record(given)?;
        let mut held = lock(&held);
        let mut view = lock(&query.view);
        let result = query
            .base
            .with(|database| view.modify(database, how, &mut held.record));
        *lock(&query.problems) = std::mem::take(&mut view.problems);
        result
    };
    code(modify())
}

pub unsafe fn view_get_error<L: Letter>(handle: u32, target: *mut L, size: *mut u32) -> i32 {
    const INVALID_ARGUMENT: i32 = -3;
    const MORE_DATA: i32 = -2;
    let Ok(query) = view(handle) else {
        return INVALID_ARGUMENT;
    };
    let mut problems = lock(&query.problems);
    let (column, fault) = match problems.first() {
        Some(problem) => (problem.column.as_str(), problem.fault as i32),
        None => ("", 0),
    };
    // SAFETY: the caller guarantees the room.
    match unsafe { give(column, target, size) } {
        error::SUCCESS => {}
        error::MORE_DATA => return MORE_DATA,
        _ => return INVALID_ARGUMENT,
    }
    if !problems.is_empty() {
        problems.remove(0);
    }
    fault
}

pub unsafe fn view_get_column_info(handle: u32, what: i32, target: *mut u32) -> u32 {
    const NAMES: i32 = 0;
    const TYPES: i32 = 1;
    let get = || {
        if target.is_null() || !(NAMES..=TYPES).contains(&what) {
            return Err(error::INVALID_PARAMETER);
        }
        let query = view(handle)?;
        let view = lock(&query.view);
        let cells = view.columns().iter().map(|column| match what {
            NAMES => Cell::text(&column.name),
            _ => Cell::text(&archive::type_name(column)),
        });
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(keep_record(Record::of(cells))) };
        Ok(())
    };
    code(get())
}

// --- Whole tables ---

pub unsafe fn database_get_primary_keys<L: Letter>(
    handle: u32,
    table: *const L,
    target: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let table = unsafe { given(table) };
    let get = || {
        let table = table.ok_or(error::INVALID_PARAMETER)?;
        if target.is_null() {
            return Err(error::INVALID_PARAMETER);
        }
        let record = database(handle)?.with(|database| {
            let keys = match table.as_str() {
                "_Tables" | "_Streams" | "_Storages" => vec!["Name".to_string()],
                "_Columns" => vec!["Table".into(), "Number".into()],
                name => {
                    let columns = database.table(name)?.columns.iter();
                    let keys = columns.filter(|one| one.has(installer::database::kind::KEY));
                    keys.map(|column| column.name.clone()).collect()
                }
            };
            let mut record = Record::of(keys.iter().map(|key| Cell::text(key)));
            record.cells[0] = Cell::text(&table);
            Ok(record)
        })?;
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(keep_record(record)) };
        Ok(())
    };
    code(get())
}

pub unsafe fn database_is_table_persistent<L: Letter>(handle: u32, table: *const L) -> i32 {
    const FALSE: i32 = 0;
    const TRUE: i32 = 1;
    const NONE: i32 = 2;
    const ERROR: i32 = 3;
    // SAFETY: the caller guarantees the text.
    let Some(table) = (unsafe { given(table) }) else {
        return ERROR;
    };
    let ask = || {
        database(handle)?.with(|database| {
            Ok(match database.tables.get(&table) {
                Some(table) if table.is_temporary => FALSE,
                Some(_) => TRUE,
                None => NONE,
            })
        })
    };
    ask().unwrap_or(ERROR)
}

pub unsafe fn database_export<L: Letter>(
    handle: u32,
    table: *const L,
    folder: *const L,
    file: *const L,
) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let texts = unsafe { (given(table), given(folder), given(file)) };
    let (Some(table), Some(folder), Some(file)) = texts else {
        return error::INVALID_PARAMETER;
    };
    let export = || {
        if !Path::new(&folder).is_dir() {
            return Err(error::BAD_PATHNAME);
        }
        database(handle)?.with(|database| {
            archive::export(database, &table, Path::new(&folder), Path::new(&file))
        })
    };
    code(export())
}

pub unsafe fn database_import<L: Letter>(handle: u32, folder: *const L, file: *const L) -> u32 {
    // SAFETY: the caller guarantees the texts.
    let (Some(folder), Some(file)) = (unsafe { (given(folder), given(file)) }) else {
        return error::INVALID_PARAMETER;
    };
    let import = || {
        let (folder, file) = (Path::new(&folder), Path::new(&file));
        let base = database(handle)?;
        if !folder.join(file).is_file() {
            return Err(error::BAD_PATHNAME);
        }
        base.with(|database| archive::import(database, folder, file))
    };
    code(import())
}

/// A copy, because both may be the same one.
fn copy(handle: u32) -> Answer<Database> {
    database(handle)?.with(|database| Ok(database.clone()))
}

pub unsafe fn database_merge<L: Letter>(handle: u32, other: u32, notes: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let notes = unsafe { or_empty(notes) };
    let merge = || {
        let other = copy(other)?;
        database(handle)?.with(|database| archive::merge(database, &other, &notes))
    };
    code(merge())
}

// --- Transforms ---

/// How many times what a transform gives for forgiving fits: the rest is for whom reads it.
const FORGIVEN: i32 = 0x13F;

pub unsafe fn database_generate_transform<L: Letter>(
    new: u32,
    old: u32,
    path: *const L,
    _: i32,
    _: i32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let path = unsafe { or_empty(path) };
    let generate = || {
        let (new, old) = (copy(new)?, copy(old)?);
        let storage = transform::generate(&new, &old).ok_or(error::NO_DATA)?;
        // Without a path, it was only to know whether they are the same.
        if path.is_empty() {
            return Ok(());
        }
        let summary = transform::describe(&new, &old, 0, 0);
        let path = std::path::absolute(&path).map_err(|_| error::CREATE_FAILED)?;
        let mut made = transform::file(&path, &storage, summary);
        made.save().map_err(|_| error::CREATE_FAILED)
    };
    code(generate())
}

pub unsafe fn create_transform_summary_info<L: Letter>(
    new: u32,
    old: u32,
    path: *const L,
    forgiven: i32,
    checks: i32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let path = unsafe { or_empty(path) };
    let create = || {
        let (new, old) = (copy(new)?, copy(old)?);
        let mut file = Database::open(Path::new(&path)).map_err(|_| error::OPEN_FAILED)?;
        if file.form != Form::Transform {
            return Err(error::OPEN_FAILED);
        }
        for (database, missing) in [(&old, "ProductCode"), (&new, "ProductCode")] {
            if transform::property(database, missing).is_empty() {
                return Err(error::PACKAGE_INVALID);
            }
        }
        file.summary = transform::describe(&new, &old, forgiven as u32, checks as u32);
        file.save().map_err(|_| error::CREATE_FAILED)
    };
    code(create())
}

pub unsafe fn database_apply_transform<L: Letter>(
    handle: u32,
    path: *const L,
    forgiven: i32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let Some(path) = (unsafe { given(path) }) else {
        return error::INVALID_PARAMETER;
    };
    let apply = || {
        if forgiven & !FORGIVEN != 0 {
            return Err(error::INVALID_PARAMETER);
        }
        database(handle)?.with(|database| {
            // One of those that are inside.
            let (summary, storage) = match path.strip_prefix(':') {
                Some(name) => {
                    let storage = database.storages.get(name).cloned();
                    let storage = storage.ok_or(error::OPEN_FAILED)?;
                    (storage.summary().unwrap_or_default(), storage)
                }
                None => transform::open(Path::new(&path))?,
            };
            transform::apply(database, &storage, forgiven as u32)?;
            if forgiven as u32 & transform::forgive::VIEW == 0 {
                transform::summary_after(database, &summary);
            }
            Ok(())
        })
    };
    code(apply())
}

/// Opens that of an installation, for whoever asks for it.
pub fn of_session(session: Arc<Session>) -> u32 {
    keep(Object::Database(Base::Session(session)))
}

/// What `MsiVerifyPackage` and those that open packages say of one.
pub fn verify(path: &str) -> Answer {
    let package = installer::package::Package::open(Path::new(path));
    package.map(|_| ()).map_err(|stop| stop.code)
}

pub unsafe fn verify_package<L: Letter>(path: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    match unsafe { given(path) } {
        Some(path) => code(verify(&path)),
        None => error::INVALID_PARAMETER,
    }
}

/// `DLLVERSIONINFO`: its size, and the version of the installer of Windows that it is like.
pub unsafe fn get_version(target: *mut u32) -> u32 {
    const SIZE: u32 = 20;
    const INVALID: u32 = 0x8007_0057;
    const VERSION: [u32; 4] = [5, 0, 10_011, 1];
    // SAFETY: the caller guarantees the size that it says.
    unsafe {
        if target.is_null() || target.read() < SIZE {
            return INVALID;
        }
        for (place, number) in (1..).zip(VERSION) {
            put(target.add(place), number);
        }
    }
    0
}
