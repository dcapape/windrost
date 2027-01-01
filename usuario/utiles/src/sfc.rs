//! `sfc`: looks for files of the system that are not as windrost brought them. It compares them with
//! the digests that come in the image. It does not mend them itself: each time that it starts,
//! windrost puts back those that have changed, so it is enough to restart.

use crate::certutil::{sha256, to_hex};
use comun::keeper::DIGESTS;
use ordenes::line::Output;
use ordenes::words::full;
use ordenes::{Failure, Result, elevation, failure, help, say};
use std::fs::{self, File};
use std::io;

/// A file that windrost brings, and its digest.
pub struct Known {
    pub path: String,
    digest: String,
}

#[derive(PartialEq)]
enum State {
    Fine,
    Damaged,
    Missing,
    /// It could not be read, so it is not known.
    Unknown,
}

impl Known {
    fn state(&self) -> State {
        let read = File::open(&self.path).and_then(|mut file| sha256(&mut file));
        match read {
            Ok(Some(digest)) if to_hex(&digest) == self.digest => State::Fine,
            Ok(Some(_)) => State::Damaged,
            Err(error) if error.kind() == io::ErrorKind::NotFound => State::Missing,
            Ok(None) | Err(_) => State::Unknown,
        }
    }
}

/// All of them, or nothing if the image did not bring the list.
pub fn known() -> Result<Vec<Known>> {
    let list = fs::read_to_string(DIGESTS).unwrap_or_default();
    let lines = list.lines().filter_map(|line| line.split_once(' '));
    let all: Vec<_> = lines
        .map(|(digest, path)| Known {
            path: path.into(),
            digest: digest.into(),
        })
        .collect();
    match all.is_empty() {
        true => Err(failure(1, NOT_DONE)),
        false => Ok(all),
    }
}

const NOT_DONE: &str = "Windows Resource Protection could not perform the requested operation.";
const NOTHING: &str = "Windows Resource Protection did not find any integrity violations.";
const FOUND: &str = "Windows Resource Protection found integrity violations:";
const RESTART: &str = "The system file repair changes will take effect after the next reboot.";

fn wrong() -> Failure {
    help::show("sfc");
    failure(1, "")
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let [argument] = arguments else {
        return Err(wrong());
    };
    let (option, file) = match argument.split_once('=') {
        Some((option, file)) => (option.to_lowercase(), Some(file)),
        None => (argument.to_lowercase(), None),
    };
    let (repairs, file) = match (option.as_str(), file) {
        ("/scannow", None) => (true, None),
        ("/verifyonly", None) => (false, None),
        ("/scanfile", Some(file)) => (true, Some(file)),
        ("/verifyfile", Some(file)) => (false, Some(file)),
        _ => return Err(wrong()),
    };
    if !elevation::is_elevated() {
        return Err(failure(
            1,
            "You must be an administrator running a console session in order to\r\n\
             use the sfc utility.",
        ));
    }
    let mut all = known()?;
    if let Some(file) = file {
        let path = full(file);
        all.retain(|one| one.path.eq_ignore_ascii_case(&path));
        if all.is_empty() {
            // It is not one of the system.
            return Err(failure(1, NOT_DONE));
        }
    } else {
        say!("\r\nBeginning system scan.  This process will take some time.\r\n");
        say!("Beginning verification phase of system scan.");
    }
    let states: Vec<_> = all.iter().map(Known::state).collect();
    if file.is_none() {
        say!("Verification 100% complete.");
    }
    say!("");
    let mut output = Output::new();
    if states.iter().all(|state| *state == State::Fine) {
        output.line(NOTHING);
        return Ok(0);
    }
    output.line(FOUND);
    for (one, state) in all.iter().zip(&states) {
        let what = match state {
            State::Fine => continue,
            State::Damaged => "changed",
            State::Missing => "missing",
            State::Unknown => "cannot be read",
        };
        output.line(&format!("  {} ({what})", one.path));
    }
    if repairs {
        output.line(RESTART);
    }
    Ok(1)
}
