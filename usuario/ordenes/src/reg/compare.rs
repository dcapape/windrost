//! `reg compare`.

use crate::{DONE, Words, display_name, error, failed, kind_name, shown};
use ordenes::registry::{Answer, FILE_NOT_FOUND, Key, Path, READ, Value};
use ordenes::{Result, say};

struct Compare {
    same: bool,
    different: bool,
    deep: bool,
    view: u32,
    /// There is some difference, whether shown or not.
    differ: bool,
}

fn show(sign: char, path: &Path, value: &Value) {
    let (name, kind) = (display_name(&value.name), kind_name(value.kind));
    let data = shown(value, r"\0");
    say!("{sign} Valor: {path}  {name} {kind} {data}");
}

impl Compare {
    fn values(&mut self, paths: [&Path; 2], [left, right]: [&[Value]; 2]) {
        let same_name = |a: &Value, b: &Value| a.name.to_lowercase() == b.name.to_lowercase();
        for value in left {
            let other = right.iter().find(|other| same_name(other, value));
            if other.is_some_and(|other| (other.kind, &other.data) == (value.kind, &value.data)) {
                if self.same {
                    show('=', paths[0], value);
                }
                continue;
            }
            self.differ = true;
            if self.different {
                show('<', paths[0], value);
                if let Some(other) = other {
                    show('>', paths[1], other);
                }
            }
        }
        for value in right {
            if !left.iter().any(|other| same_name(other, value)) {
                self.differ = true;
                if self.different {
                    show('>', paths[1], value);
                }
            }
        }
    }

    fn missing(&mut self, sign: char, path: &Path) {
        self.differ = true;
        if self.different {
            say!("{sign} Clave: {path}");
        }
    }

    fn keys(&mut self, paths: [&Path; 2], [left, right]: [&Key; 2]) -> Answer {
        self.values(paths, [&left.values()?, &right.values()?]);
        if !self.deep {
            return Ok(());
        }
        let [inside, others] = [left.children()?, right.children()?];
        let has = |all: &[String], name: &String| {
            all.iter().any(|n| n.to_lowercase() == name.to_lowercase())
        };
        for name in &inside {
            let children = [paths[0].child(name), paths[1].child(name)];
            if !has(&others, name) {
                self.missing('<', &children[0]);
                continue;
            }
            let left = left.open(name, READ | self.view)?;
            let right = right.open(name, READ | self.view)?;
            self.keys([&children[0], &children[1]], [&left, &right])?;
        }
        for name in &others {
            if !has(&inside, name) {
                self.missing('>', &paths[1].child(name));
            }
        }
        Ok(())
    }
}

pub fn run(words: &mut Words) -> Result<u8> {
    let (first, second) = (words.key()?, words.key()?);
    let (mut name, mut output) = (None, None);
    let mut compare = Compare {
        same: false,
        different: true,
        deep: false,
        view: 0,
        differ: false,
    };
    while let Some(option) = words.option()? {
        match &option[..] {
            "v" | "ve" => words.name(&option, &mut name)?,
            "s" => compare.deep = true,
            "oa" | "od" | "os" | "on" if output.is_none() => output = Some(option),
            _ => return Err(words.syntax()),
        }
    }
    if first.same(&second) {
        return Err(error(
            "la entrada del Registro está siendo comparada consigo misma.",
        ));
    }
    (compare.same, compare.different) = match output.as_deref() {
        Some("oa") => (true, true),
        Some("os") => (true, false),
        Some("on") => (false, false),
        _ => (false, true),
    };
    compare.view = words.view;
    let open = |path: &Path| path.open(READ | words.view).map_err(failed);
    let (left, right) = (open(&first)?, open(&second)?);
    let paths = [&first, &second];
    match name {
        Some(name) => {
            let value = |key: &Key| match key.value(&name) {
                Err(FILE_NOT_FOUND) => Ok(Vec::new()),
                other => other.map(|value| vec![value]).map_err(failed),
            };
            let (left, right) = (value(&left)?, value(&right)?);
            if left.is_empty() && right.is_empty() {
                return Err(failed(FILE_NOT_FOUND));
            }
            compare.values(paths, [&left, &right]);
        }
        None => compare.keys(paths, [&left, &right]).map_err(failed)?,
    }
    say!("");
    let result = match compare.differ {
        true => "diferente",
        false => "idéntico",
    };
    say!("Resultado comparado: {result}");
    say!("{DONE}");
    Ok(if compare.differ { 2 } else { 0 })
}
