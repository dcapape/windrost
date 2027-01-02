//! What each step of the installation does. The order is given by the package, in its
//! `InstallExecuteSequence` table.

use crate::cab::Cabinet;
use crate::journal::{self, Item, Journal};
use crate::link::{self, Link};
use crate::package::{Package, Row, long_name};
use crate::state::State;
use crate::window::Progress;
use crate::{CANCELLED, FAILED, Result, Stop};
use ordenes::registry::{self, Path as Key, READ, WRITE, wide};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDiskFreeSpaceExW(folder: *const u16, own: *mut u64, all: *mut u64, free: *mut u64)
    -> i32;
    fn GetLocalTime(time: *mut [u16; 8]);
}

pub struct Install<'a> {
    pub package: &'a mut Package,
    pub state: State,
    pub journal: Journal,
    pub progress: &'a Progress,
    /// The steps of the package that are not supported.
    pub skipped: Vec<String>,
    pub log: Vec<String>,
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

fn free_space(folder: &str) -> Option<u64> {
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
    match progress.is_cancelled() {
        true => Err(io::Error::from(io::ErrorKind::Interrupted)),
        false => Ok(()),
    }
}

impl Install<'_> {
    pub fn run(&mut self) -> Result {
        let mut steps = Vec::new();
        for row in self.package.rows("InstallExecuteSequence")? {
            let sequence = row.number("Sequence").unwrap_or(0);
            // The negative ones are for when it ends, and zero, for never.
            if sequence > 0 {
                let (name, condition) = (row.text("Action"), row.text("Condition"));
                steps.push((sequence, name.to_string(), condition.to_string()));
            }
        }
        if steps.is_empty() {
            return Err(Stop::damaged("InstallExecuteSequence"));
        }
        steps.sort_by_key(|(sequence, ..)| *sequence);
        let mut custom = HashMap::new();
        for row in self.package.rows("CustomAction")? {
            custom.insert(row.text("Action").to_string(), row);
        }
        for (_, name, condition) in steps {
            if self.progress.is_cancelled() {
                return Err(Stop::cancelled());
            }
            if !self.state.is(&condition) {
                self.log
                    .push(format!("Se salta {name}: no se cumple «{condition}»"));
                continue;
            }
            self.log.push(format!("Paso {name}"));
            match custom.get(&name) {
                Some(action) => self.custom(&name, action)?,
                None => self.standard(&name)?,
            }
        }
        self.register()
    }

    fn standard(&mut self, name: &str) -> Result {
        match name {
            "AppSearch" => self.search(),
            "LaunchConditions" => self.check_conditions(),
            "FindRelatedProducts" => self.find_related(false),
            "RemoveExistingProducts" => self.find_related(true),
            "CostFinalize" => self.state.resolve(self.package),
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

    fn custom(&mut self, name: &str, action: &Row) -> Result {
        const CONTINUE: i32 = 0x40;
        const ASYNCHRONOUS: i32 = 0x80;
        const ROLLBACK: i32 = 0x100;
        let kind = action.number("Type").unwrap_or(0);
        if kind & ROLLBACK != 0 {
            // They are for undoing, and here undoing is done another way.
            return Ok(());
        }
        let (source, target) = (action.text("Source"), action.text("Target"));
        let value = self.state.text(target);
        let program = match kind & 0x3F {
            51 => {
                self.log.push(format!("  {source} = {value}"));
                let is_folder = self.state.sources.contains_key(source);
                if is_folder && !value.is_empty() {
                    return self.state.move_folder(self.package, source, &value);
                }
                self.state.properties.insert(source.into(), value);
                return Ok(());
            }
            35 => return self.state.move_folder(self.package, source, &value),
            19 => {
                return Err(Stop {
                    code: FAILED,
                    text: value,
                });
            }
            // A program that is already on disk: a file, in a folder or the one given by a
            // property.
            18 => Some(self.state.files.get(source).cloned().unwrap_or_default()),
            34 => None,
            50 => Some(self.state.get(source).to_string()),
            _ => {
                self.skipped.push(name.into());
                return Ok(());
            }
        };
        let line = match program {
            Some(program) => format!("\"{program}\" {value}"),
            None => value,
        };
        let Some((program, arguments)) = split_program(&line) else {
            return Err(failed(name, &"no dice qué programa ejecutar"));
        };
        let mut command = Command::new(program);
        command.raw_arg(arguments);
        if kind & 0x3F == 34 && Path::new(self.state.get(source)).is_dir() {
            command.current_dir(self.state.get(source));
        }
        let result = command
            .spawn()
            .and_then(|mut child| match kind & ASYNCHRONOUS != 0 {
                true => Ok(true),
                false => child.wait().map(|status| status.success()),
            });
        let problem = match result {
            Ok(true) => return Ok(()),
            Ok(false) => "ha terminado con un error".to_string(),
            Err(error) => error.to_string(),
        };
        self.log.push(format!("  {line}: {problem}"));
        match kind & CONTINUE != 0 {
            true => Ok(()),
            false => Err(failed(name, &problem)),
        }
    }

    // --- Before touching anything ---

    /// Looks in the registry and on disk for whatever was there before.
    fn search(&mut self) -> Result {
        let mut signatures = HashMap::new();
        for row in self.package.rows("Signature")? {
            signatures.insert(
                row.text("Signature").to_string(),
                row.text("FileName").to_string(),
            );
        }
        let registry = self.package.rows("RegLocator")?;
        let folders = self.package.rows("DrLocator")?;
        for row in self.package.rows("AppSearch")? {
            let (property, signature) = (row.text("Property"), row.text("Signature_"));
            let of_it = |row: &&Row| row.text("Signature_") == signature;
            let name = signatures.get(signature).map(|name| long_name(name));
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

    fn find_key(&self, row: &Row, file: Option<&str>) -> Option<String> {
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
                        let path = folder.join(file);
                        path.is_file().then(|| path.to_string_lossy().into_owned())
                    }
                    None => folder.is_dir().then(|| format!(r"{}\", folder.display())),
                }
            }
        }
    }

    fn find_folder(&self, row: &Row, file: Option<&str>, registry: &[Row]) -> Option<String> {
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
        let products = Journal::all();
        for row in self.package.rows("Upgrade")? {
            let attributes = row.number("Attributes").unwrap_or(0);
            let has = |flag: i32| attributes & flag != 0;
            let (minimum, maximum) = (row.text("VersionMin"), row.text("VersionMax"));
            let languages = row.text("Language");
            let mut found = Vec::new();
            for product in &products {
                let own = version(&product.version);
                let above = minimum.is_empty()
                    || own > version(minimum)
                    || has(MINIMUM_INCLUDED) && own == version(minimum);
                let below = maximum.is_empty()
                    || own < version(maximum)
                    || has(MAXIMUM_INCLUDED) && own == version(maximum);
                let listed = languages.split(',').any(|other| other == product.language);
                if product.family.eq_ignore_ascii_case(row.text("UpgradeCode"))
                    && product.product != self.journal.product
                    && product.machine == self.state.machine
                    && product.own == self.journal.own
                    && above
                    && below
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
                    let left = product.remove();
                    if !left.is_empty() {
                        return Err(failed(
                            "No se puede quitar la versión anterior",
                            &in_use(&left),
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
            } else if !remove && !found.is_empty() {
                let codes: Vec<_> = found.iter().map(|found| found.product.as_str()).collect();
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
            self.journal
                .add(Item::Folder(folder.to_string_lossy().into_owned()));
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
                        self.journal.add(Item::Files(folder, pattern.into()));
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
        let mut cabinets: HashMap<String, HashMap<String, String>> = HashMap::new();
        for row in self.chosen_files()? {
            let key = row.text("File").to_string();
            let path = self.state.files[&key].clone();
            if path.to_lowercase().starts_with(SYSTEM) && Path::new(&path).exists() {
                self.log
                    .push(format!("  Se queda {path}, que es de windrost"));
                continue;
            }
            let folder = &path[..path.rfind('\\').map_or(0, |at| at + 1)];
            self.make_folder(folder)?;
            self.journal.add(Item::File(path.clone()));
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
                    let source = self.package.stream(stream);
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
            self.journal.add(Item::Key(view, path.to_string()));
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
        self.journal
            .add(Item::Value(view, path.into(), name.into()));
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
                    self.journal.add(Item::Tree(view, path));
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
                self.journal.add(Item::Part(path.into(), name.into(), part));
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
            self.journal.add(Item::File(path));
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
            ("UpgradeCode", self.journal.family.clone()),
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
        written.map_err(|code| failed(&path, &io::Error::from_raw_os_error(code as i32)))
    }
}

/// The first ones of a list of files that cannot be deleted.
pub fn in_use(files: &[String]) -> String {
    const SHOWN: usize = 3;
    let list = files[..files.len().min(SHOWN)].join("\n");
    format!("algún programa los está usando:\n{list}")
}

fn split_program(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let (program, rest) = match line.strip_prefix('"') {
        Some(rest) => rest.split_once('"')?,
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    (!program.is_empty()).then_some((program, rest.trim_start()))
}

fn find_file(folder: &Path, name: &str, depth: i32) -> Option<std::path::PathBuf> {
    let path = folder.join(name);
    if path.is_file() {
        return Some(path);
    }
    if depth <= 0 {
        return None;
    }
    let entries = fs::read_dir(folder).ok()?.flatten();
    let mut folders = entries
        .map(|entry| entry.path())
        .filter(|path| path.is_dir());
    folders.find_map(|path| find_file(&path, name, depth - 1))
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

impl Stop {
    pub fn cancelled() -> Self {
        Self {
            code: CANCELLED,
            text: "Se ha cancelado la instalación.".into(),
        }
    }
}
