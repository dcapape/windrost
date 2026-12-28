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

/// Folder of the apps. It can be changed to test `gestor` outside mi-os.
pub fn root() -> String {
    system::variable("GESTOR_CARPETA").unwrap_or_else(|| "C:\\Apps".into())
}

pub fn folder(app: &App) -> String {
    alloc::format!("{}\\{}", root(), app.id)
}

pub fn installed(app: &App) -> Option<Installed> {
    let folder = folder(app);
    let path = alloc::format!("{folder}\\{RECORD}");
    if !system::exists(&path) {
        return None;
    }
    let text = String::from_utf8(system::read(&path).ok()?).ok()?;
    let field = |name: &str| {
        let mut fields = text.lines().filter_map(|line| line.split_once('='));
        fields
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    };
    Some(Installed {
        version: field("version")?,
        asset: field("archivo")?,
        hash: field("sha256")?,
        program: alloc::format!("{folder}\\{}", field("programa")?),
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
        false => system::write(&alloc::format!("{}\\{VERSIONS}", root()), others.as_bytes()),
    }
}

pub fn remember(app: &App, release: &Release) -> Result {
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
