//! `reg query`.

use crate::{DEFAULT, Words, display_name, failed, kind_name, shown};
use ordenes::registry::{self, Answer, FILE_NOT_FOUND, Key, Path, READ, Value};
use ordenes::{Result, failure, say, words::matches};

#[derive(Default)]
struct Query {
    name: Option<String>,
    deep: bool,
    pattern: Option<String>,
    /// Where to search.
    in_keys: bool,
    in_names: bool,
    in_data: bool,
    case: bool,
    exact: bool,
    kinds: Option<Vec<u32>>,
    numbers: bool,
    separator: Option<String>,
    view: u32,
    found: u32,
}

impl Query {
    fn is_search(&self) -> bool {
        self.pattern.is_some() || self.kinds.is_some() || self.deep && self.name.is_some()
    }

    fn fits(&self, text: &str) -> bool {
        let Some(pattern) = &self.pattern else {
            return true;
        };
        let pattern = match self.exact {
            true => pattern.clone(),
            false => format!("*{pattern}*"),
        };
        match self.case {
            true => fits(&pattern, text),
            false => matches(&pattern, text),
        }
    }

    fn accepts(&self, value: &Value) -> bool {
        let same = |name: &String| name.to_lowercase() == value.name.to_lowercase();
        if !self.name.as_ref().is_none_or(same)
            || !self
                .kinds
                .as_ref()
                .is_none_or(|all| all.contains(&value.kind))
        {
            return false;
        }
        // Numbers are searched for in decimal, even if they are shown in another way.
        let data = || match registry::number(value.kind, &value.data) {
            Some(number) => number.to_string(),
            None => shown(value, r"\0"),
        };
        self.pattern.is_none()
            || self.in_names && self.fits(&value.name)
            || self.in_data && self.fits(&data())
    }

    fn show_value(&self, value: &Value) {
        let mut kind = kind_name(value.kind).to_owned();
        if self.numbers {
            kind += &format!(" ({})", value.kind);
        }
        let data = shown(value, self.separator.as_deref().unwrap_or(r"\0"));
        say!("    {}    {kind}    {data}", display_name(&value.name));
    }

    /// A key and what is inside it. `chosen` is whether it counts itself by its name.
    fn visit(&mut self, path: &Path, key: &Key, chosen: bool) -> Answer {
        let search = self.is_search();
        // Only by the name of the keys, one line for each is enough.
        let only_keys = search && !self.in_names && !self.in_data;
        let mut values = match only_keys {
            true => Vec::new(),
            false => key.values()?,
        };
        if search {
            values.retain(|value| self.accepts(value));
            self.found += values.len() as u32;
        }
        if chosen || !values.is_empty() {
            say!("{path}");
            values.iter().for_each(|value| self.show_value(value));
            if !only_keys {
                say!("");
            }
        }
        for name in key.children()? {
            let child_path = path.child(&name);
            let chosen = match search {
                true => self.in_keys && self.fits(&name),
                false => true,
            };
            self.found += (chosen && search) as u32;
            if !self.deep {
                if chosen {
                    say!("{child_path}");
                }
                continue;
            }
            match key.open(&name, READ | self.view) {
                Ok(child) => self.visit(&child_path, &child, chosen)?,
                // It is shown to be there, even if it cannot be looked at.
                Err(_) if chosen => say!("{child_path}"),
                Err(_) => {}
            }
        }
        Ok(())
    }
}

/// Like `matches`, but case-sensitive.
fn fits(pattern: &str, text: &str) -> bool {
    match pattern.chars().next() {
        None => text.is_empty(),
        Some('*') => {
            let ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
            ends.into_iter().any(|at| fits(&pattern[1..], &text[at..]))
        }
        Some(letter) => text.chars().next().is_some_and(|first| {
            (letter == '?' || letter == first)
                && fits(&pattern[letter.len_utf8()..], &text[first.len_utf8()..])
        }),
    }
}

/// A single value, without searching.
fn show_one(query: &Query, path: &Path, key: &Key, name: &str) -> Result<u8> {
    let value = key.value(name);
    say!("");
    match value {
        Ok(value) => {
            say!("{path}");
            query.show_value(&value);
        }
        Err(FILE_NOT_FOUND) if name.is_empty() => {
            say!("{path}");
            say!("    {DEFAULT}    REG_SZ    (valor no establecido)");
        }
        Err(code) => {
            say!("");
            return Err(failed(code));
        }
    }
    say!("");
    Ok(0)
}

pub fn run(words: &mut Words) -> Result<u8> {
    let path = words.key()?;
    let mut query = Query::default();
    // `/v` without a name: only valid for searching in those of the values.
    let mut only_names = false;
    while let Some(option) = words.option()? {
        match &option[..] {
            "v" => match words.optional() {
                Some(name) if query.name.is_none() => query.name = Some(name.to_owned()),
                None => only_names = true,
                _ => return Err(words.syntax()),
            },
            "ve" => words.name(&option, &mut query.name)?,
            "s" => query.deep = true,
            "f" => query.pattern = Some(words.word()?.to_owned()),
            "k" => query.in_keys = true,
            "d" => query.in_data = true,
            "c" => query.case = true,
            "e" => query.exact = true,
            "t" => {
                let kinds = words.word()?.split(',').map(registry::parse_kind).collect();
                query.kinds = Some(Option::ok_or_else(kinds, || words.syntax())?);
            }
            "z" => query.numbers = true,
            "se" => {
                let separator = words.word()?;
                if separator.chars().count() != 1 {
                    return Err(words.syntax());
                }
                query.separator = Some(separator.to_owned());
            }
            _ => return Err(words.syntax()),
        }
    }
    let needs_pattern = only_names || query.in_keys || query.in_data || query.case || query.exact;
    if needs_pattern && query.pattern.is_none() || only_names && query.name.is_some() {
        return Err(words.syntax());
    }
    query.in_names = only_names;
    if !needs_pattern || !(only_names || query.in_keys || query.in_data) {
        // If it is not said where, everywhere; but with a type or a value, not in the keys.
        query.in_keys = query.kinds.is_none() && query.name.is_none();
        (query.in_names, query.in_data) = (true, true);
    }
    query.view = words.view;
    let key = path.open(READ | words.view).map_err(failed)?;
    if let (Some(name), false) = (query.name.clone(), query.is_search()) {
        return show_one(&query, &path, &key, &name);
    }
    say!("");
    query.visit(&path, &key, false).map_err(failed)?;
    if !query.is_search() {
        return Ok(0);
    }
    let found = query.found;
    say!("Fin de la búsqueda: {found} coincidencias encontradas.");
    match found {
        0 => Err(failure(1, "")),
        _ => Ok(0),
    }
}
