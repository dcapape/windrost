//! Control de los componentes ajenos: cuáles hay, qué versiones nuevas tienen y
//! cómo cambiarlos sin romper nada.

use crate::{Result, WINDOWS, read, root};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

// El mismo catálogo que lleva el gestor.
#[allow(dead_code)]
#[path = "../../usuario/gestor/src/catalog.rs"]
mod catalog;

const INVENTORY: &str = "componentes.txt";
const REPORT: &str = "COMPONENTES.md";
const LIMINE: &str = "https://github.com/limine-bootloader/limine";
const LIMINE_FILES: [&str; 3] = [
    "limine-bios.sys",
    "limine-bios-cd.bin",
    "limine-uefi-cd.bin",
];

pub const USAGE: &str = "\
Uso: cargo xtask componentes [orden]

  (sin orden)   regenera COMPONENTES.md con todo lo que se usa
  comprobar     falla si COMPONENTES.md no está al día
  preparar      baja la versión de Limine del inventario, si no está ya
  novedades     muestra qué componentes tienen una versión nueva
  actualizar [nombre [versión]]
                cambia ese componente, pasa todas las pruebas y, si alguna falla,
                lo deja como estaba. Sin nombre, todas las bibliotecas que tengan
                una versión compatible";

pub fn run(args: &[&str]) -> Result {
    match *args {
        [] => {
            fs::write(root().join(REPORT), report()?)?;
            println!("{REPORT} generado");
            Ok(())
        }
        ["comprobar"] => check(),
        ["preparar"] => prepare(),
        ["novedades"] => news(),
        ["actualizar"] => update_compatible(),
        ["actualizar", name] => update(name, None),
        ["actualizar", name, version] => update(name, Some(version)),
        _ => Err(USAGE.into()),
    }
}

struct Tool {
    name: String,
    version: String,
    origin: String,
    license: String,
    purpose: String,
}

struct Library {
    name: String,
    version: String,
    purpose: String,
}

fn text(name: &str) -> Result<String> {
    Ok(String::from_utf8(read(&root().join(name))?)?)
}

/// Líneas de una sección del inventario, separadas en campos.
fn section(name: &str) -> Result<Vec<Vec<String>>> {
    let inventory = text(INVENTORY)?;
    let start = format!("[{name}]");
    let lines = inventory.lines().skip_while(|line| *line != start).skip(1);
    Ok(lines
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split('|').map(|field| field.trim().into()).collect())
        .collect())
}

fn tools() -> Result<Vec<Tool>> {
    let tool = |fields: Vec<String>| match <[String; 5]>::try_from(fields) {
        Ok([name, version, origin, license, purpose]) => Ok(Tool {
            name,
            version,
            origin,
            license,
            purpose,
        }),
        Err(fields) => Err(format!("{INVENTORY}: línea incompleta: {fields:?}").into()),
    };
    section("Herramientas")?.into_iter().map(tool).collect()
}

/// Principio de la línea que fija la versión de una biblioteca en `Cargo.toml`.
fn pin(name: &str) -> String {
    format!("\n{name} = {{ version = \"=")
}

fn pinned(manifest: &str, name: &str) -> Option<String> {
    let (_, rest) = manifest.split_once(&pin(name))?;
    Some(rest.split_once('"')?.0.into())
}

/// Bibliotecas elegidas a propósito. Todas deben tener la versión fijada y decir
/// para qué están.
fn libraries() -> Result<Vec<Library>> {
    let manifest = text("Cargo.toml")?.replace('\r', "");
    let mut libraries = Vec::new();
    for fields in section("Bibliotecas")? {
        let [name, purpose] = <[String; 2]>::try_from(fields)
            .map_err(|fields| format!("{INVENTORY}: línea incompleta: {fields:?}"))?;
        let version = pinned(&manifest, &name)
            .ok_or_else(|| format!("Cargo.toml no fija la versión de {name} con «=»"))?;
        libraries.push(Library {
            name,
            version,
            purpose,
        });
    }
    let declared = manifest.split_once("[workspace.dependencies]");
    let declared = declared.map_or("", |(_, rest)| rest.split("\n[").next().unwrap_or(""));
    let names = declared.lines().filter(|line| !line.starts_with('#'));
    for name in names.filter_map(|line| Some(line.split_once(" = ")?.0)) {
        if !libraries.iter().any(|library| library.name == name) {
            return Err(format!("{name} está en Cargo.toml y falta en {INVENTORY}").into());
        }
    }
    Ok(libraries)
}

fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .current_dir(root())
        .output()
        .map_err(|e| format!("no se pudo ejecutar {name}: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{name} ha fallado:\n{error}").into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Todas las bibliotecas que acaban en algún paquete, con las que arrastran:
/// nombre, versión, licencia y origen.
fn compiled() -> Result<BTreeSet<[String; 4]>> {
    let mut result = BTreeSet::new();
    // El núcleo se compila para otro sistema: así se ve si llega a depender de algo.
    for target in [WINDOWS, "x86_64-unknown-none"] {
        let tree = output(Command::new(env!("CARGO")).args([
            "tree",
            "--locked",
            "--workspace",
            "--edges=normal,build",
            "--prefix=none",
            "--no-dedupe",
            "--target",
            target,
            "--format={p}|{l}|{r}",
        ]))?;
        for line in tree.lines() {
            let mut fields = line.split('|');
            let mut next = || fields.next().unwrap_or_default().trim();
            let (package, license, origin) = (next(), next(), next());
            // Los paquetes propios llevan detrás su carpeta.
            let own = package.contains(['/', '\\']);
            if let (false, Some((name, version))) = (own, package.split_once(" v")) {
                let version = version.split(' ').next().unwrap_or_default();
                // Algunos usan la barra con el significado de «OR».
                let license = license.replace(" / ", "/").replace('/', " OR ");
                let fields = [name, version, &license, origin];
                result.insert(fields.map(str::to_owned));
            }
        }
    }
    Ok(result)
}

fn report() -> Result<String> {
    let mut report = String::from(
        "# Componentes de mi-os\n\n\
         Todo lo ajeno que usa mi-os. Este archivo lo genera `cargo xtask componentes`: \
         no lo edites a mano.\n\n\
         - `cargo xtask componentes novedades` dice qué tiene una versión nueva.\n\
         - `cargo xtask componentes actualizar <nombre>` la cambia y pasa las pruebas; si \
         fallan, lo deja como estaba.\n\n\
         ## Herramientas\n\n\
         | Nombre | Versión | Licencia | Para qué |\n|---|---|---|---|\n",
    );
    for tool in tools()? {
        writeln!(
            report,
            "| [{}]({}) | {} | {} | {} |",
            tool.name, tool.origin, tool.version, tool.license, tool.purpose
        )?;
    }

    let direct = libraries()?;
    let compiled = compiled()?;
    write!(
        report,
        "\n## Bibliotecas elegidas\n\n\
         Solo las usa `gestor.exe`. El núcleo y las DLL no dependen de ninguna.\n\n\
         | Nombre | Versión | Licencia | Para qué |\n|---|---|---|---|\n"
    )?;
    let find = |library: &Library| {
        let same = |found: &&[String; 4]| found[0] == library.name && found[1] == library.version;
        compiled.iter().find(same)
    };
    for library in &direct {
        let [name, version, license, origin] = find(library)
            .ok_or_else(|| format!("{} {} no se usa", library.name, library.version))?;
        let purpose = &library.purpose;
        writeln!(
            report,
            "| [{name}]({origin}) | {version} | {license} | {purpose} |"
        )?;
    }

    let indirect: Vec<_> = compiled
        .iter()
        .filter(|found| !direct.iter().any(|library| library.name == found[0]))
        .collect();
    write!(
        report,
        "\n## Bibliotecas que traen las anteriores\n\n\
         Son {}, con la versión exacta fijada en `Cargo.lock`.\n\n\
         | Nombre | Versión | Licencia |\n|---|---|---|\n",
        indirect.len()
    )?;
    for [name, version, license, origin] in indirect {
        writeln!(report, "| [{name}]({origin}) | {version} | {license} |")?;
    }

    write!(
        report,
        "\n## Apps que instala el gestor\n\n\
         No van dentro de mi-os. `gestor instalar` baja la última versión del repositorio \
         oficial, y `gestor novedades` y `gestor actualizar` las mantienen al día.\n\n\
         | Nombre | Licencia | Para qué |\n|---|---|---|\n"
    )?;
    for app in catalog::apps().filter(|app| app.program.is_ok()) {
        let (id, repository) = (app.id, app.repository);
        let (license, purpose) = (app.license, app.purpose);
        writeln!(
            report,
            "| [{id}](https://github.com/{repository}) | {license} | {purpose} |"
        )?;
    }
    Ok(report)
}

/// Comprueba que lo que se usa es lo que dice el inventario.
pub fn check() -> Result {
    let current = text(REPORT).unwrap_or_default().replace('\r', "");
    if current != report()? {
        return Err(format!("{REPORT} no está al día: ejecuta «cargo xtask componentes»").into());
    }
    let limine = tool("limine")?;
    if !limine_is(&root().join("third_party/limine"), &limine.version)? {
        let version = limine.version;
        return Err(format!(
            "third_party/limine no es la {version}: ejecuta «cargo xtask componentes preparar»"
        )
        .into());
    }
    let rust = output(Command::new("rustc").arg("--version"))?;
    let installed = rust.split(' ').nth(1).unwrap_or_default();
    let expected = tool("rust")?.version;
    if installed != expected {
        println!("Aviso: el inventario dice Rust {expected} y está instalada la {installed}");
    }
    Ok(())
}

fn tool(name: &str) -> Result<Tool> {
    let found = tools()?.into_iter().find(|tool| tool.name == name);
    Ok(found.ok_or_else(|| format!("{name} no está en {INVENTORY}"))?)
}

/// Limine lleva dentro su versión.
fn limine_is(folder: &Path, version: &str) -> Result<bool> {
    let wanted = format!("Limine {version}");
    let data = read(&folder.join(LIMINE_FILES[0]))?;
    Ok(data
        .windows(wanted.len())
        .any(|part| part == wanted.as_bytes()))
}

// --- Versiones ---

/// Compara versiones según SemVer; una versión previa va antes que la definitiva.
fn compare(a: &str, b: &str) -> Ordering {
    let split = |version: &str| {
        let version = version.split('+').next().unwrap_or_default().to_owned();
        let (numbers, previous) = match version.split_once('-') {
            Some((numbers, previous)) => (numbers.to_owned(), Some(previous.to_owned())),
            None => (version, None),
        };
        let numbers: Vec<u64> = numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        (numbers, previous)
    };
    let ((a, a_previous), (b, b_previous)) = (split(a), split(b));
    a.cmp(&b).then_with(|| match (a_previous, b_previous) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => compare_previous(&a, &b),
    })
}

