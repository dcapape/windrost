//! `gestor.exe`: downloads apps from their official repositories on GitHub, installs them in
//! `C:\Program Files\Gestor` and keeps them up to date.
//!
//! It only uses `kernel32.dll` and `ws2_32.dll`, so it also works on Windows.

#![no_std]
#![no_main]

extern crate alloc;

mod catalog;
mod commands;
mod http;
mod icons;
mod json;
mod link;
mod listing;
mod net;
mod pe;
mod registry;
mod rustyard;
mod shortcut;
mod store;
mod system;
mod tar;
mod tls;
mod zip;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use catalog::{App, Elsewhere};
use core::fmt::Write;
use http::Client;
use json::Json;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use store::Installed;
use system::split_word;

/// A text for whoever uses `gestor`.
pub struct Error(String);

impl<T: core::fmt::Display> From<T> for Error {
    fn from(error: T) -> Self {
        Self(error.to_string())
    }
}

type Result<T = ()> = core::result::Result<T, Error>;

comun::runtime!();

/// The exit code of `apply` if the app is open, as Windows numbers it.
const IS_OPEN: u32 = 32;

const USAGE: &str = "\
Uso: gestor <orden>\r
\r
  list [texto]             apps que se pueden instalar, o las que contengan ese texto\r
  info <app>               de dónde sale y qué versión hay\r
  install <app>...         baja la última versión; con app@versión, esa\r
  run <app> [...]          la ejecuta, y la instala antes si hace falta\r
  outdated                 qué apps instaladas tienen una versión nueva\r
  update [app]...          pone al día esas apps, o todas las instaladas\r
  remove <app>...          la borra del disco\r
  check <app>              qué le falta a este sistema para ejecutarla\r
\r
Para las del catálogo de Windows está winget.";

/// What goes wrong while a 7z is gone over: of it, or of what is written.
struct Problem(Error);

impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl From<sevenzip::Error> for Problem {
    fn from(error: sevenzip::Error) -> Self {
        Self(seven_problem(error).into())
    }
}

fn seven_problem(error: sevenzip::Error) -> &'static str {
    use sevenzip::Error::*;
    match error {
        NotSevenZip => "no es un 7z",
        Damaged => "el 7z está dañado",
        Cut => "el 7z está cortado",
        Unsupported => "compresión no admitida en el 7z",
        NeedsPassword => "el 7z pide una contraseña",
        WrongPassword => "la contraseña del 7z no es esa",
        Checksum => "un archivo está dañado dentro del 7z",
        NoMemory => "no hay memoria suficiente",
    }
}

/// Reserves memory without stopping the program if there is not enough.
fn reserve(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| "no hay memoria suficiente")?;
    Ok(data)
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    system::use_utf8();
    let line = system::command_line();
    let (_, line) = split_word(&line);
    let (order, rest) = split_word(line);
    let code = match run(order, rest) {
        Ok(code) => code,
        Err(error) => {
            say!("Error: {}", error.0);
            1
        }
    };
    system::exit(code)
}

