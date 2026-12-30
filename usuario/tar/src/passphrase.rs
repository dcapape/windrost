//! The password of an archive: the one of `--passphrase` or, if there is none and it is needed, the
//! one the user types.

use crate::{Failure, Result};
use std::cell::OnceCell;

#[derive(Debug, Default)]
pub struct Passphrase(OnceCell<String>);

impl Passphrase {
    pub fn set(&mut self, text: String) {
        self.0 = text.into();
    }

    pub fn given(&self) -> Option<&str> {
        self.0.get().map(String::as_str)
    }

    /// To open something.
    pub fn get(&self) -> Result<&str> {
        self.or_ask(|| ask("Enter passphrase: "))
    }

    /// To encrypt with it. A typing mistake would lose what is inside.
    pub fn get_new(&self) -> Result<&str> {
        self.or_ask(|| {
            let first = ask("Enter passphrase: ")?;
            match ask("Repeat passphrase: ")? == first {
                true => Ok(first),
                false => Err(Failure("The passphrases are not the same".into())),
            }
        })
    }

    fn or_ask(&self, ask: impl Fn() -> Result<String>) -> Result<&str> {
        if self.0.get().is_none() {
            let text = ask()?;
            if text.is_empty() {
                return Err(Failure("Passphrase required for this archive".into()));
            }
            return Ok(self.0.get_or_init(|| text));
        }
        Ok(self.given().unwrap_or_default())
    }
}

fn ask(question: &str) -> Result<String> {
    let missing = || Failure("Passphrase required for this archive: use --passphrase".into());
    ordenes::secret::ask(question)?.ok_or_else(missing)
}
