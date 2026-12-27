//! `cargo xtask apps`: instala cada app del gestor en una máquina temporal, la usa y
//! dice cuáles funcionan. Los discos se conservan en `target/apps`, para no volver a
//! bajarlas; para empezar de cero basta con borrar esa carpeta.

use crate::{
    BOOT_TIMEOUT, Build, Installed, MANAGER, MEMORY_MEGABYTES, PROGRAMS_DONE, Result, Scenario,
    build_all, programs_dir, read, root, run_temporary, vbox::Firmware, vbox::Vm,
};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Máquinas a la vez: gastan más memoria que las de `test`.
const PARALLEL: usize = 3;
/// Las más grandes ocupan decenas de megabytes.
const TIMEOUT: Duration = Duration::from_secs(150);
/// Lo que se espera a que una app interactiva dibuje su pantalla.
const DRAWING_TIME: Duration = Duration::from_secs(6);
const SCREEN: &str = "pantalla";

struct App {
    id: String,
    commands: Vec<String>,
    expected: String,
    /// En cuál de los discos se instala: siempre en el mismo.
    disk: usize,
}

fn apps() -> Result<Vec<App>> {
    let list = fs::read_to_string(root().join("usuario/gestor/pruebas.txt"))?;
    let lines = list.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .enumerate()
        .map(|(index, line)| {
            let (id, rest) = line.split_once('|').ok_or("faltan campos en pruebas.txt")?;
            let (commands, expected) = rest.rsplit_once('|').ok_or("faltan campos")?;
            let id = id.trim().to_owned();
            let commands = commands.split(" ;; ").map(|arguments| {
                let arguments = arguments.trim();
                if let Some(line) = arguments.strip_prefix("orden ") {
                    return line.to_owned();
                }
                match arguments.strip_prefix("gestor ") {
                    Some(order) => format!("{MANAGER} {order}"),
                    None => format!("{MANAGER} ejecutar {id} {arguments}")
                        .trim_end()
                        .to_owned(),
                }
            });
            Ok(App {
                commands: commands.collect(),
                expected: expected.trim().to_owned(),
                disk: index % PARALLEL,
                id,
            })
        })
        .collect()
}

/// Quita los colores y demás órdenes para la terminal.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars().filter(|&c| c != '\r').peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
        } else {
            chars.next();
        }
    }
    plain
}

/// Lo que escribe la app en la última orden, sin lo que dice el gestor al instalarla.
fn last_output<'a>(log: &'a str, app: &App) -> Option<&'a str> {
    let start = format!("> {}\n", app.commands.last()?);
    let output = log.rsplit_once(start.as_str())?.1;
    let output = output.split_once("\n> ").map_or(output, |(one, _)| one);
    Some(
        output
            .rsplit_once("para arrancar\n")
            .map_or(output, |(_, output)| output),
    )
}

/// La app ha arrancado y ha acabado por su cuenta. El texto buscado también podría
/// aparecer en un mensaje de error.
fn has_worked(output: &str) -> bool {
    let code = output
        .rsplit_once("[código de salida: 0x")
        .and_then(|(_, rest)| u32::from_str_radix(rest.split_once(']')?.0, 16).ok());
    code.is_some_and(|code| code < 0x100) && !output.contains("Error: no se puede ejecutar")
}

