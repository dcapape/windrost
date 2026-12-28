//! Prepares the `scp` code that comes in the `puressh` library, in the version pinned by
//! `Cargo.lock`. One thing is fixed: as in Unix, it takes what goes before ":" as the name of a
//! machine, and would look for one called "C" when given `C:\archivo.txt`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const PARSER: &str = "pub fn parse_remote(arg: &str, schemes: &[&str]) -> Option<Remote> {\n";
/// The same as the Windows `scp` does.
const DRIVE_LETTERS: &str = "    \
    if matches!(arg.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic()) {
        return None;
    }
";

/// The folder where cargo has left `puressh`.
fn library() -> PathBuf {
    let output = Command::new(env::var("CARGO").unwrap())
        .args(["metadata", "--format-version=1", "--locked", "--offline"])
        // Without the parts for other systems, which cargo has not downloaded.
        .args(["--filter-platform", &env::var("TARGET").unwrap()])
        .output()
        .expect("no se pudo ejecutar cargo");
    let metadata = String::from_utf8(output.stdout).unwrap();
    metadata
        .split("\"manifest_path\":\"")
        .filter_map(|rest| Some(PathBuf::from(rest.split_once('"')?.0.replace(r"\\", r"\"))))
        .filter_map(|manifest| Some(manifest.parent()?.to_owned()))
        .find(|folder| {
            let name = folder.file_name().unwrap_or_default();
            name.to_string_lossy().starts_with("puressh-")
        })
        .expect("cargo no dice dónde está puressh")
}

fn main() {
    let source = library().join("src/bin");
    let output = env::var("OUT_DIR").unwrap();
    let read = |name| {
        let path = source.join(name);
        println!("cargo::rerun-if-changed={}", path.display());
        let text = fs::read_to_string(&path).expect("puressh ya no trae ese archivo");
        text.replace('\r', "")
    };
    let write = |name, text: String| fs::write(Path::new(&output).join(name), text).unwrap();

    // `include!` does not accept the documentation at the beginning of the file.
    let program = read("scp.rs");
    let lines = program.lines().filter(|line| !line.starts_with("//!"));
    write("scp.rs", lines.collect::<Vec<_>>().join("\n"));

    let transfer = read("transfer.rs");
    assert!(
        transfer.contains(PARSER),
        "puressh ha cambiado `parse_remote`: hay que revisar esta corrección"
    );
    let corrected = transfer.replace(PARSER, &format!("{PARSER}{DRIVE_LETTERS}"));
    write("transfer.rs", corrected);
}
