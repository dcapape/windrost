//! `-t` and `-x`.

use crate::options::{Mode, Options, Step};
use crate::read::{Item, Kind, read};
use crate::{Failure, Result, complain, pattern, time};
use ordenes::line::Output;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{OpenOptionsExt, symlink_dir, symlink_file};
use std::path::{Path, PathBuf};

const READ_ONLY_FOLDERS: u32 = 0x0200_0000;

/// The line of `-tv`.
fn listed(item: &Item) -> String {
    let kind = match item.kind {
        Kind::File => '-',
        Kind::Folder => 'd',
        Kind::Symlink(_) => 'l',
        Kind::Hard(_) => 'h',
        Kind::Other => '?',
    };
    let mode: String = (0..9)
        .map(|bit| {
            if item.mode >> (8 - bit) & 1 != 0 {
                ['r', 'w', 'x'][bit % 3]
            } else {
                '-'
            }
        })
        .collect();
    let link = match &item.kind {
        Kind::Symlink(target) => format!(" -> {target}"),
        Kind::Hard(target) => format!(" link to {target}"),
        _ => String::new(),
    };
    let width = 13_usize.saturating_sub(item.group.chars().count());
    format!(
        "{kind}{mode}  0 {:<6} {}{:>width$} {} {}{link}",
        item.owner,
        item.group,
        item.size,
        time::listed(item.time),
        item.name
    )
}

/// Where a name of the archive goes, from the folder. `None` if nothing is left of it, and an error
/// if it would go out of the folder.
fn place(
    name: &str,
    stripped: usize,
    absolute: bool,
) -> std::result::Result<Option<PathBuf>, &'static str> {
    let is_device = |part: &str| {
        let stem = part
            .split('.')
            .next()
            .unwrap_or(part)
            .trim_end()
            .to_ascii_uppercase();
        let is_port = |name: &str| {
            let number = stem.strip_prefix(name);
            number.is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
        };
        ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || is_port("COM") || is_port("LPT")
    };
    let parts: Vec<&str> = name
        .split(['/', '\\'])
        .filter(|part| !["", "."].contains(part))
        .collect();
    if absolute && stripped == 0 {
        return Ok(Some(PathBuf::from(name.replace('/', "\\"))));
    }
    if parts.contains(&"..") && !absolute {
        return Err("Path contains '..'");
    }
    let mut path = PathBuf::new();
    for (index, part) in parts.iter().enumerate().skip(stripped) {
        // The letter of a disk is removed, as the first `/` is.
        let mut part = *part;
        if index == 0
            && let [letter, b':', ..] = part.as_bytes()
            && letter.is_ascii_alphabetic()
        {
            part = &part[2..];
        }
        let clean: String = part
            .chars()
            .map(|letter| match letter {
                ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'..='\x1f' => '_',
                _ => letter,
            })
            .collect();
        if is_device(&clean) {
            return Err("Its name is that of a device");
        }
        path.push(clean);
    }
    Ok((!path.as_os_str().is_empty()).then_some(path))
}

struct Target {
    folder: PathBuf,
    /// The same without links in between.
    real: PathBuf,
    /// The times of the folders, which change when something is written in them.
    folders: Vec<(PathBuf, i64)>,
    /// The last folder that was checked, which is usually that of the next file.
    checked: PathBuf,
}

impl Target {
    /// That the folder of a file is there, and that no link takes it out of the one asked for.
    fn prepare(&mut self, path: &Path, absolute: bool) -> io::Result<()> {
        let Some(parent) = path.parent() else {
            return Ok(());
        };
        if self.checked == parent && parent.is_dir() {
            return Ok(());
        }
        // Before creating anything, the part that is already there.
        let there = parent
            .ancestors()
            .find(|folder| folder.exists())
            .unwrap_or(parent);
        if !absolute && !fs::canonicalize(there)?.starts_with(&self.real) {
            return Err(io::Error::other(
                "Cannot extract through a link that leaves the folder",
            ));
        }
        fs::create_dir_all(parent)?;
        self.checked = parent.to_owned();
        Ok(())
    }