/// Con la máquina encendida, espera el resultado.
fn watch(vm: &Vm, app: &App) -> Result {
    let start = Instant::now();
    let mut drawing_since = None;
    loop {
        thread::sleep(Duration::from_millis(300));
        let log = read(vm.serial_log).unwrap_or_default();
        let log = plain(&String::from_utf8_lossy(&log));
        let done = log.contains(PROGRAMS_DONE);
        if app.expected == SCREEN {
            let started = app.commands.last().is_some_and(|last| log.contains(last))
                && (log.contains("Instalada en") || !log.contains("bajando"));
            if !started {
                // La descarga acaba de empezar: aún no cuenta.
                drawing_since = None;
            } else if !done {
                let since = *drawing_since.get_or_insert_with(Instant::now);
                if since.elapsed() > DRAWING_TIME {
                    return Ok(());
                }
            }
            if done {
                return Err(reason(last_output(&log, app).unwrap_or(&log)).into());
            }
        } else if done {
            return match last_output(&log, app) {
                Some(output) if has_worked(output) && output.contains(&app.expected) => Ok(()),
                output => Err(reason(output.unwrap_or(&log)).into()),
            };
        }
        if log.contains("PÁNICO") || vm.crash().is_ok_and(|state| state.is_some()) {
            return Err("se cae mi-os".into());
        }
        if start.elapsed() > TIMEOUT || (log.is_empty() && start.elapsed() > BOOT_TIMEOUT) {
            return Err(format!("no termina; lo último: {}", reason(&log)).into());
        }
    }
}

/// Las líneas que mejor explican un fallo.
fn reason(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with(PROGRAMS_DONE)
                && !line.starts_with("[código de salida: 0x0]")
        })
        .collect();
    let first = lines.len().saturating_sub(3);
    let text: String = lines[first..].join(" / ").chars().take(400).collect();
    text
}

fn try_app(app: &App, build: &Build, folder: &Path, disk: &Path) -> Result {
    // Al final, qué le falta: así queda apuntado en el registro.
    let commands = app.commands.join(";");
    let scenario = Scenario {
        name: &app.id,
        firmware: Firmware::Bios,
        command_line: &format!("ejecutar={commands};{MANAGER} revisar {}", app.id),
        disk: true,
        network: true,
        keys: &[],
        expected: &[],
    };
    run_temporary(
        &scenario,
        build,
        folder,
        MEMORY_MEGABYTES,
        Some(disk),
        |vm| watch(vm, app),
    )
}

/// GitHub admite pocas consultas, y las máquinas temporales lo olvidan todo. Las hace
/// aquí el mismo gestor, que las guarda, y cada máquina recibe el resultado.
fn ask_versions(apps: &[App], folder: &Path) -> Result<Installed> {
    let folder = folder.join("consultas");
    fs::create_dir_all(&folder)?;
    for app in apps {
        let output = Command::new(programs_dir().join("gestor.exe"))
            .args(["info", &app.id])
            .env("GESTOR_CARPETA", &folder)
            .output()?;
        if !output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            println!("{}: {}", app.id, text.lines().last().unwrap_or_default());
        }
    }
    Ok(Installed {
        data: fs::read(folder.join("versiones.txt")).unwrap_or_default(),
        destination: r"C:\Apps\versiones.txt".into(),
    })
}

pub fn run(names: &[&str]) -> Result {
    let mut apps = apps()?;
    if let Some(unknown) = names
        .iter()
        .find(|name| apps.iter().all(|a| a.id != **name))
    {
        return Err(format!("{unknown} no está en usuario/gestor/pruebas.txt").into());
    }
    apps.retain(|app| names.is_empty() || names.contains(&app.id.as_str()));

    let mut build = build_all()?;
    let folder = root().join("target/apps");
    fs::create_dir_all(&folder)?;
    build.files.push(ask_versions(&apps, &folder)?);
    let (build, apps, folder) = (&build, &apps, &folder);
    let failed = Mutex::new(Vec::new());
    thread::scope(|s| {
        for number in 0..PARALLEL {
            let failed = &failed;
            s.spawn(move || {
                let disk = folder.join(format!("disco-{number}.vhd"));
                for app in apps.iter().filter(|app| app.disk == number) {
                    match try_app(app, build, folder, &disk) {
                        Ok(()) if app.expected == SCREEN => {
                            println!("[mirar] {}: {}.png", app.id, app.id)
                        }
                        Ok(()) => println!("[ok] {}", app.id),
                        Err(e) => {
                            println!("[no] {}: {e}", app.id);
                            failed.lock().unwrap().push(app.id.clone());
                        }
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    println!("Salida y capturas: {}", folder.display());
    println!("No funcionan {} de {}", failed.len(), apps.len());
    Ok(())
}
