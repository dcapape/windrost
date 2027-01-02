//! The lists that windrost takes from a Windows: its time zones, countries, keyboards and languages.
//!
//! On Windows they come from this one. Other systems do not have them, and they are not stored in the
//! repository: there, `cargo xtask regional <image.iso>` takes them from an image of windrost that was
//! built on Windows, and keeps them in `third_party/regional`.

#[cfg(windows)]
use crate::{Installed, Result};

const FILES: [&str; 4] = [
    comun::zone::FILE,
    comun::nation::FILE,
    comun::keyboard::FILE,
    comun::language::FILE,
];

/// In the order of `FILES`.
#[cfg(windows)]
pub fn files() -> Result<[Installed; 4]> {
    use crate::{keyboards, languages, nations, zones};
    let letters = crate::drawn_letters()?;
    let [zone, nation, keyboard, language] = FILES.map(String::from);
    let file = |destination, data| Installed { destination, data };
    Ok([
        file(zone, zones::list()?.into_bytes()),
        file(nation, nations::list()?.into_bytes()),
        file(keyboard, keyboards::list(&letters)?),
        file(language, languages::list(&letters)?.into_bytes()),
    ])
}

#[cfg(windows)]
pub fn take_from(_: &std::path::Path) -> Result {
    Err("not needed: on Windows, they come from this one".into())
}

#[cfg(not(windows))]
pub use elsewhere::{files, take_from};

#[cfg(not(windows))]
mod elsewhere {
    use super::FILES;
    use crate::{Installed, Result, read, root};
    use std::fs::{self, File};
    use std::io::{Read, Seek, SeekFrom};
    use std::path::{Path, PathBuf};

    const SECTOR: u64 = 2048;
    const PAGE: usize = 4096;

    fn kept(file: &str) -> PathBuf {
        let name = file.rsplit('\\').next().unwrap_or(file);
        root().join("third_party/regional").join(name)
    }

    pub fn files() -> Result<[Installed; 4]> {
        if FILES.iter().any(|file| !kept(file).exists()) {
            return Err(
                "the time zones, countries, keyboards and languages are missing. They come \
                        from a Windows: take them from an image that was built there, such as that \
                        of a release, with «cargo xtask regional <windrost.iso>»"
                    .into(),
            );
        }
        let mut data = Vec::new();
        for file in FILES {
            data.push(read(&kept(file))?);
        }
        let mut data = data.into_iter();
        Ok(FILES.map(|file| Installed {
            destination: file.into(),
            data: data.next().unwrap_or_default(),
        }))
    }

    fn read_at(image: &mut File, at: u64, size: usize) -> Result<Vec<u8>> {
        let mut data = vec![0; size];
        image.seek(SeekFrom::Start(at))?;
        image.read_exact(&mut data)?;
        Ok(data)
    }

    /// What a folder of the image has: the name, the place and the size of each one. `iso.rs` gives
    /// them a single sector.
    fn folder(image: &mut File, at: u64) -> Result<Vec<(String, u64, usize)>> {
        let data = read_at(image, at, SECTOR as usize)?;
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|byte| data[at + byte]));
        let (mut found, mut at) = (Vec::new(), 0);
        while let Some(&size @ 34..) = data.get(at) {
            let (end, letters) = (at + size as usize, data[at + 32] as usize);
            if end > data.len() || 33 + letters > size as usize {
                return Err("it is not an image of windrost".into());
            }
            let name = String::from_utf8_lossy(&data[at + 33..][..letters]).into_owned();
            let place = u64::from(number(at + 2)) * SECTOR;
            found.push((name, place, number(at + 10) as usize));
            at = end;
        }
        Ok(found)
    }

    /// Takes them from an image, whose packs of files are described in `packs`.
    pub fn take_from(path: &Path) -> Result {
        const ROOT: u64 = 16 * SECTOR + 156;
        let mut image = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = read_at(&mut image, ROOT + 2, 4)?;
        let mut place =
            u64::from(u32::from_le_bytes([root[0], root[1], root[2], root[3]])) * SECTOR;
        for wanted in ["BOOT", "ARCHIVOS"] {
            let all = folder(&mut image, place)?;
            let next = all.iter().find(|(name, ..)| name == wanted);
            place = next.ok_or("it is not an image of windrost")?.1;
        }
        let mut missing = FILES.to_vec();
        for (name, start, size) in folder(&mut image, place)? {
            // Itself and the one that it is in.
            if name == "\0" || name == "\u{1}" {
                continue;
            }
            let pack = read_at(&mut image, start, size)?;
            let end = pack.iter().position(|&byte| byte == 0);
            let end = end.ok_or("the image has a pack without an end")?;
            let mut at = end + 1;
            for line in std::str::from_utf8(&pack[..end])?.lines() {
                let (size, file) = line.split_once(' ').ok_or("a file has no size")?;
                let size: usize = size.parse()?;
                at = at.next_multiple_of(PAGE);
                if let Some(found) = missing.iter().position(|&wanted| wanted == file) {
                    let data = pack.get(at..at + size).ok_or("the image is cut")?;
                    let target = kept(missing.remove(found));
                    fs::create_dir_all(target.parent().ok_or("no folder")?)?;
                    fs::write(&target, data)?;
                    println!("{}: {size} bytes", target.display());
                }
                at += size;
            }
        }
        match missing[..] {
            [] => Ok(()),
            _ => Err(format!("the image does not have {}", missing.join(", ")).into()),
        }
    }
}
