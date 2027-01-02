//! What each step of the installation does. The order is given by the package, in its
//! `InstallExecuteSequence` table.

use super::FAILED;
use super::cab::Cabinet;
use super::journal::{self, Item, Journal};
use super::link::{self, Link};
use super::window::Progress;
use crate::error;
use crate::patches::Applied;
use crate::record::{Owner, Place, Product};
use crate::session::{self, Moment, Session, Work, kind};
use crate::ui::{self, message};
use installer::database::Cell;
use installer::package::{Package, Row, long_name};
use installer::state::State;
use installer::view::Record;
use installer::{Result, Stop, summary};
use ordenes::registry::{self, Path as Key, READ, WRITE, wide};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::channel;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(folder: *const u16, own: *mut u64, all: *mut u64, free: *mut u64)
    -> i32;
    fn GetLocalTime(time: *mut [u16; 8]);
    fn LoadLibraryExW(name: *const u16, nothing: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
}

pub struct Install<'a> {
    pub package: Package,
    pub state: State,
    pub journal: Journal,
    pub progress: &'a Progress,
    /// Whether there is someone in front to answer.
    shows: bool,
    pub patches: Vec<Applied>,
    /// Those that have been given, to apply them again afterwards.
    pub transforms: String,
    pub removes_patches: bool,
    /// What was in place before, and what of this time is.
    pub old: Vec<Item>,
    touched: Vec<Item>,
    /// The steps of the package that are not supported.
    pub skipped: Vec<String>,
    pub log: Vec<String>,
    /// What to run if it fails, and at the end.
    for_rollback: Vec<Call>,
    for_commit: Vec<Call>,
    pub needs_reboot: bool,
}

/// What an action of a package runs.
enum What {
    Library {
        source: String,
        is_installed: bool,
        entry: String,
    },
    Program {
        line: String,
        folder: String,
    },
}

struct Call {
    name: String,
    what: What,
    kind: i32,
    moment: Moment,
    /// What another action has left for it.
    data: String,
}

/// Whether to go on with the following steps.
#[derive(PartialEq)]
enum Next {
    Go,
    /// An action has said that nothing else is needed.
    Enough,
}

/// What other installers do and this one does not, and the table that says so.
const UNKNOWN: [(&str, &str); 11] = [
    ("BindImage", "BindImage"),
    ("DuplicateFiles", "DuplicateFile"),
    ("InstallODBC", "ODBCDriver"),
    ("MoveFiles", "MoveFile"),
    ("MsiPublishAssemblies", "MsiAssembly"),
    ("RegisterClassInfo", "Class"),
    ("RegisterComPlus", "Complus"),
    ("RegisterFonts", "Font"),
    ("RegisterTypeLibraries", "TypeLib"),
    ("SelfRegModules", "SelfReg"),
    ("WriteIniValues", "IniFile"),
];

pub fn failed(what: &str, error: &dyn std::fmt::Display) -> Stop {
    Stop {
        code: FAILED,
        text: format!("{what}: {error}"),
    }
}

/// The numbers of a version that count, which are three.
fn version(text: &str) -> [u32; 3] {
    let mut parts = text.split('.').map(|part| part.trim().parse().unwrap_or(0));
    [0; 3].map(|_| parts.next().unwrap_or(0))
}

pub fn free_space(folder: &str) -> Option<u64> {
    // It may not exist yet.
    let existing = Path::new(folder).ancestors().find(|path| path.is_dir())?;
    let folder = wide(existing.to_str()?);
    let (mut own, mut all, mut free) = (0, 0, 0);
    // SAFETY: the text ends in a null and the others are numbers from here.
    let done = unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &mut own, &mut all, &mut free) };
    (done != 0).then_some(own)
}

/// Where the registry stores the classes and file types of each user.
fn root(number: i32, machine: bool) -> &'static str {
    match (number, machine) {
        (0, true) => r"HKLM\Software\Classes\",
        (0, false) => r"HKCU\Software\Classes\",
        (-1, true) | (2, _) => r"HKLM\",
        (3, _) => r"HKU\",
        _ => r"HKCU\",
    }
}

/// Writes to a file reporting how far along it is.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    mut step: impl FnMut(u64) -> io::Result<()>,
) -> io::Result<()> {
    let mut block = vec![0; 1 << 16];
    loop {
        let count = from.read(&mut block)?;
        if count == 0 {
            return to.flush();
        }
        to.write_all(&block[..count])?;
        step(count as u64)?;
    }
}

/// Counts what is written, and stops if it has been canceled.
fn step(progress: &Progress, count: u64) -> io::Result<()> {
    progress.done.fetch_add(count, Relaxed);
    if ui::is_listened(message::PROGRESS) {
        let count = count.min(i32::MAX as u64) as i32;
        let record = Record::of([Cell::Int(2), Cell::Int(count)]);
        if ui::say(message::PROGRESS, &record) == ui::CANCEL {
            progress.cancel();
        }
    }
    match progress.is_cancelled() {
        true => Err(io::Error::from(io::ErrorKind::Interrupted)),
        false => Ok(()),
    }
}

impl<'a> Install<'a> {
    pub fn new(
        package: Package,
        state: State,
        journal: Journal,
        progress: &'a Progress,
        shows: bool,
    ) -> Self {
        Self {
            package,
            state,
            journal,
            progress,
            shows,
            patches: Vec::new(),
            transforms: String::new(),
            removes_patches: false,
            old: Vec::new(),
            touched: Vec::new(),
            skipped: Vec::new(),
            log: Vec::new(),
            for_rollback: Vec::new(),
            for_commit: Vec::new(),
            needs_reboot: false,
        }
    }

    /// The steps of the package in order, each with its condition and, if it is its own, its row.
    fn steps(&mut self) -> Result<Vec<(String, String, Option<Row>)>> {
        let mut steps = Vec::new();
        for row in self.package.rows("InstallExecuteSequence")? {
            let sequence = row.number("Sequence").unwrap_or(0);
            // The negative ones are for when it ends, and zero, for never.
            if sequence > 0 {
                let (name, condition) = (row.text("Action"), row.text("Condition"));
                steps.push((sequence, name.to_string(), condition.to_string()));
            }
        }
        steps.sort_by_key(|(sequence, ..)| *sequence);
        let mut custom = HashMap::new();
        for row in self.package.rows("CustomAction")? {
            custom.insert(row.text("Action").to_string(), row);
        }
        let steps = steps.into_iter().map(|(_, name, condition)| {
            let action = custom.remove(&name);
            (name, condition, action)
        });
        Ok(steps.collect())
    }

    /// Whether a step has to be done now.
    fn is_met(&mut self, name: &str, condition: &str) -> bool {
        let is_met = self.state.is(condition);
        self.log.push(match is_met {
            true => format!("Paso {name}"),
            false => format!("Se salta {name}: no se cumple «{condition}»"),
        });
        super::flush(&mut self.log);
        is_met
    }

