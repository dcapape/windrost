//! `cygpath`: from the paths of Unix to those of Windows, and back.

use std::path::PathBuf;

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('u', "unix", Takes::Nothing),
    ('w', "windows", Takes::Nothing),
    ('m', "mixed", Takes::Nothing),
    ('d', "dos", Takes::Nothing),
    ('t', "type", Takes::Value),
    ('a', "absolute", Takes::Nothing),
    ('l', "long-name", Takes::Nothing),
    ('s', "short-name", Takes::Nothing),
    ('p', "path", Takes::Nothing),
    ('i', "ignore", Takes::Nothing),
    ('f', "file", Takes::Value),
    ('H', "homeroot", Takes::Nothing),
    ('S', "sysdir", Takes::Nothing),
    ('W', "windir", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

/// `/c/x` is `C:/x`, `/tmp` is the folder for temporary files and `/dev/null` is `NUL`. The rest
/// is left as it is.
pub fn from_unix(name: &str) -> PathBuf {
    translate(name).unwrap_or_else(|| name.into()).into()
}

fn translate(name: &str) -> Option<String> {
    if name == "/dev/null" {
        return Some("NUL".into());
    }
    let is_inside = |rest: &str| rest.is_empty() || rest.starts_with('/');
    if let Some(rest) = name.strip_prefix("/tmp").filter(|rest| is_inside(rest)) {
        let folder = std::env::temp_dir().to_string_lossy().replace('\\', "/");
        return Some(format!("{}{rest}", folder.trim_end_matches('/')));
    }
    let rest = name
        .strip_prefix("/cygdrive")
        .filter(|rest| is_inside(rest))
        .unwrap_or(name);
    let mut chars = rest.strip_prefix('/')?.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let rest = Some(chars.as_str()).filter(|rest| is_inside(rest))?;
    let rest = if rest.is_empty() { "/" } else { rest };
    Some(format!("{}:{rest}", drive.to_ascii_uppercase()))
}

fn to_unix(name: &str) -> String {
    let name = name.replace('\\', "/");
    let name = match name.strip_prefix("//?/") {
        Some(rest) => rest.to_owned(),
        None => name,
    };
    if name.eq_ignore_ascii_case("nul") {
        return "/dev/null".into();
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let rest = &name[2..];
        let drive = name[..1].to_lowercase();
        return match rest {
            "" => format!("/{drive}"),
            _ if rest.starts_with('/') => format!("/{drive}{rest}"),
            _ => format!("/{drive}/{rest}"),
        };
    }
    name
}

/// Without the `.` and the `..`, and from the current folder.
fn absolute(name: &str) -> String {
    let path = translate(name).unwrap_or_else(|| name.into());
    let path = std::path::absolute(&path).map_or(path, |path| path.to_string_lossy().into());
    let path = path.replace('\\', "/");
    let start = if path.starts_with("//") { "//" } else { "" };
    let mut parts: Vec<&str> = vec![];
    for part in path[start.len()..].split('/') {
        match part {
            "." => {}
            ".." if parts.len() > 1 => {
                parts.pop();
            }
            ".." => {}
            _ => parts.push(part),
        }
    }
    let path = format!("{start}{}", parts.join("/"));
    if path.ends_with(':') {
        path + "/"
    } else {
        path
    }
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    let parsed = match args::parse(OPTIONS, args) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("cygpath: {error}");
            return 1;
        }
    };
    if parsed.has('h') {
        crate::say(
            "Usage: cygpath [-u|-w|-m] [-a] [-p] name ...\n\
             \x20      cygpath [-H|-S|-W]\n\
             \x20 -u, --unix      /c/Windows (what it does if nothing is said)\n\
             \x20 -w, --windows   C:\\Windows\n\
             \x20 -m, --mixed     C:/Windows\n\
             \x20 -a, --absolute  from the root of the drive\n\
             \x20 -p, --path      they are lists, such as PATH\n\
             \x20 -f, --file      read the names from a file, or - for the input\n",
        );
        return 0;
    }
    let mut kind = 'u';
    for (option, value) in &parsed.options {
        kind = match (option, value.as_str()) {
            ('u' | 'w' | 'm', _) => *option,
            ('d', _) => 'w',
            ('t', "unix") => 'u',
            ('t', "windows" | "dos") => 'w',
            ('t', "mixed") => 'm',
            _ => kind,
        };
    }
    let is_absolute = parsed.has('a');
    let one = |name: &str| {
        let name = if is_absolute {
            absolute(name)
        } else {
            name.to_owned()
        };
        match kind {
            'u' => to_unix(&name),
            _ => {
                let name = translate(&name).unwrap_or(name);
                if kind == 'w' {
                    name.replace('/', "\\")
                } else {
                    name.replace('\\', "/")
                }
            }
        }
    };
    let list = |names: &str| {
        let is_windows = names.contains(';') || names.as_bytes().get(1) == Some(&b':');
        let parts = names.split(if is_windows { ';' } else { ':' });
        let parts: Vec<_> = parts.filter(|part| !part.is_empty()).map(one).collect();
        parts.join(if kind == 'u' { ":" } else { ";" })
    };
    let mut names = parsed.operands.clone();
    let folder = |name| std::env::var(name).unwrap_or_default();
    for (option, value) in &parsed.options {
        match option {
            'W' => names.push(folder("SystemRoot")),
            'S' => names.push(folder("SystemRoot") + "\\System32"),
            'H' => {
                let home = folder("USERPROFILE");
                names.push(home.rsplit_once('\\').map_or("", |(users, _)| users).into());
            }
            'f' => match crate::read(value) {
                Ok(text) => {
                    names.extend(String::from_utf8_lossy(&text).lines().map(str::to_owned));
                }
                Err(error) => {
                    eprintln!("cygpath: {value}: {}", crate::reason(&error));
                    return 1;
                }
            },
            _ => {}
        }
    }
    if names.is_empty() {
        eprintln!("cygpath: missing operand");
        return 1;
    }
    for name in names {
        if name.is_empty() && !parsed.has('i') {
            eprintln!("cygpath: can't convert empty path");
            return 1;
        }
        let name = if parsed.has('p') {
            list(&name)
        } else {
            one(&name)
        };
        crate::say(&(name + "\n"));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        assert_eq!(translate("/c/Windows").as_deref(), Some("C:/Windows"));
        assert_eq!(translate("/c").as_deref(), Some("C:/"));
        assert_eq!(translate("/cygdrive/d/x").as_deref(), Some("D:/x"));
        assert_eq!(translate("/usr/bin"), None);
        assert_eq!(to_unix(r"C:\Windows\x"), "/c/Windows/x");
        assert_eq!(to_unix("a\\b"), "a/b");
    }
}
