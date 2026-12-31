//! `xxd`: the bytes of a file, and back.

use std::io::Write;

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('a', "autoskip", Takes::Nothing),
    ('b', "bits", Takes::Nothing),
    ('c', "cols", Takes::Value),
    ('e', "little-endian", Takes::Nothing),
    ('g', "groupsize", Takes::Value),
    ('i', "include", Takes::Nothing),
    ('l', "len", Takes::Value),
    ('o', "offset", Takes::Value),
    ('p', "plain", Takes::Nothing),
    ('p', "postscript", Takes::Nothing),
    ('r', "revert", Takes::Nothing),
    ('s', "seek", Takes::Value),
    ('u', "uppercase", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

const HELP: &str = "\
Usage: xxd [option ...] [file [output]]
  -a        skip the lines of zeros, except the first one
  -b        in binary
  -c cols   how many bytes on each line
  -e        in little endian
  -g bytes  how many in each group
  -i        as an array of C
  -l len    only that many
  -o off    add it to the numbers of the start
  -p        only the digits
  -r        back to bytes
  -s seek   from there on
  -u        with capital letters
";

/// Also in hexadecimal and in octal, as in C.
fn number(text: &str) -> Option<i64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let value = if let Some(digits) = digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        i64::from_str_radix(digits, 16)
    } else if digits.len() > 1 && digits.starts_with('0') {
        i64::from_str_radix(digits, 8)
    } else {
        digits.parse()
    };
    value.ok().map(|value| sign * value)
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    // Its long options can also have only one hyphen.
    let args = args.into_iter().map(|arg| {
        let is_long = OPTIONS
            .iter()
            .any(|(_, long, _)| arg.strip_prefix('-') == Some(long));
        if is_long || arg == "-ps" {
            arg.replacen("-ps", "-plain", 1).replacen('-', "--", 1)
        } else {
            arg
        }
    });
    match run(args.collect()) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("xxd: {error}");
            1
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let parsed = args::parse(OPTIONS, args)?;
    if parsed.has('h') {
        crate::say(HELP);
        return Ok(());
    }
    let value = |option| match parsed.value(option) {
        Some(text) => number(text)
            .map(Some)
            .ok_or_else(|| format!("invalid number '{text}'")),
        None => Ok(None),
    };
    let name = parsed.operands.first().map_or("-", String::as_str);
    let mut data =
        crate::read(name).map_err(|error| format!("{name}: {}", crate::reason(&error)))?;
    let mut output = vec![];
    if parsed.has('r') {
        let text = String::from_utf8_lossy(&data);
        let mut all = vec![];
        revert(&text, parsed.has('p'), value('s')?.unwrap_or(0), &mut all)?;
        output = all;
    } else {
        let skip = match value('s')?.unwrap_or(0) {
            from if from < 0 => data.len().saturating_sub(from.unsigned_abs() as usize),
            from => (from as usize).min(data.len()),
        };
        data.drain(..skip);
        if let Some(length) = value('l')? {
            data.truncate(length.max(0) as usize);
        }
        let start = skip as i64 + value('o')?.unwrap_or(0);
        let is_upper = parsed.has('u');
        let columns = value('c')?.map(|columns| columns.max(0) as usize);
        if parsed.has('i') {
            include(
                &data,
                name,
                columns.unwrap_or(12).max(1),
                is_upper,
                &mut output,
            );
        } else if parsed.has('p') {
            let columns = columns.unwrap_or(30);
            let columns = if columns == 0 {
                data.len().max(1)
            } else {
                columns
            };
            for line in data.chunks(columns) {
                line.iter()
                    .for_each(|byte| output.extend(hex(*byte, is_upper).bytes()));
                output.push(b'\n');
            }
        } else {
            let (is_bits, is_little) = (parsed.has('b'), parsed.has('e'));
            let usual = if is_bits {
                (6, 1)
            } else if is_little {
                (16, 4)
            } else {
                (16, 2)
            };
            let columns = columns.filter(|columns| *columns > 0).unwrap_or(usual.0);
            let group = value('g')?.map_or(usual.1, |group| group.max(0) as usize);
            let shape = Shape {
                columns,
                group: if group == 0 { columns } else { group },
                is_bits,
                is_little,
                is_upper,
            };
            dump(&data, start, &shape, parsed.has('a'), &mut output);
        }
    }
    let written = match parsed.operands.get(1).filter(|name| *name != "-") {
        Some(name) => std::fs::write(crate::path(name), &output),
        None => {
            let mut stdout = crate::output();
            stdout.write_all(&output).and_then(|()| stdout.flush())
        }
    };
    written.map_err(|error| crate::reason(&error))
}

