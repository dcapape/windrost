//! Las opciones y las rutas que se escriben tras una orden, y los comodines.

use crate::Result;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{env, fs};

pub const HIDDEN: u32 = 2;
pub const SYSTEM: u32 = 4;

#[derive(Default)]
pub struct Words {
    /// En minúsculas y sin la barra.
    pub options: Vec<String>,
    pub paths: Vec<String>,
}

impl Words {
    /// Separa las opciones que admite la orden (`/s`, o juntas: `/s/q`) de las rutas. Las
    /// rutas también valen con las barras de Unix, que son las cómodas en brush.
    pub fn parse(arguments: &[String], known: impl Fn(&str) -> bool) -> Result<Self> {
        let mut words = Self::default();
        for argument in arguments {
            let Some(rest) = argument.strip_prefix('/') else {
                words.paths.push(argument.replace('/', "\\"));
                continue;
            };
            let lower = rest.to_lowercase();
            if !rest.is_empty() && lower.split('/').all(&known) {
                words.options.extend(lower.split('/').map(str::to_owned));
                continue;
            }
            // `/c/Users` es `C:\Users`.
            let path = match rest.split_once('/') {
                Some((drive, path)) if drive.len() == 1 && drive.is_ascii() => {
                    format!("{drive}:\\{path}")
                }
                _ => argument.clone(),
            };
            if !rest.contains('/') && !rest.is_empty() && !Path::new(argument).exists() {
                return Err(format!("Parámetro no válido: \"{argument}\".").into());
            }
            words.paths.push(path.replace('/', "\\"));
        }
        Ok(words)
    }

    pub fn has(&self, option: &str) -> bool {
        self.options.iter().any(|other| other == option)
    }
}

pub fn has_wildcards(text: &str) -> bool {
    text.contains(['*', '?'])
}

/// Si un nombre encaja con un patrón. `*.*` vale también para los que no tienen punto.
pub fn matches(pattern: &str, name: &str) -> bool {
    fn fits(pattern: &[char], name: &[char]) -> bool {
        match (pattern, name) {
            ([], []) => true,
            (['*', pattern @ ..], _) => {
                (0..=name.len()).any(|skipped| fits(pattern, &name[skipped..]))
            }
            (['?', pattern @ ..], [_, name @ ..]) => fits(pattern, name),
            ([wanted, pattern @ ..], [found, name @ ..]) => wanted == found && fits(pattern, name),
            _ => false,
        }
    }
    let letters = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
    pattern == "*.*" || fits(&letters(pattern), &letters(name))
}

/// Carpeta y última parte de una ruta.
pub fn split(path: &str) -> (&str, &str) {
    match path.rfind(['\\', ':']) {
        Some(place) => path.split_at(place + 1),
        None => ("", path),
    }
}

pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Lo que hay en una carpeta, por orden alfabético. La vacía es la actual.
pub fn children(folder: &str) -> std::io::Result<Vec<fs::DirEntry>> {
    let folder = if folder.is_empty() { "." } else { folder };
    let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());
    Ok(entries)
}

/// `nul` está en todas las carpetas aunque no salga en ninguna.
pub fn is_null(path: &Path) -> bool {
    name(path).eq_ignore_ascii_case("nul")
}

/// Los archivos a los que se refiere una ruta, con comodines o sin ellos. Los ocultos hay
/// que nombrarlos.
pub fn expand(path: &str) -> Vec<PathBuf> {
    let (folder, pattern) = split(path);
    if !has_wildcards(pattern) {
        let path = PathBuf::from(path);
        return match path.exists() || is_null(&path) {
            true => vec![path],
            false => vec![],
        };
    }
    let entries = children(folder).unwrap_or_default().into_iter();
    entries
        .filter(|entry| {
            let visible = entry.metadata().is_ok_and(|data| {
                !data.is_dir() && data.file_attributes() & (HIDDEN | SYSTEM) == 0
            });
            visible && matches(pattern, &entry.file_name().to_string_lossy())
        })
        .map(|entry| Path::new(folder).join(entry.file_name()))
        .collect()
}

/// Ruta completa, sin `.` ni `..`, para enseñarla.
pub fn full(path: &str) -> String {
    let path = if path.is_empty() { "." } else { path };
    match std::path::absolute(path) {
        Ok(path) => path.display().to_string(),
        Err(_) => path.to_owned(),
    }
}

pub fn variable(name: &str) -> String {
    env::var(name).unwrap_or_default()
}