fn run(order: &str, rest: &str) -> Result<u32> {
    let names: Vec<&str> = rest.split_whitespace().collect();
    let changes = match order {
        "install" | "instalar" | "remove" | "quitar" | "apply" => !names.is_empty(),
        "update" | "actualizar" => !all_installed().is_empty(),
        _ => false,
    };
    if changes && store::needs_permission() {
        return system::run_as_administrator(&alloc::format!("{order} {rest}"));
    }
    if !store::needs_permission() {
        store::recover();
    }
    match (order, &names[..]) {
        // The Spanish names still work: the desktop and its users already have them.
        ("list" | "lista", _) => list(rest.trim()),
        ("info", [name]) => information(name)?,
        ("install" | "instalar", [_, ..]) => {
            let client = Client::new()?;
            each(&names, |name| {
                let (name, version) = match name.split_once('@') {
                    Some((name, version)) => (name, Some(version)),
                    None => (name, None),
                };
                install(&client, &find(name)?, version).map(drop)
            })?;
        }
        ("run" | "ejecutar", [name, ..]) => {
            let app = find_installed(name).map_or_else(|| find(name), Ok)?;
            if app.library.is_some() {
                let kind = if app.is_font() {
                    "una letra"
                } else {
                    "una biblioteca"
                };
                let text =
                    alloc::format!("es {kind}: instálala, y la usarán los programas que la pidan");
                return Err(alloc::format!("{} {text}", app.id).into());
            }
            let installed = match store::installed(&app) {
                Some(installed) => installed,
                None if store::needs_permission() => {
                    let order = alloc::format!("install {}", app.id);
                    match system::run_as_administrator(&order)? {
                        0 => store::installed(&app).ok_or("no se ha instalado")?,
                        code => return Ok(code),
                    }
                }
                None => install(&Client::new()?, &app, None)?,
            };
            return system::run(&installed.program, split_word(rest).1);
        }
        ("outdated" | "novedades", []) => news()?,
        ("update" | "actualizar", _) => update(&names)?,
        // These two are for Windrost Update.
        ("pending", []) => pending()?,
        ("apply", [name]) => {
            let app = find(name)?;
            if store::installed(&app).is_none() {
                return Err(alloc::format!("{} no está instalada", app.id).into());
            }
            // It is known before downloading it.
            if store::is_open(&app) {
                return Ok(IS_OPEN);
            }
            install(&Client::new()?, &app, None)?;
        }
        ("remove" | "quitar", [_, ..]) => each(&names, |name| {
            let app = find_installed(name).map_or_else(|| find(name), Ok)?;
            if !system::exists(&store::folder(&app)) {
                return Err(alloc::format!("{} no está instalada", app.id).into());
            }
            let _turn = store::turn()?;
            store::remove(&app)?;
            commands::withdraw(&app)?;
            registry::forget(&app);
            say!("{}: quitada", app.id);
            Ok(())
        })?,
        ("check" | "revisar", [name]) => {
            let app = find_installed(name).map_or_else(|| find(name), Ok)?;
            let installed = store::installed(&app)
                .ok_or_else(|| alloc::format!("{} no está instalada", app.id))?;
            if app.is_font() {
                say!("{}: es una letra, y no le falta nada", app.id);
                return Ok(0);
            }
            review(&app, &system::read(&installed.program)?, true);
        }
        _ => {
            say!("{USAGE}");
            return Ok(1);
        }
    }
    Ok(0)
}

/// Applies an action to several apps, without stopping at the first one that fails.
fn each(names: &[&str], mut action: impl FnMut(&str) -> Result) -> Result {
    let mut failed = Vec::new();
    for name in names {
        if let Err(error) = action(name) {
            say!("{name}: {}", error.0);
            failed.push(*name);
        }
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(alloc::format!("no ha podido ser con: {}", failed.join(", ")).into()),
    }
}

fn find(name: &str) -> Result<App> {
    if let Some(app) = catalog::find(name).or_else(|| listing::find(name)) {
        return Ok(app);
    }
    let name = name.to_ascii_lowercase();
    Err(match listing::withdrawn(&name, None) {
        Some(reason) => alloc::format!("Rustyard la ha retirado: {reason}"),
        None if find_installed(&name).is_some() => "ya no está en la lista de Rustyard".into(),
        None => alloc::format!("{name} no está en el catálogo; «gestor list» muestra lo que hay"),
    }
    .into())
}

/// Finds an app that is installed, for which no network is needed.
fn find_installed(name: &str) -> Option<App> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    let is_it = |app: &App| {
        let program = app.program.unwrap_or_default();
        same(app.id) || same(program) || same(program.trim_end_matches(".exe"))
    };
    catalog::find(name).or_else(|| listing::installed().find(is_it))
}

