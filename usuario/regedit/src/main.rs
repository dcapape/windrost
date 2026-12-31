//! `regedit.exe`: the registry editor. It is like the Windows one and, in addition, shows who
//! created and who changed each key and each value, which windrost records.

#![windows_subsystem = "windows"]

mod dialogs;
mod form;
mod icons;
mod list;
mod native;
mod permissions;
mod rules;
mod search;
mod tree;
mod window;

use native::Window;
use ordenes::regfile;
use ordenes::registry::Path;
use std::process::ExitCode;
use std::{env, fs, io};

// Like the Windows one, it asks for the rights of an administrator.
ordenes::manifest!("manifest.xml");

const TITLE: &str = "Editor del Registro";

/// That of the messages.
fn title() -> &'static str {
    TITLE
}

/// That of the window, which is the Windows one.
const CLASS: &str = "RegEdit_RegEdit";

const USAGE: &str = "regedit [/m]\r\n\
    regedit [/s] archivo.reg…\r\n\
    regedit /e archivo.reg [clave]\r\n\r\n\
    /m\tabre otra ventana aunque ya haya una\r\n\
    /s\tno pregunta ni avisa\r\n\
    /e\tguarda una clave, o todo el registro, en un archivo";

fn system_error(code: u32) -> String {
    io::Error::from_raw_os_error(code as i32).to_string()
}

/// Does what a file says. The error is for showing it.
fn import(file: &str) -> Result<(), String> {
    let data = fs::read(file).map_err(|error| format!("No se puede leer {file}:\r\n{error}"))?;
    let script = regfile::parse(&regfile::decode(&data));
    let script = script.ok_or_else(|| format!("{file} no es un archivo del registro."))?;
    let (failed, code) = regfile::run(&script, 0);
    let mut problems = Vec::new();
    if let Some(code) = code {
        problems.push(format!(
            "No se han podido hacer {failed} de sus cambios. El primero, por esto:\r\n{}",
            system_error(code)
        ));
    }
    if let Some(line) = script.wrong.first() {
        let count = script.wrong.len();
        problems.push(format!(
            "Hay {count} líneas que no se entienden; la primera es la {line}."
        ));
    }
    match problems.is_empty() {
        true => Ok(()),
        false => Err(format!("{file}:\r\n{}", problems.join("\r\n"))),
    }
}

/// Asks before importing, and says how it went.
fn import_asking(owner: Window, file: &str) -> bool {
    let question = format!(
        "{file} puede cambiar o borrar cosas del registro, y con eso algún programa puede \
         dejar de funcionar.\r\n\r\n¿Quieres seguir?"
    );
    if !owner.ask(&question) {
        return false;
    }
    match import(file) {
        Ok(()) => owner.inform(&format!("Ya está en el registro lo que había en {file}.")),
        Err(problem) => owner.error(&problem),
    }
    true
}

/// Without saying which key, the two that contain everything.
fn export(file: &str, path: Option<&Path>) -> Result<(), String> {
    let everything = ["HKLM", "HKU"].map(Path::parse);
    let paths: Vec<Path> = match path {
        Some(path) => vec![path.clone()],
        None => everything.into_iter().flatten().collect(),
    };
    let mut text = String::new();
    for path in paths {
        let new = regfile::export(&path, 0)
            .map_err(|code| format!("No se puede leer {path}:\r\n{}", system_error(code)))?;
        // The header, only once.
        let start = if text.is_empty() {
            0
        } else {
            new.find('[').unwrap_or(0)
        };
        text += &new[start..];
    }
    fs::write(file, regfile::encode(&text))
        .map_err(|error| format!("No se puede guardar {file}:\r\n{error}"))
}

fn main() -> ExitCode {
    native::use_dark_colors();
    let (mut silent, mut another, mut saving) = (false, false, false);
    let mut words = Vec::new();
    for word in env::args_os().skip(1) {
        let word = word.to_string_lossy().into_owned();
        match word.to_lowercase().as_str() {
            "/s" | "-s" => silent = true,
            "/m" | "-m" => another = true,
            "/e" | "-e" => saving = true,
            option if option.starts_with(['/', '-']) => {
                Window(0).inform(USAGE);
                return ExitCode::from(if option.ends_with('?') { 0 } else { 1 });
            }
            _ => words.push(word),
        }
    }
    let finish = |result: Result<(), String>| match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            if !silent {
                Window(0).error(&problem);
            }
            ExitCode::FAILURE
        }
    };
    if saving {
        let path = words.get(1).map(|text| Path::parse(text).ok_or(text));
        return finish(match (words.first(), path.transpose()) {
            (Some(file), Ok(path)) => export(file, path.as_ref()),
            (_, Err(text)) => Err(format!("{text} no es una clave del registro.")),
            (None, _) => Err(USAGE.into()),
        });
    }
    if words.is_empty() {
        match Window::find(CLASS, None) {
            Some(window) if !another => window.bring_to_front(),
            _ => window::run(),
        }
        return ExitCode::SUCCESS;
    }
    let mut code = ExitCode::SUCCESS;
    for file in &words {
        if !silent {
            import_asking(Window(0), file);
        } else if import(file).is_err() {
            code = ExitCode::FAILURE;
        }
    }
    code
}
