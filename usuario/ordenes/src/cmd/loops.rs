//! The kinds of `for`.

use crate::expand::unquoted;
use crate::parse::{Loop, Node, words};
use crate::{Shell, complain, launch};
use ordenes::pages;
use ordenes::words::{children, expand, full, has_wildcards, matches, split};
use std::fs;
use std::path::Path;

/// The options of `for /f`.
struct Format {
    /// Lines that start with this letter do not count.
    comment: Option<char>,
    skip: usize,
    delimiters: String,
    /// Which words are wanted, starting at 1.
    tokens: Vec<usize>,
    /// Everything left after the last one, in another letter.
    rest: bool,
    back_quotes: bool,
}

impl Format {
    fn parse(text: &str) -> Self {
        let mut format = Self {
            comment: Some(';'),
            skip: 0,
            delimiters: " \t".to_owned(),
            tokens: vec![1],
            rest: false,
            back_quotes: false,
        };
        let mut text = unquoted(text).trim_start();
        while !text.is_empty() {
            let lower = text.to_ascii_lowercase();
            // `eol` and `delims` can be a space; `delims`, several letters if it goes at the end.
            let (next, used) = if lower.starts_with("usebackq") {
                format.back_quotes = true;
                ("", 8)
            } else if lower.starts_with("eol=") {
                format.comment = text[4..].chars().next();
                ("", 4 + format.comment.map_or(0, char::len_utf8))
            } else if lower.starts_with("delims=") {
                let value = &text[7..];
                let end = value.find(' ').map_or(value.len(), |end| {
                    // A space only counts as a separator if it is the last thing.
                    if end + 1 == value.len() {
                        value.len()
                    } else {
                        end
                    }
                });
                format.delimiters = value[..end].to_owned();
                ("", 7 + end)
            } else {
                let end = text.find(' ').unwrap_or(text.len());
                (&lower[..end], end)
            };
            if let Some(number) = next.strip_prefix("skip=") {
                format.skip = number.parse().unwrap_or(0);
            } else if let Some(list) = next.strip_prefix("tokens=") {
                format.set_tokens(list);
            }
            text = text[used..].trim_start();
        }
        format
    }

    /// `1,3-5*`.
    fn set_tokens(&mut self, list: &str) {
        self.rest = list.ends_with('*');
        self.tokens.clear();
        for part in list.trim_end_matches('*').split(',') {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            if let (Ok(first), Ok(last)) = (first.parse::<usize>(), last.parse::<usize>()) {
                self.tokens.extend(first..=last.min(first + 31));
            }
        }
        self.tokens.sort_unstable();
        self.tokens.dedup();
    }

    /// What goes in each letter, or nothing if the line does not count.
    fn split(&self, line: &str) -> Option<Vec<String>> {
        let is_delimiter = |c: char| self.delimiters.contains(c);
        let mut left = line.trim_start_matches(is_delimiter);
        if left.is_empty() || self.comment.is_some_and(|c| left.starts_with(c)) {
            return None;
        }
        let mut values = Vec::new();
        let mut found = false;
        let mut number = 0;
        for &wanted in &self.tokens {
            let mut word = "";
            while number < wanted {
                let end = left.find(is_delimiter).unwrap_or(left.len());
                word = &left[..end];
                left = left[end..].trim_start_matches(is_delimiter);
                number += 1;
            }
            found |= !word.is_empty();
            values.push(word.to_owned());
        }
        if self.rest {
            found |= !left.is_empty();
            values.push(left.to_owned());
        }
        found.then_some(values)
    }
}

/// The files or folders that match, with the folder just as it was written.
fn matching(path: &str, folders: bool) -> Vec<String> {
    let (folder, pattern) = split(path);
    if !folders {
        let found = expand(path).into_iter();
        return found.map(|path| path.display().to_string()).collect();
    }
    let entries = children(folder).unwrap_or_default().into_iter();
    let found = entries.filter(|entry| {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        is_folder && matches(pattern, &entry.file_name().to_string_lossy())
    });
    let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
    found
        .map(|entry| format!("{folder}{}", name(entry)))
        .collect()
}

