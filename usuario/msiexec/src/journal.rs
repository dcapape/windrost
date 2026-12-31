//! What each product has put in place, so that it can be removed. Windows keeps the whole package
//! and reads it again; here a list is enough, which does not take up 170 MB.
//!
//! It is one text file per product in `C:\Windows\Installer`, with one item per line and its parts
//! separated by tabs. That of what is installed for the user alone, without the rights of an
//! administrator, is in a folder of the user: whoever has them does not look at it, because any
//! program could have written it.

use crate::{FAILED, Result, Stop};
use ordenes::elevation::is_elevated;
use ordenes::registry::{self, Path as Key, READ, WRITE};
use std::{env, fs, io};

const FOLDER: &str = r"C:\Windows\Installer";
const PRODUCTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Clone, PartialEq)]
pub enum Item {
    Folder(String),
    File(String),
    /// On removing the product, the files that match are deleted from that folder.
    Files(String, String),
    /// A key, which is deleted if it is empty. `u32` is the registry view.
    Key(u32, String),
    /// A key that is deleted with whatever it has inside.
    Tree(u32, String),
    Value(u32, String, String),
    /// Part of an environment variable: key, name and what has been added to it.
    Part(String, String, String),
    /// What is done with a service: see `service.rs`.
    Service(String, i32),
}

/// What is known about a product and everything it has put in place, in order.
#[derive(Clone, Default)]
pub struct Journal {
    /// `{XXXXXXXX-…}`.
    pub product: String,
    pub name: String,
    pub version: String,
    /// The one shared by all its versions.
    pub family: String,
    pub language: String,
    /// For all users.
    pub machine: bool,
    /// Installed without the rights of an administrator, and removed without them.
    pub own: bool,
    pub items: Vec<Item>,
}

fn list(item: &Item) -> Vec<String> {
    let texts = |parts: &[&str]| parts.iter().map(|part| part.to_string()).collect();
    match item {
        Item::Folder(path) => texts(&["carpeta", path]),
        Item::File(path) => texts(&["archivo", path]),
        Item::Files(folder, pattern) => texts(&["archivos", folder, pattern]),
        Item::Key(view, key) => texts(&["clave", &view.to_string(), key]),
        Item::Tree(view, key) => texts(&["rama", &view.to_string(), key]),
        Item::Value(view, key, name) => texts(&["valor", &view.to_string(), key, name]),
        Item::Part(key, name, part) => texts(&["variable", key, name, part]),
        Item::Service(name, events) => texts(&["servicio", name, &events.to_string()]),
    }
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// Whether a name matches one that may contain `*` and `?`. They are already in lowercase.
pub fn matches(pattern: &[char], name: &[char]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        (['*', rest @ ..], _) => (0..=name.len()).any(|at| matches(rest, &name[at..])),
        (['?', rest @ ..], [_, after @ ..]) => matches(rest, after),
        ([a, rest @ ..], [b, after @ ..]) => a == b && matches(rest, after),
        _ => false,
    }
}

