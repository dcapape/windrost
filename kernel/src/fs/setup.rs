//! Leaves the disk with the files that the ISO brings: it writes those that have changed, deletes the
//! ones from other versions that it no longer brings, and moves the folders that used to be
//! somewhere else.

use super::{OpenFile, OpenOptions, flush, open, read_file, rescue};
use crate::{println, security};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, file};

type Result<T = ()> = core::result::Result<T, Status>;

/// Folders that programs take for granted: they are in the environment variables.
const FOLDERS: [&str; 6] = [
    r"C:\Temp",
    // What the folder of a new user starts with.
    r"C:\Users\Default",
    r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs",
    r"C:\Program Files",
    r"C:\Program Files (x86)",
    r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs",
];
/// What windrost has put on the disk, one path per line.
const INSTALLED: &str = r"C:\Windows\System32\config\files.txt";
/// The same for the versions that did not write it down. It comes in the ISO.
const RETIRED: &str = r"C:\Windows\System32\config\retired.txt";

/// Folders that have moved: where they were and where they are. A link stays in the old place, for
/// what still looks there.
const MOVED: [(&str, &str); 3] = [
    (r"C:\Apps", r"C:\Program Files\Gestor"),
    (r"C:\Program Files\Rustyard", RUSTYARD),
    (
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Rustyard Apps",
        r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Rustyard Apps",
    ),
];
/// Rustyard installs for one user, who can change what there is in it without being an administrator.
const RUSTYARD: &str = r"C:\Users\usuario\AppData\Local\rustyard";
/// Rustyard updates itself, and the other file holds the version that the ISO brings.
const OLD_RUSTYARD: &str = r"C:\Windows\Rustyard";
const RUSTYARD_FILES: [&str; 3] = ["rustyard.exe", "LICENSE.txt", "ORIGEN.txt"];
const UPDATED_PROGRAM: &str = r"C:\Users\usuario\AppData\Local\rustyard\rustyard.exe";
const UPDATED_ORIGIN: &str = r"C:\Users\usuario\AppData\Local\rustyard\ORIGEN.txt";

/// A program that comes in the ISO as if `gestor` or Rustyard had installed it. From then on it is
/// updated and removed with them.
struct Given {
    /// Where the last version that an ISO has given is written down.
    mark: &'static str,
    /// Its files, or the folders that hold them.
    files: &'static [&'static str],
    /// Where whoever installs it keeps the version, and what goes in front of it.
    record: &'static str,
    key: &'static str,
}

const GIVEN: [Given; 4] = [
    Given {
        mark: r"C:\Windows\System32\config\given-playforge.txt",
        files: &[
            r"C:\Users\usuario\AppData\Local\rustyard\apps\playforge\",
            r"C:\Users\usuario\AppData\Local\rustyard\bin\PlayForge.cmd",
            r"C:\Users\usuario\AppData\Local\rustyard\receipts\playforge.toml",
            r"C:\Users\usuario\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Rustyard Apps\PlayForge.lnk",
        ],
        record: r"C:\Users\usuario\AppData\Local\rustyard\receipts\playforge.toml",
        key: "version = ",
    },
    Given {
        mark: r"C:\Windows\System32\config\given-sanderling.txt",
        files: &[
            r"C:\Program Files\Gestor\sanderling\",
            r"C:\Program Files\Gestor\bin\sanderling.exe",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Sanderling.lnk",
        ],
        record: r"C:\Program Files\Gestor\sanderling\gestor.txt",
        key: "version=",
    },
    Given {
        mark: r"C:\Windows\System32\config\given-arke.txt",
        files: &[
            r"C:\Program Files\Gestor\arke\",
            r"C:\Program Files\Gestor\bin\arke.exe",
            r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Arke.lnk",
        ],
        record: r"C:\Program Files\Gestor\arke\gestor.txt",
        key: "version=",
    },
    Given {
        mark: r"C:\Windows\System32\config\given-configuracion.txt",
        files: &[
            r"C:\Program Files\Gestor\configuracion\",
            r"C:\Program Files\Gestor\bin\configuracion.exe",
        ],
        record: r"C:\Program Files\Gestor\configuracion\gestor.txt",
        key: "version=",
    },
];

impl Given {
    fn has(&self, path: &str) -> bool {
        self.files.iter().any(|start| path.starts_with(start))
    }

