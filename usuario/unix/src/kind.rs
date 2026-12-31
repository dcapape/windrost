//! `file`: what a file is, by what it has inside.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('b', "brief", Takes::Nothing),
    ('i', "mime", Takes::Nothing),
    ('T', "mime-type", Takes::Nothing),
    ('C', "mime-encoding", Takes::Nothing),
    ('f', "files-from", Takes::Value),
    ('F', "separator", Takes::Value),
    ('L', "dereference", Takes::Nothing),
    ('k', "keep-going", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

/// Where the mark is, the mark, what it is and its MIME type.
const MARKS: &[(usize, &[u8], &str, &str)] = &[
    (0, b"\x89PNG\r\n\x1A\n", "PNG image data", "image/png"),
    (0, b"\xFF\xD8\xFF", "JPEG image data", "image/jpeg"),
    (0, b"GIF87a", "GIF image data, version 87a", "image/gif"),
    (0, b"GIF89a", "GIF image data, version 89a", "image/gif"),
    (
        8,
        b"WEBP",
        "RIFF (little-endian) data, Web/P image",
        "image/webp",
    ),
    (
        8,
        b"WAVE",
        "RIFF (little-endian) data, WAVE audio",
        "audio/x-wav",
    ),
    (
        8,
        b"AVI ",
        "RIFF (little-endian) data, AVI",
        "video/x-msvideo",
    ),
    (0, b"BM", "PC bitmap", "image/bmp"),
    (
        0,
        b"\0\0\x01\0",
        "MS Windows icon resource",
        "image/vnd.microsoft.icon",
    ),
    (0, b"II*\0", "TIFF image data, little-endian", "image/tiff"),
    (0, b"MM\0*", "TIFF image data, big-endian", "image/tiff"),
    (0, b"%PDF-", "PDF document", "application/pdf"),
    (
        0,
        b"%!PS",
        "PostScript document text",
        "application/postscript",
    ),
    (0, b"{\\rtf", "Rich Text Format data", "text/rtf"),
    (0, b"PK\x03\x04", "Zip archive data", "application/zip"),
    (
        0,
        b"PK\x05\x06",
        "Zip archive data (empty)",
        "application/zip",
    ),
    (0, b"\x1F\x8B", "gzip compressed data", "application/gzip"),
    (0, b"BZh", "bzip2 compressed data", "application/x-bzip2"),
    (0, b"\xFD7zXZ\0", "XZ compressed data", "application/x-xz"),
    (
        0,
        b"\x28\xB5\x2F\xFD",
        "Zstandard compressed data",
        "application/zstd",
    ),
    (
        0,
        b"7z\xBC\xAF\x27\x1C",
        "7-zip archive data",
        "application/x-7z-compressed",
    ),
    (0, b"Rar!\x1A\x07", "RAR archive data", "application/x-rar"),
    (
        0,
        b"MSCF",
        "Microsoft Cabinet archive data",
        "application/vnd.ms-cab-compressed",
    ),
    (257, b"ustar", "POSIX tar archive", "application/x-tar"),
    (
        0,
        b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1",
        "Composite Document File V2 Document",
        "application/x-ole-storage",
    ),
    (0, b"\x7FELF", "ELF", "application/x-executable"),
    (
        0,
        b"\xCA\xFE\xBA\xBE",
        "compiled Java class data",
        "application/x-java-applet",
    ),
    (
        0,
        b"\0asm",
        "WebAssembly (wasm) binary module",
        "application/wasm",
    ),
    (
        0,
        b"SQLite format 3\0",
        "SQLite 3.x database",
        "application/vnd.sqlite3",
    ),
    (0, b"OggS", "Ogg data", "application/ogg"),
    (0, b"fLaC", "FLAC audio bitstream data", "audio/flac"),
    (0, b"ID3", "Audio file with ID3", "audio/mpeg"),
    (4, b"ftyp", "ISO Media", "video/mp4"),
    (0, b"\x1A\x45\xDF\xA3", "Matroska data", "video/x-matroska"),
    (0, b"\0\x01\0\0\0", "TrueType Font data", "font/sfnt"),
    (
        0,
        b"OTTO",
        "OpenType font data",
        "application/vnd.ms-opentype",
    ),
    (0, b"wOFF", "Web Open Font Format", "font/woff"),
    (0, b"wOF2", "Web Open Font Format (Version 2)", "font/woff2"),
    (
        0,
        b"!<arch>\n",
        "current ar archive",
        "application/x-archive",
    ),
    (
        0,
        b"L\0\0\0\x01\x14\x02\0",
        "MS Windows shortcut",
        "application/x-ms-shortcut",
    ),
    (
        0,
        b"regf",
        "MS Windows registry file, NT/2000 or above",
        "application/octet-stream",
    ),
    (
        0x8001,
        b"CD001",
        "ISO 9660 CD-ROM filesystem data",
        "application/x-iso9660-image",
    ),
];

/// What it is, its MIME type and its encoding.
type Kind = (String, &'static str, &'static str);

fn image(start: &[u8], file: &mut (impl Read + Seek)) -> Option<Kind> {
    let word =
        |bytes: &[u8], at: usize| Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]));
    let at = u32::from_le_bytes(start.get(0x3C..0x40)?.try_into().ok()?);
    let mut header = [0; 0x60];
    file.seek(SeekFrom::Start(at.into())).ok()?;
    file.read_exact(&mut header).ok()?;
    if !header.starts_with(b"PE\0\0") {
        return None;
    }
    let is_wide = word(&header, 24)? == 0x20B;
    let is_library = word(&header, 22)? & 0x2000 != 0;
    let system = match word(&header, 24 + 68)? {
        1 => "native",
        2 => "GUI",
        3 => "console",
        10..=13 => "EFI application",
        _ => "unknown",
    };
    let machine = match word(&header, 4)? {
        0x14C => "Intel 80386",
        0x8664 => "x86-64",
        0xAA64 => "Aarch64",
        _ => "unknown machine",
    };
    let format = if is_wide { "PE32+" } else { "PE32" };
    let library = if is_library { " (DLL)" } else { "" };
    let text = format!("{format} executable{library} ({system}) {machine}, for MS Windows");
    Some((
        text,
        "application/vnd.microsoft.portable-executable",
        "binary",
    ))
}

