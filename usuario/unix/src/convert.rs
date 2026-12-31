//! `dos2unix` and `unix2dos`, for the ends of the lines, and `iconv`, for the encodings.

use std::io::Write;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

use crate::args::{self, Known, Takes};

const LINES: &[Known] = &[
    ('n', "newfile", Takes::Nothing),
    ('o', "oldfile", Takes::Nothing),
    ('k', "keepdate", Takes::Nothing),
    ('q', "quiet", Takes::Nothing),
    ('f', "force", Takes::Nothing),
    ('s', "safe", Takes::Nothing),
    ('b', "keep-bom", Takes::Nothing),
    ('r', "remove-bom", Takes::Nothing),
    ('m', "add-bom", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

pub fn lines(name: &str, args: Vec<String>) -> i32 {
    let parsed = match args::parse(LINES, args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{name}: {error}");
            return 1;
        }
    };
    if parsed.has('h') {
        crate::say(&format!(
            "Usage: {name} [option ...] [file ...] [-n file new ...]\n\
             \x20 -n, --newfile     from one file to another, and not in the same one\n\
             \x20 -k, --keepdate    keep the date\n\
             \x20 -q, --quiet       say nothing\n\
             \x20 -f, --force       also the ones that are not text\n\
             \x20 -r, --remove-bom  without the mark of the start\n\
             \x20 -m, --add-bom     with the mark of the start\n"
        ));
        return 0;
    }
    let to_dos = name == "unix2dos";
    let change = |data: &[u8]| {
        let mut all = Vec::with_capacity(data.len() + data.len() / 32);
        let body = data.strip_prefix(BOM);
        let keeps = to_dos || parsed.has('b');
        if parsed.has('m') || body.is_some() && keeps && !parsed.has('r') {
            all.extend(BOM);
        }
        let body = body.unwrap_or(data);
        for (at, byte) in body.iter().enumerate() {
            match byte {
                b'\r' if !to_dos && body.get(at + 1) == Some(&b'\n') => {}
                b'\n' if to_dos && (at == 0 || body[at - 1] != b'\r') => all.extend(b"\r\n"),
                _ => all.push(*byte),
            }
        }
        all
    };
    if parsed.operands.is_empty() {
        let written = crate::read("-").and_then(|data| {
            let mut output = crate::output();
            output
                .write_all(&change(&data))
                .and_then(|()| output.flush())
        });
        return i32::from(written.is_err());
    }
    let pairs: Vec<(&String, &String)> = match parsed.has('n') {
        true => parsed
            .operands
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (&pair[0], &pair[1]))
            .collect(),
        false => parsed.operands.iter().map(|file| (file, file)).collect(),
    };
    if parsed.has('n') && parsed.operands.len() % 2 == 1 {
        eprintln!(
            "{name}: target of file {} not specified in new-file mode",
            parsed.operands[0]
        );
        return 1;
    }
    let mut code = 0;
    for (source, target) in pairs {
        let path = crate::path(source);
        let is_quiet = parsed.has('q');
        let result = crate::read(source).and_then(|data| {
            if data.contains(&0) && !parsed.has('f') {
                if !is_quiet {
                    eprintln!("{name}: Skipping binary file {source}");
                }
                return Ok(());
            }
            let when = std::fs::metadata(&path)?.modified()?;
            let target = crate::path(target);
            crate::replace(&target, &change(&data))?;
            if parsed.has('k') {
                std::fs::File::options()
                    .write(true)
                    .open(&target)?
                    .set_modified(when)?;
            }
            if !is_quiet {
                let kind = if to_dos { "DOS" } else { "Unix" };
                match parsed.has('n') {
                    true => eprintln!(
                        "{name}: converting file {source} to file {} in {kind} format...",
                        target.display()
                    ),
                    false => eprintln!("{name}: converting file {source} to {kind} format..."),
                }
            }
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("{name}: {source}: {}", crate::reason(&error));
            code = 1;
        }
    }
    code
}

const ICONV: &[Known] = &[
    ('f', "from-code", Takes::Value),
    ('t', "to-code", Takes::Value),
    ('o', "output", Takes::Value),
    ('c', "discard", Takes::Nothing),
    ('l', "list", Takes::Nothing),
    ('s', "silent", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

/// The ones that are not for the web, and so `encoding_rs` does not write them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Code {
    Known(&'static Encoding),
    Ascii,
    /// It is not Windows-1252, which is what the web takes it for.
    Latin1,
    Utf16 {
        is_big: bool,
        has_mark: bool,
    },
    Utf32 {
        is_big: bool,
        has_mark: bool,
    },
}

fn code(name: &str) -> Option<Code> {
    let plain = name.to_ascii_uppercase().replace('_', "-");
    Some(match plain.as_str() {
        "" | "UTF8" => Code::Known(UTF_8),
        "ASCII" | "US-ASCII" | "646" | "ANSI-X3.4-1968" => Code::Ascii,
        "LATIN1" | "ISO-8859-1" | "ISO8859-1" | "L1" => Code::Latin1,
        "UTF-16" | "UTF16" | "UCS-2" => Code::Utf16 {
            is_big: false,
            has_mark: true,
        },
        "UTF-16LE" | "UTF16LE" | "UCS-2LE" => Code::Utf16 {
            is_big: false,
            has_mark: false,
        },
        "UTF-16BE" | "UTF16BE" | "UCS-2BE" => Code::Utf16 {
            is_big: true,
            has_mark: false,
        },
        "UTF-32" | "UTF32" | "UCS-4" => Code::Utf32 {
            is_big: false,
            has_mark: true,
        },
        "UTF-32LE" | "UTF32LE" | "UCS-4LE" => Code::Utf32 {
            is_big: false,
            has_mark: false,
        },
        "UTF-32BE" | "UTF32BE" | "UCS-4BE" => Code::Utf32 {
            is_big: true,
            has_mark: false,
        },
        _ => {
            let web = plain
                .replace("CP", "WINDOWS-")
                .replace("LATIN-9", "ISO-8859-15");
            let web = if web == "WINDOWS-932" {
                "SHIFT-JIS".into()
            } else {
                web
            };
            let find = |name: &str| Encoding::for_label(name.as_bytes());
            Code::Known(
                find(&plain)
                    .or_else(|| find(&web))
                    .or_else(|| find(&web.replace('-', "_")))?,
            )
        }
    })
}

/// The text and how many characters were not understood.
fn decode(data: &[u8], code: Code) -> (String, usize) {
    match code {
        Code::Latin1 => (data.iter().map(|byte| char::from(*byte)).collect(), 0),
        Code::Ascii => {
            let bad = data.iter().filter(|byte| !byte.is_ascii()).count();
            let text = data.iter().map(|byte| {
                if byte.is_ascii() {
                    char::from(*byte)
                } else {
                    '\u{FFFD}'
                }
            });
            (text.collect(), bad)
        }
        Code::Utf32 { is_big, .. } => {
            let is_big = is_big || data.starts_with(&[0, 0, 0xFE, 0xFF]);
            let mut bad = usize::from(data.len() % 4 != 0);
            let text = data.as_chunks::<4>().0.iter().map(|unit| {
                let unit = [unit[0], unit[1], unit[2], unit[3]];
                let value = if is_big {
                    u32::from_be_bytes(unit)
                } else {
                    u32::from_le_bytes(unit)
                };
                char::from_u32(value).unwrap_or_else(|| {
                    bad += 1;
                    '\u{FFFD}'
                })
            });
            let text: String = text.collect();
            (
                text.strip_prefix('\u{FEFF}')
                    .map(str::to_owned)
                    .unwrap_or(text),
                bad,
            )
        }
        Code::Known(_) | Code::Utf16 { .. } => {
            let encoding = match code {
                Code::Known(encoding) => encoding,
                Code::Utf16 { is_big: true, .. } => UTF_16BE,
                Code::Utf16 { has_mark: true, .. } if data.starts_with(&[0xFE, 0xFF]) => UTF_16BE,
                _ => UTF_16LE,
            };
            let is_utf8 = encoding == UTF_8;
            let (text, has_errors) = match is_utf8 {
                true => encoding.decode_without_bom_handling(data),
                false => encoding.decode_with_bom_removal(data),
            };
            let bad = if has_errors {
                text.matches('\u{FFFD}').count().max(1)
            } else {
                0
            };
            (text.into_owned(), bad)
        }
    }
}

/// What to do with what the other encoding does not have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    Fail,
    Skip,
    Similar,
}

fn encode(text: &str, code: Code, missing: Missing) -> Result<Vec<u8>, char> {
    let mut all = vec![];
    if let Code::Utf16 { has_mark: true, .. } = code {
        all.extend([0xFF, 0xFE]);
    }
    if let Code::Utf32 { has_mark: true, .. } = code {
        all.extend([0xFF, 0xFE, 0, 0]);
    }
    if code == Code::Known(UTF_8) {
        return Ok(text.as_bytes().to_vec());
    }
    let mut buffer = [0; 4];
    for c in text.chars() {
        let done = match code {
            Code::Utf16 { is_big, .. } => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    all.extend(if is_big {
                        unit.to_be_bytes()
                    } else {
                        unit.to_le_bytes()
                    });
                }
                true
            }
            Code::Utf32 { is_big, .. } => {
                let value = u32::from(c);
                all.extend(if is_big {
                    value.to_be_bytes()
                } else {
                    value.to_le_bytes()
                });
                true
            }
            Code::Ascii | Code::Latin1 => {
                let most = if code == Code::Ascii { 0x7F } else { 0xFF };
                let fits = u32::from(c) <= most;
                if fits {
                    all.push(u32::from(c) as u8);
                }
                fits
            }
            Code::Known(encoding) => {
                let (bytes, _, has_errors) = encoding.encode(c.encode_utf8(&mut buffer));
                if !has_errors {
                    all.extend_from_slice(&bytes);
                }
                !has_errors
            }
        };
        if done {
            continue;
        }
        match missing {
            Missing::Fail => return Err(c),
            Missing::Skip => {}
            Missing::Similar => all.extend(similar(c).bytes()),
        }
    }
    Ok(all)
}

