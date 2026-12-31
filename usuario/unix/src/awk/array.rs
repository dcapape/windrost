//! The arrays, whose keys are text.

use std::collections::HashMap;
use std::rc::Rc;

use super::value::Value;

/// They are gone through in the order in which they were created.
#[derive(Clone, Debug, Default)]
pub struct Array {
    items: HashMap<Rc<str>, (u64, Value)>,
    created: u64,
}

impl Array {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn has(&self, key: &str) -> bool {
        self.items.contains_key(key)
    }

    pub fn peek(&self, key: &str) -> Option<&Value> {
        self.items.get(key).map(|(_, value)| value)
    }

    /// Creates it if there is none, as reading it does.
    pub fn item(&mut self, key: &Rc<str>) -> &mut Value {
        if !self.items.contains_key(key) {
            self.created += 1;
        }
        let new = (self.created, Value::Nothing);
        &mut self.items.entry(key.clone()).or_insert(new).1
    }

    pub fn set(&mut self, key: &str, value: Value) {
        *self.item(&key.into()) = value;
    }

    pub fn remove(&mut self, key: &str) {
        self.items.remove(key);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn keys(&self) -> Vec<Rc<str>> {
        let mut keys: Vec<_> = self.items.iter().map(|(key, item)| (item.0, key)).collect();
        keys.sort_unstable_by_key(|(created, _)| *created);
        keys.into_iter().map(|(_, key)| key.clone()).collect()
    }
}