    pub fn run(&mut self) -> Result {
        let steps = self.steps()?;
        if steps.is_empty() {
            return Err(Stop::damaged("InstallExecuteSequence"));
        }
        self.tell_product(message::INSTALL_START);
        for (name, condition, action) in steps {
            if self.progress.is_cancelled() {
                return Err(Stop::cancelled());
            }
            if !self.is_met(&name, &condition) {
                continue;
            }
            self.tell_step(&name);
            match action {
                Some(action) => {
                    if self.custom(&name, &action)? == Next::Enough {
                        break;
                    }
                }
                None => self.standard(&name)?,
            }
        }
        self.commit();
        self.register()?;
        self.drop_stale();
        self.journal.save()?;
        self.tell_product(message::INSTALL_END);
        Ok(())
    }

    /// Does what the package says for when it is removed, and removes what was put in place. What
    /// goes wrong is left in `skipped`. Gives the files that could not be deleted.
    pub fn run_removal(&mut self) -> Vec<String> {
        let mut left = None;
        for (name, condition, action) in self.steps().unwrap_or_default() {
            if !self.is_met(&name, &condition) {
                continue;
            }
            self.tell_step(&name);
            let done = match (&action, name.as_str()) {
                (Some(action), _) => self.custom(&name, action),
                (None, "CostFinalize") => self.state.resolve(&mut self.package).map(|()| Next::Go),
                (None, "RemoveFiles") if left.is_none() => {
                    left = Some(self.journal.undo());
                    Ok(Next::Go)
                }
                _ => Ok(Next::Go),
            };
            match done {
                Ok(Next::Go) => {}
                Ok(Next::Enough) => break,
                Err(stop) => {
                    self.log.push(format!("  {}", stop.text));
                    self.skipped.push(name);
                }
            }
        }
        let left = left.unwrap_or_else(|| self.journal.undo());
        self.commit();
        left
    }

    // --- What others want to know ---

    fn tell(&mut self, kind: u32, cells: Vec<Cell>) {
        if !ui::is_listened(kind) {
            return;
        }
        let record = Record::of(cells);
        if ui::say(kind, &record) == ui::CANCEL {
            self.progress.cancel();
        }
    }

    fn tell_step(&mut self, name: &str) {
        self.tell(message::ACTION_START, vec![Cell::text(name)]);
    }

    fn tell_product(&mut self, kind: u32) {
        let (name, code) = (&self.journal.name, &self.journal.product);
        let mut cells = vec![Cell::text(name), Cell::text(code)];
        if kind == message::INSTALL_END {
            cells.push(Cell::Int(1));
        }
        self.tell(kind, cells);
    }

    /// Notes down something that is in place.
    pub fn note(&mut self, item: Item) {
        self.touched.push(item.clone());
        self.journal.add(item);
    }

    /// If there are fewer features than before, or a patch less, what was only theirs is removed.
    fn drop_stale(&mut self) {
        let mut recorded = self.state.recorded.iter();
        let has_less = recorded.any(|(name, was)| *was && !self.state.features.contains(name));
        if !has_less && !self.removes_patches {
            return;
        }
        // The folders and the keys stay with the product: the rest may also use them.
        let is_stale = |item: &Item| {
            !matches!(item, Item::Folder(_) | Item::Key(..)) && !self.touched.contains(item)
        };
        let stale = Journal {
            items: self
                .old
                .iter()
                .filter(|item| is_stale(item))
                .cloned()
                .collect(),
            ..self.journal.clone()
        };
        self.journal
            .items
            .retain(|item| !stale.items.contains(item));
        for path in stale.undo() {
            self.log.push(format!("  No se puede quitar {path}"));
            self.journal.add(Item::File(path));
        }
    }

    fn standard(&mut self, name: &str) -> Result {
        match name {
            "AppSearch" => self.search(),
            "LaunchConditions" => self.check_conditions(),
            "FindRelatedProducts" => self.find_related(false),
            "RemoveExistingProducts" => self.find_related(true),
            "CostFinalize" => self.state.resolve(&mut self.package),
            "InstallValidate" => self.check_space(),
            "RemoveRegistryValues" => self.remove_registry(),
            "RemoveFiles" => self.remove_files(),
            "CreateFolders" => self.create_folders(),
            "InstallFiles" => self.install_files(),
            "WriteRegistryValues" => self.write_registry(),
            "WriteEnvironmentStrings" => self.write_environment(),
            "RegisterProgIdInfo" => self.write_programs(),
            "RegisterExtensionInfo" => self.write_extensions(),
            "CreateShortcuts" => self.create_shortcuts(),
            "StopServices" => self.stop_services(),
            "DeleteServices" => self.delete_services(),
            "InstallServices" => self.install_services(),
            "StartServices" => self.start_services(),
            "ScheduleReboot" | "ForceReboot" => {
                self.needs_reboot = true;
                Ok(())
            }
            "InstallFinalize" => {
                self.commit();
                Ok(())
            }
            _ => {
                let unknown = UNKNOWN.iter().find(|(action, _)| *action == name);
                if let Some((_, table)) = unknown
                    && !self.package.rows(table)?.is_empty()
                {
                    self.skipped.push(name.into());
                }
                Ok(())
            }
        }
    }

    // --- Custom actions of the package ---

    fn custom(&mut self, name: &str, action: &Row) -> Result<Next> {
        /// Only if the windows of the package have been shown before.
        const AFTER_WINDOWS: i32 = 0x300;
        let how = action.number("Type").unwrap_or(0);
        let is_scheduled = how & kind::SCHEDULED != 0;
        if !is_scheduled && how & AFTER_WINDOWS == AFTER_WINDOWS {
            return Ok(Next::Go);
        }
        let (source, target) = (action.text("Source"), action.text("Target"));
        let program = |line: String| What::Program {
            line,
            folder: String::new(),
        };
        let what = match how & kind::SOURCE {
            51 => {
                let value = self.state.text(target);
                self.log.push(format!("  {source} = {value}"));
                let is_folder = self.state.sources.contains_key(source);
                if is_folder && !value.is_empty() {
                    self.state.move_folder(&mut self.package, source, &value)?;
                } else {
                    self.state.properties.insert(source.into(), value);
                }
                return Ok(Next::Go);
            }
            35 => {
                let value = self.state.text(target);
                self.state.move_folder(&mut self.package, source, &value)?;
                return Ok(Next::Go);
            }
            19 => {
                return Err(Stop {
                    code: FAILED,
                    text: self.state.text(target),
                });
            }
            what @ (kind::LIBRARY | kind::INSTALLED_LIBRARY) => What::Library {
                source: source.into(),
                is_installed: what == kind::INSTALLED_LIBRARY,
                entry: target.into(),
            },
            // A program that is already on disk: a file, in a folder or the one given by a
            // property.
            18 => {
                let path = self.state.files.get(source).map_or("", String::as_str);
                program(format!("\"{path}\" {}", self.state.text(target)))
            }
            50 => {
                let path = self.state.get(source);
                program(format!("\"{path}\" {}", self.state.text(target)))
            }
            34 => What::Program {
                line: self.state.text(target),
                folder: self.state.get(source).into(),
            },
            _ => {
                self.skipped.push(name.into());
                return Ok(Next::Go);
            }
        };
        let moment = match how & (kind::SCHEDULED | kind::ROLLBACK | kind::COMMIT) {
            _ if !is_scheduled => Moment::Now,
            flags if flags & kind::ROLLBACK != 0 => Moment::Rollback,
            flags if flags & kind::COMMIT != 0 => Moment::Commit,
            _ => Moment::Scheduled,
        };
        let call = Call {
            name: name.into(),
            what,
            kind: how,
            moment,
            data: self.state.get(name).into(),
        };
        match moment {
            Moment::Rollback => self.for_rollback.push(call),
            Moment::Commit => self.for_commit.push(call),
            _ => return self.call(call),
        }
        Ok(Next::Go)
    }

