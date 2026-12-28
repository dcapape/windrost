//! Lo que ha puesto cada producto, para poder quitarlo. Windows guarda el paquete entero y
//! vuelve a leerlo; aquí basta con una lista, que no ocupa 170 MB.
//!
//! Es un archivo de texto por producto en `C:\Windows\Installer`, con una cosa por línea y
//! sus partes separadas por tabuladores.

use crate::{FAILED, Result, Stop};
use ordenes::registry::{self, Path as Key, READ, WRITE};
use std::fs;
use std::io;

pub const FOLDER: &str = r"C:\Windows\Installer";
const PRODUCTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Clone, PartialEq)]
pub enum Item {
    Folder(String),
    File(String),
    /// Al quitar el producto se borran de esa carpeta los archivos que encajen.
    Files(String, String),
    /// Una clave, que se borra si está vacía. `u32` es la vista del registro.
    Key(u32, String),
    /// Una clave que se borra con lo que tenga dentro.
    Tree(u32, String),
    Value(u32, String, String),
    /// Parte de una variable de entorno: clave, nombre y lo que se le ha añadido.
    Part(String, String, String),
}

/// Lo que se sabe de un producto y todo lo que ha puesto, en orden.
#[derive(Clone, Default)]
pub struct Journal {
    /// `{XXXXXXXX-…}`.
    pub product: String,
    pub name: String,
    pub version: String,
    /// El que comparten todas sus versiones.
    pub family: String,
    pub language: String,
    /// Para todos los usuarios.
    pub machine: bool,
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
    }
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

/// Si un nombre encaja con uno que puede llevar `*` y `?`. Ya van en minúsculas.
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
            // Las carpetas no son archivos, y con ellas falla.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Las claves donde está lo de cada producto instalado.
pub fn product_key(machine: bool, product: &str) -> String {
    let root = if machine { "HKLM" } else { "HKCU" };
    format!(r"{root}\{PRODUCTS}\{product}")
}

/// Donde van los iconos de un producto.
pub fn icon_folder(product: &str) -> String {
    format!(r"{FOLDER}\{product}")
}

impl Journal {
    fn path(product: &str) -> String {
        format!(r"{FOLDER}\{product}.txt")
    }

    pub fn load(product: &str) -> Option<Self> {
        // Viene de la línea de órdenes, y es el nombre de un archivo.
        let plain = |c: char| c.is_ascii_alphanumeric() || "{}-".contains(c);
        if product.is_empty() || !product.chars().all(plain) {
            return None;
        }
        let text = fs::read_to_string(Self::path(product)).ok()?;
        let mut journal = Self {
            product: product.to_uppercase(),
            ..Self::default()
        };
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
                _ => continue,
            };
            journal.items.push(item);
        }
        Some(journal)
    }

    /// Todos los productos instalados.
    pub fn all() -> Vec<Self> {
        let entries = fs::read_dir(FOLDER).into_iter().flatten().flatten();
        let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
        names
            .filter_map(|name| Self::load(name.strip_suffix(".txt")?))
            .collect()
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
            // Con un salto de línea en un nombre no se podría volver a leer.
            if !line.contains(['\r', '\n']) {
                text += &(line + "\r\n");
            }
        }
        let saved =
            fs::create_dir_all(FOLDER).and_then(|()| fs::write(Self::path(&self.product), text));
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

    /// Quita todo, de lo último a lo primero, y devuelve los archivos que no ha podido.
    pub fn undo(&self) -> Vec<String> {
        let mut left = Vec::new();
        for item in self.items.iter().rev() {
            match item {
                // Solo si está vacía.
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
            }
        }
        left
    }

    /// Quita el producto y lo olvida.
    pub fn remove(&self) -> Vec<String> {
        let left = self.undo();
        let _ = fs::remove_dir_all(icon_folder(&self.product));
        if let Some(key) = Key::parse(&product_key(self.machine, &self.product)) {
            let _ = registry::delete(&key, 0);
        }
        let _ = fs::remove_file(Self::path(&self.product));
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
    // Sin nada más, la variable era solo suya.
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
