//! The regular expressions of Unix, which look for the longest match.

use std::ops::Range;

use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::meta;
use regex_automata::util::captures::Captures;
use regex_automata::util::syntax;
use regex_automata::{Anchored, Input, MatchKind};
use std::cell::RefCell;

pub struct Pattern {
    regex: meta::Regex,
    /// Only for those with alternatives: `regex` stops at the first one that serves.
    longest: Option<(DFA, RefCell<Cache>)>,
}

impl Pattern {
    /// From an extended expression, those of `awk`.
    pub fn extended(text: &str, ignore_case: bool) -> Result<Self, String> {
        let translated = translate(text);
        let config = || {
            syntax::Config::new()
                .case_insensitive(ignore_case)
                .dot_matches_new_line(true)
        };
        let regex = meta::Builder::new()
            .syntax(config())
            .build(&translated)
            .map_err(|error| format!("invalid regexp: {error}: /{text}/"))?;
        let longest = text.contains('|').then(|| {
            let kind = DFA::config().match_kind(MatchKind::All);
            let dfa = DFA::builder()
                .configure(kind)
                .syntax(config())
                .build(&translated);
            dfa.ok().map(|dfa| {
                let cache = RefCell::new(dfa.create_cache());
                (dfa, cache)
            })
        });
        Ok(Self {
            regex,
            longest: longest.flatten(),
        })
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }

    /// The first one from there on.
    pub fn find(&self, text: &str, from: usize) -> Option<Range<usize>> {
        let found = self.regex.find(Input::new(text).range(from..))?.range();
        let Some((dfa, cache)) = &self.longest else {
            return Some(found);
        };
        let input = Input::new(text)
            .range(found.start..)
            .anchored(Anchored::Yes);
        match dfa.try_search_fwd(&mut cache.borrow_mut(), &input) {
            Ok(Some(end)) => Some(found.start..end.offset().max(found.end)),
            _ => Some(found),
        }
    }

    /// The groups of a match that `find` has given.
    pub fn groups(&self, text: &str, found: &Range<usize>) -> Vec<Option<Range<usize>>> {
        let mut captures = self.regex.create_captures();
        let search = |captures: &mut Captures, end| {
            let input = Input::new(text)
                .range(found.start..end)
                .anchored(Anchored::Yes);
            self.regex.captures(input, captures);
        };
        search(&mut captures, text.len());
        if captures
            .get_match()
            .is_none_or(|all| all.end() != found.end)
        {
            search(&mut captures, found.end);
        }
        let mut groups: Vec<_> = captures
            .iter()
            .map(|span| span.map(|span| span.range()))
            .collect();
        groups[0] = Some(found.clone());
        groups
    }

    /// All the matches, without the empty ones that are stuck to the previous one.
    pub fn all(&self, text: &str) -> Vec<Range<usize>> {
        let (mut all, mut from, mut last) = (vec![], 0, None);
        while from <= text.len() {
            let Some(found) = self.find(text, from) else {
                break;
            };
            let is_empty = found.is_empty();
            if !is_empty || last != Some(found.start) {
                last = Some(found.end);
                all.push(found.clone());
            }
            from = if is_empty {
                found.end + text[found.end..].chars().next().map_or(1, char::len_utf8)
            } else {
                found.end
            };
        }
        all
    }
}

/// From a POSIX extended expression to one of `regex-automata`.
pub fn translate(text: &str) -> String {
    let mut all = String::with_capacity(text.len() + 8);
    // Where the last atom starts, if there is something to repeat, and those of the open groups.
    let mut atom: Option<usize> = None;
    let mut repeated = false;
    let mut groups: Vec<usize> = vec![];
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let start = all.len();
        let repeats = match c {
            '*' | '+' | '?' => Some(c.to_string()),
            '{' => interval(rest).map(|(interval, length)| {
                rest = &rest[length..];
                interval
            }),
            _ => None,
        };
        if let (Some(repeats), Some(atom)) = (&repeats, atom) {
            // `a+?` is not a lazy `a+` here.
            if repeated {
                all.insert_str(atom, "(?:");
                all.push(')');
            }
            all.push_str(repeats);
            repeated = true;
            continue;
        }
        repeated = false;
        match c {
            '\\' => {
                let Some(c) = rest.chars().next() else {
                    all.push_str(r"\\");
                    break;
                };
                rest = &rest[c.len_utf8()..];
                match c {
                    'y' => all.push_str(r"\b"),
                    'B' => all.push_str(r"\B"),
                    '<' => all.push_str(r"\b{start}"),
                    '>' => all.push_str(r"\b{end}"),
                    '`' => all.push_str(r"\A"),
                    '\'' => all.push_str(r"\z"),
                    'w' | 'W' | 's' | 'S' => all.extend(['\\', c]),
                    _ => literal(&mut all, escape(c, &mut rest)),
                }
            }
            '[' => match bracket(rest) {
                Some((class, length)) => {
                    all.push_str(&class);
                    rest = &rest[length..];
                }
                None => all.push_str(r"\["),
            },
            '(' => {
                groups.push(start);
                all.push('(');
                atom = None;
                continue;
            }
            ')' => {
                atom = groups.pop();
                all.push_str(if atom.is_some() { ")" } else { r"\)" });
                atom = atom.or(Some(start));
                continue;
            }
            '|' => {
                all.push('|');
                atom = None;
                continue;
            }
            '^' => {
                all.push('^');
                atom = None;
                continue;
            }
            '$' | '.' => all.push(c),
            _ => literal(&mut all, c),
        }
        atom = Some(start);
    }
    all
}

