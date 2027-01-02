//! Installing, changing and removing: what `msiexec.exe` does, and the functions of this library.
//!
//! It does the common steps by itself: files, registry, shortcuts, services, variables and file
//! types, and runs the DLLs and the programs of the packages. The windows of each package are not
//! shown: there is a question, the progress and the result. Actions that are scripts are not run, nor
//! the DLLs for another processor; it says which ones they were.

mod cab;
mod elevation;
pub mod install;
pub mod journal;
mod link;
mod service;
mod window;

use crate::record::{Owner, Product};
use crate::ui::{self, message};
use crate::{error, patches, run, session};
use install::{Install, in_use};
pub use install::{existing, split_program};
use installer::database::Cell;
use installer::package::Package;
use installer::state::State;
use installer::view::Record;
use installer::{Answer, Result, Stop};
use journal::Journal;
use ordenes::elevation::is_elevated;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{env, fs};
use window::{Icon, Progress};

const FAILED: u32 = error::INSTALL_FAILURE;

const TITLE: &str = "Instalador de programas";
const USAGE: &str = "msiexec\tenseña lo instalado, para quitarlo\n\
    msiexec /i paquete.msi [opciones] [PROPIEDAD=valor…]\n\
    msiexec /x {código del producto} o paquete.msi [opciones]\n\
    msiexec /p parche.msp [opciones]\n\n\
    /qn, /quiet\tno enseña nada\n\
    /qb, /passive\tsolo enseña el progreso\n\
    /l*v archivo\tapunta lo que va haciendo\n\n\
    Por ejemplo: msiexec /i app.msi /qn INSTALLFOLDER=C:\\App";

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Remove,
}

#[derive(Clone, Copy, PartialEq)]
enum Windows {
    None,
    /// The progress and the errors.
    Basic,
    All,
}

type Properties = Vec<(String, String)>;

pub struct Order {
    pub mode: Mode,
    /// The package or the product code. Nothing for a patch for whatever it is for.
    what: String,
    windows: Windows,
    /// And whether after what it had.
    log: Option<(String, bool)>,
    properties: Properties,
    /// It comes from the one that did not have the rights, where the user has already said yes.
    is_confirmed: bool,
}

impl Order {
    /// That of a program, with the windows and the log that it has chosen.
    pub fn install(what: &str, properties: Properties) -> Self {
        use ui::level::{FULL, NONE};
        Self {
            mode: Mode::Install,
            what: what.into(),
            windows: match ui::current_level() {
                NONE => Windows::None,
                FULL => Windows::All,
                _ => Windows::Basic,
            },
            log: ui::current_log(),
            properties,
            is_confirmed: false,
        }
    }

    /// `UILevel`.
    fn level(&self) -> &'static str {
        match self.windows {
            Windows::None => "2",
            Windows::Basic => "3",
            Windows::All => "5",
        }
    }

    /// Empty if it is not given.
    fn get(&self, name: &str) -> &str {
        let mut all = self.properties.iter().rev();
        all.find(|(other, _)| other == name)
            .map_or("", |(_, value)| value)
    }

    fn is_code(&self) -> bool {
        self.what.starts_with('{')
    }
}

/// `NAME=value` and `NAME="a value"`, separated by spaces, as in `MsiInstallProduct`. Inside the
/// quotes, two are one.
pub fn properties_from(line: &str) -> Answer<Properties> {
    let wrong = error::INVALID_COMMAND_LINE;
    let (mut properties, mut rest) = (Vec::new(), line.trim_start());
    while !rest.is_empty() {
        let (name, after) = rest.split_once('=').ok_or(wrong)?;
        let name = name.trim_end();
        let is_name = |c: char| c.is_ascii_alphanumeric() || "_.".contains(c);
        if name.is_empty() || !name.chars().all(is_name) {
            return Err(wrong);
        }
        let (mut value, mut is_quoted, mut end) = (String::new(), false, after.len());
        let mut letters = after.char_indices().peekable();
        while let Some((at, letter)) = letters.next() {
            match letter {
                '"' if is_quoted && letters.next_if(|(_, next)| *next == '"').is_some() => {
                    value.push('"');
                }
                '"' => is_quoted = !is_quoted,
                ' ' | '\t' if !is_quoted => {
                    end = at;
                    break;
                }
                letter => value.push(letter),
            }
        }
        if is_quoted {
            return Err(wrong);
        }
        properties.push((name.into(), value));
        rest = after[end..].trim_start();
    }
    Ok(properties)
}

