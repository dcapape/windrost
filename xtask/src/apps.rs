//! `cargo xtask apps`: installs each manager app on a temporary machine, uses it and
//! says which ones work. The disks are kept in `target/apps`, so they are not downloaded
//! again; to start from scratch, just delete that folder.

use crate::{
    BOOT_TIMEOUT, Build, GESTOR, Installed, MANAGER, PROFILE, PROGRAMS_DONE, Result, Scenario,
    TESTS, build_complete, programs_dir, read, root, run_temporary, vbox::Firmware, vbox::Vm,
};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Machines at once: they use more memory than those of `test`.
const PARALLEL: usize = 3;
/// The image, which is loaded whole, takes more than half of 1 GB, and what is left is not enough for
/// miro, which draws with Direct3D 12.
const APP_MEMORY_MEGABYTES: u32 = 1536;
/// The largest ones take up tens of megabytes.
const TIMEOUT: Duration = Duration::from_secs(150);
/// How long to wait for an interactive app to draw its screen.
const DRAWING_TIME: Duration = Duration::from_secs(6);
const SCREEN: &str = "pantalla";

struct App {
    id: String,
    /// The last one is the one that is always checked.
    orders: Vec<Order>,
    /// What is typed, and after which text.
    keys: Vec<(String, String)>,
    /// Which disk it is installed on: always the same one.
    disk: usize,
}

struct Order {
    line: String,
    /// What it must write, in this order. Empty: it does not matter how it ends.
    expected: Vec<String>,
}

fn apps() -> Result<Vec<App>> {
    parse(&fs::read_to_string(
        root().join("usuario/gestor/pruebas.txt"),
    )?)
}

fn parse(list: &str) -> Result<Vec<App>> {
    let mut apps: Vec<App> = Vec::new();
    let lines = list.lines().map(str::trim);
    for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if let Some(step) = line.strip_prefix("tras ") {
            let app = apps.last_mut().ok_or("\"tras\" must go below an app")?;
            let (text, keys) = step.rsplit_once(" | ").ok_or("the keys are missing")?;
            app.keys.push((text.trim().to_owned(), keys.to_owned()));
            continue;
        }
        let (id, rest) = line
            .split_once('|')
            .ok_or("missing fields in pruebas.txt")?;
        let (commands, expected) = rest.rsplit_once('|').ok_or("missing fields")?;
        let id = id.trim().to_owned();
        let order = |text: &str| {
            let (arguments, expected) = text.split_once(" => ").unwrap_or((text, ""));
            let arguments = arguments.trim();
            let line = if let Some(line) = arguments.strip_prefix("orden ") {
                line.to_owned()
            } else if let Some(order) = arguments.strip_prefix("gestor ") {
                format!("{MANAGER} {order}")
            } else {
                format!("{MANAGER} run {id} {arguments}")
            };
            Order {
                line: line.trim_end().to_owned(),
                expected: texts(expected),
            }
        };
        let mut orders: Vec<Order> = commands.split(" ;; ").map(order).collect();
        let last = orders.last_mut().ok_or("the orders are missing")?;
        last.expected = texts(expected);
        apps.push(App {
            orders,
            keys: Vec::new(),
            disk: apps.len() % PARALLEL,
            id,
        });
    }
    Ok(apps)
}

/// The texts of a field. With `\e`, the escape character.
fn texts(field: &str) -> Vec<String> {
    let texts = field.split(" ;; ").map(str::trim);
    let texts = texts.filter(|text| !text.is_empty());
    texts.map(|text| text.replace(r"\e", "\x1b")).collect()
}

impl App {
    fn last(&self) -> &Order {
        self.orders.last().expect("every app has an order")
    }

    fn is_drawing(&self) -> bool {
        self.last().expected == [SCREEN]
    }
}

