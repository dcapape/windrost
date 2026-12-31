//! The options, as `getopt_long` understands them.

/// What an option is followed by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Takes {
    Nothing,
    Value,
    /// Only if it is stuck to it.
    Optional,
}

/// Letter, long name and what it takes. The ones that have no letter have another character.
pub type Known = (char, &'static str, Takes);

#[derive(Default)]
pub struct Parsed {
    pub options: Vec<(char, String)>,
    pub operands: Vec<String>,
}

impl Parsed {
    pub fn has(&self, option: char) -> bool {
        self.options.iter().any(|(found, _)| *found == option)
    }

    /// The last one, which is the one that counts.
    pub fn value(&self, option: char) -> Option<&str> {
        let mut found = self
            .options
            .iter()
            .rev()
            .filter(|(found, _)| *found == option);
        found.next().map(|(_, value)| value.as_str())
    }
}

pub fn parse(known: &[Known], args: Vec<String>) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            parsed.operands.extend(args);
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            // It can be shortened if only one starts like that.
            let mut like = known.iter().filter(|(_, long, _)| long.starts_with(name));
            let exact = known.iter().find(|(_, long, _)| *long == name);
            let found = match (exact, like.next(), like.next()) {
                (Some(exact), ..) => exact,
                (None, Some(one), None) => one,
                (None, Some(_), Some(_)) => return Err(format!("option '--{name}' is ambiguous")),
                _ => return Err(format!("unrecognized option '--{name}'")),
            };
            let value = match (found.2, value) {
                (Takes::Nothing, Some(_)) => {
                    return Err(format!("option '--{}' doesn't allow an argument", found.1));
                }
                (Takes::Value, None) => args
                    .next()
                    .ok_or_else(|| format!("option '--{}' requires an argument", found.1))?,
                (_, value) => value.unwrap_or_default(),
            };
            parsed.options.push((found.0, value));
        } else if arg.len() > 1 && arg.starts_with('-') {
            let mut letters = arg[1..].chars();
            while let Some(letter) = letters.next() {
                let found = known.iter().find(|(known, ..)| *known == letter);
                let found = found.ok_or_else(|| format!("invalid option -- '{letter}'"))?;
                if found.2 == Takes::Nothing {
                    parsed.options.push((letter, String::new()));
                    continue;
                }
                let stuck = letters.as_str().to_owned();
                let value = if stuck.is_empty() && found.2 == Takes::Value {
                    let missing = || format!("option requires an argument -- '{letter}'");
                    args.next().ok_or_else(missing)?
                } else {
                    stuck
                };
                parsed.options.push((letter, value));
                break;
            }
        } else {
            parsed.operands.push(arg);
        }
    }
    Ok(parsed)
}
