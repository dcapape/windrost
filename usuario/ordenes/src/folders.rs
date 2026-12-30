//! `dir`, `md` and `rd`.

use crate::words::{self, HIDDEN, SYSTEM, Words, matches, split};
use crate::{Result, ask, failure, say};
use std::ffi::c_void;
use std::fs::{self, Metadata};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

const READ_ONLY: u32 = 1;
const FOLDER: u32 = 0x10;
const ARCHIVE: u32 = 0x20;
const LINK: u32 = 0x400;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        file: *mut c_void,
        kind: u32,
        data: *mut c_void,
        size: u32,
    ) -> i32;
    fn FileTimeToLocalFileTime(time: *const u64, local: *mut u64) -> i32;
    fn FileTimeToSystemTime(time: *const u64, parts: *mut [u16; 8]) -> i32;
    fn GetDiskFreeSpaceExW(
        folder: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        name_size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: *mut u16,
        system_size: u32,
    ) -> i32;
}

/// With dots every three digits.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

/// Local date and time.
pub fn date(time: u64) -> String {
    let mut local = 0;
    let mut parts = [0; 8];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    let [year, month, _, day, hour, minute, ..] = parts;
    format!("{day:02}/{month:02}/{year:04}  {hour:02}:{minute:02}")
}

fn free_space(folder: &str) -> u64 {
    let folder: Vec<u16> = folder.encode_utf16().chain([0]).collect();
    let mut available = 0;
    // SAFETY: the pointers are valid during the call, and the ones of no interest, null.
    unsafe {
        GetDiskFreeSpaceExW(
            folder.as_ptr(),
            &mut available,
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    available
}

/// The name of the disk of a path, which may be empty, and its number.
pub fn volume(folder: &str) -> Option<(String, String)> {
    // Network ones (`\\\\equipo`) have no letter.
    let (drive, _) = folder.split_once(':')?;
    let root: Vec<u16> = format!("{drive}:\\\0").encode_utf16().collect();
    let (mut name, mut serial) = ([0; 261], 0);
    // SAFETY: the pointers are valid during the call, and the ones of no interest, null.
    let done = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            &mut serial,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            0,
        )
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(0);
    let (high, low) = (serial >> 16, serial & 0xFFFF);
    let name = String::from_utf16_lossy(&name[..end]);
    (done != 0).then(|| (name, format!("{high:04X}-{low:04X}")))
}

/// The first two lines of `dir`.
pub fn show_volume(folder: &str) {
    let Some((name, number)) = volume(folder) else {
        return;
    };
    let drive = folder.split(':').next().unwrap_or_default();
    match name.is_empty() {
        true => say!(" El volumen de la unidad {drive} no tiene etiqueta."),
        false => say!(" El volumen de la unidad {drive} es {name}"),
    }
    say!(" El número de serie del volumen es: {number}");
}

struct Entry {
    name: String,
    data: Metadata,
}

/// Whether a link is a junction, and where it leads.
fn link(path: &str) -> Option<(bool, String)> {
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const BACKUP: u32 = 0x0200_0000;
    const ATTRIBUTE_TAG: u32 = 9;
    const MOUNT_POINT: u32 = 0xA000_0003;
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(OPEN_REPARSE_POINT | BACKUP)
        .open(path)
        .ok()?;
    let mut data = [0_u32; 2];
    // SAFETY: the handle is open, and it gives two numbers: the attributes and the tag.
    let done = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            ATTRIBUTE_TAG,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
        )
    };
    let target = fs::read_link(path).ok()?;
    let target = target.to_string_lossy();
    let target = target.strip_prefix(r"\\?\").unwrap_or(&target).to_owned();
    (done != 0).then_some((data[1] == MOUNT_POINT, target))
}

impl Entry {
    fn is_folder(&self) -> bool {
        self.data.file_attributes() & FOLDER != 0
    }

    fn extension(&self) -> String {
        let extension = Path::new(&self.name).extension().unwrap_or_default();
        extension.to_string_lossy().to_lowercase()
    }
}

/// The letters of `/a:hs-d` or `/o:-n`, each with its minus sign or without it.
fn letters(text: &str) -> Vec<(char, bool)> {
    let mut negative = false;
    let mut letters = Vec::new();
    for letter in text.trim_start_matches(':').chars() {
        if letter != '-' {
            letters.push((letter, negative));
        }
        negative = letter == '-';
    }
    letters
}