pub fn delete_files(folder: &str, pattern: &str) {
    let lower = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let pattern = lower(if pattern == "*.*" { "*" } else { pattern });
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if matches(&pattern, &lower(&entry.file_name().to_string_lossy())) {
            // Folders are not files, and it fails with them.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The keys where the data of each installed product is.
pub fn product_key(machine: bool, product: &str) -> String {
    let root = if machine { "HKLM" } else { "HKCU" };
    format!(r"{root}\{PRODUCTS}\{product}")
}

fn folder(own: bool) -> String {
    match own {
        true => {
            let profile = env::var("USERPROFILE").unwrap_or(r"C:\Users\Public".into());
            format!(r"{profile}\AppData\Local\Installer")
        }
        false => FOLDER.into(),
    }
}

impl Journal {
    fn path(&self) -> String {
        format!(r"{}\{}.txt", folder(self.own), self.product)
    }

    /// Where the icons go.
    pub fn icon_folder(&self) -> String {
        format!(r"{}\{}", folder(self.own), self.product)
    }

    pub fn load(product: &str) -> Option<Self> {
        let find = |own| Self::load_from(product, own);
        find(false).or_else(|| (!is_elevated()).then(|| find(true))?)
    }

    fn load_from(product: &str, own: bool) -> Option<Self> {
        // It comes from the command line, and it is the name of a file.
        let plain = |c: char| c.is_ascii_alphanumeric() || "{}-".contains(c);
        if product.is_empty() || !product.chars().all(plain) {
            return None;
        }
        let mut journal = Self {
            product: product.to_uppercase(),
            own,
            ..Self::default()
        };
        let text = fs::read_to_string(journal.path()).ok()?;
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let view = |text: &str| text.parse().unwrap_or(0);
            let item = match parts[..] {
                ["producto", name, version, family, language, scope] => {
                    journal.name = name.into();
                    journal.version = version.into();
                    journal.family = family.into();
                    journal.language = language.into();
                    journal.machine = scope == "equipo";
                    continue;
                }
                ["carpeta", path] => Item::Folder(path.into()),
                ["archivo", path] => Item::File(path.into()),
                ["archivos", folder, pattern] => Item::Files(folder.into(), pattern.into()),
                ["clave", number, key] => Item::Key(view(number), key.into()),
                ["rama", number, key] => Item::Tree(view(number), key.into()),
                ["valor", number, key, name] => Item::Value(view(number), key.into(), name.into()),
                ["variable", key, name, part] => Item::Part(key.into(), name.into(), part.into()),
                ["servicio", name, events] => {
                    Item::Service(name.into(), events.parse().unwrap_or(0))
                }
                _ => continue,
            };
            journal.items.push(item);
        }
        Some(journal)
    }

    /// All the installed products.
    pub fn all() -> Vec<Self> {
        let places: &[bool] = match is_elevated() {
            true => &[false],
            false => &[false, true],
        };
        let all = places.iter().flat_map(|&own| {
            let entries = fs::read_dir(folder(own)).into_iter().flatten().flatten();
            let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
            names.filter_map(move |name| Self::load_from(name.strip_suffix(".txt")?, own))
        });
        all.collect()
    }

    pub fn save(&self) -> Result {
        let scope = if self.machine { "equipo" } else { "usuario" };
        let known = [&self.name, &self.version, &self.family, &self.language];
        let mut parts = vec!["producto".to_string()];
        parts.extend(known.map(|text| text.replace(['\t', '\r', '\n'], " ")));
        parts.push(scope.into());
        let mut text = parts.join("\t") + "\r\n";
        for item in &self.items {
            let line = list(item).join("\t");
            // With a line break in a name it could not be read back.
            if !line.contains(['\r', '\n']) {
                text += &(line + "\r\n");
            }
        }
        let saved =
            fs::create_dir_all(folder(self.own)).and_then(|()| fs::write(self.path(), text));
        saved.map_err(|error| Stop {
            code: FAILED,
            text: format!("No se puede apuntar lo instalado: {error}"),
        })
    }

    pub fn add(&mut self, item: Item) {
        if !self.items.contains(&item) {
            self.items.push(item);
        }
    }

    /// Removes everything, from last to first, and returns the files it could not remove.
    pub fn undo(&self) -> Vec<String> {
        let mut left = Vec::new();
        for item in self.items.iter().rev() {
            match item {
                // Only if it is empty.
                Item::Folder(path) => _ = fs::remove_dir(path),
                Item::File(path) => {
                    if fs::remove_file(path).is_err_and(|error| !is_missing(&error)) {
                        left.push(path.clone());
                    }
                }
                Item::Files(folder, pattern) => delete_files(folder, pattern),
                Item::Key(view, key) => delete_empty(*view, key),
                Item::Tree(view, key) => {
                    if let Some(key) = Key::parse(key) {
                        let _ = registry::delete(&key, *view);
                    }
                }
                Item::Value(view, key, name) => {
                    let key = Key::parse(key).and_then(|key| key.open(WRITE | view).ok());
                    if let Some(key) = key {
                        let _ = key.delete_value(name);
                    }
                }
                Item::Part(key, name, part) => remove_part(key, name, part),
                Item::Service(name, events) => crate::service::undo(name, *events),
            }
        }
        left
    }

    /// Removes the product and forgets it.
    pub fn remove(&self) -> Vec<String> {
        let left = self.undo();
        let _ = fs::remove_dir_all(self.icon_folder());
        if let Some(key) = Key::parse(&product_key(self.machine, &self.product)) {
            let _ = registry::delete(&key, 0);
        }
        let _ = fs::remove_file(self.path());
        left
    }
}

fn delete_empty(view: u32, key: &str) {
    let Some(path) = Key::parse(key) else { return };
    let is_empty = path.open(READ | view).is_ok_and(|key| {
        key.children().is_ok_and(|keys| keys.is_empty())
            && key.values().is_ok_and(|values| values.is_empty())
    });
    if is_empty {
        let _ = registry::delete(&path, view);
    }
}

fn remove_part(key: &str, name: &str, part: &str) {
    let key = Key::parse(key).and_then(|key| key.open(READ | WRITE).ok());
    let Some((key, value)) = key.and_then(|key| key.value(name).ok().map(|value| (key, value)))
    else {
        return;
    };
    let text = registry::until_null(&registry::units(&value.data));
    let same = |other: &str| other.eq_ignore_ascii_case(part);
    let rest: Vec<&str> = text.split(';').filter(|other| !same(other)).collect();
    let rest = rest.join(";");
    // With nothing else in it, the variable was only its own.
    let _ = match rest.is_empty() {
        true => key.delete_value(name),
        false => key.set(name, value.kind, &registry::text_data(&rest)),
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn patterns() {
        let chars = |text: &str| -> Vec<char> { text.chars().collect() };
        for (pattern, name, expected) in [
            ("*", "a.txt", true),
            ("*.log", "a.log", true),
            ("*.log", "a.log.1", false),
            ("a?c.*", "abc.d", true),
            ("abc", "abcd", false),
        ] {
            assert_eq!(
                super::matches(&chars(pattern), &chars(name)),
                expected,
                "{pattern}"
            );
        }
    }
}
