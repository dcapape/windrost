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
/// Las fuentes, con los archivos que se usan de cada una y su licencia.
const FONTS: [(&str, &[&str]); 4] = [
    ("selawik", &["selawk.ttf", "selawkb.ttf", "LICENSE.txt"]),
    (
        "cousine",
        &["Cousine-Regular.ttf", "Cousine-Bold.ttf", "OFL.txt"],
    ),
    (
        "notosanssymbols2",
        &["NotoSansSymbols2-Regular.ttf", "OFL.txt"],
    ),
    ("notosanssymbols", &["NotoSansSymbols[wght].ttf", "OFL.txt"]),
];
/// Las órdenes de Unix, que vienen con mi-os.
const COREUTILS: &str = "https://github.com/uutils/coreutils";
const COREUTILS_FILES: [&str; 2] = ["coreutils.exe", "LICENSE"];
/// El bloc de notas, que también viene con mi-os.
const NOTEPAD: &str = "https://github.com/claudehenchoz/notepad0";
const NOTEPAD_FILES: [&str; 2] = ["notepad0.exe", "LICENSE"];
/// Y el administrador de tareas.
const TASKS: &str = "https://github.com/aufkrawall/taskman";
const TASKS_FILES: [&str; 2] = ["taskman.exe", "LICENSE"];
/// Y el que instala programas del catálogo de Windows.
const PINGET: &str = "https://github.com/Devolutions/pinget";
const PINGET_FILES: [&str; 2] = ["pinget.exe", "LICENSE"];
/// Y el escritorio. Se compila aquí, con unos cambios para mi-os que van al lado.
const DESKTOP: &str = "https://github.com/Alttrest/RustShell";
const DESKTOP_NAME: &str = "rustshell";
const DESKTOP_PATCH: &str = "rustshell.patch";
const DESKTOP_FILES: [&str; 3] = ["rust-shell.exe", "LICENSE", DESKTOP_PATCH];
/// Y la letra de la que salen los iconos, que no publica versiones.
const ICONS: &str = "https://github.com/microsoft/fluentui-system-icons";
const ICONS_NAME: &str = "iconos";
const ICONS_FILES: [&str; 2] = ["FluentSystemIcons-Regular.ttf", "LICENSE"];
/// Y la tienda de programas hechos en Rust. La compila con cambios para mi-os, cada vez que sale
/// una versión, la rama `mi-os` de esta copia.
const RUSTYARD: &str = "https://github.com/dcapape/rustyard";
const RUSTYARD_SOURCE: &str = "https://github.com/rustyardorg/rustyard";
const RUSTYARD_FILES: [&str; 2] = ["rustyard.exe", "LICENSE"];
/// Al lado de cada fuente y de los programas ajenos, la versión que se bajó.
const FONT_VERSION: &str = "version.txt";
const SELAWIK: &str = "https://github.com/microsoft/Selawik";
const GOOGLE_FONTS: &str = "https://github.com/google/fonts";
/// De aquí sale Mesa ya compilada: ellos solo publican el código. De todo lo que hay se usan
/// las dos partes que dibujan con la CPU: llvmpipe para OpenGL y lavapipe para Vulkan.
const MESA: &str = "https://github.com/mmozeiko/build-mesa";
const MESA_SOURCE: &str = "https://gitlab.freedesktop.org/mesa/mesa";
const MESA_FILES: [&str; 2] = ["opengl32.dll", "LICENSE.txt"];
const LAVAPIPE_FILES: [&str; 2] = ["vulkan_lvp.dll", "LICENSE.txt"];
/// Direct3D, convertido en Vulkan.
const DXVK: &str = "https://github.com/doitsujin/dxvk";
const DXVK_FILES: [&str; 6] = [
    "d3d8.dll",
    "d3d9.dll",
    "d3d10core.dll",
    "d3d11.dll",
    "dxgi.dll",
    "LICENSE.txt",
];
/// Donde GitHub sirve los archivos sueltos de un repositorio.
const RAW: &str = "https://raw.githubusercontent.com";

pub const USAGE: &str = "\
Uso: cargo xtask componentes [orden]

  (sin orden)   regenera COMPONENTES.md con todo lo que se usa
  comprobar     falla si COMPONENTES.md no está al día
  preparar      baja Limine, las fuentes, coreutils, notepad0, taskman, Pinget,
                Rustyard, Mesa, lavapipe y DXVK, si no están ya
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