    /// Leaves its place free. `false` if there is something and it is to be kept.
    fn clear(&self, path: &Path, keeps_old: bool) -> io::Result<bool> {
        let Ok(there) = fs::symlink_metadata(path) else {
            return Ok(true);
        };
        if keeps_old {
            return Ok(false);
        }
        if there.is_dir() {
            // Only if it is empty.
            fs::remove_dir(path)?;
            return Ok(true);
        }
        let mut permissions = there.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
        }
        // A link to a folder is removed as a folder.
        fs::remove_file(path).or_else(|_| fs::remove_dir(path))?;
        Ok(true)
    }

    fn link(&self, path: &Path, target: &str) -> io::Result<()> {
        let written = target.replace('/', "\\");
        let reached = path.parent().unwrap_or(Path::new("")).join(&written);
        match target.ends_with('/') || reached.is_dir() {
            true => symlink_dir(written.trim_end_matches('\\'), path),
            false => symlink_file(&written, path),
        }
    }

    fn write(&mut self, item: &Item, data: &mut dyn Read, options: &Options) -> Result {
        let wrong = |text: &str| Failure(text.to_owned());
        let place = |name: &str| place(name, options.stripped, options.absolute).map_err(wrong);
        let Some(inside) = place(&item.name)? else {
            return Ok(());
        };
        let path = self.folder.join(inside);
        if matches!(item.kind, Kind::Folder) {
            self.prepare(&path.join("x"), options.absolute)?;
            self.folders.push((path, item.time));
            return Ok(());
        }
        self.prepare(&path, options.absolute)?;
        if !self.clear(&path, options.keeps_old)? {
            return Ok(());
        }
        match &item.kind {
            Kind::Symlink(target) => {
                self.checked = PathBuf::new();
                return Ok(self.link(&path, target)?);
            }
            Kind::Hard(target) => {
                let Some(inside) = place(target)? else {
                    return Err(Failure(format!(
                        "Hard-link target '{target}' does not exist."
                    )));
                };
                let source = self.folder.join(inside);
                let real = fs::canonicalize(&source)
                    .map_err(|_| Failure(format!("Hard-link target '{target}' does not exist.")))?;
                if !options.absolute && !real.starts_with(&self.real) {
                    return Err(wrong(
                        "Cannot extract through a link that leaves the folder",
                    ));
                }
                // The disk of windrost has no more than one name for each file.
                if fs::hard_link(&source, &path).is_err() {
                    fs::copy(&source, &path)?;
                }
                return Ok(());
            }
            Kind::Other => return Err(wrong("Can't create this kind of file")),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let written = io::copy(data, &mut file)?;
        if written != item.size {
            return Err(Failure("Truncated archive".into()));
        }
        if options.keeps_time
            && let Some(time) = time::system(item.time)
        {
            file.set_times(FileTimes::new().set_modified(time))?;
        }
        Ok(())
    }

    fn finish(&self) {
        // The ones inside first.
        for (folder, time) in self.folders.iter().rev() {
            let Some(time) = time::system(*time) else {
                continue;
            };
            let opened = OpenOptions::new()
                .write(true)
                .custom_flags(READ_ONLY_FOLDERS)
                .open(folder);
            if let Ok(folder) = opened {
                _ = folder.set_times(FileTimes::new().set_modified(time));
            }
        }
    }
}

