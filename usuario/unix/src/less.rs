//! `less`: a text, screen by screen.

use std::io::{self, IsTerminal, Write};

use crate::args::{self, Known, Takes};
use crate::console::{self, Key, Keys};
use crate::pattern::Pattern;

const OPTIONS: &[Known] = &[
    ('F', "quit-if-one-screen", Takes::Nothing),
    ('i', "ignore-case", Takes::Nothing),
    ('I', "IGNORE-CASE", Takes::Nothing),
    ('N', "LINE-NUMBERS", Takes::Nothing),
    ('S', "chop-long-lines", Takes::Nothing),
    ('X', "no-init", Takes::Nothing),
    ('p', "pattern", Takes::Value),
    ('h', "help", Takes::Nothing),
    ('?', "?", Takes::Nothing),
    // Those that do not change anything here.
    ('R', "RAW-CONTROL-CHARS", Takes::Nothing),
    ('r', "raw-control-chars", Takes::Nothing),
    ('K', "quit-on-intr", Takes::Nothing),
    ('M', "LONG-PROMPT", Takes::Nothing),
    ('m', "long-prompt", Takes::Nothing),
    ('E', "QUIT-AT-EOF", Takes::Nothing),
    ('e', "quit-at-eof", Takes::Nothing),
    ('Q', "QUIET", Takes::Nothing),
    ('q', "quiet", Takes::Nothing),
    ('f', "force", Takes::Nothing),
    ('s', "squeeze-blank-lines", Takes::Nothing),
    ('g', "hilite-search", Takes::Nothing),
    ('x', "tabs", Takes::Value),
    ('P', "prompt", Takes::Value),
];

const HELP: &str = "\
Usage: less [option ...] [file ...]
  -F  do not wait if it fits on the screen       -N  number the lines
  -S  cut the long lines, without folding them   -X  leave the text on the screen
  -i  search without looking at the case         -p text  start there
Keys:
  space, f, Page Down   next screen      b, Page Up   previous screen
  Enter, j, down        next line        k, y, up     previous line
  d, u                  half a screen    g, G         the start and the end
  /text, ?text          search           n, N         the next one and the previous one
  left, right           move the cut lines            q            leave
";

struct Pager {
    lines: Vec<String>,
    /// Those that fit, without the one of the keys.
    rows: usize,
    columns: usize,
    top: usize,
    left: usize,
    numbers: bool,
    cut: bool,
    ignore_case: bool,
    search: Option<Pattern>,
    is_back: bool,
    message: String,
}

pub fn main(name: &str, args: Vec<String>) -> i32 {
    // `git` puts there the ones it wants, sometimes without the hyphen.
    let variable = std::env::var("LESS").unwrap_or_default();
    let mut all: Vec<String> = variable
        .split_whitespace()
        .map(|part| {
            if part.starts_with('-') {
                part.into()
            } else {
                format!("-{part}")
            }
        })
        .collect();
    let mut start = None;
    for arg in args {
        // `+G`, `+/text` or `+12`.
        match arg.strip_prefix('+') {
            Some(place) => start = Some(place.to_owned()),
            None => all.push(arg),
        }
    }
    let parsed = match args::parse(OPTIONS, all) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{name}: {error}");
            return 1;
        }
    };
    if parsed.has('h') || parsed.has('?') {
        crate::say(HELP);
        return 0;
    }
    let mut names = parsed.operands.clone();
    if names.is_empty() {
        if io::stdin().is_terminal() {
            eprintln!("Missing filename (\"less --help\" for help)");
            return 1;
        }
        names.push("-".into());
    }
    let is_console = io::stdout().is_terminal();
    let (mut data, mut code) = (vec![], 0);
    for name in &names {
        match crate::read(name) {
            Ok(text) => {
                if names.len() > 1 && is_console {
                    data.extend(format!("::: {name}\n").bytes());
                }
                data.extend(text);
            }
            Err(error) => {
                eprintln!("{name}: {}", crate::reason(&error));
                code = 1;
            }
        }
    }
    let plain = || {
        let mut output = crate::output();
        i32::from(
            output
                .write_all(&data)
                .and_then(|()| output.flush())
                .is_err(),
        ) | code
    };
    if !is_console {
        return plain();
    }
    let Ok(keys) = Keys::open() else {
        return plain();
    };
    let (columns, rows) = console::size();
    let text = String::from_utf8_lossy(&data);
    let mut pager = Pager {
        lines: text.lines().map(expand).collect(),
        rows: rows.saturating_sub(1).max(1),
        columns: columns.max(1),
        top: 0,
        left: 0,
        numbers: parsed.has('N'),
        cut: parsed.has('S'),
        ignore_case: parsed.has('i') || parsed.has('I'),
        search: None,
        is_back: false,
        message: String::new(),
    };
    if parsed.has('F') && pager.height(0, pager.lines.len()) <= pager.rows {
        return plain();
    }
    if let Some(text) = parsed.value('p') {
        pager.look_for(text, false);
    }
    match start.as_deref() {
        Some("G") => pager.top = pager.last(),
        Some(place) => match place.strip_prefix('/') {
            Some(text) => pager.look_for(text, false),
            None => pager.top = place.parse::<usize>().unwrap_or(1).saturating_sub(1),
        },
        None => {}
    }
    let result = pager.run(keys, !parsed.has('X'));
    i32::from(result.is_err()) | code
}

