//! `copy`, `move`, `del`, `ren`, `type` y `where`.

use crate::words::{self, Words, expand, has_wildcards, matches, split};
use crate::{Result, ask, failure, say};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const MISSING: &str = "El sistema no puede encontrar el archivo especificado.";
const BAD_SYNTAX: &str = "La sintaxis del comando no es correcta.";

/// Pregunta antes de reemplazar, salvo con `/y` o si ya se ha contestado que todos.
struct Replace {
    always: bool,
}

impl Replace {
    fn new(words: &Words) -> Self {
        let last = words.options.iter().rfind(|option| option.ends_with('y'));
        Self {
            always: last.is_some_and(|option| option == "y"),
        }
    }

    fn allows(&mut self, target: &Path) -> bool {
        if self.always || !target.exists() {
            return true;
        }
        let question = format!("¿Sobrescribir {}? (Sí/No/Todos):", target.display());
        let answer = ask(&question);
        self.always = answer == 'T';
        self.always || answer == 'S'
    }
}

/// Lo que se copia o se mueve, y adónde. Sin destino es la carpeta actual. Puede haber
/// varios orígenes, porque los comodines los resuelve antes el intérprete.
fn sources_and_target(words: &Words) -> Result<(&[String], &str)> {
    match &words.paths[..] {
        [] => Err(BAD_SYNTAX.into()),
        [source] => Ok((std::slice::from_ref(source), ".")),
        [sources @ .., target] => {
            if sources.len() > 1 && !Path::new(target).is_dir() {
                return Err(format!("{target} no es una carpeta.").into());
            }
            Ok((sources, target))
        }
    }
}

/// Dónde queda cada archivo: dentro del destino, si es una carpeta.
fn place(source: &Path, target: &str) -> PathBuf {
    let folder = Path::new(target);
    if folder.is_dir() {
        folder.join(words::name(source))
    } else if has_wildcards(target) {
        let (folder, mask) = split(target);
        Path::new(folder).join(new_name(&words::name(source), mask))
    } else {
        folder.to_owned()
    }
}

fn same(one: &Path, other: &Path) -> bool {
    match (fs::canonicalize(one), fs::canonicalize(other)) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

/// Copia un archivo. De `nul` sale uno vacío, y en él no queda nada.
fn duplicate(from: &Path, to: &Path) -> io::Result<()> {
    if words::is_null(to) {
        return Ok(());
    }
    match words::is_null(from) {
        true => File::create(to).map(drop),
        false => fs::copy(from, to).map(drop),
    }
}

pub fn copy(arguments: &[String]) -> Result {
    let known = ["y", "-y", "a", "b", "v", "d", "n", "z", "l"];
    let words = Words::parse(arguments, |option| known.contains(&option))?;
    let (sources, target) = sources_and_target(&words)?;
    let mut replace = Replace::new(&words);
    let mut copied = 0;
    let mut written: Option<PathBuf> = None;
    for source in sources {
        // `uno+dos` los junta.
        let joined = source.contains('+') && !Path::new(source).exists();
        let mut joined_target: Option<(PathBuf, File)> = None;
        for part in source.split(|c| joined && c == '+') {
            // Una carpeta es todo lo que tiene dentro.
            let found = match Path::new(part).is_dir() {
                true => expand(&format!("{part}\\*")),
                false => expand(part),
            };
            if found.is_empty() {
                return Err(format!("{part}: {MISSING}").into());
            }
            for file in found {
                if let Some((path, output)) = &mut joined_target {
                    if !same(&file, path) {
                        io::copy(&mut File::open(&file)?, output)?;
                    }
                    continue;
                }
                let to = match &joined {
                    // Sin destino, los demás se añaden al primero.
                    true if target == "." => file.clone(),
                    _ => place(&file, target),
                };
                if joined {
                    if !same(&file, &to) {
                        if !replace.allows(&to) {
                            break;
                        }
                        duplicate(&file, &to)?;
                    }
                    let output = File::options().append(true).open(&to)?;
                    joined_target = Some((to, output));
                    copied += 1;
                    continue;
                }
                if same(&file, &to) {
                    let text = "No se puede copiar el archivo sobre sí mismo.";
                    say!("{:>9} archivo(s) copiado(s).", copied);
                    return Err(text.into());
                }
                // Varios archivos a uno que no es una carpeta: se quedaría solo el último.
                if written.as_ref() == Some(&to) {
                    return Err(
                        format!("{} ya se ha escrito: falta la carpeta.", to.display()).into(),
                    );
                }
                if replace.allows(&to) {
                    duplicate(&file, &to)
                        .map_err(|error| format!("{}: {error}", file.display()))?;
                    copied += 1;
                    written = Some(to);
                }
            }
        }
    }
    say!("{copied:>9} archivo(s) copiado(s).");
    Ok(())
}

pub fn transfer(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |option| ["y", "-y"].contains(&option))?;
    let (sources, target) = sources_and_target(&words)?;
    let mut replace = Replace::new(&words);
    let mut moved = 0;
    for source in sources {
        let found = expand(source);
        if found.is_empty() {
            return Err(format!("{source}: {MISSING}").into());
        }
        if found.len() > 1 && !Path::new(target).is_dir() {
            return Err("No se pueden mover varios archivos a un único archivo.".into());
        }
        for file in found {
            let to = place(&file, target);
            if same(&file, &to) || replace.allows(&to) {
                fs::rename(&file, &to).map_err(|error| format!("{}: {error}", file.display()))?;
                moved += 1;
            }
        }
    }
    say!("Se han movido {moved:>8} archivos o carpetas.");
    Ok(())
}

