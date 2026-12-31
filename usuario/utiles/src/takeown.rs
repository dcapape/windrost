//! `takeown`: makes a file belong to whoever runs it, or to the administrators, so that they can
//! then decide who uses it. The options and what it writes are those of Windows.

use crate::protection::{Descriptor, Entry, Protected, name_of, open, words};
use comun::access::{self, ADMINISTRATORS, ALLOW, FILES, FOLDERS, USER};
use comun::nt::file;
use ordenes::words::{children, has_wildcards, matches, split};
use ordenes::{Failure, Result, ask_letter, elevation, failure, say};
use std::fs;
use std::io;
use std::path::Path;

fn error(text: impl std::fmt::Display) -> Failure {
    failure(1, format!("ERROR: {text}"))
}

fn wrong(text: &str) -> Failure {
    error(format!(
        "Invalid syntax. {text}\r\nType \"TAKEOWN /?\" for usage."
    ))
}

struct Work {
    owner: &'static [u8],
    below: bool,
    /// What to answer when a folder cannot be read, if it has been said.
    answer: Option<char>,
    skips_links: bool,
    failed: bool,
}

/// Someone has said not to go on.
struct Stop;

impl Work {
    fn take(&self, path: &Path) -> io::Result<()> {
        let new = Descriptor {
            owner: self.owner.to_vec(),
            ..Descriptor::default()
        };
        open(path, file::WRITE_OWNER, false)?.protect(&new, access::OWNER_PART)
    }

    /// Everything for the new owner, and nothing for the rest.
    fn open_up(&self, path: &Path) -> io::Result<()> {
        let new = Descriptor {
            list: Some(vec![Entry {
                kind: ALLOW,
                flags: FILES | FOLDERS,
                rights: access::ALL,
                who: self.owner.to_vec(),
            }]),
            ..Descriptor::default()
        };
        let parts = access::LIST_PART | access::PROTECT;
        open(path, file::WRITE_DAC, false)?.protect(&new, parts)
    }

    fn visit(&mut self, path: &Path) -> std::result::Result<(), Stop> {
        let is_link = fs::symlink_metadata(path).is_ok_and(|data| data.is_symlink());
        if is_link && self.skips_links {
            return Ok(());
        }
        let place = ordenes::words::full(&path.to_string_lossy());
        match self.take(path) {
            Ok(()) if self.owner == ADMINISTRATORS => say!(
                "SUCCESS: The file (or folder): \"{place}\" now owned by the administrators group."
            ),
            Ok(()) => say!(
                "SUCCESS: The file (or folder): \"{place}\" now owned by user \"{}\".",
                name_of(self.owner)
            ),
            Err(error) => {
                self.failed = true;
                say!("ERROR: {}", words(&error));
                return Ok(());
            }
        }
        if !self.below || is_link || !fs::metadata(path).is_ok_and(|data| data.is_dir()) {
            return Ok(());
        }
        let folder = path.to_string_lossy();
        let inside = match children(&folder) {
            Ok(inside) => inside,
            Err(_) => {
                let answer = self.answer.unwrap_or_else(|| {
                    ask_letter(&format!(
                        "You do not have permission to read the contents of directory \
                         \"{place}\".\r\n\r\nDo you want to replace the directory permissions \
                         with permissions granting you\r\nfull control (\"Y\" for YES, \"N\" for \
                         NO or \"C\" to CANCEL)? "
                    ))
                });
                match answer {
                    'S' => {}
                    'C' => return Err(Stop),
                    _ => return Ok(()),
                }
                match self.open_up(path).and_then(|()| children(&folder)) {
                    Ok(inside) => inside,
                    Err(error) => {
                        self.failed = true;
                        say!("ERROR: {}", words(&error));
                        return Ok(());
                    }
                }
            }
        };
        for entry in inside {
            self.visit(&path.join(entry.file_name()))?;
        }
        Ok(())
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let mut work = Work {
        owner: USER,
        below: false,
        answer: None,
        skips_links: false,
        failed: false,
    };
    let mut target = None;
    let mut left = arguments.iter();
    while let Some(argument) = left.next() {
        let mut value = || {
            let value = left.next().filter(|value| !value.starts_with('/'));
            value.ok_or_else(|| wrong(&format!("Value expected for '{argument}'.")))
        };
        match argument.to_ascii_lowercase().as_str() {
            "/f" => target = Some(value()?.clone()),
            "/a" => work.owner = ADMINISTRATORS,
            "/r" => work.below = true,
            "/skipsl" => work.skips_links = true,
            "/d" => {
                work.answer = match value()?.to_ascii_lowercase().as_str() {
                    // The same letter that the question gives.
                    "y" => Some('S'),
                    "n" => Some('N'),
                    other => {
                        return Err(wrong(&format!(
                            "'{other}' is not a value allowed for '/d'."
                        )));
                    }
                }
            }
            "/s" | "/u" | "/p" => return Err(error("The request is not supported.")),
            _ => return Err(wrong(&format!("Invalid argument/option - '{argument}'."))),
        }
    }
    let Some(target) = target else {
        return Err(wrong("Mandatory option '/f' is missing."));
    };
    if work.answer.is_some() && !work.below {
        return Err(wrong("/D option is allowed only with /R."));
    }
    if work.owner == ADMINISTRATORS && !elevation::is_elevated() {
        return Err(error(
            "The current logged on user does not have administrative privileges.",
        ));
    }
    let (folder, name) = split(&target);
    let mut paths = Vec::new();
    if has_wildcards(name) {
        let place = if folder.is_empty() { "." } else { folder };
        for entry in children(place).map_err(|cause| error(words(&cause)))? {
            if matches(name, &entry.file_name().to_string_lossy()) {
                paths.push(Path::new(place).join(entry.file_name()));
            }
        }
    } else if fs::symlink_metadata(&target).is_ok() || open(Path::new(&target), 0, true).is_ok() {
        paths.push(target.into());
    }
    if paths.is_empty() {
        return Err(error("The system cannot find the file specified."));
    }
    for path in paths {
        if work.visit(&path).is_err() {
            return Ok(1);
        }
    }
    Ok(work.failed as u8)
}
