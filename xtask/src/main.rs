//! Tareas del proyecto: `cargo xtask <build|run|test>`.

extern crate alloc;

mod apps;
mod benchmark;
mod components;
mod disk;
mod folder;
// La misma conversión que hace el gestor.
#[path = "../../usuario/gestor/src/icons.rs"]
mod icons;
mod iso;
#[path = "../../usuario/gestor/src/shortcut.rs"]
#[allow(dead_code)]
mod shortcut;
mod vbox;
mod zones;

use components::Graphics;
use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use vbox::{Firmware, Vm};

type Result<T = ()> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const WINDOWS: &str = "x86_64-pc-windows-gnu";
/// Paquetes que se compilan, en orden: cada uno usa los anteriores.
const PACKAGES: [&str; 31] = [
    "ntdll",
    "kernel32",
    "msvcrt",
    "gdi32",
    "msimg32",
    "user32",
    "comctl32",
    "msftedit",
    "ws2_32",
    "combase",
    "oleaut32",
    "iphlpapi",
    "crypt32",
    "secur32",
    "shell32",
    "comdlg32",
    "version",
    "imm32",
    "dwmapi",
    "uxtheme",
    "dwrite",
    "d2d1",
    "gdiplus",
    "winmm",
    "dxgi",
    "vulkan-1",
    "programas",
    "gestor",
    "shutdown",
    "tzutil",
    "consola",
];
/// Programas corrientes de Rust, enlazados como en cualquier Windows. Alguno necesita
/// `dlltool`, por las DLL de las que Rust no trae la biblioteca de importación.
const EXAMPLES: &str = "ejemplos";
/// También es corriente, y necesita lo mismo.
const SCP: &str = "scp";
/// Corriente también: las órdenes de Windows, como `dir` o `tasklist`, y `cmd.exe`.
const ORDERS: &str = "ordenes";
/// Y el editor del registro, que en Windows no está en `System32`.
const EDITOR: &str = "regedit";
/// La ventana de las carpetas, que está con él.
const EXPLORER: &str = "explorer";
/// Y el que instala los paquetes `.msi`, que también necesita `dlltool`.
const INSTALLER: &str = "msiexec";
const WINDOWS_FOLDER: &str = r"C:\Windows";
const SYSTEM: &str = r"C:\Windows\System32";
/// Los programas de prueba, y el que se le da a `run`.
const TESTS: &str = r"C:\Pruebas";
const MANAGER: &str = r"C:\Windows\System32\gestor.exe";
/// Nombre y carpeta de destino.
const PROGRAMS: [(&str, &str); 87] = [
    ("consola.exe", SYSTEM),
    ("ntdll.dll", SYSTEM),
    ("kernel32.dll", SYSTEM),
    ("msvcrt.dll", SYSTEM),
    ("ws2_32.dll", SYSTEM),
    ("gdi32.dll", SYSTEM),
    ("msimg32.dll", SYSTEM),
    ("user32.dll", SYSTEM),
    ("comctl32.dll", SYSTEM),
    ("comdlg32.dll", SYSTEM),
    ("msftedit.dll", SYSTEM),
    ("combase.dll", SYSTEM),
    ("oleaut32.dll", SYSTEM),
    ("iphlpapi.dll", SYSTEM),
    ("crypt32.dll", SYSTEM),
    ("secur32.dll", SYSTEM),
    ("shell32.dll", SYSTEM),
    ("version.dll", SYSTEM),
    ("imm32.dll", SYSTEM),
    ("dwmapi.dll", SYSTEM),
    ("uxtheme.dll", SYSTEM),
    ("dwrite.dll", SYSTEM),
    ("d2d1.dll", SYSTEM),
    ("gdiplus.dll", SYSTEM),
    ("winmm.dll", SYSTEM),
    ("minimo.exe", TESTS),
    ("hola-nt.exe", TESTS),
    ("hola.exe", TESTS),
    ("pruebas.exe", TESTS),
    ("excepciones.exe", TESTS),
    ("com.exe", TESTS),
    ("hilos.exe", TESTS),
    ("biblioteca.exe", TESTS),
    ("rust.exe", TESTS),
    ("red.exe", TESTS),
    ("gestor.exe", SYSTEM),
    ("lanzador.exe", SYSTEM),
    ("scp.exe", SYSTEM),
    ("shutdown.exe", SYSTEM),
    ("ordenes.exe", SYSTEM),
    ("cmd.exe", SYSTEM),
    ("reg.exe", SYSTEM),
    ("regedit.exe", WINDOWS_FOLDER),
    ("explorer.exe", WINDOWS_FOLDER),
    ("msiexec.exe", SYSTEM),
    ("procesos.exe", TESTS),
    ("esfuerzo.exe", TESTS),
    ("monitor.exe", TESTS),
    ("teclado.exe", TESTS),
    ("dibujo.exe", TESTS),
    ("ventanas.exe", TESTS),
    ("letras.exe", TESTS),
    ("directwrite.exe", TESTS),
    ("direct2d.exe", TESTS),
    ("gdiplus.exe", TESTS),
    ("moderno.exe", TESTS),
    ("operaciones.exe", TESTS),
    ("controles.exe", TESTS),
    ("comunes.exe", TESTS),
    ("piezas.exe", TESTS),
    ("enriquecido.exe", TESTS),
    ("cuadros.exe", TESTS),
    ("puertos.exe", TESTS),
    ("sockets.exe", TESTS),
    ("certificados.exe", TESTS),
    ("explorador.exe", TESTS),
    ("direct3d.exe", TESTS),
    ("vulkan.exe", TESTS),
    ("opengl.exe", TESTS),
    ("apagado.exe", TESTS),
    ("extras.exe", TESTS),
    ("registro.exe", TESTS),
    ("paquetes.exe", TESTS),
    ("permisos.exe", TESTS),
    ("nombres.exe", TESTS),
    ("interprete.exe", TESTS),
    ("lotes.exe", TESTS),
    ("sueltas.exe", TESTS),
    ("completas.exe", TESTS),
    ("tipos.exe", TESTS),
    ("trabajos.exe", TESTS),
    ("vigilancia.exe", TESTS),
    ("tzutil.exe", SYSTEM),
    ("zona.exe", TESTS),
    ("tuberias.exe", TESTS),
    ("tuberias_asincronas.exe", TESTS),
    ("tuberias_tokio.exe", TESTS),
];
/// Otros nombres de `shutdown.exe`, que mira con cuál lo han llamado.
const POWER: &str = "shutdown.exe";
const POWER_NAMES: [&str; 3] = ["halt.exe", "poweroff.exe", "reboot.exe"];
/// La `vulkan-1.dll` de mi-os. Rust no admite el guion en el nombre de una biblioteca.
const VULKAN_LIBRARY: (&str, &str) = ("vulkan_1.dll", "vulkan-1.dll");
/// Las órdenes de `ordenes.exe`. Se llaman como en Windows, menos `autoria`, `clear` y
/// `limpiar`.
/// No están las que en Unix son otra cosa y ya hace coreutils, como `sort` o `mkdir`.
const ORDER_NAMES: [&str; 21] = [
    "autoria", "clear", "cls", "copy", "del", "dir", "erase", "limpiar", "md", "move", "notepad",
    "rd", "ren", "rename", "taskkill", "tasklist", "taskmgr", "type", "ver", "where", "winget",
];

/// Las órdenes de coreutils, los programas ajenos y las DLL que dibujan en 3D. Es la última
/// carpeta del `PATH`: si el gestor instala otra versión, vale más la suya.
const UNIX: &str = r"C:\Windows\Unix";
/// Prueba que las lleva: a las demás no les hacen falta, y son 17 MB para cada disco.
const WITH_COREUTILS: &str = "coreutils";

/// Lo que abre el núcleo al encender si está instalado y no se le pide otra cosa.
const SHELL: &str = r"C:\Apps\brush\brush.exe";
/// Prueba en la que un programa propio ocupa el lugar de brush.
const STARTUP: &str = "arranque";
/// Prueba en la que se enciende con el escritorio.
const DESKTOP: &str = "escritorio";
const TASKBAR: &str = "barra";
/// Línea del núcleo que indica que los programas han terminado.
const PROGRAMS_DONE: &str = "[ok] programas completados";
/// Pruebas en las que se corta la corriente mientras se escribe: en el disco, donde además
/// se simulan muchos más cortes, y en el registro.
const POWER_CUTS: [&str; 2] = ["cortes", "cortes-registro"];
/// Cuántas veces.
const CUTS: u64 = 5;
/// En lugar de una línea de órdenes: ejecuta `COMPARED`.
const COMPARE: &str = "comparar";
/// La otra que se conecta con este Windows. Su programa solo se ejecuta en mi-os.
const WATCHING: &str = "vigilancia";
/// Lo que se compara con Windows de las funciones que completan varias DLL. Va aparte de
/// `COMPARED` para poder probarlo solo.
const COMPLETED: &str = "completas";
const COMPLETED_LINE: &str = "completas.exe comparar <servidor>";
/// La prueba del registro. Solo se ejecuta en mi-os, y se compara con `REGISTRY_OUTPUT`.
const REGISTRY: &str = "registro";
/// Lo que respondía Windows. Ya no se le pregunta: probar el registro en el de verdad puede
/// estropearlo, y una de esas pruebas coincidió con un pantallazo azul.
const REGISTRY_OUTPUT: &str = include_str!("registro.txt");
/// La de `oleaut32.dll`. Se compara con lo que contestaba Windows a `tipos.exe todo`, con los
/// números en inglés de Estados Unidos.
const TYPES: &str = "tipos";
const TYPES_OUTPUT: &str = include_str!("tipos.txt");
/// Los trabajos (`CreateJobObject`), comparados con lo que contestaba Windows.
const JOBS: &str = "trabajos";
const JOBS_OUTPUT: &str = include_str!("trabajos.txt");
/// `ITextDocument`, comparado con lo que contestaba Windows.
const MODEL: &str = "modelo";
const MODEL_OUTPUT: &str = include_str!("modelo.txt");
/// Lo que añade la segunda versión de las interfaces del texto.
const MODEL_2_OUTPUT: &str = include_str!("modelo2.txt");
/// El control sin ventana, también comparado con Windows.
const SERVICES_OUTPUT: &str = include_str!("servicios.txt");
/// Direct2D, comparado con lo que contestaba Windows: primero las cuentas y luego los colores.
const DIRECT2D: &str = "direct2d";
const DIRECT2D_OUTPUT: &str = include_str!("direct2d.txt");
const DIRECT2D_CONTEXTS: &str = include_str!("direct2d-contextos.txt");
const DIRECT2D_EFFECTS: &str = include_str!("direct2d-dibujos.txt");
/// Direct2D encima de lo que dibuja Direct3D.
const SURFACE_OUTPUT: &str = include_str!("direct3d-superficie.txt");
/// DirectWrite, con las mismas fuentes en los dos sitios: textos en cajas, y lo demás.
const DIRECTWRITE: &str = "directwrite";
/// Lo demás de DirectWrite, que en un solo arranque no da tiempo.
const LETTERS: &str = "tipografia";
const DIRECTWRITE_LAID: &str = include_str!("directwrite-colocar.txt");
const DIRECTWRITE_ANALYZED: &str = include_str!("directwrite-analizar.txt");
const DIRECTWRITE_COLORS: &str = include_str!("directwrite-colores.txt");
const DIRECTWRITE_WOFF2: &str = include_str!("directwrite-woff2.txt");
const DIRECTWRITE_REMOTE: &str = include_str!("directwrite-remotas.txt");
const DIRECTWRITE_SETS: &str = include_str!("directwrite-conjuntos.txt");
const DIRECTWRITE_VERTICAL: &str = include_str!("directwrite-vertical.txt");
/// Programas que deben dar el mismo resultado en Windows y en mi-os. Aquí no puede haber
/// ninguno que use el registro.
const COMPARED: [&str; 38] = [
    "hola-nt.exe",
    "hola.exe",
    "pruebas.exe uno  \"dos tres\"",
    "pruebas.exe archivos",
    "pruebas.exe api",
    "pruebas.exe acceso",
    "pruebas.exe division",
    "pruebas.exe pila",
    "pruebas.exe interrupcion",
    "pruebas.exe instruccion",
    "excepciones.exe",
    "com.exe",
    "hilos.exe",
    "biblioteca.exe uno \"dos \\\"tres\" c\\d \\\\ \"\"",
    "rust.exe uno \"dos tres\"",
    "procesos.exe",
    "monitor.exe",
    "dibujo.exe",
    "ventanas.exe comparar",
    "controles.exe comparar",
    "comunes.exe comparar",
    "enriquecido.exe comparar",
    "cuadros.exe comparar",
    "letras.exe medir",
    "puertos.exe",
    "sockets.exe <servidor>",
    "certificados.exe",
    "extras.exe comparar",
    "explorador.exe",
    "permisos.exe",
    "nombres.exe",
    "interprete.exe",
    "lotes.exe",
    "sueltas.exe comparar",
    "zona.exe",
    "tuberias.exe",
    "tuberias_asincronas.exe",
    "tuberias_tokio.exe",
];
/// Con esto Windows usa los controles comunes de la versión 6, que son los que tiene mi-os.
/// Sin un manifiesto usa los antiguos.
const MODERN_CONTROLS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0" processorArchitecture="amd64"
        publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;
/// En una línea de órdenes, la dirección de un `LocalServer`, que no es la misma desde mi-os
/// que desde aquí.
const SERVER: &str = "<servidor>";
/// Con la que VirtualBox lleva a este Windows.
const HOST_FROM_VM: &str = "10.0.2.2";

/// Las únicas pruebas con las DLL que dibujan en 3D: las más grandes ocupan 58 MB cada una.
const DIRECT3D: &str = "direct3d";
const VULKAN: &str = "vulkan";
const OPENGL: &str = "opengl";

/// Muchos hilos y procesos a la vez, con varios procesadores y con uno.
const STRESS: [&str; 2] = ["bios-esfuerzo", "efi-esfuerzo"];

