//! When it is asked, which is kept where Windows does. Only a program with the rights of an
//! administrator can change it.

use ordenes::line::wide;
use std::io;
use std::ptr::null_mut;

const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const BEHAVIOR: &str = "ConsentPromptBehaviorAdmin";
const DIMS: &str = "PromptOnSecureDesktop";
const LOCAL_MACHINE: usize = 0x8000_0002;
const DWORD: u32 = 4;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: usize,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u32,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: usize,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u32,
        size: u32,
    ) -> u32;
}

/// Only what these programs use is understood: in windrost the user has no password to be asked for.
#[derive(Clone, Copy)]
pub struct Policy {
    pub asks: bool,
    /// Whether the rest of the screen goes dark in the meantime.
    pub dims: bool,
}

fn read(name: &str) -> Option<u32> {
    const ONLY_DWORD: u32 = 0x10;
    let (mut data, mut size) = (0, 4);
    let (key, name) = (wide(KEY), wide(name));
    // SAFETY: the texts end in a null and what fits is stated.
    let status = unsafe {
        let (key, name) = (key.as_ptr(), name.as_ptr());
        RegGetValueW(
            LOCAL_MACHINE,
            key,
            name,
            ONLY_DWORD,
            null_mut(),
            &mut data,
            &mut size,
        )
    };
    (status == 0).then_some(data)
}

fn write(name: &str, value: u32) -> io::Result<()> {
    let (key, name) = (wide(KEY), wide(name));
    // SAFETY: the texts end in a null and the size is that of the number.
    let status =
        unsafe { RegSetKeyValueW(LOCAL_MACHINE, key.as_ptr(), name.as_ptr(), DWORD, &value, 4) };
    match status {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

impl Policy {
    /// If something is missing, the safest.
    pub fn load() -> Self {
        Self {
            asks: read(BEHAVIOR) != Some(0),
            dims: read(DIMS) != Some(0),
        }
    }

    pub fn save(self) -> io::Result<()> {
        /// Asking for the programs that are not Windows' own. Here, for all of them.
        const ASKS: u32 = 5;
        write(BEHAVIOR, if self.asks { ASKS } else { 0 })?;
        write(DIMS, self.dims as u32)
    }
}
