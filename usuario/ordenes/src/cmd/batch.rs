//! Los archivos `.bat` y `.cmd`: leerlos línea a línea, `goto`, `call`, `shift` y `setlocal`.
//!
//! Se leen a la vez que se hacen, como en Windows: un archivo puede cambiarse a sí mismo
//! mientras está en marcha, y al borrarse deja de seguir.

use crate::expand::current_folder;
use crate::parse::{self, Error, Node, is_separator};
use crate::{Shell, complain, inside, put};
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{env, mem};

const GONE: &str = "No se encuentra el archivo por lotes.";

/// Si se ha pulsado Ctrl+C.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Lo que guarda `setlocal`.
struct Local {
    variables: Vec<(OsString, OsString)>,
    folder: String,
    delayed: bool,
}

/// Un archivo en marcha, o una parte suya a la que se ha llamado con `call :etiqueta`.
pub struct Batch {
    path: String,
    /// `%0`, `%1` y los demás, tal como se han escrito.
    arguments: Vec<String>,
    /// `%*`, que `shift` no cambia.
    all: String,
    /// Si `%0` sigue siendo el archivo.
    has_name: bool,
    /// Por dónde se va leyendo.
    at: u64,
    /// La etiqueta a la que se ha llamado.
    label: Option<String>,
    /// Que no se lean más líneas.
    ended: bool,
    locals: Vec<Local>,
}

impl Batch {
    /// `rest` es lo que se ha escrito tras el nombre.
    pub fn new(path: &Path, name: &str, rest: &str) -> Self {
        let mut arguments = vec![name.to_owned()];
        arguments.extend(parse::words(rest));
        Self {
            path: inside::real_case(&ordenes::words::full(&path.display().to_string())),
            arguments,
            all: rest.trim().to_owned(),
            has_name: true,
            at: 0,
            label: None,
            ended: false,
            locals: Vec::new(),
        }
    }

    /// El valor de `%0` a `%9`. Con modificadores, `%0` es el archivo entero.
    pub fn argument(&self, digit: char, modified: bool) -> Option<&str> {
        let index = digit.to_digit(10)? as usize;
        if index == 0 && modified && self.has_name {
            return Some(&self.path);
        }
        Some(self.arguments.get(index).map_or("", String::as_str))
    }

    pub fn all(&self) -> &str {
        &self.all
    }

    /// Las variables se cambian de otra forma en un `.cmd`: algunas órdenes borran el error.
    pub fn is_cmd(&self) -> bool {
        self.path.to_ascii_lowercase().ends_with(".cmd")
    }

