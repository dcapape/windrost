//! The formats of dates and numbers as Windows stores them, in `HKEY_CURRENT_USER\Control Panel\
//! International`.

use super::store::{change, with};
use super::tree::{Change, MACHINE, Part, USER, Value};
use super::{EXPAND_SZ, MULTI_SZ, Result, SZ, create, set_value, to_bytes, units};
use crate::file::Handle;
use crate::time;
use alloc::string::String;
use alloc::vec::Vec;
use comun::zone::until_null;

const KEY: &str = r"Control Panel\International";

/// The key, which is created when it is needed, and the name of a value.
fn place(name: &str) -> (Vec<u16>, Vec<u16>) {
    let path = alloc::format!(r"{KEY}\{name}");
    let (key, name) = path.rsplit_once('\\').unwrap_or_default();
    (key.encode_utf16().collect(), name.encode_utf16().collect())
}

/// The values with those names, which may go inside another key, and an event that signals the next
/// change to the registry.
pub fn read_formats(names: &[&str]) -> Result<(Vec<Option<String>>, Handle)> {
    with(|store| {
        let read = |name: &&str| {
            let (path, name) = place(name);
            let places = super::find(&store.tree, &[USER], &path).ok()?;
            let value = store.tree.get(*places.first()?)?.value(&name)?;
            let text = units(&value.data);
            (value.kind == SZ).then(|| String::from_utf16_lossy(until_null(&text)))
        };
        Ok((
            names.iter().map(read).collect(),
            store.next_change(Part::User)?,
        ))
    })
}

/// Sets the values, or deletes those that carry nothing.
pub fn save_formats(values: &[(&str, Option<&str>)]) -> Result {
    change(|store| {
        for (name, text) in values {
            let (path, name) = place(name);
            let (places, _) = create(store, alloc::vec![USER], &path, &[], false, None, false)?;
            match text {
                Some(text) => {
                    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
                    set_value(store, 0, &places, Value::new(name, SZ, to_bytes(&text)))?;
                }
                None => {
                    let id = places[0];
                    let is_there = store
                        .tree
                        .get(id)
                        .is_some_and(|key| key.value(&name).is_some());
                    if is_there {
                        store.commit(alloc::vec![
                            Change::DeleteValue(id, name),
                            Change::Touch(id, time::now()),
                        ])?;
                    }
                }
            }
        }
        Ok(())
    })
}

/// An environment variable saved in the registry.
pub struct Variable {
    pub name: Vec<u16>,
    pub value: Vec<u16>,
    /// That it mentions others.
    pub expands: bool,
}

/// Those of the computer and those of the user.
pub fn read_environment() -> [Vec<Variable>; 2] {
    const COMPUTER: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let places = [(MACHINE, COMPUTER), (USER, "Environment")];
    places.map(|(root, path)| {
        let read = with(|store| {
            let places = super::find(&store.tree, &[root], &wide(path))?;
            let values = super::values(&store.tree, &places).into_iter();
            let texts = values.filter(|value| [SZ, EXPAND_SZ].contains(&value.kind));
            let variable = |value: &Value| Variable {
                name: value.name.clone(),
                value: until_null(&units(&value.data)).to_vec(),
                expands: value.kind == EXPAND_SZ,
            };
            Ok(texts.map(variable).collect())
        });
        read.unwrap_or_default()
    })
}

const DESKTOP: &str = r"Control Panel\Desktop";
const LANGUAGES: &str = "PreferredUILanguages";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The languages in which the user wants to see the programs. They are where Windows has them.
pub fn read_languages() -> Vec<String> {
    let read = with(|store| {
        let places = super::find(&store.tree, &[USER], &wide(DESKTOP))?;
        let key = places.first().and_then(|&place| store.tree.get(place));
        let value = key.and_then(|key| key.value(&wide(LANGUAGES)));
        let all = value.filter(|value| value.kind == MULTI_SZ);
        Ok(all.map(|value| units(&value.data)).unwrap_or_default())
    });
    let all = read.unwrap_or_default();
    let texts = all.split(|&unit| unit == 0).filter(|text| !text.is_empty());
    texts.map(String::from_utf16_lossy).collect()
}

pub fn save_languages(names: &[String]) -> Result {
    let ended = names.iter().map(|name| alloc::format!("{name}\0"));
    let text = ended.collect::<String>() + "\0";
    change(|store| {
        let (places, _) = create(
            store,
            alloc::vec![USER],
            &wide(DESKTOP),
            &[],
            false,
            None,
            false,
        )?;
        let value = Value::new(wide(LANGUAGES), MULTI_SZ, to_bytes(&wide(&text)));
        set_value(store, 0, &places, value)
    })
}

/// How the user, or the computer, wants a program to be opened: "run as administrator" and the
/// like.
pub fn compatibility(program: &[u16]) -> Vec<Vec<u16>> {
    const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
    let read = with(|store| {
        let found = [USER, MACHINE].map(|root| {
            let places = super::find(&store.tree, &[root], &wide(LAYERS)).ok()?;
            let value = store.tree.get(*places.first()?)?.value(program)?;
            (value.kind == SZ).then(|| until_null(&units(&value.data)).to_vec())
        });
        Ok(found.into_iter().flatten().collect())
    });
    read.unwrap_or_default()
}
