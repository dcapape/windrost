//! What an AWK program reads and writes.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, IsTerminal, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::rc::Rc;

use super::parse::Kind;
use crate::pattern::Pattern;

/// What ends a record.
#[derive(Clone)]
pub enum Ending {
    Char(u8),
    /// The lines in blank.
    Paragraph,
    Pattern(Rc<Pattern>),
}

pub struct Reader {
    source: Box<dyn Read>,
    child: Option<Child>,
    buffer: Vec<u8>,
    start: usize,
    is_over: bool,
    is_started: bool,
}

/// A record and what ended it.
pub type Record = (Vec<u8>, Vec<u8>);

impl Reader {
    fn new(source: Box<dyn Read>, child: Option<Child>) -> Self {
        Self {
            source,
            child,
            buffer: vec![],
            start: 0,
            is_over: false,
            is_started: false,
        }
    }

    pub fn open(name: &str) -> io::Result<Self> {
        Ok(match name {
            "-" | "/dev/stdin" => Self::new(Box::new(io::stdin()), None),
            _ => {
                let file = File::open(crate::path(name))?;
                Self::new(Box::new(file), None)
            }
        })
    }

    pub fn run(command: &str) -> io::Result<Self> {
        let mut child = shell(command).stdout(Stdio::piped()).spawn()?;
        let output = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        Ok(Self::new(Box::new(output), Some(child)))
    }

    /// Whether there is more.
    fn fill(&mut self) -> io::Result<bool> {
        if self.is_over {
            return Ok(false);
        }
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        let length = self.buffer.len();
        self.buffer
            .resize(length + length.clamp(1 << 16, 1 << 24), 0);
        let read = loop {
            match self.source.read(&mut self.buffer[length..]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // The one that writes has closed: on Windows it is an error.
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => break Ok(0),
                result => break result,
            }
        };
        self.buffer
            .truncate(length + read.as_ref().copied().unwrap_or(0));
        self.is_over = read? == 0;
        Ok(!self.is_over)
    }

    pub fn record(&mut self, ending: &Ending) -> io::Result<Option<Record>> {
        if let Ending::Paragraph = ending {
            // Those before the first one do not count.
            loop {
                let rest = &self.buffer[self.start..];
                let blank = rest.iter().take_while(|byte| **byte == b'\n').count();
                self.start += blank;
                if self.start < self.buffer.len() || !self.fill()? {
                    break;
                }
            }
        }
        // What has already been looked at.
        let mut seen = 0;
        loop {
            let rest = &self.buffer[self.start..];
            let found = match ending {
                Ending::Char(end) => {
                    let at = rest[seen..].iter().position(|byte| byte == end);
                    at.map(|at| seen + at..seen + at + 1)
                }
                Ending::Paragraph => {
                    let from = seen.saturating_sub(1);
                    let at = rest[from..].windows(2).position(|pair| pair == b"\n\n");
                    at.map(|at| {
                        let blank = rest[from + at..].iter().take_while(|byte| **byte == b'\n');
                        from + at..from + at + blank.count()
                    })
                }
                Ending::Pattern(pattern) => first(pattern, rest, !self.is_started),
            };
            // One that reaches the end of what has been read could be longer.
            let is_whole = |end: usize| matches!(ending, Ending::Char(_)) || end < rest.len();
            if let Some(found) = found
                && (self.is_over || is_whole(found.end))
            {
                let record = rest[..found.start].to_vec();
                let end = rest[found.clone()].to_vec();
                self.start += found.end;
                self.is_started = true;
                return Ok(Some((record, end)));
            }
            seen = rest.len();
            if self.fill()? {
                continue;
            }
            let rest = &self.buffer[self.start..];
            if let Ending::Pattern(pattern) = ending
                && first(pattern, rest, !self.is_started).is_some()
            {
                continue;
            }
            if rest.is_empty() {
                return Ok(None);
            }
            let (record, end) = match ending {
                Ending::Paragraph if rest.ends_with(b"\n") => rest.split_at(rest.len() - 1),
                _ => (rest, &[][..]),
            };
            let record = (record.to_vec(), end.to_vec());
            self.start = self.buffer.len();
            return Ok(Some(record));
        }
    }

    fn close(mut self) -> io::Result<i32> {
        // Without its output, whoever is writing in it ends.
        drop(self.source);
        match &mut self.child {
            Some(child) => child.wait().map(code),
            None => Ok(0),
        }
    }
}

/// The first match that is not empty, in bytes that may not be UTF-8.
///
/// The expressions that start with `^` are only for the start of the file.
fn first(pattern: &Pattern, bytes: &[u8], is_start: bool) -> Option<std::ops::Range<usize>> {
    // The records are usually short: that way not everything is looked at for each one.
    const SHORT: usize = 2048;
    if bytes.len() > SHORT
        && let Some(found) = first(pattern, &bytes[..SHORT], is_start)
        && found.end < SHORT - 4
    {
        return Some(found);
    }
    let mut text = super::value::decode(bytes);
    let mut from = 0;
    if !is_start {
        text.to_mut().insert(0, '\0');
        from = 1;
    }
    let before = from;
    loop {
        let found = pattern.find(&text, from)?;
        if !found.is_empty() {
            let length = |text: &str| super::value::encode(text).len();
            let start = length(&text[before..found.start]);
            return Some(start..start + length(&text[found]));
        }
        from = found.end + text[found.end..].chars().next()?.len_utf8();
    }
}

pub fn code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

