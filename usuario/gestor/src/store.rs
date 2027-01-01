//! Installed apps. Each one takes up a folder, with a record that is written last: without it, the
//! installation did not finish.

use crate::catalog::App;
use crate::{Asset, Release, Result, system};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const RECORD: &str = "gestor.txt";
/// What GitHub has said about each version, so as not to spend another query.
const VERSIONS: &str = "versiones.txt";

pub struct Installed {
    pub version: String,
    pub asset: String,
    pub hash: String,
    /// Full path of the executable.
    pub program: String,
}

/// Where the apps were before. Now it is a link to the new folder.
const OLD_ROOT: &str = r"C:\Apps";

/// Another folder for the apps, to test `gestor` outside windrost.
fn chosen_root() -> Option<String> {
    system::variable("GESTOR_CARPETA")
}

/// Folder of the apps. It is not shared with what other installers put in `C:\Program Files`.
pub fn root() -> String {
    chosen_root().unwrap_or_else(|| r"C:\Program Files\Gestor".into())
}

/// Whether the apps are in a folder chosen to test `gestor`, outside the system.
pub fn is_chosen() -> bool {
    chosen_root().is_some()
}

/// Whether the apps are where only an administrator can change them, and this program is not one.
pub fn needs_permission() -> bool {
    chosen_root().is_none() && system::needs_permission()
}

/// Where the shortcuts of the Start menu go, if the apps are for this system.
pub fn start_menu() -> Option<&'static str> {
    chosen_root().is_none().then_some(crate::link::START_MENU)
}

const RUSTYARD_PLAYER: &str = r"C:\Users\usuario\AppData\Local\rustyard\receipts\playforge.toml";

/// Whether it comes with windrost in Rustyard's folder: another copy would not be updated with it.
pub fn is_with_rustyard(app: &App) -> bool {
    app.id == "playforge" && system::exists(RUSTYARD_PLAYER)
}

/// Whether a program is inside the folder of an app, also with the path from before.
pub fn is_inside(app: &App, program: &str) -> bool {
    let old = alloc::format!("{OLD_ROOT}\\{}", app.id);
    [folder(app), old].into_iter().any(|folder| {
        let start = folder + "\\";
        let program = program.as_bytes().get(..start.len());
        program.is_some_and(|program| program.eq_ignore_ascii_case(start.as_bytes()))
    })
}

pub fn folder(app: &App) -> String {
    alloc::format!("{}\\{}", root(), app.id)
}

pub fn installed(app: &App) -> Option<Installed> {
    let folder = folder(app);
    let text = record_of(app.id)?;
    let field = |name: &str| field(&text, name);
    Some(Installed {
        version: field("version")?,
        asset: field("archivo")?,
        hash: field("sha256")?,
        program: alloc::format!("{folder}\\{}", field("programa")?),
    })
}

fn record_of(id: &str) -> Option<String> {
    let path = alloc::format!("{}\\{id}\\{RECORD}", root());
    match system::exists(&path) {
        true => String::from_utf8(system::read(&path).ok()?).ok(),
        false => None,
    }
}

fn field(record: &str, name: &str) -> Option<String> {
    let mut fields = record.lines().filter_map(|line| line.split_once('='));
    let (_, value) = fields.find(|(key, _)| *key == name)?;
    Some(value.to_string())
}

/// An installed app that is not in the catalog, just with what its record says.
pub fn recorded(id: &'static str) -> Option<App> {
    let record = record_of(id)?;
    let field = |name: &str| field(&record, name).map(|value| &*value.leak());
    let origin = field("origen")?;
    Some(App {
        id,
        group: "",
        repository: origin.strip_prefix("https://github.com/")?,
        program: Ok(field("programa")?.rsplit('\\').next()?),
        library: None,
        published: None,
        elsewhere: None,
        asset: "",
        license: field("licencia")?,
        purpose: "",
        listed: None,
    })
}

/// Writes the record in `folder`. `program` is relative to it.
pub fn record(
    app: &App,
    folder: &str,
    version: &str,
    asset: &str,
    hash: &str,
    program: &str,
) -> Result {
    let text = alloc::format!(
        "version={version}\r\narchivo={asset}\r\nsha256={hash}\r\nprograma={program}\r\n\
         origen=https://github.com/{}\r\nlicencia={}\r\n",
        app.repository,
        app.license
    );
    system::write(&alloc::format!("{folder}\\{RECORD}"), text.as_bytes())
}

/// Where the previous version is while the new one takes its place.
const OLD: &str = ".vieja";

