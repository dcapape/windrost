//! `permissions.exe`: the dialog with the owner and the permissions of a file or a folder. The page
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
#[path = "../../regedit/src/rules.rs"]
mod rules;

use comun::access::{LIST_PART, OWNER_PART};
use native::Window;
use ordenes::descriptor::Descriptor;
use ordenes::registry::{Answer, wide};
use rules::{Kind, Object};
use std::path::PathBuf;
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

struct File {
    path: PathBuf,
    is_folder: bool,
}

impl Object for File {
    fn kind(&self) -> &'static Kind {
        match self.is_folder {
            true => &kinds::FOLDER,
            false => &kinds::FILE,
        }
    }

    fn name(&self) -> String {
        self.path.display().to_string()
    }

    fn read(&self) -> Answer<Descriptor> {
        const PARTS: u32 = OWNER_PART | LIST_PART;
        const BUFFER_TOO_SMALL: u32 = 122;
        const INVALID_DATA: u32 = 13;
        let name = wide(&self.name());
        let mut data = vec![0; 1024];
        loop {
            let (size, mut needed) = (data.len() as u32, 0);
            // SAFETY: the name ends in a null and the block has that size.
            let result = done(unsafe {
                GetFileSecurityW(name.as_ptr(), PARTS, data.as_mut_ptr(), size, &mut needed)
            });
            match result {
                Ok(()) => return Descriptor::parse(&data).ok_or(INVALID_DATA),
                Err(BUFFER_TOO_SMALL) if needed > size => data.resize(needed as usize, 0),
                Err(code) => return Err(code),
            }
        }
    }

    fn write(&self, parts: u32, new: &Descriptor) -> Answer {
        let data = new.bytes(comun::access::AUTO_INHERITED);
        // SAFETY: the name ends in a null and the descriptor is whole.
        done(unsafe { SetFileSecurityW(wide(&self.name()).as_ptr(), parts, data.as_ptr()) })
    }
}

fn main() -> ExitCode {
    native::use_dark_colors();
    let none = Window(0);
    let Some(path) = env::args_os().nth(1).map(PathBuf::from) else {
        none.error("Uso: permissions <archivo o carpeta>");
        return ExitCode::FAILURE;
    };
    let is_folder = match path.metadata() {
        Ok(data) => data.is_dir(),
        Err(error) => {
            none.error(&format!("{}\r\n{error}", path.display()));
            return ExitCode::FAILURE;
        }
    };
    match rules::open(none, &File { path, is_folder }) {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    }
}