pub fn delete(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |option| ["p", "f", "s", "q"].contains(&option))?;
    if words.paths.is_empty() {
        return Err(BAD_SYNTAX.into());
    }
    for path in &words.paths {
        let (folder, pattern) = match Path::new(path).is_dir() {
            true => (path.trim_end_matches('\\').to_owned() + "\\", "*"),
            false => {
                let (folder, pattern) = split(path);
                (folder.to_owned(), pattern)
            }
        };
        if ["*", "*.*"].contains(&pattern) && !words.has("q") {
            let everything = words::full(&format!("{folder}{pattern}"));
            if ask(&format!("{everything}, ¿está seguro (S/N)?")) != 'S' {
                continue;
            }
        }
        // Que no haya nada que borrar no es un fallo, como en Windows.
        if !delete_matching(&folder, pattern, &words) {
            eprintln!("No se pudo encontrar {}", words::full(path));
        }
    }
    Ok(())
}

/// Borra los archivos que encajen y dice si había alguno.
fn delete_matching(folder: &str, pattern: &str, words: &Words) -> bool {
    let mut found = false;
    for file in expand(&format!("{folder}{pattern}")) {
        if file.is_dir() {
            continue;
        }
        found = true;
        let shown = file.display();
        if words.has("p") && ask(&format!("{shown}, ¿Eliminar (S/N)?")) != 'S' {
            continue;
        }
        if let Err(error) = delete_file(&file, words.has("f")) {
            eprintln!("{shown}: {error}");
        } else if words.has("s") {
            say!("Archivo eliminado: {}", words::full(&shown.to_string()));
        }
    }
    if words.has("s") {
        for entry in words::children(folder).unwrap_or_default() {
            // Sin entrar en los enlaces, que llevan a otra parte.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let inner = format!("{folder}{}\\", entry.file_name().to_string_lossy());
                found |= delete_matching(&inner, pattern, words);
            }
        }
    }
    found
}

fn delete_file(file: &Path, force: bool) -> io::Result<()> {
    let mut permissions = fs::metadata(file)?.permissions();
    if permissions.readonly() {
        if !force {
            return Err(io::Error::other("Acceso denegado: es de solo lectura."));
        }
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(file, permissions)?;
    }
    fs::remove_file(file)
}