/// Lo que no son bibliotecas de Rust: las secciones «Herramientas» y «Fuentes».
fn tools(name: &str) -> Result<Vec<Tool>> {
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
    section(name)?.into_iter().map(tool).collect()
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

/// Algunas versiones llevan detrás, tras un «+», un dato que no cuenta al compararlas.
fn without_metadata(version: &str) -> &str {
    version.split('+').next().unwrap_or(version)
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
         fallan, lo deja como estaba.\n",
    );
    for name in ["Herramientas", "Fuentes"] {
        write!(
            report,
            "\n## {name}\n\n\
             | Nombre | Versión | Licencia | Para qué |\n|---|---|---|---|\n"
        )?;
        for tool in tools(name)? {
            writeln!(
                report,
                "| [{}]({}) | {} | {} | {} |",
                tool.name, tool.origin, tool.version, tool.license, tool.purpose
            )?;
        }
    }

    let direct = libraries()?;
    let compiled = compiled()?;
    write!(
        report,
        "\n## Bibliotecas elegidas\n\n\
         `fontdue` dibuja las letras: al compilar, las de la consola, y dentro de `gdi32.dll`, \
         las de las ventanas. `ttf-parser` lee las fuentes en `dwrite.dll`. `libm`, \
         `tiny-skia-path`, `weezl` y `zune-jpeg` son de `gdiplus.dll`. `puressh` trae `scp.exe`, `ash` solo la usa `vulkan.exe`, y las \
         demás, `gestor.exe` y, para comprobar certificados, `crypt32.dll`.\n\n\
         | Nombre | Versión | Licencia | Para qué |\n|---|---|---|---|\n"
    )?;
    let find = |library: &Library| {
        let same = |found: &&[String; 4]| {
            found[0] == library.name && without_metadata(&found[1]) == library.version
        };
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
    for (name, _) in pinned_files() {
        let version = tool(name)?.version;
        if !font_is(&font_folder(name), name, &version) {
            return Err(format!(
                "third_party/{name} no es la {version}: ejecuta «cargo xtask componentes preparar»"
            )
            .into());
        }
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
    let mut all = tools("Herramientas")?;
    all.extend(tools("Fuentes")?);
    let found = all.into_iter().find(|tool| tool.name == name);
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

/// Lo que se baja y lleva al lado su versión: las fuentes y los programas ajenos.
fn pinned_files() -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
    let mesa: (_, &'static [_]) = ("mesa", &MESA_FILES);
    let lavapipe: (_, &'static [_]) = ("lavapipe", &LAVAPIPE_FILES);
    let dxvk: (_, &'static [_]) = ("dxvk", &DXVK_FILES);
    let coreutils: (_, &'static [_]) = ("coreutils", &COREUTILS_FILES);
    let notepad: (_, &'static [_]) = ("notepad0", &NOTEPAD_FILES);
    let tasks: (_, &'static [_]) = ("taskman", &TASKS_FILES);
    let pinget: (_, &'static [_]) = ("pinget", &PINGET_FILES);
    let rustyard: (_, &'static [_]) = ("rustyard", &RUSTYARD_FILES);
    let desktop: (_, &'static [_]) = (DESKTOP_NAME, &DESKTOP_FILES);
    let icons: (_, &'static [_]) = (ICONS_NAME, &ICONS_FILES);
    let programs = [coreutils, notepad, tasks, pinget, rustyard, desktop];
    FONTS
        .into_iter()
        .chain([icons, mesa, lavapipe, dxvk])
        .chain(programs)
}

/// `coreutils.exe` y su licencia.
pub fn coreutils() -> [PathBuf; 2] {
    COREUTILS_FILES.map(|file| font_folder("coreutils").join(file))
}

/// `notepad0.exe`, su licencia y de dónde sale su código, que la GPL pide decir.
pub fn notepad() -> Result<([PathBuf; 2], String)> {
    let version = tool("notepad0")?.version;
    let files = NOTEPAD_FILES.map(|file| font_folder("notepad0").join(file));
    let origin = format!(
        "Notepad Zero {version}, sin cambios. Es software libre, con la licencia GPL, versión 3 \
         o posterior (LICENSE.txt).\r\nSu código fuente: {NOTEPAD}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// `taskman.exe`, su licencia y de dónde sale.
pub fn tasks() -> Result<([PathBuf; 2], String)> {
    let version = tool("taskman")?.version;
    let files = TASKS_FILES.map(|file| font_folder("taskman").join(file));
    let origin = format!(
        "TRusty Task Man {version}, sin cambios, con la licencia MIT (LICENSE.txt).\r\n\
         Su código fuente: {TASKS}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// `pinget.exe`, su licencia y de dónde sale.
pub fn pinget() -> Result<([PathBuf; 2], String)> {
    let version = tool("pinget")?.version;
    let files = PINGET_FILES.map(|file| font_folder("pinget").join(file));
    let origin = format!(
        "Pinget {version}, sin cambios, con la licencia MIT (LICENSE.txt).\r\n\
         Su código fuente: {PINGET}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// La letra de iconos tal como se publica, y su licencia.
pub fn icons() -> [PathBuf; 2] {
    ICONS_FILES.map(|file| font_folder(ICONS_NAME).join(file))
}

/// `rust-shell.exe`, su licencia y de dónde sale.
pub fn desktop() -> Result<([PathBuf; 2], String)> {
    let version = tool(DESKTOP_NAME)?.version;
    let folder = font_folder(DESKTOP_NAME);
    let is_current = font_is(&folder, DESKTOP_NAME, &version) && has_patch(&folder)?;
    if !is_current {
        let order = "cargo xtask componentes preparar";
        return Err(format!("el escritorio no está al día: ejecuta «{order}»").into());
    }
    let origin = format!(
        "RustShell, con cambios para mi-os, y con la licencia MIT (LICENSE.txt).\r\n\
         Su código fuente: {DESKTOP}/tree/{version}\r\n\
         Los cambios están en xtask/parches/{DESKTOP_PATCH}, en el código de mi-os.\r\n"
    );
    let [program, license, _] = DESKTOP_FILES.map(|file| folder.join(file));
    Ok(([program, license], origin))
}

fn desktop_patch() -> PathBuf {
    root().join("xtask/parches").join(DESKTOP_PATCH)
}

/// Si el escritorio se compiló con los cambios de ahora.
fn has_patch(folder: &Path) -> Result<bool> {
    let used = fs::read(folder.join(DESKTOP_PATCH)).unwrap_or_default();
    Ok(used == read(&desktop_patch())?)
}

/// Baja el código del escritorio, le aplica los cambios y lo compila en `folder`.
fn build_desktop(folder: &Path, version: &str) -> Result {
    let archive = folder.join("codigo.zip");
    save(&format!("{DESKTOP}/archive/{version}.zip"), &archive)?;
    let source = folder.join("codigo");
    // Sin lo que dejara otra vez a medias, sobre lo que no se podrían aplicar.
    if source.exists() {
        fs::remove_dir_all(&source)?;
    }
    fs::create_dir(&source)?;
    extract(&archive, &source)?;
    let inner = fs::read_dir(&source)?.next();
    let inner = inner.ok_or("el código del escritorio está vacío")??.path();
    let run = |command: &mut Command, what: &str| -> Result {
        if !command.current_dir(&inner).status()?.success() {
            return Err(format!("no se puede {what} el escritorio").into());
        }
        Ok(())
    };
    let mut apply = Command::new("git");
    // Esa carpeta no es de este repositorio, aunque esté dentro.
    apply.env("GIT_CEILING_DIRECTORIES", &source);
    apply.args(["apply", "--whitespace=nowarn"]);
    run(apply.arg(desktop_patch()), "cambiar")?;
    let target = folder.join("compilado");
    let dlltool = format!("-Cdlltool={}", std::env::current_exe()?.display());
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .args(["build", "--release", "--locked", "--quiet"])
        .args(["--target", WINDOWS])
        .arg("--target-dir")
        .arg(&target)
        // Los avisos son de su autor.
        .env(
            "CARGO_ENCODED_RUSTFLAGS",
            format!("{dlltool}\x1F-Awarnings"),
        );
    run(&mut cargo, "compilar")?;
    let program = target.join(WINDOWS).join("release").join(DESKTOP_FILES[0]);
    fs::copy(program, folder.join(DESKTOP_FILES[0]))?;
    fs::copy(inner.join(DESKTOP_FILES[1]), folder.join(DESKTOP_FILES[1]))?;
    fs::copy(desktop_patch(), folder.join(DESKTOP_PATCH))?;
    Ok(())
}

/// `rustyard.exe`, su licencia y de dónde sale.
pub fn rustyard() -> Result<([PathBuf; 2], String)> {
    let version = tool("rustyard")?.version;
    let files = RUSTYARD_FILES.map(|file| font_folder("rustyard").join(file));
    let official = version.split('-').next().unwrap_or_default();
    let origin = format!(
        "Rustyard {version}, con cambios para mi-os, y con la licencia MIT (LICENSE.txt).\r\n\
         Su código fuente: {RUSTYARD_SOURCE}/tree/v{official}\r\n\
         Los cambios, y cómo se compila: {RUSTYARD}/tree/v{version}\r\n"
    );
    Ok((files, origin))
}

/// Unas DLL ajenas para dibujar en 3D.
pub struct Graphics {
    /// Su carpeta dentro de `C:\Windows`, con la licencia y el origen.
    pub folder: &'static str,
    pub libraries: Vec<PathBuf>,
    pub license: PathBuf,
    pub origin: String,
}

impl Graphics {
    /// La licencia es el último de los archivos.
    fn new(folder: &'static str, name: &str, files: &[&str], origin: String) -> Self {
        let mut libraries: Vec<_> = files.iter().map(|f| font_folder(name).join(f)).collect();
        let license = libraries.pop().expect("al menos la licencia");
        Self {
            folder,
            libraries,
            license,
            origin,
        }
    }
}

fn mesa_origin(what: &str, version: &str) -> String {
    format!(
        "{what} {version}, sin cambios, con la licencia MIT, y con LLVM dentro (LICENSE.txt).\r\n\
         Su código fuente: {MESA_SOURCE}/-/tree/mesa-{version}\r\n\
         Quién la ha compilado, y cómo: {MESA}/releases/tag/{version}\r\n"
    )
}

/// La `opengl32.dll` de Mesa.
pub fn mesa() -> Result<Graphics> {
    let origin = mesa_origin("Mesa", &tool("mesa")?.version);
    Ok(Graphics::new("Mesa", "mesa", &MESA_FILES, origin))
}

/// Lo que dibuja con Vulkan: lo usa la `vulkan-1.dll` de mi-os.
pub fn lavapipe() -> Result<Graphics> {
    let origin = mesa_origin("lavapipe, de Mesa", &tool("lavapipe")?.version);
    let files = &LAVAPIPE_FILES;
    Ok(Graphics::new("Lavapipe", "lavapipe", files, origin))
}

/// Las DLL de Direct3D.
pub fn dxvk() -> Result<Graphics> {
    let version = tool("dxvk")?.version;
    let origin = format!(
        "DXVK {version}, sin cambios, con la licencia zlib (LICENSE.txt).\r\n\
         Su código fuente: {DXVK}/tree/v{version}\r\n"
    );
    Ok(Graphics::new("DXVK", "dxvk", &DXVK_FILES, origin))
}

fn font_folder(name: &str) -> PathBuf {
    root().join("third_party").join(name)
}

/// Una fuente está si tiene todos sus archivos y son de esa versión.
fn font_is(folder: &Path, name: &str, version: &str) -> bool {
    let files = pinned_files().find(|font| font.0 == name);
    let installed = fs::read_to_string(folder.join(FONT_VERSION)).unwrap_or_default();
    installed.trim() == version
        && files.is_some_and(|font| font.1.iter().all(|file| folder.join(file).exists()))
}

/// Las fuentes en sí, sin las licencias: nombre y ruta. Van a `C:\\Windows\\Fonts`.
pub fn font_files() -> Vec<(&'static str, PathBuf)> {
    let files = |&(name, files): &(&'static str, &'static [&'static str])| {
        let fonts = files.iter().filter(|file| file.ends_with(".ttf"));
        fonts.map(move |&file| (file, font_folder(name).join(file)))
    };
    FONTS.iter().flat_map(files).collect()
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
        let version = rest.split('"').next().unwrap_or_default();
        (!yanked).then(|| without_metadata(version).to_owned())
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

/// Etiqueta de la última versión publicada en un repositorio de GitHub.
fn latest_release(repository: &str) -> Result<String> {
    let page = format!("{repository}/releases/latest");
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
    let version = headers.split_once("/releases/tag/").map(|(_, rest)| rest);
    let version = version.and_then(|rest| rest.split_whitespace().next());
    Ok(version
        .ok_or_else(|| format!("no se puede saber la última versión de {repository}"))?
        .into())
}

/// El principio del último cambio de una rama, o de una de sus carpetas.
fn latest_change(repository: &str, branch: &str) -> Result<String> {
    // Esta lista no gasta las consultas por hora de la API de GitHub.
    let changes = fetch(&format!("{repository}/commits/{branch}.atom"))?;
    let change = changes.split_once("Commit/").map(|(_, rest)| rest);
    let change = change.and_then(|rest| rest.get(..12));
    let error = || format!("GitHub no dice el último cambio de {repository}");
    Ok(change.ok_or_else(error)?.into())
}

/// Última versión de una herramienta o una fuente. Las de las letras de Google, el escritorio
/// y los iconos, que se publican sin número, son el principio del último cambio.
fn latest(name: &str) -> Result<String> {
    match name {
        "limine" => Ok(latest_release(LIMINE)?.trim_start_matches('v').into()),
        "selawik" => latest_release(SELAWIK),
        "coreutils" => latest_release(COREUTILS),
        "notepad0" => Ok(latest_release(NOTEPAD)?.trim_start_matches('v').into()),
        "taskman" => Ok(latest_release(TASKS)?.trim_start_matches('v').into()),
        "pinget" => Ok(latest_release(PINGET)?.trim_start_matches('v').into()),
        "rustyard" => Ok(latest_release(RUSTYARD)?.trim_start_matches('v').into()),
        "mesa" | "lavapipe" => latest_release(MESA),
        "dxvk" => Ok(latest_release(DXVK)?.trim_start_matches('v').into()),
        "cousine" | "notosanssymbols" | "notosanssymbols2" => {
            latest_change(GOOGLE_FONTS, &format!("main/ofl/{name}"))
        }
        DESKTOP_NAME => latest_change(DESKTOP, "main"),
        ICONS_NAME => latest_change(ICONS, &format!("main/fonts/{}", ICONS_FILES[0])),
        _ => Err(format!("no se sabe buscar versiones de {name}").into()),
    }
}

fn news() -> Result {
    let libraries = libraries()?;
    let (limine, fonts, rust, found) = thread::scope(|s| {
        let limine = s.spawn(|| latest("limine").map_err(|e| e.to_string()));
        let fonts: Vec<_> = pinned_files()
            .map(|(name, _)| s.spawn(move || latest(name).map_err(|e| e.to_string())))
            .collect();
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
        let fonts: Vec<_> = fonts.into_iter().map(|q| q.join().unwrap()).collect();
        (limine.join().unwrap(), fonts, rust.join().unwrap(), found)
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
    for ((name, _), last) in pinned_files().zip(fonts) {
        let current = tool(name)?.version;
        match last {
            Ok(last) if last != current => println!("{name}: {current} -> {last}"),
            Ok(_) => println!("{name}: {current}, al día"),
            Err(error) => println!("{name}: {error}"),
        }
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
        let fonts = FONTS.iter().flat_map(|(name, files)| {
            let files = files.iter().chain([&FONT_VERSION]);
            files.map(move |file| format!("third_party/{name}/{file}"))
        });
        let names = names.map(str::to_owned).into_iter();
        let names = names.chain(limine).chain(fonts);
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
    if name == "limine" || pinned_files().any(|font| font.0 == name) {
        let version = match version {
            Some(version) => version.to_owned(),
            None => latest(name)?,
        };
        return update_download(name, &version);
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

/// Pone en `third_party` las versiones del inventario de Limine, de las fuentes y de los
/// programas ajenos, si no están ya.
fn prepare() -> Result {
    for name in ["limine"]
        .into_iter()
        .chain(pinned_files().map(|font| font.0))
    {
        let version = tool(name)?.version;
        let folder = root().join("third_party").join(name);
        let ready = match name {
            "limine" => folder.join(LIMINE_FILES[0]).exists() && limine_is(&folder, &version)?,
            DESKTOP_NAME => font_is(&folder, name, &version) && has_patch(&folder)?,
            _ => font_is(&folder, name, &version),
        };
        if ready {
            println!("{name}: ya está la {version}");
            continue;
        }
        println!("{name}: bajando la {version}");
        install(name, &download(name, &version)?)?;
    }
    Ok(())
}

/// Copia a `third_party` lo que ha bajado `download`.
fn install(name: &str, from: &Path) -> Result {
    let folder = root().join("third_party").join(name);
    fs::create_dir_all(&folder)?;
    let font = pinned_files().find(|font| font.0 == name);
    let files = font.map_or(&LIMINE_FILES[..], |font| font.1);
    // La versión, lo último: si algo falla antes, se vuelve a bajar.
    for file in files.iter().chain(font.map(|_| &FONT_VERSION)) {
        fs::write(folder.join(file), read(&from.join(file))?)?;
    }
    Ok(())
}

fn update_download(name: &str, version: &str) -> Result {
    let current = tool(name)?.version;
    if version == current {
        println!("{name}: ya es la {current}");
        return Ok(());
    }
    println!("{name}: {current} -> {version}");
    let folder = download(name, version)?;
    attempt(|| {
        install(name, &folder)?;
        let old = format!("{name} | {current} |");
        let inventory = text(INVENTORY)?;
        if !inventory.contains(&old) {
            return Err(format!("no encuentro «{old}» en {INVENTORY}").into());
        }
        let inventory = inventory.replacen(&old, &format!("{name} | {version} |"), 1);
        Ok(fs::write(root().join(INVENTORY), inventory)?)
    })
}

/// Baja una versión y devuelve la carpeta donde están sus archivos.
fn download(name: &str, version: &str) -> Result<PathBuf> {
    let valid = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    if version.is_empty() || !version.chars().all(valid) {
        return Err(format!("versión de {name} no válida").into());
    }
    let folder = root().join("target").join(format!("{name}-{version}"));
    fs::create_dir_all(&folder)?;
    match name {
        "limine" => {
            let url = format!("{LIMINE}/releases/download/v{version}/limine-binary.zip");
            save(&url, &folder.join("limine-binary.zip"))?;
            extract(&folder.join("limine-binary.zip"), &folder)?;
            let inner = folder.join("limine-binary");
            let folder = if inner.is_dir() { inner } else { folder };
            if !limine_is(&folder, version)? {
                return Err(format!("lo que se ha bajado no es Limine {version}").into());
            }
            return Ok(folder);
        }
        "selawik" => {
            let archive = folder.join("Selawik_Release.zip");
            let url = format!("{SELAWIK}/releases/download/{version}/Selawik_Release.zip");
            save(&url, &archive)?;
            extract(&archive, &folder)?;
            // El ZIP no lleva la licencia.
            let url = format!("{RAW}/microsoft/Selawik/{version}/LICENSE.txt");
            save(&url, &folder.join("LICENSE.txt"))?;
        }
        "mesa" | "lavapipe" => {
            let (kind, library) = match name {
                "mesa" => ("llvmpipe", MESA_FILES[0]),
                _ => ("lavapipe", LAVAPIPE_FILES[0]),
            };
            let file = format!("mesa-{kind}-x64-{version}.7z");
            let archive = folder.join(&file);
            save(
                &format!("{MESA}/releases/download/{version}/{file}"),
                &archive,
            )?;
            check_published(&archive, MESA, version, &file)?;
            extract_only(&archive, &folder, &[library])?;
            // No lleva licencias: la de Mesa, y la de LLVM, que va dentro de la DLL.
            let mesa = fetch(&format!("{MESA_SOURCE}/-/raw/mesa-{version}/licenses/MIT"))?;
            let llvm = fetch(&format!("{RAW}/llvm/llvm-project/main/llvm/LICENSE.TXT"))?;
            let license = format!("Mesa\n====\n\n{mesa}\n\nLLVM\n====\n\n{llvm}");
            fs::write(folder.join("LICENSE.txt"), license)?;
            fs::remove_file(&archive)?;
        }
        "dxvk" => {
            let tag = format!("v{version}");
            let file = format!("dxvk-{version}.tar.gz");
            let archive = folder.join(&file);
            save(&format!("{DXVK}/releases/download/{tag}/{file}"), &archive)?;
            check_published(&archive, DXVK, &tag, &file)?;
            let [libraries @ .., license] = &DXVK_FILES;
            let inner = format!("dxvk-{version}/x64");
            for library in libraries {
                extract_only(&archive, &folder, &[&format!("{inner}/{library}")])?;
                fs::rename(folder.join(&inner).join(library), folder.join(library))?;
            }
            // No lleva licencias: la suya, y las de las dos bibliotecas que van dentro.
            let mut text = String::new();
            for (title, place) in [
                ("DXVK", format!("dxvk/{tag}")),
                ("dxbc-spirv", "dxbc-spirv/main".into()),
                ("libdisplay-info", "libdisplay-info/dxvk".into()),
            ] {
                let license = fetch(&format!("{RAW}/doitsujin/{place}/LICENSE"))?;
                writeln!(text, "{title}\n====\n\n{license}\n")?;
            }
            fs::write(folder.join(license), text)?;
            fs::remove_file(&archive)?;
        }
        "coreutils" => {
            let inner = format!("coreutils-{version}-x86_64-pc-windows-msvc");
            let file = format!("{inner}.zip");
            let archive = folder.join(&file);
            save(
                &format!("{COREUTILS}/releases/download/{version}/{file}"),
                &archive,
            )?;
            check_published(&archive, COREUTILS, version, &file)?;
            // Trae además cada orden suelta, y ocupan diez veces más.
            let files = COREUTILS_FILES.map(|name| format!("{inner}/{name}"));
            extract_only(&archive, &folder, &files.each_ref().map(String::as_str))?;
            for name in COREUTILS_FILES {
                fs::rename(folder.join(&inner).join(name), folder.join(name))?;
            }
        }
        "notepad0" => {
            let file = format!("notepad0-{version}-portable.zip");
            let archive = folder.join(&file);
            let tag = format!("v{version}");
            save(
                &format!("{NOTEPAD}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, NOTEPAD, &tag, &file)?;
            extract_only(&archive, &folder, &NOTEPAD_FILES)?;
        }
        "taskman" => {
            let tag = format!("v{version}");
            let file = format!("taskman-{tag}-windows-x86_64.zip");
            let archive = folder.join(&file);
            save(&format!("{TASKS}/releases/download/{tag}/{file}"), &archive)?;
            check_published(&archive, TASKS, &tag, &file)?;
            // Lleva además su servicio, que mi-os no puede tener, y no la licencia.
            extract_only(&archive, &folder, &TASKS_FILES[..1])?;
            let url = format!("{RAW}/aufkrawall/taskman/{tag}/LICENSE");
            save(&url, &folder.join(TASKS_FILES[1]))?;
        }
        "pinget" => {
            let tag = format!("v{version}");
            let file = "pinget-windows-x64.zip";
            let archive = folder.join(file);
            save(
                &format!("{PINGET}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, PINGET, &tag, file)?;
            // No lleva la licencia.
            extract_only(&archive, &folder, &PINGET_FILES[..1])?;
            let url = format!("{RAW}/Devolutions/pinget/{tag}/LICENSE");
            save(&url, &folder.join(PINGET_FILES[1]))?;
        }
        DESKTOP_NAME => build_desktop(&folder, version)?,
        ICONS_NAME => {
            for (inner, file) in [("fonts/", ICONS_FILES[0]), ("", ICONS_FILES[1])] {
                let url = format!("{RAW}/microsoft/fluentui-system-icons/{version}/{inner}{file}");
                save(&url, &folder.join(file))?;
            }
        }
        "rustyard" => {
            let tag = format!("v{version}");
            let inner = format!("rustyard-{tag}-x86_64-pc-windows-msvc");
            let file = format!("{inner}.zip");
            let archive = folder.join(&file);
            save(
                &format!("{RUSTYARD}/releases/download/{tag}/{file}"),
                &archive,
            )?;
            check_published(&archive, RUSTYARD, &tag, &file)?;
            let files = RUSTYARD_FILES.map(|name| format!("{inner}/{name}"));
            extract_only(&archive, &folder, &files.each_ref().map(String::as_str))?;
            for name in RUSTYARD_FILES {
                fs::rename(folder.join(&inner).join(name), folder.join(name))?;
            }
        }
        "cousine" | "notosanssymbols" | "notosanssymbols2" => {
            for (_, files) in FONTS.iter().filter(|font| font.0 == name) {
                for file in *files {
                    let file_name = file.replace('[', "%5B").replace(']', "%5D");
                    let url = format!("{RAW}/google/fonts/{version}/ofl/{name}/{file_name}");
                    save(&url, &folder.join(file))?;
                }
            }
        }
        _ => return Err(format!("no se sabe bajar {name}").into()),
    }
    fs::write(folder.join(FONT_VERSION), version)?;
    Ok(folder)
}

fn save(url: &str, path: &Path) -> Result {
    let mut command = Command::new("curl");
    command.args(["-sSfL", "-m", "300", "-A", "xtask/1.0", "-o"]);
    output(command.arg(path).arg(url)).map(drop)
}

/// Comprueba un archivo con el SHA-256 que da GitHub, que solo está en la ficha de la
/// versión.
fn check_published(path: &Path, repository: &str, tag: &str, file: &str) -> Result {
    let api = repository.replace("github.com", "api.github.com/repos");
    let release = fetch(&format!("{api}/releases/tags/{tag}"))?;
    let asset = release.split_once(&format!("\"{file}\""));
    let digest = asset.and_then(|(_, rest)| rest.split_once("\"sha256:"));
    let digest = digest.and_then(|(_, rest)| rest.get(..64));
    let digest = digest.ok_or_else(|| format!("no está publicado el SHA-256 de {file}"))?;
    check_hash(path, &format!("{digest}  {file}"), file)
}

/// Comprueba un archivo con una lista de SHA-256, con el formato de `sha256sum`.
fn check_hash(path: &Path, list: &str, name: &str) -> Result {
    let expected = list
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find(|(_, file)| file.trim_start_matches([' ', '*']) == name)
        .map(|(hash, _)| hash)
        .ok_or_else(|| format!("no está publicado el SHA-256 de {name}"))?;
    let mut command = Command::new("certutil");
    let text = output(command.arg("-hashfile").arg(path).arg("SHA256"))?;
    if !text
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case(expected))
    {
        return Err(format!("{name} no coincide con su SHA-256").into());
    }
    Ok(())
}

fn extract(archive: &Path, folder: &Path) -> Result {
    extract_only(archive, folder, &[])
}

/// Saca de un archivo solo lo que se pide, o todo si no se pide nada.
fn extract_only(archive: &Path, folder: &Path, files: &[&str]) -> Result {
    // El `tar` de Windows también abre ZIP; el de Git, no.
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(Path::new(&system).join(r"System32\tar.exe"));
    command
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(folder)
        .args(files);
    output(&mut command).map(drop)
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
        let sumatra = [
            "SumatraPDF-3.6.1-install.exe",
            "SumatraPDF-3.6.1.zip",
            "SumatraPDF-3.6.1-64-install.exe",
            "SumatraPDF-3.6.1-64.zip",
            "SumatraPDF-3.6.1-arm64.zip",
        ];
        assert_eq!(chosen("sumatrapdf", &sumatra).as_deref(), Some(sumatra[3]));
        let app = catalog::find("sumatrapdf").unwrap();
        assert!(app.is_main("SumatraPDF-3.6.1-64.exe") && !app.is_main("SumatraPDF-3.6.1.exe"));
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
        let mesa = [
            "mesa-d3d12-x64-26.3.3.7z",
            "mesa-lavapipe-x64-26.3.3.7z",
            "mesa-llvmpipe-arm64-26.3.3.7z",
            "mesa-llvmpipe-x64-26.3.3.7z",
        ];
        assert_eq!(chosen("mesa", &mesa).as_deref(), Some(mesa[3]));
        assert_eq!(chosen("lavapipe", &mesa).as_deref(), Some(mesa[1]));
        let dxvk = [
            "dxvk-native-2.7.1-steamrt-sniper.tar.gz",
            "dxvk-2.7.1.tar.gz",
        ];
        assert_eq!(chosen("dxvk", &dxvk).as_deref(), Some(dxvk[1]));
        let argus = ["Argus_0.9.2_x64-setup.exe", "Argus_0.9.2_x64.exe"];
        assert_eq!(chosen("argus", &argus).as_deref(), Some(argus[1]));
    }
}