fn parse(arguments: impl IntoIterator<Item = String>) -> Option<Order> {
    let mut arguments = arguments.into_iter();
    let (mut target, mut windows, mut log) = (None, Windows::All, None);
    let (mut properties, mut is_confirmed) = (Vec::new(), false);
    let mut removed = None;
    while let Some(argument) = arguments.next() {
        let Some(option) = argument.strip_prefix(['/', '-']) else {
            let (name, value) = argument.split_once('=')?;
            let value = value.strip_prefix('"').unwrap_or(value);
            let value = value.strip_suffix('"').unwrap_or(value);
            properties.push((name.into(), value.into()));
            continue;
        };
        let lower = option.to_ascii_lowercase();
        match lower.as_str() {
            "quiet" | "qn" | "qn+" | "q" => windows = Windows::None,
            "passive" | "qr" => windows = Windows::Basic,
            "norestart" | "promptrestart" | "forcerestart" => {}
            elevation::CONFIRMED => is_confirmed = true,
            "package" => target = Some((Mode::Install, arguments.next()?)),
            "uninstall" => removed = Some(arguments.next()?),
            "update" | "p" => {
                properties.push(("PATCH".into(), arguments.next()?));
            }
            "log" => log = Some((arguments.next()?, false)),
            _ if lower.starts_with("qb") => windows = Windows::Basic,
            _ if lower.starts_with("qf") => windows = Windows::All,
            _ if lower.starts_with('l') => log = Some((arguments.next()?, lower.contains('+'))),
            _ if lower.starts_with(['i', 'x', 'f']) => {
                let mode = if lower.starts_with('x') {
                    Mode::Remove
                } else {
                    Mode::Install
                };
                // The product may be attached, as in `/X{…}`. In `/f` there are letters.
                let rest = option[1..].trim_start_matches(|c: char| {
                    lower.starts_with('f') && c.is_ascii_alphabetic()
                });
                let what = match rest {
                    "" => arguments.next()?,
                    rest => rest.trim_matches('"').into(),
                };
                target = Some((mode, what));
            }
            _ => return None,
        }
    }
    // `/uninstall` is for a product or, if it says which one, for its patches.
    match (removed, &target) {
        (Some(patches), Some(_)) => properties.push(("MSIPATCHREMOVE".into(), patches)),
        (Some(what), None) => target = Some((Mode::Remove, what)),
        (None, _) => {}
    }
    let has_patch = properties.iter().any(|(name, _)| name == "PATCH");
    let (mode, what) = target.or(has_patch.then(|| (Mode::Install, String::new())))?;
    Some(Order {
        mode,
        what,
        windows,
        log,
        properties,
        is_confirmed,
    })
}

/// What has been done.
struct Done {
    text: String,
    /// What else is worth knowing.
    note: String,
    needs_reboot: bool,
}

/// How it has ended.
enum End {
    Done(Done),
    /// Another `msiexec`, with more rights, has done it and has said how it went.
    Elsewhere(u32),
}

fn unknown() -> Stop {
    Stop {
        code: error::UNKNOWN_PRODUCT,
        text: "Ese programa no está instalado.".into(),
    }
}

/// A package as it has to be installed: with its transforms and its patches.
struct Prepared {
    package: Package,
    patches: Vec<patches::Applied>,
    transforms: String,
}

