//! `tar.exe`: makes, lists and extracts archives, with the options of the one of Windows, which is
//! that of BSD. Like it, it also understands `.zip` and `.7z`.
//!
//! The formats are of the `tar` and `zip` libraries, and the compressions, of `flate2` and
//! `compcol`. Those of 7z are in `sevenzip`. This is what is around them.

mod create;
mod extract;
mod options;
mod passphrase;
mod pattern;
mod read;
mod time;

use options::{Mode, Options};
use std::io;
use std::process::ExitCode;

/// What is wrong. With no text, it has already been said.
pub struct Failure(pub String);

pub type Result<T = ()> = std::result::Result<T, Failure>;

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self(ordenes::line::explain(&error))
    }
}

impl From<zip::result::ZipError> for Failure {
    fn from(error: zip::result::ZipError) -> Self {
        match error {
            zip::result::ZipError::InvalidPassword => Self("Incorrect passphrase".into()),
            _ => Self(error.to_string()),
        }
    }
}

impl From<sevenzip::Error> for Failure {
    fn from(error: sevenzip::Error) -> Self {
        Self(seven_problem(error).into())
    }
}

pub fn seven_problem(error: sevenzip::Error) -> &'static str {
    use sevenzip::Error::*;
    match error {
        NotSevenZip => "Not a 7-Zip archive",
        Damaged => "Damaged 7-Zip archive",
        Cut => "Truncated 7-Zip archive",
        Unsupported => "7-Zip archive with an unsupported compression or encryption",
        NeedsPassword => "Passphrase required for this archive",
        WrongPassword => "Incorrect passphrase, or damaged data",
        Checksum => "7-Zip bad CRC",
        NoMemory => "Out of memory",
    }
}

/// Says that something of one file went wrong, and goes on.
pub fn complain(name: &str, problem: impl std::fmt::Display) {
    eprintln!("tar: {name}: {problem}");
}

const USAGE: &str = "\
Usage:
  List:    tar -tf <archive-filename>
  Extract: tar -xf <archive-filename>
  Create:  tar -cf <archive-filename> [filenames...]
  Help:    tar --help";

const HELP: &str = "\
First option must be a mode specifier:
  -c Create  -r Add/Replace  -t List  -u Update  -x Extract
Common Options:
  -f <filename>  Location of archive (- is the standard input or output)
  -v    Verbose
  -C <dir>  Change to <dir> before processing remaining files
  --exclude <pattern>  Skip files that match pattern
  --passphrase <text>  Password of the archive. Without it, it is asked for if it is needed
  -X <file>, -T <file>  Read the patterns to skip, or the names, from <file>
Create: tar -c [options] [<file> | <dir> | @<archive> ]
  <file>, <dir>  add these items to archive
  -z, -j, -J, --zstd, --lzma  Compress archive with gzip/bzip2/xz/zstd/lzma
  -a    Choose the format and the compression from the name of the archive
  --format {ustar|pax|gnutar|zip|7zip}  Select archive format
  -n    Do not go into the folders
  -L    Follow the links
  --options zip:encryption[=aes128|=aes256]  Encrypt a new zip, by default with AES-256
List: tar -t [options] [<patterns>]
  <patterns>  If specified, list only entries that match
Extract: tar -x [options] [<patterns>]
  <patterns>  If specified, extract only entries that match
  -k    Keep (don't overwrite) existing files
  -m    Don't restore modification times
  -O    Write entries to stdout, don't restore to disk
  -P    Allow absolute paths and '..'
  --strip-components <n>  Remove the first <n> folders of each name
The compression of an archive is recognized when it is read.";

fn run() -> Result<bool> {
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|one| one.to_string_lossy().into_owned())
        .collect();
    if arguments.iter().any(|one| one == "--help" || one == "/?") {
        println!("tar: manipulate archive files\n{HELP}");
        return Ok(true);
    }
    if arguments.iter().any(|one| one == "--version") {
        println!(
            "bsdtar-compatible tar {} (windrost)",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(true);
    }
    let options = Options::parse(&arguments)?;
    match options.mode {
        Mode::Create => create::create(&options),
        Mode::Append | Mode::Update => create::append(&options),
        Mode::List | Mode::Extract => extract::run(options),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => {
            eprintln!("tar: Error exit delayed from previous errors.");
            ExitCode::FAILURE
        }
        Err(Failure(text)) => {
            eprintln!("tar: {text}");
            ExitCode::FAILURE
        }
    }
}
