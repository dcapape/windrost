//! `format`: erases a drive that is plugged in by USB and leaves it empty. It always asks before, naming
//! the drive, its size and what is lost: the answer may come from a file, but there is no switch to skip
//! the question.

use comun::nt::{Status, volume};
use ordenes::line::{Line, last_error, wide};
use ordenes::{Failure, Result, failure, print, say};
use std::io::{self, Write};
use std::ptr;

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
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        system_size: u32,
    ) -> i32;
}

struct Device(u64);

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: it is its own handle.
        unsafe { CloseHandle(self.0) };
    }
}

impl Device {
    fn open(letter: char) -> Result<Self> {
        const READ_AND_WRITE: u32 = 0xC000_0000;
        const SHARED: u32 = 3;
        const EXISTING: u32 = 3;
        let name = wide(&format!(r"\\.\{letter}:"));
        // SAFETY: the name ends in a null.
        match unsafe { CreateFileW(name.as_ptr(), READ_AND_WRITE, SHARED, 0, EXISTING, 0, 0) } {
            u64::MAX => Err(last_error()),
            handle => Ok(Self(handle)),
        }
    }

    fn give(&self, order: u32, input: &[u8], output: &mut [u8]) -> Result<()> {
        let (from, to) = (input.as_ptr(), output.as_mut_ptr());
        let (size, room) = (input.len() as u32, output.len() as u32);
        let mut done = 0;
        // SAFETY: both have those sizes.
        match unsafe { DeviceIoControl(self.0, order, from, size, to, room, &mut done, 0) } {
            0 => Err(last_error()),
            _ => Ok(()),
        }
    }
}