/// Pruebas en las que mi-os se reinicia y después se apaga solo.
const SHUTDOWN: [&str; 4] = ["bios-apagar", "efi-apagar", "bios-registro", "zona"];
const SHUTDOWN_EXPECTED: &[&str] = &[
    "hay un temporal: true",
    "Reiniciando.",
    "sigue entero: true",
    "queda el temporal: false",
    "explica el uso: true",
    "tercera vez",
    "se apagará en 1 segundos",
    "Apagando.",
];

/// Nombre de la máquina virtual. Cada copia de trabajo de git (`git worktree`) usa
/// las suyas, para no apagar las de otra.
fn vm_name() -> String {
    let folder = root().file_name().and_then(|name| name.to_str());
    match folder {
        Some(folder) if root().join(".git").is_file() => format!("mi-os-{folder}"),
        _ => "mi-os".into(),
    }
}

const DISK_MEGABYTES: u32 = 4096;
/// El de cada prueba, que se crea y se borra.
const TEST_DISK_MEGABYTES: u32 = 1024;
/// El de una de las pruebas, con otro tamaño de grupo y que se puede llenar.
const SMALL_DISK_MEGABYTES: u32 = 64;
/// Con 512 funciona hasta arke, un explorador de archivos que dibuja con Direct3D, pero al
/// arrancar tiene que caber la imagen entera.
const MEMORY_MEGABYTES: u32 = 1024;
/// En las pruebas, para que quepan varias máquinas a la vez.
const TEST_MEMORY_MEGABYTES: u32 = 256;
/// Las que dibujan con las DLL de Mesa, que están dos veces: en la ISO y en el programa.
const DRAWING_MEMORY_MEGABYTES: u32 = 512;
/// Máquinas de prueba encendidas a la vez.
const PARALLEL_VMS: usize = 6;
const BOOT_TIMEOUT: Duration = Duration::from_secs(30);
/// Las pruebas con red dependen de Internet y de servidores ajenos.
const NETWORK_TIMEOUT: Duration = Duration::from_secs(90);
const USAGE: &str = "\
Uso: cargo xtask <orden>

  build         compila el núcleo y genera target/mi-os.iso
  run [--efi] [programa.exe [argumentos]]
                arranca la máquina virtual «mi-os», con ese programa si se indica.
                Si no, abre brush, en cuanto se haya instalado con el gestor
  gestor <orden> [apps]
                arranca «mi-os» y ejecuta en ella el gestor de aplicaciones
  componentes [orden]
                inventario de lo ajeno: listarlo, ver novedades y actualizarlo
  apps [nombre] prueba dentro de mi-os las apps que instala el gestor
  probar <carpeta> <orden> [teclas]…
                ejecuta un programa de este Windows en una máquina temporal, con
                una captura tras cada tanda de teclas
  test [nombre] ejecuta las pruebas en máquinas virtuales temporales
  medir [veces] mide lo rápido que va mi-os en una máquina temporal

Tras «run», «apps», «test» o «medir», «--cpu <número>» cambia los procesadores de la
máquina. Si no, son 4, salvo en las pruebas con UEFI, que llevan uno";

/// Los que se piden con `--cpu`.
static PROCESSORS: OnceLock<u32> = OnceLock::new();

/// Procesadores de una máquina de prueba. Las de UEFI llevan uno, y así cada vez que se
/// pasan todas se prueban las dos cosas.
fn processors(firmware: Firmware) -> u32 {
    let usual = || match firmware {
        // Sin pasar de los que tenga este equipo.
        Firmware::Bios => thread::available_parallelism().map_or(1, |n| n.get().min(4) as u32),
        Firmware::Efi => 1,
    };
    PROCESSORS.get().copied().unwrap_or_else(usual)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["run" | "apps" | "test" | "medir", "--cpu", number, ..] = args[..] {
        let Some(number) = number.parse().ok().filter(|n| (1..=64).contains(n)) else {
            eprintln!("«--cpu» necesita un número del 1 al 64");
            return ExitCode::FAILURE;
        };
        PROCESSORS.get_or_init(|| number);
        args.drain(1..3);
    }
    let result = match args[..] {
        ["build"] => build().map(|iso| println!("{}", iso.display())),
        ["run", "--efi", ref program @ ..] => run(Firmware::Efi, program),
        ["run", ref program @ ..] => run(Firmware::Bios, program),
        ["test", ref names @ ..] => test(names),
        ["probar", carpeta, orden, ref pasos @ ..] => folder::run(carpeta, orden, pasos),
        ["apps", ref names @ ..] => apps::run(names),
        ["medir", ref arguments @ ..] => benchmark::run(arguments),
        ["componentes", ref arguments @ ..] => components::run(arguments),
        ["gestor", ref arguments @ ..] => run_installed(MANAGER, arguments),
        // Así llama rustc a `dlltool` (ver `build_programs`).
        ["-d", definition, "-D", dll, "-l", library, ..] => {
            import_library(Path::new(definition), dll, library)
        }
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| format!("no se pudo leer {}: {e}", path.display()).into())
}

/// Compila el núcleo y devuelve el ejecutable.
fn build_kernel() -> Result<Vec<u8>> {
    let status = Command::new(env!("CARGO"))
        .current_dir(root())
        .args([
            "build",
            "--package",
            "kernel",
            "--target",
            "x86_64-unknown-none",
        ])
        .status()?;
    if !status.success() {
        return Err("el núcleo no compila".into());
    }

    read(&root().join("target/x86_64-unknown-none/debug/kernel"))
}

/// Un archivo que se instala en el disco de mi-os.
#[derive(Clone)]
struct Installed {
    destination: String,
    data: Vec<u8>,
}

/// Todo lo que hace falta para generar una ISO.
#[derive(Clone)]
struct Build {
    kernel: Vec<u8>,
    files: Vec<Installed>,
}

/// Carpeta de Rust con lo necesario para enlazar programas de Windows.
fn windows_tools() -> Result<String> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()?;
    let sysroot = String::from_utf8(sysroot.stdout)?.trim().replace('\\', "/");
    Ok(format!("{sysroot}/lib/rustlib/{WINDOWS}"))
}

/// Hace de `dlltool`: crea la biblioteca de importación de una DLL. El que trae Rust
/// necesita un ensamblador que Rust no incluye; su enlazador no.
fn import_library(definition: &Path, dll: &str, library: &str) -> Result {
    let functions = String::from_utf8(read(definition)?)?;
    let named = definition.with_extension("con-nombre.def");
    fs::write(&named, format!("LIBRARY \"{dll}\"\n{functions}"))?;
    let output = Command::new(format!("{}/bin/gcc-ld/lld-link.exe", windows_tools()?))
        .args(["/lib", "/machine:x64"])
        .arg(format!("/def:{}", named.display()))
        .arg(format!("/out:{library}"))
        .output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("no se pudo crear {library}: {error}").into());
    }
    Ok(())
}

/// Compila los programas de Windows. Se enlazan con `ld.lld`, sin el arranque de
/// la biblioteca de C que añade el enlazador por defecto.
fn build_programs() -> Result<Vec<Installed>> {
    let tools = windows_tools()?;
    // Las DLL propias tienen funciones que no están en las bibliotecas de
    // importación de Rust: cada una se compila antes que las que la usan, y se
    // enlaza con la biblioteca que deja al lado.
    let own = programs_dir().display().to_string().replace('\\', "/");
    let flags = [
        format!("-Clinker={tools}/bin/gcc-ld/ld.lld.exe"),
        "-Clinker-flavor=ld".into(),
        "-Clink-self-contained=no".into(),
        format!("-L{own}"),
        format!("-L{tools}/lib/self-contained"),
        // El gestor obtiene los números aleatorios de la CPU (ver `tls.rs`).
        r#"--cfg=getrandom_backend="custom""#.into(),
    ];
    let build = |package: &str, flags: &[String], panic: &str| -> Result {
        let status = Command::new(env!("CARGO"))
            .current_dir(root())
            .args(["build", "--profile", "usuario", "--target", WINDOWS])
            .args(["--config", &format!("target.{WINDOWS}.rustflags={flags:?}")])
            .args(["--config", &format!("profile.usuario.panic={panic:?}")])
            .args(["--package", package])
            .status()?;
        if !status.success() {
            return Err("los programas no compilan".into());
        }
        Ok(())
    };
    for package in PACKAGES {
        build(package, &flags, "abort")?;
    }
    let dlltool = [format!("-Cdlltool={}", std::env::current_exe()?.display())];
    build(EXAMPLES, &dlltool, "unwind")?;
    build(SCP, &dlltool, "unwind")?;
    build(ORDERS, &[], "unwind")?;
    build(EDITOR, &[], "unwind")?;
    build(EXPLORER, &dlltool, "unwind")?;
    build(INSTALLER, &dlltool, "unwind")?;
    let install = |(name, folder): &(&str, &str)| {
        Ok(Installed {
            destination: format!("{folder}\\{name}"),
            data: read(&programs_dir().join(name))?,
        })
    };
    let font = |(name, path): (&str, PathBuf)| {
        Ok(Installed {
            destination: format!("C:\\Windows\\Fonts\\{name}"),
            data: read(&path)?,
        })
    };
    let fonts = components::font_files().into_iter().map(font);
    let power = POWER_NAMES.map(|name| {
        Ok(Installed {
            destination: format!("{SYSTEM}\\{name}"),
            data: read(&programs_dir().join(POWER))?,
        })
    });
    let vulkan = [Ok(Installed {
        destination: format!("{SYSTEM}\\{}", VULKAN_LIBRARY.1),
        data: read(&programs_dir().join(VULKAN_LIBRARY.0))?,
    })];
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let orders = ORDER_NAMES.map(|name| {
        let program = format!("{SYSTEM}\\{ORDERS}.exe");
        let argument = Some(name.into());
        Ok(Installed {
            destination: format!("{SYSTEM}\\{name}.exe"),
            data: shortcut::create(&launcher, &shortcut::Target { program, argument }),
        })
    });
    let zones = zones::list().map(|list| Installed {
        destination: comun::zone::FILE.into(),
        data: list.into_bytes(),
    });
    let programs = PROGRAMS.iter().map(install);
    let files = programs
        .chain(power)
        .chain(vulkan)
        .chain(orders)
        .chain(fonts)
        .chain(icon_font()?.map(Ok))
        .chain([zones]);
    files.collect()
}

/// La letra de iconos, con los códigos que tienen en Windows, y su licencia.
fn icon_font() -> Result<[Installed; 2]> {
    let [font, license] = components::icons();
    let (data, missing) =
        icons::convert(&read(&font)?).ok_or("la letra de iconos no se entiende")?;
    if !missing.is_empty() {
        return Err(format!("no están estos iconos: {}", missing.join(", ")).into());
    }
    let file = |name: &str, data| Installed {
        destination: format!("C:\\Windows\\Fonts\\{name}"),
        data,
    };
    Ok([
        file("iconos.ttf", data),
        file("iconos-LICENSE.txt", read(&license)?),
    ])
}

fn programs_dir() -> PathBuf {
    root().join("target").join(WINDOWS).join("usuario")
}

fn build_all() -> Result<Build> {
    Ok(Build {
        files: build_programs()?,
        kernel: build_kernel()?,
    })
}

/// Con las órdenes de Unix, los programas con ventana, Direct3D, Vulkan y OpenGL. Es lo que se
/// arranca con `run`.
fn build_complete() -> Result<Build> {
    let mut build = build_all()?;
    build.files.extend(coreutils()?);
    build.files.extend(separate()?);
    build.files.extend(desktop()?);
    build.files.extend(graphics(DIRECT3D)?);
    build.files.extend(graphics(OPENGL)?);
    Ok(build)
}

/// Las DLL ajenas con las que dibujan los programas de Direct3D, de Vulkan o de OpenGL, con su
/// licencia.
fn graphics(name: &str) -> Result<Vec<Installed>> {
    let file = |destination, data| Installed { destination, data };
    let mut files = Vec::new();
    for source in graphics_sources(name)? {
        for library in &source.libraries {
            files.push(file(
                format!("{UNIX}\\{}", file_name(library)),
                read(library)?,
            ));
        }
        let folder = format!("C:\\Windows\\{}", source.folder);
        let license = read(&source.license)?;
        files.push(file(format!("{folder}\\LICENSE.txt"), license));
        let origin = source.origin.into_bytes();
        files.push(file(format!("{folder}\\ORIGEN.txt"), origin));
    }
    Ok(files)
}

fn graphics_sources(name: &str) -> Result<Vec<Graphics>> {
    let sources = match name {
        // DXVK dibuja con Vulkan.
        DIRECT3D => vec![components::lavapipe()?, components::dxvk()?],
        VULKAN => vec![components::lavapipe()?],
        _ => vec![components::mesa()?],
    };
    for Graphics {
        folder, libraries, ..
    } in &sources
    {
        if !libraries.iter().all(|library| library.exists()) {
            let order = "cargo xtask componentes preparar";
            return Err(format!("falta {folder}: ejecuta «{order}»").into());
        }
    }
    Ok(sources)
}

fn file_name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

type Bundled = ([PathBuf; 2], String);

/// Los programas ajenos que vienen con mi-os en su propia carpeta: el bloc de notas, el
/// administrador de tareas, Pinget, que es el `winget`, y Rustyard.
fn separate() -> Result<Vec<Installed>> {
    let notepad = bundled("Notepad0", "notepad0", components::notepad()?)?;
    // El escritorio y `taskmgr` lo abren de su carpeta, sin lanzador.
    let mut tasks = bundled("Taskman", "taskman", components::tasks()?)?;
    tasks.retain(|file| !file.destination.starts_with(UNIX));
    // Solo pregunta qué tarjetas hay: con la de DXVK gastaría el triple de memoria.
    let no_adapters = Installed {
        destination: r"C:\Windows\Taskman\dxgi.dll".into(),
        data: read(&programs_dir().join("dxgi.dll"))?,
    };
    let pinget = bundled("Pinget", "pinget", components::pinget()?)?;
    let all = notepad.into_iter().chain(tasks).chain([no_adapters]);
    let rustyard = bundled("Rustyard", "rustyard", components::rustyard()?)?;
    Ok(all.chain(pinget).chain(rustyard).collect())
}