fn text(start: &[u8], is_whole: bool) -> Option<Kind> {
    let (name, encoding, text) = if let Some(text) = start.strip_prefix(b"\xFF\xFE") {
        let units = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]));
        (
            "Unicode text, UTF-16, little-endian text",
            "utf-16le",
            String::from_utf16_lossy(&units.collect::<Vec<_>>()),
        )
    } else if let Some(text) = start.strip_prefix(b"\xFE\xFF") {
        let units = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_be_bytes([unit[0], unit[1]]));
        (
            "Unicode text, UTF-16, big-endian text",
            "utf-16be",
            String::from_utf16_lossy(&units.collect::<Vec<_>>()),
        )
    } else {
        let is_text = |byte: &u8| *byte >= 0x20 && *byte != 0x7F || matches!(byte, 7..=13 | 0x1B);
        if !start.iter().all(is_text) {
            return None;
        }
        match str::from_utf8(start) {
            _ if start.is_ascii() => (
                "ASCII text",
                "us-ascii",
                String::from_utf8_lossy(start).into(),
            ),
            Ok(text) if start.starts_with(b"\xEF\xBB\xBF") => (
                "Unicode text, UTF-8 (with BOM) text",
                "utf-8",
                text[3..].into(),
            ),
            Ok(text) => ("Unicode text, UTF-8 text", "utf-8", text.into()),
            // The last character may be cut.
            Err(error) if !is_whole && error.valid_up_to() + 4 > start.len() => (
                "Unicode text, UTF-8 text",
                "utf-8",
                String::from_utf8_lossy(start).into(),
            ),
            Err(_) => {
                let text = start.iter().map(|byte| char::from(*byte)).collect();
                ("ISO-8859 text", "iso-8859-1", text)
            }
        }
    };
    let trimmed = text.trim_start();
    let lower: String = trimmed.chars().take(200).collect::<String>().to_lowercase();
    let first = text.lines().next().unwrap_or("");
    let mut mime = "text/plain";
    let mut kind = String::new();
    if let Some(program) = first.strip_prefix("#!") {
        let mut words = program.split_whitespace();
        let path = words.next().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or(path);
        let name = if name == "env" {
            words.find(|word| !word.starts_with('-')).unwrap_or(name)
        } else {
            name
        };
        (kind, mime) = match name {
            "sh" | "dash" => ("POSIX shell script, ".into(), "text/x-shellscript"),
            "bash" => ("Bourne-Again shell script, ".into(), "text/x-shellscript"),
            _ if name.starts_with("python") => ("Python script, ".into(), "text/x-script.python"),
            "node" => ("Node.js script, ".into(), "application/javascript"),
            "perl" => ("Perl script text, ".into(), "text/x-perl"),
            _ => (format!("a {} script, ", program.trim()), "text/plain"),
        };
    } else if lower.starts_with("<?xml") {
        (kind, mime) = ("XML 1.0 document, ".into(), "text/xml");
    } else if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        (kind, mime) = ("HTML document, ".into(), "text/html");
    } else if lower.starts_with("<svg") {
        (kind, mime) = (
            "SVG Scalable Vector Graphics image, ".into(),
            "image/svg+xml",
        );
    } else if is_whole && is_json(trimmed) {
        return Some(("JSON text data".into(), "application/json", encoding));
    } else if first.starts_with("diff --git ")
        || first.starts_with("--- ") && text.contains("\n+++ ")
    {
        (kind, mime) = ("unified diff output, ".into(), "text/x-diff");
    }
    let mut ends = String::new();
    let (all, windows) = (text.matches('\n').count(), text.matches("\r\n").count());
    if windows > 0 && windows == all {
        ends = ", with CRLF line terminators".into();
    } else if windows > 0 {
        ends = ", with CRLF, LF line terminators".into();
    } else if all == 0 {
        ends = ", with no line terminators".into();
    }
    if text.lines().any(|line| line.len() > 300) {
        let longest = text.lines().map(str::len).max().unwrap_or(0);
        ends.insert_str(0, &format!(", with very long lines ({longest})"));
    }
    if text.contains('\x1B') {
        ends.push_str(", with escape sequences");
    }
    let name = if kind.is_empty() {
        name.to_owned()
    } else {
        format!("{name} executable")
    };
    let name = if kind.contains("script") {
        name
    } else {
        name.replace(" executable", "")
    };
    Some((format!("{kind}{name}{ends}"), mime, encoding))
}

