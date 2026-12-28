//! Prepara el código de `scp` que trae la biblioteca `puressh`, en la versión que fija
//! `Cargo.lock`. Se corrige una cosa: como en Unix, toma lo que hay antes de «:» por
//! el nombre de un equipo, y buscaría uno llamado «C» al darle `C:\archivo.txt`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const PARSER: &str = "pub fn parse_remote(arg: &str, schemes: &[&str]) -> Option<Remote> {\n";
/// Lo mismo que hace el `scp` de Windows.
const DRIVE_LETTERS: &str = "    \
    if matches!(arg.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic()) {
        return None;
    }
";

/// La carpeta donde cargo ha dejado `puressh`.
fn library() -> PathBuf {
    let output = Command::new(env::var("CARGO").unwrap())
        .args(["metadata", "--format-version=1", "--locked", "--offline"])
        // Sin lo de otros sistemas, que cargo no ha bajado.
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

    // `include!` no admite la documentación del principio del archivo.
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