    fn version<'a>(&self, record: &'a str) -> Option<&'a str> {
        let line = record
            .lines()
            .find_map(|line| line.strip_prefix(self.key))?;
        Some(line.trim().trim_matches(['"', '\'']))
    }
}

/// With this file, which comes in the download of an update, it forgets the settings of the user
/// and keeps others next to the program.
const PLAYER_PORTABLE: &str =
    r"C:\Users\usuario\AppData\Local\rustyard\apps\playforge\PlayForge.portable";
/// The settings it starts with. From then on they belong to the user.
const FIRST_SETTINGS: &str = r"C:\Users\usuario\AppData\Roaming\PlayForge\PlayForge.json";

/// Opens a folder, and creates it if it does not exist and `disposition` asks for it.
fn open_folder(path: &str, disposition: u32) -> Result<(OpenFile, u64)> {
    open(
        &format!(r"\??\{path}"),
        &OpenOptions {
            access: file::READ_ATTRIBUTES,
            share: file::SHARE_READ | file::SHARE_WRITE,
            disposition,
            options: file::DIRECTORY_FILE,
            attributes: 0,
        },
    )
}

/// Creates a folder and the ones that contain it, if they do not exist.
pub fn create_folders(path: &str) -> Result {
    let parents = path.match_indices('\\').skip(1).map(|(at, _)| &path[..at]);
    // The disk itself is always there.
    for folder in parents.chain([path]).filter(|path| path.contains('\\')) {
        open_folder(folder, file::OPEN_IF)?;
    }
    Ok(())
}

fn parent(path: &str) -> &str {
    path.rsplit_once('\\').map_or(path, |(folder, _)| folder)
}

/// Opens something to delete or move it, without following it if it is a link.
fn take(path: &str, options: u32) -> Result<OpenFile> {
    let options = OpenOptions {
        access: file::DELETE,
        share: 0,
        disposition: file::OPEN,
        options: options | file::OPEN_REPARSE_POINT,
        attributes: 0,
    };
    open(&format!(r"\??\{path}"), &options).map(|(opened, _)| opened)
}

/// Deletes a file, if it is there, and the folders that it leaves empty.
fn erase(path: &str) {
    match take(path, file::NON_DIRECTORY_FILE | file::DELETE_ON_CLOSE) {
        Ok(opened) => drop(opened),
        Err(Status::OBJECT_NAME_NOT_FOUND | Status::OBJECT_PATH_NOT_FOUND) => return,
        Err(error) => return println!("No se puede borrar {path}: {:#x}", error.0),
    }
    remove_empty(parent(path));
}

/// Deletes a folder and the ones that contain it, while they are empty.
fn remove_empty(mut folder: &str) {
    let is_empty = |folder: &str| {
        let names = super::names(folder);
        names.is_ok_and(|names| names.iter().all(|name| name == "." || name == ".."))
    };
    while folder.contains('\\') && is_empty(folder) {
        if take(folder, file::DIRECTORY_FILE | file::DELETE_ON_CLOSE).is_err() {
            break;
        }
        folder = parent(folder);
    }
}

