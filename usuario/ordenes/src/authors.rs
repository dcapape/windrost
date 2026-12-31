//! `autoria`: who created and who last changed each key and each value of the registry. It does not
//! exist in Windows, which only stores the date of the last change of the keys.

use crate::folders::date;
use crate::registry::{Answer, Authors, FILE_NOT_FOUND, Key, Mark, Path, READ, account};
use crate::{Failure, Result, say};

/// The "program" of what comes already set.
const FACTORY: &str = "windrost";

const USAGE: &str = r"Uso: autoria CLAVE [/s] [/v VALOR | /ve]

  CLAVE     como HKCU\Software\Arke; empieza por HKLM, HKCU, HKCR o HKU
  /s        también las claves que tenga dentro
  /v VALOR  solo ese valor
  /ve       solo el valor predeterminado";

fn failed(what: &str, code: u32) -> Failure {
    match code {
        FILE_NOT_FOUND => format!("no existe: {what}").into(),
        _ => format!("{what}: error {code}").into(),
    }
}

/// When, with which program and who. Or a single thing, if it is not known or if it comes with
/// windrost.
pub fn describe(mark: &Mark) -> std::result::Result<[String; 3], &'static str> {
    if mark.time == 0 {
        return match &mark.program[..] {
            FACTORY => Err("viene con windrost"),
            _ => Err("no se sabe"),
        };
    }
    let program = match &mark.program[..] {
        "" => "programa desconocido",
        known => known,
    };
    let user = match &mark.user[..] {
        "" => "usuario desconocido".to_owned(),
        sid => account(sid),
    };
    Ok([date(mark.time), program.to_owned(), user])
}

/// The two lines of a key or a value.
fn show(authors: &Authors, indent: &str) {
    let marks = [
        ("creación:", &authors.created),
        ("último cambio:", &authors.modified),
    ];
    for (what, mark) in marks {
        let text = describe(mark).map_or_else(str::to_owned, |parts| parts.join("  "));
        say!("{indent}{what:<15}{text}");
    }
}

/// A key with its values and, if requested, with the ones inside it.
fn show_key(key: &Key, path: &Path, deep: bool) -> Answer {
    say!("");
    say!("{path}");
    show(&key.authors(None)?, "  ");
    for value in key.values()? {
        let authors = match key.authors(Some(&value.name)) {
            // It has been deleted in the meantime.
            Err(FILE_NOT_FOUND) => continue,
            other => other?,
        };
        match &value.name[..] {
            "" => say!("    (predeterminado)"),
            name => say!("    {name}"),
        }
        show(&authors, "      ");
    }
    for name in deep
        .then(|| key.children())
        .transpose()?
        .unwrap_or_default()
    {
        match key.open(&name, READ) {
            Ok(child) => show_key(&child, &path.child(&name), deep)?,
            Err(FILE_NOT_FOUND) => {}
            Err(code) => return Err(code),
        }
    }
    Ok(())
}

pub fn list(arguments: &[String]) -> Result {
    let (mut path, mut value, mut deep) = (None, None, false);
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.to_lowercase().as_str() {
            "/?" => {
                USAGE.lines().for_each(|line| say!("{line}"));
                return Ok(());
            }
            "/s" => deep = true,
            "/ve" => value = Some(String::new()),
            "/v" => value = Some(words.next().ok_or("falta el nombre tras /v")?.clone()),
            option if option.starts_with('/') => {
                return Err(format!("opción no válida: «{word}»; con /? se explica").into());
            }
            _ if path.is_some() => return Err(format!("sobra «{word}»").into()),
            _ => path = Some(word),
        }
    }
    let path = path.ok_or(USAGE)?;
    if deep && value.is_some() {
        return Err("/s no vale con /v ni con /ve".into());
    }
    if !crate::registry::has_authors() {
        return Err("solo windrost apunta quién cambia el registro".into());
    }
    let path = Path::parse(path)
        .ok_or_else(|| format!("«{path}» no empieza por HKLM, HKCU, HKCR o HKU"))?;
    let fail = |code| failed(&path.to_string(), code);
    let key = path.open(READ).map_err(fail)?;
    match value {
        None => show_key(&key, &path, deep).map_err(fail),
        Some(value) => {
            let authors = key.authors(Some(&value));
            let what = || format!("el valor «{value}» de {path}");
            show(&authors.map_err(|code| failed(&what(), code))?, "");
            Ok(())
        }
    }
}