fn hex(byte: u8, is_upper: bool) -> String {
    if is_upper {
        format!("{byte:02X}")
    } else {
        format!("{byte:02x}")
    }
}

struct Shape {
    columns: usize,
    group: usize,
    is_bits: bool,
    is_little: bool,
    is_upper: bool,
}

fn dump(data: &[u8], start: i64, shape: &Shape, skip: bool, output: &mut Vec<u8>) {
    let digits = if shape.is_bits { 8 } else { 2 };
    let groups = shape.columns.div_ceil(shape.group);
    let width = shape.columns * digits + groups + usize::from(shape.is_little);
    let lines: Vec<_> = data.chunks(shape.columns).collect();
    let is_zero = |line: &[u8]| line.iter().all(|byte| *byte == 0);
    let mut skipped = false;
    for (index, line) in lines.iter().enumerate() {
        if skip
            && index > 0
            && index + 1 < lines.len()
            && is_zero(line)
            && is_zero(lines[index - 1])
        {
            if !skipped {
                output.extend(b"*\n");
            }
            skipped = true;
            continue;
        }
        skipped = false;
        let mut text = String::new();
        for group in line.chunks(shape.group) {
            if shape.is_little {
                text.push_str(&"  ".repeat(shape.group - group.len()));
            }
            let mut bytes = group.to_vec();
            if shape.is_little {
                bytes.reverse();
            }
            for byte in bytes {
                text.push_str(&match shape.is_bits {
                    true => format!("{byte:08b}"),
                    false => hex(byte, shape.is_upper),
                });
            }
            text.push(' ');
        }
        let at = start + (index * shape.columns) as i64;
        let is_plain = |byte: &u8| (b' '..=b'~').contains(byte);
        let plain = line.iter().map(|byte| {
            if is_plain(byte) {
                char::from(*byte)
            } else {
                '.'
            }
        });
        let plain: String = plain.collect();
        output.extend(format!("{at:08x}: {text:width$} {plain}\n").bytes());
    }
}

fn include(data: &[u8], name: &str, columns: usize, is_upper: bool, output: &mut Vec<u8>) {
    let line = |line: &[u8]| {
        let bytes = line.iter().map(|byte| match is_upper {
            true => format!("0X{byte:02X}"),
            false => format!("0x{byte:02x}"),
        });
        format!("  {}", bytes.collect::<Vec<_>>().join(", "))
    };
    let lines: Vec<_> = data.chunks(columns).map(line).collect();
    let body = lines.join(",\n");
    if name == "-" {
        output.extend(format!("{body}\n").bytes());
        return;
    }
    let mut variable: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if variable.starts_with(|c: char| c.is_ascii_digit()) {
        variable.insert_str(0, "__");
    }
    let length = data.len();
    output.extend(
        format!(
            "unsigned char {variable}[] = {{\n{body}\n}};\nunsigned int {variable}_len = {length};\n"
        )
        .bytes(),
    );
}

fn revert(text: &str, is_plain: bool, seek: i64, output: &mut Vec<u8>) -> Result<(), String> {
    if is_plain {
        let digits: Vec<_> = text.chars().filter_map(|c| c.to_digit(16)).collect();
        output.extend(
            digits
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| (pair[0] * 16 + pair[1]) as u8),
        );
        return Ok(());
    }
    for line in text.lines() {
        let Some((at, rest)) = line.split_once(':') else {
            continue;
        };
        let at =
            i64::from_str_radix(at.trim(), 16).map_err(|_| format!("invalid line '{line}'"))?;
        let at = usize::try_from(at + seek).map_err(|_| "cannot seek backwards")?;
        if at > 1 << 32 {
            return Err(format!("offset {at:#x} is too far"));
        }
        // Two blanks separate the digits from the text.
        let digits = rest
            .strip_prefix(' ')
            .unwrap_or(rest)
            .split("  ")
            .next()
            .unwrap_or("");
        let digits: Vec<_> = digits.chars().filter_map(|c| c.to_digit(16)).collect();
        let bytes: Vec<_> = digits
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0] * 16 + pair[1]) as u8)
            .collect();
        if output.len() < at + bytes.len() {
            output.resize(at + bytes.len(), 0);
        }
        output[at..at + bytes.len()].copy_from_slice(&bytes);
    }
    Ok(())
}