/// Whether the braces, the brackets and the quotes of the whole text match.
fn is_json(text: &str) -> bool {
    if !text.starts_with(['{', '[']) {
        return false;
    }
    let after = text[1..].trim_start();
    let starts = ['"', '}', ']', '{', '[', '-', 't', 'f', 'n'];
    if !after.starts_with(starts) && !after.starts_with(|c: char| c.is_ascii_digit()) {
        return false;
    }
    let (mut open, mut in_text, mut escaped) = (vec![], false, false);
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if in_text => escaped = true,
            '"' => in_text = !in_text,
            _ if in_text => {}
            '{' => open.push('}'),
            '[' => open.push(']'),
            '}' | ']' => {
                if open.pop() != Some(c) {
                    return false;
                }
                if open.is_empty() {
                    return text[at + 1..].trim().is_empty();
                }
            }
            _ => {}
        }
    }
    false
}

fn look(start: &[u8], is_whole: bool, file: &mut (impl Read + Seek)) -> Kind {
    if start.is_empty() {
        return ("empty".into(), "inode/x-empty", "binary");
    }
    if start.starts_with(b"MZ") {
        return image(start, file).unwrap_or_else(|| {
            (
                "MS-DOS executable".into(),
                "application/x-dosexec",
                "binary",
            )
        });
    }
    let has = |at: &usize, mark: &[u8]| start.get(*at..).is_some_and(|rest| rest.starts_with(mark));
    // Two letters are not enough for what may be a text.
    let plain = text(start, is_whole);
    let found = MARKS
        .iter()
        .find(|(at, mark, ..)| has(at, mark) && (mark.len() > 2 || plain.is_none()));
    if let Some((_, _, name, mime)) = found {
        let name = match *name {
            "PNG image data" => match start.get(16..26) {
                Some(size) => {
                    let number = |at: usize| {
                        u32::from_be_bytes([size[at], size[at + 1], size[at + 2], size[at + 3]])
                    };
                    let color = match size[9] {
                        0 => "grayscale",
                        2 => "RGB",
                        3 => "colormap",
                        4 => "gray+alpha",
                        _ => "RGBA",
                    };
                    format!(
                        "{name}, {} x {}, {}-bit/color {color}",
                        number(0),
                        number(4),
                        size[8]
                    )
                }
                None => (*name).into(),
            },
            "ELF" => {
                let bits = if start.get(4) == Some(&2) {
                    "64-bit"
                } else {
                    "32-bit"
                };
                let order = if start.get(5) == Some(&2) {
                    "MSB"
                } else {
                    "LSB"
                };
                format!("ELF {bits} {order} executable")
            }
            _ => (*name).into(),
        };
        // The documents of Office are ZIPs with these folders.
        let inside = |name: &[u8]| start.windows(name.len()).any(|part| part == name);
        if *mime == "application/zip" {
            for (folder, name, mime) in [
                (
                    &b"word/"[..],
                    "Microsoft Word 2007+",
                    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                ),
                (
                    b"xl/",
                    "Microsoft Excel 2007+",
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    b"ppt/",
                    "Microsoft PowerPoint 2007+",
                    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                ),
                (
                    b"META-INF/",
                    "Java archive data (JAR)",
                    "application/java-archive",
                ),
            ] {
                if inside(folder) {
                    return (name.into(), mime, "binary");
                }
            }
        }
        let encoding = plain.map_or("binary", |(_, _, encoding)| encoding);
        return (name, mime, encoding);
    }
    plain.unwrap_or_else(|| ("data".into(), "application/octet-stream", "binary"))
}

