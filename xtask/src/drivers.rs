//! `cargo xtask drivers`: prepares a catalogue of drivers to publish it, for example in the *releases* of a
//! repository of GitHub. The Device Manager looks for drivers in its `index.txt`.
//!
//! Each driver is in a folder of its own, with its `.inf` and the license that allows it to be given to
//! others. `versions.txt` says from which version of windrost each one works: `folder | 0.2.0`. Those whose license does not are only in `links.txt`, whose lines are like those of the index, with
//! the address of their maker.

use crate::components::{hash, pack};
use crate::signing::Signer;
use crate::{Result, read, root};
use comun::nt::WINDOWS_VERSION;
use inf::catalogue::{self, Entry};
use inf::{Inf, System};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const ENGLISH: u16 = 0x409;

/// All the files that it has inside.
fn files(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        match entry.file_type()?.is_dir() {
            true => all.extend(files(&entry.path())?),
            false => all.push(entry.path()),
        }
    }
    all.sort();
    Ok(all)
}

fn is_license(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_ascii_lowercase();
    ["license", "licence", "licencia", "copying", "eula"]
        .iter()
        .any(|start| name.starts_with(start))
}

/// From which version of windrost each folder works.
fn versions(folder: &Path) -> Result<BTreeMap<String, String>> {
    let text = fs::read_to_string(folder.join("versions.txt"))
        .map_err(|error| format!("versions.txt: {error}"))?;
    let mut all = BTreeMap::new();
    for line in lines(&text) {
        let (name, since) = line
            .split_once('|')
            .map(|(name, since)| (name.trim(), since.trim()))
            .filter(|(_, since)| catalogue::is_version(since))
            .ok_or_else(|| format!("versions.txt: this is not understood: {line}"))?;
        if all.insert(name.to_owned(), since.to_owned()).is_some() {
            return Err(format!("versions.txt: «{name}» is twice").into());
        }
    }
    Ok(all)
}

/// Those that say something.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let all = text.lines().map(str::trim);
    all.filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Signs the drivers whose `.inf` names a catalog that is not there. Those that come with one are of somebody
/// else.
fn sign(folder: &Path, all: &[PathBuf], signer: Option<&Signer>) -> Result<Vec<PathBuf>> {
    let mut made: Vec<PathBuf> = Vec::new();
    for path in all.iter().filter(|path| is_inf(path)) {
        let inf = Inf::read(&read(path)?, ENGLISH);
        let place = path.parent().unwrap_or(folder);
        let mut files = inf.files();
        let is_catalog = |name: &String| name.to_ascii_lowercase().ends_with(".cat");
        let catalogs: Vec<String> = files.extract_if(.., |name| is_catalog(name)).collect();
        for catalog in catalogs.iter().map(|name| place.join(name)) {
            if made.contains(&catalog) {
                return Err(format!("two .inf name {}", catalog.display()).into());
            }
            if catalog.exists() {
                continue;
            }
            let Some(signer) = signer else {
                println!("{}: without the key, it is not signed", path.display());
                continue;
            };
            let mut contents = vec![read(path)?];
            for file in &files {
                contents.push(read(&place.join(file))?);
            }
            fs::write(&catalog, signer.catalog(&contents)?)?;
            made.push(catalog);
        }
    }
    Ok(made)
}

fn is_inf(path: &Path) -> bool {
    let extension = path.extension();
    extension.is_some_and(|one| one.eq_ignore_ascii_case("inf"))
}

fn add(
    folder: &Path,
    name: &str,
    target: &Path,
    address: &str,
    since: &str,
    signer: Option<&Signer>,
) -> Result<Vec<Entry>> {
    let is_good = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    if !name.bytes().all(is_good) {
        return Err(
            format!("the folder «{name}» can only have letters, numbers, - _ and .").into(),
        );
    }
    let all = files(folder)?;
    if !all.iter().any(|path| is_license(path)) {
        return Err(format!(
            "«{name}» has no license. If it cannot be given to others, it goes in links.txt"
        )
        .into());
    }
    let package = target.join(format!("{name}.zip"));
    let made = sign(folder, &all, signer)?;
    let packed = pack(folder, &package);
    // They are only for the package: another time they are made again.
    for path in made {
        fs::remove_file(path)?;
    }
    packed?;
    let size = fs::metadata(&package)?.len();
    let hash = catalogue::read_hash(&hash(&package)?).ok_or("it is not a SHA-256")?;
    let [major, minor, build] = WINDOWS_VERSION;
    let system = System {
        major,
        minor,
        build,
    };
    let address = format!("{}/{name}.zip", address.trim_end_matches('/'));
    let mut entries = Vec::new();
    for path in all.iter().filter(|path| is_inf(path)) {
        let inf = Inf::read(&read(path)?, ENGLISH);
        entries.extend(catalogue::entries_of(
            &inf, system, size, hash, &address, since,
        ));
    }
    match entries.is_empty() {
        true => Err(format!("«{name}» is not for any device of this kind of computer").into()),
        false => Ok(entries),
    }
}

/// `address`: where the packages are going to be.
pub fn run(folder: &Path, address: &str) -> Result {
    if !address.starts_with("https://") {
        return Err("the address has to start with https://".into());
    }
    let target = root().join("target/drivers");
    fs::create_dir_all(&target)?;
    // Another time there may have been others.
    for path in files(&target)? {
        fs::remove_file(path)?;
    }
    let signer = Signer::from_environment()?;
    let mut all = Vec::new();
    let mut versions = versions(folder)?;
    let mut inside: Vec<_> = fs::read_dir(folder)?.collect::<std::io::Result<_>>()?;
    inside.sort_by_key(|entry| entry.file_name());
    for entry in inside {
        let name = entry.file_name();
        let name = name.to_str().ok_or("a name is not Unicode")?;
        // `.git` and the like.
        if entry.file_type()?.is_dir() && !name.starts_with('.') {
            let since = versions.remove(name).ok_or_else(|| {
                format!("versions.txt does not say from which windrost «{name}» works")
            })?;
            let entries = add(
                &entry.path(),
                name,
                &target,
                address,
                &since,
                signer.as_ref(),
            )?;
            println!(
                "{name}: {} devices, from windrost {since} on",
                entries.len()
            );
            all.extend(entries);
        }
    }
    if let Some(name) = versions.keys().next() {
        return Err(format!("versions.txt has «{name}», and there is no such folder").into());
    }
    let links = folder.join("links.txt");
    if links.exists() {
        let text = fs::read_to_string(links)?;
        for line in lines(&text) {
            let one = catalogue::read(&(catalogue::write(&[]) + line));
            let one = one.and_then(|mut one| one.pop());
            let one = one.filter(|one| one.address.starts_with("https://"));
            all.push(one.ok_or_else(|| format!("links.txt: this is not understood: {line}"))?);
        }
    }
    let index = catalogue::write(&all);
    // windrost leaves out the lines that are not right.
    if catalogue::read(&index).as_ref() != Some(&all) {
        return Err("a driver has no date, version or identifier that is understood".into());
    }
    fs::write(target.join("index.txt"), index)?;
    println!("{}", target.display());
    Ok(())
}