/// El escritorio, que el núcleo abre al encender si está.
fn desktop() -> Result<Vec<Installed>> {
    let ([program, license], origin) = components::desktop()?;
    let file = |name: &str, data| Installed {
        destination: format!("C:\\Windows\\RustShell\\{name}"),
        data,
    };
    Ok(vec![
        file("rust-shell.exe", read(&program)?),
        file("LICENSE.txt", read(&license)?),
        file("ORIGEN.txt", origin.into_bytes()),
    ])
}

/// Un programa ajeno en su carpeta, con su licencia, y un lanzador donde lo encuentran
/// `notepad`, `winget` y la consola si el gestor no ha instalado otra versión.
fn bundled(
    folder: &str,
    name: &str,
    ([executable, license], origin): Bundled,
) -> Result<Vec<Installed>> {
    let folder = format!("C:\\Windows\\{folder}");
    if !executable.exists() {
        return Err(format!("falta {name}: ejecuta «cargo xtask componentes preparar»").into());
    }
    let program = format!("{folder}\\{name}.exe");
    let target = shortcut::Target {
        program: program.clone(),
        argument: None,
    };
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let file = |destination, data| Installed { destination, data };
    Ok(vec![
        file(program, read(&executable)?),
        file(format!("{folder}\\LICENSE.txt"), read(&license)?),
        file(format!("{folder}\\ORIGEN.txt"), origin.into_bytes()),
        file(
            format!("{UNIX}\\{name}.exe"),
            shortcut::create(&launcher, &target),
        ),
    ])
}

/// `coreutils.exe`, su licencia y un lanzador con el nombre de cada orden.
fn coreutils() -> Result<Vec<Installed>> {
    let program = format!("{SYSTEM}\\coreutils.exe");
    let launcher = read(&programs_dir().join("lanzador.exe"))?;
    let [executable, license] = components::coreutils();
    if !executable.exists() {
        return Err("falta coreutils: ejecuta «cargo xtask componentes preparar»".into());
    }
    let mut files = vec![
        Installed {
            destination: program.clone(),
            data: read(&executable)?,
        },
        Installed {
            destination: format!("{UNIX}\\LICENSE.txt"),
            data: read(&license)?,
        },
    ];
    files.extend(shortcut::COREUTILS.split(' ').map(|name| {
        let target = shortcut::Target {
            program: program.clone(),
            argument: Some(name.into()),
        };
        Installed {
            destination: format!("{UNIX}\\{name}.exe"),
            data: shortcut::create(&launcher, &target),
        }
    }));
    Ok(files)
}

fn build() -> Result<PathBuf> {
    build_iso(&[])
}

/// Genera la ISO. Si se indica un programa, lo incluye y lo ejecuta al arrancar.
fn build_iso(program: &[&str]) -> Result<PathBuf> {
    let mut build = build_complete()?;
    let mut command_line = String::new();
    if let [path, arguments @ ..] = program {
        let path = Path::new(path);
        let name = path.file_name().and_then(|name| name.to_str());
        let name = name.ok_or("el nombre del programa no es válido")?;
        let destination = format!("{TESTS}\\{name}");
        command_line = execute(&destination, arguments)?;
        build.files.push(Installed {
            data: read(path)?,
            destination,
        });
    }
    save_iso(&build, &command_line)
}

fn save_iso(build: &Build, command_line: &str) -> Result<PathBuf> {
    let iso = root().join("target/mi-os.iso");
    write_iso(&iso, build, command_line)?;
    Ok(iso)
}

/// Línea de órdenes del núcleo que ejecuta un programa ya instalado.
fn execute(program: &str, arguments: &[&str]) -> Result<String> {
    if program.contains([' ', ';']) || arguments.iter().any(|a| a.contains([';', '\n'])) {
        return Err("de momento no se admiten espacios en el nombre ni «;»".into());
    }
    let line = format!("ejecutar={program} {}", arguments.join(" "));
    Ok(line.trim_end().into())
}

/// Arranca la máquina con uno de los programas que ya lleva mi-os.
fn run_installed(program: &str, arguments: &[&str]) -> Result {
    let command_line = execute(program, arguments)?;
    start(Firmware::Bios, || {
        save_iso(&build_complete()?, &command_line)
    })
}

/// Genera una ISO que arranca el núcleo con la línea de órdenes indicada.
/// Junta los archivos en unos pocos, que es lo que carga Limine: si se le dan más de unos
/// 245, llena su tabla de memoria y no arranca, sin decir nada.
///
/// Cada uno empieza por una línea por archivo, con su tamaño y su destino, y un byte nulo.
/// Detrás van los archivos, cada uno al principio de una página. Lo lee `kernel/src/limine.rs`.
fn packs(files: &[Installed]) -> Vec<Vec<u8>> {
    const PAGE: usize = 4096;
    /// Los archivos más grandes van solos.
    const SIZE: usize = 16 << 20;
    let mut groups: Vec<(usize, Vec<&Installed>)> = Vec::new();
    for file in files {
        match groups.last_mut() {
            Some((size, group)) if *size + file.data.len() <= SIZE => {
                *size += file.data.len();
                group.push(file);
            }
            _ => groups.push((file.data.len(), vec![file])),
        }
    }
    let pack = |(_, group): (usize, Vec<&Installed>)| {
        let lines = group
            .iter()
            .map(|file| format!("{} {}\n", file.data.len(), file.destination));
        let mut pack = lines.collect::<String>().into_bytes();
        pack.push(0);
        for file in group {
            pack.resize(pack.len().next_multiple_of(PAGE), 0);
            pack.extend(&file.data);
        }
        pack
    };
    groups.into_iter().map(pack).collect()
}

fn write_iso(iso: &Path, build: &Build, command_line: &str) -> Result {
    let limine = root().join("third_party/limine");
    if !limine.exists() {
        return Err("falta Limine: ejecuta «cargo xtask componentes preparar»".into());
    }
    let mut config = String::from_utf8(read(&root().join("limine.conf"))?)?;
    let mut image = iso::Iso::new();
    if !command_line.is_empty() {
        config += &format!("    cmdline: {command_line}\n");
    }
    for (index, pack) in packs(&build.files).into_iter().enumerate() {
        let path = format!("boot/archivos/{index}");
        config += &format!("    module_path: boot():/{path}\n");
        image.add(&path, pack);
    }
    image.add("boot/kernel.elf", build.kernel.clone());
    image.add("boot/limine/limine.conf", config.into_bytes());
    for file in [
        "limine-bios.sys",
        "limine-bios-cd.bin",
        "limine-uefi-cd.bin",
    ] {
        image.add(&format!("boot/limine/{file}"), read(&limine.join(file))?);
    }
    let bytes = image.build(
        "boot/limine/limine-bios-cd.bin",
        "boot/limine/limine-uefi-cd.bin",
    );
    fs::write(iso, bytes).map_err(|e| format!("no se pudo escribir {}: {e}", iso.display()).into())
}

fn run(firmware: Firmware, program: &[&str]) -> Result {
    start(firmware, || build_iso(program))
}

/// Enciende la máquina virtual con la ISO que se genere, una vez apagada.
fn start(firmware: Firmware, build: impl FnOnce() -> Result<PathBuf>) -> Result {
    let folder = root().join("vm");
    fs::create_dir_all(&folder)?;
    let serial_log = folder.join("serie.log");
    let name = vm_name();
    let vm = Vm {
        name: &name,
        folder: &folder,
        serial_log: &serial_log,
        megabytes: MEMORY_MEGABYTES,
        processors: processors(Firmware::Bios),
    };

    if !vm.exists()? {
        vm.create()?;
    } else if vm.is_on()? {
        // Encendida tiene bloqueada la ISO. El disco aguanta el corte: como mucho se
        // pierde lo del último segundo.
        vm.power_off()?;
        wait_off(&vm)?;
    }
    let iso = build()?;
    // El disco se conserva de una vez para otra.
    let disk = folder.join("disco.vhd");
    enlarge_disk(Some(&vm), &disk)?;
    if !disk.exists() {
        vbox::create_disk(&disk, DISK_MEGABYTES)?;
    }
    vm.configure(&iso, Some(&disk), firmware, true)?;
    vm.start("gui")?;
    println!("Puerto serie: {}", serial_log.display());
    Ok(())
}

/// Los discos de versiones anteriores eran más pequeños. Lo que tenían pasa a uno del tamaño
/// de ahora, y ellos se guardan con otro nombre.
fn enlarge_disk(vm: Option<&Vm>, disk: &Path) -> Result {
    let new = disk.with_extension("nuevo.vhd");
    if !disk.exists() && new.exists() {
        // Se cortó justo entre los dos cambios de nombre.
        return vbox::move_disk(&new, disk);
    }
    // El archivo lleva 512 bytes además del contenido.
    let megabytes = match fs::metadata(disk) {
        Ok(data) => data.len() >> 20,
        Err(_) => return Ok(()),
    };
    if megabytes >= DISK_MEGABYTES as u64 {
        return Ok(());
    }
    let name = disk.file_stem().and_then(|name| name.to_str());
    let old = disk.with_file_name(format!("{}-{megabytes}.vhd", name.unwrap_or("disco")));
    if old.exists() {
        return Err(format!("{} ya existe: cámbiale el nombre", old.display()).into());
    }
    if new.exists() {
        // Lo que quedó a medias. Puede no estar en la lista de VirtualBox.
        let _ = vbox::forget_disk(&new);
        fs::remove_file(&new)?;
    }
    println!("El disco pasa de {megabytes} a {DISK_MEGABYTES} MB…");
    if let Some(vm) = vm {
        vm.remove_disk()?;
    }
    vbox::create_disk(&new, DISK_MEGABYTES)?;
    if !disk::grow(disk, &new)? {
        println!("No es un disco de mi-os: se empieza con uno vacío");
    }
    vbox::move_disk(disk, &old)?;
    vbox::move_disk(&new, disk)?;
    println!("El anterior queda en {}", old.display());
    Ok(())
}

fn wait_off(vm: &Vm) -> Result {
    let start = Instant::now();
    loop {
        // Mientras se cierra la ventana, VirtualBox puede rechazar la consulta.
        let busy = vm.is_on().and_then(|on| Ok(on || vm.is_locked()?));
        if let Ok(false) = busy {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(10) {
            busy?;
            return Err(format!("la máquina {} no se apaga", vm.name).into());
        }
        thread::sleep(Duration::from_millis(200));
    }
}

struct Scenario<'a> {
    name: &'a str,
    firmware: Firmware,
    command_line: &'a str,
    disk: bool,
    /// Con tarjeta de red y salida a Internet.
    network: bool,
    /// Lo que se teclea, y tras qué texto del puerto serie.
    keys: &'static [(&'static str, &'static str)],
    /// Textos que deben aparecer en el puerto serie. El último cierra la prueba.
    expected: &'static [&'static str],
}