fn kind(path: &Path) -> io::Result<Kind> {
    if path.is_dir() {
        return Ok(("directory".into(), "inode/directory", "binary"));
    }
    let mut file = File::open(path)?;
    let mut start = vec![];
    // Up to where the mark of the ISOs is.
    const LIMIT: u64 = 1 << 20;
    (&mut file).take(LIMIT).read_to_end(&mut start)?;
    Ok(look(&start, (start.len() as u64) < LIMIT, &mut file))
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    let parsed = match args::parse(OPTIONS, args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("file: {error}");
            return 1;
        }
    };
    if parsed.has('h') {
        crate::say(
            "Usage: file [option ...] file ...\n\
             \x20 -b, --brief          without the names\n\
             \x20 -i, --mime           the MIME type and the encoding\n\
             \x20     --mime-type      only the type\n\
             \x20     --mime-encoding  only the encoding\n\
             \x20 -f, --files-from     read the names from a file\n",
        );
        return 0;
    }
    let mut names = vec![];
    if let Some(list) = parsed.value('f') {
        match crate::read(list) {
            Ok(text) => names.extend(String::from_utf8_lossy(&text).lines().map(str::to_owned)),
            Err(error) => {
                eprintln!("file: {list}: {}", crate::reason(&error));
                return 1;
            }
        }
    }
    names.extend(parsed.operands.iter().cloned());
    if names.is_empty() {
        eprintln!("Usage: file [option ...] file ...");
        return 1;
    }
    let width = names
        .iter()
        .map(|name| name.chars().count())
        .max()
        .unwrap_or(0);
    for name in &names {
        let found = if name == "-" {
            crate::read("-").map(|data| look(&data, true, &mut io::Cursor::new(&data)))
        } else {
            kind(&crate::path(name))
        };
        let text = match found {
            Ok((_, mime, encoding)) if parsed.has('i') => format!("{mime}; charset={encoding}"),
            Ok((_, mime, _)) if parsed.has('T') => mime.into(),
            Ok((_, _, encoding)) if parsed.has('C') => encoding.into(),
            Ok((text, ..)) => text,
            Err(error) => format!("cannot open `{name}' ({})", crate::reason(&error)),
        };
        if parsed.has('b') {
            crate::say(&format!("{text}\n"));
            continue;
        }
        let shown = if name == "-" { "/dev/stdin" } else { name };
        let blanks = " ".repeat(width.saturating_sub(shown.chars().count()));
        crate::say(&format!(
            "{shown}{} {blanks}{text}\n",
            parsed.value('F').unwrap_or(":")
        ));
    }
    0
}