/// The apps that contain that text.
fn list(text: &str) {
    let text = text.to_lowercase();
    let mut group = "";
    let mut count = 0;
    let mut absent = false;
    for app in catalog::apps().chain(listing::apps()) {
        let everything = alloc::format!("{} {} {}", app.id, app.group, app.purpose);
        if !everything.to_lowercase().contains(&text) {
            continue;
        }
        let installed = store::installed(&app);
        if group != app.group {
            group = app.group;
            say!("\r\n{group}");
        }
        count += 1;
        let state = match (installed, app.program) {
            (Some(installed), _) => alloc::format!(" [instalada {}]", installed.version),
            (None, Err(reason)) => alloc::format!(" [no instalable: {reason}]"),
            (None, Ok(program))
                if system::is_built_in(app.libraries().next().unwrap_or(program)) =>
            {
                " [ya viene en el sistema]".to_string()
            }
            (None, Ok(_)) => {
                absent = true;
                " [sin instalar]".to_string()
            }
        };
        say!("  {:<15} {}{state}", app.id, app.purpose);
    }
    if count == 0 {
        say!("No hay ninguna app con «{text}».");
    }
    if absent {
        say!("\r\nLas que están sin instalar no se pueden abrir todavía: gestor install <app>");
    }
}

/// A published version, with the file that has to be downloaded.
struct Release {
    version: String,
    date: String,
    asset: Asset,
}

struct Asset {
    name: String,
    url: String,
    size: usize,
    /// SHA-256 in hexadecimal; old versions do not have it. For a file from the code, the SHA-1 Git
    /// stores it with.
    hash: Option<String>,
}

/// The latest version of an app or, if it publishes none, the last change to what is downloaded.
fn latest(client: &Client, app: &App) -> Result<String> {
    match app.listed {
        Some(listed) => Ok(listed.version.into()),
        None if app.is_source() => client.latest_change(app.repository, app.asset),
        None => client.latest(app.repository),
    }
}

/// A file from the code of a project, as it was at a given commit.
fn source(client: &Client, app: &App, version: String) -> Result<Release> {
    let (folder, name) = app.asset.rsplit_once('/').unwrap_or_default();
    let path = alloc::format!("repos/{}/contents/{folder}?ref={version}", app.repository);
    let text = client.query(&path)?;
    let json = Json::parse(&text).ok_or("GitHub ha dado una respuesta que no se entiende")?;
    let field = |json: &Json, name: &str| json.get(name).and_then(Json::text).map(str::to_string);
    let mut files = json.list().iter();
    let file = files.find(|file| field(file, "name").as_deref() == Some(name));
    let file = file.ok_or_else(|| alloc::format!("en {version} no está {}", app.asset))?;
    Ok(Release {
        version,
        date: String::new(),
        asset: Asset {
            name: name.to_string(),
            url: field(file, "download_url").ok_or("el archivo no tiene dirección")?,
            size: file.get("size").and_then(Json::number).unwrap_or(0.0) as usize,
            hash: field(file, "sha"),
        },
    })
}

/// The digest of the download: SHA-256, or the Git one if it is a file from the code.
fn digest(app: &App, data: &[u8]) -> String {
    let mut text = String::new();
    let mut add = |bytes: &[u8]| {
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
    };
    if app.is_source() {
        let start = alloc::format!("blob {}\0", data.len());
        let hash = Sha1::new().chain_update(start).chain_update(data);
        add(&hash.finalize());
    } else {
        add(&Sha256::digest(data));
    }
    text
}