/// Whether a file contains exactly that. It reads it in chunks: the kernel heap does not shrink,
/// and a 60 MB file would leave it that large.
fn holds(path: &str, data: &[u8]) -> Result<bool> {
    const CHUNK: usize = 1 << 20;
    let (opened, _) = open(&format!(r"\??\{path}"), &OpenOptions::read_only())?;
    if opened.entry()?.size as usize != data.len() {
        return Ok(false);
    }
    let mut buffer = alloc::vec![0; CHUNK.min(data.len())];
    for (index, expected) in data.chunks(CHUNK).enumerate() {
        let current = &mut buffer[..expected.len()];
        opened.read((index * CHUNK) as u64, current)?;
        if current != expected {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether it is on disk, even if it is not like the one in the ISO.
fn exists(path: &str) -> bool {
    open(&format!(r"\??\{path}"), &OpenOptions::read_only()).is_ok()
}

fn write(path: &str, data: &[u8]) -> Result {
    create_folders(parent(path))?;
    let options = OpenOptions {
        access: file::GENERIC_WRITE,
        share: 0,
        disposition: file::OVERWRITE_IF,
        options: file::NON_DIRECTORY_FILE,
        attributes: 0,
    };
    open(&format!(r"\??\{path}"), &options)?
        .0
        .write(Some(0), data)?;
    Ok(())
}

fn read_text(path: &str) -> Option<String> {
    String::from_utf8(read_file(path).ok()?).ok()
}

/// What there is at a path: nothing, a link or something that is not one.
fn is_link(path: &str) -> Option<bool> {
    let options = OpenOptions {
        access: file::READ_ATTRIBUTES,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::OPEN_REPARSE_POINT,
        attributes: 0,
    };
    let (opened, _) = open(&format!(r"\??\{path}"), &options).ok()?;
    Some(opened.link_data().is_ok())
}

/// Leaves at `from` a link to the folder `to`.
fn link(from: &str, to: &str) -> Result {
    const SYMBOLIC_LINK: [u16; 2] = [0x0C, 0xA000];
    create_folders(parent(from))?;
    let target: Vec<u8> = format!(r"\??\{to}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let length = target.len() as u16;
    let [low, high] = SYMBOLIC_LINK;
    let header = [low, high, length + 12, 0, 0, length, 0, 0, 0, 0];
    let mut data: Vec<u8> = header.into_iter().flat_map(u16::to_le_bytes).collect();
    data.extend(target);
    let options = OpenOptions {
        access: file::GENERIC_WRITE,
        share: 0,
        disposition: file::CREATE,
        options: file::DIRECTORY_FILE | file::OPEN_REPARSE_POINT,
        attributes: 0,
    };
    let (opened, _) = open(&format!(r"\??\{from}"), &options)?;
    opened.set_link(&data)
}

/// Moves a folder, or a file, if there is nothing yet in the new place.
fn rename(from: &str, to: &str) -> Result {
    create_folders(parent(to))?;
    take(from, 0)?.rename(&format!(r"\??\{to}"), false)
}

/// Moves a folder and leaves a link where it was. If the new place was a link, which is how some
/// versions had it, it stops being one. If there is a folder in each place, what is in the old
/// one goes to the new one: Rustyard deletes the link when nothing is left inside, and later creates a
/// folder. What is in both stays where it is, and then there is no link.
pub fn move_folder(from: &str, to: &str) -> Result {
    if is_link(from) == Some(false) && is_link(to) == Some(true) {
        drop(take(to, file::DIRECTORY_FILE | file::DELETE_ON_CLOSE)?);
    }
    match (is_link(from), is_link(to)) {
        (Some(true), _) | (None, None) => return Ok(()),
        (Some(false), None) => rename(from, to)?,
        (Some(false), Some(_)) => {
            let mut is_left = false;
            for name in super::names(from)? {
                let (old, new) = (format!(r"{from}\{name}"), format!(r"{to}\{name}"));
                match name.as_str() {
                    "." | ".." => {}
                    _ if is_link(&new).is_some() => is_left = true,
                    _ => rename(&old, &new)?,
                }
            }
            if is_left {
                return Err(Status::DIRECTORY_NOT_EMPTY);
            }
            drop(take(from, file::DIRECTORY_FILE | file::DELETE_ON_CLOSE)?);
        }
        (None, Some(_)) => {}
    }
    link(from, to)
}

fn move_folders() {
    for (from, to) in MOVED {
        // On a new disk nothing knows the old places, except for the desktop, which looks for
        // Rustyard in its own.
        let result = match is_link(from) {
            None if to == RUSTYARD => create_folders(to).and_then(|()| link(from, to)),
            None => Ok(()),
            Some(_) => move_folder(from, to),
        };
        if let Err(error) = result {
            println!("No se puede mover {from}: {:#x}", error.0);
        }
    }
    for name in RUSTYARD_FILES {
        let (from, to) = (
            format!(r"{OLD_RUSTYARD}\{name}"),
            format!(r"{RUSTYARD}\{name}"),
        );
        if exists(&from) && !exists(&to) {
            _ = rename(&from, &to);
        }
    }
    remove_empty(OLD_RUSTYARD);
}

/// The numbers of a version, such as 0, 1, 0 and 22 in `0.1.0-preview.22`.
fn numbers(version: &str) -> impl Iterator<Item = u32> {
    let parts = version.split(|c: char| !c.is_ascii_digit());
    let numbers = parts.filter_map(|part| part.parse().ok());
    numbers.chain(core::iter::repeat(0)).take(8)
}

/// Whether a program that the ISO gives has to be put: the first time, or if it is newer than the one
/// there is. If the user has removed it, it does not come back.
pub fn is_wanted(brought: &str, given: Option<&str>, present: Option<&str>) -> bool {
    match (given, present) {
        (Some(given), _) if given == brought => false,
        (_, Some(present)) => numbers(brought).gt(numbers(present)),
        (given, None) => given.is_none(),
    }
}

/// Deletes what is in `old` and not in `new`, both with one path per line.
pub fn sweep(old: &str, new: &[&str]) {
    let old = old.lines().map(str::trim).filter(|path| !path.is_empty());
    for path in old {
        if !new.iter().any(|kept| kept.eq_ignore_ascii_case(path)) {
            erase(path);
        }
    }
}

/// Where something that was in one of the folders that have moved is now.
fn moved(path: &str) -> String {
    let new = MOVED.iter().find_map(|(from, to)| {
        let rest = path.strip_prefix(from)?;
        rest.starts_with('\\').then(|| format!("{to}{rest}"))
    });
    new.unwrap_or_else(|| path.into())
}

/// Prepares the folders of the disk and copies the files that come in the ISO, if they have
/// changed. Returns how many it has written. `progress` is told the size of each one that is done.
pub fn install(
    files: impl Iterator<Item = (&'static str, &'static [u8])>,
    progress: &mut dyn FnMut(usize),
) -> Result<usize> {
    for folder in FOLDERS {
        create_folders(folder)?;
    }
    move_folders();
    let files: Vec<_> = files.collect();
    let brought = |path: &str| files.iter().find(|file| file.0 == path).map(|file| file.1);

    // The one that updates itself is left as it is while the ISO brings the same version. That file
    // is written after the program, so if it is the same, the program is already in place.
    let origin = brought(UPDATED_ORIGIN);
    let same_version = origin.is_some_and(|data| holds(UPDATED_ORIGIN, data).unwrap_or(false));

    // What it brings of each one, if anything, and whether it has to be put.
    let given = GIVEN.map(|program| {
        let record = brought(program.record).and_then(|data| str::from_utf8(data).ok());
        let version = record.and_then(|record| program.version(record));
        let (mark, present) = (read_text(program.mark), read_text(program.record));
        let present = present
            .as_deref()
            .and_then(|record| program.version(record));
        let wanted = version.is_some_and(|v| is_wanted(v, mark.as_deref(), present));
        let is_new = mark.as_deref() != version;
        (program, version.filter(|_| is_new), wanted)
    });

    // A system that starts from its own disk brings none: they are those that were put there.
    let before = files.is_empty().then(|| read_text(INSTALLED)).flatten();
    match &before {
        Some(list) => security::set_installed(list.lines()),
        None => security::set_installed(files.iter().map(|file| file.0)),
    }
    let (mut written, mut own) = (0, Vec::new());
    for &(path, data) in &files {
        progress(data.len());
        let program = given.iter().find(|(program, ..)| program.has(path));
        if program.is_none() && path != FIRST_SETTINGS {
            own.push(path);
        }
        let left = program.is_some_and(|(.., wanted)| !wanted)
            || (same_version && path == UPDATED_PROGRAM && exists(path))
            || (path == FIRST_SETTINGS && exists(path));
        if left || holds(path, data).unwrap_or(false) {
            continue;
        }
        write(path, data)?;
        written += 1;
    }
    for (program, version, _) in &given {
        if let Some(version) = version {
            write(program.mark, version.as_bytes())?;
        }
    }
    // The settings of the user are the ones that count, also after an update.
    if exists(PLAYER_PORTABLE) {
        erase(PLAYER_PORTABLE);
    }

    // Without files it is not an ISO, but a test of the kernel.
    if !own.is_empty() {
        let old = read_text(INSTALLED);
        let list = own.join("\n");
        if old.as_deref() != Some(&list) {
            let retired = brought(RETIRED).and_then(|data| str::from_utf8(data).ok());
            let old = old.as_deref().or(retired).unwrap_or_default();
            // Their links lead to the new ones: what they had is still there.
            let old: Vec<String> = old.lines().map(moved).collect();
            sweep(&old.join("\n"), &own);
            write(INSTALLED, list.as_bytes())?;
        }
    }
    rescue(&security::installed());
    flush()?;
    Ok(written)
}
