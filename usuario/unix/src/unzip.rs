//! `unzip`.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

use zip::ZipArchive;
use zip::read::ZipFile;

use crate::args::{self, Known, Parsed, Takes};
use crate::pattern::Pattern;

const OPTIONS: &[Known] = &[
    ('l', "list", Takes::Nothing),
    ('t', "test", Takes::Nothing),
    ('p', "pipe", Takes::Nothing),
    ('o', "overwrite", Takes::Nothing),
    ('n', "never", Takes::Nothing),
    ('q', "quiet", Takes::Nothing),
    ('j', "junk", Takes::Nothing),
    ('d', "directory", Takes::Value),
    ('x', "exclude", Takes::Nothing),
    ('P', "password", Takes::Value),
    ('v', "verbose", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

const HELP: &str = "\
Usage: unzip [option ...] file.zip [name ...] [-x name ...] [-d folder]
  -l  list what there is           -p  write it to the output
  -t  check it                     -d  extract it to that folder
  -o  write over other files       -n  keep the files that there are
  -j  without the folders          -q  say less
  -x  except those                 -P  the password
";

pub fn main(_: &str, args: Vec<String>) -> i32 {
    match run(args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("unzip: {error}");
            9
        }
    }
}

/// The name is shown even if it is not well written.
fn name(entry: &ZipFile<File>) -> String {
    entry
        .name()
        .map_or_else(|_| "?".into(), |name| name.into_owned())
}

/// From the names with `*`, `?` and `[...]`.
fn mask(text: &str) -> Result<Pattern, String> {
    let mut all = String::from("^");
    for c in text.chars() {
        match c {
            '*' => all.push_str(".*"),
            '?' => all.push('.'),
            '[' | ']' => all.push(c),
            _ if c.is_ascii_punctuation() => all.extend(['\\', c]),
            _ => all.push(c),
        }
    }
    Pattern::extended(&(all + "$"), false)
}

fn run(args: Vec<String>) -> Result<i32, String> {
    // What comes after `-x` is not to be extracted.
    let split = args
        .iter()
        .position(|arg| arg == "-x")
        .unwrap_or(args.len());
    let (names, rest) = args.split_at(split);
    let mut excluded = vec![];
    let mut names = names.to_vec();
    let mut rest = rest.iter().skip(1);
    while let Some(arg) = rest.next() {
        if arg.starts_with('-') {
            names.push(arg.clone());
            names.extend(rest.by_ref().cloned());
        } else {
            excluded.push(mask(arg)?);
        }
    }
    let parsed = args::parse(OPTIONS, names)?;
    let Some((archive, names)) = parsed.operands.split_first().filter(|_| !parsed.has('h')) else {
        crate::say(HELP);
        return Ok(if parsed.has('h') { 0 } else { 10 });
    };
    let mut path = crate::path(archive);
    if !path.exists() && path.extension().is_none() {
        path.set_extension("zip");
    }
    let file = File::open(&path)
        .map_err(|error| format!("cannot find or open {archive}: {}", crate::reason(&error)))?;
    let mut zip = ZipArchive::new(file).map_err(|error| format!("{archive}: {error}"))?;
    let wanted = names
        .iter()
        .map(|name| mask(name))
        .collect::<Result<Vec<_>, _>>()?;
    let is_wanted = |name: &str| {
        (wanted.is_empty() || wanted.iter().any(|mask| mask.is_match(name)))
            && !excluded.iter().any(|mask| mask.is_match(name))
    };
    let is_quiet = parsed.has('q') || parsed.has('p');
    if !is_quiet {
        crate::say(&format!("Archive:  {archive}\n"));
    }
    if parsed.has('l') || parsed.has('v') {
        return list(&mut zip, is_wanted);
    }
    let (mut count, mut code) = (0, 0);
    for index in 0..zip.len() {
        let entry = match parsed.value('P') {
            Some(password) => zip.by_index_decrypt(index, password.as_bytes()),
            None => zip.by_index(index),
        };
        let mut entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("   skipping: {error}");
                code = 1;
                continue;
            }
        };
        if !is_wanted(&name(&entry)) {
            continue;
        }
        count += 1;
        if let Err(error) = extract(&mut entry, &parsed, is_quiet) {
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(1);
            }
            eprintln!("error:  {}: {}", name(&entry), crate::reason(&error));
            code = 2;
        }
    }
    if count == 0 && !names.is_empty() {
        eprintln!("caution: filename not matched:  {}", names.join(" "));
        return Ok(11);
    }
    if parsed.has('t') && code == 0 {
        crate::say(&format!(
            "No errors detected in compressed data of {archive}.\n"
        ));
    }
    Ok(code)
}