fn release(client: &Client, app: &App, version: Option<&str>) -> Result<Release> {
    app.program
        .map_err(|reason| alloc::format!("{} no se puede instalar: {reason}", app.id))?;
    // The latest one is found without spending queries, and what GitHub has already said about a
    // version does not need to be asked again.
    let version = match version {
        Some(version) => {
            let valid = |c: char| c.is_ascii_alphanumeric() || "._-+".contains(c);
            if version.is_empty() || !version.chars().all(valid) {
                return Err("versión no válida".into());
            }
            version.to_string()
        }
        None => latest(client, app)?,
    };
    if let Some(listed) = app.listed.filter(|listed| listed.version == version) {
        return Ok(Release {
            version,
            date: listed.date.into(),
            asset: Asset {
                name: listed.file.into(),
                url: listed.url.into(),
                size: listed.size,
                hash: listed.hash.map(str::to_string),
            },
        });
    }
    if let Some(reason) = listing::withdrawn(app.id, Some(&version)) {
        return Err(alloc::format!("Rustyard ha retirado esa versión: {reason}").into());
    }
    if let Some(known) = store::remembered(app, &version) {
        return Ok(known);
    }
    if let Some(place) = app.elsewhere {
        let release = release_elsewhere(client, app, place, version)?;
        store::remember(app, &release)?;
        return Ok(release);
    }
    if app.is_source() {
        let release = source(client, app, version)?;
        store::remember(app, &release)?;
        return Ok(release);
    }
    let path = alloc::format!("repos/{}/releases/tags/{version}", app.repository);
    let text = client.query(&path)?;
    let json = Json::parse(&text).ok_or("GitHub ha dado una respuesta que no se entiende")?;
    let field = |json: &Json, name: &str| json.get(name).and_then(Json::text).map(str::to_string);
    let version = field(&json, "tag_name").ok_or("la versión no tiene nombre")?;
    let assets = json.get("assets").map(Json::list).unwrap_or_default();
    let name = |asset: &'_ Json| field(asset, "name").unwrap_or_default();
    let names: Vec<String> = assets.iter().map(name).collect();
    let chosen = catalog::choose(app, names.iter().map(String::as_str)).ok_or_else(|| {
        alloc::format!("la versión {version} no trae un programa para Windows de 64 bits")
    })?;
    let chosen = &assets[chosen];
    let hash = field(chosen, "digest");
    let release = Release {
        version,
        date: field(&json, "published_at").unwrap_or_default(),
        asset: Asset {
            name: name(chosen),
            url: field(chosen, "browser_download_url").ok_or("el archivo no tiene dirección")?,
            size: chosen.get("size").and_then(Json::number).unwrap_or(0.0) as usize,
            hash: hash.and_then(|hash| hash.strip_prefix("sha256:").map(str::to_string)),
        },
    };
    store::remember(app, &release)?;
    Ok(release)
}

/// A version downloaded from its author's website, according to the winget manifest.
fn release_elsewhere(
    client: &Client,
    app: &App,
    place: Elsewhere,
    version: String,
) -> Result<Release> {
    // On GitHub it may have something after it, like "3.6.1rel".
    let number = version.trim_end_matches(|c: char| !c.is_ascii_digit());
    let text = client.manifest(place.package, number)?;
    let (mut date, mut files) = ("", Vec::new());
    for line in text.lines() {
        let line = line.trim_start().trim_start_matches("- ");
        let Some((key, value)) = line.split_once(": ") else {
            continue;
        };
        let value = value.trim();
        match key {
            "ReleaseDate" => date = value,
            // Each address has its checksum on the next line.
            "InstallerUrl" => files.push((value, None)),
            "InstallerSha256" => {
                if let Some((_, hash)) = files.last_mut() {
                    *hash = Some(value);
                }
            }
            _ => {}
        }
    }
    let names = files.iter().map(|(url, _)| file_name(url));
    let chosen = catalog::choose(app, names).ok_or_else(|| {
        alloc::format!("la versión {version} no trae un programa para Windows de 64 bits")
    })?;
    let (url, hash) = files[chosen];
    let hash = hash.ok_or("winget no da el SHA-256 de este archivo: no se baja")?;
    Ok(Release {
        date: date.to_string(),
        asset: Asset {
            name: file_name(url).to_string(),
            url: url.to_string(),
            size: client.size(url, place.domain)?,
            hash: Some(hash.to_ascii_lowercase()),
        },
        version,
    })
}

fn file_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or_default()
}

