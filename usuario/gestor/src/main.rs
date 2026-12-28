//! `gestor.exe`: baja apps de sus repositorios oficiales en GitHub, las instala en
//! `C:\Apps` y las mantiene al día.
//!
//! Solo usa `kernel32.dll` y `ws2_32.dll`, así que también funciona en Windows.

#![no_std]
#![no_main]

extern crate alloc;

mod catalog;
mod commands;
mod http;
mod icons;
mod json;
mod net;
mod pe;
mod seven;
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

/// Un texto para quien usa el gestor.
pub struct Error(String);

impl<T: core::fmt::Display> From<T> for Error {
    fn from(error: T) -> Self {
        Self(error.to_string())
    }
}

type Result<T = ()> = core::result::Result<T, Error>;

comun::runtime!();

const USAGE: &str = "\
Uso: gestor <orden>\r
\r
  lista [texto]            apps del catálogo, o las que contengan ese texto\r
  info <app>               de dónde sale y qué versión hay\r
  instalar <app>...        baja la última versión; con app@versión, esa\r
  ejecutar <app> [...]     la ejecuta, y la instala antes si hace falta\r
  novedades                qué apps instaladas tienen una versión nueva\r
  actualizar [app]...      pone al día esas apps, o todas las instaladas\r
  quitar <app>...          la borra del disco\r
  revisar <app>            qué le falta a este sistema para ejecutarla\r
\r
Para las del catálogo de Windows está winget.";

/// Reserva memoria sin detener el programa si no hay bastante.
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
    match (order, &names[..]) {
        ("lista", _) => list(rest.trim()),
        ("info", [name]) => information(name)?,
        ("instalar", [_, ..]) => {
            let client = Client::new()?;
            each(&names, |name| {
                let (name, version) = match name.split_once('@') {
                    Some((name, version)) => (name, Some(version)),
                    None => (name, None),
                };
                install(&client, &find(name)?, version).map(drop)
            })?;
        }
        ("ejecutar", [name, ..]) => {
            let app = find(name)?;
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
                None => install(&Client::new()?, &app, None)?,
            };
            return system::run(&installed.program, split_word(rest).1);
        }
        ("novedades", []) => news()?,
        ("actualizar", _) => update(&names)?,
        ("quitar", [_, ..]) => each(&names, |name| {
            let app = find(name)?;
            if !system::exists(&store::folder(&app)) {
                return Err(alloc::format!("{} no está instalada", app.id).into());
            }
            store::remove(&app)?;
            commands::withdraw(&app)?;
            say!("{}: quitada", app.id);
            Ok(())
        })?,
        ("revisar", [name]) => {
            let app = find(name)?;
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

/// Aplica una acción a varias apps, sin parar en la primera que falle.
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
    let missing = || {
        alloc::format!("{name} no está en el catálogo; «gestor lista» muestra lo que hay").into()
    };
    catalog::find(name).ok_or_else(missing)
}

/// Las apps que contienen ese texto.
fn list(text: &str) {
    let text = text.to_lowercase();
    let mut group = "";
    let mut count = 0;
    let mut absent = false;
    for app in catalog::apps() {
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
        say!("\r\nLas que están sin instalar no se pueden abrir todavía: gestor instalar <app>");
    }
}

/// Una versión publicada, con el archivo que toca bajar.
struct Release {
    version: String,
    date: String,
    asset: Asset,
}

struct Asset {
    name: String,
    url: String,
    size: usize,
    /// SHA-256 en hexadecimal; las versiones antiguas no lo tienen. De un archivo del código,
    /// el SHA-1 con el que lo guarda Git.
    hash: Option<String>,
}

/// La última versión de una app o, si no publica ninguna, el último cambio de lo que se baja.
fn latest(client: &Client, app: &App) -> Result<String> {
    match app.is_source() {
        true => client.latest_change(app.repository, app.asset),
        false => client.latest(app.repository),
    }
}

/// Un archivo del código de un proyecto, tal como estaba en un cambio.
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

/// El resumen de lo bajado: SHA-256, o el de Git si es un archivo del código.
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
    // La última se averigua sin gastar consultas, y lo que GitHub ya dijo de una
    // versión no hace falta volver a preguntarlo.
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

