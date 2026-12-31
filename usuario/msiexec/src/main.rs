//! `msiexec.exe`: installs `.msi` packages and removes what they install.
//!
//! It does the common steps by itself: files, registry, shortcuts, variables and file types. The
//! windows of each package are not shown: there is a question, the progress and the result. Actions
//! that are DLLs or scripts are not run either, as they would need a whole `msi.dll`; it says which
//! ones they were.

#![windows_subsystem = "windows"]

mod cab;
mod elevation;
mod expression;
mod install;
mod journal;
mod link;
mod package;
mod service;
mod state;
mod window;

use install::{Install, in_use};
use journal::Journal;
use ordenes::elevation::is_elevated;
use package::Package;
use state::State;
use std::path::Path;
use std::{env, fs};
use window::{Icon, Progress};

/// The codes it ends with, which are those of Windows.
const CANCELLED: u32 = 1602;
const FAILED: u32 = 1603;
const UNKNOWN_PRODUCT: u32 = 1605;
const NO_PACKAGE: u32 = 1619;
const BAD_PACKAGE: u32 = 1620;
const WRONG_PROCESSOR: u32 = 1633;
const BAD_ORDER: u32 = 1639;

const TITLE: &str = "Instalador de programas";
const USAGE: &str = "msiexec\tenseña lo instalado, para quitarlo\n\
    msiexec /i paquete.msi [opciones] [PROPIEDAD=valor…]\n\
    msiexec /x {código del producto} o paquete.msi [opciones]\n\n\
    /qn, /quiet\tno enseña nada\n\
    /qb, /passive\tsolo enseña el progreso\n\
    /l*v archivo\tapunta lo que va haciendo\n\n\
    Por ejemplo: msiexec /i app.msi /qn INSTALLFOLDER=C:\\App";

pub struct Stop {
    code: u32,
    text: String,
}

type Result<T = ()> = std::result::Result<T, Stop>;