fn megabytes(size: usize) -> String {
    let tenths = size.div_ceil(100_000);
    alloc::format!("{},{} MB", tenths / 10, tenths % 10)
}

/// What Rustyard also says of these before installing them.
const NEW: &str = "es un proyecto nuevo, que aún usa poca gente";

fn information(name: &str) -> Result {
    let app = find(name)?;
    say!("{}: {}", app.id, app.purpose);
    say!("  Origen:    https://github.com/{}", app.repository);
    say!("  Licencia:  {}", app.license);
    match store::installed(&app) {
        Some(Installed {
            version,
            asset,
            hash,
            program,
        }) => {
            say!("  Instalada: {version}, en {program}");
            say!("  Archivo:   {asset}");
            let kind = if app.is_source() {
                "SHA-1:  "
            } else {
                "SHA-256:"
            };
            say!("  {kind}   {hash}");
        }
        None => say!("  Instalada: no"),
    }
    if app.listed.is_some_and(|listed| listed.is_new) {
        say!("  Aviso:     {NEW}");
    }
    let last = release(&Client::new()?, &app, None)?;
    match last.date.split('T').next().unwrap_or_default() {
        "" => say!("  Última:    {}", last.version),
        day => say!("  Última:    {}, del {day}", last.version),
    }
    say!(
        "  Descarga:  {}, {}",
        last.asset.name,
        megabytes(last.asset.size)
    );
    Ok(())
}

fn install(client: &Client, app: &App, version: Option<&str>) -> Result<Installed> {
    if store::is_with_rustyard(app) {
        let text = "ya está, y la pone al día Rustyard: ábrela desde Inicio";
        return Err(alloc::format!("{} {text}", app.id).into());
    }
    if let Some(installed) = store::installed(app) {
        let wanted = match version {
            Some(version) => version.to_string(),
            None => latest(client, app)?,
        };
        if installed.version == wanted {
            say!("{}: ya está la versión {wanted}", app.id);
            commands::publish(app, &installed)?;
            // Those installed before it was recorded are recorded now.
            registry::record(app, &installed);
            return Ok(installed);
        }
    }
    let release = release(client, app, version)?;
    let result = put(client, app, &release);
    if result.is_err() {
        // Perhaps the author has changed the file: next time it is asked for again.
        store::forget(app, &release.version)?;
    }
    result
}

/// Downloads and places a version. Whatever was there before is not touched until everything is
/// downloaded and checked.
fn put(client: &Client, app: &App, release: &Release) -> Result<Installed> {
    let Release { version, asset, .. } = release;
    let root = store::root();
    system::create_folder(&root)?;
    check_space(&root, asset.size)?;

    print!("{} {version}: bajando {}", app.id, megabytes(asset.size));
    if app.listed.is_some_and(|listed| listed.is_new) {
        say!("");
        print!("  Aviso: {NEW}. Bajando");
    }
    let domain = app.elsewhere.map(|place| place.domain);
    let data = client.download(&asset.url, asset.size, domain)?;
    let hash = digest(app, &data);
    let kind = if app.is_source() { "SHA-1" } else { "SHA-256" };
    match &asset.hash {
        Some(expected) if hash.eq_ignore_ascii_case(expected) => {
            say!("  Comprobada con su {kind}")
        }
        Some(_) => {
            let text = alloc::format!("la descarga no coincide con su {kind}: no se instala");
            return Err(text.into());
        }
        // Outside GitHub, the checksum is the only thing that says it is the reviewed file.
        None if domain.is_some() => return Err("no se sabe su SHA-256: no se instala".into()),
        None => say!("  Aviso: GitHub no publica el SHA-256 de este archivo"),
    }

    let _turn = store::turn()?;
    let before = match store::installed(app) {
        Some(installed) => listing::as_installed(app, &installed),
        None => *app,
    };
    // It is prepared separately, so as not to lose the previous version if something fails.
    let folder = store::folder(app);
    let new = alloc::format!("{folder}.nueva");
    system::delete_folder_if_exists(&new)?;
    let prepared = unpack(app, asset, data, &new).and_then(|program| {
        store::record(app, &new, version, &asset.name, &hash, &program)?;
        store::replace(app, &new)
    });
    if let Err(error) = prepared {
        let _ = system::delete_folder_if_exists(&new);
        return Err(error);
    }
    say!("  Instalada en {folder}");
    let installed = store::installed(app).ok_or("la instalación no ha quedado bien")?;
    commands::withdraw(&before)?;
    let app = &listing::as_installed(app, &installed);
    commands::publish(app, &installed)?;
    registry::record(app, &installed);
    if app.is_font() {
        say!("  La usarán los programas que se abran desde ahora");
    } else {
        review(app, &system::read(&installed.program)?, false);
    }
    Ok(installed)
}

