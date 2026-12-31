//! `smss.exe`: the first program that is started. As in Windows, it reads in the registry which page
//! file there has to be and asks the kernel for it: that is why what is chosen is applied on
//! restarting. The rest of what the Windows one does is done here by the kernel.

use ordenes::registry::{MULTI_SZ, Path, READ, multi_texts};
use std::fs;

const PLACE: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
const VALUE: &str = "PagingFiles";
/// What there is before anyone chooses: the system decides where and how large.
const AUTOMATIC: &str = r"?:\pagefile.sys";
/// The only drive where it can be.
const DRIVE: &str = "C:";

#[repr(C)]
struct Text {
    length: u16,
    room: u16,
    units: *const u16,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreatePagingFile(
        path: *const Text,
        smallest: *const i64,
        largest: *const i64,
        priority: u32,
    ) -> u32;
}

/// Its path and its two sizes in megabytes. With two zeros, the system chooses them.
#[derive(Debug, PartialEq)]
struct Wanted {
    path: String,
    smallest: i64,
    largest: i64,
}

/// One of the texts of the value: a path and, perhaps, two sizes.
fn parse(text: &str) -> Option<Wanted> {
    let mut path = text.trim();
    let mut sizes = [0; 2];
    if let Some((rest, largest)) = path.rsplit_once(' ')
        && let Some((rest, smallest)) = rest.trim_end().rsplit_once(' ')
        && let (Ok(smallest), Ok(largest)) = (smallest.parse(), largest.parse())
    {
        (path, sizes) = (rest.trim_end(), [smallest, largest]);
    }
    let path = path.trim_matches('"').replace("?:", DRIVE);
    let drive = path.get(..2)?;
    drive.eq_ignore_ascii_case(DRIVE).then_some(Wanted {
        path,
        smallest: sizes[0],
        largest: sizes[1],
    })
}

fn chosen() -> Option<Wanted> {
    let key = Path::parse(PLACE)?.open(READ);
    let value = key.and_then(|key| key.value(VALUE)).ok();
    match value.filter(|value| value.kind == MULTI_SZ) {
        Some(value) => multi_texts(&value.data).iter().find_map(|one| parse(one)),
        None => parse(AUTOMATIC),
    }
}

fn create(wanted: &Wanted) -> u32 {
    const MEGABYTE: i64 = 1 << 20;
    let path: Vec<u16> = format!(r"\??\{}", wanted.path).encode_utf16().collect();
    let size = size_of_val(&*path) as u16;
    let text = Text {
        length: size,
        room: size,
        units: path.as_ptr(),
    };
    let sizes = [wanted.smallest, wanted.largest].map(|size| size.saturating_mul(MEGABYTE));
    // SAFETY: everything lasts for the whole call.
    unsafe { NtCreatePagingFile(&text, &sizes[0], &sizes[1], 0) }
}

fn main() {
    let Some(wanted) = chosen() else {
        // It would take up room for nothing. If it is in use, it cannot be deleted.
        _ = fs::remove_file(r"C:\pagefile.sys");
        return;
    };
    let status = create(&wanted);
    // A size that makes no sense, or that no longer fits, does not leave the system without it.
    if status != 0 && (wanted.smallest, wanted.largest) != (0, 0) {
        create(&Wanted {
            smallest: 0,
            largest: 0,
            ..wanted
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(path: &str, smallest: i64, largest: i64) -> Option<Wanted> {
        let path = path.into();
        Some(Wanted {
            path,
            smallest,
            largest,
        })
    }

    #[test]
    fn what_windows_writes() {
        assert_eq!(parse(AUTOMATIC), wanted(r"C:\pagefile.sys", 0, 0));
        let sizes = parse(r"c:\pagefile.sys 512 2048");
        assert_eq!(sizes, wanted(r"c:\pagefile.sys", 512, 2048));
        assert_eq!(parse(r"C:\a b.sys 0 0"), wanted(r"C:\a b.sys", 0, 0));
        assert_eq!(parse(r"D:\pagefile.sys 16 16"), None);
        assert_eq!(parse(""), None);
    }
}
