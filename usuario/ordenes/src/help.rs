//! The help of each command: `help`, `help dir` and `dir /?`. Only what windrost does is there.

use crate::{Result, failure, say};

/// Each command starts with a line `= name: what it does`, and how it is used follows.
const TEXTS: &str = include_str!("help.txt");

/// The other names some of them have.
const OTHERS: [(&str, &str); 6] = [
    ("chdir", "cd"),
    ("erase", "del"),
    ("mkdir", "md"),
    ("rename", "ren"),
    ("rmdir", "rd"),
    ("clear", "cls"),
];

/// Name, what it does and how it is used of each command.
fn texts() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    // git may give it with the line breaks of Windows.
    TEXTS
        .trim_start_matches("= ")
        .split("\n= ")
        .filter_map(|text| {
            let (title, usage) = text.split_once('\n')?;
            let (name, summary) = title.split_once(": ")?;
            Some((name, summary.trim_end(), usage))
        })
}

/// Shows the help of a command. `false` if there is none.
pub fn show(order: &str) -> bool {
    let order = order.to_lowercase();
    let order = OTHERS
        .iter()
        .find(|(name, _)| *name == order)
        .map_or(&*order, |(_, name)| name);
    let Some((_, summary, usage)) = texts().find(|(name, ..)| *name == order) else {
        return false;
    };
    say!("{summary}");
    say!("");
    for line in usage.lines() {
        say!("{line}");
    }
    true
}

/// `help`, alone or with the name of a command.
pub fn run(arguments: &[String]) -> Result<u8> {
    let Some(order) = arguments.first() else {
        say!("For more information on a specific command, type HELP command-name");
        for (name, summary, _) in texts() {
            say!("{:<15}{summary}", name.to_uppercase());
        }
        return Ok(0);
    };
    match show(order) {
        true => Ok(0),
        false => Err(failure(
            1,
            format!("This command is not supported by the help utility.  Try \"{order} /?\"."),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_sorted_and_fit() {
        assert!(texts().is_sorted_by_key(|(name, ..)| name));
        for (name, summary, usage) in texts() {
            assert!(summary.len() <= 64, "{name}");
            assert!(usage.lines().all(|line| line.len() <= 80), "{name}");
        }
        for (_, name) in OTHERS {
            assert!(texts().any(|(other, ..)| other == name));
        }
    }
}