impl Order {
    /// What is in the log since it starts.
    fn start<'a>(&self, log: &'a str) -> Option<&'a str> {
        Some(log.rsplit_once(format!("> {}\n", self.line).as_str())?.1)
    }

    /// What the app writes, without what the manager says when installing it.
    fn output<'a>(&self, log: &'a str) -> Option<&'a str> {
        let output = self.start(log)?;
        // The next one, which carries quotes if its folder has spaces.
        let next = ["\n> C:\\", "\n> \"C:\\"].map(|start| output.find(start));
        let next = next.into_iter().flatten().min();
        let output = &output[..next.unwrap_or(output.len())];
        Some(
            output
                .rsplit_once("para arrancar\n")
                .map_or(output, |(_, output)| output),
        )
    }

    /// Whether it did what it should. `log` carries the colors, which only count when they are
    /// searched for.
    fn has_worked(&self, log: &str) -> bool {
        if self.expected.is_empty() {
            return true;
        }
        let Some(output) = self.output(log) else {
            return false;
        };
        let find = |output: &str, colored: bool| {
            let mut texts = self.expected.iter();
            let mut rest = output;
            texts.all(|text| match rest.split_once(text.as_str()) {
                _ if text.contains('\x1b') != colored => true,
                Some((_, after)) => {
                    rest = after;
                    true
                }
                None => false,
            })
        };
        has_ended(output) && find(&plain(output), false) && find(output, true)
    }
}

/// Removes the colors and other terminal orders.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars().filter(|&c| c != '\r').peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            plain.push(c);
        } else if chars.next_if_eq(&'[').is_some() {
            while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
        } else if chars.next_if(|c| "]PX^_".contains(*c)).is_some() {
            // A text, which ends with a beep or with another escape.
            while chars.next().is_some_and(|c| c != '\x07' && c != '\x1b') {}
            chars.next_if_eq(&'\\');
        } else {
            chars.next();
        }
    }
    plain
}

/// The app has started and finished on its own. The searched-for text could also
/// appear in an error message.
fn has_ended(output: &str) -> bool {
    let code = output
        .rsplit_once("[código de salida: 0x")
        .and_then(|(_, rest)| u32::from_str_radix(rest.split_once(']')?.0, 16).ok());
    code.is_some_and(|code| code < 0x100) && !output.contains("Error: no se puede ejecutar")
}

/// With the machine on, wait for the result.
fn watch(vm: &Vm, app: &App) -> Result {
    let start = Instant::now();
    let mut drawing_since = None;
    let mut keys = app.keys.iter().peekable();
    // How much had been written when typing the previous thing: what is expected comes out afterwards.
    let mut typed_at = 0;
    loop {
        thread::sleep(Duration::from_millis(300));
        let log = read(vm.serial_log).unwrap_or_default();
        let colored = String::from_utf8_lossy(&log).replace('\r', "");
        let log = plain(&colored);
        let done = log.contains(PROGRAMS_DONE);
        if let Some((text, typed)) = keys.peek()
            && !done
        {
            let output = app.orders[0].start(&log).unwrap_or_default();
            if output.get(typed_at..).is_some_and(|new| new.contains(text)) {
                // A half-arrived character may occupy something else once it is complete.
                typed_at = output.trim_end_matches('\u{FFFD}').len();
                vm.type_keys(typed)?;
                keys.next();
            }
        } else if app.is_drawing() {
            let started = log.contains(&app.last().line)
                && (log.contains("Instalada en") || !log.contains("bajando"));
            if !started {
                // The download has just started: it does not count yet.
                drawing_since = None;
            } else if !done {
                let since = *drawing_since.get_or_insert_with(Instant::now);
                if since.elapsed() > DRAWING_TIME {
                    return Ok(());
                }
            }
            if done {
                return Err(reason(app.last().output(&log).unwrap_or(&log)).into());
            }
        } else if done {
            if let Some((text, _)) = keys.peek() {
                return Err(format!("\"{text}\" does not appear; last: {}", reason(&log)).into());
            }
            let failed = app.orders.iter().find(|order| !order.has_worked(&colored));
            return match failed {
                Some(order) => Err(reason(order.output(&log).unwrap_or(&log)).into()),
                None => Ok(()),
            };
        }
        if log.contains("PÁNICO") || vm.crash().is_ok_and(|state| state.is_some()) {
            return Err("windrost crashes".into());
        }
        if start.elapsed() > TIMEOUT || (log.is_empty() && start.elapsed() > BOOT_TIMEOUT) {
            return Err(format!("does not finish; last: {}", reason(&log)).into());
        }
    }
}

