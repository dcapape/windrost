//! `findstr`: looks for text, or for its simple expressions, in files.

use ordenes::line::{Line, Output, explain};
use ordenes::words::{expand, has_wildcards, matches, name, split};
use ordenes::{Failure, Result, failure};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

const SWITCHES: [&str; 18] = [
    "b", "e", "l", "r", "s", "i", "x", "v", "n", "m", "offline", "off", "o", "p", "f=", "a=", "c=",
    "g=",
];

/// One character of an expression.
#[derive(Debug, PartialEq)]
enum One {
    Is(char),
    Any,
    Set(bool, Vec<(char, char)>),
}

#[derive(Debug, PartialEq)]
enum Piece {
    One(One),
    /// Any number of times, even none.
    Many(One),
    LineStart,
    LineEnd,
    WordStart,
    WordEnd,
}

impl One {
    fn fits(&self, c: char) -> bool {
        match self {
            Self::Is(wanted) => *wanted == c,
            Self::Any => true,
            Self::Set(negated, ranges) => {
                ranges.iter().any(|(from, to)| (*from..=*to).contains(&c)) != *negated
            }
        }
    }
}

fn compile(text: &str) -> Vec<Piece> {
    let letters: Vec<char> = text.chars().collect();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut at = 0;
    while at < letters.len() {
        let c = letters[at];
        at += 1;
        let one = match c {
            '^' if at == 1 => {
                pieces.push(Piece::LineStart);
                continue;
            }
            '$' if at == letters.len() => {
                pieces.push(Piece::LineEnd);
                continue;
            }
            '*' => match pieces.pop() {
                Some(Piece::One(one)) => {
                    pieces.push(Piece::Many(one));
                    continue;
                }
                before => {
                    // There is nothing to repeat.
                    pieces.extend(before);
                    One::Is('*')
                }
            },
            '.' => One::Any,
            '\\' if at < letters.len() => {
                at += 1;
                match letters[at - 1] {
                    '<' => {
                        pieces.push(Piece::WordStart);
                        continue;
                    }
                    '>' => {
                        pieces.push(Piece::WordEnd);
                        continue;
                    }
                    c => One::Is(c),
                }
            }
            '[' => match set(&letters[at..]) {
                Some((set, length)) => {
                    at += length;
                    set
                }
                None => One::Is('['),
            },
            c => One::Is(c),
        };
        pieces.push(Piece::One(one));
    }
    pieces
}

/// What is between brackets, and how much it takes with the last one.
fn set(letters: &[char]) -> Option<(One, usize)> {
    let negated = letters.first() == Some(&'^');
    let start = negated as usize;
    // The first one can be the bracket itself.
    let end = start + 1 + letters.get(start + 1..)?.iter().position(|&c| c == ']')?;
    let mut inside = letters[start..end].iter().copied().peekable();
    let mut ranges = Vec::new();
    while let Some(mut from) = inside.next() {
        if from == '\\' {
            from = inside.next().unwrap_or('\\');
        }
        let mut rest = inside.clone();
        match (rest.next(), rest.next()) {
            (Some('-'), Some(to)) => {
                ranges.push((from.min(to), from.max(to)));
                inside = rest;
            }
            _ => ranges.push((from, from)),
        }
    }
    Some((One::Set(negated, ranges), end + 1))
}

/// Whether it fits there and, if it does, where it ends.
fn fits(pieces: &[Piece], line: &[char], mut at: usize, to_end: bool) -> bool {
    let is_word = |at: Option<usize>| {
        let c = at.and_then(|at| line.get(at));
        c.is_some_and(|c| c.is_alphanumeric() || *c == '_')
    };
    for (index, piece) in pieces.iter().enumerate() {
        let fine = match piece {
            Piece::One(one) => {
                at += 1;
                line.get(at - 1).is_some_and(|&c| one.fits(c))
            }
            Piece::Many(one) => {
                let count = line[at..].iter().take_while(|&&c| one.fits(c)).count();
                let rest = &pieces[index + 1..];
                return (0..=count)
                    .rev()
                    .any(|count| fits(rest, line, at + count, to_end));
            }
            Piece::LineStart => at == 0,
            Piece::LineEnd => at == line.len(),
            Piece::WordStart => is_word(Some(at)) && !is_word(at.checked_sub(1)),
            Piece::WordEnd => !is_word(Some(at)) && is_word(at.checked_sub(1)),
        };
        if !fine {
            return false;
        }
    }
    !to_end || at == line.len()
}

enum Wanted {
    Text(String),
    Expression(Vec<Piece>),
}

struct Search {
    wanted: Vec<Wanted>,
    ignore_case: bool,
    at_start: bool,
    at_end: bool,
}