pub fn literal(all: &mut String, c: char) {
    if regex_syntax_meta(c) {
        all.push('\\');
    }
    all.push(c);
}

fn regex_syntax_meta(c: char) -> bool {
    matches!(
        c,
        '\\' | '.'
            | '+'
            | '*'
            | '?'
            | '('
            | ')'
            | '|'
            | '['
            | ']'
            | '{'
            | '}'
            | '^'
            | '$'
            | '#'
            | '&'
            | '-'
            | '~'
    )
}

fn escape(c: char, rest: &mut &str) -> char {
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'f' => '\x0C',
        'v' => '\x0B',
        'a' => '\x07',
        'b' => '\x08',
        '0'..='7' => {
            let mut value = c as u32 - '0' as u32;
            for _ in 0..2 {
                let Some(digit) = rest.chars().next().and_then(|c| c.to_digit(8)) else {
                    break;
                };
                value = value * 8 + digit;
                *rest = &rest[1..];
            }
            char::from_u32(value).unwrap_or(c)
        }
        _ => c,
    }
}

/// What comes after `{`, if it is an interval, and how much it takes.
fn interval(text: &str) -> Option<(String, usize)> {
    let end = text.find('}')?;
    let (least, most) = match text[..end].split_once(',') {
        Some((least, most)) => (least, Some(most)),
        None => (&text[..end], None),
    };
    let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number(least) || !is_number(most.unwrap_or("")) || least.is_empty() && most.is_none() {
        return None;
    }
    let least = if least.is_empty() { "0" } else { least };
    Some(match most {
        Some(most) => (format!("{{{least},{most}}}"), end + 1),
        None => (format!("{{{least}}}"), end + 1),
    })
}

/// What comes after `[`, translated, and how much it takes. Nothing if it does not close.
fn bracket(text: &str) -> Option<(String, usize)> {
    let mut all = String::from("[");
    let mut rest = text;
    if let Some(after) = rest.strip_prefix('^') {
        all.push('^');
        rest = after;
    }
    let mut first = true;
    loop {
        let c = rest.chars().next()?;
        if c == ']' && !first {
            rest = &rest[1..];
            all.push(']');
            return Some((all, text.len() - rest.len()));
        }
        first = false;
        if let Some(class) = rest.strip_prefix("[:")
            && let Some(end) = class.find(":]")
        {
            all.push_str(match &class[..end] {
                "alpha" => r"\p{Alphabetic}",
                "digit" => "0-9",
                "alnum" => r"\p{Alphabetic}\p{Nd}",
                "upper" => r"\p{Uppercase}",
                "lower" => r"\p{Lowercase}",
                "space" => r"\s",
                "blank" => r" \t",
                "punct" => r"[:punct:]\p{P}",
                "cntrl" => r"\p{Cc}",
                "xdigit" => "0-9A-Fa-f",
                "print" => r"\P{C}",
                "graph" => r"[\P{C}--\s]",
                _ => return None,
            });
            // The one in ASCII has to be inside its own brackets.
            if &class[..end] == "punct" {
                all.truncate(all.len() - r"[:punct:]\p{P}".len());
                all.push_str(r"[[:punct:]]\p{P}");
            }
            rest = &class[end + 2..];
            continue;
        }
        let low = member(&mut rest)?;
        literal(&mut all, low);
        // `---` is a range with only a hyphen, and not the end of the previous one.
        let is_hyphen = low != '-' && rest.starts_with("---");
        if rest.starts_with('-') && !rest[1..].starts_with(']') && rest.len() > 1 && !is_hyphen {
            rest = &rest[1..];
            all.push('-');
            let high = member(&mut rest)?;
            literal(&mut all, high);
        }
    }
}

/// A character of a bracket expression.
fn member(rest: &mut &str) -> Option<char> {
    let c = rest.chars().next()?;
    for (open, close) in [("[.", ".]"), ("[=", "=]")] {
        if let Some(inner) = rest.strip_prefix(open) {
            let end = inner.find(close)?;
            *rest = &inner[end + 2..];
            return inner[..end].chars().next();
        }
    }
    *rest = &rest[c.len_utf8()..];
    if c == '\\' {
        let Some(c) = rest.chars().next() else {
            return Some('\\');
        };
        *rest = &rest[c.len_utf8()..];
        return Some(escape(c, rest));
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(pattern: &str, text: &str) -> Option<Range<usize>> {
        let pattern = Pattern::extended(pattern, false).unwrap();
        pattern.find(text, 0)
    }

    #[test]
    fn the_longest() {
        assert_eq!(find("a|ab", "xab"), Some(1..3));
        assert_eq!(find("(a|ab)(c|bcd)", "abcd"), Some(0..4));
        assert_eq!(find("a+?", "aaa"), Some(0..3));
    }

    #[test]
    fn brackets_and_signs() {
        assert_eq!(find("[]a]+", "x]a"), Some(1..3));
        assert_eq!(find("[^]]", "]a"), Some(1..2));
        assert_eq!(find("[[:digit:]]+", "ab12"), Some(2..4));
        assert_eq!(find("[a&&b]+", "&&"), Some(0..2));
        assert_eq!(find("[[:graph:]-]+", " a-"), Some(1..3));
        assert_eq!(find("*a", "*a"), Some(0..2));
        assert_eq!(find("a{,2}", "aaa"), Some(0..2));
        assert_eq!(find("{x}", "{x}"), Some(0..3));
    }

    #[test]
    fn several() {
        let pattern = Pattern::extended("x*", false).unwrap();
        assert_eq!(pattern.all("xab"), [0..1, 2..2, 3..3]);
    }
}