const SCENARIOS: [Scenario; 61] = [
    Scenario {
        name: REGISTRY,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\registro.exe;C:\Pruebas\registro.exe tandas",
        disk: true,
        network: false,
        keys: &[],
        // Lo demás lo mira `compare_saved`.
        expected: &["en memoria: 2904", "en el disco: 2904", PROGRAMS_DONE],
    },
    Scenario {
        name: TYPES,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\tipos.exe todo",
        disk: true,
        network: false,
        keys: &[],
        // Lo demás lo mira `compare_saved`.
        expected: &[
            "de uno que no está: 800A0035",
            "potencia: 80070057",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: JOBS,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\trabajos.exe",
        disk: true,
        network: false,
        keys: &[],
        // Lo demás lo mira `compare_saved`.
        expected: &["frenado: true", PROGRAMS_DONE],
    },
    Scenario {
        name: MODEL,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\enriquecido.exe comparar modelo;C:\Pruebas\enriquecido.exe comparar modelo2;C:\Pruebas\enriquecido.exe comparar servicios",
        disk: true,
        network: false,
        keys: &[],
        expected: &["-- por nombre", PROGRAMS_DONE],
    },
    Scenario {
        name: "reg",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Windows\System32\reg.exe add HKCU\Software\prueba\uno /v n /t REG_DWORD /d 42;C:\Windows\System32\reg.exe add HKCU\Software\prueba /v v /t REG_MULTI_SZ /d a\0b;C:\Windows\System32\reg.exe query HKCU\Software\prueba /s /z;C:\Windows\System32\reg.exe export HKCU\Software\prueba C:\Pruebas\p.reg;C:\Windows\System32\reg.exe delete HKCU\Software\prueba /f;C:\Windows\System32\reg.exe query HKCU\Software\prueba;C:\Windows\System32\reg.exe import C:\Pruebas\p.reg;C:\Windows\System32\reg.exe query HKCU\Software\prueba /s /f 42;C:\Windows\System32\reg.exe copy HKCU\Software\prueba HKCU\Software\otra;C:\Windows\System32\reg.exe compare HKCU\Software\prueba HKCU\Software\otra /s",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "    v    REG_MULTI_SZ (7)    a\\0b",
            "    n    REG_DWORD (4)    0x2a",
            "ERROR: El sistema no ha podido encontrar la clave o el valor del Registro",
            "Fin de la búsqueda: 1 coincidencias encontradas.",
            r"< Clave: HKEY_CURRENT_USER\Software\prueba\uno",
            "Resultado comparado: diferente",
            "[código de salida: 0x2]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "regedit",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\registro.exe regedit",
        disk: true,
        network: false,
        keys: &[
            (
                "editor abierto",
                "<foto regedit-abierto><tab><abajo><abajo><abajo><abajo><intro><foto regedit-cadena>cambiado<intro><arriba><intro><foto regedit-numero>ff<intro><abajo><f2>Nombre<intro><foto regedit-valores><arriba><arriba><supr><foto regedit-borrar><intro><mayús+tab><alt+e>n<foto regedit-menu>c<foto regedit-nueva>Delta<intro><alt+d>HKCU/Software/mi-os-regedit/Gamma<intro><f2>Omega<intro><alt+d>HKCU<intro><ctrl+f>aguja<foto regedit-buscar><intro><foto regedit-encontrado><f3><foto regedit-siguiente><f5><alt+d>HKCU/Software/mi-os-regedit/Alfa<intro><supr><intro><alt+d>HKCU/Software/mi-os-regedit<intro><ir 780,114><clic><ir 600,400><derecho><foto regedit-orden><esc><alt+f4>",
            ),
            ("pregunta: true", "<foto regedit-pregunta><intro>"),
        ],
        expected: &[
            "editor cerrado: exit code: 0",
            "\"Número\"=dword:000000ff",
            "\"Nombre\"=\"cambiado\"",
            r"[HKEY_CURRENT_USER\Software\mi-os-regedit\Delta]",
            // La que ha cambiado de nombre la había creado el otro programa.
            "mi-os-regedit\\Omega\n| creación: <2026> C:\\Pruebas\\registro.exe  MI-OS\\usuario\n| último cambio: <2026> C:\\Windows\\regedit.exe",
            r#"de vuelta: (["Beta", "Delta", "Omega"], 259) ([("Bytes", 3, 4), ("Nombre", 1, 18), ("Número", 4, 4), ("Varios", 7, 18)], 259)"#,
            r#"importado: ["Beta", "Delta", "Omega"]"#,
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "paquetes",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\paquetes.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "sin paquete: 1619",
            "mal escrita: 1605",
            "Prueba no quiere: por esto.",
            "instalar: 0",
            r#"primera: ["accion.txt", "datos", "grande.txt", "programa de prueba.exe"] ["dos.txt", "suelto.txt"]"#,
            "Número 4 [fe, ff, ff, ff]",
            "Bytes 3 [a, ff]",
            r#"claves Ok(["vacía"])"#,
            r#"tipo Some("MiOs.Prueba") Some("\"C:\\Users"#,
            "acceso directo true",
            r#"apuntado [Some("Prueba"), Some("1.0.0")"#,
            "funciona: Ok(Some(0))",
            "igual: true",
            "actualizar: 0",
            r#""programa de prueba.exe", "tres.txt"] []"#,
            "apuntado [None, None, None]",
            r#"apuntado [Some("Prueba"), Some("2.0.0")"#,
            "acción: \"Prueba-{11111111-2222-3333-4444-555555555501}\"",
            "diario: true",
            "quitar: 0",
            "quitado: [] []",
            "acceso directo false",
            "queda la carpeta: false",
            "falla: 1603",
            // Lo que hace un programa del paquete no lo sabe nadie más que él.
            r#"deshecho: ["accion.txt"] []"#,
            "otra carpeta: 0",
            "quitar con el paquete: 0",
            r#"["accion.txt"]"#,
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: WITH_COREUTILS,
        firmware: Firmware::Bios,
        // `env` busca las otras por el `PATH`, y `where` dice dónde están.
        command_line: r"ejecutar=C:\Windows\Unix\env.exe ls C:\Windows;C:\Windows\Unix\env.exe seq 41 42;C:\Windows\System32\where.exe sort;C:\Windows\System32\gestor.exe lista coreutils;C:\Windows\System32\where.exe notepad0;C:\Windows\System32\gestor.exe lista notepad0;C:\Windows\System32\gestor.exe lista taskman;C:\Windows\System32\taskmgr.exe --selfcheck;C:\Windows\System32\where.exe pinget;C:\Windows\System32\gestor.exe lista pinget;C:\Windows\System32\winget.exe --version;C:\Windows\System32\where.exe rustyard;C:\Windows\System32\gestor.exe lista rustyard;C:\Windows\Unix\rustyard.exe --version",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "Fonts",
            "Unix",
            "41\n42",
            r"C:\Windows\Unix\sort.exe",
            "[ya viene en el sistema]",
            r"C:\Windows\Unix\notepad0.exe",
            "[ya viene en el sistema]",
            "[ya viene en el sistema]",
            "\"error\":null",
            r"C:\Windows\Unix\pinget.exe",
            "[ya viene en el sistema]",
            r"System32\winget.exe --version",
            "0.",
            "[código de salida: 0x0]",
            r"C:\Windows\Unix\rustyard.exe",
            "[ya viene en el sistema]",
            "rustyard 0.",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "comunes",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\comunes.exe",
        disk: true,
        network: false,
        keys: &[
            ("ventana lista", "<foto comunes><ir 340,187><clic>"),
            (
                "elegido «canción.mp3», en total 1",
                "<mayús+abajo><mayús+abajo>",
            ),
            (
                "elegido «banco.xlsx», en total 3",
                "<foto comunes-varios><ir 340,143><clic>",
            ),
            (
                "ordenar por la columna 0",
                "<foto comunes-orden><ir 404,143><arrastrar 60,0><ir 360,118><clic>",
            ),
            ("pestaña 1", "<foto comunes-pestaña><ir 310,118><clic>"),
            (
                "pestaña 0",
                "<foto comunes-columna><ir 102,135><clic><ir 152,135><clic>",
            ),
            ("rama «Cocina»", "<abajo>"),
            ("rama «Mesa»", "<foto comunes-arbol><ir 170,155><clic>"),
            ("cambiando un nombre", "Banco<intro>"),
            ("nuevo nombre «Banco»", "<foto comunes-nombre><alt+f4>"),
        ],
        expected: &["adiós", PROGRAMS_DONE],
    },
    Scenario {
        name: "enriquecido",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\enriquecido.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto enriquecido-ventana><ir 205,293><clic>",
            ),
            ("enlace «http://ejemplo.es/uno»", "<ir 320,293><clic>"),
            ("enlace «http://ejemplo.es/dos»", "<ir 86,344><doble>"),
            ("elegido \"Final\"", "<ir 110,92><clic>"),
            ("botón «Negrita»", "<ir 326,92><clic>"),
            ("botón «Rojo»", "<ir 542,92><clic>"),
            ("botón «Centro»", "<fin><intro>nueva<mayús+inicio>"),
            (
                "elegido \"nueva\"",
                "<ctrl+c><fin> y <ctrl+v>x<ctrl+z><foto enriquecido-escrito><ir 635,92><clic>",
            ),
            (
                "guardado y leído, igual: true",
                "<ir 82,187><arrastrar 200,17><foto enriquecido-elegido><alt+f4>",
            ),
        ],
        expected: &[
            "modelo: copiar 0x0, se puede pegar 0x0 -1",
            r#"modelo: pegar 0x0 "uno dos\rtresdos" (15, 15) (0, -1)"#,
            r#"modelo: cortar 0x0 "dos\rtresdos""#,
            "modelo: letra -1 0 (0, 0)",
            "modelo: párrafo -1 0 (0, 2)",
            r#"modelo: historia 0x0 Some("uno dos\r")"#,
            r#"modelo: pegar texto 0x0 "uno \rtresdos""#,
            "modelo: copiar nada 0x1",
            "adiós",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "comunes-barras",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\comunes.exe",
        disk: true,
        network: false,
        keys: &[
            ("ventana lista", "<ir 153,447><arrastrar 50,0>"),
            ("deslizador: 7", "<ir 696,442><clic><clic><ir 102,84>"),
            ("aviso emergente «Iconos»", "<foto comunes-aviso><clic>"),
            ("orden 101", "<foto comunes-iconos><ir 221,84><clic>"),
            (
                "flecha de un botón",
                "<ir 148,84><clic><ir 704,484><arrastrar 200,120>",
            ),
            ("orden 103", "<foto comunes-lista><ir 322,230><doble>"),
            ("abrir 5", "<alt+f4>"),
        ],
        expected: &["adiós", PROGRAMS_DONE],
    },
    Scenario {
        name: "comunes-otros",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\comunes.exe otros",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto comunes-otros-ventana><ir 150,85><clic><foto comunes-otros-meses><ir 297,227><clic><ir 173,178><clic>",
            ),
            (
                "días (2026, 12, 15) a (2026, 12, 15)",
                "<ir 530,93><clic><foto comunes-otros-fecha><ir 545,213><clic>",
            ),
            ("se cierra el calendario", "<ir 370,127><clic><arriba>"),
            (
                "fecha 3: true (2026, 12, 27) 17:06",
                "<ir 372,195><doble>172",
            ),
            ("dirección 172.0.2.15", "<ir 370,229><clic><ctrl+c>"),
            (
                "tecla rápida 0x243",
                "<ir 420,297><clic><fin><mayús+inicio>Documentos<intro>",
            ),
            (
                "escrito «Documentos»",
                "<foto comunes-otros-escrito><ir 530,264><clic><foto comunes-otros-iconos><abajo><abajo><intro>",
            ),
            (
                "icono «Imágenes»",
                "<ir 311,405><clic><clic><foto comunes-otros-final><alt+f4>",
            ),
        ],
        expected: &[
            "fallos: 0",
            "fecha 2: true (2026, 12, 18) 17:05",
            "adiós",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "piezas",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\piezas.exe;C:\Pruebas\piezas.exe tareas;C:\Pruebas\piezas.exe formas;C:\Pruebas\piezas.exe cuadros;C:\Pruebas\piezas.exe sistema;C:\Pruebas\piezas.exe consola",
        disk: true,
        network: false,
        keys: &[
            // Poner «Pegar» delante de «Copiar» y quitar «Guardar».
            (
                "ventana lista",
                "<foto piezas-ventana><ir 400,85><doble><foto piezas-elegir><ir 140,238><clic><ir 470,238><clic><ir 363,303><clic><ir 470,310><clic><ir 363,335><clic><foto piezas-elegidos><ir 688,214><clic>",
            ),
            (
                "acaba de elegir",
                "<ir 762,283><clic><ir 724,169><clic><ir 480,169><clic><ir 70,277><clic><foto piezas-usada><alt+f4>",
            ),
            ("cuadro abierto", "<foto piezas-tareas><ir 393,433><clic>"),
            ("detalles a la vista: 1", "<foto piezas-detalles><alt+r>"),
            ("página 1", "<foto piezas-pagina><esc>"),
            ("formas listas", "<foto piezas-formas><ctrl+alt+k>"),
            ("puntero en marcha", "<foto piezas-sin-forma><alt+f4>"),
            ("colores a la vista", "<foto piezas-colores><esc>"),
            (
                "eligiendo",
                "<foto piezas-raiz>C:/<intro><foto piezas-dentro><esc>",
            ),
        ],
        expected: &[
            "barra: [100, 102, 101, 0]",
            "grupo 7: plegado 1",
            "orden del grupo 3",
            "pestaña cambiada en 1",
            "adiós",
            "cuadro cerrado: 0x0 2",
            "atajo 9: 0x4b0003",
            "forma quitada",
            "color elegido: 0 0000ff",
            "cuadro nuevo cerrado: 0x800704c7",
            "fallos de ventana: 0",
            "fallos de tareas: 0",
            "fallos de formas: 0",
            "fallos de cuadros: 0",
            "fallos de sistema: 0",
            "fallos de consola: 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "cuadros",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\cuadros.exe guardar;C:\Pruebas\cuadros.exe abrir",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro de guardar",
                "<ir 230,225><clic>Mis cosas<intro><foto cuadros-carpeta><intro><ir 420,557><clic>notas<intro>",
            ),
            (
                "cuadro de abrir",
                "<ir 250,399><clic><ir 420,276><doble><ir 420,295><clic><mayús+abajo><mayús+abajo><foto cuadros-varios><ir 700,592><clic>",
            ),
        ],
        expected: &[
            r"1 0x0: «C:\Users\usuario\Documents\Mis cosas\notas.txt», filtro 3",
            r"1 0x0: «C:\Pruebas|",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "cuadros-nuevos",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\cuadros.exe nuevo guardar;C:\Pruebas\cuadros.exe nuevo abrir;C:\Pruebas\cuadros.exe nuevo carpeta;C:\Pruebas\cuadros.exe nuevo cambios",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro nuevo de guardar",
                "<ir 285,574><clic><foto cuadros-nuevos-lista><abajo><intro><ir 400,574><clic><ir 480,574><clic><ir 420,541><clic>notas<foto cuadros-nuevos-guardar><ir 700,608><clic>",
            ),
            (
                "cuadro nuevo de abrir",
                "<ir 250,399><clic><ir 420,276><doble><foto cuadros-nuevos-abrir><esc>",
            ),
            (
                "cuadro nuevo de carpeta",
                "<ir 250,399><clic><ir 420,276><clic><foto cuadros-nuevos-carpeta><ir 683,592><clic>",
            ),
            (
                "cuadro nuevo de cambios",
                "<ir 260,574><clic>hola<ir 365,574><clic> <ir 610,574><clic><foto cuadros-nuevos-cambios><abajo><abajo><intro><ir 420,541><clic>otra<ir 700,608><clic>",
            ),
        ],
        expected: &[
            r"0x0
«C:\Users\usuario\Documents\notas.txt»",
            "letras 1, copia 0",
            r"0x0
«C:\Pruebas»",
            // Lo escrito y el teclado siguen en su sitio aunque el programa cambie los controles.
            "control 3: marcado 1\n    control 3: marcado 0\n    control 2: se abre",
            "escrito «hola»",
            "elegido 8",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "cuadros-otros",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\cuadros.exe color;C:\Pruebas\cuadros.exe letra;C:\Pruebas\cuadros.exe buscar;C:\Pruebas\cuadros.exe reemplazar;C:\Pruebas\cuadros.exe tareas",
        disk: true,
        network: false,
        keys: &[
            (
                "cuadro de color",
                "<ir 640,300><clic><ir 625,541><clic><foto cuadros-color><ir 322,541><clic>",
            ),
            ("cuadro de letra", "<foto cuadros-letra><intro>"),
            ("cuadro de buscar", "casa<foto cuadros-buscar><intro><esc>"),
            (
                "cuadro de reemplazar",
                "casa<tab>nido<foto cuadros-reemplazar><intro><esc>",
            ),
            // La primera vez que se pulsa «Guardar», el programa no deja cerrar.
            (
                "cuadro de tareas",
                "<foto cuadros-tareas><alt+o><alt+v><alt+g><foto cuadros-tareas-elegido><alt+g>",
            ),
        ],
        expected: &[
            "1 «Segoe UI»",
            "«casa» «»",
            "«casa» «nido»",
            "cuadro cerrado",
            "tareas: 0x0 100 201 1",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "normal",
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "¡Hola, mundo, desde kernel32.dll!",
            "cargo xtask gestor instalar brush",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DESKTOP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><foto escritorio-recien><win><esperar 1500><foto escritorio-menu>terminal<esperar 1000><foto escritorio-inicio><intro>",
            ),
            (r"C:\>", "echo hola desde su ventana<intro>"),
            // Al cerrar el menú, el teclado vuelve a la ventana de antes.
            (
                "\nhola desde su ventana",
                "<foto escritorio-consola><win><esperar 1500><esc><esperar 1500>echo de vuelta<intro>",
            ),
            // El menú del escritorio, que no tapa la consola, el de una carpeta, cambiarle el nombre
            // y lo que se resalta al pasar.
            (
                "\nde vuelta",
                "<ir 1000,700><derecho><esperar 1000><foto escritorio-esquina><esc><ir 400,300><clic>exit<intro><esperar 1500><ir 300,100><derecho><esperar 1000><foto escritorio-derecho><arriba><arriba><arriba><arriba><arriba><arriba><arriba><arriba><derecha><intro><esperar 2000><ir 60,60><esperar 500><foto escritorio-encima><derecho><esperar 1000><foto escritorio-carpeta><arriba><arriba><intro><esperar 1000>Cosas<foto escritorio-nombre><intro><esperar 1500><f2><esperar 1000>Mis cosas<intro><esperar 1500><foto escritorio-nombrada><derecho><esperar 1000><abajo><abajo><intro>",
            ),
            (
                r"Desktop\Mis cosas>",
                "echo hola> carta.txt<intro>exit<intro>",
            ),
            // Copiar y pegar al lado, comprimir, crear un acceso directo, cortar la copia y pegarla
            // en la carpeta, y las propiedades de la carpeta y del acceso directo.
            (
                "carta.txt",
                "<esperar 2000><ir 60,60><derecho><esperar 1000><abajo><abajo><abajo><abajo><intro><esperar 500><ctrl+v><esperar 2000><ir 60,60><derecho><esperar 1000><arriba><arriba><arriba><arriba><arriba><intro><esperar 2000><ir 60,60><derecho><esperar 1000><arriba><arriba><arriba><arriba><intro><esperar 1500><foto escritorio-copias><ir 60,155><clic><ctrl+x><esperar 500><ir 60,60><derecho><esperar 1000><foto escritorio-pegar><arriba><arriba><arriba><arriba><arriba><arriba><intro><esperar 2000><ir 60,60><derecho><esperar 1000><arriba><intro><esperar 2500><foto escritorio-propiedades><esc><esperar 1000><ir 60,250><derecho><esperar 1000><arriba><intro><esperar 2500><foto escritorio-acceso><esc><esperar 1000><ir 300,100><derecho><esperar 1000><arriba><arriba><arriba><arriba><arriba><intro>",
            ),
            (r"Desktop>", "dir /b /s<intro>exit<intro>"),
            (
                "\\Mis cosas - copia\\carta.txt",
                "<esperar 2000><ir 300,100><derecho><esperar 1000><arriba><arriba><arriba><derecha><abajo><esperar 500><foto escritorio-efectos><intro><esperar 1000><derecho><esperar 1000><arriba><arriba><intro><esperar 1500><foto escritorio-tiempo><esc><esperar 1000><ir 672,744><esperar 500><foto escritorio-barra><win><esperar 1500><ir 400,280><esperar 500><foto escritorio-anclado>terminal<esperar 1000><intro>",
            ),
            // Sus ajustes, en la carpeta del usuario.
            (r"C:\>", r"dir /b %LOCALAPPDATA%\RustShell<intro>"),
        ],
        expected: &[
            "\nhola desde su ventana",
            "\nde vuelta",
            "\\Mis cosas - copia\\carta.txt",
            "\ndesktop-effects.json",
        ],
    },
    Scenario {
        name: TASKBAR,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                r"> C:\Windows\RustShell\rust-shell.exe",
                "<esperar 8000><win><esperar 1500>terminal<esperar 1000><intro>",
            ),
            (
                r"C:\>",
                "echo la primera<intro><esperar 1000><win><esperar 1500>terminal<esperar 1000><intro><esperar 3000>echo la segunda<intro>",
            ),
            // El administrador de tareas, cada opción de su menú y los cuatro lados de la
            // pantalla.
            (
                "\nla segunda",
                r"<foto barra-dos><ir 581,744><clic><esperar 1000><foto barra-elegir><ir 200,744><derecho><esperar 1000><foto barra-menu><arriba><intro><esperar 8000><foto barra-tareas><ir 400,300><ctrl+mayús+esc><esperar 2500><foto barra-tareas-otra><alt+f4><esperar 2000><win><esperar 1500>administrador<esperar 1000><foto barra-tareas-buscar><intro><esperar 8000><foto barra-tareas-inicio><alt+f4><esperar 2000><win><esperar 1500>bloc<esperar 1000><intro><esperar 5000><foto barra-notas><alt+f4><esperar 2000><ir 200,744><derecho><esperar 1000><abajo><derecha><esperar 400><abajo><abajo><foto barra-buscar><intro><esperar 1500><foto barra-etiqueta><ir 200,744><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><derecha><esperar 400><abajo><foto barra-lados><intro><esperar 1500><foto barra-arriba><win><esperar 1500><foto barra-arriba-inicio><esc><esperar 1000><ir 200,24><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><derecha><esperar 400><abajo><abajo><intro><esperar 1500><foto barra-izquierda><win><esperar 1500><foto barra-izquierda-inicio><esc><esperar 1000><ir 35,150><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><derecha><esperar 400><abajo><abajo><abajo><intro><esperar 1500><foto barra-derecha><ir 989,735><clic><esperar 1500><foto barra-derecha-calendario><ir 500,650><clic><esperar 1000><ir 989,150><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><derecha><esperar 400><intro><esperar 1500><ir 200,744><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><abajo><derecha><esperar 400><intro><esperar 1500><foto barra-alineada><ir 600,744><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><abajo><abajo><abajo><abajo><derecha><esperar 400><intro><esperar 1500><foto barra-etiquetas><ir 680,744><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><abajo><abajo><derecha><esperar 400><abajo><foto barra-tamano><intro><esperar 1500><foto barra-pequena><ir 680,751><derecho><esperar 1000><abajo><abajo><derecha><esperar 400><abajo><abajo><intro><esperar 1500><foto barra-bandeja><ir 680,751><derecho><esperar 1000><abajo><abajo><abajo><derecha><esperar 400><abajo><abajo><abajo><intro><esperar 1500><ir 600,650><clic><esperar 2500><foto barra-escondida><ir 600,767><esperar 1500><foto barra-asomada><ir 400,300><clic><esperar 500>type %LOCALAPPDATA%\RustShell\settings.json<intro>",
            ),
        ],
        expected: &[
            "\nla segunda",
            "\"side\": \"Bottom\"",
            "\"search\": \"Label\"",
            "\"left\": true",
            "\"small\": true",
            "\"hide\": true",
            "\"combine\": \"Never\"",
            "\"hidden_icons\": false",
        ],
    },
    Scenario {
        name: STARTUP,
        firmware: Firmware::Bios,
        command_line: "",
        disk: true,
        network: false,
        keys: &[
            (
                "abierto: 1",
                "ls 'a b' | cat > /x_1; echo $((2*3)) \\ #{}<intro>",
            ),
            ("abierto: 2", "x"),
        ],
        expected: &[
            r#"línea: "ls 'a b' | cat > /x_1; echo $((2*3)) \\ #{}\r\n""#,
            "tecla: 0x58",
            "[código de salida: 0x3]",
            "abierto: 3",
            "respuesta: true",
            "se ha cerrado sin leer ninguna tecla: no se vuelve a abrir",
            "cargo xtask gestor instalar brush",
        ],
    },
    Scenario {
        name: "comparar",
        firmware: Firmware::Bios,
        command_line: COMPARE,
        disk: true,
        network: true,
        keys: &[],
        expected: &[PROGRAMS_DONE],
    },
    Scenario {
        name: "extras",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\extras.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "contexto: 0",
            "anterior: 0",
            "quitarlo: 1, 0",
            "composición: 0x0 0",
            "marco pintado: 0x0 0",
            "límites: 0x0 true",
            "oscuro: 0x80263001",
            "extender: 0x80263001",
            "esperar: 0x80263001",
            "temas: 0 0",
            "tema: 0, error 0x80070490",
            "animación: 0 0 0",
            "sin nombre: true",
            "precisión: [10, 1000000], 97 97",
            "tarjetas: 0 0",
            "cualquiera: 2",
            "alias m»: 266 «»",
            "from 0»: 263 «»",
            "cortado: 1, 236, 0xcc",
            r#"1, 0: Ok("")"#,
            "cortado: 1, 252, 0xcc",
            r#"1, 9: Ok("Pequeña\0")"#,
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "sueltas",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\sueltas.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "abrir acceso: 1 \"uno dos\"",
            "enlaces: bien",
            "cadena del portapapeles: bien",
            "ratón fingido y última ventana activa: bien",
            "ventana de otro programa: bien",
            "ventana con forma: bien",
            "dibujos de los menús: bien",
            "atajos del registro: bien",
            "teclado en la ventana activa: bien",
            "dibujos del programa: bien",
            r#"letras: 106 ["Courier New", "Cousine", "Segoe Fluent Icons", "Segoe MDL2 Assets", "Segoe UI", "Selawik"]"#,
            r#"[("Segoe UI", "Normal", 400, 4), ("Segoe UI", "Cursiva", 400, 4), ("Segoe UI", "Negrita", 700, 4)"#,
            "hay red: 1 1",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: COMPLETED,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\completas.exe comparar <servidor> <nul;C:\Pruebas\completas.exe propias",
        disk: true,
        network: true,
        keys: &[],
        // Lo demás lo mira `compare_with_windows`.
        expected: &["todo bien", PROGRAMS_DONE],
    },
    Scenario {
        name: WATCHING,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\vigilancia.exe <servidor>",
        disk: true,
        network: true,
        keys: &[],
        // Si algo va mal, termina con otro código.
        expected: &[
            "parar: 0 1",
            "clase de otro: 0x40",
            "puesto: 1 0x0",
            "sigue activo: 0 0",
            "conexión: Some((5, true, true))",
            r#"discos: ["0 C:", "_Total"]"#,
            "volcado entero: 1 [7, 15, 3, 5, 4, 16, 9]",
            r#"escrito: "Hol→жa9""#,
            "ratón: [5, -7]",
            "sin atenderla: 1",
            "mensaje: 0 1460",
            "PNG roto: 0",
            "iconos de taskman: 1",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "teclado",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\teclado.exe",
        disk: true,
        network: false,
        keys: &[
            // Acento, borrado, flechas y mayúsculas al editar una línea.
            (
                "nombre: ",
                "jos´exx<atrás><atrás> pèrez<inicio><supr>J<fin> ñ@<intro>",
            ),
            // La línea anterior, del historial.
            ("otra vez: ", "<arriba>!<intro>"),
            ("pulsa teclas", "a<arriba>€<f1><intro>"),
            ("modo terminal", "x<izquierda>ñ<supr>."),
            ("sin eco", "k<f1>"),
            ("pulsa Ctrl+C", "<ctrl+c>"),
            ("ahora sin atenderlo", "<ctrl+c>"),
        ],
        expected: &[
            r#"leído: "José pèrez ñ@\r\n""#,
            r#"leído: "José pèrez ñ@!\r\n""#,
            "tecla 0x41 Some('a') 0x20",
            r"tecla 0x26 Some('\0') 0x120",
            "tecla 0x45 Some('€') 0x29",
            r"tecla 0x70 Some('\0') 0x20",
            r#"bytes: "x\u{1b}[Dñ\u{1b}[3~""#,
            r#"posición: "\u{1b}[5;9R" [8, 4]"#,
            "_getch: [107, 0, 59]",
            "aviso de la consola: 0",
            "[código de salida: 0xc000013a]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECTWRITE,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\directwrite.exe medir C:\Windows\Fonts;C:\Pruebas\directwrite.exe;C:\Pruebas\directwrite.exe colocar C:\Windows\Fonts;C:\Pruebas\directwrite.exe analizar C:\Windows\Fonts",
        disk: true,
        network: false,
        keys: &[],
        // Lo primero, con los números que da Windows con las mismas fuentes.
        expected: &[
            "  tramo 0 3 en 0.000 17.000, tamaño 14: [2, 100, 2] 9.030 8.695 9.030 [0, 1, 2]",
            "directwrite: hecho",
            "familia Segoe UI",
            "directwrite: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "gdiplus",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\gdiplus.exe",
        disk: true,
        network: false,
        keys: &[],
        // Lo que da Windows con las mismas fuentes.
        expected: &[
            "borde suavizado: [0, 0, 64, 128, 128, 128, 64, 0] 0xffff0000",
            "mezcla: 0xc05500aa",
            "sustituye: 0x400000ff",
            "prestado: 4 0xff00ff00",
            "región 3: [5.0, 5.0, 45.0, 40.0], de GDI 3 [5, 5, 50, 45]",
            "al revés: [1.0, -0.0, -0.0, 0.125, -2.5, -2.25]",
            "familia que no está: 14",
            "Selawik 16: 2048 2210 514 2724",
            "  \"Hola que tal, mundo\" normal: 154.0 23.3, 19 en 1",
            "  \"una\\ndos\" ajustado: 26.2 42.6, 7 en 2",
            "  trozo [36.0, 0.0, 26.0, 22.0]",
            "  se dibuja: true",
            "vuelta 5: 2x3 000055 001055 100055 101055 200055 201055",
            "al doble: ff001055 ff001055 ff101055 ff101055 ff201055 ff201055",
            "cambiada: 0xff1000ee",
            "en GDI: 0x302010 0xffffff",
            "dibujado en GDI: 0xff",
            "png: 20 iguales, 200 100 ppp",
            "bmp: (5, 4), 200 100 ppp",
            "cuadro 1 de 2: 0 0xff0000ff 0xffff0000",
            "propiedad 0x5100: 4 [10, 0, 0, 0, 20, 0, 0, 0]",
            "lo que no es una imagen: 2",
            "gdiplus: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: LETTERS,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\directwrite.exe vertical C:\Windows\Fonts;C:\Pruebas\directwrite.exe colores C:\Windows\Fonts;C:\Pruebas\directwrite.exe woff2 C:\Windows\Fonts;C:\Pruebas\directwrite.exe conjuntos C:\Windows\Fonts;C:\Pruebas\directwrite.exe remotas C:\Windows\Fonts",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "directwrite: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "moderno",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\moderno.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "trabajo suelto: bien",
            "dos temporizadores que se cierran solos: bien",
            "temporizador a una hora: bien",
            "recibe el temporizador: bien",
            "temporizador repetido: bien",
            "temporizador parado: bien",
            "temporizador adelantado: bien",
            "avisar a los demás procesadores: bien",
            "objeto a otro hilo: bien",
            "referencia para todos los hilos: bien",
            "clase propia: bien",
            "clase quitada: bien",
            "no queda ninguna referencia: bien",
            "formatos: 1 3 [1, 13, 15, 0]",
            "ayudante de arrastrar: bien",
            r"tecla 36: 36 1'6' 1'&' 1'6' 1'¬' 0'\0'",
            r"tecla de: 800000b4 -1'´' -1'¨' -1'´' 1'{' 0'\0'",
            "pantalla: 1 12 1",
            "cuenta del hilo: 1 2 0 true",
            "la de siempre del menú: -1 20 1",
            "copia: 0 hola",
            "copia de lo que no está: 80070002",
            "moderno: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "operaciones",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\operaciones.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "operaciones: hecho",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "letras",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\letras.exe",
        disk: true,
        network: false,
        keys: &[("letras dibujadas", "<foto letras-ventana><alt+f4>")],
        expected: &["[código de salida: 0x0]", PROGRAMS_DONE],
    },
    Scenario {
        name: "ventanas",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\ventanas.exe",
        disk: true,
        network: false,
        // La zona de dibujo empieza en (58, 101), tras el marco, el título y el menú.
        keys: &[
            ("ventana lista", "ñ<ir 268,301><clic>"),
            ("suelto: 210 200", "<rueda 1>"),
            // Casilla, botón y respuesta con el teclado.
            ("rueda: 120", "<ir 90,171><clic>"),
            ("casilla: 1", "<ir 128,136><clic>"),
            ("orden: 0x1\n", "<foto mensaje><tab><intro>"),
            // El menú, con el ratón, con el teclado y con un atajo.
            (
                "respuesta: 7",
                "<ir 75,91><clic><ir 110,115><foto menu><clic>",
            ),
            // Alt sola marca la barra sin abrir nada, y desde ella se elige una orden.
            ("orden: 0x64", "<alt><foto menu-marcado><derecha><intro>"),
            // Se baja a un menú, y al dejarlo se vuelve a la barra.
            ("orden: 0x66", "<alt><abajo>"),
            (
                "menú: se abre",
                "<foto menu-abierto><esc><foto menu-otra-vez>a",
            ),
            ("menú: se abre", "<alt>"),
            ("menú: sale", "<f5>"),
            ("orden: 0x10064", "<ir 298,301><derecho>"),
            ("menú suelto", "<ir 320,336><clic>"),
            // Mover, cambiar de tamaño, maximizar y cerrar.
            ("elegido: 32", "<ir 200,65><arrastrar 100,40>"),
            (
                "colocada: Rect { left: 150,",
                "<ir 545,385><arrastrar 50,-30>",
            ),
            ("right: 600,", "<ir 300,105><doble>"),
            ("tamaño: 2", "<foto maximizada><alt+f4>"),
        ],
        expected: &[
            "naranja: 80ff Rect { left: 0, top: 0, right: 384, bottom: 241 }",
            "con el foco: true",
            "carácter: Some('ñ')",
            "botón izquierdo: 210 200",
            "menú: entra\nmenú: sale\norden: 0x66",
            "menú: entra\nmenú: se abre\nmenú: se abre\nmenú: sale\norden: 0x10064",
            "colocada: Rect { left: 150, top: 90, right: 550, bottom: 390 } 384 241",
            "colocada: Rect { left: 150, top: 90, right: 600, bottom: 360 } 434 211",
            "fondo del texto: f0f0f0",
            "tamaño: 2 1024 de [1024, 768]",
            "destruida",
            "fin: 0",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "vista",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\explorador.exe vista",
        disk: true,
        network: false,
        keys: &[(
            "vista lista",
            "<foto vista><ir 400,350><derecho><foto vista-fondo><esc><ir 100,125><derecho><foto vista-menu><esc><f2><foto vista-nombre>otro<intro><foto vista-otro><ir 100,107><doble><ir 100,143><arrastrar 0,-36><foto vista-movido><ir 100,143><clic><supr><foto vista-borrar><tab><intro><supr><intro><foto vista-borrado><ir 400,350><derecho><abajo><abajo><abajo><derecha><foto vista-agrupar><intro><foto vista-grupos><alt+f4>",
        )],
        expected: &[
            "lista 4: 0x0, [256, 256], tiene true, es la de antes: false",
            "ir 0x4000: 0x0, se ven 4",
            "acabar: 0x0\nquedan 0",
            "ventana: 0x0 «SHELLDLL_DefView»",
            "columnas: [\"Nombre\", \"Tamaño\", \"Tipo\", \"Fecha de modificación\", \"0x80070057\"]",
            "vaciar: 0x0\n  []",
            "  quitar: 0x0 [\"Notas\"]",
            "  ([(\"Muy pequeño (0 - 16 KB) (2)\", 0, 2), (\"Mediano (1 - 128 MB) (1)\", 2, 1), (\"Sin especificar (1)\", 3, 1)], [\"a2.txt\", \"a10.txt\", \"grande.bin\", \"Notas\"])",
            "sin grupos: 0x0 ([], [\"Notas\", \"a2.txt\", \"a10.txt\", \"grande.bin\"])",
            "pocas: 0x0 (0, [14, 10, 12])",
            "  en [(\"A - H (2)\", 0, 2), (\"I - P (1)\", 2, 1)]",
            "orden 12 -1: 0x0 [\"Notas\", \"grande.bin\", \"a10.txt\", \"a2.txt\"]",
            "otro: [\"Notas\", \"a2.txt\"] «2 elementos seleccionados»",
            "[\"a2 - copia.txt\"]",
            "creado: [\"Notas\", \"a2 - copia.txt\", \"a2.txt\", \"a10.txt\", \"b nuevo.txt\", \"grande.bin\"]",
            "elegido [\"otro\"]\nir a «otro» con 0x1001",
            "hay [\"otro\", \"a10.txt\", \"b nuevo.txt\", \"grande.bin\"]",
            "hay [\"otro\", \"b nuevo.txt\", \"grande.bin\"], elegido []",
            "carpeta: quedan 0",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECT2D,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\direct2d.exe cuentas;C:\Pruebas\direct2d.exe pintar;C:\Pruebas\direct2d.exe contextos;C:\Pruebas\direct2d.exe dibujos;C:\Pruebas\direct2d.exe",
        disk: true,
        network: false,
        keys: &[("dibujado: 0x0", "<foto direct2d-ventana><alt+f4>")],
        expected: &["dibujado: 0x0\nquedan 0\nfábrica: quedan 0", PROGRAMS_DONE],
    },
    Scenario {
        name: "papelera",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\explorador.exe papelera",
        disk: true,
        network: false,
        keys: &[
            ("ventana 1", "<foto papelera-carpeta>"),
            ("ventana 2", "<foto papelera-elegido>"),
            ("ventana 3", "<foto papelera-vacia>"),
            ("cuadro 1", "<foto papelera-propiedades><intro>"),
            ("cuadro 2", "<foto papelera-acerca><intro>"),
            ("cuadro 3", "<foto papelera-formatear><intro>"),
        ],
        expected: &[
            "vacía: (0, 0), otra vez 0x8000ffff",
            "borrar [\"dos.txt\"]: 0x0, hay (2, 9)",
            "  «carpeta» de «<raíz>», 6 bytes, true",
            "restaurar: 0x0 0x0, hay (0, 0)",
            "  carpeta\\dentro\\b.txt: Some(\"bb\")",
            "vaciar: 0x0, hay (0, 0)",
            "imagen: 0x0, 48 x 48",
            "almacén: 0x0, hay true, tamaño 5",
            "por la carpeta: 0x0 «datos.txt»",
            "preparar: 0x80070003 0x0 true",
            "enseñar un archivo: 0x0",
            "ventana 3: «Papelera de reciclaje»",
            "acerca de: 1",
            "formatear: 0xfffffffd",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "arrastrar",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\explorador.exe arrastrar",
        disk: true,
        network: false,
        // Hasta la zona que admite datos, hasta una que no, y uno que se cancela.
        keys: &[
            (
                "ventana lista",
                "<foto iconos><ir 120,250><arrastrar 200,0>",
            ),
            ("arrastre 1:", "<ir 120,250><arrastrar 60,40>"),
            ("arrastre 2:", "<ir 120,250><clic>"),
            ("arrastre 3:", "<alt+f4>"),
            // Reemplazar: no y sí. Borrar: no y sí.
            ("pregunta 0", "<foto pregunta><tab><intro>"),
            ("pregunta 1", "<intro>"),
            ("pregunta 2", "<foto borrar><tab><intro>"),
            ("pregunta 3", "<intro>"),
        ],
        expected: &[
            "puesto: 0x0, «texto arrastrado», «de un flujo», 0x80040064",
            "suelto: 0x0, «texto arrastrado», «de un flujo», 0x80040064",
            "vacío: 0x80040064",
            "referencias: 0",
            "entra: «texto arrastrado», se permite 3",
            "suelta: «texto arrastrado» en [320, 250]",
            "arrastre 1: 0x40100, efecto 1, quedan (0, 0)",
            "arrastre 2: 0x40100, efecto 0, quedan (0, 0)",
            "arrastre 3: 0x40101, efecto 0, quedan (0, 0)",
            "quitar: 0x0, quedan 0",
            "respuesta 0: 0, cancelado 1, «uno.txt» «dos.txt»",
            "respuesta 1: 0, cancelado 0, «uno.txt» «uno.txt»",
            "respuesta 2: 1223, cancelado 1, «uno.txt» «uno.txt»",
            "respuesta 3: 0, cancelado 0, «» «uno.txt»",
            "[código de salida: 0x0]",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: "controles",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\controles.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "ventana lista",
                "<foto barras><ir 120,110><foto barra-encima><clic><ir 633,270><foto marco-encima><arrastrar 0,80>",
            ),
            (
                "barra 1:",
                "<ir 633,90><clic><ir 633,490><clic><ir 300,513><arrastrar 60,0><ir 90,110><mantener 900>",
            ),
            (
                "barra 0:",
                "<foto barras-fin><ir 120,235><foto lista-encima><clic><abajo>",
            ),
            (
                "lista 3: 5",
                "<foto listas><ir 290,265><clic><mayús+arriba><mayús+arriba>",
            ),
            (
                "lista 4: 4",
                "<foto listas-varios><ir 120,307><foto desplegable-encima><clic><ir 120,360><foto desplegable-abierto><clic>",
            ),
            ("desplegable 6: 2", "<foto desplegable-elegido><f4><abajo>"),
            (
                "desplegable 6: 3",
                "<intro><foto desplegable-cerrado><ir 120,357><foto texto-encima><clic><fin> m´as",
            ),
            (
                "texto 10: \"Una línea más\"",
                "<mayús+inicio><foto texto-elegido><ctrl+c><fin><ctrl+v>",
            ),
            (
                "texto 10: \"Una línea másUna línea más\"",
                "<ctrl+z><ir 300,357><clic><fin>ab",
            ),
            (
                "texto 11: \"secretoab\"",
                "<foto clave><ir 120,395><clic><fin><intro>nueva",
            ),
            (
                r#"texto 13: "Varias líneas\r\nnueva\r\nque"#,
                "<arriba><mayús+abajo><mayús+abajo><foto varias-lineas><ir 480,427><clic><ctrl+a>M",
            ),
            (
                "texto 20: \"M",
                "<foto texto-desplegable>u<f4><foto texto-desplegable-abierto><abajo>",
            ),
            ("desplegable 20: 3", "<intro><foto controles-fin><alt+f4>"),
            ("diálogo listo", "<foto dialogo>Ana<tab>1234<tab><abajo>"),
            ("cambia 202", "<tab><tab><abajo><mayús+abajo>"),
            ("cambia 204", "<tab><abajo>"),
            ("cambia 205", "<tab>Hola<intro>mundo<tab><abajo>"),
            (
                "cambia 207",
                "<tab><abajo><alt+c><f4><foto dialogo-desplegado><esc><ir 400,236><derecho><foto menu-texto><esc><alt+n><foto dialogo-lleno><intro>",
            ),
        ],
        expected: &[
            "200: \"Ana\"",
            "201: \"1234\"",
            "202: \"Málaga\"",
            r#"206: "Hola\r\nmundo""#,
            "207: \"11:00\"",
            "frutas 2",
            "color 3",
            "dos 1",
            "fin: 1",
            PROGRAMS_DONE,
        ],
    },
    Scenario {
        name: DIRECT3D,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\direct3d.exe comparar <nul;C:\Pruebas\direct3d.exe superficie;C:\Pruebas\direct3d.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto direct3d-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto direct3d-maximizada><alt+f4>"),
        ],
        expected: &["triángulos dibujados", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: VULKAN,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\vulkan.exe comparar <nul;C:\Pruebas\vulkan.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto vulkan-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto vulkan-maximizada><alt+f4>"),
        ],
        expected: &["triángulo dibujado", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: OPENGL,
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\opengl.exe comparar <nul;C:\Pruebas\opengl.exe",
        disk: true,
        network: false,
        keys: &[
            (
                "en pantalla: 400x300",
                "<foto opengl-ventana><ir 300,65><doble>",
            ),
            ("en pantalla: 1024x", "<foto opengl-maximizada><alt+f4>"),
        ],
        expected: &["triángulo dibujado", "ventana cerrada", PROGRAMS_DONE],
    },
    Scenario {
        name: SHUTDOWN[0],
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\apagado.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: SHUTDOWN_EXPECTED,
    },
    Scenario {
        name: SHUTDOWN[1],
        firmware: Firmware::Efi,
        command_line: r"ejecutar=C:\Pruebas\apagado.exe",
        disk: true,
        network: false,
        keys: &[],
        expected: SHUTDOWN_EXPECTED,
    },
    Scenario {
        name: SHUTDOWN[2],
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\registro.exe reinicio",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "sin archivos: true",
            // De un registro anterior a que se apuntara quién lo cambia.
            "| último cambio: <2024> programa desconocido  usuario desconocido\n|     x\n\
             | creación: no se sabe\n",
            "versión: Some('1')",
            "versión: Some('2') (0, 1, 10, [104, 0, 111, 0, 108, 0, 97, 0, 0, 0])",
            "registro antiguo: 0",
            "autores al escribir: true",
            "del equipo: 0 0",
            r#"(0, "de todos")"#,
            r#"(0, "del usuario") ([".abc", ".xyz"], 259)"#,
            r#"0 (0, "de todos")"#,
            "fijas: 5 5",
            "vistas: bien",
            "archivos usados: 2",
            "tamaño contenido: true",
            "sin huecos: true",
            "se puede seguir: 0",
            r#"lista: (["volátil"], 259)"#,
            "Reiniciando.",
            "tras reiniciar: ([], 259) 21",
            "está todo: true (0, 1, 38, [])",
            // Tras reiniciar y pasar por varias copias del registro.
            "autores tras reiniciar: true",
            "equipo: 0",
            "ha crecido: true",
            "segundo: (0, 4, 4, [2, 0, 0, 0])",
            "cortado: 2",
            "otro proceso: 0",
            "tercera vez: (0, 1, 32, [])",
            "sigue: 23 0",
            "[ok] registro",
            "Apagando.",
        ],
    },
    Scenario {
        name: SHUTDOWN[3],
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\zona.exe reinicio",
        disk: true,
        network: false,
        keys: &[],
        expected: &[
            "de fábrica: true",
            "orden: true",
            "elegir: 0 |",
            "Tokio: Tokyo Standard Time (Tokyo Standard Time), estado false, -540 -540 minutos",
            "ahora: -540",
            "biblioteca de C: 9",
            "otro proceso: -540",
            "no existe: 1 Error: no hay ninguna zona con «Marte»",
            "varias: true",
            "Nueva York sin verano: Eastern Standard Time (Eastern Standard Time), estado false, 300 300 minutos",
            "orden: 0 Eastern Standard Time_dstoff|",
            "universal: UTC (Coordinated Universal Time), estado false, 0 0 minutos",
            "Reiniciando.",
            "tras reiniciar: India Standard Time (India Standard Time), estado false, -330 -330 minutos",
            "ahora: -330",
            "[ok] zona",
            "Apagando.",
        ],
    },
    Scenario {
        name: "bios-nucleo",
        firmware: Firmware::Bios,
        command_line: "prueba=nucleo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "bios-usuario",
        firmware: Firmware::Bios,
        command_line: "prueba=usuario",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "bios-disco",
        firmware: Firmware::Bios,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: con DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-nucleo",
        firmware: Firmware::Efi,
        command_line: "prueba=nucleo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-usuario",
        firmware: Firmware::Efi,
        command_line: "prueba=usuario",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "efi-disco",
        firmware: Firmware::Efi,
        command_line: "prueba=disco",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: con DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: STRESS[0],
        firmware: Firmware::Bios,
        command_line: "prueba=esfuerzo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: STRESS[1],
        firmware: Firmware::Efi,
        command_line: "prueba=esfuerzo",
        disk: true,
        network: false,
        keys: &[],
        expected: &["[ok] pruebas completadas"],
    },
    Scenario {
        name: "sin-dma",
        firmware: Firmware::Bios,
        command_line: "prueba=disco-sin-dma",
        disk: true,
        network: false,
        keys: &[],
        expected: &["Disco: sin DMA", "[ok] pruebas completadas"],
    },
    Scenario {
        name: POWER_CUTS[0],
        firmware: Firmware::Bios,
        command_line: "prueba=corte",
        disk: true,
        network: false,
        keys: &[],
        expected: &["recuperada: ", "asegurada: "],
    },
    Scenario {
        name: POWER_CUTS[1],
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\registro.exe corte",
        disk: true,
        network: false,
        keys: &[],
        expected: &["recuperada: ", "asegurada: "],
    },
    Scenario {
        name: "fallo-pagina",
        firmware: Firmware::Bios,
        command_line: "prueba=fallo-pagina",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "#PF fallo de página",
            "Hilo: inicio",
            "Al escribir en 0xfffff000dead0000: página no presente",
            "Sistema detenido.",
        ],
    },
    Scenario {
        name: "desbordamiento",
        firmware: Firmware::Bios,
        command_line: "prueba=desbordamiento",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "#DF doble fallo",
            "Hilo: recursivo",
            "Desbordamiento de pila en 0xffffd000",
            "Sistema detenido.",
        ],
    },
    Scenario {
        name: "interbloqueo",
        firmware: Firmware::Bios,
        command_line: "prueba=interbloqueo",
        disk: false,
        network: false,
        keys: &[],
        expected: &[
            "PÁNICO",
            "tests.rs",
            "interbloqueo: el cerrojo ya estaba tomado",
        ],
    },
    Scenario {
        name: "red",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Pruebas\red.exe;C:\Pruebas\completas.exe internet",
        disk: true,
        network: true,
        keys: &[],
        expected: &["[ok] red", "descarga cifrada: 200 true", PROGRAMS_DONE],
    },
    Scenario {
        name: "gestor",
        firmware: Firmware::Bios,
        command_line: r"ejecutar=C:\Windows\System32\gestor.exe ejecutar ripgrep -n licencia C:\Apps\ripgrep;C:\Apps\bin\rg.exe --color never --files C:\Apps\bin;C:\Windows\System32\gestor.exe novedades;C:\Windows\System32\gestor.exe quitar ripgrep;C:\Apps\bin\rg.exe",
        disk: true,
        network: true,
        keys: &[],
        expected: &[
            "Comprobada con su SHA-256",
            // Lo encuentra el propio ripgrep en su carpeta.
            "=Unlicense OR MIT",
            // La orden que pone el gestor, y que quita con la app.
            "\nC:\\Apps\\bin\\rg.exe\n",
            "[no se puede ejecutar: error 0xc0000034]",
            "al día",
            "ripgrep: quitada",
            PROGRAMS_DONE,
        ],
    },
];

fn test(names: &[&str]) -> Result {
    let selected: Vec<&Scenario> = SCENARIOS
        .iter()
        .filter(|s| names.is_empty() || names.contains(&s.name))
        .collect();
    if selected.is_empty() {
        let all = SCENARIOS.map(|s| s.name).join(", ");
        return Err(format!("no existe esa prueba; hay: {all}").into());
    }
    if names.is_empty() {
        components::check()?;
    }
    let build = build_all()?;
    let folder = root().join("target/test-vm");
    fs::create_dir_all(&folder)?;
    let next = AtomicUsize::new(0);
    let failures = AtomicUsize::new(0);
    thread::scope(|s| {
        for _ in 0..PARALLEL_VMS {
            s.spawn(|| {
                while let Some(scenario) = selected.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match test_scenario(scenario, &build, &folder) {
                        Ok(()) => println!("[ok] {}", scenario.name),
                        Err(e) => {
                            failures.fetch_add(1, Ordering::Relaxed);
                            println!("[FALLO] {}: {e}", scenario.name);
                        }
                    }
                }
            });
        }
    });
    println!("Salida y capturas: {}", folder.display());
    match failures.into_inner() {
        0 => Ok(()),
        n => Err(format!("fallan {n} de {} pruebas", selected.len()).into()),
    }
}

/// Con quién habla `sockets.exe`: él mismo en este Windows, mientras duren las pruebas.
struct LocalServer {
    process: Child,
    port: u16,
}

impl LocalServer {
    fn start() -> Result<Self> {
        let mut process = Command::new(programs_dir().join("sockets.exe"))
            .arg("servidor")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = process.stdout.take().ok_or("sin salida")?;
        let mut line = String::new();
        BufReader::new(output).read_line(&mut line)?;
        let port = line.trim().parse();
        // Aunque no se entienda lo que dice, hay que cerrarlo.
        let mut server = Self { process, port: 0 };
        server.port = port.map_err(|_| "el servidor de sockets.exe no arranca")?;
        Ok(server)
    }

    /// La línea con la dirección con la que se le llama desde un sitio.
    fn fill(&self, line: &str, address: &str) -> String {
        line.replace(SERVER, &format!("{address}:{}", self.port))
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Corta la corriente en momentos distintos y vuelve a encender. La máquina ya está
/// escribiendo.
fn cut_power(vm: &Vm, scenario: &Scenario) -> Result {
    let last = |what: &str| -> Result<Option<u64>> {
        let log = read(vm.serial_log)?;
        let log = String::from_utf8_lossy(&log);
        // El corte puede haber dejado a medias la última línea: vale la anterior.
        let mut numbers = log.rsplit(what).filter_map(|rest| rest.split_once('.'));
        Ok(numbers.find_map(|(number, _)| number.trim().parse().ok()))
    };
    for cut in 0..CUTS {
        thread::sleep(Duration::from_millis(cut * 397 % 1500));
        vm.power_off()?;
        wait_off(vm)?;
        let saved = last("asegurada: ")?;
        fs::remove_file(vm.serial_log)?;
        vm.start("headless")?;
        wait_output(vm, scenario)?;
        let found = last("recuperada: ")?;
        if saved.is_none() || found < saved {
            return Err(
                format!("se había asegurado {saved:?} y tras el corte hay {found:?}").into(),
            );
        }
    }
    Ok(())
}

fn test_scenario(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    if scenario.name == POWER_CUTS[0] {
        // Primero en este Windows, con muchos más cortes y también dentro del disco.
        let output = Command::new(env!("CARGO"))
            .current_dir(root())
            .args(["run", "--quiet", "--release", "--package", "cortes"])
            .output()?;
        if !output.status.success() {
            let text = [output.stdout, output.stderr].concat();
            return Err(format!("simulados:\n{}", String::from_utf8_lossy(&text)).into());
        }
    }
    if scenario.command_line == COMPARE {
        return test_compared(scenario, build, folder);
    }
    let server = match scenario.command_line.contains(SERVER) {
        true => Some(LocalServer::start()?),
        false => None,
    };
    let command_line = match &server {
        Some(server) => server.fill(scenario.command_line, HOST_FROM_VM),
        None => scenario.command_line.into(),
    };
    let scenario = &Scenario {
        command_line: &command_line,
        ..*scenario
    };
    let mut build = build.clone();
    if scenario.name == WITH_COREUTILS {
        build.files.extend(coreutils()?);
    }
    // En la otra, para ver sus iconos.
    if [WITH_COREUTILS, WATCHING].contains(&scenario.name) {
        build.files.extend(separate()?);
    }
    if [DESKTOP, TASKBAR].contains(&scenario.name) {
        build.files.extend(desktop()?);
        build.files.extend(separate()?);
    }
    let draws = [DIRECT3D, VULKAN, OPENGL].contains(&scenario.name);
    if draws {
        build.files.extend(graphics(scenario.name)?);
    }
    if scenario.name == STARTUP {
        build.files.push(Installed {
            destination: SHELL.into(),
            data: read(&programs_dir().join("arranque.exe"))?,
        });
    }
    let memory = match draws {
        true => DRAWING_MEMORY_MEGABYTES,
        false => TEST_MEMORY_MEGABYTES,
    };
    run_temporary(scenario, &build, folder, memory, None, |vm| {
        wait_output(vm, scenario)?;
        if POWER_CUTS.contains(&scenario.name) {
            return cut_power(vm, scenario);
        }
        if SHUTDOWN.contains(&scenario.name) {
            wait_off(vm)?;
        }
        Ok(())
    })?;
    if scenario.name == REGISTRY {
        compare_saved(folder, REGISTRY, "registro.exe", REGISTRY_OUTPUT)?;
    }
    if scenario.name == TYPES {
        compare_saved(folder, TYPES, "tipos.exe todo", TYPES_OUTPUT)?;
    }
    if scenario.name == JOBS {
        compare_saved(folder, JOBS, "trabajos.exe", JOBS_OUTPUT)?;
    }
    if scenario.name == MODEL {
        compare_saved(
            folder,
            MODEL,
            "enriquecido.exe comparar modelo",
            MODEL_OUTPUT,
        )?;
        for (line, saved) in [
            ("enriquecido.exe comparar modelo2", MODEL_2_OUTPUT),
            ("enriquecido.exe comparar servicios", SERVICES_OUTPUT),
        ] {
            compare_saved(folder, MODEL, line, saved)?;
        }
    }
    let letters: &[(&str, &str)] = match scenario.name {
        DIRECTWRITE => &[
            ("colocar", DIRECTWRITE_LAID),
            ("analizar", DIRECTWRITE_ANALYZED),
        ],
        LETTERS => &[
            ("vertical", DIRECTWRITE_VERTICAL),
            ("colores", DIRECTWRITE_COLORS),
            ("woff2", DIRECTWRITE_WOFF2),
            ("conjuntos", DIRECTWRITE_SETS),
            ("remotas", DIRECTWRITE_REMOTE),
        ],
        _ => &[],
    };
    for (mode, output) in letters {
        let line = format!(r"directwrite.exe {mode} C:\Windows\Fonts");
        compare_saved(folder, scenario.name, &line, output)?;
    }
    if scenario.name == DIRECT2D {
        let end = "fábrica: quedan 0\n";
        let (shapes, colors) = DIRECT2D_OUTPUT
            .split_once(end)
            .ok_or("a lo guardado de Direct2D le falta el final")?;
        let shapes = format!("{shapes}{end}");
        compare_saved(folder, DIRECT2D, "direct2d.exe cuentas", &shapes)?;
        compare_saved(folder, DIRECT2D, "direct2d.exe pintar", colors)?;
        compare_saved(
            folder,
            DIRECT2D,
            "direct2d.exe contextos",
            DIRECT2D_CONTEXTS,
        )?;
        compare_saved(folder, DIRECT2D, "direct2d.exe dibujos", DIRECT2D_EFFECTS)?;
    }
    if scenario.name == DIRECT3D {
        compare_saved(folder, DIRECT3D, "direct3d.exe superficie", SURFACE_OUTPUT)?;
    }
    if scenario.name == COMPLETED {
        let programs = windows_programs(&folder.join(scenario.name))?;
        compare_with_windows(
            scenario,
            folder,
            &programs,
            &[COMPLETED_LINE],
            server.as_ref(),
        )?;
    }
    if draws {
        // Windows tiene las suyas, pero prefiere las que estén junto al programa. Cada prueba
        // usa su carpeta: no se puede reemplazar una DLL que otra esté usando.
        let programs = windows_programs(&folder.join(scenario.name))?;
        for library in graphics_sources(scenario.name)?
            .iter()
            .flat_map(|source| &source.libraries)
        {
            fs::copy(library, programs.join(&*file_name(library)))?;
        }
        let (built, name) = VULKAN_LIBRARY;
        fs::copy(programs_dir().join(built), programs.join(name))?;
        let line = format!("{}.exe comparar", scenario.name);
        compare_with_windows(scenario, folder, &programs, &[&line], None)?;
    }
    Ok(())
}

/// Ejecuta `COMPARED` en mi-os y después aquí.
fn test_compared(scenario: &Scenario, build: &Build, folder: &Path) -> Result {
    let server = LocalServer::start()?;
    let lines = COMPARED.map(|line| format!("{TESTS}\\{} <nul", server.fill(line, HOST_FROM_VM)));
    let command_line = format!("ejecutar={}", lines.join(";"));
    let scenario = &Scenario {
        command_line: &command_line,
        ..*scenario
    };
    run_temporary(scenario, build, folder, TEST_MEMORY_MEGABYTES, None, |vm| {
        wait_output(vm, scenario)
    })?;
    let programs = windows_programs(folder)?;
    compare_with_windows(scenario, folder, &programs, &COMPARED, Some(&server))
}

/// Arranca en una máquina temporal, que se borra al acabar. `watch` espera el
/// resultado con ella encendida, y después se guarda una captura. El disco también es
/// temporal, salvo que se dé uno para conservar.
fn run_temporary(
    scenario: &Scenario,
    build: &Build,
    folder: &Path,
    megabytes: u32,
    kept_disk: Option<&Path>,
    watch: impl FnOnce(&Vm) -> Result,
) -> Result {
    let file = |extension: &str| folder.join(format!("{}.{extension}", scenario.name));
    let (iso, serial_log, png) = (file("iso"), file("log"), file("png"));
    let temporary = file("vhd");
    let disk = kept_disk.unwrap_or(&temporary);
    let name = format!("{}-test-{}", vm_name(), scenario.name);
    let vm = Vm {
        name: &name,
        folder,
        serial_log: &serial_log,
        megabytes,
        processors: processors(scenario.firmware),
    };

    // Restos de una prueba interrumpida.
    if vm.exists()? {
        if vm.is_on()? {
            vm.power_off()?;
            wait_off(&vm)?;
        }
        if kept_disk.is_some() {
            vm.remove_disk()?;
        }
        vm.delete()?;
    }
    for old in [&serial_log, &png, &temporary] {
        if old.exists() {
            fs::remove_file(old)?;
        }
    }

    write_iso(&iso, build, scenario.command_line)?;
    vm.create()?;
    let result = (|| {
        if kept_disk.is_some() {
            enlarge_disk(None, disk)?;
        }
        if scenario.disk && !disk.exists() {
            let megabytes = match scenario.name {
                "bios-disco" => SMALL_DISK_MEGABYTES,
                _ if kept_disk.is_some() => DISK_MEGABYTES,
                _ => TEST_DISK_MEGABYTES,
            };
            vbox::create_disk(disk, megabytes)?;
        }
        let disk = scenario.disk.then_some(disk);
        vm.configure(&iso, disk, scenario.firmware, scenario.network)?;
        if [COMPARE, WATCHING, COMPLETED].contains(&scenario.name) {
            vm.reach_localhost()?;
        }
        let started = vm.start("headless");
        let output = started.and_then(|()| watch(&vm));
        if output.is_err() {
            // Por si es cosa de VirtualBox. Con la máquina se borrarían.
            for (log, copy) in vm.logs().iter().zip(["vbox.log", "encendido.log"]) {
                let _ = fs::copy(log, file(copy));
            }
        }
        let mut shot = Ok(());
        if vm.is_on()? {
            shot = vm.screenshot(&png);
            vm.power_off()?;
        }
        wait_off(&vm)?;
        output.and(shot)
    })();
    // Al borrar la máquina se borra el disco que tenga puesto.
    let kept = match kept_disk {
        Some(disk) => vm.remove_disk().and_then(|()| vbox::forget_disk(disk)),
        None => Ok(()),
    };
    kept?;
    let deleted = vm.delete();
    result.and(deleted)
}

/// Copia los programas de prueba a una carpeta sin las DLL de mi-os. Donde se compilan,
/// Windows usaría algunas, como `version.dll`, en lugar de las suyas.
fn windows_programs(folder: &Path) -> Result<PathBuf> {
    let folder = folder.join("programas");
    fs::create_dir_all(&folder)?;
    for (name, _) in PROGRAMS.iter().filter(|(_, place)| *place == TESTS) {
        fs::copy(programs_dir().join(name), folder.join(name))?;
    }
    fs::write(folder.join("comunes.exe.manifest"), MODERN_CONTROLS)?;
    Ok(folder)
}

/// Ejecuta en este Windows los mismos programas y compara lo que escriben y el
/// código con el que terminan.
fn compare_with_windows(
    scenario: &Scenario,
    folder: &Path,
    programs: &Path,
    lines: &[&str],
    server: Option<&LocalServer>,
) -> Result {
    let bytes = read(&folder.join(format!("{}.log", scenario.name)))?;
    let log = String::from_utf8_lossy(&bytes).replace('\r', "");
    let folder = &folder.join("windows");
    let fill = |line: &str, address| match server {
        Some(server) => server.fill(line, address),
        None => line.to_owned(),
    };
    fs::create_dir_all(folder)?;
    let mut differences = String::new();
    for line in lines {
        let (name, arguments) = line.split_once(' ').unwrap_or((line, ""));
        let output = Command::new(programs.join(name))
            .raw_arg(fill(arguments, "127.0.0.1"))
            .current_dir(folder)
            .stdin(Stdio::null())
            .output()?;
        let expected = String::from_utf8_lossy(&output.stdout).replace('\r', "");
        let code = output.status.code().unwrap_or_default() as u32;

        let start = format!("> {TESTS}\\{} <nul\n", fill(line, HOST_FROM_VM));
        differences += &differences_in(&log, &start, line, &expected, code);
    }
    no_differences(&differences)
}

/// Compara lo que ha escrito un programa en mi-os con lo que escribía en Windows.
fn compare_saved(folder: &Path, scenario: &str, line: &str, expected: &str) -> Result {
    let bytes = read(&folder.join(format!("{scenario}.log")))?;
    let log = String::from_utf8_lossy(&bytes).replace('\r', "");
    let expected = expected.replace('\r', "");
    let start = format!("> {TESTS}\\{line}\n");
    no_differences(&differences_in(&log, &start, line, &expected, 0))
}

/// ¿Dicen lo mismo dos líneas? Los colores de Direct2D (`rojo.verde.azul/opacidad`, de 8 en 8)
/// pueden cambiar un poco, porque la tarjeta gráfica redondea a su manera.
fn is_same(actual: &str, expected: &str) -> bool {
    const LITTLE: i32 = 2;
    let color = |word: &str| -> Option<Vec<i32>> {
        let (parts, alpha) = word.split_once('/')?;
        let parts = parts
            .split('.')
            .chain([alpha])
            .map(|part| part.parse().ok());
        parts
            .collect::<Option<Vec<_>>>()
            .filter(|all| all.len() == 4)
    };
    let is_near = |(one, other): (&str, &str)| {
        let near = |(one, other): (&i32, &i32)| (one - other).abs() <= LITTLE;
        one == other
            || matches!((color(one), color(other)), (Some(one), Some(other))
                if one.iter().zip(&other).all(near))
    };
    let words = |line: &str| line.split(' ').count();
    words(actual) == words(expected) && actual.split(' ').zip(expected.split(' ')).all(is_near)
}

/// En qué se diferencia de Windows lo que ha escrito un programa en mi-os. Empieza
/// después de `start`.
fn differences_in(log: &str, start: &str, line: &str, expected: &str, code: u32) -> String {
    let result = log
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once("[código de salida: "))
        .and_then(|(output, rest)| Some((output, rest.split_once(']')?.0)));
    let Some((actual, actual_code)) = result else {
        return format!("{line}: no ha terminado en mi-os\n");
    };
    let mut differences = String::new();
    // Cuando un programa falla, el núcleo de mi-os añade una explicación.
    let failed = code >= 0x8000_0000;
    let mut actual_lines = actual.lines();
    for expected in expected.lines() {
        let actual = actual_lines.next().unwrap_or("(nada)");
        if !is_same(actual, expected) {
            differences += &format!("{line}:\n  Windows: {expected}\n  mi-os:   {actual}\n");
        }
    }
    if let (Some(extra), false) = (actual_lines.next(), failed) {
        differences += &format!("{line}: en mi-os sobra «{extra}»\n");
    }
    if actual_code != format!("{code:#x}") {
        differences += &format!("{line}: código {code:#x} en Windows y {actual_code} en mi-os\n");
    }
    differences
}

fn no_differences(differences: &str) -> Result {
    if differences.is_empty() {
        Ok(())
    } else {
        Err(format!("no coincide con Windows:\n{differences}").into())
    }
}

fn wait_output(vm: &Vm, scenario: &Scenario) -> Result {
    let expected = scenario.expected;
    let timeout = if scenario.name == COMPARE {
        // Son muchos programas seguidos, y a la vez que otras máquinas.
        2 * NETWORK_TIMEOUT
    } else if scenario.network {
        NETWORK_TIMEOUT
    } else if scenario.name == benchmark::NAME {
        // Aquí lo lento no es un fallo.
        5 * BOOT_TIMEOUT
    } else if scenario.name == LETTERS {
        // Escribe miles de líneas y baja letras.
        3 * BOOT_TIMEOUT
    } else if scenario.name == REGISTRY {
        // Escribe miles de valores.
        3 * BOOT_TIMEOUT
    } else if scenario.name == JOBS {
        // Mide durante unos segundos lo que gasta un programa.
        2 * BOOT_TIMEOUT
    } else if STRESS.contains(&scenario.name) {
        4 * BOOT_TIMEOUT
    } else if SHUTDOWN.contains(&scenario.name) {
        // Arranca tres veces.
        3 * BOOT_TIMEOUT
    } else if !scenario.keys.is_empty() {
        // Se va tecleando y haciendo fotos, y con otras máquinas encendidas va despacio.
        3 * BOOT_TIMEOUT
    } else {
        BOOT_TIMEOUT
    };
    let mut keys = scenario.keys.iter().peekable();
    let start = Instant::now();
    let mut failed_at = None;
    loop {
        // Antes de leer: si se acaba de apagar, ya está todo escrito. Mientras se cierra,
        // VirtualBox puede rechazar la consulta.
        let crashed = vm.crash().unwrap_or(None);
        let bytes = fs::read(vm.serial_log).unwrap_or_default();
        let output = String::from_utf8_lossy(&bytes);
        if let Some((_, typed)) = keys.next_if(|(after, _)| output.contains(after)) {
            vm.type_keys(typed)?;
            continue;
        }
        let missing = expected.iter().find(|text| !output.contains(**text));
        let Some(missing) = missing else {
            return Ok(());
        };
        // Tras un pánico se deja un momento para que acabe de salir el mensaje.
        if failed_at.is_none() && (output.contains("PÁNICO") || output.contains("EXCEPCIÓN")) {
            failed_at = Some(Instant::now());
        }
        if crashed.is_some()
            || failed_at.is_some_and(|at| at.elapsed() > Duration::from_secs(1))
            || start.elapsed() > timeout
        {
            let cause = crashed.map_or(String::new(), |state| {
                format!("la máquina virtual se ha detenido («{state}»); ")
            });
            return Err(format!("{cause}no aparece «{missing}». Puerto serie:\n{output}").into());
        }
        thread::sleep(Duration::from_millis(200));
    }
}