impl Search {
    fn new(texts: &[String], expressions: bool, line: &Line) -> Self {
        let ignore_case = line.has("i");
        let prepare = |text: &String| {
            let text = match ignore_case {
                true => text.to_lowercase(),
                false => text.clone(),
            };
            match expressions {
                true => Wanted::Expression(compile(&text)),
                // A backslash can be written double.
                false => Wanted::Text(text.replace("\\\\", "\\").replace("\\\"", "\"")),
            }
        };
        Self {
            wanted: texts.iter().map(prepare).collect(),
            ignore_case,
            at_start: line.has("b") || line.has("x"),
            at_end: line.has("e") || line.has("x"),
        }
    }

    fn finds(&self, line: &str) -> bool {
        let lower;
        let line = match self.ignore_case {
            true => {
                lower = line.to_lowercase();
                &lower
            }
            false => line,
        };
        let mut letters = None;
        self.wanted.iter().any(|wanted| match wanted {
            Wanted::Text(text) => match (self.at_start, self.at_end) {
                (true, true) => line == text,
                (true, false) => line.starts_with(text),
                (false, true) => line.ends_with(text),
                _ => line.contains(text.as_str()),
            },
            Wanted::Expression(pieces) => {
                let letters = letters.get_or_insert_with(|| line.chars().collect::<Vec<_>>());
                let last = if self.at_start { 0 } else { letters.len() };
                (0..=last).any(|at| fits(pieces, letters, at, self.at_end))
            }
        })
    }
}

/// Whether it has one of the characters of the expressions, without a backslash.
fn is_expression(text: &str) -> bool {
    let mut letters = text.chars();
    while let Some(c) = letters.next() {
        match c {
            '\\' => match letters.next() {
                Some('<' | '>') => return true,
                _ => continue,
            },
            '.' | '*' | '^' | '$' | '[' => return true,
            _ => {}
        }
    }
    false
}

fn complain(text: &str) {
    let _ = write!(io::stderr(), "FINDSTR: {text}\r\n");
}

/// The lines of a list, from a file or, with `/`, from the input.
fn list(path: &str) -> Result<Vec<String>> {
    let mut data = Vec::new();
    let read = match path {
        "/" => io::stdin().read_to_end(&mut data),
        _ => File::open(path).and_then(|mut file| file.read_to_end(&mut data)),
    };
    read.map_err(|_| failure(2, format!("FINDSTR: Cannot open {path}")))?;
    let text = String::from_utf8_lossy(&data);
    Ok(text.lines().map(str::to_owned).collect())
}

/// The files with that name in a folder and those inside it.
fn below(folder: &Path, pattern: &str, found: &mut Vec<PathBuf>) {
    let Ok(entries) = ordenes::words::children(&folder.to_string_lossy()) else {
        return;
    };
    let mut folders = Vec::new();
    for entry in entries {
        let kind = entry.file_type();
        let path = folder.join(entry.file_name());
        match kind {
            Ok(kind) if kind.is_dir() => folders.push(path),
            Ok(kind) if kind.is_symlink() && path.is_dir() => {}
            _ if matches(pattern, &name(&path)) => found.push(path),
            _ => {}
        }
    }
    for folder in folders {
        below(&folder, pattern, found);
    }
}

struct Show {
    names: bool,
    only_names: bool,
    numbers: bool,
    offsets: bool,
    opposite: bool,
    skip_binary: bool,
}

/// Searches in one place. Returns whether there was something.
fn search(
    from: &mut dyn BufRead,
    title: &str,
    search: &Search,
    show: &Show,
    output: &mut Output,
) -> io::Result<bool> {
    let (mut found, mut number, mut offset) = (false, 0_u64, 0_u64);
    let mut line = Vec::new();
    loop {
        line.clear();
        let length = from.read_until(b'\n', &mut line)?;
        if length == 0 {
            return Ok(found);
        }
        number += 1;
        let has_end = line.ends_with(b"\n");
        if has_end {
            line.pop();
            if line.ends_with(b"\r") {
                line.pop();
            }
        }
        if search.finds(&String::from_utf8_lossy(&line)) != show.opposite {
            found = true;
            if show.only_names {
                output.line(title);
                return Ok(true);
            }
            if show.names {
                output.bytes(format!("{title}:").as_bytes());
            }
            if show.numbers {
                output.bytes(format!("{number}:").as_bytes());
            }
            if show.offsets {
                output.bytes(format!("{offset}:").as_bytes());
            }
            output.bytes(&line);
            output.bytes(b"\r\n");
        }
        offset += length as u64;
    }
}

fn is_binary(path: &Path) -> bool {
    let mut start = [0; 4096];
    let read = File::open(path).and_then(|mut file| file.read(&mut start));
    let start = &start[..read.unwrap_or(0)];
    let is_text = |&byte: &u8| byte >= 0x20 || (7..=13).contains(&byte) || byte == 0x1B;
    !start.iter().all(is_text)
}