fn compare_previous(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.split('.'), b.split('.'));
    loop {
        let order = match (a.next(), b.next()) {
            (None, None) => return Ordering::Equal,
            (None, _) => Ordering::Less,
            (_, None) => Ordering::Greater,
            (Some(a), Some(b)) => match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                (Ok(_), _) => Ordering::Less,
                (_, Ok(_)) => Ordering::Greater,
                _ => a.cmp(b),
            },
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Según SemVer no debería romper nada: mismo primer número que no sea cero.
fn is_compatible(from: &str, to: &str) -> bool {
    let key = |version: &str| {
        let numbers = version.split(['-', '+']).next().unwrap_or_default();
        let numbers: Vec<u64> = numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect();
        let first = numbers.iter().position(|&n| n != 0);
        numbers[..first.map_or(numbers.len(), |first| first + 1)].to_vec()
    };
    // Una versión previa no promete compatibilidad con la siguiente.
    !from.contains('-') && key(from) == key(to)
}

fn fetch(url: &str) -> Result<String> {
    output(Command::new("curl").args(["-sSfL", "-m", "30", "-A", "xtask/1.0", url]))
}

/// Versiones publicadas de una biblioteca, sin las retiradas.
fn published(name: &str) -> Result<Vec<String>> {
    let folder = match name.len() {
        1 | 2 => name.len().to_string(),
        3 => format!("3/{}", &name[..1]),
        _ => format!("{}/{}", &name[..2], &name[2..4]),
    };
    let index = fetch(&format!("https://index.crates.io/{folder}/{name}"))?;
    let version = |line: &str| {
        let (_, rest) = line.split_once("\"vers\":\"")?;
        let yanked = line.contains("\"yanked\":true");
        (!yanked).then(|| rest.split('"').next().unwrap_or_default().to_owned())
    };
    Ok(index.lines().filter_map(version).collect())
}

/// La más nueva que sirve en lugar de `current`. Las versiones previas solo se
/// tienen en cuenta si ya se usa una.
fn newest(versions: &[String], current: &str, only_compatible: bool) -> Option<String> {
    let previous = current.contains('-');
    versions
        .iter()
        .filter(|version| previous || !version.contains('-'))
        .filter(|version| !only_compatible || is_compatible(current, version))
        .filter(|version| compare(version, current) == Ordering::Greater)
        .max_by(|a, b| compare(a, b))
        .cloned()
}

fn latest_limine() -> Result<String> {
    let page = format!("{LIMINE}/releases/latest");
    let mut command = Command::new("curl");
    command.args([
        "-sSf",
        "-m",
        "30",
        "-A",
        "xtask/1.0",
        "-o",
        "-",
        "-I",
        &page,
    ]);
    let headers = output(&mut command)?;
    let version = headers.split_once("/releases/tag/v").map(|(_, rest)| rest);
    let version = version.and_then(|rest| rest.split_whitespace().next());
    Ok(version
        .ok_or("no se puede saber la última versión de Limine")?
        .into())
}

fn news() -> Result {
    let libraries = libraries()?;
    let (limine, rust, found) = thread::scope(|s| {
        let limine = s.spawn(|| latest_limine().map_err(|e| e.to_string()));
        let rust = s.spawn(|| {
            let mut command = Command::new("rustup");
            command.arg("check");
            // Termina con otro código cuando hay novedades.
            let text = command.output().map_err(|e| e.to_string())?.stdout;
            Ok::<_, String>(String::from_utf8_lossy(&text).into_owned())
        });
        let queries: Vec<_> = libraries
            .iter()
            .map(|library| s.spawn(|| published(&library.name).map_err(|e| e.to_string())))
            .collect();
        let found: Vec<_> = queries.into_iter().map(|q| q.join().unwrap()).collect();
        (limine.join().unwrap(), rust.join().unwrap(), found)
    });

    let current = tool("limine")?.version;
    match limine {
        Ok(last) if compare(&last, &current) == Ordering::Greater => {
            let big = if is_compatible(&current, &last) {
                ""
            } else {
                BIG_CHANGE
            };
            println!("limine: {current} -> {last}{big}");
        }
        Ok(_) => println!("limine: {current}, al día"),
        Err(error) => println!("limine: {error}"),
    }
    let used = tool("rust")?.version;
    let rust = rust.unwrap_or_else(|error| error);
    match rust.lines().find(|line| line.starts_with("stable-")) {
        Some(line) => {
            let (_, state) = line.split_once(" - ").unwrap_or(("", line));
            println!("rust: el inventario dice {used}; rustup: {state}");
        }
        None => println!("rust: {used}; rustup no responde"),
    }
    for (library, versions) in libraries.iter().zip(found) {
        let (name, current) = (&library.name, &library.version);
        match versions {
            Err(error) => println!("{name}: {error}"),
            Ok(versions) => match (
                newest(&versions, current, true),
                newest(&versions, current, false),
            ) {
                (None, None) => println!("{name}: {current}, al día"),
                (Some(near), far) if far.as_ref() == Some(&near) => {
                    println!("{name}: {current} -> {near}");
                }
                (near, Some(far)) => {
                    let near = near.map_or(String::new(), |near| format!("{near}, o "));
                    println!("{name}: {current} -> {near}{far}{BIG_CHANGE}");
                }
                (Some(_), None) => unreachable!("una compatible también es la más nueva"),
            },
        }
    }

    // `cargo update` no toca las fijadas: esto son las que ellas arrastran.
    let mut command = Command::new(env!("CARGO"));
    command.current_dir(root()).args(["update", "--dry-run"]);
    let changes = String::from_utf8_lossy(&command.output()?.stderr).into_owned();
    let changes: Vec<_> = changes
        .lines()
        .filter(|line| line.contains(" -> "))
        .map(str::trim)
        .collect();
    println!(
        "Bibliotecas indirectas con versión nueva: {}",
        changes.len()
    );
    changes.iter().for_each(|change| println!("  {change}"));
    println!("Las apps se miran desde mi-os, con «gestor novedades».");
    Ok(())
}

const BIG_CHANGE: &str = " (cambio grande: puede pedir retocar código)";

// --- Actualización ---

/// Archivos que cambian al actualizar, para poder volver atrás.
struct Backup(Vec<(PathBuf, Vec<u8>)>);

impl Backup {
    fn new() -> Result<Self> {
        let names = ["Cargo.toml", "Cargo.lock", INVENTORY, REPORT];
        let limine = LIMINE_FILES.map(|name| format!("third_party/limine/{name}"));
        let names = names.map(str::to_owned).into_iter().chain(limine);
        let save = |name: String| {
            let path = root().join(name);
            Ok((path.clone(), read(&path)?))
        };
        names.map(save).collect::<Result<_>>().map(Self)
    }

    fn restore(&self) -> Result {
        for (path, data) in &self.0 {
            fs::write(path, data)?;
        }
        Ok(())
    }
}

/// Hace un cambio y pasa todas las pruebas. Si algo falla, lo deshace.
fn attempt(change: impl FnOnce() -> Result) -> Result {
    let backup = Backup::new()?;
    let result = change().and_then(|()| {
        fs::write(root().join(REPORT), report()?)?;
        crate::test(&[])
    });
    if let Err(error) = result {
        backup.restore()?;
        return Err(format!("{error}\nNo se acepta el cambio: todo queda como estaba").into());
    }
    println!("Cambio aceptado. Revísalo con «git diff» antes de guardarlo.");
    Ok(())
}

fn set_pin(name: &str, from: &str, to: &str) -> Result {
    let path = root().join("Cargo.toml");
    let manifest = text("Cargo.toml")?.replace('\r', "");
    let old = format!("{}{from}\"", pin(name));
    let new = format!("{}{to}\"", pin(name));
    println!("{name}: {from} -> {to}");
    Ok(fs::write(path, manifest.replacen(&old, &new, 1))?)
}

fn cargo_update(args: &[&str]) -> Result {
    let mut command = Command::new(env!("CARGO"));
    output(command.arg("update").args(args)).map(drop)
}

fn update(name: &str, version: Option<&str>) -> Result {
    if name == "limine" {
        let version = match version {
            Some(version) => version.to_owned(),
            None => latest_limine()?,
        };
        return update_limine(&version);
    }
    if name == "rust" {
        let text = "Rust es del equipo entero: actualízalo con «rustup update stable», pasa \
                    «cargo xtask test» y cambia la versión en componentes.txt";
        return Err(text.into());
    }
    let libraries = libraries()?;
    let library = libraries.iter().find(|library| library.name == name);
    let library = library.ok_or_else(|| format!("{name} no está en {INVENTORY}"))?;
    let current = &library.version;
    let versions = published(name)?;
    let next = match version {
        Some(version) if versions.iter().any(|known| known == version) => version.to_owned(),
        Some(version) => return Err(format!("{name} no tiene ninguna versión {version}").into()),
        None => match newest(&versions, current, false) {
            Some(next) => next,
            None => {
                println!("{name}: {current}, al día");
                return Ok(());
            }
        },
    };
    if next == *current {
        println!("{name}: ya es la {current}");
        return Ok(());
    }
    attempt(|| {
        set_pin(name, current, &next)?;
        // Solo cambia lo que haga falta para esa versión.
        cargo_update(&["--workspace"])
    })
}

fn update_compatible() -> Result {
    let mut changes = Vec::new();
    for Library { name, version, .. } in libraries()? {
        if let Some(next) = newest(&published(&name)?, &version, true) {
            changes.push((name, version, next));
        }
    }
    attempt(|| {
        for (name, from, to) in &changes {
            set_pin(name, from, to)?;
        }
        cargo_update(&[])
    })
}

/// Pone en `third_party` la versión de Limine del inventario, si no está ya.
fn prepare() -> Result {
    let version = tool("limine")?.version;
    let folder = root().join("third_party/limine");
    if folder.join(LIMINE_FILES[0]).exists() && limine_is(&folder, &version)? {
        println!("limine: ya está la {version}");
        return Ok(());
    }
    println!("limine: bajando la {version}");
    copy_limine(&download_limine(&version)?)
}

fn copy_limine(from: &Path) -> Result {
    let folder = root().join("third_party/limine");
    fs::create_dir_all(&folder)?;
    for name in LIMINE_FILES {
        fs::write(folder.join(name), read(&from.join(name))?)?;
    }
    Ok(())
}

fn update_limine(version: &str) -> Result {
    let current = tool("limine")?.version;
    if version == current {
        println!("limine: ya es la {current}");
        return Ok(());
    }
    println!("limine: {current} -> {version}");
    let folder = download_limine(version)?;
    attempt(|| {
        copy_limine(&folder)?;
        let old = format!("limine | {current} |");
        let inventory = text(INVENTORY)?;
        if !inventory.contains(&old) {
            return Err(format!("no encuentro «{old}» en {INVENTORY}").into());
        }
        let inventory = inventory.replacen(&old, &format!("limine | {version} |"), 1);
        Ok(fs::write(root().join(INVENTORY), inventory)?)
    })
}

/// Baja una versión y devuelve la carpeta donde están sus archivos.
fn download_limine(version: &str) -> Result<PathBuf> {
    let valid = |c: char| c.is_ascii_digit() || c == '.';
    if version.is_empty() || !version.chars().all(valid) {
        return Err("versión de Limine no válida".into());
    }
    let folder = root().join("target").join(format!("limine-{version}"));
    fs::create_dir_all(&folder)?;
    let archive = folder.join("limine-binary.zip");
    let url = format!("{LIMINE}/releases/download/v{version}/limine-binary.zip");
    let mut command = Command::new("curl");
    command.args(["-sSfL", "-m", "300", "-A", "xtask/1.0", "-o"]);
    output(command.arg(&archive).arg(url))?;
    // El `tar` de Windows también abre ZIP; el de Git, no.
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let tar = Path::new(&system).join(r"System32\tar.exe");
    output(
        Command::new(tar)
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&folder),
    )?;
    let inner = folder.join("limine-binary");
    let folder = if inner.is_dir() { inner } else { folder };
    if !limine_is(&folder, version)? {
        return Err(format!("lo que se ha bajado no es Limine {version}").into());
    }
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered() {
        let sorted = [
            "0.1.0-alpha",
            "0.1.0-pre.0",
            "0.1.0-pre.2",
            "0.1.0-pre.10",
            "0.1.0",
            "0.9.9",
            "0.10.0",
            "1.0.0",
            "1.0.12",
            "1.2.0",
        ];
        for pair in sorted.windows(2) {
            assert_eq!(compare(pair[0], pair[1]), Ordering::Less, "{pair:?}");
        }
        assert_eq!(compare("1.0.0+a", "1.0.0+b"), Ordering::Equal);
    }

    #[test]
    fn compatibility() {
        assert!(is_compatible("1.0.12", "1.4.0"));
        assert!(is_compatible("0.23.49", "0.23.60"));
        assert!(!is_compatible("0.23.49", "0.24.0"));
        assert!(!is_compatible("1.9.0", "2.0.0"));
        assert!(!is_compatible("0.1.0-pre.0", "0.1.0-pre.1"));
    }

    #[test]
    fn newest_version() {
        let versions = ["0.23.1", "0.23.9", "0.24.0", "0.25.0-dev.1"].map(str::to_owned);
        assert_eq!(newest(&versions, "0.23.1", true).as_deref(), Some("0.23.9"));
        assert_eq!(
            newest(&versions, "0.23.1", false).as_deref(),
            Some("0.24.0")
        );
        assert_eq!(newest(&versions, "0.24.0", false), None);
        let previous = newest(&versions, "0.24.0-dev.0", false);
        assert_eq!(previous.as_deref(), Some("0.25.0-dev.1"));
    }

    #[test]
    fn catalog_is_complete() {
        let apps: Vec<_> = catalog::apps().collect();
        let lines = include_str!("../../usuario/gestor/catalogo.txt").lines();
        let count = lines.filter(|line| line.contains(" | ") && !line.starts_with('#'));
        assert_eq!(apps.len(), count.count(), "hay líneas incompletas");
        let ids: BTreeSet<_> = apps.iter().map(|app| app.id).collect();
        assert_eq!(ids.len(), apps.len(), "hay nombres repetidos");
        for app in &apps {
            assert_eq!(app.repository.split('/').count(), 2, "{}", app.id);
            assert!(
                !app.license.is_empty() && !app.purpose.is_empty(),
                "{}",
                app.id
            );
        }
        assert_eq!(catalog::find("RG").map(|app| app.id), Some("ripgrep"));
    }

    fn chosen(id: &str, names: &[&str]) -> Option<String> {
        let app = catalog::find(id).unwrap();
        let index = catalog::choose(&app, names.iter().copied())?;
        Some(names[index].into())
    }

    /// Con los nombres reales de algunas versiones publicadas.
    #[test]
    fn right_file_is_chosen() {
        let ripgrep = [
            "ripgrep-16.0.0-aarch64-pc-windows-msvc.zip",
            "ripgrep-16.0.0-i686-pc-windows-msvc.zip",
            "ripgrep-16.0.0-x86_64-apple-darwin.tar.gz",
            "ripgrep-16.0.0-x86_64-pc-windows-gnu.zip",
            "ripgrep-16.0.0-x86_64-pc-windows-msvc.zip",
            "ripgrep-16.0.0-x86_64-pc-windows-msvc.zip.sha256",
        ];
        assert_eq!(chosen("ripgrep", &ripgrep).as_deref(), Some(ripgrep[4]));
        assert_eq!(chosen("ripgrep", &ripgrep[..3]), None);
        let edit = [
            "edit-2.1.0-x86_64-windows-setup.exe",
            "edit-2.1.0-x86_64-windows.zip",
        ];
        assert_eq!(chosen("edit", &edit).as_deref(), Some(edit[1]));
        let zellij = [
            "zellij-no-web-x86_64-pc-windows-msvc.zip",
            "zellij-x86_64-pc-windows-msvc-installer.msi",
            "zellij-x86_64-pc-windows-msvc.zip",
        ];
        assert_eq!(chosen("zellij", &zellij).as_deref(), Some(zellij[2]));
        let argus = ["Argus_0.9.2_x64-setup.exe", "Argus_0.9.2_x64.exe"];
        assert_eq!(chosen("argus", &argus).as_deref(), Some(argus[1]));
    }
}
