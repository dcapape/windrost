//! `permissions.exe`: the dialog with the owner and the permissions of a file, a folder or several of
//! them, which end up with the same ones. The page
//! "Seguridad" of its properties opens it, as an administrator if they are needed: that way neither
//! the desktop nor the program that shows the properties has to be one.
//!
//! It ends with 0 if something has been saved.

#![windows_subsystem = "windows"]

// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/form.rs"]
mod form;
mod kinds;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod rights;
#[path = "../../regedit/src/rules.rs"]
mod rules;

use comun::access::{self, LIST_PART, OWNER_PART};
use native::Window;
use ordenes::descriptor::Descriptor;
use ordenes::registry::{Answer, wide};
use rules::{Kind, Object};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, io};

ordenes::manifest!("manifest.xml");

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetFileSecurityW(
        name: *const u16,
        parts: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const u8) -> i32;
}

/// That of the messages.
fn title() -> &'static str {
    "Seguridad"
}

fn system_error(code: u32) -> String {
    io::Error::from_raw_os_error(code as i32).to_string()
}

/// The error of the last function, or nothing if it has worked.
fn done(result: i32) -> Answer {
    match result {
        0 => Err(io::Error::last_os_error().raw_os_error().unwrap_or(1) as u32),
        _ => Ok(()),
    }
}

struct Item {
    path: PathBuf,
    is_folder: bool,
}

struct Items {
    all: Vec<Item>,
    differ: bool,
    /// The one that could not be changed.
    failed: RefCell<Option<String>>,
}

/// Its owner and its list.
const USUAL: u32 = OWNER_PART | LIST_PART;

/// Those parts, in a single block.
fn read(path: &Path, parts: u32) -> Answer<Vec<u8>> {
    const BUFFER_TOO_SMALL: u32 = 122;
    let name = wide(&path.display().to_string());
    let mut data = vec![0; 1024];
    loop {
        let (size, mut needed) = (data.len() as u32, 0);
        // SAFETY: the name ends in a null and the block has that size.
        let result = done(unsafe {
            GetFileSecurityW(name.as_ptr(), parts, data.as_mut_ptr(), size, &mut needed)
        });
        match result {
            Ok(()) => return Ok(data),
            Err(BUFFER_TOO_SMALL) if needed > size => data.resize(needed as usize, 0),
            Err(code) => return Err(code),
        }
    }
}

/// What a file takes from a list that is also for folders: nothing is inside it.
fn for_file(new: &Descriptor) -> Descriptor {
    let mut own = new.clone();
    if let Some(list) = &mut own.list {
        list.retain(|rule| rule.flags & access::ONLY_INHERITED == 0);
        list.iter_mut()
            .for_each(|rule| rule.flags &= access::INHERITED);
    }
    own
}

impl Items {
    fn new(all: Vec<Item>) -> Self {
        let first = read(&all[0].path, USUAL);
        let is_like_first = |item: &Item| match (&first, read(&item.path, USUAL)) {
            (Ok(first), Ok(own)) => {
                access::are_alike(first, &own, item.is_folder == all[0].is_folder)
            }
            // Reading them all again says it.
            _ => true,
        };
        Self {
            differ: !all[1..].iter().all(is_like_first),
            all,
            failed: RefCell::new(None),
        }
    }

    /// The first folder, which says more than a file, or the first one.
    fn model(&self) -> &Item {
        let folder = self.all.iter().find(|item| item.is_folder);
        folder.unwrap_or(&self.all[0])
    }
}

impl Object for Items {
    fn kind(&self) -> &'static Kind {
        let has_folder = self.all.iter().any(|item| item.is_folder);
        match (&self.all[..], has_folder) {
            ([_], true) => &kinds::FOLDER,
            ([_], false) => &kinds::FILE,
            (_, true) => &kinds::SEVERAL,
            (_, false) => &kinds::FILES_ONLY,
        }
    }

    fn name(&self) -> String {
        const MOST: usize = 3;
        if let [one] = &self.all[..] {
            return one.path.display().to_string();
        }
        let names = self.all.iter().take(MOST).map(|item| {
            let name = item.path.file_name().unwrap_or(item.path.as_os_str());
            name.display().to_string()
        });
        let names: Vec<_> = names.collect();
        let more = if self.all.len() > MOST { "…" } else { "" };
        format!("{} elementos: {}{more}", self.all.len(), names.join(", "))
    }

    /// Those of the one that serves as a model, if all of them can be read.
    fn read(&self) -> Answer<Descriptor> {
        const INVALID_DATA: u32 = 13;
        for item in &self.all {
            read(&item.path, USUAL)?;
        }
        Descriptor::parse(&read(&self.model().path, USUAL)?).ok_or(INVALID_DATA)
    }

    /// The rest are changed even if one fails.
    fn write(&self, parts: u32, new: &Descriptor) -> Answer {
        let mut result = Ok(());
        let has_several = self.all.len() > 1;
        for item in &self.all {
            let own = match item.is_folder {
                true => new.clone(),
                false => for_file(new),
            };
            let data = own.bytes(access::AUTO_INHERITED);
            let name = item.path.display().to_string();
            // SAFETY: the name ends in a null and the descriptor is whole.
            let one = done(unsafe { SetFileSecurityW(wide(&name).as_ptr(), parts, data.as_ptr()) });
            if one.is_err() && result.is_ok() {
                *self.failed.borrow_mut() = has_several.then_some(name);
                result = one;
            }
        }
        result
    }

    fn has_audit(&self) -> bool {
        self.all.len() == 1
    }

    fn read_audit(&self) -> Answer<Descriptor> {
        const INVALID_DATA: u32 = 13;
        let data = read(&self.all[0].path, access::AUDIT_PART)?;
        Descriptor::parse_audit(&data).ok_or(INVALID_DATA)
    }

    fn write_audit(&self, parts: u32, new: &Descriptor) -> Answer {
        let name = wide(&self.all[0].path.display().to_string());
        let data = new.audit_bytes();
        // SAFETY: the name ends in a null and the descriptor is whole.
        done(unsafe { SetFileSecurityW(name.as_ptr(), parts, data.as_ptr()) })
    }

    fn differs(&self) -> bool {
        self.differ
    }

    fn failed(&self) -> Option<String> {
        self.failed.borrow().clone()
    }
}

fn main() -> ExitCode {
    native::use_dark_colors();
    let none = Window(0);
    let mut all = Vec::new();
    for path in env::args_os().skip(1).map(PathBuf::from) {
        match path.metadata() {
            Ok(data) => all.push(Item {
                is_folder: data.is_dir(),
                path,
            }),
            Err(error) => {
                none.error(&format!("{}\r\n{error}", path.display()));
                return ExitCode::FAILURE;
            }
        }
    }
    if all.is_empty() {
        none.error("Uso: permissions <archivo o carpeta>…");
        return ExitCode::FAILURE;
    }
    let items = Items::new(all);
    let question = format!(
        "Los elementos elegidos tienen permisos distintos. Si sigues, se parte de los de este, y al \
         aceptar todos quedarán iguales:\r\n{}\r\n\r\n¿Seguir?",
        items.model().path.display()
    );
    if items.differ && !none.ask(&question) {
        return ExitCode::FAILURE;
    }
    match rules::open(none, &items) {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}
