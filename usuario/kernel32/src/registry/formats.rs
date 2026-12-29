//! The formats of dates and numbers as Windows stores them, in `HKEY_CURRENT_USER\Control Panel\
//! International`.

use super::store::with;
use super::tree::{Change, USER, Value};
use super::{Result, SZ, create, set_value, to_bytes, units};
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
        Ok((names.iter().map(read).collect(), store.next_change()?))
    })
}

/// Sets the values, or deletes those that carry nothing.
pub fn save_formats(values: &[(&str, Option<&str>)]) -> Result {
    with(|store| {
        for (name, text) in values {
            let (path, name) = place(name);
            let (places, _) = create(store, alloc::vec![USER], &path, &[], false)?;
            match text {
                Some(text) => {
                    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
                    set_value(store, &places, Value::new(name, SZ, to_bytes(&text)))?;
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
