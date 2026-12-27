//! Buscar en el registro a partir de donde se está.

use crate::dialogs::Query;
use crate::list::{self, Row};
use crate::tree::children;
use ordenes::registry::{Authors, Path, READ, ROOTS, account};
use std::collections::HashMap;

pub enum Found {
    Key(Path),
    Value(Path, String),
}

pub struct Search {
    query: Query,
    /// Las que faltan por mirar; la siguiente es la última.
    pending: Vec<Path>,
    /// Los nombres de los usuarios que ya se han buscado.
    accounts: HashMap<String, String>,
}

impl Search {
    /// Sigue a partir de una clave, que ya se ha mirado.
    pub fn new(query: &Query, from: Option<&Path>) -> Self {
        let mut roots: Vec<Path> = ROOTS[..4]
            .iter()
            .filter_map(|(_, name, _)| Path::parse(name))
            .rev()
            .collect();
        let mut pending = Vec::new();
        if let Some(from) = from {
            // Lo que va detrás de cada una de las que la contienen, empezando por la más
            // cercana.
            let mut levels = Vec::new();
            let mut current = from.clone();
            while let Some((parent, name)) = current.split() {
                let name = name.to_lowercase();
                let mut after = children(&parent);
                after.retain(|child| child.to_lowercase() > name);
                levels.push(
                    after
                        .iter()
                        .rev()
                        .map(|child| parent.child(child))
                        .collect(),
                );
                current = parent;
            }
            let at = roots.iter().position(|root| root.same(&current));
            roots.truncate(at.unwrap_or(roots.len()));
            levels.push(roots);
            pending = levels.into_iter().rev().flatten().collect();
            pending.extend(inside(from));
        } else {
            pending.append(&mut roots);
        }
        Self {
            query: Query {
                text: query.text.to_lowercase(),
                ..query.clone()
            },
            pending,
            accounts: HashMap::new(),
        }
    }

    fn fits(&self, text: &str) -> bool {
        let text = text.to_lowercase();
        match self.query.whole {
            true => text == self.query.text,
            false => text.contains(&self.query.text),
        }
    }

    fn is_by(&mut self, authors: &Authors) -> bool {
        self.query.authors
            && [&authors.created, &authors.modified]
                .into_iter()
                .any(|mark| {
                    let user = match &mark.user[..] {
                        "" => String::new(),
                        sid => {
                            let user = self.accounts.entry(sid.to_owned());
                            user.or_insert_with(|| account(sid)).clone()
                        }
                    };
                    let file = mark.program.rsplit('\\').next().unwrap_or_default();
                    self.fits(&mark.program) || self.fits(file) || self.fits(&user)
                })
    }

    fn fits_row(&mut self, row: &Row) -> bool {
        row.exists
            && (self.query.values && self.fits(&row.value.name)
                || self.query.data && self.fits(&row.data())
                || self.is_by(&row.authors))
    }

    /// Los valores de una clave, desde detrás del que se diga.
    pub fn values(&mut self, path: &Path, after: Option<&str>) -> Option<Found> {
        if !(self.query.values || self.query.data || self.query.authors) {
            return None;
        }
        let mut rows = list::read(&path.open(READ).ok()?).ok()?;
        rows.sort_by_cached_key(|row| row.value.name.to_lowercase());
        let after = after.map(str::to_lowercase);
        let is_after = |row: &Row| {
            after
                .as_ref()
                .is_none_or(|n| row.value.name.to_lowercase() > *n)
        };
        let row = rows
            .into_iter()
            .find(|row| is_after(row) && self.fits_row(row))?;
        Some(Found::Value(path.clone(), row.value.name))
    }

    /// Mira la clave siguiente. Devuelve lo que haya, o `Some(None)` si ya no quedan.
    pub fn step(&mut self) -> Option<Option<Found>> {
        let Some(path) = self.pending.pop() else {
            return Some(None);
        };
        self.pending.extend(inside(&path));
        let name = path.split().map(|(_, name)| name.to_owned());
        let by_name = self.query.keys && name.is_some_and(|name| self.fits(&name));
        let by_author = || path.open(READ).ok()?.authors(None).ok();
        if by_name || self.query.authors && by_author().is_some_and(|who| self.is_by(&who)) {
            return Some(Some(Found::Key(path)));
        }
        self.values(&path, None).map(Some)
    }
}

/// Las de dentro, con la primera al final.
fn inside(path: &Path) -> Vec<Path> {
    let names = children(path);
    names.iter().rev().map(|name| path.child(name)).collect()
}