fn similar(c: char) -> &'static str {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => "a",
        'é' | 'è' | 'ê' | 'ë' => "e",
        'í' | 'ì' | 'î' | 'ï' => "i",
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => "o",
        'ú' | 'ù' | 'û' | 'ü' => "u",
        'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => "A",
        'É' | 'È' | 'Ê' | 'Ë' => "E",
        'Í' | 'Ì' | 'Î' | 'Ï' => "I",
        'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => "O",
        'Ú' | 'Ù' | 'Û' | 'Ü' => "U",
        'ñ' => "n",
        'Ñ' => "N",
        'ç' => "c",
        'Ç' => "C",
        '‘' | '’' => "'",
        '“' | '”' | '«' | '»' => "\"",
        '–' | '—' => "-",
        '…' => "...",
        '€' => "EUR",
        _ => "?",
    }
}

pub fn iconv(_: &str, args: Vec<String>) -> i32 {
    match convert(args) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("iconv: {error}");
            1
        }
    }
}

fn convert(args: Vec<String>) -> Result<(), String> {
    let parsed = args::parse(ICONV, args)?;
    if parsed.has('h') {
        crate::say(
            "Usage: iconv [-c] [-f encoding] [-t encoding] [-o output] [file ...]\n\
             With //IGNORE after the encoding, what it does not have is skipped, and with\n\
             //TRANSLIT it is changed by something similar.\n",
        );
        return Ok(());
    }
    if parsed.has('l') {
        crate::say(
            "UTF-8 UTF-16 UTF-16LE UTF-16BE UTF-32 UTF-32LE UTF-32BE US-ASCII ISO-8859-1\n\
             CP1252 and the rest of the Encoding Standard: https://encoding.spec.whatwg.org\n",
        );
        return Ok(());
    }
    let find = |option| {
        let name = parsed.value(option).unwrap_or("");
        let (plain, how) = name.split_once("//").unwrap_or((name, ""));
        let error = || format!("conversion from or to '{name}' is not supported");
        Ok::<_, String>((code(plain).ok_or_else(error)?, how.to_ascii_uppercase()))
    };
    let (from, _) = find('f')?;
    let (to, how) = find('t')?;
    let missing = if how.contains("TRANSLIT") {
        Missing::Similar
    } else if parsed.has('c') || how.contains("IGNORE") {
        Missing::Skip
    } else {
        Missing::Fail
    };
    let mut names = parsed.operands.clone();
    if names.is_empty() {
        names.push("-".into());
    }
    let mut data = vec![];
    for name in names {
        let read = crate::read(&name);
        data.extend(read.map_err(|error| format!("{name}: {}", crate::reason(&error)))?);
    }
    let (mut text, bad) = decode(&data, from);
    if bad > 0 {
        if missing == Missing::Fail {
            return Err("illegal input sequence".into());
        }
        text.retain(|c| c != '\u{FFFD}');
    }
    let result = encode(&text, to, missing).map_err(|c| {
        format!(
            "cannot convert '{c}' to {}",
            parsed.value('t').unwrap_or("UTF-8")
        )
    })?;
    let written = match parsed.value('o') {
        Some(name) => std::fs::write(crate::path(name), &result),
        None => {
            let mut output = crate::output();
            output.write_all(&result).and_then(|()| output.flush())
        }
    };
    written.map_err(|error| crate::reason(&error))
}
