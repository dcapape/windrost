//! Putting fonts in `C:\Windows\Fonts` and removing them, which only an administrator can do: the
//! window asks for it by opening this same program again with their rights.

use crate::folder::{FOLDER, is_font};
use ordenes::either;
use ordenes::elevation::{self, quoted};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

pub const INSTALL: &str = "/instalar";
pub const REMOVE: &str = "/quitar";

/// How it has ended, as the exit code says it.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Outcome {
    Done,
    NotReadable = 10,
    NotAFont,
    AlreadyThere,
    NotWritten,
    NotOurs,
    NotRemoved,
}

impl From<Outcome> for std::process::ExitCode {
    fn from(outcome: Outcome) -> Self {
        (outcome as u8).into()
    }
}

impl Outcome {
    fn from_code(code: u32) -> Option<Self> {
        use Outcome::*;
        let all = [
            Done,
            NotReadable,
            NotAFont,
            AlreadyThere,
            NotWritten,
            NotOurs,
            NotRemoved,
        ];
        all.into_iter().find(|&one| one as u32 == code)
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Done => "",
            Self::NotReadable => {
                either!("No se puede leer el archivo.", "The file cannot be read.")
            }
            Self::NotAFont => either!(
                "El archivo no es una fuente TrueType u OpenType.",
                "The file is not a TrueType or OpenType font."
            ),
            Self::AlreadyThere => either!(
                "Ya hay una fuente instalada con ese nombre de archivo. Quítala antes, o cámbiale \
                 el nombre al archivo.",
                "There is already a font installed with that file name. Remove it first, or rename \
                 the file."
            ),
            Self::NotWritten => either!(
                "No se ha podido escribir en la carpeta de las fuentes.",
                "The fonts folder could not be written to."
            ),
            Self::NotOurs => either!(
                "Esa fuente viene con el sistema, que la volvería a poner al arrancar.",
                "That font comes with the system, which would put it back at startup."
            ),
            Self::NotRemoved => either!(
                "No se ha podido quitar la fuente.",
                "The font could not be removed."
            ),
        }
    }
}

/// Whether the file, by its name, is one of those that windrost puts in the folder. What it has put is
/// in a list; without it, nothing is known to be of the user.
pub fn is_of_the_system(name: &str) -> bool {
    const INSTALLED: &str = r"C:\Windows\System32\config\files.txt";
    let path = format!("{FOLDER}{name}").to_lowercase();
    match fs::read_to_string(INSTALLED) {
        Ok(list) => list.lines().any(|line| line.to_lowercase() == path),
        Err(_) => true,
    }
}

fn name_of(path: &str) -> Option<&str> {
    let name = Path::new(path).file_name()?.to_str()?;
    let units: Vec<u16> = name.encode_utf16().collect();
    is_font(&units).then_some(name)
}

/// Copies the file to the folder, without replacing anything.
pub fn install(path: &str) -> Outcome {
    let Ok(data) = fs::read(path) else {
        return Outcome::NotReadable;
    };
    let is_valid = ttf_parser::Face::parse(&data, 0).is_ok();
    let Some(name) = name_of(path).filter(|_| is_valid) else {
        return Outcome::NotAFont;
    };
    let target = format!("{FOLDER}{name}");
    let mut file = match fs::File::create_new(&target) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Outcome::AlreadyThere,
        Err(_) => return Outcome::NotWritten,
    };
    if file.write_all(&data).is_err() {
        drop(file);
        // What there is of it is of no use.
        let _ = fs::remove_file(&target);
        return Outcome::NotWritten;
    }
    Outcome::Done
}

/// Deletes the file, by its name in the folder.
pub fn remove(name: &str) -> Outcome {
    match name_of(name) {
        Some(own) if own == name && !is_of_the_system(name) => {
            match fs::remove_file(format!("{FOLDER}{name}")) {
                Ok(()) => Outcome::Done,
                Err(_) => Outcome::NotRemoved,
            }
        }
        _ => Outcome::NotOurs,
    }
}

/// Does one of those two things with the rights of an administrator, which it asks the user for.
/// Nothing if they do not give them.
pub fn as_administrator(order: &str, what: &str) -> Option<Outcome> {
    let failed = match order {
        INSTALL => Outcome::NotWritten,
        _ => Outcome::NotRemoved,
    };
    if elevation::is_elevated() {
        return Some(match order {
            INSTALL => install(what),
            _ => remove(what),
        });
    }
    const CANCELLED: i32 = 1223;
    let own = std::env::current_exe().ok()?.display().to_string();
    let line = format!("{} {order} {}", quoted(&own), quoted(what));
    match elevation::open(&line, false) {
        Ok(process) => Some(Outcome::from_code(elevation::wait(&process)).unwrap_or(failed)),
        Err(error) if error.raw_os_error() == Some(CANCELLED) => None,
        Err(_) => Some(failed),
    }
}
