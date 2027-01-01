//! `secedit`: of all that it does on Windows, only giving the files of the system the permissions
//! that they had at first, which is what Microsoft says to run when they have been spoilt:
//! `secedit /configure /cfg %windir%\inf\defltbase.inf /db defltbase.sdb`.

use crate::protection::{Descriptor, Entry, Protected, open, words};
use crate::sfc::known;
use comun::access::{self, ADMINISTRATORS, INSTALLER, SYSTEM};
use comun::nt::file;
use ordenes::line::Output;
use ordenes::{Failure, Result, elevation, failure, help};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Those that only have something of their own if somebody has decided it, with everything inside.
const FOLDERS: [&str; 2] = [r"C:\Windows", r"C:\Program Files"];
/// Those that have their own permissions from the start, and whose they are. The one of the user has
/// its things: only the folder itself is touched.
const FIXED: [(&str, &[u8]); 10] = [
    (r"C:\", INSTALLER),
    (r"C:\Windows", INSTALLER),
    (r"C:\Windows\System32", INSTALLER),
    (r"C:\Program Files", INSTALLER),
    (r"C:\Program Files (x86)", INSTALLER),
    (r"C:\Users", SYSTEM),
    (r"C:\Users\usuario", access::USER),
    (r"C:\ProgramData", SYSTEM),
    (r"C:\ProgramData\Microsoft", SYSTEM),
    (r"C:\ProgramData\Microsoft\Windows", SYSTEM),
];
/// Nobody can touch it, not even to look.
const KEEPER: &str = r"C:\Windows\Keeper";

fn wrong() -> Failure {
    help::show("secedit");
    failure(1, "")
}

/// Whose it is at first.
fn owner_of(path: &Path, own: &HashSet<String>) -> &'static [u8] {
    let path = path.to_string_lossy();
    let fixed = FIXED.iter().find(|one| one.0.eq_ignore_ascii_case(&path));
    match fixed {
        Some((_, owner)) => owner,
        None if own.contains(&path.to_lowercase()) => INSTALLER,
        None => ADMINISTRATORS,
    }
}

/// Whether nobody has decided anything about it, so that there is nothing to write.
fn is_untouched(now: &Descriptor, owner: &[u8], is_known: bool) -> bool {
    let Some(list) = &now.list else {
        return false;
    };
    let is_rule = |(entry, (rights, who)): (&Entry, &(u32, &[u8]))| {
        (entry.kind, entry.flags, entry.rights) == (access::ALLOW, 0, *rights) && entry.who == *who
    };
    now.owner == owner
        && now.label.is_none()
        && match is_known {
            true => {
                let usual = access::OF_INSTALLER;
                list.len() == usual.len() && list.iter().zip(&usual).all(is_rule)
            }
            false => !now.is_protected && list.iter().all(Entry::is_inherited),
        }
}

fn restore(path: &Path, own: &HashSet<String>) -> io::Result<()> {
    let is_known = own.contains(&path.to_string_lossy().to_lowercase());
    let owner = owner_of(path, own);
    let now = open(path, file::READ_CONTROL, true).and_then(|file| file.protection());
    if now.is_ok_and(|now| is_untouched(&now, owner, is_known)) {
        return Ok(());
    }
    let owned = |owner: &[u8]| Descriptor {
        owner: owner.to_vec(),
        ..Descriptor::default()
    };
    // Whoever takes it can then change the rest.
    let taken = open(path, file::WRITE_OWNER, true)?;
    taken.protect(&owned(ADMINISTRATORS), access::OWNER_PART)?;
    let opened = open(path, file::WRITE_DAC | file::WRITE_OWNER, true)?;
    let empty = Descriptor {
        list: Some(Vec::new()),
        ..Descriptor::default()
    };
    // A label that is not there takes the one that there was.
    opened.protect(&empty, access::LIST_PART | access::UNPROTECT)?;
    opened.protect(&empty, access::LABEL_PART)?;
    opened.protect(&owned(owner), access::OWNER_PART)
}

struct Work {
    own: HashSet<String>,
    output: Output,
    failed: usize,
}

impl Work {
    fn restore(&mut self, path: &Path) {
        if let Err(error) = restore(path, &self.own) {
            self.failed += 1;
            let text = format!("{}: {}", path.display(), words(&error));
            self.output.line(&text);
        }
    }

    /// First the folder and then what is inside, which may not be readable until then.
    fn walk(&mut self, folder: PathBuf) {
        self.restore(&folder);
        let inside = match fs::read_dir(&folder) {
            Ok(inside) => inside,
            Err(error) => {
                self.failed += 1;
                let text = format!("{}: {}", folder.display(), words(&error));
                return self.output.line(&text);
            }
        };
        for one in inside.flatten() {
            let path = one.path();
            // Those that windrost depends on cannot be changed, so there is nothing to give back.
            let is_kept = path.to_string_lossy().eq_ignore_ascii_case(KEEPER)
                || comun::keeper::is_kept(&path.to_string_lossy());
            if is_kept {
                continue;
            }
            // What is behind a link is somewhere else.
            match one.file_type() {
                Ok(kind) if kind.is_dir() => self.walk(path),
                _ => self.restore(&path),
            }
        }
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let mut left = arguments.iter();
    if !left
        .next()
        .is_some_and(|first| first.eq_ignore_ascii_case("/configure"))
    {
        return Err(wrong());
    }
    let mut template = None;
    while let Some(option) = left.next() {
        match option.to_lowercase().as_str() {
            "/cfg" => template = Some(left.next().ok_or_else(wrong)?.to_lowercase()),
            // The database and the record of what is done are not kept.
            "/db" | "/log" => drop(left.next().ok_or_else(wrong)?),
            "/areas" => {
                let area = left.next().ok_or_else(wrong)?;
                if !area.eq_ignore_ascii_case("filestore") {
                    return Err(failure(1, format!("{area}: only FILESTORE is supported.")));
                }
            }
            "/overwrite" | "/quiet" | "/verbose" => {}
            _ => return Err(wrong()),
        }
    }
    let template = template.ok_or_else(wrong)?;
    if !template.ends_with(r"\inf\defltbase.inf") {
        return Err(failure(
            1,
            r"Only the template %windir%\inf\defltbase.inf is supported.",
        ));
    }
    if !elevation::is_elevated() {
        return Err(failure(1, words(&io::Error::from_raw_os_error(5))));
    }
    let own = known()?.into_iter().map(|one| one.path.to_lowercase());
    let mut work = Work {
        own: own.collect(),
        output: Output::new(),
        failed: 0,
    };
    for (path, _) in FIXED {
        if Path::new(path).exists() {
            work.restore(Path::new(path));
        }
    }
    for folder in FOLDERS {
        work.walk(folder.into());
    }
    work.output.line("");
    if work.failed > 0 {
        let text = format!("The task has completed with {} errors.", work.failed);
        work.output.line(&text);
        return Ok(1);
    }
    work.output.line("The task has completed successfully.");
    Ok(0)
}
