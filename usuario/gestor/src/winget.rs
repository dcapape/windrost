//! `winget.exe` es este mismo gestor, con las órdenes del de Windows. Las apps se llaman
//! como en el catálogo de mi-os, no como en el de Microsoft.

use crate::{Result, list, run as order, say};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const USAGE: &str = "\
Uso: winget <orden>\r
\r
  search [texto]           apps del catálogo\r
  show <app>               de dónde sale y qué versión hay\r
  install <app>            la instala; con --version, esa versión\r
  list [texto]             las que están instaladas\r
  upgrade [app | --all]    qué hay nuevo, o pone al día esa app o todas\r
  uninstall <app>          la borra del disco\r
\r
Es el gestor de mi-os: «gestor lista» dice cómo se llama cada app.";

/// Lo que se le pasa a winget, sin las opciones que aquí no cambian nada.
#[derive(Default)]
struct Request {
    names: Vec<String>,
    version: Option<String>,
    all: bool,
}

fn parse(words: &[&str]) -> Result<Request> {
    let mut request = Request::default();
    let mut words = words.iter();
    while let Some(&word) = words.next() {
        let mut value = || {
            let missing = || alloc::format!("falta un valor tras {word}");
            words
                .next()
                .map(|value| value.to_string())
                .ok_or_else(missing)
        };
        match word {
            "--id" | "--name" | "--query" | "-q" | "--moniker" => request.names.push(value()?),
            "--version" | "-v" => request.version = Some(value()?),
            "--all" | "--recurse" | "-r" => request.all = true,
            // Solo hay un catálogo, y siempre se instala igual.
            "--source" | "-s" | "--scope" | "--architecture" | "-a" | "--locale" => drop(value()?),
            "--exact" | "-e" | "--silent" | "-h" | "--interactive" | "-i" | "--force" => {}
            "--accept-package-agreements" | "--accept-source-agreements" => {}
            "--disable-interactivity" | "--include-unknown" => {}
            _ if word.starts_with('-') => {
                return Err(alloc::format!("winget no tiene aquí la opción {word}").into());
            }
            _ => request.names.push(word.trim_matches('"').to_string()),
        }
    }
    Ok(request)
}

pub fn run(line: &str) -> Result<u32> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let [verb, rest @ ..] = &words[..] else {
        say!("{USAGE}");
        return Ok(0);
    };
    let request = match *verb {
        "--help" | "-?" | "/?" | "--info" => Request::default(),
        _ => parse(rest)?,
    };
    let names = request.names.join(" ");
    let named = !request.names.is_empty();
    match *verb {
        "--version" | "-v" => {
            say!("v{}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        "search" | "find" => order("lista", &names),
        "list" | "ls" => {
            list(&names, true);
            Ok(0)
        }
        "show" | "view" if named => order("info", &names),
        "install" | "add" if named => match &request.version {
            Some(version) => order("instalar", &alloc::format!("{names}@{version}")),
            None => order("instalar", &names),
        },
        "uninstall" | "remove" | "rm" if named => order("quitar", &names),
        "upgrade" | "update" if named || request.all => order("actualizar", &names),
        "upgrade" | "update" => order("novedades", ""),
        "--help" | "-?" | "/?" | "--info" => {
            say!("{USAGE}");
            Ok(0)
        }
        _ => {
            say!("{USAGE}");
            Ok(1)
        }
    }
}