fn open(order: &Order) -> Result<Prepared> {
    let path = match order.is_code() {
        false => order.what.clone(),
        true => {
            let product = Product::find(&order.what).ok_or_else(unknown)?;
            product.sources().find_package().ok_or_else(|| Stop {
                code: error::SOURCE_ABSENT,
                text: format!(
                    "Para esto hace falta su paquete, que ya no está donde estaba: {}",
                    product.get("InstallSource")
                ),
            })?
        }
    };
    let mut package = Package::open(Path::new(&path))?;
    let mut transforms = order.get("TRANSFORMS").to_string();
    if transforms.is_empty()
        && let Some(product) = Product::find(package.property("ProductCode"))
    {
        transforms = product.get("Transforms");
    }
    for name in run::split(&transforms) {
        package.transform(name.trim_start_matches(['@', '|']))?;
    }
    let (new, removed) = (order.get("PATCH"), order.get("MSIPATCHREMOVE"));
    let patches = patches::apply_all(&mut package, new, removed)?;
    Ok(Prepared {
        package,
        patches,
        transforms,
    })
}

/// The state of a package, with the folders that were chosen if it was already installed.
fn state_of(package: &mut Package, order: &Order) -> Result<State> {
    let mut given = Vec::new();
    if let Some(product) = Product::find(package.property("ProductCode")) {
        given = kept_folders(&product);
    }
    given.extend(order.properties.iter().cloned());
    let mut state = State::new(package, &given, order.level())?;
    session::compare(package, &mut state).map_err(|code| Stop {
        code,
        text: "No se puede saber qué hay instalado.".into(),
    })?;
    Ok(state)
}

fn kept_folders(product: &Product) -> Properties {
    let kept = product.folders();
    let pairs = kept.split('\t').filter_map(|one| one.split_once('='));
    pairs.map(|(a, b)| (a.into(), b.into())).collect()
}

fn install(order: &Order, log: &mut Vec<String>, progress: &Progress) -> Result<Done> {
    let Prepared {
        mut package,
        patches,
        transforms,
    } = open(order)?;
    if package.processor().starts_with("Arm") {
        return Err(Stop {
            code: error::PLATFORM_UNSUPPORTED,
            text: "Este paquete es para otro tipo de procesador (ARM).".into(),
        });
    }
    let state = state_of(&mut package, order)?;
    let product = state.get("ProductCode").to_uppercase();
    if product.is_empty() || !package.has("InstallExecuteSequence") {
        return Err(Stop::damaged("Property"));
    }
    let old = Journal::load(&product);
    let journal = Journal {
        product,
        name: state.get("ProductName").into(),
        version: state.get("ProductVersion").into(),
        family: state.get("UpgradeCode").into(),
        language: state.get("ProductLanguage").into(),
        machine: state.machine,
        own: !is_elevated(),
        // If it was already there, it is installed over it, and what was there before is also its
        // own.
        items: old.as_ref().map_or(Vec::new(), |old| old.items.clone()),
    };
    let old_items = journal.items.clone();
    let shows = order.windows != Windows::None;
    let mut install = Install::new(package, state, journal, progress, shows);
    install.old = old_items;
    install.patches = patches;
    install.transforms = transforms;
    install.removes_patches = !order.get("MSIPATCHREMOVE").is_empty();
    let result = install.run();
    if result.is_err() {
        progress.say("Deshaciendo lo que se había hecho…");
        install.roll_back();
        if old.is_none() {
            install.journal.remove();
        } else {
            // What already worked is not removed for having failed to install over it, but it has
            // to be known what else there is. What matters to report is the first failure.
            let _ = install.journal.save();
        }
    }
    log.append(&mut install.log);
    result?;
    let name = &install.journal.name;
    log.extend(
        install
            .skipped
            .iter()
            .map(|step| format!("No se sabe hacer {step}")),
    );
    Ok(Done {
        text: format!("{name} ya está instalado."),
        note: skipped_note(&install.skipped),
        needs_reboot: install.needs_reboot,
    })
}