/// Places the download in `folder` and returns the path of the program inside it.
fn unpack(app: &App, asset: &Asset, data: Vec<u8>, folder: &str) -> Result<String> {
    let name = app.program.unwrap_or_default();
    system::create_folder(folder)?;
    if app.is_font() {
        let (font, missing) = icons::convert(&data).ok_or("lo bajado no es una letra de iconos")?;
        if !missing.is_empty() {
            say!("  Aviso: ya no trae estos iconos: {}", missing.join(", "));
        }
        system::write(&alloc::format!("{folder}\\{name}"), &font)?;
        return Ok(name.to_string());
    }
    let file_name = asset.name.to_ascii_lowercase();
    let program = if file_name.ends_with(".zip") {
        let entries = zip::entries(&data)?;
        let items = entries.iter();
        let items = items.map(|entry| (&entry.path[..], entry.is_folder, entry.size));
        let (program, wanted) = select(app, items.collect(), folder)?;
        for (entry, _) in entries.iter().zip(wanted).filter(|(_, wanted)| *wanted) {
            let mut file = create_inside(folder, &entry.path)?;
            entry.extract(&data, |content| file.write(content))?;
        }
        program
    } else if file_name.ends_with(".7z") {
        let archive = sevenzip::open(&data, None).map_err(seven_problem)?;
        let path = |entry: &sevenzip::Entry| {
            let name = &entry.name;
            zip::safe_path(name)
                .ok_or_else(|| alloc::format!("el 7z lleva una ruta no válida: {name}"))
        };
        let paths = archive.entries.iter().map(path);
        let paths: Vec<_> = paths.collect::<core::result::Result<_, _>>()?;
        let items = paths.iter().zip(&archive.entries);
        let items = items.map(|(path, entry)| (&path[..], entry.is_folder, entry.size));
        let (program, wanted) = select(app, items.collect(), folder)?;
        let mut items = paths.iter().zip(wanted);
        let mut window = reserve(1 << 18)?;
        window.resize(1 << 18, 0);
        let done = archive.visit(&data, |_, content| -> core::result::Result<(), Problem> {
            let Some((path, true)) = items.next() else {
                return Ok(());
            };
            let mut file = create_inside(folder, path)?;
            loop {
                match content.read(&mut window)? {
                    0 => return Ok(()),
                    size => file.write(&window[..size])?,
                }
            }
        });
        done.map_err(|problem| problem.0)?;
        program
    } else if file_name.ends_with(".tar.gz") {
        // It is read twice: the first time, to find out what there is.
        let mut entries = Vec::new();
        tar::read(&data, |part| {
            if let tar::Part::File(path, size) = part {
                entries.push((path, size));
            }
            Ok(())
        })?;
        let items = entries.iter().map(|(path, size)| (&path[..], false, *size));
        let (program, wanted) = select(app, items.collect(), folder)?;
        let mut wanted = wanted.into_iter();
        let mut current = None;
        tar::read(&data, |part| match (part, &mut current) {
            (tar::Part::File(path, _), _) => {
                current = match wanted.next() {
                    Some(true) => Some(create_inside(folder, &path)?),
                    _ => None,
                };
                Ok(())
            }
            (tar::Part::Content(content), Some(file)) => file.write(content),
            (tar::Part::Content(_), None) => Ok(()),
        })?;
        program
    } else {
        system::write(&alloc::format!("{folder}\\{name}"), &data)?;
        name.to_string()
    };
    // One that has the version in its name is always installed with the same one.
    let program = match app.published.is_some() || app.listed.is_some_and(|app| app.is_named) {
        true => {
            let fixed = commands::beside(&program, name);
            let [from, to] = [&program, &fixed].map(|path| alloc::format!("{folder}\\{path}"));
            if from != to {
                system::rename(&from, &to)?;
            }
            fixed
        }
        false => program,
    };
    // The download is no longer needed, and the program may be just as large.
    drop(data);
    check_program(&system::read(&alloc::format!("{folder}\\{program}"))?)?;
    Ok(program)
}