/// A folder and all those inside it.
fn tree(folder: String, all: &mut Vec<String>) {
    let mut inner = Vec::new();
    for entry in children(&folder).unwrap_or_default() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            inner.push(entry.path().display().to_string());
        }
    }
    all.push(folder);
    inner.into_iter().for_each(|folder| tree(folder, all));
}

impl Shell {
    pub fn repeat(
        &mut self,
        kind: Loop,
        options: &str,
        variable: char,
        set: &str,
        body: &Node,
    ) -> i32 {
        let options = self.change(options);
        let set = self.change(set);
        if kind == Loop::Lines {
            return self.repeat_lines(&options, variable, &set, body);
        }
        let mut code = 0;
        let list = words(&set);
        if kind == Loop::Count {
            let number = |index: usize| {
                let word = list.get(index).map_or("0", |word| unquoted(word));
                crate::integer(word).unwrap_or(0)
            };
            let (mut now, step, last) = (number(0), number(1), number(2));
            while if step < 0 { now >= last } else { now <= last } {
                code = self.turn([(variable, now.to_string())], body);
                if self.stopping {
                    break;
                }
                now += step;
            }
            return code;
        }
        let places = match kind {
            Loop::Tree => {
                let mut places = Vec::new();
                tree(full(unquoted(&options)), &mut places);
                places
            }
            _ => vec![String::new()],
        };
        for place in places {
            for word in &list {
                let place = match place.is_empty() || place.ends_with('\\') {
                    true => place.clone(),
                    false => format!("{place}\\"),
                };
                let values = match has_wildcards(word) {
                    true => {
                        let path = format!("{place}{}", word.replace('"', ""));
                        matching(&path, kind == Loop::Folders)
                    }
                    false if place.is_empty() => vec![word.clone()],
                    false => vec![format!("{place}{}", unquoted(word))],
                };
                for value in values {
                    code = self.turn([(variable, value)], body);
                    if self.stopping {
                        return code;
                    }
                }
            }
        }
        code
    }

    /// `for /f`. If there is no valid line, it fails.
    fn repeat_lines(&mut self, options: &str, variable: char, set: &str, body: &Node) -> i32 {
        let format = Format::parse(options);
        let set = set.trim();
        let between = |quote: char| {
            let inside = set.strip_prefix(quote)?.strip_suffix(quote)?;
            Some(inside.to_owned())
        };
        let (command, text) = match format.back_quotes {
            true => (between('`'), between('\'')),
            false => (between('\''), between('"')),
        };
        let mut texts = Vec::new();
        if let Some(command) = command {
            match self.output_of(&command) {
                Ok(output) => texts.push(output),
                Err(error) => {
                    complain(&error);
                    return 1;
                }
            }
        } else if let Some(text) = text {
            texts.push(text);
        } else {
            for file in words(set) {
                let file = unquoted(&file);
                match fs::read(Path::new(file)) {
                    Ok(data) => texts.push(pages::decode(&data).into_owned()),
                    Err(_) => {
                        complain(&format!("El sistema no puede encontrar el archivo {file}."));
                        return 2;
                    }
                }
            }
        }
        let mut code = 1;
        for text in texts {
            for line in text.lines().skip(format.skip) {
                if let Some(values) = format.split(line) {
                    code = self.turn((variable..).zip(values), body);
                    if self.stopping {
                        return code;
                    }
                }
            }
        }
        code
    }

    fn output_of(&self, command: &str) -> Result<String, String> {
        let open = || {
            let own = std::env::current_exe().map_err(|error| error.to_string())?;
            let line = format!("\"{}\" /c {command}", own.display());
            launch::spawn(&own, &line, None).map_err(|error| launch::explain(&error))
        };
        launch::capture(open).map(|(text, _)| text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let format = Format::parse("\"skip=2 tokens=1,3-4* delims=, eol=#\"");
        assert_eq!((format.skip, &format.tokens[..]), (2, &[1, 3, 4][..]));
        assert!(format.rest && format.comment == Some('#') && format.delimiters == ",");
        let format = Format::parse("\"usebackq delims=, \"");
        assert!(format.back_quotes && format.delimiters == ", ");
    }
}