fn skipped_note(skipped: &[String]) -> String {
    match skipped {
        [] => String::new(),
        steps => format!(
            "Este instalador tenía pasos que windrost no sabe hacer, y puede que algo no \
             funcione: {}.",
            steps.join(", ")
        ),
    }
}

/// What is left after removing something.
pub struct Removed {
    /// The files that could not be deleted.
    pub left: Vec<String>,
    /// The actions of the package that have not gone well.
    pub problems: Vec<String>,
    pub log: Vec<String>,
    needs_reboot: bool,
}

/// Removes a product, with what its package does when it is removed. That something of that goes
/// wrong does not prevent the rest from being removed.
pub fn remove(journal: &Journal, given: &Properties, progress: &Progress, shows: bool) -> Removed {
    progress.say("Quitando los archivos…");
    let mut removed = Removed {
        left: Vec::new(),
        problems: Vec::new(),
        log: Vec::new(),
        needs_reboot: false,
    };
    let owner = Owner::of(journal.machine, journal.own);
    let product = owner.product(&journal.product);
    let prepare = |product: Product| {
        let mut package = Package::open(Path::new(&journal.package())).ok()?;
        let mut all = kept_folders(&product);
        all.extend(given.iter().cloned());
        all.push(("REMOVE".into(), "ALL".into()));
        let mut state = State::new(&mut package, &all, if shows { "3" } else { "2" }).ok()?;
        session::compare(&mut package, &mut state).ok()?;
        Some((package, state))
    };
    match product.and_then(prepare) {
        Some((package, state)) => {
            let mut install = Install::new(package, state, journal.clone(), progress, shows);
            removed.left = install.run_removal();
            removed.problems = install.skipped;
            removed.log = install.log;
            removed.needs_reboot = install.needs_reboot;
        }
        // From before the packages were kept.
        None => removed.left = journal.undo(),
    }
    journal.forget();
    removed
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1 << 20))
}

/// Asks before installing. `None` if it is abandoned.
fn confirm(package: &mut Package, installed: bool) -> Result<Option<Mode>> {
    let mut size = 0;
    for row in package.rows("File")? {
        size += row.number("FileSize").unwrap_or(0).max(0) as u64;
    }
    let (name, version) = (
        package.property("ProductName").to_string(),
        package.property("ProductVersion").to_string(),
    );
    let content = format!(
        "Versión {version}\nDe {}\nOcupa {}",
        package.property("Manufacturer"),
        megabytes(size)
    );
    let title = format!("{name} - {TITLE}");
    Ok(match installed {
        true => {
            let question = format!("{name} ya está instalado");
            let buttons = ["Volver a instalar", "Quitar", "Cancelar"];
            match window::ask(&title, &question, &content, &buttons) {
                Some(0) => Some(Mode::Install),
                Some(_) => Some(Mode::Remove),
                None => None,
            }
        }
        false => {
            let question = format!("¿Quieres instalar {name}?");
            let answer = window::ask(&title, &question, &content, &["Instalar", "Cancelar"]);
            answer.map(|_| Mode::Install)
        }
    })
}

fn with_progress(
    order: &Order,
    title: &str,
    instruction: &str,
    work: impl FnOnce(&Progress) -> Result<Done> + Send,
) -> Result<Done> {
    match order.windows {
        Windows::None => work(&Progress::default()),
        _ => window::run(title, instruction, work),
    }
}

/// Only one thing is installed at a time, in the whole computer.
struct Turn(usize);

static IS_RUNNING: AtomicBool = AtomicBool::new(false);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(security: usize, owned: i32, name: *const u16) -> usize;
    fn WaitForSingleObject(handle: usize, time: u32) -> u32;
    fn ReleaseMutex(handle: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
}