/// From what is in a ZIP, a 7z or a tar (path, whether it is a folder and its size), says which one
/// is the program and which files have to be extracted. It already creates the folders.
fn select(app: &App, items: Vec<(&str, bool, usize)>, folder: &str) -> Result<(String, Vec<bool>)> {
    let mut files = items.iter().filter(|item| !item.1).map(|item| item.0);
    let main = match app.listed {
        Some(listed) => {
            rustyard::main_program(app.program.unwrap_or_default(), listed.is_named, files)
        }
        None => files.find(|path| app.is_main(path)),
    };
    let main = main.ok_or_else(|| {
        let name = app.published.or(app.program.ok()).unwrap_or_default();
        alloc::format!("lo bajado no trae {name}")
    })?;
    let others = app.libraries().skip(1);
    let others: Vec<_> = others.map(|name| commands::beside(main, name)).collect();
    if let Some(missing) = others
        .iter()
        .find(|other| !items.iter().any(|(path, ..)| path == other))
    {
        return Err(alloc::format!("lo bajado no trae {missing}").into());
    }
    let (mut wanted, mut used) = (Vec::new(), 0);
    for &(path, is_folder, size) in &items {
        // What accompanies a library is not needed.
        let extra = app.library.is_some() || commands::is_repeated(app, path);
        let inside = !extra || path == main || others.iter().any(|other| other == path);
        if inside && is_folder {
            system::create_folder(&alloc::format!("{folder}\\{path}"))?;
        } else if inside {
            used += size.next_multiple_of(4096);
        }
        wanted.push(inside && !is_folder);
    }
    check_space(&store::root(), used)?;
    Ok((main.to_string(), wanted))
}

/// Creates a file, and whatever folders are needed to reach it.
fn create_inside(folder: &str, path: &str) -> Result<system::NewFile> {
    let path = alloc::format!("{folder}\\{path}");
    if let Some((parent, _)) = path.rsplit_once('\\') {
        system::create_folder(parent)?;
    }
    system::NewFile::create(&path)
}

fn check_program(data: &[u8]) -> Result {
    match pe::is_program(data) {
        true => Ok(()),
        false => Err("lo que se ha bajado no es un programa de Windows de 64 bits".into()),
    }
}

fn check_space(folder: &str, needed: usize) -> Result {
    let free = system::free_space(folder)? as usize;
    if free < needed {
        let (needed, free) = (megabytes(needed), megabytes(free));
        return Err(alloc::format!("no cabe: hacen falta {needed} y quedan {free}").into());
    }
    Ok(())
}

