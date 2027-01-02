//! The images the test machines boot from. They only differ in what windrost is told to do, so there is
//! one for each machine that is on, and the next test changes those lines instead of writing it all.

use crate::{Build, Result, image, limine_config};
use std::fs::{self, File, TryLockError};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What `limine.conf` takes up in them, so that what is behind does not move.
const CONFIG_SIZE: usize = 16 << 10;

/// One of them, which nobody else uses in the meantime, not even another `cargo xtask test`.
pub struct Image {
    pub path: PathBuf,
    /// Locked while it is in use. It says what is in the image.
    label: File,
}

impl Image {
    /// The first one that is free.
    pub fn take(folder: &Path) -> Result<Self> {
        for number in 0.. {
            let path = folder.join(format!("machine-{number}.iso"));
            let label = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("label"))?;
            match label.try_lock() {
                Ok(()) => return Ok(Self { path, label }),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        unreachable!("there is always another number")
    }

    /// Leaves in it what has been built, with that command line.
    pub fn prepare(&mut self, build: &Build, command_line: &str) -> Result {
        let contents = contents(build);
        let mut label = String::new();
        self.label.rewind()?;
        self.label.read_to_string(&mut label)?;
        if let Some((config, packs)) = known(&label, &contents)
            && self.path.exists()
        {
            let mut file = File::options().write(true).open(&self.path)?;
            file.seek(SeekFrom::Start(config))?;
            return Ok(file.write_all(&padded(command_line, packs)?)?);
        }
        // If it stops halfway, nobody must take it for a good one.
        self.label.set_len(0)?;
        let image = image(build, false, |packs| padded(command_line, packs))?;
        fs::write(&self.path, image.bytes)
            .map_err(|e| format!("could not write {}: {e}", self.path.display()))?;
        self.label.rewind()?;
        let label = format!("{contents} {} {}", image.config, image.packs);
        self.label.write_all(label.as_bytes())?;
        Ok(())
    }
}

/// Where `limine.conf` is and how many packs of files there are, if the image has those contents.
fn known(label: &str, contents: &str) -> Option<(u64, usize)> {
    let (config, packs) = label.strip_prefix(contents)?.trim_start().split_once(' ')?;
    Some((config.parse().ok()?, packs.parse().ok()?))
}

/// `limine.conf`, always with the same size.
fn padded(command_line: &str, packs: usize) -> Result<Vec<u8>> {
    let mut config = limine_config(command_line, packs)?;
    if config.len() > CONFIG_SIZE {
        return Err("limine.conf does not fit in the images of the tests".into());
    }
    // Empty lines say nothing.
    config.resize(CONFIG_SIZE, b'\n');
    Ok(config)
}

/// Tells apart what is built for each test. Only within one `cargo xtask test`: there, two files with
/// the same place and size are the same one.
fn contents(build: &Build) -> String {
    static RUN: OnceLock<u64> = OnceLock::new();
    let run = RUN.get_or_init(|| RandomState::new().hash_one(std::process::id()));
    let mut hasher = std::hash::DefaultHasher::new();
    build.kernel.len().hash(&mut hasher);
    for file in &build.files {
        (&file.destination, file.data.len()).hash(&mut hasher);
    }
    format!("{run:016x}-{:016x}", hasher.finish())
}