impl Turn {
    fn take() -> Result<Self> {
        const ABANDONED: u32 = 0x80;
        let busy = || Stop {
            code: error::ALREADY_RUNNING,
            text: "Ya se está instalando otra cosa. Inténtalo cuando acabe.".into(),
        };
        // The mutex would let in again whoever has it.
        if IS_RUNNING.swap(true, Ordering::AcqRel) {
            return Err(busy());
        }
        // It is the name that other installers look at on Windows.
        let name = ordenes::registry::wide(r"Global\_MSIExecute");
        // SAFETY: the name ends in a null.
        let mutex = unsafe { CreateMutexW(0, 0, name.as_ptr()) };
        // SAFETY: it has just been created.
        let is_ours =
            mutex != 0 && matches!(unsafe { WaitForSingleObject(mutex, 0) }, 0 | ABANDONED);
        if !is_ours {
            if mutex != 0 {
                // SAFETY: the same.
                unsafe { CloseHandle(mutex) };
            }
            IS_RUNNING.store(false, Ordering::Release);
            return Err(busy());
        }
        Ok(Self(mutex))
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: this thread has it.
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
        IS_RUNNING.store(false, Ordering::Release);
    }
}

fn carry_out(order: &Order, log: &mut Vec<String>) -> Result<End> {
    let mut mode = order.mode;
    if order.get("REMOVE") == "ALL" {
        mode = Mode::Remove;
    }
    let mut prepared = match (mode, order.is_code()) {
        (Mode::Remove, true) => None,
        _ => Some(open(order)?),
    };
    let code = match &prepared {
        Some(prepared) => prepared.package.property("ProductCode").to_string(),
        None => order.what.clone(),
    };
    let journal = Journal::load(&code);
    // Whoever says what to change has already decided it.
    let changes = ["ADDLOCAL", "REMOVE", "REINSTALL", "MSIPATCHREMOVE"];
    let is_decided = changes.iter().any(|name| !order.get(name).is_empty());
    // The one that asks for the rights of an administrator has already asked this.
    let asks = order.windows == Windows::All && !order.is_confirmed;
    if let (Some(prepared), Mode::Install, true) = (&mut prepared, mode, asks) {
        let is_there = journal.is_some();
        if is_there && !order.get("PATCH").is_empty() {
            let name = prepared.package.property("ProductName");
            let question = format!("¿Quieres actualizar {name}?");
            let title = format!("{name} - {TITLE}");
            window::ask(&title, &question, "", &["Actualizar", "Cancelar"])
                .ok_or_else(Stop::cancelled)?;
        } else if !(is_there && is_decided) {
            let answer = confirm(&mut prepared.package, is_there)?;
            mode = answer.ok_or_else(Stop::cancelled)?;
        }
    } else if let (Some(journal), Mode::Remove, true) = (&journal, mode, asks) {
        let question = format!("¿Quieres quitar {}?", journal.name);
        let content = format!("Versión {}", journal.version);
        let title = format!("{} - {TITLE}", journal.name);
        window::ask(&title, &question, &content, &["Quitar", "Cancelar"])
            .ok_or_else(Stop::cancelled)?;
    }
    let is_own = match (mode, &mut prepared) {
        (Mode::Install, Some(prepared)) => {
            state_of(&mut prepared.package, order)?.own
                && journal.as_ref().is_none_or(|journal| journal.own)
        }
        _ => journal.as_ref().is_none_or(|journal| journal.own),
    };
    if !is_own && !is_elevated() {
        drop(prepared);
        // That one says how it went.
        let product = code.to_uppercase();
        let code = elevation::run(order, mode)?;
        if code == error::SUCCESS || code == error::REBOOT_REQUIRED {
            run::note_change(&product, journal.is_some(), mode);
        }
        return Ok(End::Elsewhere(code));
    }
    let _turn = Turn::take()?;
    let done = match mode {
        Mode::Remove => {
            let journal = journal.as_ref().ok_or_else(unknown)?;
            let instruction = format!("Quitando {}", journal.name);
            with_progress(order, TITLE, &instruction, |progress| {
                let shows = order.windows != Windows::None;
                let mut removed = remove(journal, &order.properties, progress, shows);
                log.append(&mut removed.log);
                let mut notes = Vec::new();
                if !removed.left.is_empty() {
                    notes.push(format!(
                        "Han quedado archivos porque {}",
                        in_use(&removed.left)
                    ));
                }
                if !removed.problems.is_empty() {
                    let problems = removed.problems.join(", ");
                    notes.push(format!("Estos pasos no han ido bien: {problems}."));
                }
                Ok(Done {
                    text: format!("{} ya no está.", journal.name),
                    note: notes.join("\n"),
                    needs_reboot: removed.needs_reboot,
                })
            })
        }
        Mode::Install => {
            let name = match &prepared {
                Some(prepared) => prepared.package.property("ProductName").to_string(),
                None => String::new(),
            };
            let instruction = format!("Instalando {name}");
            // The one that does the work opens it again, as nobody has looked at it.
            drop(prepared);
            with_progress(order, TITLE, &instruction, |progress| {
                install(order, log, progress)
            })
        }
    }?;
    run::note_change(&code.to_uppercase(), journal.is_some(), mode);
    Ok(End::Done(done))
}

