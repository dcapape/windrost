//! Prepares the code of the `curl` program that comes in the `rsurl` library, in the version pinned
//! by `Cargo.lock`. The library does not offer it, and it calls itself `rsurl`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const VERSION: &str = "env!(\"CARGO_PKG_VERSION\")";
/// What programs look for to know what they can ask for.
const PROTOCOLS: &str = "dict file ftp ftps gopher http https imap imaps ldap mqtt pop3 pop3s rtsp \
                         scp sftp smtp smtps telnet tftp ws wss";

/// The folder where cargo has left `rsurl`.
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
            name.to_string_lossy().starts_with("rsurl-")
        })
        .expect("cargo no dice dónde está rsurl")
}

fn main() {
    let library = library();
    let folder = library.file_name().unwrap().to_string_lossy().into_owned();
    let version = folder.trim_start_matches("rsurl-");
    let path = library.join("src/cli.rs");
    println!("cargo::rerun-if-changed={}", path.display());
    let text = fs::read_to_string(&path)
        .expect("rsurl ya no trae ese archivo")
        .replace('\r', "");

    // `include!` does not accept the documentation at the beginning of the file.
    let lines = text.lines().filter(|line| !line.starts_with("//!"));
    let mut text = lines.collect::<Vec<_>>().join("\n");
    let about = format!("curl {{VERSION}} (windrost) rsurl/{{VERSION}}\\nProtocols: {PROTOCOLS}");
    for (old, new) in [
        (VERSION, format!("\"{version}\"")),
        (
            "println!(\"rsurl {VERSION}\")",
            format!("println!(\"{about}\")"),
        ),
        (
            "\"rsurl {VERSION} — a pure-Rust curl",
            "\"curl {VERSION}, by rsurl".to_owned(),
        ),
        ("Usage: rsurl ", "Usage: curl ".to_owned()),
        ("try 'rsurl --help'", "try 'curl --help'".to_owned()),
        ("\"rsurl: ", "\"curl: ".to_owned()),
        // With `--fail` or `--location` it would keep the whole answer in memory, and give up at
        // 256 MB.
        (
            "    if streams_to_file(args) {\n",
            "    let req = downloads::in_parts(req, args);\n    \
             if downloads::fails(args) {\n        \
             return downloads::download(req, &parsed_url, args, jar);\n    }\n    \
             if streams_to_file(args) {\n"
                .to_owned(),
        ),
    ] {
        assert!(
            text.contains(old),
            "rsurl ha cambiado {old:?}: hay que revisarlo"
        );
        text = text.replace(old, &new);
    }
    // That part is not included.
    let from = text
        .find("      --torrent ")
        .expect("la ayuda de rsurl ha cambiado");
    let to = text
        .find("      --location-trusted ")
        .expect("la ayuda de rsurl ha cambiado");
    text.replace_range(from..to, "");
    let output = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&output).join("cli.rs"), text).unwrap();
}