/// El nombre que da una máscara como `*.bak`: `?` conserva una letra, y `*` lo que haya
/// hasta la última vez que aparece la letra siguiente.
fn new_name(name: &str, mask: &str) -> String {
    let name: Vec<char> = name.chars().collect();
    let mask: Vec<char> = mask.chars().collect();
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let mut result = String::new();
    let mut place = 0;
    let mut index = 0;
    while let Some(&letter) = mask.get(index) {
        index += 1;
        match letter {
            '*' => {
                let rest = &name[place..];
                let next = mask.get(index).copied();
                let end = next.and_then(|next| rest.iter().rposition(|&c| lower(c) == lower(next)));
                let kept = &rest[..end.unwrap_or(rest.len())];
                result.extend(kept);
                place += kept.len();
            }
            '?' => {
                if let Some(&kept) = name.get(place).filter(|&&c| c != '.') {
                    result.push(kept);
                    place += 1;
                }
            }
            '.' => {
                let rest = &name[place..];
                let dot = rest.iter().position(|&c| c == '.');
                place += dot.map_or(rest.len(), |dot| dot + 1);
                result.push('.');
            }
            _ => {
                if name.get(place).is_some_and(|&c| c != '.') {
                    place += 1;
                }
                result.push(letter);
            }
        }
    }
    // Windows no deja nombres acabados en punto o en espacio.
    result.trim_end_matches(['.', ' ']).to_owned()
}

pub fn rename(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |_| false)?;
    let [source, mask] = &words.paths[..] else {
        return Err(BAD_SYNTAX.into());
    };
    if mask.contains(['\\', ':']) {
        return Err(BAD_SYNTAX.into());
    }
    let found = expand(source);
    if found.is_empty() {
        return Err(MISSING.into());
    }
    for file in found {
        let to = file.with_file_name(new_name(&words::name(&file), mask));
        if to.exists() && !same(&file, &to) {
            return Err(format!(
                "{}: ya existe un archivo con ese nombre, o no se encuentra.",
                to.display()
            )
            .into());
        }
        fs::rename(&file, &to).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    Ok(())
}

pub fn show(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |_| false)?;
    if words.paths.is_empty() {
        return Err(BAD_SYNTAX.into());
    }
    let several = words.paths.len() > 1 || has_wildcards(&words.paths[0]);
    let mut missing = false;
    for path in &words.paths {
        let found = expand(path);
        if found.is_empty() {
            eprintln!("{path}: {MISSING}");
            missing = true;
        }
        for file in found {
            if several {
                eprintln!("\n{}\n\n", file.display());
            }
            let mut input = File::open(&file).map_err(|error| format!("{path}: {error}"))?;
            io::copy(&mut input, &mut io::stdout())?;
        }
    }
    io::stdout().flush()?;
    match missing {
        true => Err(failure(1, "")),
        false => Ok(()),
    }
}

/// `where`: en qué carpetas del `PATH` está un programa.
pub fn find(arguments: &[String]) -> Result {
    let words = Words::parse(arguments, |option| option == "q")?;
    if words.paths.is_empty() {
        return Err(failure(2, "Uso: where [/q] <programa>..."));
    }
    let path = words::variable("PATH");
    let folders: Vec<&str> = [""].into_iter().chain(path.split(';')).collect();
    let extensions = words::variable("PATHEXT").to_lowercase();
    let mut missing = Vec::new();
    for wanted in &words.paths {
        let mut patterns = vec![wanted.clone()];
        let endings = extensions.split(';').filter(|ending| !ending.is_empty());
        patterns.extend(endings.map(|ending| format!("{wanted}{ending}")));
        let mut shown = Vec::new();
        for (index, folder) in folders.iter().enumerate() {
            // La primera es la carpeta actual; las demás vacías no son ninguna.
            if index > 0 && folder.is_empty() {
                continue;
            }
            for entry in words::children(folder).unwrap_or_default() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let fits = patterns.iter().any(|pattern| matches(pattern, &name));
                if !fits || entry.path().is_dir() {
                    continue;
                }
                let found = words::full(&Path::new(folder).join(name).display().to_string());
                if !shown.contains(&found.to_lowercase()) {
                    shown.push(found.to_lowercase());
                    if !words.has("q") {
                        say!("{found}");
                    }
                }
            }
        }
        if shown.is_empty() {
            missing.push(wanted.as_str());
        }
    }
    match (missing.is_empty(), words.has("q")) {
        (true, _) => Ok(()),
        (false, true) => Err(failure(1, "")),
        (false, false) => Err(format!("No se encuentra: {}", missing.join(", ")).into()),
    }
}