    fn call(&mut self, call: Call) -> Result<Next> {
        let can_fail = call.kind & kind::CONTINUE != 0;
        let result = match &call.what {
            What::Library { .. } => self.call_library(&call),
            What::Program { line, folder } => {
                let waits = call.kind & kind::ASYNCHRONOUS == 0;
                run_program(line, folder, waits).map_err(|problem| {
                    let (Problem::NotStarted(text) | Problem::Failed(text)) = &problem;
                    self.log.push(format!("  {line}: {text}"));
                    // The package goes on as if nothing had happened, but what it installs with
                    // that program is missing.
                    if can_fail && matches!(problem, Problem::NotStarted(_)) {
                        self.skipped.push(call.name.clone());
                    }
                    failed(&call.name, text)
                })
            }
        };
        match result {
            Err(stop) if can_fail => {
                self.log.push(format!("  {}", stop.text));
                Ok(Next::Go)
            }
            result => result,
        }
    }

    /// Runs a function of a DLL of the package, which has the installation in the meantime.
    fn call_library(&mut self, call: &Call) -> Result<Next> {
        let What::Library {
            source,
            is_installed,
            entry,
        } = &call.what
        else {
            return Ok(Next::Go);
        };
        // If it takes the whole process with it, what there is can still be removed.
        if call.moment != Moment::Rollback && !self.journal.items.is_empty() {
            self.journal.save()?;
        }
        let package = std::mem::replace(&mut self.package, session::no_package());
        let mut work = Work::new(package, std::mem::take(&mut self.state));
        let (talk, said) = channel();
        work.moment = call.moment;
        work.data.clone_from(&call.data);
        work.is_running = true;
        work.talk = Some(talk.clone());
        let session = Session::new(work);
        let started = session::start(&session, source, *is_installed, entry, talk);
        let (progress, shows, title) = (self.progress, self.shows, self.journal.name.clone());
        let code = match started {
            Ok(()) => session::wait(&said, |kind, record| {
                let answer = answer(kind, record, shows, &title);
                if answer == ui::CANCEL {
                    progress.cancel();
                }
                answer
            }),
            Err(code) => code,
        };
        // Nobody else can have taken it.
        if let Some(mut work) = session.take() {
            self.package = work.package;
            self.state = work.state;
            self.log.append(&mut work.log);
            self.needs_reboot |= work.reboots_at_end || work.reboots_now;
        }
        self.log.push(match code {
            session::NOT_RUN => "  No se puede usar su biblioteca".into(),
            code => format!("  Resultado {code}"),
        });
        match code {
            error::SUCCESS | error::FUNCTION_NOT_CALLED => Ok(Next::Go),
            error::NO_MORE_ITEMS => Ok(Next::Enough),
            error::USER_EXIT => Err(Stop::cancelled()),
            session::NOT_RUN => {
                self.skipped.push(call.name.clone());
                Ok(Next::Go)
            }
            code => Err(failed(
                &call.name,
                &format!("ha terminado con el error {code}"),
            )),
        }
    }

    /// What was left for when everything has gone well, which can no longer fail.
    fn commit(&mut self) {
        for call in std::mem::take(&mut self.for_commit) {
            let _ = self.call(call);
        }
    }

    /// What the package has for undoing its own, from last to first.
    pub fn roll_back(&mut self) {
        for call in std::mem::take(&mut self.for_rollback).into_iter().rev() {
            let _ = self.call(call);
        }
    }

    // --- Before touching anything ---

    /// Looks in the registry and on disk for whatever was there before.
    fn search(&mut self) -> Result {
        let mut signatures = HashMap::new();
        for row in self.package.rows("Signature")? {
            let wanted = Wanted {
                name: long_name(row.text("FileName")).into(),
                minimum: row.text("MinVersion").into(),
                maximum: row.text("MaxVersion").into(),
            };
            signatures.insert(row.text("Signature").to_string(), wanted);
        }
        let registry = self.package.rows("RegLocator")?;
        let folders = self.package.rows("DrLocator")?;
        for row in self.package.rows("AppSearch")? {
            let (property, signature) = (row.text("Property"), row.text("Signature_"));
            let of_it = |row: &&Row| row.text("Signature_") == signature;
            let name = signatures.get(signature);
            let mut found = registry
                .iter()
                .filter(of_it)
                .find_map(|row| self.find_key(row, name));
            if found.is_none() {
                let mut folders = folders.iter().filter(of_it);
                found = folders.find_map(|row| self.find_folder(row, name, &registry));
            }
            if let Some(value) = found {
                self.log.push(format!("  {property} = {value}"));
                self.state.properties.insert(property.into(), value);
            }
        }
        Ok(())
    }