/// Una versión que se baja de la web de su autor, según la ficha de winget.
fn release_elsewhere(
    client: &Client,
    app: &App,
    place: Elsewhere,
    version: String,
) -> Result<Release> {
    // En GitHub puede llevar algo detrás, como «3.6.1rel».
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
            // Cada dirección lleva su suma en la línea siguiente.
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
    if let Some(installed) = store::installed(app) {
        let wanted = match version {
            Some(version) => version.to_string(),
            None => latest(client, app)?,
        };
        if installed.version == wanted {
            say!("{}: ya está la versión {wanted}", app.id);
            commands::publish(app, &installed)?;
            return Ok(installed);
        }
    }
    let release = release(client, app, version)?;
    let result = put(client, app, &release);
    if result.is_err() {
        // Quizá el autor ha cambiado el archivo: la próxima vez se pregunta de nuevo.
        store::forget(app, &release.version)?;
    }
    result
}

/// Baja y coloca una versión. Lo que hubiera antes no se toca hasta tenerlo todo
/// bajado y comprobado.
fn put(client: &Client, app: &App, release: &Release) -> Result<Installed> {
    let Release { version, asset, .. } = release;
    let root = store::root();
    system::create_folder(&root)?;
    check_space(&root, asset.size)?;

    print!("{} {version}: bajando {}", app.id, megabytes(asset.size));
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
        // Fuera de GitHub, la suma es lo único que dice que es el archivo revisado.
        None if domain.is_some() => return Err("no se sabe su SHA-256: no se instala".into()),
        None => say!("  Aviso: GitHub no publica el SHA-256 de este archivo"),
    }

    // Se prepara aparte, para no perder la versión anterior si algo falla.
    let folder = store::folder(app);
    let new = alloc::format!("{folder}.nueva");
    system::delete_folder_if_exists(&new)?;
    let prepared = unpack(app, asset, data, &new).and_then(|program| {
        store::record(app, &new, version, &asset.name, &hash, &program)?;
        store::remove(app)?;
        system::rename(&new, &folder)
    });
    if let Err(error) = prepared {
        let _ = system::delete_folder_if_exists(&new);
        return Err(error);
    }
    say!("  Instalada en {folder}");
    let installed = store::installed(app).ok_or("la instalación no ha quedado bien")?;
    commands::withdraw(app)?;
    commands::publish(app, &installed)?;
    if app.is_font() {
        say!("  La usarán los programas que se abran desde ahora");
    } else {
        review(app, &system::read(&installed.program)?, false);
    }
    Ok(installed)
}

/// Coloca lo bajado en `folder` y devuelve la ruta del programa dentro de ella.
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
        let archive = seven::open(&data)?;
        let items = archive.entries.iter();
        let items = items.map(|entry| (&entry.path[..], entry.is_folder, entry.size));
        let (program, wanted) = select(app, items.collect(), folder)?;
        let mut current = None;
        archive.extract(&data, &wanted, |entry, content| {
            if content.is_empty() {
                current = Some(create_inside(folder, &entry.path)?);
            }
            match &mut current {
                Some(file) => file.write(content),
                None => Ok(()),
            }
        })?;
        program
    } else if file_name.ends_with(".tar.gz") {
        // Se lee dos veces: la primera, para saber qué hay.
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
    // El que lleva la versión en el nombre se instala siempre con el mismo.
    let program = match app.published.is_some() {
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
    // Lo bajado ya no hace falta, y el programa puede ser igual de grande.
    drop(data);
    check_program(&system::read(&alloc::format!("{folder}\\{program}"))?)?;
    Ok(program)
}

/// De lo que hay en un ZIP, un 7z o un tar (ruta, si es una carpeta y lo que ocupa), dice cuál es el
/// programa y qué archivos hay que sacar. Crea ya las carpetas.
fn select(app: &App, items: Vec<(&str, bool, usize)>, folder: &str) -> Result<(String, Vec<bool>)> {
    let main = items
        .iter()
        .find(|(path, is_folder, _)| !is_folder && app.is_main(path));
    let &(main, ..) = main.ok_or_else(|| {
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
        // De una biblioteca no hace falta lo que la acompaña.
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

/// Crea un archivo, y las carpetas que hagan falta para llegar a él.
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

/// Avisa de lo que le falta al sistema para ejecutar un programa: un resumen, o todo,
/// DLL por DLL.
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
    catalog::apps().filter_map(installed).collect()
}

fn news() -> Result {
    let installed = all_installed();
    if installed.is_empty() {
        say!("No hay apps instaladas.");
        return Ok(());
    }
    let client = Client::new()?;
    for (app, current) in installed {
        match latest(&client, &app) {
            Ok(last) if last == current.version => say!("{}: {last}, al día", app.id),
            Ok(last) => say!("{}: {} -> {last}", app.id, current.version),
            Err(error) => say!("{}: {}", app.id, error.0),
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
