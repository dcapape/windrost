//! The folder of each user, which is made the first time that it signs in with what there is in
//! `C:\Users\Default`. It is prepared where only the system can look and then takes its place, so that
//! nobody finds it open or half done.

use crate::native;
use crate::store::{self, code};
use accounts::{Answer, User};
use comun::access;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const USERS: &str = r"C:\Users";
const TEMPLATE: &str = r"C:\Users\Default";
const DRAFTS: &str = r"C:\Windows\keeper\profiles";
/// What programs take for granted.
const FOLDERS: [&str; 10] = [
    r"AppData\Local\Temp\Low",
    r"AppData\LocalLow",
    r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs",
    "Desktop",
    "Documents",
    "Downloads",
    "Music",
    "Pictures",
    "Saved Games",
    "Videos",
];
/// Those of them where programs with the lowest rights can write.
const LOW: [&str; 2] = [r"AppData\Local\Temp\Low", r"AppData\LocalLow"];

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
        // A link could take it to what the new user should not read.
        if kind.is_dir() {
            copy(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The first one that is free.
fn free_place(name: &str) -> PathBuf {
    let with = |end: String| Path::new(USERS).join(format!("{name}{end}"));
    let numbered = (0..).map(|number| format!(".WINDROST.{number:03}"));
    let mut all = ["".into(), ".WINDROST".into()].into_iter().chain(numbered);
    let is_free = |path: &PathBuf| fs::symlink_metadata(path).is_err();
    let place = all.by_ref().map(with).find(is_free);
    place.expect("there is always another number")
}

/// Windows does not open any file with those names, with or without an extension.
fn is_device(name: &str) -> bool {
    let start = name.split('.').next().unwrap_or(name).trim_end();
    let is_numbered = |kind: &str| {
        let rest = start.get(..3).filter(|own| own.eq_ignore_ascii_case(kind));
        rest.is_some() && start.chars().count() == 4
    };
    let all = ["CON", "PRN", "AUX", "NUL"];
    all.iter().any(|one| one.eq_ignore_ascii_case(start))
        || is_numbered("COM")
        || is_numbered("LPT")
}

/// Only for its user, the system and the administrators.
fn protect(path: &Path, sid: &[u8]) -> Answer {
    let sid = native::text_of(sid)?;
    let rules = format!("O:{sid}G:{sid}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})");
    let parts = access::OWNER_PART
        | access::GROUP_PART
        | access::LIST_PART
        | access::PROTECT
        | access::OWNS_INSIDE;
    native::set_security(path, parts, &rules)?;
    for folder in LOW {
        let folder = path.join(folder);
        native::set_security(&folder, access::LABEL_PART, "S:(ML;OICI;NW;;;LW)")?;
    }
    Ok(())
}

/// The folder of a user, which is made if it has none yet.
pub fn of(user: &User) -> Answer<String> {
    if !user.profile.is_empty() {
        return Ok(user.profile.clone());
    }
    static MAKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = MAKING.lock();
    // Another one may have just made it.
    let all = store::all()?.list();
    if let Some(now) = all.users.iter().find(|one| one.id == user.id)
        && !now.profile.is_empty()
    {
        return Ok(now.profile.clone());
    }
    let draft = Path::new(DRAFTS).join(user.id.to_string());
    match fs::remove_dir_all(&draft) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(code(error)),
        _ => {}
    }
    copy(Path::new(TEMPLATE), &draft).map_err(code)?;
    for folder in FOLDERS {
        fs::create_dir_all(draft.join(folder)).map_err(code)?;
    }
    protect(&draft, &user.sid())?;
    let name = match is_device(&user.name) {
        true => format!("User{}", user.id),
        false => user.name.clone(),
    };
    let place = free_place(&name);
    fs::rename(&draft, &place).map_err(code)?;
    let place = place.to_string_lossy().into_owned();
    store::change(|all| {
        all.set_profile(user.id, &place);
        Ok(())
    })?;
    Ok(place)
}

/// The variables of a program of that user: those of this one, which are those of `usuario`, with its
/// own folders.
pub fn environment(user: &User, profile: &str) -> Vec<u16> {
    let mut own: Vec<(String, String)> = std::env::vars().collect();
    own.retain(|(name, _)| !name.is_empty());
    // `kernel32` adds then what the registry has.
    own.push(("MI_OS_FIRST".into(), "1".into()));
    let user = User {
        profile: profile.into(),
        ..user.clone()
    };
    accounts::environment(own, r"C:\Users\usuario", &user, &native::computer_name())
}
