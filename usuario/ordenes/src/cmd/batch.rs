//! The `.bat` and `.cmd` files: reading them line by line, `goto`, `call`, `shift` and `setlocal`.
//!
//! They are read as they are run, as in Windows: a file can change itself while it is running, and
//! stops when it is deleted.

use crate::expand::current_folder;
use crate::parse::{self, Error, Node, is_separator};
use crate::{Shell, complain, inside, put};
use ordenes::pages;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{env, mem};

const GONE: &str = "No se encuentra el archivo por lotes.";

/// Whether Ctrl+C has been pressed.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// What `setlocal` saves.
struct Local {
    variables: Vec<(OsString, OsString)>,
    folder: String,
    delayed: bool,
}

/// A running file, or a part of it that has been called with `call :etiqueta`.
pub struct Batch {
    path: String,
    /// `%0`, `%1` and the rest, just as they were written.
    arguments: Vec<String>,
    /// `%*`, which `shift` does not change.
    all: String,
    /// Whether `%0` is still the file.
    has_name: bool,
    /// How far it has been read.
    at: u64,
    /// The label that has been called.
    label: Option<String>,
    /// That no more lines are to be read.
    ended: bool,
    locals: Vec<Local>,
}

impl Batch {
    /// `rest` is what was written after the name.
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

    /// The value of `%0` to `%9`. With modifiers, `%0` is the whole file.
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

    /// Variables are changed in another way in a `.cmd`: some commands clear the error.
    pub fn is_cmd(&self) -> bool {
        self.path.to_ascii_lowercase().ends_with(".cmd")
    }

    /// The next line, without its ending.
    fn line(&mut self) -> io::Result<Option<String>> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.at))?;
        read_line(&mut BufReader::new(file), &mut self.at)
    }

    /// Moves to the line that follows a label. It is searched for from here to the end, and then
    /// from the beginning.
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

/// Reads a line and moves `at` to the next one.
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
    if pages::other().is_some() {
        return Ok(Some(pages::decode(line).into_owned()));
    }
    let text = std::str::from_utf8(line).map(str::to_owned);
    // What is not UTF-8 usually comes from a Windows in Spanish.
    Ok(Some(text.unwrap_or_else(|_| {
        line.iter().copied().map(char::from).collect()
    })))
}

/// The name of a label, without what follows it.
fn label_name(text: &str) -> &str {
    let text = text.trim_start_matches(is_separator);
    let end = text.find(|c: char| c.is_whitespace() || ":+|<>&".contains(c));
    &text[..end.unwrap_or(text.len())]
}

/// The label that a `goto` or a `call` asks for, without the colon.
fn wanted_label(text: &str) -> &str {
    let text = text.trim_start_matches(is_separator);
    let name = label_name(text.strip_prefix(':').unwrap_or(text));
    &name[..name.find(is_separator).unwrap_or(name.len())]
}

/// A command read from a file.
enum Step {
    Order(Node),
    End,
    /// It is badly written, and everything is abandoned.
    Broken,
}

impl Shell {
    fn batch(&mut self) -> Option<&mut Batch> {
        self.values.batches.last_mut()
    }

    /// Runs a whole file. Returns the code of its last command, which is not always that of
    /// `ERRORLEVEL`.
    ///
    /// If it is not called with `call`, the one that was running ends with it.
    pub fn run_batch(&mut self, mut batch: Batch, called: bool) -> i32 {
        if !called && let Some(caller) = self.batch() {
            caller.ended = true;
            // Inside `call :etiqueta`, it goes on at the same label of the other file.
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

    /// Abandons all the running files.
    fn break_off(&mut self) {
        self.broken = true;
        self.stopping = true;
    }

    /// Reads the next command, which can take up several lines.
    fn step(&mut self) -> io::Result<Step> {
        let mut text = String::new();
        // If the previous one ends in `^`, this is its continuation even if it looks like something
        // else.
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
            // A stray closing parenthesis does not count, except at the end.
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

    /// Shows the line that is wrong.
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

    /// Ends the file or the called part. If the file is no longer there, Windows complains.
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
            // The rest of the line is run: `(goto) 2>nul & del "%~f0"` relies on it.
            _ => {
                batch.ended = true;
                self.no_label(&label)
            }
        }
    }

    /// `call :etiqueta uno dos`. The text starts with the colon.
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

    /// `shift /2`: removes that one and moves the following ones forward.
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

    /// Saves the variables and the folder until `endlocal`.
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

    /// Leaves the variables and the folder as in the last `setlocal`, if there is any.
    pub fn end_local(&mut self) -> bool {
        let Some(local) = self.batch().and_then(|batch| batch.locals.pop()) else {
            return false;
        };
        self.delayed = local.delayed;
        let now = variables();
        // SAFETY: this program has only one thread.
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

/// Those of the environment, except the ones Windows hides, such as `=C:`.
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
