//! The passwords: those with which one goes into other computers, and those with which others come
//! into this one. Each kind is in a file that only the administrators can read, encrypted with the
//! key of the machine.

use crate::native;
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::who::{session_user, sid_text};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

/// Those of other computers: the computer, the user and the password. Each user has its own.
pub fn of_others() -> String {
    const OF_OTHERS: &str = "remote";
    match session_user() {
        user if user == comun::access::USER => OF_OTHERS.into(),
        user => format!("{OF_OTHERS}-{}", sid_text(&user)),
    }
}
/// Those of this one: the user, nothing and the password.
pub const OWN: &str = "local";

#[derive(Clone)]
pub struct Secret {
    pub name: String,
    pub user: String,
    pub password: String,
}

fn folder() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into());
    PathBuf::from(root).join(r"System32\config\lanman")
}

/// Only one changes it at a time.
static TURN: Mutex<()> = Mutex::new(());

fn read(kind: &str) -> Answer<Vec<Secret>> {
    let data = match fs::read(folder().join(kind)) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(native::last_error()),
    };
    let data = native::unprotect(&data)?;
    let (mut reader, mut all) = (Reader(&data), Vec::new());
    while !reader.is_empty() {
        all.push(Secret {
            name: reader.text()?,
            user: reader.text()?,
            password: reader.text()?,
        });
    }
    Ok(all)
}

pub fn find(kind: &str, name: &str) -> Option<Secret> {
    let all = read(kind).unwrap_or_default();
    all.into_iter()
        .find(|one| one.name.eq_ignore_ascii_case(name))
}

/// Saves one in the place of the one that there was with its name, or only takes that one away.
pub fn change(kind: &str, name: &str, new: Option<Secret>) -> Answer {
    let _turn = TURN.lock();
    // If it cannot be read, it is not lost because of saving another one.
    let mut all = read(kind)?;
    let before = all.len();
    all.retain(|one| !one.name.eq_ignore_ascii_case(name));
    if all.len() == before && new.is_none() {
        return Ok(());
    }
    all.extend(new);
    let whole = all.iter().fold(Parts::default(), |parts, one| {
        parts.text(&one.name).text(&one.user).text(&one.password)
    });
    let data = native::protect(&whole.0)?;
    let folder = folder();
    let code = |error: std::io::Error| error.raw_os_error().unwrap_or(0) as u32;
    fs::create_dir_all(&folder).map_err(code)?;
    native::close_folder(&folder)?;
    let (target, draft) = (folder.join(kind), folder.join(format!("{kind}.new")));
    fs::write(&draft, data).map_err(code)?;
    fs::rename(&draft, &target).map_err(code)
}