/// Without tabs, and with the control characters seen, except those that give color.
fn expand(line: &str) -> String {
    let mut all = String::with_capacity(line.len());
    let mut column = 0;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if let Some(length) = color(rest) {
            all.push_str(&rest[..length]);
            rest = &rest[length..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '\t' => {
                let blanks = 8 - column % 8;
                all.extend(std::iter::repeat_n(' ', blanks));
                column += blanks;
            }
            '\0'..='\x1F' => {
                all.extend(['^', char::from(c as u8 + b'@')]);
                column += 2;
            }
            _ => {
                all.push(c);
                column += 1;
            }
        }
    }
    all
}

/// How much a sequence of color takes, if there is one there.
fn color(text: &str) -> Option<usize> {
    let inner = text.strip_prefix("\x1B[")?;
    let end = inner.find(|c: char| !c.is_ascii_digit() && c != ';')?;
    matches!(inner.as_bytes()[end], b'm' | b'K').then_some(end + 3)
}

/// Without the colors, to search and to measure.
fn plain(line: &str) -> String {
    let mut all = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let length = color(rest).unwrap_or_else(|| {
            all.push(c);
            c.len_utf8()
        });
        rest = &rest[length..];
    }
    all
}

impl Pager {
    fn margin(&self) -> usize {
        if self.numbers { 8 } else { 0 }
    }

    /// The rows that some lines take.
    fn height(&self, from: usize, to: usize) -> usize {
        let width = self.columns.saturating_sub(self.margin()).max(1);
        let lines = &self.lines[from.min(self.lines.len())..to.min(self.lines.len())];
        let one = |line: &String| match self.cut {
            true => 1,
            false => plain(line).chars().count().div_ceil(width).max(1),
        };
        lines.iter().map(one).sum()
    }

    /// The first line of the last screen.
    fn last(&self) -> usize {
        let (mut top, mut used) = (self.lines.len(), 0);
        while top > 0 {
            used += self.height(top - 1, top);
            if used > self.rows {
                break;
            }
            top -= 1;
        }
        top.min(self.lines.len().saturating_sub(1))
    }

    fn look_for(&mut self, text: &str, is_back: bool) {
        self.is_back = is_back;
        if !text.is_empty() {
            match Pattern::extended(text, self.ignore_case) {
                Ok(pattern) => self.search = Some(pattern),
                Err(_) => {
                    self.message = "Invalid pattern".into();
                    return;
                }
            }
        }
        self.go(is_back, false);
    }

    /// To the next line where it is. The current one only counts when it is a new search.
    fn go(&mut self, is_back: bool, is_next: bool) {
        let Some(pattern) = &self.search else {
            self.message = "No previous regular expression".into();
            return;
        };
        let has = |index: &usize| pattern.is_match(&plain(&self.lines[*index]));
        let found = if is_back {
            (0..self.top).rev().find(has)
        } else {
            (self.top + usize::from(is_next)..self.lines.len()).find(has)
        };
        match found {
            Some(line) => self.top = line,
            None => self.message = "Pattern not found".into(),
        }
    }

    fn draw(&mut self, output: &mut dyn Write) -> io::Result<()> {
        let mut screen = String::from("\x1B[?25l\x1B[H");
        let width = self.columns.saturating_sub(self.margin()).max(1);
        let (mut used, mut at) = (0, self.top);
        while used < self.rows {
            screen.push_str("\x1B[m\x1B[K");
            let Some(line) = self.lines.get(at) else {
                screen.push_str("~\r\n");
                used += 1;
                continue;
            };
            let margin = if self.numbers {
                format!("{:7} ", at + 1)
            } else {
                String::new()
            };
            for (index, row) in self.fold(line, width).iter().enumerate() {
                if used == self.rows {
                    break;
                }
                if index == 0 {
                    screen.push_str(&margin);
                } else {
                    screen.push_str("\x1B[K");
                    screen.push_str(&" ".repeat(margin.len()));
                }
                screen.push_str(row);
                screen.push_str("\r\n");
                used += 1;
            }
            at += 1;
        }
        screen.push_str("\x1B[m\x1B[K");
        let is_end = at >= self.lines.len();
        let message = std::mem::take(&mut self.message);
        match (message.is_empty(), is_end) {
            (false, _) => screen.push_str(&format!("\x1B[7m{message}\x1B[m")),
            (_, true) => screen.push_str("\x1B[7m(END)\x1B[m"),
            _ => screen.push(':'),
        }
        screen.push_str("\x1B[?25h");
        output.write_all(screen.as_bytes())?;
        output.flush()
    }

