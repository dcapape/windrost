//! `mklink`, which belongs to `cmd`.

use ordenes::line::{Line, explain, last_error, wide};
use ordenes::words::full;
use ordenes::{Result, failure, say};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io;
use std::os::windows::fs::{OpenOptionsExt, symlink_dir, symlink_file};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

const SYNTAX: &str = "The syntax of the command is incorrect.";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateHardLinkW(link: *const u16, target: *const u16, security: usize) -> i32;
    fn DeviceIoControl(
        file: *mut c_void,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        done: *mut u32,
        overlapped: usize,
    ) -> i32;
}

/// `REPARSE_DATA_BUFFER` of a junction: where it leads and how it is shown.
fn junction_data(target: &str) -> Vec<u8> {
    const MOUNT_POINT: u32 = 0xA000_0003;
    let text = |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let (place, shown) = (text(&format!(r"\??\{target}")), text(target));
    let mut data = MOUNT_POINT.to_le_bytes().to_vec();
    let sizes = [
        // What comes after the first eight bytes.
        8 + place.len() + 2 + shown.len() + 2,
        0,
        0,
        place.len(),
        place.len() + 2,
        shown.len(),
    ];
    data.extend(sizes.iter().flat_map(|&size| (size as u16).to_le_bytes()));
    data.extend(place);
    data.extend([0, 0]);
    data.extend(shown);
    data.extend([0, 0]);
    data
}

fn junction(link: &str, target: &str) -> Result {
    const WRITE: u32 = 0x4000_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP: u32 = 0x0200_0000;
    const SET_REPARSE_POINT: u32 = 0x0009_00A4;
    fs::create_dir(link).map_err(|error| explain(&error))?;
    let data = junction_data(&full(target));
    let options = File::options()
        .access_mode(WRITE)
        .custom_flags(OPEN_REPARSE_POINT | BACKUP)
        .open(link);
    let done = options
        .map_err(|error| explain(&error).into())
        .and_then(|folder: File| {
            let mut size = 0;
            // SAFETY: the data have that size and last until the end of the call.
            let done = unsafe {
                DeviceIoControl(
                    folder.as_raw_handle(),
                    SET_REPARSE_POINT,
                    data.as_ptr().cast(),
                    data.len() as u32,
                    ptr::null_mut(),
                    0,
                    &mut size,
                    0,
                )
            };
            if done == 0 { Err(last_error()) } else { Ok(()) }
        });
    if done.is_err() {
        let _ = fs::remove_dir(link);
    }
    done
}

pub fn mklink(arguments: &[String]) -> Result<u8> {
    let line = Line::parse(arguments, &["d", "h", "j"], false, |_| failure(1, SYNTAX))?;
    let [link, target] = &line.rest[..] else {
        return Err(failure(1, SYNTAX));
    };
    let (link, target) = (link.replace('/', "\\"), target.replace('/', "\\"));
    let explained = |result: io::Result<()>| result.map_err(|error| explain(&error));
    let kind = if line.has("j") {
        junction(&link, &target)?;
        "Junction"
    } else if line.has("h") {
        if !Path::new(&target).exists() {
            return Err(failure(1, "The system cannot find the file specified."));
        }
        // SAFETY: the texts end in a null.
        if unsafe { CreateHardLinkW(wide(&link).as_ptr(), wide(&target).as_ptr(), 0) } == 0 {
            return Err(failure(1, "The volume does not support hard links."));
        }
        "Hardlink"
    } else if line.has("d") {
        explained(symlink_dir(&target, &link))?;
        "symbolic link"
    } else {
        explained(symlink_file(&target, &link))?;
        "symbolic link"
    };
    say!("{kind} created for {link} <<===>> {target}");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_junction_says_how_long_it_is() {
        let data = junction_data(r"C:\a");
        assert_eq!(data.len(), 8 + data[4] as usize);
        // `\??\C:\a` and `C:\a`, with their nulls.
        assert_eq!(data[4] as usize, 8 + 16 + 2 + 8 + 2);
        assert_eq!(&data[8..16], [0, 0, 16, 0, 18, 0, 8, 0]);
    }
}
