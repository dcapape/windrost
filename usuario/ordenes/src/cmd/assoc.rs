//! `assoc` and `ftype`: which kind of file each extension is, and with which program each kind is
//! opened.

use ordenes::registry::{
    Answer, EXPAND_SZ, FILE_NOT_FOUND, Path, READ, SZ, WRITE, text_data, units, until_null,
};
use ordenes::{Result, failure, say};

fn root() -> Path {
    Path::parse("HKCR").expect("it is one of the roots")
}

/// The default value of a key, if it has a text.
fn default(path: &Path) -> Option<String> {
    let value = path.open(READ).ok()?.value("").ok()?;
    let text = until_null(&units(&value.data));
    (!text.is_empty()).then_some(text)
}

fn save(path: &Path, kind: u32, text: &str) -> Result {
    let done = match text {
        "" => match path.open(WRITE).and_then(|key| key.delete_value("")) {
            Err(FILE_NOT_FOUND) => Ok(()),
            done => done,
        },
        _ => create(path, kind, text),
    };
    done.map_err(|_| failure(1, "Access is denied."))
}

fn create(path: &Path, kind: u32, text: &str) -> Answer {
    let (key, _) = path.create(WRITE)?;
    key.set("", kind, &text_data(text))
}

fn command_of(kind: &str) -> Path {
    root().child(kind).child(r"shell\open\command")
}

/// The keys of the root that the filter wants, each with its text, in order.
fn all(wanted: impl Fn(&str) -> bool, text: impl Fn(&str) -> Option<String>) {
    let mut names = root()
        .open(READ)
        .and_then(|key| key.children())
        .unwrap_or_default();
    names.retain(|name| wanted(name));
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    for name in names {
        if let Some(text) = text(&name) {
            say!("{name}={text}");
        }
    }
}

/// Without the quotes around the whole, as in `assoc ".txt=a"`.
fn clean(text: &str) -> &str {
    let text = text.trim();
    let inside = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'));
    inside
        .filter(|inside| !inside.contains('"'))
        .unwrap_or(text)
}

pub fn assoc(text: &str) -> Result<u8> {
    let text = clean(text);
    if text.is_empty() {
        all(
            |name| name.starts_with('.'),
            |name| default(&root().child(name)),
        );
        return Ok(0);
    }
    let (extension, kind) = match text.split_once('=') {
        Some((extension, kind)) => (extension.trim(), Some(kind.trim())),
        None => (text, None),
    };
    if extension.is_empty() || extension.contains('\\') {
        return Err(failure(1, "The syntax of the command is incorrect."));
    }
    let path = root().child(extension);
    let missing = || {
        failure(
            1,
            format!("File association not found for extension {extension}"),
        )
    };
    match kind {
        None => say!("{extension}={}", default(&path).ok_or_else(missing)?),
        Some("") => save(&path, SZ, "")?,
        Some(kind) => {
            save(&path, SZ, kind)?;
            say!("{extension}={kind}");
        }
    }
    Ok(0)
}

pub fn ftype(text: &str) -> Result<u8> {
    // The command has its own quotes.
    let text = text.trim();
    if text.is_empty() {
        all(
            |name| !name.starts_with('.'),
            |name| default(&command_of(name)),
        );
        return Ok(0);
    }
    let (kind, command) = match text.split_once('=') {
        Some((kind, command)) => (kind.trim(), Some(command.trim())),
        None => (text, None),
    };
    if kind.is_empty() || kind.contains('\\') {
        return Err(failure(1, "The syntax of the command is incorrect."));
    }
    let path = command_of(kind);
    let missing = || {
        let text = format!("File type '{kind}' not found or no open command associated with it.");
        failure(2, text)
    };
    match command {
        None => say!("{kind}={}", default(&path).ok_or_else(missing)?),
        Some("") => save(&path, EXPAND_SZ, "")?,
        Some(command) => {
            save(&path, EXPAND_SZ, command)?;
            say!("{kind}={command}");
        }
    }
    Ok(0)
}
