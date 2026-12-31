//! Where the list of Rustyard is kept (see `rustyard.rs`), and the apps installed from it.

use crate::catalog::{self, App};
use crate::http::Client;
use crate::store::{self, Installed};
use crate::{Result, rustyard, say, system, tar};
use alloc::boxed::Box;
use alloc::string::String;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

const URL: &str =
    "https://github.com/rustyardorg/rustyard/releases/download/registry/index.json.gz";
const FILE: &str = "rustyard.txt";
/// Those of Rustyard itself are 64 MB, but it takes up 3.
const MAX_SIZE: usize = 32 << 20;
/// How many seconds one that has already been downloaded lasts.
const MAX_AGE: u64 = 60 * 60;

/// The one of this run: it is only read or downloaded once.
static CURRENT: AtomicPtr<&'static str> = AtomicPtr::new(ptr::null_mut());

/// Where it is kept. Whoever is not an administrator has their own, and nobody installs from it with
/// more rights than they had.
fn path() -> Option<String> {
    let folder = match store::needs_permission() {
        true => alloc::format!("{}\\Gestor", system::variable("LOCALAPPDATA")?),
        false => store::root(),
    };
    Some(alloc::format!("{folder}\\{FILE}"))
}

/// When it was downloaded, on the first line, and the summary, on the rest.
fn read(path: &str) -> Option<(u64, String)> {
    if !system::exists(path) {
        return None;
    }
    let text = String::from_utf8(system::read(path).ok()?).ok()?;
    let (time, summary) = text.split_once('\n')?;
    rustyard::date(summary)?;
    Some((time.trim().parse().ok()?, summary.into()))
}

fn download() -> Result<String> {
    let data = tar::gunzip(&Client::new()?.list(URL)?, MAX_SIZE)?;
    let text = String::from_utf8(data).map_err(|_| "la lista no es texto")?;
    Ok(rustyard::summary(&text).ok_or("la lista no se entiende")?)
}

/// The summary of the list. Without a network, the last one there was, and nothing if there was none.
fn summary() -> &'static str {
    let known = CURRENT.load(Ordering::Relaxed);
    if !known.is_null() {
        // SAFETY: it only ever holds what is left below, which is never freed.
        return unsafe { *known };
    }
    let path = path();
    let mut held = path.as_deref().and_then(read);
    if held.is_none() && store::needs_permission() {
        // The one an administrator left is just as good.
        held = read(&alloc::format!("{}\\{FILE}", store::root()));
    }
    let now = system::unix_time();
    let is_recent = |time: u64| (time..time + MAX_AGE).contains(&now);
    let text = match held {
        Some((time, text)) if is_recent(time) => text,
        held => {
            let held = held.map(|(_, text)| text);
            match download() {
                // An older one than what there was may be an attack: it could hide a withdrawal.
                Ok(new)
                    if held
                        .as_deref()
                        .is_none_or(|held| rustyard::date(&new) >= rustyard::date(held)) =>
                {
                    keep(path.as_deref(), now, &new);
                    new
                }
                Ok(_) => held.unwrap_or_default(),
                Err(error) => {
                    if held.is_none() {
                        say!("No se ha podido bajar la lista de Rustyard: {}", error.0);
                    }
                    held.unwrap_or_default()
                }
            }
        }
    };
    let text: &'static str = Box::leak(text.into_boxed_str());
    CURRENT.store(Box::leak(Box::new(text)), Ordering::Relaxed);
    text
}

/// It is only for not downloading it again: it does not matter if it cannot be done.
fn keep(path: Option<&str>, now: u64, summary: &str) {
    let Some((path, (folder, _))) = path.and_then(|path| Some((path, path.rsplit_once('\\')?)))
    else {
        return;
    };
    let text = alloc::format!("{now}\n{summary}");
    let _ = system::create_folder(folder).and_then(|()| system::write(path, text.as_bytes()));
}

pub fn apps() -> impl Iterator<Item = App> {
    rustyard::apps(summary())
}

pub fn find(name: &str) -> Option<App> {
    rustyard::find(summary(), name)
}

/// Why it cannot be installed, or should not be kept, according to Rustyard. Only for those of its list.
pub fn withdrawn(id: &str, version: Option<&str>) -> Option<&'static str> {
    match catalog::find(id) {
        Some(_) => None,
        None => rustyard::withdrawn(summary(), id, version),
    }
}

/// The app with the program it really has, which may not be the one the list says.
pub fn as_installed(app: &App, installed: &Installed) -> App {
    let mut app = *app;
    if app.listed.is_some() {
        let name = installed.program.rsplit('\\').next().unwrap_or_default();
        app.program = Ok(String::from(name).leak());
    }
    app
}

/// The installed ones that are not in the catalog, from their record: the list is not needed.
pub fn installed() -> impl Iterator<Item = App> {
    let folders = system::folders(&store::root()).into_iter();
    folders.filter_map(|id| {
        if !rustyard::is_valid_id(&id) || catalog::apps().any(|app| app.id == id) {
            return None;
        }
        store::recorded(id.leak())
    })
}