impl Stop {
    fn damaged(table: &str) -> Self {
        Self {
            code: BAD_PACKAGE,
            text: format!("La tabla {table} del paquete está dañada."),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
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

struct Order {
    mode: Mode,
    /// The package or the product code.
    what: String,
    windows: Windows,
    log: Option<String>,
    properties: Vec<(String, String)>,
    /// It comes from the one that did not have the rights, where the user has already said yes.
    is_confirmed: bool,
}

impl Order {
    /// `UILevel`.
    fn level(&self) -> &'static str {
        match self.windows {
            Windows::None => "2",
            Windows::Basic => "3",
            Windows::All => "5",
        }
    }
}

fn parse(arguments: impl IntoIterator<Item = String>) -> Option<Order> {
    let mut arguments = arguments.into_iter();
    let (mut target, mut windows, mut log) = (None, Windows::All, None);
    let (mut properties, mut is_confirmed) = (Vec::new(), false);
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
            "uninstall" => target = Some((Mode::Remove, arguments.next()?)),
            "log" => log = Some(arguments.next()?),
            _ if lower.starts_with("qb") => windows = Windows::Basic,
            _ if lower.starts_with("qf") => windows = Windows::All,
            _ if lower.starts_with('l') => log = Some(arguments.next()?),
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
    let (mode, what) = target?;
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
}

fn install(
    package: &mut Package,
    order: &Order,
    log: &mut Vec<String>,
    progress: &Progress,
) -> Result<Done> {
    if package.processor().starts_with("Arm") {
        return Err(Stop {
            code: WRONG_PROCESSOR,
            text: "Este paquete es para otro tipo de procesador (ARM).".into(),
        });
    }
    let state = State::new(package, &order.properties, order.level())?;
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
    let mut install = Install {
        package,
        state,
        journal,
        progress,
        skipped: Vec::new(),
        log: Vec::new(),
    };
    let result = install.run();
    log.append(&mut install.log);
    if let Err(stop) = result {
        if old.is_none() {
            progress.say("Deshaciendo lo que se había hecho…");
            install.journal.remove();
        } else {
            // What already worked is not removed for having failed to install over it, but it has
            // to be known what else there is. What matters to report is the first failure.
            let _ = install.journal.save();
        }
        return Err(stop);
    }
    let name = &install.journal.name;
    log.extend(
        install
            .skipped
            .iter()
            .map(|step| format!("No se sabe hacer {step}")),
    );
    Ok(Done {
        text: format!("{name} ya está instalado."),
        note: match &install.skipped[..] {
            [] => String::new(),
            steps => format!(
                "Este instalador tenía pasos que windrost no sabe hacer, y puede que algo no \
                 funcione: {}.",
                steps.join(", ")
            ),
        },
    })
}

fn remove(journal: &Journal, progress: &Progress) -> Done {
    progress.say("Quitando los archivos…");
    let left = journal.remove();
    Done {
        text: format!("{} ya no está.", journal.name),
        note: match left.is_empty() {
            true => String::new(),
            false => format!("Han quedado archivos porque {}", in_use(&left)),
        },
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1 << 20))
}

/// Asks before installing. `None` if it is abandoned.
fn confirm(package: &mut Package, installed: bool) -> Result<Option<Mode>> {
    let mut property = HashedProperties::read(package)?;
    let mut size = 0;
    for row in package.rows("File")? {
        size += row.number("FileSize").unwrap_or(0).max(0) as u64;
    }
    let (name, version) = (
        property.take("ProductName"),
        property.take("ProductVersion"),
    );
    let content = format!(
        "Versión {version}\nDe {}\nOcupa {}",
        property.take("Manufacturer"),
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

struct HashedProperties(std::collections::HashMap<String, String>);

impl HashedProperties {
    fn read(package: &mut Package) -> Result<Self> {
        let rows = package.rows("Property")?;
        let pair = |row: &package::Row| (row.text("Property").into(), row.text("Value").into());
        Ok(Self(rows.iter().map(pair).collect()))
    }

    fn take(&mut self, name: &str) -> String {
        self.0.remove(name).unwrap_or_default()
    }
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

fn carry_out(order: &Order, log: &mut Vec<String>) -> Result<Done> {
    let unknown = || Stop {
        code: UNKNOWN_PRODUCT,
        text: "Ese programa no está instalado.".into(),
    };
    let is_code = order.what.starts_with('{');
    let mut package = match is_code {
        true => None,
        false => Some(Package::open(Path::new(&order.what))?),
    };
    let code = match &mut package {
        Some(package) => HashedProperties::read(package)?.take("ProductCode"),
        None => order.what.clone(),
    };
    let journal = Journal::load(&code);
    let mut mode = order.mode;
    if order
        .properties
        .iter()
        .any(|(name, value)| name == "REMOVE" && value == "ALL")
    {
        mode = Mode::Remove;
    }
    // The one that asks for the rights of an administrator has already asked this.
    let asks = order.windows == Windows::All && !order.is_confirmed;
    if let (Some(package), Mode::Install, true) = (&mut package, mode, asks) {
        mode = confirm(package, journal.is_some())?.ok_or_else(Stop::cancelled)?;
    } else if let (Some(journal), Mode::Remove, true) = (&journal, mode, asks) {
        let question = format!("¿Quieres quitar {}?", journal.name);
        let content = format!("Versión {}", journal.version);
        let title = format!("{} - {TITLE}", journal.name);
        window::ask(&title, &question, &content, &["Quitar", "Cancelar"])
            .ok_or_else(Stop::cancelled)?;
    }
    let is_own = match (mode, &mut package) {
        (Mode::Install, Some(package)) => {
            State::new(package, &order.properties, order.level())?.own
                && journal.as_ref().is_none_or(|journal| journal.own)
        }
        _ => journal.as_ref().is_none_or(|journal| journal.own),
    };
    if !is_own && !is_elevated() {
        drop(package);
        // That one says how it went.
        exit(elevation::run(order, mode)?);
    }
    match (mode, package) {
        (Mode::Remove, _) => {
            let journal = journal.ok_or_else(unknown)?;
            let instruction = format!("Quitando {}", journal.name);
            with_progress(order, TITLE, &instruction, |progress| {
                Ok(remove(&journal, progress))
            })
        }
        (Mode::Install, Some(mut package)) => {
            let name = HashedProperties::read(&mut package)?.take("ProductName");
            let instruction = format!("Instalando {name}");
            // The package cannot change threads: the one that does the work opens it again.
            let path = package.path.clone();
            drop(package);
            with_progress(order, TITLE, &instruction, |progress| {
                install(&mut Package::open(&path)?, order, log, progress)
            })
        }
        // Installing it again requires the package, and it is not kept.
        (Mode::Install, None) => Err(Stop {
            code: NO_PACKAGE,
            text: "Para instalarlo otra vez hace falta su archivo .msi.".into(),
        }),
    }
}

/// Without commands: what to remove of what has been installed. In Windows that is in Settings.
fn choose() -> ! {
    let mut products = Journal::all();
    products.sort_by_key(|product| product.name.to_lowercase());
    let names: Vec<_> = products
        .iter()
        .map(|product| format!("{} {}", product.name, product.version))
        .collect();
    if names.is_empty() {
        let text = "No hay ningún programa instalado con un paquete .msi";
        window::tell(TITLE, Icon::Information, text, "", "");
        exit(0);
    }
    let Some(chosen) = window::choose(TITLE, "¿Qué programa quieres quitar?", &names) else {
        exit(CANCELLED);
    };
    carry_out_and_tell(Order {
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

fn main() {
    // Dark, if that is what is chosen.
    // SAFETY: it carries no pointers.
    unsafe { MiosUseDarkColors(1) };
    if env::args().len() == 1 {
        choose();
    }
    let Some(order) = parse(env::args().skip(1)) else {
        window::tell(TITLE, Icon::Information, "Cómo se usa", USAGE, "");
        exit(BAD_ORDER);
    };
    carry_out_and_tell(order)
}

fn carry_out_and_tell(order: Order) -> ! {
    let mut log = Vec::new();
    let result = carry_out(&order, &mut log);
    let (code, line) = match &result {
        Ok(done) => (0, format!("{} {}", done.text, done.note)),
        Err(stop) => (stop.code, format!("Error {}: {}", stop.code, stop.text)),
    };
    // It is read by whoever calls it with commands. With nobody listening, nothing happens.
    if order.windows == Windows::None {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "{}", line.trim_end());
    }
    log.push(line);
    if let Some(path) = &order.log {
        let _ = fs::write(path, log.join("\r\n") + "\r\n");
    }
    match (&result, order.windows) {
        (_, Windows::None) => {}
        (Ok(done), Windows::All) => {
            window::tell(TITLE, Icon::None, &done.text, "", &done.note);
        }
        (Err(stop), _) if stop.code != CANCELLED => {
            window::tell(
                TITLE,
                Icon::Error,
                "No se ha podido terminar",
                &stop.text,
                "",
            );
        }
        _ => {}
    }
    exit(code)
}

/// The Windows codes do not fit in an `ExitCode`.
fn exit(code: u32) -> ! {
    std::process::exit(code as i32)
}
