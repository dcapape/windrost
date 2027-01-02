//! What has been left for the restart with `MoveFileEx` and `MOVEFILE_DELAY_UNTIL_REBOOT`, and the
//! programs of `BootExecute`.

/// A file that has to change its name, or to go if it has no new one.
#[derive(Debug, PartialEq)]
pub struct Move {
    pub from: String,
    pub to: Option<String>,
    /// Whether it can take the place of another one.
    pub replaces: bool,
}

/// The value is pairs of texts that end in a null each. The second one may be empty, which a list of
/// the registry would take for its end: that is why it is read by hand.
pub fn moves(units: &[u16]) -> Vec<Move> {
    const START: &str = r"\??\";
    let mut texts: Vec<String> = units
        .split(|&unit| unit == 0)
        .map(String::from_utf16_lossy)
        .collect();
    // What goes after the last null is not a text.
    texts.pop();
    let pairs = texts.as_chunks().0.iter();
    pairs
        .filter_map(|[from, to]| {
            let from = from.strip_prefix(START)?;
            let (replaces, to) = match to.strip_prefix('!') {
                Some(to) => (true, to),
                None => (false, &to[..]),
            };
            Some(Move {
                from: from.to_owned(),
                to: to.strip_prefix(START).map(str::to_owned),
                replaces,
            })
        })
        .collect()
}

/// One of the programs of `BootExecute`.
#[derive(Debug, PartialEq)]
pub struct Boot {
    /// In `System32`, without its folder.
    pub program: String,
    pub arguments: String,
    /// Nobody waits for it.
    pub is_apart: bool,
}

/// `autocheck autochk *`: what goes first is only a name for it, unless it is `async`.
pub fn boot(line: &str) -> Option<Boot> {
    let mut is_apart = false;
    let mut rest = line.trim();
    loop {
        let (word, after) = rest.split_once(' ').unwrap_or((rest, ""));
        match word.to_ascii_lowercase().as_str() {
            "async" => is_apart = true,
            "autocheck" => {}
            "" => return None,
            name => {
                // Nothing outside that folder.
                if name.contains(['\\', '/', ':']) {
                    return None;
                }
                let program = match name.ends_with(".exe") {
                    true => word.to_owned(),
                    false => format!("{word}.exe"),
                };
                return Some(Boot {
                    program,
                    arguments: after.trim().to_owned(),
                    is_apart,
                });
            }
        }
        rest = after.trim_start();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(texts: &[&str]) -> Vec<u16> {
        let whole: String = texts.iter().flat_map(|text| [text, "\0"]).collect();
        whole.encode_utf16().chain([0]).collect()
    }

    #[test]
    fn moving_and_deleting() {
        let found = moves(&units(&[
            r"\??\C:\old.txt",
            "",
            r"\??\C:\a",
            r"!\??\C:\b",
            r"\??\C:\c",
            r"\??\C:\d",
        ]));
        let one = |from: &str, to: Option<&str>, replaces| Move {
            from: from.into(),
            to: to.map(Into::into),
            replaces,
        };
        assert_eq!(
            found,
            [
                one(r"C:\old.txt", None, false),
                one(r"C:\a", Some(r"C:\b"), true),
                one(r"C:\c", Some(r"C:\d"), false),
            ]
        );
        assert_eq!(moves(&[]), []);
        assert_eq!(moves(&[0]), []);
    }

    #[test]
    fn programs_before_the_rest() {
        let found = boot("autocheck autochk *").unwrap();
        assert_eq!(
            (&found.program[..], &found.arguments[..]),
            ("autochk.exe", "*")
        );
        assert!(boot("async defrag.exe C:").unwrap().is_apart);
        assert_eq!(boot(r"autocheck ..\..\evil"), None);
        assert_eq!(boot(""), None);
    }
}