/// Without commands: what to remove of what has been installed. In Windows that is in Settings.
fn choose() -> u32 {
    let mut products = Journal::all();
    products.sort_by_key(|product| product.name.to_lowercase());
    let names: Vec<_> = products
        .iter()
        .map(|product| format!("{} {}", product.name, product.version))
        .collect();
    if names.is_empty() {
        let text = "No hay ningún programa instalado con un paquete .msi";
        window::tell(TITLE, Icon::Information, text, "", "");
        return error::SUCCESS;
    }
    let Some(chosen) = window::choose(TITLE, "¿Qué programa quieres quitar?", &names) else {
        return error::USER_EXIT;
    };
    perform(Order {
        mode: Mode::Remove,
        what: products[chosen].product.clone(),
        windows: Windows::All,
        log: None,
        properties: Vec::new(),
        is_confirmed: false,
    })
}

// Only the one of windrost has it.
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MiosUseDarkColors(uses: i32) -> i32;
}

/// What `msiexec.exe` does, with its command line. It gives the code it ends with.
#[unsafe(no_mangle)]
extern "system" fn MiosRunInstaller() -> i32 {
    // Dark, if that is what is chosen.
    // SAFETY: it carries no pointers.
    unsafe { MiosUseDarkColors(1) };
    let code = if env::args().len() == 1 {
        choose()
    } else {
        match parse(env::args().skip(1)) {
            Some(order) => {
                let is_silent = order.windows == Windows::None;
                let (code, line) = perform_and_say(order);
                // It is read by whoever calls it with commands. With nobody listening, nothing
                // happens.
                if is_silent {
                    use std::io::Write;
                    let _ = writeln!(std::io::stderr(), "{}", line.trim_end());
                }
                code
            }
            None => {
                window::tell(TITLE, Icon::Information, "Cómo se usa", USAGE, "");
                error::INVALID_COMMAND_LINE
            }
        }
    };
    code as i32
}

/// Removes something that had just been installed, without asking anything.
pub fn remove_quietly(product: &str) -> u32 {
    perform(Order {
        mode: Mode::Remove,
        what: product.into(),
        windows: Windows::None,
        log: ui::current_log(),
        properties: Vec::new(),
        is_confirmed: true,
    })
}

/// Does it, shows what has to be shown, and gives the code of Windows.
pub fn perform(order: Order) -> u32 {
    perform_and_say(order).0
}

/// The files of a list, from wherever they are looked at.
fn absolute(list: &str) -> String {
    let one = |path: String| match std::path::absolute(&path) {
        Ok(whole) if whole.is_file() => whole.to_string_lossy().into_owned(),
        _ => path,
    };
    let all: Vec<String> = run::split(list).into_iter().map(one).collect();
    all.join(";")
}