    /// The rows of a line, with what is being searched for highlighted.
    fn fold(&self, line: &str, width: usize) -> Vec<String> {
        let text = plain(line);
        let found = self
            .search
            .as_ref()
            .map(|pattern| pattern.all(&text))
            .unwrap_or_default();
        let is_found = |at: usize| found.iter().any(|found| found.contains(&at));
        let (mut rows, mut row, mut column) = (vec![], String::new(), 0);
        let (mut rest, mut at, mut is_marked) = (line, 0, false);
        while let Some(c) = rest.chars().next() {
            if let Some(length) = color(rest) {
                row.push_str(&rest[..length]);
                rest = &rest[length..];
                continue;
            }
            rest = &rest[c.len_utf8()..];
            let is_hidden = self.cut && (column < self.left || column >= self.left + width);
            if !is_hidden {
                if !self.cut && column == width {
                    rows.push(std::mem::take(&mut row));
                    column = 0;
                }
                if is_found(at) != is_marked {
                    is_marked = !is_marked;
                    row.push_str(if is_marked { "\x1B[7m" } else { "\x1B[27m" });
                }
                row.push(c);
            }
            column += 1;
            at += c.len_utf8();
        }
        if is_marked {
            row.push_str("\x1B[27m");
        }
        rows.push(row);
        rows
    }

    /// What is typed after `/`.
    fn ask(
        &self,
        mark: char,
        keys: &mut Keys,
        output: &mut dyn Write,
    ) -> io::Result<Option<String>> {
        let mut text = String::new();
        loop {
            write!(output, "\r\x1B[K{mark}{text}")?;
            output.flush()?;
            match keys.next()? {
                Key::Char('\r' | '\n') => return Ok(Some(text)),
                Key::Char('\x1B' | '\x03') => return Ok(None),
                Key::Char('\x08' | '\x7F') => {
                    if text.pop().is_none() {
                        return Ok(None);
                    }
                }
                Key::Char(c) if !c.is_control() => text.push(c),
                _ => {}
            }
        }
    }

    fn run(&mut self, mut keys: Keys, is_apart: bool) -> io::Result<()> {
        let mut output = crate::output();
        output.write_all(if is_apart { b"\x1B[?1049h" } else { b"\x1B[2J" })?;
        let result = self.read(&mut keys, &mut output);
        output.write_all(if is_apart {
            b"\x1B[?1049l"
        } else {
            b"\r\x1B[K"
        })?;
        output.flush()?;
        result
    }

    fn read(&mut self, keys: &mut Keys, output: &mut dyn Write) -> io::Result<()> {
        let mut number = String::new();
        loop {
            self.top = self.top.min(self.lines.len().saturating_sub(1));
            self.draw(output)?;
            let key = keys.next()?;
            if let Key::Char(digit @ '0'..='9') = key {
                number.push(digit);
                self.message = format!(":{number}");
                continue;
            }
            let typed = std::mem::take(&mut number).parse::<usize>().ok();
            let count = typed.unwrap_or(1);
            let half = typed.unwrap_or(self.rows / 2);
            match key {
                Key::Char('q' | 'Q' | '\x03') => return Ok(()),
                Key::Char(' ' | 'f' | '\x06') | Key::PageDown => {
                    self.down(typed.unwrap_or(self.rows));
                }
                Key::Char('b' | '\x02') | Key::PageUp => self.up(typed.unwrap_or(self.rows)),
                Key::Char('\r' | '\n' | 'j' | 'e') | Key::Down => self.down(count),
                Key::Char('k' | 'y') | Key::Up => self.up(count),
                Key::Char('d' | '\x04') => self.down(half),
                Key::Char('u' | '\x15') => self.up(half),
                Key::Char('g' | '<') | Key::Home => self.top = count - 1,
                Key::Char('G' | '>') | Key::End => {
                    self.top = typed.map_or_else(|| self.last(), |line| line.saturating_sub(1));
                }
                Key::Right => {
                    self.cut = true;
                    self.left += self.columns / 2;
                }
                Key::Left => self.left = self.left.saturating_sub(self.columns / 2),
                Key::Char(mark @ ('/' | '?')) => {
                    if let Some(text) = self.ask(mark, keys, output)? {
                        self.look_for(&text, mark == '?');
                    }
                }
                Key::Char('n') => self.go(self.is_back, true),
                Key::Char('N') => self.go(!self.is_back, true),
                Key::Char('h' | 'H') => {
                    self.message = "space, b, j, k, d, u, g, G, /text, n, N, q".into();
                }
                Key::Char(_) => {
                    (self.columns, self.rows) = console::size();
                    self.rows = self.rows.saturating_sub(1).max(1);
                }
            }
        }
    }

    fn down(&mut self, rows: usize) {
        let mut moved = 0;
        let last = self.last();
        while moved < rows && self.top < last {
            moved += self.height(self.top, self.top + 1);
            self.top += 1;
        }
    }

    fn up(&mut self, rows: usize) {
        let mut moved = 0;
        while moved < rows && self.top > 0 {
            self.top -= 1;
            moved += self.height(self.top, self.top + 1);
        }
    }
}