/// The commands of the programs are for `sh`. Where there is none, for the one of the system.
pub fn shell(command: &str) -> Command {
    let mut shell = Command::new("sh");
    shell.arg("-c").arg(command);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let path = std::env::var_os("PATH").unwrap_or_default();
        if !std::env::split_paths(&path).any(|folder| folder.join("sh.exe").is_file()) {
            shell = Command::new("cmd");
            shell.raw_arg("/d /s /c \"").raw_arg(command).raw_arg("\"");
        }
    }
    shell
}

enum Target {
    File(BufWriter<File>),
    Command(BufWriter<std::process::ChildStdin>, Child),
    Output,
    Errors,
}

pub struct Files {
    readers: HashMap<(Rc<str>, bool), Reader>,
    writers: HashMap<Rc<str>, Target>,
    output: BufWriter<Box<dyn Write>>,
    is_console: bool,
}

/// Nobody is reading any more, as in `awk … | head -1`: it ends without saying anything.
fn check(result: io::Result<()>) -> Result<(), String> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => std::process::exit(2),
        #[cfg(windows)]
        Err(error) if matches!(error.raw_os_error(), Some(109 | 232)) => std::process::exit(2),
        result => result.map_err(|error| format!("write error: {error}")),
    }
}

impl Files {
    pub fn new() -> Self {
        Self {
            readers: HashMap::new(),
            writers: HashMap::new(),
            output: BufWriter::with_capacity(1 << 16, crate::output()),
            is_console: io::stdout().is_terminal(),
        }
    }

    pub fn reader(&mut self, name: &Rc<str>, is_command: bool) -> io::Result<&mut Reader> {
        let key = (name.clone(), is_command);
        if !self.readers.contains_key(&key) {
            let reader = if is_command {
                // What it writes comes after what has been written until now.
                let _ = self.flush_all();
                Reader::run(name)?
            } else {
                Reader::open(name)?
            };
            self.readers.insert(key.clone(), reader);
        }
        self.readers
            .get_mut(&key)
            .ok_or(io::ErrorKind::NotFound.into())
    }

    pub fn print(&mut self, bytes: &[u8]) -> Result<(), String> {
        let written = self.output.write_all(bytes);
        let flushed = if self.is_console {
            self.output.flush()
        } else {
            Ok(())
        };
        check(written.and(flushed))
    }

    pub fn write(&mut self, kind: Kind, name: &Rc<str>, bytes: &[u8]) -> Result<(), String> {
        if !self.writers.contains_key(name) {
            let failed = |error: io::Error| {
                format!("cannot redirect to '{name}': {}", crate::reason(&error))
            };
            let target = self.open(kind, name).map_err(failed)?;
            self.writers.insert(name.clone(), target);
        }
        let result = match self.writers.get_mut(name) {
            Some(Target::File(file)) => file.write_all(bytes),
            // It may have ended before reading everything.
            Some(Target::Command(input, _)) => {
                let _ = input.write_all(bytes);
                Ok(())
            }
            Some(Target::Errors) => self
                .output
                .flush()
                .and_then(|()| io::stderr().write_all(bytes)),
            _ => return self.print(bytes),
        };
        result.map_err(|error| format!("cannot write to '{name}': {}", crate::reason(&error)))
    }

    fn open(&mut self, kind: Kind, name: &str) -> io::Result<Target> {
        if kind == Kind::Command {
            let _ = self.flush_all();
            let mut child = shell(name).stdin(Stdio::piped()).spawn()?;
            let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
            return Ok(Target::Command(BufWriter::new(input), child));
        }
        Ok(match name {
            "/dev/stdout" | "-" => Target::Output,
            "/dev/stderr" => Target::Errors,
            _ => {
                let mut options = OpenOptions::new();
                match kind {
                    Kind::Append => options.append(true),
                    _ => options.write(true).truncate(true),
                };
                Target::File(BufWriter::new(
                    options.create(true).open(crate::path(name))?,
                ))
            }
        })
    }

    /// -1 if it was not open.
    pub fn close(&mut self, name: &str) -> i32 {
        let mut result = -1;
        if let Some(target) = self.writers.remove(name) {
            result = self.close_writer(target);
        }
        for is_command in [false, true] {
            if let Some(reader) = self.readers.remove(&(name.into(), is_command)) {
                result = reader.close().unwrap_or(-1);
            }
        }
        result
    }

    fn close_writer(&mut self, target: Target) -> i32 {
        match target {
            Target::File(mut file) => file.flush().map_or(-1, |()| 0),
            Target::Command(input, mut child) => {
                let _ = self.output.flush();
                drop(input);
                child.wait().map_or(-1, code)
            }
            Target::Output | Target::Errors => 0,
        }
    }

    /// Whether there is one with that name.
    pub fn flush(&mut self, name: &str) -> bool {
        match self.writers.get_mut(name) {
            Some(Target::File(file)) => file.flush().is_ok(),
            Some(Target::Command(input, _)) => input.flush().is_ok(),
            Some(_) => self.output.flush().is_ok(),
            None => false,
        }
    }

    pub fn flush_all(&mut self) -> Result<(), String> {
        for target in self.writers.values_mut() {
            let _ = match target {
                Target::File(file) => file.flush(),
                Target::Command(input, _) => input.flush(),
                _ => Ok(()),
            };
        }
        check(self.output.flush())
    }

    pub fn close_all(&mut self) {
        let _ = self.flush_all();
        let names: Vec<_> = self.writers.keys().cloned().collect();
        for name in names {
            if let Some(target) = self.writers.remove(&name) {
                self.close_writer(target);
            }
        }
        for (_, reader) in self.readers.drain() {
            let _ = reader.close();
        }
    }
}