fn bad(text: &str) -> Failure {
    failure(2, format!("FINDSTR: {text}"))
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let known: Vec<&str> = SWITCHES.into_iter().chain(["d="]).collect();
    // `-` also works, but it may be the start of a text.
    let is_dash = |one: &&String| one.starts_with('-');
    let dash = arguments.first().filter(is_dash).is_some();
    let mut line = Line::parse(arguments, &known, dash, |one| {
        bad(&format!("{one} ignored or incomplete"))
    })?;
    let mut texts: Vec<String> = line.values("c").map(str::to_owned).collect();
    let mut expressions = false;
    for path in line.values("g") {
        let more: Vec<_> = list(path)?
            .into_iter()
            .filter(|one| !one.is_empty())
            .collect();
        expressions = texts.is_empty() && more.first().is_some_and(|one| is_expression(one));
        texts.extend(more);
    }
    if !line.has("c") && !line.has("g") {
        if line.rest.is_empty() {
            return Err(bad("Bad command line"));
        }
        let all = line.rest.remove(0);
        texts = all
            .split(' ')
            .filter(|one| !one.is_empty())
            .map(str::to_owned)
            .collect();
        expressions = texts.first().is_some_and(|one| is_expression(one));
    }
    if texts.is_empty() {
        return Err(bad("No search strings"));
    }
    expressions = !line.has("l") && (expressions || line.has("r"));
    let wanted = Search::new(&texts, expressions, &line);

    let mut patterns = line.rest.clone();
    for path in line.values("f") {
        patterns.extend(list(path)?);
    }
    let is_many = patterns.len() > 1
        || line.has("s")
        || line.has("f")
        || patterns.iter().any(|one| has_wildcards(one));
    let show = Show {
        names: is_many,
        only_names: line.has("m"),
        numbers: line.has("n"),
        offsets: line.has("o"),
        opposite: line.has("v"),
        skip_binary: line.has("p"),
    };
    let mut output = Output::new();
    if patterns.is_empty() && !line.has("s") {
        let mut input = io::stdin().lock();
        let found = search(&mut input, "(standard input)", &wanted, &show, &mut output);
        return Ok(!found? as u8);
    }
    let start = std::env::current_dir()?;
    let folders: Vec<Option<&str>> = match line.value("d") {
        Some(list) => list
            .split(';')
            .filter(|one| !one.is_empty())
            .map(Some)
            .collect(),
        None => vec![None],
    };
    let mut any = false;
    for folder in folders {
        if let Some(folder) = folder {
            if std::env::set_current_dir(start.join(folder)).is_err() {
                complain(&format!("Cannot open {folder}"));
                continue;
            }
            output.line(&format!("  {folder}:"));
        }
        for pattern in &patterns {
            let pattern = pattern.replace('/', "\\");
            let mut files = Vec::new();
            match line.has("s") {
                true => {
                    let (folder, name) = split(&pattern);
                    below(Path::new(folder), name, &mut files);
                }
                false => files = expand(&pattern),
            }
            files.retain(|path| !path.is_dir());
            if files.is_empty() && !line.has("s") {
                complain(&format!("Cannot open {pattern}"));
            }
            for path in files {
                if show.skip_binary && is_binary(&path) {
                    continue;
                }
                let title = path.display().to_string();
                let found = File::open(&path).and_then(|file| {
                    let mut file = BufReader::with_capacity(1 << 16, file);
                    search(&mut file, &title, &wanted, &show, &mut output)
                });
                match found {
                    Ok(found) => any |= found,
                    Err(error) => {
                        complain(&format!("Cannot open {title}: {}", explain(&error)));
                    }
                }
            }
        }
        std::env::set_current_dir(&start)?;
    }
    Ok(!any as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finds(expression: &str, line: &str) -> bool {
        let letters: Vec<char> = line.chars().collect();
        let pieces = compile(expression);
        (0..=letters.len()).any(|at| fits(&pieces, &letters, at, false))
    }

    #[test]
    fn expressions() {
        assert!(finds("^ab*c$", "ac") && finds("^ab*c$", "abbbc"));
        assert!(!finds("^ab*c$", "abd") && !finds("^b", "ab"));
        assert!(finds("[0-9][0-9]*", "x42") && !finds("[^0-9]", "42"));
        assert!(finds("a.c", "abc") && !finds("a\\.c", "abc") && finds("a\\.c", "a.c"));
        assert!(finds("\\<one\\>", "is one, yes") && !finds("\\<one\\>", "phones"));
        assert!(finds("one\\>", "phone") && !finds("\\<one", "phone"));
        assert!(finds("[]a]", "]") && finds("*x", "a*x") && finds(".*", ""));
    }

    #[test]
    fn text_or_expression() {
        assert!(is_expression("51.4") && is_expression("^a") && is_expression("\\<a"));
        assert!(!is_expression("hola") && !is_expression("a\\.b"));
    }
}