fn perform_and_say(mut order: Order) -> (u32, String) {
    for (name, value) in &mut order.properties {
        if ["PATCH", "TRANSFORMS", "MSIPATCHREMOVE"].contains(&name.as_str()) {
            *value = absolute(value);
        }
    }
    if order.what.is_empty() {
        return patch_all(&order);
    }
    if let Some((path, _)) = &order.log {
        // Without changing what it has: whoever goes on may be another process, as an administrator.
        let file = fs::File::options().create(true).append(true).open(path);
        if let Err(problem) = file {
            const LOG_FAILURE: u32 = 1622;
            let text = format!("No se puede escribir en «{path}»: {problem}");
            return (LOG_FAILURE, format!("Error {LOG_FAILURE}: {text}"));
        }
    }
    *locked_log() = order.log.clone();
    let mut log = Vec::new();
    let result = carry_out(&order, &mut log);
    let (code, line) = match &result {
        Ok(End::Elsewhere(code)) => return (*code, String::new()),
        Ok(End::Done(done)) => {
            let code = match done.needs_reboot {
                true => error::REBOOT_REQUIRED,
                false => error::SUCCESS,
            };
            (code, format!("{} {}", done.text, done.note))
        }
        Err(stop) => (stop.code, format!("Error {}: {}", stop.code, stop.text)),
    };
    log.push(line.clone());
    flush(&mut log);
    *locked_log() = None;
    match (&result, order.windows) {
        (Err(stop), _) if stop.code != error::USER_EXIT => {
            let mut record = Record::new(1);
            record.cells[0] = Cell::text("[1]");
            record.cells[1] = Cell::text(&stop.text);
            // A program that shows it by itself does not want it twice.
            if ui::say(message::ERROR, &record) == 0 && order.windows != Windows::None {
                let what = "No se ha podido terminar";
                window::tell(TITLE, Icon::Error, what, &stop.text, "");
            }
        }
        (Ok(End::Done(done)), Windows::All) => {
            window::tell(TITLE, Icon::None, &done.text, "", &done.note);
        }
        _ => {}
    }
    (code, line)
}

/// Where what is done is written, and whether it goes after what the file has.
static LOG: Mutex<Option<(String, bool)>> = Mutex::new(None);

fn locked_log() -> MutexGuard<'static, Option<(String, bool)>> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes what there is until now, so that if something does not end it is known what it was.
pub fn flush(lines: &mut Vec<String>) {
    let mut log = locked_log();
    let Some((path, appends)) = &mut *log else {
        return;
    };
    if lines.is_empty() {
        return;
    }
    let text = lines.join("\r\n") + "\r\n";
    let mut options = fs::File::options();
    options.create(true);
    match appends {
        true => options.append(true),
        false => options.write(true).truncate(true),
    };
    let file = options.open(path);
    let _ = file.and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()));
    *appends = true;
    lines.clear();
}

/// A patch for whatever it is for.
fn patch_all(order: &Order) -> (u32, String) {
    let products = match patches::targets(order.get("PATCH")) {
        Ok(products) => products,
        Err(stop) => {
            if order.windows != Windows::None {
                let what = "No se ha podido terminar";
                window::tell(TITLE, Icon::Error, what, &stop.text, "");
            }
            return (stop.code, format!("Error {}: {}", stop.code, stop.text));
        }
    };
    let (mut code, mut lines) = (error::SUCCESS, Vec::new());
    for product in products {
        let (one, line) = perform_and_say(Order {
            mode: Mode::Install,
            what: product.code,
            windows: order.windows,
            log: order
                .log
                .clone()
                .map(|(path, appends)| (path, appends || !lines.is_empty())),
            properties: order.properties.clone(),
            is_confirmed: order.is_confirmed,
        });
        lines.push(line);
        // The first one that fails is what is said.
        if [error::SUCCESS, error::REBOOT_REQUIRED].contains(&code) && one != error::SUCCESS {
            code = one;
        }
    }
    (code, lines.join("\n"))
}