    fn find_key(&self, row: &Row, file: Option<&Wanted>) -> Option<String> {
        const BITS_64: i32 = 16;
        const VIEW_32: u32 = 0x200;
        let kind = row.number("Type").unwrap_or(2);
        let view = if kind & BITS_64 == 0 { VIEW_32 } else { 0 };
        let roots: &[&str] = match row.number("Root")? {
            0 => &["HKCR"],
            1 => &["HKCU"],
            2 => &["HKLM"],
            3 => &["HKU"],
            _ => &["HKCU", "HKLM"],
        };
        let path = self.state.text(row.text("Key"));
        let name = self.state.text(row.text("Name"));
        // On Windows both views have it: it is which Windows it is.
        const SHARED: &str = r"software\microsoft\windows nt\currentversion";
        let is_shared = path.trim_end_matches('\\').eq_ignore_ascii_case(SHARED);
        let view = if is_shared { 0 } else { view };
        let value = roots.iter().find_map(|root| {
            let key = Key::parse(&format!(r"{root}\{path}"))?;
            key.open(READ | view).ok()?.value(&name).ok()
        })?;
        let text = || registry::until_null(&registry::units(&value.data));
        match kind & 0xF {
            // The value as is, with a mark if it is not a text.
            2 => Some(match value.kind {
                registry::EXPAND_SZ => format!("#%{}", text()),
                registry::DWORD => {
                    format!("#{}", registry::number(value.kind, &value.data)? as i32)
                }
                registry::BINARY => {
                    let digits = value.data.iter().map(|byte| format!("{byte:02X}"));
                    format!("#x{}", digits.collect::<String>())
                }
                registry::SZ if text().starts_with('#') => format!("#{}", text()),
                _ => text(),
            }),
            // The path of a folder or of a file, which has to exist.
            kind => {
                let text = text();
                let path = Path::new(text.trim_matches('"'));
                let folder = if kind == 1 { path.parent()? } else { path };
                match file {
                    Some(file) => {
                        let path = folder.join(&file.name);
                        file.is(&path).then(|| path.to_string_lossy().into_owned())
                    }
                    None => folder.is_dir().then(|| format!(r"{}\", folder.display())),
                }
            }
        }
    }

    fn find_folder(&self, row: &Row, file: Option<&Wanted>, registry: &[Row]) -> Option<String> {
        let path = self.state.text(row.text("Path"));
        let base = match row.text("Parent") {
            "" => String::new(),
            parent => {
                let mut rows = registry
                    .iter()
                    .filter(|row| row.text("Signature_") == parent);
                rows.find_map(|row| self.find_key(row, None))?
            }
        };
        let folder = Path::new(&base).join(path.trim_start_matches('\\'));
        let folder = Path::new(&existing(&folder.to_string_lossy())).to_path_buf();
        if folder.as_os_str().is_empty() {
            return None;
        }
        let Some(file) = file else {
            return folder.is_dir().then(|| format!(r"{}\", folder.display()));
        };
        let depth = row.number("Depth").unwrap_or(0);
        find_file(&folder, file, depth).map(|path| path.to_string_lossy().into_owned())
    }

    fn check_conditions(&mut self) -> Result {
        for row in self.package.rows("LaunchCondition")? {
            if !self.state.is(row.text("Condition")) {
                return Err(Stop {
                    code: FAILED,
                    text: self.state.text(row.text("Description")),
                });
            }
        }
        Ok(())
    }

    /// Checks which other versions of the program there are, and removes them if requested.
    fn find_related(&mut self, remove: bool) -> Result {
        const ONLY_DETECT: i32 = 0x2;
        const MINIMUM_INCLUDED: i32 = 0x100;
        const MAXIMUM_INCLUDED: i32 = 0x200;
        const OTHER_LANGUAGES: i32 = 0x400;
        /// The family of the Visual C++ package for x64, its code and its version. windrost has its
        /// libraries, and says the same in the registry (`kernel32/src/registry/store.rs`).
        const VISUAL_C: (&str, &str, &str) = (
            "{36F68A90-239C-34DF-B58C-64B30153CE35}",
            "{0E3BB569-69D6-4C34-BFF9-C2F81DB5E5F0}",
            "14.99.0.0",
        );
        let products = Journal::all();
        for row in self.package.rows("Upgrade")? {
            let attributes = row.number("Attributes").unwrap_or(0);
            let has = |flag: i32| attributes & flag != 0;
            let (minimum, maximum) = (row.text("VersionMin"), row.text("VersionMax"));
            let languages = row.text("Language");
            let mut found = Vec::new();
            let fits = |text: &str| {
                let own = version(text);
                let above = minimum.is_empty()
                    || own > version(minimum)
                    || has(MINIMUM_INCLUDED) && own == version(minimum);
                let below = maximum.is_empty()
                    || own < version(maximum)
                    || has(MAXIMUM_INCLUDED) && own == version(maximum);
                above && below
            };
            let (family, code, own) = VISUAL_C;
            let is_visual_c = family.eq_ignore_ascii_case(row.text("UpgradeCode")) && fits(own);
            for product in &products {
                let listed = languages.split(',').any(|other| other == product.language);
                if product.family.eq_ignore_ascii_case(row.text("UpgradeCode"))
                    && product.product != self.journal.product
                    && product.machine == self.state.machine
                    && product.own == self.journal.own
                    && fits(&product.version)
                    && (languages.is_empty() || listed != has(OTHER_LANGUAGES))
                {
                    found.push(product);
                }
            }
            if remove && !has(ONLY_DETECT) {
                for product in &found {
                    self.progress.say("Quitando la versión anterior…");
                    self.log
                        .push(format!("  Se quita {} {}", product.name, product.version));
                    let code = self.journal.product.clone();
                    let given = vec![("UPGRADINGPRODUCTCODE".into(), code)];
                    let mut removed = super::remove(product, &given, self.progress, self.shows);
                    self.log.append(&mut removed.log);
                    if !removed.left.is_empty() {
                        return Err(failed(
                            "No se puede quitar la versión anterior",
                            &in_use(&removed.left),
                        ));
                    }
                    // The folders it has not deleted, because they hold something else, become this
                    // one's.
                    for item in &product.items {
                        if matches!(item, Item::Folder(path) if Path::new(path).exists()) {
                            self.journal.add(item.clone());
                        }
                    }
                }
            } else if !remove && (is_visual_c || !found.is_empty()) {
                let codes = found.iter().map(|found| found.product.as_str());
                let codes: Vec<_> = codes.chain(is_visual_c.then_some(code)).collect();
                let property = row.text("ActionProperty").to_string();
                self.state.properties.insert(property, codes.join(";"));
            }
        }
        Ok(())
    }

    /// The files that have to be put in place, each with its row.
    fn chosen_files(&mut self) -> Result<Vec<Row>> {
        let mut rows = self.package.rows("File")?;
        rows.retain(|row| self.state.chosen(row.text("Component_")));
        rows.sort_by_key(|row| row.number("Sequence"));
        Ok(rows)
    }

    fn check_space(&mut self) -> Result {
        /// For the rest: folders, registry and the extra space files take up.
        const MARGIN: u64 = 8 << 20;
        let (mut size, mut replaced) = (0, 0);
        let mut folder = String::new();
        for row in self.chosen_files()? {
            size += row.number("FileSize").unwrap_or(0).max(0) as u64;
            let path = &self.state.files[row.text("File")];
            replaced += fs::metadata(path).map_or(0, |data| data.len());
            folder.clone_from(path);
        }
        self.progress.total.store(size, Relaxed);
        // From zero, and up to how much.
        let total = Cell::Int(size.min(i32::MAX as u64) as i32);
        let cells = vec![Cell::Int(0), total, Cell::Int(0), Cell::Int(0)];
        self.tell(message::PROGRESS, cells);
        let needed = (size + MARGIN).saturating_sub(replaced);
        match free_space(&folder) {
            Some(free) if free < needed => Err(Stop {
                code: FAILED,
                text: format!(
                    "No cabe en el disco: hacen falta {} MB y quedan {} MB libres.",
                    needed.div_ceil(1 << 20),
                    free >> 20
                ),
            }),
            _ => Ok(()),
        }
    }

    // --- Archivos ---

    /// Creates a folder and records those that were not there.
    fn make_folder(&mut self, path: &str) -> Result {
        let path = Path::new(path.trim_end_matches('\\'));
        let mut missing: Vec<&Path> = path.ancestors().take_while(|path| !path.is_dir()).collect();
        missing.reverse();
        for folder in missing {
            let what = format!("No se puede crear la carpeta «{}»", folder.display());
            fs::create_dir(folder).map_err(|error| failed(&what, &error))?;
            self.note(Item::Folder(folder.to_string_lossy().into_owned()));
        }
        Ok(())
    }

    fn create_folders(&mut self) -> Result {
        for row in self.package.rows("CreateFolder")? {
            if self.state.chosen(row.text("Component_")) {
                let folder = self.state.get(row.text("Directory_")).to_string();
                self.make_folder(&folder)?;
            }
        }
        Ok(())
    }

    fn remove_files(&mut self) -> Result {
        const WHEN_INSTALLING: i32 = 1;
        const WHEN_REMOVING: i32 = 2;
        for row in self.package.rows("RemoveFile")? {
            let mode = row.number("InstallMode").unwrap_or(0);
            let folder = self.state.get(row.text("DirProperty")).to_string();
            if !self.state.chosen(row.text("Component_")) || folder.is_empty() {
                continue;
            }
            match long_name(row.text("FileName")) {
                // The folder, if it is empty. The journal already takes care of those created here.
                "" if mode & WHEN_INSTALLING != 0 => _ = fs::remove_dir(&folder),
                "" => {}
                pattern => {
                    if mode & WHEN_INSTALLING != 0 {
                        journal::delete_files(&folder, pattern);
                    }
                    if mode & WHEN_REMOVING != 0 {
                        self.note(Item::Files(folder, pattern.into()));
                    }
                }
            }
        }
        Ok(())
    }

    fn install_files(&mut self) -> Result {
        /// Where the DLLs of windrost are, which a program cannot replace with its own.
        const SYSTEM: &str = r"c:\windows\";
        self.progress.say("Copiando los archivos…");
        let mut media = Vec::new();
        for row in self.package.rows("Media")? {
            let last = row.number("LastSequence").unwrap_or(0);
            media.push((last, row.text("Cabinet").to_string()));
        }
        media.sort();
        // Those of which a patch only has the differences, which are not known how to apply.
        let changed = self.package.rows("Patch")?;
        let changed: HashSet<&str> = changed.iter().map(|row| row.text("File_")).collect();
        let mut cabinets: HashMap<String, HashMap<String, String>> = HashMap::new();
        for row in self.chosen_files()? {
            if changed.contains(row.text("File")) {
                return Err(Stop {
                    code: error::PATCH_UNSUPPORTED,
                    text: "El parche solo trae las diferencias de los archivos, y eso no se \
                           admite: hace falta el instalador de la versión nueva."
                        .into(),
                });
            }
            let key = row.text("File").to_string();
            let path = self.state.files[&key].clone();
            let is_ours = self.old.contains(&Item::File(path.clone()));
            let is_there = !is_ours && Path::new(&path).exists();
            if is_there && path.to_lowercase().starts_with(SYSTEM) {
                self.log
                    .push(format!("  Se queda {path}, que es de windrost"));
                continue;
            }
            let folder = &path[..path.rfind('\\').map_or(0, |at| at + 1)];
            self.make_folder(folder)?;
            self.note(Item::File(path.clone()));
            let sequence = row.number("Sequence").unwrap_or(0);
            let disk = media.iter().find(|(last, _)| *last >= sequence);
            match disk.map_or("", |(_, cabinet)| cabinet) {
                "" => self.copy_loose(&row, &path)?,
                cabinet => {
                    let files = cabinets.entry(cabinet.into()).or_default();
                    files.insert(key, path);
                }
            }
        }
        let mut cabinets: Vec<_> = cabinets.into_iter().collect();
        cabinets.sort_by(|(a, _), (b, _)| a.cmp(b));
        for (name, files) in cabinets {
            let count = files.len();
            let done = match name.strip_prefix('#') {
                Some(stream) => {
                    let source = self.stream(stream);
                    source.and_then(|source| extract(source, files, self.progress))
                }
                None => {
                    let path = Path::new(self.state.get("SourceDir")).join(&name);
                    File::open(path).and_then(|file| extract(file, files, self.progress))
                }
            };
            let done = done.map_err(|error| self.copy_failed(&name, &error))?;
            if done != count {
                return Err(failed(&name, &"le faltan archivos"));
            }
        }
        Ok(())
    }

    /// A file of the package or, if it is not there, of one of its patches.
    fn stream(&mut self, name: &str) -> io::Result<installer::package::Stream> {
        let found = self.package.stream(name);
        if found.is_ok() {
            return found;
        }
        let mut patches = self.patches.iter();
        let of_patch = patches.find_map(|one| one.database.stream(name));
        match of_patch {
            Some(source) => {
                let data = io::Cursor::new(source.read()?);
                Ok(installer::package::Stream::Memory(data))
            }
            None => found,
        }
    }

    fn copy_failed(&self, source: &str, error: &io::Error) -> Stop {
        match self.progress.is_cancelled() {
            true => Stop::cancelled(),
            false => failed(
                &format!("No se puede copiar lo que hay en «{source}»"),
                error,
            ),
        }
    }

    /// A file that is loose next to the package.
    fn copy_loose(&mut self, row: &Row, target: &str) -> Result {
        let components = self.package.rows("Component")?;
        let mut components = components.iter();
        let component = components.find(|other| other.text("Component") == row.text("Component_"));
        let folder = component.map_or("", |component| component.text("Directory_"));
        let folder = self.state.sources.get(folder).map_or("", String::as_str);
        let source = Path::new(folder).join(long_name(row.text("FileName")));
        let copied = File::open(&source).and_then(|mut from| {
            copy(&mut from, &mut File::create(target)?, |count| {
                step(self.progress, count)
            })
        });
        copied.map_err(|error| self.copy_failed(&source.to_string_lossy(), &error))
    }

    // --- The registry ---

    /// Opens a key to write in it and records those that were not there.
    fn make_key(&mut self, view: u32, path: &str) -> Result<registry::Key> {
        let wrong = |code: u32| {
            let error = io::Error::from_raw_os_error(code as i32);
            failed(
                &format!("No se puede escribir en el registro ({path})"),
                &error,
            )
        };
        let key = Key::parse(path).ok_or_else(|| wrong(registry::FILE_NOT_FOUND))?;
        let mut missing = Vec::new();
        let mut at = Some(key.clone());
        while let Some(path) = at.filter(|path| path.open(READ | view).is_err()) {
            at = path.split().map(|(parent, _)| parent);
            missing.push(path);
        }
        let (opened, _) = key.create(READ | WRITE | view).map_err(wrong)?;
        for path in missing.into_iter().rev() {
            self.note(Item::Key(view, path.to_string()));
        }
        Ok(opened)
    }

    fn put(&mut self, view: u32, path: &str, name: &str, kind: u32, data: &[u8]) -> Result {
        let key = self.make_key(view, path)?;
        key.set(name, kind, data).map_err(|code| {
            let error = io::Error::from_raw_os_error(code as i32);
            failed(
                &format!("No se puede escribir en el registro ({path})"),
                &error,
            )
        })?;
        self.note(Item::Value(view, path.into(), name.into()));
        Ok(())
    }

    fn put_text(&mut self, view: u32, path: &str, name: &str, text: &str) -> Result {
        self.put(view, path, name, registry::SZ, &registry::text_data(text))
    }

    fn view(&self, component: &str) -> u32 {
        self.state
            .components
            .get(component)
            .map_or(0, |found| found.view)
    }

    fn remove_registry(&mut self) -> Result {
        for row in self.package.rows("RemoveRegistry")? {
            let component = row.text("Component_");
            if !self.state.chosen(component) {
                continue;
            }
            let root = root(row.number("Root").unwrap_or(-1), self.state.machine);
            let path = format!("{root}{}", self.state.text(row.text("Key")));
            let view = self.view(component);
            let Some(key) = Key::parse(&path) else {
                continue;
            };
            let _ = match row.text("Name") {
                "-" => registry::delete(&key, view),
                name => key
                    .open(WRITE | view)
                    .and_then(|key| key.delete_value(&self.state.text(name))),
            };
        }
        Ok(())
    }

    fn write_registry(&mut self) -> Result {
        self.progress.say("Escribiendo en el registro…");
        for row in self.package.rows("Registry")? {
            let component = row.text("Component_");
            if !self.state.chosen(component) {
                continue;
            }
            let root = root(row.number("Root").unwrap_or(-1), self.state.machine);
            let path = format!("{root}{}", self.state.text(row.text("Key")));
            let (view, name) = (self.view(component), self.state.text(row.text("Name")));
            // Without a value, these names say what to do with the key.
            if row.text("Value").is_empty() && ["", "+", "-", "*"].contains(&name.as_str()) {
                if name != "-" {
                    self.make_key(view, &path)?;
                }
                if name == "-" || name == "*" {
                    self.note(Item::Tree(view, path));
                }
                continue;
            }
            let value = self.state.text(row.text("Value"));
            let (kind, data) = self.registry_data(view, &path, &name, &value);
            self.put(view, &path, &name, kind, &data)?;
        }
        Ok(())
    }

    /// The type of a value is given by how it starts.
    fn registry_data(&self, view: u32, path: &str, name: &str, value: &str) -> (u32, Vec<u8>) {
        if value.contains('\0') {
            // Several texts. With the separator before or after, they are added to any existing
            // ones.
            let old = Key::parse(path).and_then(|key| key.open(READ | view).ok()?.value(name).ok());
            let old = old.map_or(Vec::new(), |old| registry::multi_texts(&old.data));
            let texts = value.split('\0').filter(|text| !text.is_empty());
            let mut texts: Vec<String> = texts.map(String::from).collect();
            match (value.starts_with('\0'), value.ends_with('\0')) {
                (true, false) => texts = [old, texts].concat(),
                (false, true) => texts.extend(old),
                _ => {}
            }
            let data = registry::multi_data(texts.iter().map(String::as_str));
            return (registry::MULTI_SZ, data);
        }
        let Some(rest) = value.strip_prefix('#') else {
            return (registry::SZ, registry::text_data(value));
        };
        if rest.starts_with('#') {
            (registry::SZ, registry::text_data(rest))
        } else if let Some(text) = rest.strip_prefix('%') {
            (registry::EXPAND_SZ, registry::text_data(text))
        } else if let Some(digits) = rest.strip_prefix(['x', 'X']) {
            let digits: Vec<u8> = digits
                .chars()
                .filter_map(|c| c.to_digit(16))
                .map(|d| d as u8)
                .collect();
            let bytes = digits
                .rchunks(2)
                .rev()
                .map(|pair| pair.iter().fold(0, |n, d| n << 4 | d));
            (registry::BINARY, bytes.collect())
        } else {
            match rest.parse::<i64>() {
                Ok(number) => (registry::DWORD, (number as u32).to_le_bytes().into()),
                Err(_) => (registry::SZ, registry::text_data(value)),
            }
        }
    }

    fn write_environment(&mut self) -> Result {
        const SYSTEM: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
        for row in self.package.rows("Environment")? {
            if !self.state.chosen(row.text("Component_")) {
                continue;
            }
            // Before the name goes what to do with it.
            let name = row
                .text("Name")
                .trim_start_matches(['=', '+', '-', '!', '*']);
            let marks = &row.text("Name")[..row.text("Name").len() - name.len()];
            let path = if marks.contains('*') {
                SYSTEM
            } else {
                r"HKCU\Environment"
            };
            let value = self.state.text(row.text("Value"));
            let key = self.make_key(0, path)?;
            let old = key.value(name).ok();
            let old = old.map(|old| registry::until_null(&registry::units(&old.data)));
            if marks.contains('!') {
                let _ = key.delete_value(name);
                continue;
            }
            if marks.contains('+') && !marks.contains('=') && old.is_some() {
                continue;
            }
            let part = value.replace('\0', "").trim_matches(';').to_string();
            let old = old.filter(|old| !old.is_empty() && value.contains('\0'));
            let new = match old {
                Some(old)
                    if old
                        .split(';')
                        .any(|other| other.eq_ignore_ascii_case(&part)) =>
                {
                    old
                }
                Some(old) if value.starts_with('\0') => format!("{old};{part}"),
                Some(old) => format!("{part};{old}"),
                None => part.clone(),
            };
            let data = registry::text_data(&new);
            let written = key.set(name, registry::EXPAND_SZ, &data);
            written.map_err(|code| failed(name, &io::Error::from_raw_os_error(code as i32)))?;
            if marks.contains('-') {
                self.note(Item::Part(path.into(), name.into(), part));
            }
        }
        Ok(())
    }

    // --- File types and shortcuts ---

    fn write_programs(&mut self) -> Result {
        for row in self.package.rows("ProgId")? {
            // Only those of an extension that is installed; object ones are not registered.
            let name = row.text("ProgId").to_string();
            let extensions = self.package.rows("Extension")?;
            let mut extensions = extensions.iter();
            if !extensions
                .any(|e| e.text("ProgId_") == name && self.state.chosen(e.text("Component_")))
            {
                continue;
            }
            let path = format!("{}{name}", root(0, self.state.machine));
            self.put_text(0, &path, "", &self.state.text(row.text("Description")))?;
            if let Some(icon) = self.icon(row.text("Icon_"))? {
                let icon = format!("{icon},{}", row.number("IconIndex").unwrap_or(0));
                self.put_text(0, &format!(r"{path}\DefaultIcon"), "", &icon)?;
            }
        }
        Ok(())
    }

    fn write_extensions(&mut self) -> Result {
        let verbs = self.package.rows("Verb")?;
        for row in self.package.rows("Extension")? {
            let (component, program) = (row.text("Component_"), row.text("ProgId_"));
            let key_file = self
                .state
                .components
                .get(component)
                .map(|found| &found.key_file);
            let file = key_file.and_then(|key| self.state.files.get(key)).cloned();
            let Some(file) = file.filter(|_| self.state.chosen(component)) else {
                continue;
            };
            let classes = root(0, self.state.machine);
            let extension = format!("{classes}.{}", row.text("Extension"));
            if !program.is_empty() {
                self.put_text(0, &extension, "", program)?;
            }
            if !row.text("MIME_").is_empty() {
                self.put_text(0, &extension, "Content Type", row.text("MIME_"))?;
            }
            for verb in verbs
                .iter()
                .filter(|v| v.text("Extension_") == row.text("Extension"))
            {
                let path = format!(r"{classes}{program}\shell\{}", verb.text("Verb"));
                let label = self.state.text(verb.text("Command"));
                if !label.is_empty() {
                    self.put_text(0, &path, "", &label)?;
                }
                let line = format!("\"{file}\" {}", self.state.text(verb.text("Argument")));
                self.put_text(0, &format!(r"{path}\command"), "", line.trim_end())?;
            }
        }
        Ok(())
    }

    /// Extracts an icon from the package, and gives its path.
    fn icon(&mut self, name: &str) -> Result<Option<String>> {
        if name.is_empty() {
            return Ok(None);
        }
        let folder = self.journal.icon_folder();
        let path = format!(r"{folder}\{name}");
        if !Path::new(&path).exists() {
            fs::create_dir_all(&folder).map_err(|error| failed(&folder, &error))?;
            let stream = format!("Icon.{name}");
            let source = self.package.stream(&stream);
            let copied = source
                .and_then(|mut source| copy(&mut source, &mut File::create(&path)?, |_| Ok(())));
            if let Err(error) = copied {
                // It can be used without it.
                self.log.push(format!("  Icono {name}: {error}"));
                return Ok(None);
            }
        }
        Ok(Some(path))
    }

    fn create_shortcuts(&mut self) -> Result {
        self.progress.say("Creando los accesos directos…");
        for row in self.package.rows("Shortcut")? {
            let component = row.text("Component_");
            if !self.state.chosen(component) {
                continue;
            }
            // Either a path, or the name of a feature: then it is the main item of its component.
            let target = if row.text("Target").contains('[') {
                self.state.text(row.text("Target"))
            } else {
                let key = &self.state.components[component].key_file;
                self.state.files.get(key).cloned().unwrap_or_default()
            };
            let folder = self.state.get(row.text("Directory_")).to_string();
            let name = long_name(row.text("Name"));
            if target.is_empty() || folder.is_empty() {
                self.skipped.push(format!("CreateShortcuts ({name})"));
                continue;
            }
            self.make_folder(&folder)?;
            let link = Link {
                target,
                arguments: self.state.text(row.text("Arguments")),
                description: self.state.text(row.text("Description")),
                folder: self
                    .state
                    .get(row.text("WkDir"))
                    .trim_end_matches('\\')
                    .into(),
                icon: self
                    .icon(row.text("Icon_"))?
                    .map(|icon| (icon, row.number("IconIndex").unwrap_or(0))),
                show: row.number("ShowCmd").unwrap_or(1),
            };
            let path = format!("{folder}{name}.lnk");
            link::save(&link, &path).map_err(|status| {
                failed(
                    &format!("No se puede crear «{path}»"),
                    &format!("error {status:#x}"),
                )
            })?;
            self.note(Item::File(path));
        }
        Ok(())
    }

    // --- At the end ---

    /// Records it where other programs look to see what is installed.
    fn register(&mut self) -> Result {
        self.journal.save()?;
        let icon = self.state.get("ARPPRODUCTICON").to_string();
        let icon = self.icon(&icon)?;
        let mut time = [0; 8];
        // SAFETY: they are the eight numbers of `SYSTEMTIME`.
        unsafe { GetLocalTime(&mut time) };
        let [year, month, _, day, ..] = time;
        let product = self.journal.product.clone();
        let remove = format!("MsiExec.exe /X{product}");
        let get = |name: &str| self.state.get(name).to_string();
        let texts = [
            ("DisplayName", self.journal.name.clone()),
            ("DisplayVersion", self.journal.version.clone()),
            ("Publisher", get("Manufacturer")),
            ("InstallDate", format!("{year}{month:02}{day:02}")),
            ("InstallLocation", get("ARPINSTALLLOCATION")),
            ("InstallSource", get("SourceDir")),
            ("UninstallString", remove.clone()),
            ("ModifyPath", remove),
            ("DisplayIcon", icon.unwrap_or_default()),
            ("Comments", get("ARPCOMMENTS")),
            ("Contact", get("ARPCONTACT")),
            ("HelpLink", get("ARPHELPLINK")),
            ("URLInfoAbout", get("ARPURLINFOABOUT")),
            ("URLUpdateInfo", get("ARPURLUPDATEINFO")),
        ];
        let [major, minor, build] = version(&self.journal.version);
        let size = self.progress.total.load(Relaxed) >> 10;
        let numbers = [
            ("WindowsInstaller", 1),
            ("EstimatedSize", size as u32),
            ("VersionMajor", major),
            ("VersionMinor", minor),
            ("Version", major << 24 | minor << 16 | build),
            ("Language", self.journal.language.parse().unwrap_or(0)),
            ("NoModify", 1),
            ("SystemComponent", (get("ARPSYSTEMCOMPONENT") == "1") as u32),
        ];
        let path = journal::product_key(self.state.machine, &product);
        let written = Key::parse(&path)
            .ok_or(registry::FILE_NOT_FOUND)
            .and_then(|path| {
                let (key, _) = path.create(READ | WRITE)?;
                for (name, text) in texts.iter().filter(|(_, text)| !text.is_empty()) {
                    key.set(name, registry::SZ, &registry::text_data(text))?;
                }
                for (name, number) in numbers.iter().filter(|(_, number)| *number != 0) {
                    key.set(name, registry::DWORD, &number.to_le_bytes())?;
                }
                Ok(())
            });
        written.map_err(|code| failed(&path, &io::Error::from_raw_os_error(code as i32)))?;
        let date = format!("{year}{month:02}{day:02}");
        self.keep_record(&date)
    }

    /// Keeps the package, without what it installs, and what the functions of `msi.dll` say.
    fn keep_record(&mut self, date: &str) -> Result {
        let product = Product {
            code: self.journal.product.clone(),
            owner: Owner::of(self.state.machine, self.journal.own),
        };
        let wrong =
            |error: &dyn std::fmt::Display| failed("No se puede apuntar lo instalado", error);
        let by_code = |code: u32| wrong(&io::Error::from_raw_os_error(code as i32));
        let folder = self.journal.icon_folder();
        fs::create_dir_all(&folder).map_err(|error| wrong(&error))?;
        let mut kept = self.package.database.clone();
        for row in self.package.rows("Media")? {
            if let Some(name) = row.text("Cabinet").strip_prefix('#') {
                kept.streams.remove(name);
            }
        }
        kept.path = self.journal.package().into();
        kept.save().map_err(|error| wrong(&error))?;
        // The transforms may not be there the next time.
        let mut transforms = Vec::new();
        for name in crate::run::split(&self.transforms) {
            let name = name.trim_start_matches(['@', '|']).to_string();
            let beside = self
                .package
                .path
                .parent()
                .unwrap_or(Path::new(""))
                .join(&name);
            let source = match Path::new(&name).is_file() {
                true => name.clone().into(),
                false => beside,
            };
            if name.starts_with(':') {
                transforms.push(name);
                continue;
            }
            let file = source.file_name().unwrap_or_default().to_string_lossy();
            let target = format!(r"{folder}\{file}");
            if !source.to_string_lossy().eq_ignore_ascii_case(&target) {
                fs::copy(&source, &target).map_err(|error| wrong(&error))?;
            }
            transforms.push(target);
        }
        let get = |name: &str| self.state.get(name).to_string();
        let either = |name: &str, other: String| match self.state.get(name) {
            "" => other,
            value => value.into(),
        };
        let codes = self.package.database.summary.text(summary::id::REVISION);
        let package_code = codes.get(..38).unwrap_or(codes).to_uppercase();
        let path = self.package.path.clone();
        let package_name = path.file_name().unwrap_or_default().to_string_lossy();
        let folders = self.state.set_folders().into_iter();
        let folders: Vec<String> = folders.map(|(a, b)| format!("{a}={b}")).collect();
        let facts = [
            ("LocalPackage", self.journal.package()),
            ("PackageCode", package_code),
            ("PackageName", package_name.to_string()),
            ("InstallSource", get("SourceDir")),
            ("InstallDate", date.to_string()),
            ("InstallLocation", get("ARPINSTALLLOCATION")),
            ("RegOwner", either("USERNAME", get("LogonUser"))),
            ("RegCompany", get("COMPANYNAME")),
            ("ProductID", either("ProductID", get("PIDKEY"))),
            ("ProductIcon", get("ARPPRODUCTICON")),
            ("HelpTelephone", get("ARPHELPTELEPHONE")),
            ("InstanceType", "0".to_string()),
            ("AuthorizedLUAApp", "0".to_string()),
            ("Transforms", transforms.join(";")),
            ("Folders", folders.join("\t")),
        ];
        let facts = facts.each_ref().map(|(name, text)| (*name, text.as_str()));
        let source = get("SourceDir");
        let saved = product.save(&mut self.package, &self.state, &facts);
        saved.map_err(by_code)?;
        let sources = product.sources();
        let note = sources
            .set_package_name(&package_name)
            .and_then(|()| sources.set_last(Place::Network, &source));
        note.map_err(by_code)?;
        for row in self.package.rows("Media")? {
            let number = row.number("DiskId").unwrap_or(0) as u32;
            let (label, prompt) = (row.text("VolumeLabel"), row.text("DiskPrompt"));
            let added = sources.add_disk(number, label, prompt);
            added.map_err(by_code)?;
        }
        for old in product.patches() {
            product.drop_patch(&old.code);
        }
        for patch in &self.patches {
            let target = format!(r"{folder}\{}.msp", patch.code);
            if !patch.path.eq_ignore_ascii_case(&target) {
                fs::copy(&patch.path, &target).map_err(|error| wrong(&error))?;
            }
            let mut facts = patch.facts();
            facts.extend([("LocalPackage", target), ("InstallDate", date.to_string())]);
            let facts: Vec<(&str, &str)> = facts.iter().map(|(a, b)| (*a, b.as_str())).collect();
            product.add_patch(&patch.code, &facts).map_err(by_code)?;
        }
        Ok(())
    }
}

/// What a DLL of the package says goes to whoever listens or, if nobody does, to a window.
fn answer(kind: u32, record: &Record, shows: bool, title: &str) -> i32 {
    let answer = ui::say(kind, record);
    let is_shown = matches!(
        kind & message::KIND,
        message::FATAL | message::ERROR | message::WARNING | message::USER
    );
    match answer == 0 && shows && is_shown {
        true => ui::show(kind, &crate::records::format(record, None), title),
        false => answer,
    }
}

/// What can happen to a program of a package.
enum Problem {
    /// Such as those for 32 bits.
    NotStarted(String),
    Failed(String),
}

fn run_program(line: &str, folder: &str, waits: bool) -> std::result::Result<Next, Problem> {
    let parts = split_program(line);
    let parts = parts.ok_or_else(|| Problem::NotStarted("no dice qué programa ejecutar".into()));
    let (program, arguments) = parts?;
    let mut command = Command::new(existing(program));
    command.raw_arg(arguments);
    if Path::new(folder).is_dir() {
        command.current_dir(folder);
    }
    let result = command.spawn().and_then(|mut child| match waits {
        true => child.wait().map(|status| status.success()),
        false => Ok(true),
    });
    match result {
        Ok(true) => Ok(Next::Go),
        Ok(false) => Err(Problem::Failed("ha terminado con un error".into())),
        Err(error) => Err(Problem::NotStarted(error.to_string())),
    }
}

/// The first ones of a list of files that cannot be deleted.
pub fn in_use(files: &[String]) -> String {
    const SHOWN: usize = 3;
    let list = files[..files.len().min(SHOWN)].join("\n");
    format!("algún programa los está usando:\n{list}")
}

/// The packages for 64 bits also look for things in the folder of Windows for 32, which windrost may not
/// have: there is the same in the other one.
pub fn existing(path: &str) -> String {
    const FOLDER: &str = r"C:\Windows\SysWOW64";
    match path.get(..FOLDER.len()) {
        Some(start) if start.eq_ignore_ascii_case(FOLDER) && !Path::new(path).exists() => {
            format!(r"C:\Windows\System32{}", &path[FOLDER.len()..])
        }
        _ => path.into(),
    }
}

/// The version of a file. Those of windrost do not say it: they have that of the system.
fn version_of(path: &Path) -> Option<[u32; 4]> {
    let path = path.to_str()?;
    if let Some((text, _)) = crate::files::version(path) {
        return Some(whole_version(&text));
    }
    let (major, minor, build) = ordenes::processes::version();
    in_system(path).map(|_| [major, minor, build, 0])
}

/// The name of what is in the folder of the system.
fn in_system(path: &str) -> Option<&str> {
    const FOLDER: &str = r"C:\Windows\System32\";
    let start = path.get(..FOLDER.len())?;
    start
        .eq_ignore_ascii_case(FOLDER)
        .then(|| &path[FOLDER.len()..])
}

/// Whether windrost has that library inside another one, as `advapi32.dll`, which has no file.
fn is_inside_another(path: &Path) -> bool {
    const SEARCH_SYSTEM: u32 = 0x800;
    let Some(name) = path.to_str().and_then(in_system) else {
        return false;
    };
    if !name.to_lowercase().ends_with(".dll") || name.contains(['\\', '/']) {
        return false;
    }
    // SAFETY: the name ends in a null. Only those of windrost are in that folder, and it is freed.
    unsafe {
        let module = LoadLibraryExW(wide(name).as_ptr(), 0, SEARCH_SYSTEM);
        module != 0 && FreeLibrary(module) != 0
    }
}

fn whole_version(text: &str) -> [u32; 4] {
    let mut parts = text.split('.').map(|part| part.trim().parse().unwrap_or(0));
    [0; 4].map(|_| parts.next().unwrap_or(0))
}

/// What a file that is looked for has to be.
struct Wanted {
    name: String,
    minimum: String,
    maximum: String,
}

impl Wanted {
    fn is(&self, path: &Path) -> bool {
        if !path.is_file() && !is_inside_another(path) {
            return false;
        }
        if self.minimum.is_empty() && self.maximum.is_empty() {
            return true;
        }
        let Some(own) = version_of(path) else {
            return false;
        };
        (self.minimum.is_empty() || own >= whole_version(&self.minimum))
            && (self.maximum.is_empty() || own <= whole_version(&self.maximum))
    }
}

pub fn split_program(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (program, rest) = match line.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?,
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    (!program.is_empty()).then_some((program, rest.trim_start()))
}

fn find_file(folder: &Path, file: &Wanted, depth: i32) -> Option<std::path::PathBuf> {
    let path = folder.join(&file.name);
    if file.is(&path) {
        return Some(path);
    }
    if depth <= 0 {
        return None;
    }
    let entries = fs::read_dir(folder).ok()?.flatten();
    let mut folders = entries
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    folders.find_map(|path| find_file(&path, file, depth - 1))
}

/// Extracts from a `.cab` the requested files, and says how many it has found.
fn extract(
    source: impl Read + Seek,
    files: HashMap<String, String>,
    progress: &Progress,
) -> io::Result<usize> {
    let mut found = 0;
    Cabinet::open(source)?.extract(
        |entry| {
            let Some(path) = files.get(&entry.name) else {
                return Ok(None);
            };
            found += 1;
            let file = File::create(path);
            // Each block of the package is 32 KB: many are written at a time.
            file.map(|file| Some(io::BufWriter::with_capacity(1 << 20, file)))
                .map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))
        },
        |count| step(progress, count),
    )?;
    Ok(found)
}