fn extract(entry: &mut ZipFile<File>, parsed: &Parsed, is_quiet: bool) -> io::Result<()> {
    let name = name(entry);
    let say = |what: &str, name: &str| {
        if !is_quiet {
            crate::say(&format!("{what:>11}: {name}\n"));
        }
    };
    if parsed.has('p') || parsed.has('t') {
        if entry.is_dir() {
            return Ok(());
        }
        if parsed.has('t') {
            io::copy(entry, &mut io::sink())?;
            say("testing", &format!("{name:<22}   OK"));
            return Ok(());
        }
        return io::copy(entry, &mut crate::output()).map(drop);
    }
    // The ones that would leave the folder are not extracted.
    let mut inner = entry
        .enclosed_name()
        .ok_or_else(|| io::Error::other("the name leaves the folder"))?;
    if parsed.has('j') {
        inner = inner.file_name().map(PathBuf::from).unwrap_or_default();
    }
    let folder = parsed.value('d').map(crate::path).unwrap_or_default();
    let path = folder.join(inner);
    let shown = path.to_string_lossy().replace('\\', "/");
    if entry.is_dir() {
        if !parsed.has('j') && !path.is_dir() {
            fs::create_dir_all(&path)?;
            say("creating", &format!("{shown}/"));
        }
        return Ok(());
    }
    if path.exists() && !parsed.has('o') {
        if parsed.has('n') {
            return Ok(());
        }
        return Err(io::Error::other(
            "it already exists: use -o to replace it or -n to keep it",
        ));
    }
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder)?;
    }
    let mut file = File::create(&path)?;
    let copied = io::copy(entry, &mut file).and_then(|_| file.flush());
    if let Err(error) = copied {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    if let Some(time) = entry.last_modified() {
        let parts = [time.year(), time.month().into(), time.day().into()];
        let clock = [
            time.hour().into(),
            time.minute().into(),
            time.second().into(),
        ];
        let seconds = crate::awk::local_seconds(parts, clock);
        if let Ok(seconds) = u64::try_from(seconds) {
            let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            file.set_modified(when)?;
        }
    }
    let is_stored = entry.compression() == zip::CompressionMethod::Stored;
    say(if is_stored { "extracting" } else { "inflating" }, &shown);
    Ok(())
}

fn list(zip: &mut ZipArchive<File>, is_wanted: impl Fn(&str) -> bool) -> Result<i32, String> {
    let mut output =
        String::from("  Length      Date    Time    Name\n---------  ---------- -----   ----\n");
    let (mut total, mut count) = (0, 0);
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|error| error.to_string())?;
        if !is_wanted(&name(&entry)) {
            continue;
        }
        let time = entry.last_modified().unwrap_or_default();
        output.push_str(&format!(
            "{:9}  {:04}-{:02}-{:02} {:02}:{:02}   {}\n",
            entry.size(),
            time.year(),
            time.month(),
            time.day(),
            time.hour(),
            time.minute(),
            name(&entry),
        ));
        total += entry.size();
        count += 1;
    }
    let plural = if count == 1 { "" } else { "s" };
    output.push_str(&format!(
        "---------                     -------\n{total:9}                     {count} file{plural}\n"
    ));
    crate::say(&output);
    Ok(0)
}
