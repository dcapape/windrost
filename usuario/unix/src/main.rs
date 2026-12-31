//! The Unix programs that windrost lacked, all in one: the name with which it is called says which one
//! it is, or its first argument.

mod args;
mod awk;
mod column;
mod compress;
mod console;
mod convert;
mod cygpath;
mod envsubst;
mod getopt;
mod kind;
mod less;
mod patch;
mod pattern;
mod processes;
mod unzip;
mod which;
mod xxd;

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// What a program is called with, and the code it ends with.
type Program = fn(&str, Vec<String>) -> i32;

/// `gestor` and `xtask` have the same list to make a launcher for each one.
const PROGRAMS: &[(&str, Program)] = &[
    ("awk", |_, args| awk::main(args)),
    ("gawk", |_, args| awk::main(args)),
    ("bunzip2", compress::main),
    ("bzcat", compress::main),
    ("bzip2", compress::main),
    ("column", column::main),
    ("cygpath", cygpath::main),
    ("dos2unix", convert::lines),
    ("envsubst", envsubst::main),
    ("file", kind::main),
    ("getopt", getopt::main),
    ("gunzip", compress::main),
    ("gzip", compress::main),
    ("iconv", convert::iconv),
    ("less", less::main),
    ("patch", patch::main),
    ("ps", processes::main),
    ("tput", console::tput),
    ("unix2dos", convert::lines),
    ("unxz", compress::main),
    ("unzip", unzip::main),
    ("which", which::main),
    ("xxd", xxd::main),
    ("xz", compress::main),
    ("xzcat", compress::main),
    ("zcat", compress::main),
];

/// What a path of the programs of Unix is here.
pub fn path(name: &str) -> PathBuf {
    if cfg!(windows) {
        cygpath::from_unix(name)
    } else {
        name.into()
    }
}

/// The output for bytes. A console only takes text.
pub fn output() -> Box<dyn Write> {
    Box::new(console::Output::default())
}

/// Writes a text and, if nobody reads it, ends without saying anything.
pub fn say(text: &str) {
    let mut output = output();
    if output
        .write_all(text.as_bytes())
        .and_then(|()| output.flush())
        .is_err()
    {
        std::process::exit(1);
    }
}

/// What went wrong, without the number of the system.
pub fn reason(error: &io::Error) -> String {
    let text = error.to_string();
    match text.split_once(" (os error") {
        Some((text, _)) => text.trim_end_matches(['.', '\r', '\n']).into(),
        None => text,
    }
}

/// The whole file, or the input with `-`.
pub fn read(name: &str) -> io::Result<Vec<u8>> {
    let mut all = vec![];
    match name {
        "-" => io::stdin().lock().read_to_end(&mut all)?,
        _ => File::open(path(name))?.read_to_end(&mut all)?,
    };
    Ok(all)
}

/// Changes a file by another one, without leaving half of it if something fails.
pub fn replace(file: &Path, contents: &[u8]) -> io::Result<()> {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let new = file.with_file_name(name);
    let result = std::fs::write(&new, contents).and_then(|()| {
        if let Ok(old) = std::fs::metadata(file) {
            std::fs::set_permissions(&new, old.permissions())?;
        }
        std::fs::rename(&new, file)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result
}

fn main() {
    let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    let own = args.next().unwrap_or_default();
    let own = Path::new(&own)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let find = |name: &str| PROGRAMS.iter().find(|(known, _)| *known == name);
    let program = find(&own).or_else(|| find(&args.next()?));
    let Some((name, run)) = program else {
        let names: Vec<_> = PROGRAMS.iter().map(|(name, _)| *name).collect();
        eprintln!(
            "Usage: unix program [argument ...]\nPrograms: {}",
            names.join(" ")
        );
        std::process::exit(2);
    };
    std::process::exit(run(name, args.collect()));
}
