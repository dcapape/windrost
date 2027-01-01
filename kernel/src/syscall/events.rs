//! The calls of the programs, for the traces that ask for them: the calls themselves, and what is
//! done with the files.

use super::*;
use comun::trace::source;

pub fn is_on() -> bool {
    system::is_on(source::SYSTEM_CALL | source::FILE_IO | source::FILE_IO_INIT)
}

impl Call<'_> {
    pub fn run_traced(&self) -> Status {
        let is_call = system::is_on(source::SYSTEM_CALL);
        if is_call {
            system::call_starts(self.frame.rip);
        }
        let request = match system::is_on(source::FILE_IO | source::FILE_IO_INIT) {
            true => self.file_request().ok().flatten(),
            false => None,
        };
        let status = self.run().unwrap_or_else(|error| error);
        if let Some(request) = request {
            system::file_done(request, 0, status);
        }
        if is_call {
            system::call_ends(status);
        }
        status
    }

    /// If it does something with a file, it is told, and it has a number. Opening one and closing
    /// it are told where they are done.
    fn file_request(&self) -> Result<Option<u64>> {
        const FLUSH: u8 = 73;
        const SET: u8 = 69;
        const DELETE: u8 = 70;
        const RENAME: u8 = 71;
        const QUERY: u8 = 74;
        const CONTROL: u8 = 75;
        let number = self.frame.rax as u32;
        let is_file = matches!(
            number,
            syscall::READ_FILE
                | syscall::READ_FILE_SCATTER
                | syscall::WRITE_FILE
                | syscall::WRITE_FILE_GATHER
                | syscall::FLUSH_BUFFERS_FILE
                | syscall::QUERY_INFORMATION_FILE
                | syscall::SET_INFORMATION_FILE
                | syscall::QUERY_DIRECTORY_FILE
                | syscall::FS_CONTROL_FILE
        );
        if !is_file {
            return Ok(None);
        }
        let Object::File(opened) = self.object(0)? else {
            return Ok(None);
        };
        let request = system::new_request();
        if !system::is_on(source::FILE_IO_INIT) {
            return Ok(Some(request));
        }
        let file = opened.number();
        match number {
            syscall::FLUSH_BUFFERS_FILE => system::file_simple(request, file, FLUSH),
            syscall::QUERY_INFORMATION_FILE => {
                system::file_asked(request, file, self.arg(4)? as u32, QUERY);
            }
            syscall::SET_INFORMATION_FILE => {
                let class = self.arg(4)? as u32;
                let kind = match class {
                    file::DISPOSITION_INFORMATION => DELETE,
                    file::RENAME_INFORMATION => RENAME,
                    _ => SET,
                };
                system::file_asked(request, file, class, kind);
            }
            syscall::FS_CONTROL_FILE => {
                system::file_asked(request, file, self.arg(5)? as u32, CONTROL);
            }
            syscall::QUERY_DIRECTORY_FILE => {
                let pattern = match self.arg(9)? {
                    0 => String::new(),
                    address => self.read_string(address)?,
                };
                let (size, class) = (self.arg(6)? as u32, self.arg(7)? as u32);
                system::file_listed(request, file, size, class, &pattern);
            }
            _ => {
                let is_write = matches!(number, syscall::WRITE_FILE | syscall::WRITE_FILE_GATHER);
                let offset = match self.offset()? {
                    Some(offset) => offset as u64,
                    None => *opened.position.lock(),
                };
                let size = self.arg(6)? as u32;
                system::file_moved(request, file, offset, size, is_write);
            }
        }
        Ok(Some(request))
    }
}