    /// La línea siguiente, sin su final.
    fn line(&mut self) -> io::Result<Option<String>> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.at))?;
        read_line(&mut BufReader::new(file), &mut self.at)
    }

    /// Pasa a la línea que sigue a una etiqueta. Se busca de aquí al final, y luego desde el
    /// principio.
    fn find(&mut self, label: &str) -> io::Result<bool> {
        let mut file = BufReader::new(File::open(&self.path)?);
        for (start, end) in [(self.at, u64::MAX), (0, self.at)] {
            file.seek(SeekFrom::Start(start))?;
            let mut at = start;
            while at < end
                && let Some(line) = read_line(&mut file, &mut at)?
            {
                let line = line.trim_start_matches(is_separator);
                let found = line.strip_prefix(':').map(label_name);
                if found.is_some_and(|name| name.eq_ignore_ascii_case(label)) {
                    self.at = at;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// Lee una línea y pasa `at` a la siguiente.
fn read_line(file: &mut impl BufRead, at: &mut u64) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    let count = file.read_until(b'\n', &mut line)?;
    if count == 0 {
        return Ok(None);
    }
    let start = match line.starts_with(b"\xEF\xBB\xBF") && *at == 0 {
        true => 3,
        false => 0,
    };
    *at += count as u64;
    while let Some(b'\n' | b'\r') = line.last() {
        line.pop();
    }
    let line = &line[start..];
    let text = std::str::from_utf8(line).map(str::to_owned);
    // Lo que no es UTF-8 suele venir de un Windows en español.
    Ok(Some(text.unwrap_or_else(|_| {
        line.iter().copied().map(char::from).collect()
    })))
}

/// El nombre de una etiqueta, sin lo que lleve detrás.
fn label_name(text: &str) -> &str {
    let text = text.trim_start_matches(is_separator);
    let end = text.find(|c: char| c.is_whitespace() || ":+|<>&".contains(c));
    &text[..end.unwrap_or(text.len())]
}

/// La etiqueta que pide un `goto` o un `call`, sin los dos puntos.
fn wanted_label(text: &str) -> &str {
    let text = text.trim_start_matches(is_separator);
    let name = label_name(text.strip_prefix(':').unwrap_or(text));
    &name[..name.find(is_separator).unwrap_or(name.len())]
}

/// Una orden leída de un archivo.
enum Step {
    Order(Node),
    End,
    /// Está mal escrita, y se deja todo.
    Broken,
}

impl Shell {
    fn batch(&mut self) -> Option<&mut Batch> {
        self.values.batches.last_mut()
    }

    /// Hace un archivo entero. Devuelve el código de su última orden, que no siempre es el
    /// de `ERRORLEVEL`.
    ///
    /// Si no se le llama con `call`, el que estuviera en marcha termina con él.
    pub fn run_batch(&mut self, mut batch: Batch, called: bool) -> i32 {
        if !called && let Some(caller) = self.batch() {
            caller.ended = true;
            // Dentro de `call :etiqueta`, se sigue por la misma etiqueta del otro archivo.
            if let Some(label) = caller.label.clone()
                && !batch.find(&label).unwrap_or(false)
            {
                return self.no_label(&label);
            }
        }
        self.follow(batch)
    }

    fn follow(&mut self, batch: Batch) -> i32 {
        let echo = self.echo;
        self.values.batches.push(batch);
        let mut code = 0;
        while !self.batch().is_none_or(|batch| batch.ended) {
            match self.step() {
                Ok(Step::Order(node)) => {
                    if self.echo && !matches!(node, Node::Quiet(_)) {
                        let text = parse::write(&node, true, &mut str::to_owned);
                        put(&format!("\r\n{}{text}\r\n", inside::prompt()));
                    }
                    code = self.run(&node);
                    self.stopping = self.broken;
                }
                Ok(Step::End) => break,
                Ok(Step::Broken) => self.break_off(),
                Err(_) => {
                    complain(GONE);
                    code = 1;
                    break;
                }
            }
            if INTERRUPTED.swap(false, Ordering::Relaxed) && !self.broken {
                put("¿Desea terminar el trabajo por lotes (S/N)? ");
                let answer = ordenes::read_line().unwrap_or_default();
                if answer.trim_start().starts_with(['s', 'S', 'y', 'Y']) {
                    self.break_off();
                }
            }
            if self.broken {
                code = 255;
                break;
            }
        }
        while self.end_local() {}
        self.values.batches.pop();
        if self.values.batches.is_empty() {
            self.echo = echo;
        }
        code
    }

    /// Deja todos los archivos en marcha.
    fn break_off(&mut self) {
        self.broken = true;
        self.stopping = true;
    }

    /// Lee la orden siguiente, que puede ocupar varias líneas.
    fn step(&mut self) -> io::Result<Step> {
        let mut text = String::new();
        // Si la anterior acaba en `^`, esta es su continuación aunque parezca otra cosa.
        let mut joined = false;
        loop {
            let Some(line) = self.batch().map_or(Ok(None), Batch::line)? else {
                if text.is_empty() {
                    return Ok(Step::End);
                }
                return Ok(match parse::parse_part(&text, true) {
                    Ok(node) if !text.starts_with(')') => Step::Order(node),
                    _ => {
                        self.show_broken("");
                        Step::Broken
                    }
                });
            };
            let start = line.trim_start_matches(is_separator);
            let expanded = match self.values.percent(&line) {
                Ok(expanded) => expanded,
                Err(problem) => {
                    complain(&problem);
                    self.show_broken(&line);
                    return Ok(Step::Broken);
                }
            };
            if !joined && start.starts_with(':') {
                continue;
            }
            // Un paréntesis de cierre suelto no cuenta, salvo al final.
            if text.starts_with(')') {
                text.clear();
            }
            text += expanded.trim_start_matches(|c| text.is_empty() && is_separator(c));
            if text.is_empty() || text.starts_with(')') {
                continue;
            }
            joined = text.ends_with('^');
            text.push('\n');
            match parse::parse_part(&text, false) {
                Ok(Node::Nothing) => text.clear(),
                Ok(node) => return Ok(Step::Order(node)),
                Err(Error::Unfinished) => {}
                Err(error) => {
                    crate::explain(&error);
                    let is_quiet = expanded.starts_with('@');
                    self.show_broken(if is_quiet { "" } else { &expanded });
                    return Ok(Step::Broken);
                }
            }
        }
    }

    /// Enseña la línea que está mal.
    fn show_broken(&self, line: &str) {
        if self.echo {
            put(&format!("\r\n{}", inside::prompt()));
            if !line.is_empty() {
                put(&format!("{line}\r\n"));
            }
        }
    }

    fn no_label(&mut self, label: &str) -> i32 {
        complain(&format!(
            "El sistema no encuentra la etiqueta por lotes especificada: {label}"
        ));
        self.set(1)
    }

    /// Termina el archivo o la parte llamada. Si el archivo ya no está, Windows se queja.
    pub fn leave(&mut self, code: i32) -> i32 {
        self.stopping = true;
        let Some(batch) = self.batch() else {
            return code;
        };
        batch.ended = true;
        if Path::new(&batch.path).exists() {
            return code;
        }
        complain(GONE);
        1
    }

    pub fn goto(&mut self, text: &str) -> i32 {
        let start = text.trim_start_matches(is_separator);
        let is_end = start.starts_with(':') && wanted_label(text).eq_ignore_ascii_case("eof");
        if self.values.batches.is_empty() {
            return self.set(1);
        }
        if is_end {
            return self.leave(0);
        }
        let label = wanted_label(text).to_owned();
        let Some(batch) = self.batch() else {
            return 1;
        };
        match batch.find(&label) {
            Ok(true) if !label.is_empty() => {
                self.stopping = true;
                0
            }
            // El resto de la línea sí se hace: de eso vive `(goto) 2>nul & del "%~f0"`.
            _ => {
                batch.ended = true;
                self.no_label(&label)
            }
        }
    }

    /// `call :etiqueta uno dos`. El texto empieza por los dos puntos.
    pub fn call_label(&mut self, text: &str) -> i32 {
        let (name, rest) = crate::split_name(text);
        let label = wanted_label(text).to_owned();
        let Some(caller) = self.batch() else {
            complain("Solo se puede llamar a una etiqueta desde un archivo por lotes.");
            return self.set(1);
        };
        let mut part = Batch::new(Path::new(&caller.path), name, rest);
        part.at = caller.at;
        part.label = Some(label.clone());
        if label.eq_ignore_ascii_case("eof") {
            return 0;
        }
        match part.find(&label) {
            Ok(true) if !label.is_empty() => self.follow(part),
            _ => self.no_label(&label),
        }
    }

    /// `shift /2`: quita ese y adelanta los siguientes.
    pub fn shift(&mut self, text: &str) -> i32 {
        let first = match text.strip_prefix('/') {
            None => Some(0),
            Some(digits) => digits.parse::<usize>().ok().filter(|&first| first <= 8),
        };
        let Some(first) = first else {
            complain("Parámetro no válido para el comando SHIFT.");
            return self.set(1);
        };
        if let Some(batch) = self.batch() {
            batch.has_name &= first > 0;
            if first < batch.arguments.len() {
                batch.arguments.remove(first);
            }
        }
        0
    }

    /// Guarda las variables y la carpeta hasta `endlocal`.
    pub fn begin_local(&mut self, text: &str) -> i32 {
        if self.values.batches.is_empty() {
            return 0;
        }
        let mut delayed = self.delayed;
        for word in parse::words(text) {
            match word.to_ascii_lowercase().as_str() {
                "enabledelayedexpansion" => delayed = true,
                "disabledelayedexpansion" => delayed = false,
                "enableextensions" | "disableextensions" => {}
                _ => {
                    complain("Parámetro no válido para el comando SETLOCAL.");
                    return self.set(1);
                }
            }
        }
        let local = Local {
            variables: variables(),
            folder: current_folder(),
            delayed: mem::replace(&mut self.delayed, delayed),
        };
        if let Some(batch) = self.batch() {
            batch.locals.push(local);
        }
        self.set(0)
    }

    /// Deja las variables y la carpeta como en el último `setlocal`, si hay alguno.
    pub fn end_local(&mut self) -> bool {
        let Some(local) = self.batch().and_then(|batch| batch.locals.pop()) else {
            return false;
        };
        self.delayed = local.delayed;
        let now = variables();
        // SAFETY: este programa solo tiene un hilo.
        unsafe {
            for (name, _) in &now {
                if !local.variables.iter().any(|(other, _)| other == name) {
                    env::remove_var(name);
                }
            }
            for variable in local.variables {
                if !now.contains(&variable) {
                    env::set_var(variable.0, variable.1);
                }
            }
        }
        let _ = env::set_current_dir(local.folder);
        true
    }
}

/// Las del entorno, menos las que Windows esconde, como `=C:`.
fn variables() -> Vec<(OsString, OsString)> {
    env::vars_os()
        .filter(|(name, _)| !name.to_string_lossy().starts_with('='))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(label_name(" uno dos"), "uno");
        assert_eq!(label_name("a+b"), "a");
        assert_eq!(label_name("a,b"), "a,b");
        assert_eq!(wanted_label("=:Tres sobra"), "Tres");
        assert_eq!(wanted_label(" a,b"), "a");
    }

    #[test]
    fn lines_can_end_in_two_ways() {
        let mut data = &b"\xEF\xBB\xBFuno\r\n\ndos"[..];
        let mut at = 0;
        let mut next = || read_line(&mut data, &mut at).unwrap();
        assert_eq!(next().as_deref(), Some("uno"));
        assert_eq!(next().as_deref(), Some(""));
        assert_eq!(next().as_deref(), Some("dos"));
        assert_eq!(next(), None);
    }

    #[test]
    fn arguments() {
        let batch = Batch::new(Path::new("a.cmd"), "a", " uno,\"dos 2\"  ");
        assert_eq!(batch.argument('2', false), Some("\"dos 2\""));
        assert_eq!(batch.argument('9', false), Some(""));
        assert_eq!(batch.all(), "uno,\"dos 2\"");
        assert!(batch.is_cmd());
    }
}
