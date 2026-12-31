//! `column`: lists in columns, and tables.

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('t', "table", Takes::Nothing),
    ('s', "separator", Takes::Value),
    ('o', "output-separator", Takes::Value),
    ('c', "output-width", Takes::Value),
    ('c', "columns", Takes::Value),
    ('x', "fillrows", Takes::Nothing),
    ('n', "table-name", Takes::Value),
    ('N', "table-columns", Takes::Value),
    ('R', "table-right", Takes::Value),
    ('L', "keep-empty-lines", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

pub fn main(_: &str, args: Vec<String>) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("column: {error}");
            1
        }
    }
}

fn length(text: &str) -> usize {
    text.chars().count()
}

fn run(args: Vec<String>) -> Result<(), String> {
    let parsed = args::parse(OPTIONS, args)?;
    if parsed.has('h') {
        crate::say(
            "Usage: column [option ...] [file ...]\n\
             \x20 -t, --table                 what is separated by blanks, as a table\n\
             \x20 -s, --separator chars       what separates it\n\
             \x20 -o, --output-separator text what goes between the columns\n\
             \x20 -N, --table-columns names   the names of the columns\n\
             \x20 -R, --table-right columns   the ones that go to the right, by number or name\n\
             \x20 -c, --output-width width    the width of the lists\n\
             \x20 -x, --fillrows              fill the rows before the columns\n",
        );
        return Ok(());
    }
    let mut names = parsed.operands.clone();
    if names.is_empty() {
        names.push("-".into());
    }
    let mut lines = vec![];
    for name in names {
        let data =
            crate::read(&name).map_err(|error| format!("{name}: {}", crate::reason(&error)))?;
        lines.extend(String::from_utf8_lossy(&data).lines().map(str::to_owned));
    }
    if !parsed.has('L') {
        lines.retain(|line| !line.trim().is_empty());
    }
    let mut output = String::new();
    if parsed.has('t') {
        table(&lines, &parsed, &mut output);
    } else {
        let width = match parsed.value('c') {
            Some(width) => width
                .parse()
                .map_err(|_| format!("invalid columns argument: {width}"))?,
            None => crate::console::size().0,
        };
        list(&lines, width, parsed.has('x'), &mut output);
    }
    crate::say(&output);
    Ok(())
}

fn table(lines: &[String], parsed: &args::Parsed, output: &mut String) {
    let split = |line: &String| -> Vec<String> {
        match parsed.value('s') {
            Some(by) => line.split(|c| by.contains(c)).map(str::to_owned).collect(),
            None => line.split_whitespace().map(str::to_owned).collect(),
        }
    };
    let mut rows: Vec<_> = lines.iter().map(split).collect();
    let titles: Vec<String> = parsed.value('N').map_or(vec![], |names| {
        names.split(',').map(str::to_owned).collect()
    });
    if !titles.is_empty() {
        rows.insert(0, titles.clone());
    }
    let mut widths: Vec<usize> = vec![];
    for row in &rows {
        widths.resize(widths.len().max(row.len()), 0);
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(length(cell));
        }
    }
    let right: Vec<usize> = parsed.value('R').map_or(vec![], |names| {
        let place = |name: &str| match name.parse::<usize>() {
            Ok(number) => number.checked_sub(1),
            Err(_) => titles.iter().position(|title| title == name),
        };
        names.split(',').filter_map(place).collect()
    });
    let between = parsed.value('o').unwrap_or("  ");
    for row in &rows {
        let mut line = String::new();
        for (index, width) in widths.iter().enumerate() {
            let cell = row.get(index).map_or("", String::as_str);
            let blanks = " ".repeat(width - length(cell));
            if index > 0 {
                line.push_str(between);
            }
            if right.contains(&index) {
                line.extend([blanks.as_str(), cell]);
            } else if index + 1 == widths.len() {
                line.push_str(cell);
            } else {
                line.extend([cell, blanks.as_str()]);
            }
        }
        output.push_str(&line);
        output.push('\n');
    }
}

/// The columns are as wide as the longest one, up to the next tab.
fn list(lines: &[String], width: usize, by_rows: bool, output: &mut String) {
    let longest = lines.iter().map(|line| length(line)).max().unwrap_or(0);
    let step = (longest + 8) & !7;
    let columns = (width / step).max(1);
    let rows = lines.len().div_ceil(columns);
    for row in 0..rows {
        let mut at = 0;
        for column in 0..columns {
            let index = if by_rows {
                row * columns + column
            } else {
                column * rows + row
            };
            let Some(line) = lines.get(index) else {
                break;
            };
            while at < column * step {
                output.push('\t');
                at = (at + 8) & !7;
            }
            output.push_str(line);
            at += length(line);
        }
        output.push('\n');
    }
}
