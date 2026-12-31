//! `which`: where a program is.

use std::path::{Path, PathBuf};

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('a', "all", Takes::Nothing),
    ('s', "silent", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

/// With the extensions of `PATHEXT` if it does not have one.
fn candidates(place: &Path) -> Vec<PathBuf> {
    let mut all = vec![place.to_owned()];
    if cfg!(windows) {
        let known = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        all.extend(
            known
                .split(';')
                .filter(|extension| !extension.is_empty())
                .map(|extension| {
                    let mut name = place.as_os_str().to_owned();
                    name.push(extension.to_lowercase());
                    name.into()
                }),
        );
    }
    all.retain(|path| path.is_file());
    all
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    let parsed = match args::parse(OPTIONS, args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("which: {error}");
            return 2;
        }
    };
    if parsed.has('h') {
        crate::say("Usage: which [-a] [-s] program ...\n");
        return 0;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut code = i32::from(parsed.operands.is_empty());
    for name in &parsed.operands {
        let found: Vec<_> = if name.contains(['/', '\\']) {
            candidates(&crate::path(name))
        } else {
            std::env::split_paths(&path)
                .flat_map(|folder| candidates(&folder.join(name)))
                .collect()
        };
        if found.is_empty() {
            code = 1;
            if !parsed.has('s') {
                eprintln!("which: no {name} in ({})", path.to_string_lossy());
            }
            continue;
        }
        let count = if parsed.has('a') { found.len() } else { 1 };
        for path in found.iter().take(count).filter(|_| !parsed.has('s')) {
            crate::say(&format!("{}\n", path.display()));
        }
    }
    code
}