pub fn run(mut options: Options) -> Result<bool> {
    let mut folder = PathBuf::new();
    let mut wanted = Vec::new();
    for step in std::mem::take(&mut options.steps) {
        match step {
            Step::Folder(path) => folder.push(path),
            Step::Name(name) => wanted.push((name, false)),
        }
    }
    let extracts = options.mode == Mode::Extract;
    let shown = if folder.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        folder
    };
    let mut target = None;
    if extracts && !options.to_output {
        let real = fs::canonicalize(&shown)
            .map_err(|_| Failure(format!("could not chdir to '{}'", shown.display())))?;
        let folder = std::path::absolute(&shown)?;
        target = Some(Target {
            folder,
            real,
            folders: Vec::new(),
            checked: PathBuf::new(),
        });
    }
    let mut output = Output::new();
    let mut is_right = true;
    let result = read(
        &options.archive,
        &options.passphrase,
        extracts,
        &mut |item, data| {
            if options.is_excluded(&item.name) {
                return Ok(());
            }
            if !wanted.is_empty() {
                let mut is_wanted = false;
                for (name, was_found) in &mut wanted {
                    if pattern::includes(name, &item.name) {
                        is_wanted = true;
                        *was_found = true;
                    }
                }
                if !is_wanted {
                    return Ok(());
                }
            }
            if !extracts {
                match options.verbose {
                    true => output.line(&listed(item)),
                    false => output.line(&item.name),
                }
                return Ok(());
            }
            if options.verbose {
                eprintln!("x {}", item.name);
            }
            let Some(target) = &mut target else {
                if matches!(item.kind, Kind::File) {
                    let mut part = vec![0; 1 << 16];
                    loop {
                        match data.read(&mut part)? {
                            0 => break,
                            length => output.bytes(&part[..length]),
                        }
                    }
                }
                return Ok(());
            };
            if let Err(Failure(problem)) = target.write(item, data, &options) {
                complain(&item.name, problem);
                is_right = false;
            }
            Ok(())
        },
    );
    drop(output);
    if let Some(target) = &target
        && options.keeps_time
    {
        target.finish();
    }
    result?;
    for (name, was_found) in wanted {
        if !was_found {
            complain(&name, "Not found in archive");
            is_right = false;
        }
    }
    Ok(is_right)
}

/// That it is there and can be read, to add to it.
pub fn end_of(path: &str) -> Result<(u64, Vec<(String, i64)>)> {
    const BLOCK: u64 = 512;
    let mut archive = tar::Archive::new(io::BufReader::new(File::open(path)?));
    let mut end = 0;
    let mut names = Vec::new();
    for entry in archive.entries()? {
        let entry = entry.map_err(|_| Failure("Cannot append to a compressed archive".into()))?;
        end = entry.raw_file_position() + entry.header().entry_size()?.next_multiple_of(BLOCK);
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        names.push((name, entry.header().mtime().unwrap_or_default() as i64));
    }
    Ok((end, names))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_each_name_goes() {
        let at = |name, stripped| place(name, stripped, false);
        assert_eq!(at("a/b", 0), Ok(Some(PathBuf::from(r"a\b"))));
        assert_eq!(at("./a/b/c", 1), Ok(Some(PathBuf::from(r"b\c"))));
        assert_eq!(at("a", 1), Ok(None));
        assert_eq!(at("/etc/x", 0), Ok(Some(PathBuf::from(r"etc\x"))));
        assert_eq!(at("C:/x", 0), Ok(Some(PathBuf::from("x"))));
        assert_eq!(at("C:x", 0), Ok(Some(PathBuf::from("x"))));
        assert_eq!(at("a/b:c?", 0), Ok(Some(PathBuf::from(r"a\b_c_"))));
        assert!(at("a/../../b", 0).is_err() && at(r"a\..\..\b", 0).is_err());
        assert!(at("a/nul.txt", 0).is_err() && at("COM1", 0).is_err() && at("COMA", 0).is_ok());
    }

    #[test]
    fn as_in_the_list_of_windows() {
        let item = Item {
            name: "a.txt".into(),
            kind: Kind::File,
            size: 5,
            mode: 0o664,
            time: 0,
            owner: "0".into(),
            group: "0".into(),
        };
        let line = listed(&item);
        assert!(
            line.starts_with("-rw-rw-r--  0 0      0           5 "),
            "{line}"
        );
        assert!(line.ends_with(" a.txt"));
    }
}