/// The lines that best explain a failure.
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
    // At the end, what it is missing: that is how it is recorded in the log.
    let lines: Vec<&str> = app.orders.iter().map(|order| order.line.as_str()).collect();
    let commands = lines.join(";");
    let scenario = Scenario {
        name: &app.id,
        firmware: Firmware::Bios,
        command_line: &format!("run={commands};{MANAGER} check {}", app.id),
        disk: true,
        network: true,
        keys: &[],
        expected: &[],
    };
    run_temporary(
        &scenario,
        build,
        folder,
        APP_MEMORY_MEGABYTES,
        Some(disk),
        None,
        |vm| watch(vm, app),
    )
}

/// GitHub allows few queries, and the temporary machines forget everything. The manager itself
/// makes them here, stores them, and each machine receives the result.
fn ask_versions(apps: &[App], folder: &Path) -> Result<Installed> {
    let folder = folder.join("consultas");
    fs::create_dir_all(&folder)?;
    // The desktop ones test several things at once, and they are not in the catalog.
    for app in apps.iter().filter(|app| !app.id.ends_with("-escritorio")) {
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
        destination: format!(r"{GESTOR}\versiones.txt"),
    })
}

/// The files the apps work with.
fn samples() -> Result<Vec<Installed>> {
    let files = fs::read_dir(root().join("usuario/gestor/pruebas"))?;
    files
        .map(|file| {
            let file = file?;
            let name = file.file_name();
            Ok(Installed {
                destination: format!("{TESTS}\\apps\\{}", name.to_string_lossy()),
                data: read(&file.path())?,
            })
        })
        .collect()
}

pub fn run(names: &[&str]) -> Result {
    let mut apps = apps()?;
    if let Some(unknown) = names
        .iter()
        .find(|name| apps.iter().all(|a| a.id != **name))
    {
        return Err(format!("{unknown} is not in usuario/gestor/pruebas.txt").into());
    }
    apps.retain(|app| names.is_empty() || names.contains(&app.id.as_str()));
    PROFILE.get_or_init(|| if names.is_empty() { "usuario" } else { "quick" });

    let mut build = build_complete()?;
    let folder = root().join("target/apps");
    fs::create_dir_all(&folder)?;
    build.files.push(ask_versions(&apps, &folder)?);
    build.files.extend(samples()?);
    let (build, apps, folder) = (&build, &apps, &folder);
    let failed = Mutex::new(Vec::new());
    thread::scope(|s| {
        for number in 0..PARALLEL {
            let failed = &failed;
            s.spawn(move || {
                let disk = folder.join(format!("disco-{number}.vhd"));
                for app in apps.iter().filter(|app| app.disk == number) {
                    match try_app(app, build, folder, &disk) {
                        Ok(()) if app.is_drawing() => {
                            println!("[look] {}: {}.png", app.id, app.id)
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
    println!("Output and screenshots: {}", folder.display());
    println!("{} of {} do not work", failed.len(), apps.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_removed() {
        let text = "\x1b[1mhola\x1b[0m\x1b_oculto\x1b\\ \x1b]0;t\u{ed}tulo\x07adi\u{f3}s\r\n";
        assert_eq!(plain(text), "hola adiós\n");
    }

    #[test]
    fn every_order_is_checked() {
        let apps = parse(
            "uno | -a => bien ;; orden C:\\b.exe ;; -c | \\e[1mrojo ;; fin\n  tras lista | q<intro>",
        );
        let app = apps.unwrap().remove(0);
        assert_eq!(app.keys, [("lista".to_owned(), "q<intro>".to_owned())]);
        let log = |first: &str, last: &str, code: &str| {
            let run = format!("{MANAGER} run uno");
            format!(
                "> {run} -a\n{first}\n[código de salida: 0x0]\n> C:\\b.exe\n\
                 [código de salida: 0xc0000005]\n> {run} -c\n{last}\n[código de salida: {code}]\n"
            )
        };
        let works = |log: &str| app.orders.iter().all(|order| order.has_worked(log));
        assert!(works(&log("bien", "\x1b[1mrojo y fin", "0x0")));
        assert!(!works(&log("mal", "\x1b[1mrojo y fin", "0x0")));
        assert!(!works(&log("bien", "rojo y fin", "0x0")));
        assert!(!works(&log("bien", "\x1b[1mrojo y fin", "0xc0000005")));
    }

    #[test]
    fn the_list_is_valid() {
        assert!(apps().is_ok());
    }
}