/// The name and the format that it has now.
fn current(letter: char) -> (String, String) {
    let root = wide(&format!(r"{letter}:\"));
    let (mut name, mut system) = ([0_u16; 64], [0_u16; 32]);
    let none = ptr::null_mut();
    // SAFETY: the text ends in a null, and the two others have those sizes.
    unsafe {
        let (to, size) = (name.as_mut_ptr(), name.len() as u32);
        let (kind, room) = (system.as_mut_ptr(), system.len() as u32);
        GetVolumeInformationW(root.as_ptr(), to, size, none, none, none, kind, room);
    }
    let text = |text: &[u16]| {
        let units = text.iter().copied().take_while(|&unit| unit != 0);
        String::from_utf16_lossy(&units.collect::<Vec<_>>())
    };
    (text(&name), text(&system))
}

/// In bytes, as `4096` or `64K`.
fn cluster(text: &str) -> Option<u32> {
    let upper = text.to_ascii_uppercase();
    let (number, times) = match upper.strip_suffix('K') {
        Some(number) => (number, 1 << 10),
        None => match upper.strip_suffix('M') {
            Some(number) => (number, 1 << 20),
            None => (&*upper, 1),
        },
    };
    let size = number.parse::<u32>().ok()?.checked_mul(times)?;
    (size >= 512 && size.is_power_of_two()).then_some(size)
}

/// The letter of `E:` or `E:\`.
fn letter_of(text: &str) -> Option<char> {
    let mut letters = text.chars();
    let letter = letters.next()?.to_ascii_uppercase();
    let is_drive = letter.is_ascii_uppercase() && matches!(letters.as_str(), ":" | r":\");
    is_drive.then_some(letter)
}

fn invalid(argument: &str) -> Failure {
    failure(1, format!("Invalid parameter - {argument}"))
}

fn is_accepted() -> Result<bool> {
    print(format_args!("Proceed with Format (Y/N)? "));
    _ = io::stdout().flush();
    let mut answer = String::new();
    let read = io::stdin().read_line(&mut answer);
    read.map_err(|error| failure(4, error.to_string()))?;
    Ok(matches!(
        answer.trim().chars().next(),
        Some('y' | 'Y' | 's' | 'S')
    ))
}

pub fn run(arguments: &[String]) -> Result<u8> {
    const SWITCHES: [&str; 5] = ["fs:", "v:", "a:", "q", "x"];
    let line = Line::parse(arguments, &SWITCHES, false, invalid)?;
    let [drive] = &line.rest[..] else {
        let text = match line.rest.get(1) {
            Some(other) => format!("Invalid parameter - {other}"),
            None => "Required parameter missing -".into(),
        };
        return Err(failure(1, text));
    };
    let letter = letter_of(drive).ok_or_else(|| failure(1, "Invalid drive specification."))?;
    let (label, system) = current(letter);
    let wanted = line.value("fs").map(str::to_ascii_uppercase);
    // Without saying it, the one that it has.
    let name = wanted.unwrap_or_else(|| system.to_ascii_uppercase());
    let (number, name) = match &*name {
        "FAT32" => (volume::format::FAT32, "FAT32"),
        "NTFS" => (volume::format::NTFS, "NTFS"),
        "EXFAT" | "RAW" | "" => (volume::format::EXFAT, "exFAT"),
        other => return Err(failure(1, format!("{other} is not a valid file system"))),
    };
    let unit = match line.value("a") {
        Some(text) => cluster(text).ok_or_else(|| invalid(&format!("/A:{text}")))?,
        None => 0,
    };
    let new_label = line.value("v").unwrap_or_default();
    let units: Vec<u16> = new_label.encode_utf16().collect();
    if units.len() > volume::LONGEST_LABEL {
        return Err(failure(1, "Invalid characters in volume label"));
    }
    if letter == 'C' {
        return Err(failure(
            4,
            "Cannot format. This volume has the system that is being used.",
        ));
    }

    let device = Device::open(letter)?;
    let mut about = [0; volume::ASK_FORMAT_SIZE];
    device.give(volume::ASK_FORMAT, &[], &mut about)?;
    let [a, b, c, d, e, f, g, h, i, j, k, l, ..] = about;
    let bytes = u64::from_le_bytes([a, b, c, d, e, f, g, h]);
    match Status(u32::from_le_bytes([i, j, k, l])) {
        Status(0) => {}
        Status::MEDIA_WRITE_PROTECTED => {
            return Err(failure(4, "Cannot format. This volume is write protected."));
        }
        _ => {
            return Err(failure(
                4,
                "Cannot format. The disk has a GPT table or several partitions, and it is not clear \
                 which one should be erased.",
            ));
        }
    }
    let megabytes = bytes >> 20;
    let called = match &*label {
        "" => String::new(),
        label => format!(" \"{label}\""),
    };
    let old = if system.is_empty() { "RAW" } else { &*system };
    say!("The type of the file system is {old}.");
    say!("The new file system is {name}.");
    say!("");
    say!("WARNING, ALL DATA ON DRIVE {letter}:{called} ({megabytes} MB) WILL BE LOST!");
    say!("Its files and folders cannot be recovered.");
    if !is_accepted()? {
        say!("");
        return Ok(5);
    }
    say!("QuickFormatting {megabytes} MB");
    let mut input = [number.to_le_bytes(), unit.to_le_bytes()].concat();
    input.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    device.give(volume::LOCK, &[], &mut []).map_err(|_| {
        failure(
            4,
            "Cannot lock the drive. The volume is still in use by another program.",
        )
    })?;
    let mut answer = [0; 4];
    let result = device.give(volume::FORMAT, &input, &mut answer);
    result.map_err(|error| failure(1, error.text))?;
    say!("Format complete.");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clusters() {
        assert_eq!(cluster("4096"), Some(4096));
        assert_eq!(cluster("64k"), Some(65536));
        assert_eq!(cluster("1M"), Some(1 << 20));
        for bad in ["", "0", "3000", "256", "K", "9999999M", "-4096"] {
            assert_eq!(cluster(bad), None, "{bad}");
        }
    }

    #[test]
    fn letters() {
        assert_eq!(letter_of("e:"), Some('E'));
        assert_eq!(letter_of(r"E:\"), Some('E'));
        for bad in ["", "E", "1:", r"E:\fotos", "EE:"] {
            assert_eq!(letter_of(bad), None, "{bad}");
        }
    }
}
