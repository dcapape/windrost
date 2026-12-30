//! `fc`: the differences between two files.

use ordenes::line::{Line, Output, explain, invalid_switch};
use ordenes::words::{expand, has_wildcards, name, split};
use ordenes::{Failure, Result, failure};
use std::fs;
use std::path::Path;

/// The ones `fc` compares byte by byte without being asked to.
const BINARY: [&str; 6] = ["exe", "com", "sys", "obj", "lib", "bin"];

struct Options {
    short: bool,
    ignore_case: bool,
    numbers: bool,
    /// Runs of blanks count as one.
    spaces: bool,
    keep_tabs: bool,
    /// How far it looks for the point where they are equal again.
    reach: usize,
    /// How many equal lines in a row are needed for that.
    enough: usize,
}

impl Options {
    /// What is compared of a line.
    fn key(&self, line: &str) -> String {
        let mut key = match self.keep_tabs {
            true => line.to_owned(),
            false => expand_tabs(line),
        };
        if self.spaces {
            key = key
                .split([' ', '\t'])
                .filter(|one| !one.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if self.ignore_case {
            key = key.to_lowercase();
        }
        key
    }
}

fn expand_tabs(line: &str) -> String {
    let mut text = String::new();
    let mut column = 0;
    for c in line.chars() {
        let width = if c == '\t' { 8 - column % 8 } else { 1 };
        match c {
            '\t' => text.extend(std::iter::repeat_n(' ', width)),
            c => text.push(c),
        }
        column += width;
    }
    text
}

/// Where two lists are equal again after being different, counting from their start.
fn resume(one: &[String], other: &[String], options: &Options) -> Option<(usize, usize)> {
    let (one, other) = (
        &one[..one.len().min(options.reach)],
        &other[..other.len().min(options.reach)],
    );
    let equal = |a: usize, b: usize| {
        let left = (one.len() - a).min(other.len() - b);
        let count = options.enough.min(left);
        // At the end of both, fewer are enough.
        count > 0
            && one[a..a + count] == other[b..b + count]
            && (count == options.enough || one.len() - a == other.len() - b)
    };
    (1..one.len() + other.len()).find_map(|total| {
        let from = total.saturating_sub(other.len().saturating_sub(1));
        let mut firsts = from..=total.min(one.len().saturating_sub(1));
        firsts.find_map(|a| equal(a, total - a).then_some((a, total - a)))
    })
}

type Range = std::ops::Range<usize>;

/// The pieces in which they differ.
fn differences(one: &[String], other: &[String], options: &Options) -> Vec<(Range, Range)> {
    let (mut a, mut b) = (0, 0);
    let mut found = Vec::new();
    while a < one.len() || b < other.len() {
        if a < one.len() && b < other.len() && one[a] == other[b] {
            (a, b) = (a + 1, b + 1);
            continue;
        }
        let (more, others) = match resume(&one[a..], &other[b..], options) {
            Some(place) => place,
            None => (one.len() - a, other.len() - b),
        };
        found.push((a..a + more, b..b + others));
        (a, b) = (a + more, b + others);
    }
    found
}

fn show(title: &str, lines: &[&str], range: &Range, options: &Options, output: &mut Output) {
    output.line(&format!("***** {title}"));
    // With the equal lines there are before and after.
    let range = range.start.saturating_sub(1)..(range.end + 1).min(lines.len());
    let write = |index: usize, output: &mut Output| match options.numbers {
        true => output.line(&format!("{:>5}:  {}", index + 1, lines[index])),
        false => output.line(lines[index]),
    };
    if options.short && range.len() > 2 {
        write(range.start, output);
        output.line("...");
        write(range.end - 1, output);
    } else {
        range.for_each(|index| write(index, output));
    }
}

fn text(
    one: &Path,
    other: &Path,
    data: [&[u8]; 2],
    options: &Options,
    output: &mut Output,
) -> bool {
    let texts = data.map(String::from_utf8_lossy);
    let lines = [0, 1].map(|index: usize| texts[index].lines().collect::<Vec<_>>());
    let keys = [0, 1].map(|index: usize| {
        let lines = lines[index].iter();
        lines.map(|line| options.key(line)).collect::<Vec<_>>()
    });
    let found = differences(&keys[0], &keys[1], options);
    let titles = [one, other].map(|path| path.display().to_string());
    for (left, right) in &found {
        show(&titles[0], &lines[0], left, options, output);
        show(&titles[1], &lines[1], right, options, output);
        output.line("*****");
        output.line("");
    }
    !found.is_empty()
}

fn binary(one: &Path, other: &Path, data: [&[u8]; 2], output: &mut Output) -> bool {
    let mut differ = false;
    for (index, (a, b)) in data[0].iter().zip(data[1]).enumerate() {
        if a != b {
            differ = true;
            output.line(&format!("{index:08X}: {a:02X} {b:02X}"));
        }
    }
    let longer = match data[0].len().cmp(&data[1].len()) {
        std::cmp::Ordering::Less => (other, one),
        std::cmp::Ordering::Greater => (one, other),
        std::cmp::Ordering::Equal => return differ,
    };
    let (longer, shorter) = (longer.0.display(), longer.1.display());
    output.line(&format!("FC: {longer} longer than {shorter}"));
    true
}

fn missing(path: &str) -> Failure {
    failure(
        2,
        format!("FC: cannot open {path} - No such file or folder"),
    )
}

pub fn run(arguments: &[String]) -> Result<u8> {
    // `/20` is the number of lines that have to be equal again.
    let mut enough = 2;
    let mut others = Vec::new();
    for argument in arguments {
        match argument
            .strip_prefix('/')
            .and_then(|number| number.parse().ok())
        {
            Some(number) => enough = usize::max(number, 1),
            None => others.push(argument.clone()),
        }
    }
    let mut reach = 100;
    others.retain(|argument| {
        let start = argument
            .get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case("/lb"));
        let number = argument.get(3..).and_then(|number| number.parse().ok());
        match number.filter(|_| start) {
            Some(number) => reach = usize::max(number, 1),
            None => return true,
        }
        false
    });
    let known = ["a", "b", "c", "l", "n", "t", "u", "w", "offline", "off"];
    let line = Line::parse(&others, &known, false, |argument| {
        failure(2, format!("FC: {}", invalid_switch(argument).text))
    })?;
    let [one, other] = &line.rest[..] else {
        return Err(failure(2, "FC: Insufficient number of file specifications"));
    };
    let options = Options {
        short: line.has("a"),
        ignore_case: line.has("c"),
        numbers: line.has("n"),
        spaces: line.has("w"),
        keep_tabs: line.has("t"),
        reach,
        enough,
    };
    let (one, other) = (one.replace('/', "\\"), other.replace('/', "\\"));
    let firsts = expand(&one);
    if firsts.is_empty() {
        return Err(missing(&one));
    }
    let mut output = Output::new();
    let mut code = 0;
    for first in firsts {
        // With wildcards, or a folder, the second one has the same name.
        let (folder, pattern) = split(&other);
        let second = if has_wildcards(pattern) {
            Path::new(folder).join(name(&first))
        } else if Path::new(&other).is_dir() {
            Path::new(&other).join(name(&first))
        } else {
            other.clone().into()
        };
        output.line(&format!(
            "Comparing files {} and {}",
            first.display(),
            second.display()
        ));
        let read = |path: &Path| {
            fs::read(path).map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => missing(&path.display().to_string()),
                _ => failure(2, format!("FC: {}: {}", path.display(), explain(&error))),
            })
        };
        let data = match (read(&first), read(&second)) {
            (Ok(first), Ok(second)) => [first, second],
            (Err(failure), _) | (_, Err(failure)) => {
                output.line(&failure.text);
                output.line("");
                code = 2;
                continue;
            }
        };
        let data = [&data[0][..], &data[1][..]];
        let extension = first
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let is_binary = line.has("b") || !line.has("l") && BINARY.contains(&extension.as_str());
        let differ = match is_binary {
            true => binary(&first, &second, data, &mut output),
            false => text(&first, &second, data, &options, &mut output),
        };
        if differ {
            code = code.max(1);
        } else {
            output.line("FC: no differences encountered");
        }
        if is_binary || !differ {
            output.line("");
        }
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: Options = Options {
        short: false,
        ignore_case: false,
        numbers: false,
        spaces: false,
        keep_tabs: false,
        reach: 100,
        enough: 2,
    };

    fn found(one: &str, other: &str) -> Vec<(Range, Range)> {
        let list = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        differences(&list(one), &list(other), &OPTIONS)
    }

    #[test]
    fn differences_end_where_they_are_equal_again() {
        assert_eq!(found("a b c d", "a b c d"), []);
        assert_eq!(found("a b c d", "a x c d"), [(1..2, 1..2)]);
        assert_eq!(found("a b c d", "a c d"), [(1..2, 1..1)]);
        assert_eq!(found("a c d", "a b b c d"), [(1..1, 1..3)]);
        assert_eq!(found("a b c", "a x c"), [(1..2, 1..2)]);
        assert_eq!(found("a", "b"), [(0..1, 0..1)]);
        assert_eq!(found("a b", "a"), [(1..2, 1..1)]);
    }

    #[test]
    fn blanks() {
        assert_eq!(expand_tabs("a\tb"), "a       b");
        let options = Options {
            spaces: true,
            ..OPTIONS
        };
        assert_eq!(options.key(" a \t b "), "a b");
    }
}
