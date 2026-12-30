//! The folders of this Windows that a test machine shares, inside the one of the tests.

use crate::Result;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub const WORK: &str = "work";
/// It is also the name with which it is shared, without the right to write in it.
pub const ONLY_READ: &str = "only-read";
/// The one that is shared with the machine already on.
pub const LATER: &str = "later";

/// Where those of a machine are.
pub fn place(tests: &Path, machine: &str) -> PathBuf {
    tests.join("shared").join(machine)
}

pub fn folder(all: &Path, name: &str) -> PathBuf {
    all.join(name)
}

/// Leaves them as the test expects them. The program is the one that is run from there.
pub fn prepare(all: &Path, program: &Path) -> Result {
    if all.exists() {
        fs::remove_dir_all(all)?;
    }
    for name in [WORK, ONLY_READ, LATER] {
        fs::create_dir_all(folder(all, name))?;
        fs::write(
            folder(all, name).join("hola.txt"),
            format!("hola desde {name}"),
        )?;
    }
    let work = folder(all, WORK);
    fs::create_dir(work.join("Una carpeta"))?;
    fs::write(
        work.join("Una carpeta").join("año 😀 €.txt"),
        "con nombre raro",
    )?;
    fs::write(work.join("grande.bin"), large())?;
    fs::copy(program, work.join("programa.exe"))?;
    Ok(())
}

/// Several times what goes in each request.
pub fn large() -> Vec<u8> {
    (0..5_000_000_u32).map(|at| (at % 251) as u8).collect()
}

/// The name of a file and what it has, separated by `=`.
fn split(text: &str) -> Result<(&str, &str)> {
    Ok(text.split_once('=').ok_or("the text is missing")?)
}

pub fn write(all: &Path, what: &str) -> Result {
    let (name, text) = split(what)?;
    Ok(fs::write(folder(all, WORK).join(name), text)?)
}

/// Waits for a file that the machine writes.
pub fn wait_for(all: &Path, what: &str) -> Result {
    let (name, text) = split(what)?;
    let start = Instant::now();
    while fs::read_to_string(folder(all, WORK).join(name))
        .ok()
        .as_deref()
        != Some(text)
    {
        if start.elapsed() > Duration::from_secs(10) {
            return Err(format!("{name} does not have what the machine has written").into());
        }
        sleep(Duration::from_millis(100));
    }
    Ok(())
}