/// Changes the version there is for the one prepared in `new`. If something in it is open, or
/// anything else fails, the one there was stays.
pub fn replace(app: &App, new: &str) -> Result {
    let folder = folder(app);
    if !system::exists(&folder) {
        return system::rename(new, &folder);
    }
    let old = alloc::format!("{folder}{OLD}");
    system::delete_folder_if_exists(&old)?;
    system::rename(&folder, &old)
        .map_err(|_| alloc::format!("{} está abierta: ciérrala y prueba otra vez", app.id))?;
    if let Err(error) = system::rename(new, &folder) {
        let _ = system::rename(&old, &folder);
        return Err(error);
    }
    // If it cannot be done now, `recover` does it.
    let _ = system::delete_folder(&old);
    Ok(())
}

/// The turn to change what is installed.
pub fn turn() -> Result<system::Turn> {
    const PATIENCE: u32 = 5 * 60 * 1000;
    system::Turn::take(PATIENCE).ok_or_else(|| "otro gestor está cambiando las apps".into())
}

/// Finishes what was left half done, such as when the power goes out: either the new version was
/// already in its place, or the previous one goes back to it.
pub fn recover() {
    // If another one is working, what is half done is its own.
    let Some(_turn) = system::Turn::take(0) else {
        return;
    };
    let root = root();
    for name in system::folders(&root) {
        let Some(id) = name.strip_suffix(OLD) else {
            continue;
        };
        let (old, folder) = (
            alloc::format!("{root}\\{name}"),
            alloc::format!("{root}\\{id}"),
        );
        let _ = match system::exists(&folder) {
            true => system::delete_folder(&old),
            false => system::rename(&old, &folder),
        };
    }
}

/// Whether a program or a library of an app is open.
pub fn is_open(app: &App) -> bool {
    fn any_open(folder: &str) -> bool {
        let is_code = |name: &String| {
            let name = name.to_ascii_lowercase();
            name.ends_with(".exe") || name.ends_with(".dll")
        };
        let mut files = system::files(folder).into_iter().filter(is_code);
        files.any(|name| system::is_open(&alloc::format!("{folder}\\{name}")))
            || system::folders(folder)
                .iter()
                .any(|name| any_open(&alloc::format!("{folder}\\{name}")))
    }
    any_open(&folder(app))
}

/// Deletes an app, or the remains of a half-done installation.
pub fn remove(app: &App) -> Result {
    let folder = folder(app);
    if !system::exists(&folder) {
        return Ok(());
    }
    // The record goes first: if it is interrupted, it will not look installed.
    let record = alloc::format!("{folder}\\{RECORD}");
    if system::exists(&record) {
        system::delete_file(&record)?;
    }
    system::delete_folder(&folder)
}

fn versions() -> String {
    let path = alloc::format!("{}\\{VERSIONS}", root());
    let data = match system::exists(&path) {
        true => system::read(&path).unwrap_or_default(),
        false => Vec::new(),
    };
    String::from_utf8(data).unwrap_or_default()
}

/// Start of the line of a version.
fn key(app: &App, version: &str) -> String {
    alloc::format!("{}|{version}|", app.repository)
}

pub fn remembered(app: &App, version: &str) -> Option<Release> {
    let (text, key) = (versions(), key(app, version));
    let line = text.lines().find_map(|line| line.strip_prefix(&key))?;
    let [date, name, size, hash, url] = line.splitn(5, '|').collect::<Vec<_>>()[..] else {
        return None;
    };
    // The catalog may now ask for another file.
    crate::catalog::choose(app, [name].into_iter())?;
    Some(Release {
        version: version.to_string(),
        date: date.to_string(),
        asset: Asset {
            name: name.to_string(),
            url: url.to_string(),
            size: size.parse().ok()?,
            hash: (!hash.is_empty()).then(|| hash.to_string()),
        },
    })
}

pub fn forget(app: &App, version: &str) -> Result {
    let (text, key) = (versions(), key(app, version));
    let others = text.lines().filter(|line| !line.starts_with(&key));
    let others: String = others.map(|line| alloc::format!("{line}\r\n")).collect();
    match others.len() == text.len() {
        true => Ok(()),
        false if needs_permission() => Ok(()),
        false => system::write(&alloc::format!("{}\\{VERSIONS}", root()), others.as_bytes()),
    }
}

pub fn remember(app: &App, release: &Release) -> Result {
    // It is only for not asking again.
    if needs_permission() {
        return Ok(());
    }
    let Release {
        version,
        date,
        asset,
    } = release;
    let hash = asset.hash.as_deref().unwrap_or_default();
    let fields = [version, date, &asset.name, hash, &asset.url];
    if fields.iter().any(|field| field.contains(['|', '\r', '\n'])) {
        return Ok(());
    }
    forget(app, version)?;
    system::create_folder(&root())?;
    let line = alloc::format!(
        "{}{date}|{}|{}|{hash}|{}\r\n",
        key(app, version),
        asset.name,
        asset.size,
        asset.url
    );
    let path = alloc::format!("{}\\{VERSIONS}", root());
    system::write(&path, (versions() + &line).as_bytes())
}