fn is_option(option: &str) -> bool {
    let only = |text: &str, allowed: &str| {
        let text = text.strip_prefix(':').unwrap_or(text);
        text.chars().all(|c| c == '-' || allowed.contains(c))
    };
    let simple = [
        "b", "s", "w", "d", "l", "p", "n", "q", "r", "x", "4", "c", "-c",
    ];
    simple.contains(&option)
        || option
            .strip_prefix('a')
            .is_some_and(|rest| only(rest, "dhsral"))
        || option
            .strip_prefix('o')
            .is_some_and(|rest| only(rest, "nesdg"))
}

struct Listing {
    words: Words,
    /// Which attributes they must have (`false`) or not have (`true`).
    attributes: Vec<(u32, bool)>,
    order: Vec<(char, bool)>,
    files: u64,
    bytes: u64,
    folders: u64,
    /// Whether no folder has been shown yet.
    first: bool,
}

impl Listing {
    fn entries(&self, folder: &str, patterns: &[&str]) -> Vec<Entry> {
        let mut entries: Vec<Entry> = words::children(folder)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let data = entry.metadata().ok()?;
                Some(Entry { name, data })
            })
            .filter(|entry| {
                let own = entry.data.file_attributes();
                let fits = |&(attribute, not): &(u32, bool)| (own & attribute != 0) != not;
                patterns.iter().any(|pattern| matches(pattern, &entry.name))
                    && self.attributes.iter().all(fits)
            })
            .collect();
        // The first letter takes precedence.
        for &(letter, reverse) in self.order.iter().rev() {
            entries.sort_by(|one, other| {
                let order = match letter {
                    'n' => one.name.to_lowercase().cmp(&other.name.to_lowercase()),
                    'e' => one.extension().cmp(&other.extension()),
                    's' => one.data.len().cmp(&other.data.len()),
                    'd' => one
                        .data
                        .last_write_time()
                        .cmp(&other.data.last_write_time()),
                    _ => other.is_folder().cmp(&one.is_folder()),
                };
                if reverse { order.reverse() } else { order }
            });
        }
        entries
    }

    fn show(&mut self, folder: &str, patterns: &[&str]) {
        let bare = self.words.has("b");
        let deep = self.words.has("s");
        let mut place = words::full(folder);
        // The root (`C:\`) does have the backslash.
        if place.len() > 3 && place.ends_with('\\') {
            place.pop();
        }
        let entries = self.entries(folder, patterns);
        let (mut files, mut bytes, mut folders) = (0, 0, 0);
        // The first part appears even if there is nothing, to show where the search was made.
        if !bare && (!entries.is_empty() || self.first) {
            say!("");
            say!(" Directorio de {place}");
            say!("");
        }
        self.first = false;
        let mut line = String::new();
        for (index, Entry { name, data }) in entries.iter().enumerate() {
            let is_folder = data.file_attributes() & FOLDER != 0;
            match is_folder {
                true => folders += 1,
                false => (files, bytes) = (files + 1, bytes + data.len()),
            }
            let name = match self.words.has("l") {
                true => name.to_lowercase(),
                false => name.clone(),
            };
            if bare {
                match deep {
                    true => say!("{}\\{name}", place.trim_end_matches('\\')),
                    false => say!("{name}"),
                }
            } else if self.words.has("w") {
                let shown = if is_folder { format!("[{name}]") } else { name };
                line += &format!("{shown:<19} ");
                if index % 4 == 3 || index + 1 == entries.len() {
                    say!("{}", line.trim_end());
                    line.clear();
                }
            } else {
                let path = format!("{}\\{name}", place.trim_end_matches('\\'));
                let link = match data.file_attributes() & LINK {
                    0 => None,
                    _ => link(&path),
                };
                let (size, target) = match link {
                    Some((is_junction, target)) => {
                        let kind = match (is_folder, is_junction) {
                            (_, true) => "<JUNCTION>",
                            (true, false) => "<SYMLINKD>",
                            (false, false) => "<SYMLINK>",
                        };
                        (format!("    {kind:<14}"), format!(" [{target}]"))
                    }
                    None if is_folder => ("    <DIR>         ".into(), String::new()),
                    None => (format!("{:>18}", grouped(data.len())), String::new()),
                };
                say!("{}{size} {name}{target}", date(data.last_write_time()));
            }
        }
        if !bare && !entries.is_empty() {
            say!("{files:>16} archivos {:>14} bytes", grouped(bytes));
        }
        self.files += files;
        self.bytes += bytes;
        self.folders += folders;
        if deep {
            for entry in words::children(folder).unwrap_or_default() {
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    self.show(&format!("{folder}{name}\\"), patterns);
                }
            }
        }
    }
}

