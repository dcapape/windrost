//! `sort`, the Windows one. It only exists for `cmd`: elsewhere, `sort` is the Unix one.

use ordenes::line::{Line, Output, explain, wide};
use ordenes::{Result, failure};
use std::cmp::Ordering;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CompareStringEx(
        locale: *const u16,
        flags: u32,
        one: *const u16,
        one_length: i32,
        other: *const u16,
        other_length: i32,
        version: *const c_void,
        reserved: *const c_void,
        parameter: isize,
    ) -> i32;
}

/// In the order of the language, or in that of the bytes.
fn compare(one: &[u16], other: &[u16], plain: bool, ignore_case: bool) -> Ordering {
    const IGNORE_CASE: u32 = 1;
    let flags = if ignore_case { IGNORE_CASE } else { 0 };
    if !plain {
        // SAFETY: the texts have that length.
        let result = unsafe {
            CompareStringEx(
                ptr::null(),
                flags,
                one.as_ptr(),
                one.len() as i32,
                other.as_ptr(),
                other.len() as i32,
                ptr::null(),
                ptr::null(),
                0,
            )
        };
        if result != 0 {
            return result.cmp(&2);
        }
    }
    let lower = |text: &[u16]| String::from_utf16_lossy(text).to_lowercase();
    match ignore_case {
        true => lower(one).cmp(&lower(other)),
        false => one.cmp(other),
    }
}

/// `/r` is enough for `/reverse`, and so on.
fn long_name(argument: &str) -> String {
    const NAMES: [(&str, &str); 9] = [
        ("reverse", "r"),
        ("memory", "m"),
        ("locale", "l"),
        ("record_maximum", "rec"),
        ("temporary", "t"),
        ("output", "o"),
        ("unique", "uni"),
        ("case_sensitive", "c"),
        ("?", "?"),
    ];
    let Some(name) = argument.strip_prefix('/').map(str::to_lowercase) else {
        return argument.to_owned();
    };
    let fits = |(long, short): &&(&str, &str)| long.starts_with(&name) && name.starts_with(short);
    match NAMES.iter().find(fits) {
        Some((long, _)) => format!("/{long}"),
        None => argument.to_owned(),
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let mut column = 0;
    let mut others = Vec::new();
    for argument in arguments {
        match argument.strip_prefix("/+") {
            Some(number) => {
                let number = number.parse::<usize>().ok().filter(|&number| number > 0);
                column = number.ok_or_else(|| failure(1, "Invalid switch."))? - 1;
            }
            None => others.push(long_name(argument)),
        }
    }
    let known = [
        "reverse",
        "memory=",
        "locale=",
        "record_maximum=",
        "temporary=",
        "output=",
        "unique",
        "case_sensitive",
    ];
    let line = Line::parse(&others, &known, false, |_| failure(1, "Invalid switch."))?;
    let mut data = Vec::new();
    match &line.rest[..] {
        [] => drop(io::stdin().read_to_end(&mut data)?),
        [path] => {
            let read = File::open(path).and_then(|mut file| file.read_to_end(&mut data));
            read.map_err(|error| failure(1, format!("{path}{}", explain(&error))))?;
        }
        _ => return Err(failure(1, "Input file specified two times.")),
    }
    let plain = line
        .value("locale")
        .is_some_and(|name| name.eq_ignore_ascii_case("c"));
    let text = String::from_utf8_lossy(&data);
    let mut lines: Vec<(Vec<u16>, &str)> = text
        .lines()
        .map(|line| {
            let mut key = wide(line);
            key.pop();
            key.drain(..column.min(key.len()));
            (key, line)
        })
        .collect();
    let ignore_case = !line.has("case_sensitive");
    let order = |one: &Vec<u16>, other: &Vec<u16>| compare(one, other, plain, ignore_case);
    lines.sort_by(|one, other| match line.has("reverse") {
        true => order(&other.0, &one.0),
        false => order(&one.0, &other.0),
    });
    if line.has("unique") {
        lines.dedup_by(|one, other| order(&one.0, &other.0).is_eq());
    }
    match line.value("output") {
        Some(path) => {
            let mut result = Vec::with_capacity(data.len());
            for (_, line) in &lines {
                write!(result, "{line}\r\n")?;
            }
            // The input may be the same file, which has already been read.
            fs::write(path, result)
                .map_err(|error| failure(1, format!("{path}{}", explain(&error))))?;
        }
        None => {
            let mut output = Output::new();
            lines.iter().for_each(|(_, line)| output.line(line));
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_can_be_shortened() {
        assert_eq!(long_name("/R"), "/reverse");
        assert_eq!(long_name("/rec"), "/record_maximum");
        assert_eq!(long_name("/UNIQ"), "/unique");
        assert_eq!(long_name("/zz"), "/zz");
    }
}