/// Reports what the system lacks to run a program: a summary, or everything, DLL by DLL.
fn review(app: &App, program: &[u8], everything: bool) {
    const SHOWN: usize = 12;
    let Some(missing) = pe::missing(program, &store::folder(app)) else {
        say!("  No se ha podido comprobar si este sistema puede ejecutarla");
        return;
    };
    let (late, missing): (Vec<_>, Vec<_>) = missing.into_iter().partition(|library| library.late);
    let show = |libraries: Vec<pe::Missing>| {
        for library in libraries {
            let state = if library.absent { " (entera)" } else { "" };
            say!(
                "    {}{state}: {}",
                library.library,
                library.symbols.join(", ")
            );
        }
    };
    let is_complete = missing.is_empty();
    if is_complete && pe::is_packed(program) {
        say!("  Está comprimida con UPX: no se sabe si tiene todo lo que pide para arrancar");
        return;
    }
    if is_complete {
        say!("  Este sistema tiene todo lo que pide para arrancar");
    }
    if everything {
        if !is_complete {
            say!("  A este sistema le falta, de cada DLL:");
            show(missing);
        }
        if !late.is_empty() {
            say!("  Y para lo que no usa hasta más tarde, y puede que nunca:");
            show(late);
        }
        return;
    }
    if is_complete {
        return;
    }
    let mut names = Vec::new();
    for library in missing {
        match library.absent {
            true => names.push(library.library),
            false => names.extend(library.symbols),
        }
    }
    let missing = names;
    let shown = missing.len().min(SHOWN);
    say!(
        "  Aún puede no funcionar: a este sistema le faltan {}:",
        missing.len()
    );
    say!("    {}", missing[..shown].join(", "));
    if missing.len() > shown {
        say!("    y {} más", missing.len() - shown);
    }
}

fn all_installed() -> Vec<(App, Installed)> {
    let installed = |app| Some((app, store::installed(&app)?));
    let apps = catalog::apps().chain(listing::installed());
    apps.filter_map(installed).collect()
}

fn news() -> Result {
    let installed = all_installed();
    if installed.is_empty() {
        say!("No hay apps instaladas.");
        return Ok(());
    }
    let client = Client::new()?;
    for (app, current) in installed {
        if let Some(reason) = listing::withdrawn(app.id, Some(&current.version)) {
            say!("{}: Rustyard ha retirado la que tienes: {reason}", app.id);
            continue;
        }
        match find(app.id).and_then(|app| latest(&client, &app)) {
            Ok(last) if last == current.version => say!("{}: {last}, al día", app.id),
            Ok(last) => say!("{}: {} -> {last}", app.id, current.version),
            Err(error) => say!("{}: {}", app.id, error.0),
        }
    }
    Ok(())
}

/// How the installed apps are, for another program: a line for each one, with its fields separated by
/// tabs. The ones up to date start with `=`, the ones with a new version with `+` and those that
/// have a problem with `!`.
fn pending() -> Result {
    let installed = all_installed();
    if installed.is_empty() {
        return Ok(());
    }
    let client = Client::new()?;
    for (app, current) in installed {
        if let Some(reason) = listing::withdrawn(app.id, Some(&current.version)) {
            say!("!\t{}\tRustyard ha retirado esta versión: {reason}", app.id);
            continue;
        }
        let last = find(app.id).and_then(|app| Ok((latest(&client, &app)?, app)));
        match last {
            Ok((last, _)) if last == current.version => say!("=\t{}\t{last}", app.id),
            Ok((last, app)) => {
                // The size and the date are only to be shown.
                let (size, date) = match release(&client, &app, Some(&last)) {
                    Ok(release) => (release.asset.size, release.date),
                    Err(_) => (0, String::new()),
                };
                let from = current.version;
                say!("+\t{}\t{from}\t{last}\t{size}\t{date}", app.id);
            }
            Err(error) => say!("!\t{}\t{}", app.id, error.0),
        }
    }
    Ok(())
}

fn update(names: &[&str]) -> Result {
    let everything: Vec<&str> = all_installed().iter().map(|(app, _)| app.id).collect();
    let names = if names.is_empty() {
        &everything[..]
    } else {
        names
    };
    if names.is_empty() {
        say!("No hay apps instaladas.");
        return Ok(());
    }
    let client = Client::new()?;
    each(names, |name| {
        let app = find(name)?;
        if store::installed(&app).is_none() {
            return Err("no está instalada".into());
        }
        install(&client, &app, None).map(drop)
    })
}