pub fn list(arguments: &[String]) -> Result {
    let mut words = Words::parse(arguments, is_option)?;
    let last = |letter| {
        let mut options = words.options.iter();
        options.rfind(|option: &&String| option.starts_with(letter))
    };
    let attributes = match last('a') {
        // Hidden and system ones only appear if requested.
        None => vec![(HIDDEN, true), (SYSTEM, true)],
        Some(option) => letters(&option[1..])
            .into_iter()
            .map(|(letter, not)| {
                let attribute = match letter {
                    'd' => FOLDER,
                    'h' => HIDDEN,
                    's' => SYSTEM,
                    'r' => READ_ONLY,
                    'l' => LINK,
                    _ => ARCHIVE,
                };
                (attribute, not)
            })
            .collect(),
    };
    let order = match last('o') {
        Some(option) if option.len() > 1 => letters(&option[1..]),
        // Folders first.
        Some(_) => vec![('g', false), ('n', false)],
        None => vec![],
    };
    let mut paths = std::mem::take(&mut words.paths);
    if paths.is_empty() {
        paths.push(String::new());
    }
    let mut listing = Listing {
        words,
        attributes,
        order,
        files: 0,
        bytes: 0,
        folders: 0,
        first: true,
    };
    // Those of the same folder go together: the interpreter replaces `*.txt` with all their names.
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for path in &paths {
        let (folder, pattern) = match path.is_empty() || Path::new(path).is_dir() {
            // `C:` is the current folder of that drive, and has no backslash.
            true if path.is_empty() || path.ends_with(['\\', ':']) => (path.clone(), "*"),
            true => (format!("{path}\\"), "*"),
            false => {
                let (folder, pattern) = split(path);
                (folder.to_owned(), pattern)
            }
        };
        match groups.last_mut() {
            Some((last, patterns)) if *last == folder && pattern != "*" => patterns.push(pattern),
            _ => groups.push((folder, vec![pattern])),
        }
    }
    let mut place = String::new();
    for (folder, patterns) in groups {
        if listing.first && !listing.words.has("b") {
            show_volume(&words::full(&folder));
        }
        listing.show(&folder, &patterns);
        place = folder;
    }
    // An empty folder does exist.
    let asked = |path: &String| path.is_empty() || Path::new(path).is_dir();
    if listing.files + listing.folders == 0 && (listing.words.has("b") || !paths.iter().any(asked))
    {
        return Err("No se encuentra el archivo.".into());
    }
    if !listing.words.has("b") {
        if listing.words.has("s") {
            let bytes = grouped(listing.bytes);
            say!("");
            say!("     Total de archivos en la lista:");
            say!("{:>16} archivos {bytes:>14} bytes", listing.files);
        }
        let free = grouped(free_space(&words::full(&place)));
        say!("{:>16} dirs  {free:>14} bytes libres", listing.folders);
    }
    Ok(())
}

pub fn create(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |_| false)?;
    if words.paths.is_empty() {
        return Err("La sintaxis del comando no es correcta.".into());
    }
    let mut failed = false;
    for path in &words.paths {
        if Path::new(path).exists() {
            eprintln!("Ya existe el subdirectorio o el archivo {path}.");
            failed = true;
        } else if let Err(error) = fs::create_dir_all(path) {
            eprintln!("{path}: {error}");
            failed = true;
        }
    }
    match failed {
        true => Err(failure(1, "")),
        false => Ok(()),
    }
}

pub fn remove(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |option| ["s", "q"].contains(&option))?;
    if words.paths.is_empty() {
        return Err("La sintaxis del comando no es correcta.".into());
    }
    let mut code = 0;
    for path in &words.paths {
        let deep = words.has("s");
        if deep
            && !words.has("q")
            && Path::new(path).is_dir()
            && ask(&format!("{path}, ¿está seguro (S/N)?")) != 'S'
        {
            continue;
        }
        let done = match deep {
            true => fs::remove_dir_all(path),
            false => fs::remove_dir(path),
        };
        if let Err(error) = done {
            eprintln!("{path}: {error}");
            code = error.raw_os_error().unwrap_or(1) as u8;
        }
    }
    match code {
        0 => Ok(()),
        code => Err(failure(code, "")),
    }
}
