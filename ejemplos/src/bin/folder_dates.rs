//! The date of a folder changes when a file in it comes, goes or changes its name, and not when only
//! what the file has inside does. It is what tells programs that a list that they keep is old. It is
//! tested in the temporary folder or in the one it is given.

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, SystemTime};

/// Without it, a folder is not opened.
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_WRITE_ATTRIBUTES: u32 = 0x100;

fn open(folder: &Path) -> Result<File> {
    OpenOptions::new()
        .access_mode(GENERIC_READ | FILE_WRITE_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)
}

/// Any day of the past.
fn old() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

/// Makes the folders look old, does something and says in which ones it has been noticed.
fn changes(folders: &[&Path], action: impl FnOnce() -> Result<()>) -> Result<Vec<bool>> {
    for folder in folders {
        open(folder)?.set_times(FileTimes::new().set_modified(old()))?;
    }
    action()?;
    let is_new = |folder: &&Path| Ok(fs::metadata(folder)?.modified()? != old());
    folders.iter().map(is_new).collect()
}

/// Whether two files created one right after the other give the folder two dates. Halfway through a
/// step of the clock of FAT32, so that the step does not change in between.
fn are_told_apart(folder: &Path) -> Result<bool> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let now = now.unwrap_or_default().as_millis() as u64 % 2000;
    sleep(Duration::from_millis(2000 - now + 500));
    let create = |name: &str| {
        File::create_new(folder.join(name))?;
        fs::metadata(folder)?.modified()
    };
    let (first, second) = (create("primero")?, create("segundo")?);
    fs::remove_file(folder.join("primero"))?;
    fs::remove_file(folder.join("segundo"))?;
    Ok(first != second)
}

fn test(place: &Path) -> Result<()> {
    let (one, two) = (place.join("uno"), place.join("dos"));
    let both = [one.as_path(), two.as_path()];
    let (file, other) = (one.join("a.txt"), one.join("un nombre más largo.txt"));
    fs::create_dir(&one)?;
    fs::create_dir(&two)?;
    let show = |what: &str, changed: Vec<bool>| println!("{what}: {changed:?}");

    show("crear", changes(&both, || File::create(&file).map(drop))?);
    let write = || {
        OpenOptions::new()
            .append(true)
            .open(&file)?
            .write_all(b"algo")
    };
    show("escribir", changes(&both, write)?);
    show("vaciar", changes(&both, || File::create(&file).map(drop))?);
    show("leer", changes(&both, || fs::read(&file).map(drop))?);
    let rename = || fs::rename(&file, &other);
    show("cambiar el nombre", changes(&both, rename)?);
    let elsewhere = two.join("a.txt");
    show("mover", changes(&both, || fs::rename(&other, &elsewhere))?);
    show("borrar", changes(&both, || fs::remove_file(&elsewhere))?);
    let inside = one.join("dentro");
    show(
        "crear una carpeta",
        changes(&both, || fs::create_dir(&inside))?,
    );
    let below = || File::create(inside.join("b.txt")).map(drop);
    show("más abajo", changes(&[&one, &inside], below)?);

    // Someone else has it open, as with the current folder.
    let opened = open(&one)?;
    show(
        "abierta, crear",
        changes(&both, || File::create(&file).map(drop))?,
    );
    let seen = opened.metadata()?.modified()? == fs::metadata(&one)?.modified()?;
    println!("abierta, se ve lo mismo: {seen}");
    // Changing the date of creation leaves the other one alone.
    let created = std::os::windows::fs::FileTimesExt::set_created(FileTimes::new(), old());
    opened.set_times(created)?;
    drop(opened);
    println!(
        "abierta, no vuelve atrás: {}",
        fs::metadata(&one)?.modified()? != old()
    );

    println!("seguidos, se distinguen: {}", are_told_apart(&two)?);
    Ok(())
}

fn main() {
    let place = std::env::args_os().nth(1).map(PathBuf::from);
    let place = place.unwrap_or_else(std::env::temp_dir);
    let place = place.join("fechas de carpetas");
    _ = fs::remove_dir_all(&place);
    let result = fs::create_dir(&place).and_then(|()| test(&place));
    let cleaned = fs::remove_dir_all(&place);
    match result.and(cleaned) {
        Ok(()) => println!("fechas de carpetas: bien"),
        Err(error) => println!("fechas de carpetas: {error}"),
    }
}
