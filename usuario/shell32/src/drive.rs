//! The drives that can be taken out: whether one is, and ejecting it from its menu.

use crate::format::About;
use crate::info::drive_letter;
use crate::sheet::{says, warns};
use crate::text::*;
use alloc::format;
use comun::nt::volume;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn DeviceIoControl(
        handle: u64,
        order: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        returned: *mut u32,
        overlapped: u64,
    ) -> i32;
    fn GetLastError() -> u32;
    fn GetUserDefaultUILanguage() -> u16;
}

const ACCESS_DENIED: u32 = 5;
const BUSY: u32 = 170;

pub const READ_AND_WRITE: u32 = 0xC000_0000;

/// The drive itself, as `\\.\E:`.
pub struct Device(u64);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: it is its own handle.
        unsafe { CloseHandle(self.0) };
    }
}

impl Device {
    pub fn open(letter: char, access: u32) -> Result<Self, u32> {
        const SHARED: u32 = 3;
        const EXISTING: u32 = 3;
        let name = terminated(&wide(&format!(r"\\.\{letter}:")));
        // SAFETY: the name ends in a null.
        unsafe {
            match CreateFileW(name.as_ptr(), access, SHARED, 0, EXISTING, 0, 0) {
                u64::MAX => Err(GetLastError()),
                handle => Ok(Self(handle)),
            }
        }
    }

    pub fn give(&self, order: u32, input: &[u8], output: &mut [u8]) -> Result<(), u32> {
        let (from, to) = (input.as_ptr(), output.as_mut_ptr());
        let (size, room) = (input.len() as u32, output.len() as u32);
        let mut done = 0;
        // SAFETY: both have those sizes.
        unsafe {
            match DeviceIoControl(self.0, order, from, size, to, room, &mut done, 0) {
                0 => Err(GetLastError()),
                _ => Ok(()),
            }
        }
    }
}

pub fn choose<'a>(spanish: &'a str, english: &'a str) -> &'a str {
    const SPANISH: u16 = 0x0A;
    // SAFETY: it only returns a number.
    match unsafe { GetUserDefaultUILanguage() } & 0x3FF {
        SPANISH => spanish,
        _ => english,
    }
}

/// How the menu says it.
pub fn eject_text() -> &'static str {
    choose("E&xpulsar", "E&ject")
}

/// Whether a path is that of a whole drive that is plugged in by USB.
pub fn is_ejectable(path: &[u16]) -> bool {
    const BUS: usize = 28;
    const USB: u8 = 7;
    let Some(letter) = drive_letter(path) else {
        return false;
    };
    let mut about = [0; 40];
    let asked = Device::open(letter, 0)
        .and_then(|drive| drive.give(volume::QUERY_PROPERTY, &[0; 12], &mut about));
    asked.is_ok() && about[BUS] == USB
}

/// Saves what is left, takes the letter away and says whether it can be taken out.
pub fn eject(owner: u64, path: &[u16]) {
    let Some(letter) = drive_letter(path) else {
        return;
    };
    let result = Device::open(letter, READ_AND_WRITE).and_then(|drive| {
        drive.give(volume::LOCK, &[], &mut [])?;
        drive.give(volume::DISMOUNT, &[], &mut [])?;
        drive.give(volume::EJECT, &[], &mut [])
    });
    let title = choose("Expulsar", "Eject");
    match result {
        Ok(()) => says(
            owner,
            title,
            &choose(
                "Ya puedes retirar la unidad {}.",
                "You can now remove drive {}.",
            )
            .replace("{}", &format!("{letter}:")),
        ),
        Err(ACCESS_DENIED | BUSY) => warns(
            owner,
            title,
            &choose(
                "No se ha expulsado la unidad {}, porque algún programa tiene algo abierto en ella.\r\n\r\nCiérralo y vuelve a intentarlo.",
                "Drive {} has not been ejected, because a program has something open in it.\r\n\r\nClose it and try again.",
            )
            .replace("{}", &format!("{letter}:")),
        ),
        Err(error) => warns(
            owner,
            title,
            &choose(
                "No se ha podido guardar todo en la unidad {} (error {n}).\r\n\r\nNo la retires todavía.",
                "Not everything could be saved in drive {} (error {n}).\r\n\r\nDo not remove it yet.",
            )
            .replace("{}", &format!("{letter}:"))
            .replace("{n}", &format!("{error}")),
        ),
    }
}

/// Why a drive can only be read, for its properties. Nothing if it can be changed.
pub fn why_only_read(path: &[u16]) -> &'static str {
    use volume::only_read;
    let about = drive_letter(path).and_then(|letter| About::of(letter).ok());
    let reason = about.map_or(0, |about| about.reason);
    let (spanish, english) = match reason {
        0 => return "",
        only_read::FAILED => (
            "Solo lectura: ha fallado al escribir en ella.",
            "Read only: writing on it has failed.",
        ),
        only_read::IN_USE => (
            "Solo lectura: se retiró sin expulsarla. Repásala en Windows con chkdsk.",
            "Read only: it was removed without ejecting it. Check it in Windows with chkdsk.",
        ),
        only_read::LOG => (
            "Solo lectura: Windows dejó cambios a medias en su registro. Ábrela en Windows y expúlsala.",
            "Read only: Windows left changes half done in its log. Open it in Windows and eject it.",
        ),
        only_read::HIBERNATED => (
            "Solo lectura: hay un Windows hibernado en ella. Enciéndelo y apágalo del todo.",
            "Read only: there is a hibernated Windows in it. Start it and shut it down completely.",
        ),
        only_read::UNKNOWN => (
            "Solo lectura: es de una versión de NTFS que no se sabe cambiar.",
            "Read only: it is of a version of NTFS that is not known how to change.",
        ),
        only_read::PROTECTED => (
            "Solo lectura: está protegida contra escritura.",
            "Read only: it is write-protected.",
        ),
        only_read::FOREIGN => (
            "Solo lectura: windrost no cambia los discos con Btrfs o ZFS.",
            "Read only: windrost does not change disks with Btrfs or ZFS.",
        ),
        _ => (
            "Solo lectura: tiene algo dañado. Repásala en Windows con chkdsk.",
            "Read only: something in it is damaged. Check it in Windows with chkdsk.",
        ),
    };
    choose(spanish, english)
}
