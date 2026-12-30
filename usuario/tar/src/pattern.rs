//! The patterns of names. As in BSD, `*` also goes over the `/`.

/// Whether a pattern matches the whole name or a folder it is in.
fn from_here(pattern: &[char], name: &[char]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else {
        return name.is_empty() || name[0] == '/';
    };
    match first {
        '*' => (0..=name.len()).any(|skipped| from_here(rest, &name[skipped..])),
        '?' => !name.is_empty() && from_here(rest, &name[1..]),
        '[' => match class(rest, name.first().copied()) {
            Some((is_in, rest)) => is_in && from_here(rest, &name[1..]),
            None => name.first() == Some(&'[') && from_here(rest, &name[1..]),
        },
        '\\' if !rest.is_empty() => {
            name.first() == Some(&rest[0]) && from_here(&rest[1..], &name[1..])
        }
        // The one at the end says that it is a folder.
        '/' if rest.is_empty() && name.is_empty() => true,
        _ => name.first() == Some(&first) && from_here(rest, &name[1..]),
    }
}

/// Whether the letter is in what goes between `[` and `]`, and what comes after. `None` if it is
/// not closed.
fn class(pattern: &[char], letter: Option<char>) -> Option<(bool, &[char])> {
    let is_negated = matches!(pattern.first(), Some('!' | '^'));
    let inside = &pattern[is_negated as usize..];
    // The one that goes first is one more letter.
    let end = 1 + inside.get(1..)?.iter().position(|&letter| letter == ']')?;
    let (inside, rest) = (&inside[..end], &inside[end + 1..]);
    let Some(letter) = letter else {
        return Some((false, rest));
    };
    let mut is_in = false;
    let mut at = 0;
    while at < inside.len() {
        if at + 2 < inside.len() && inside[at + 1] == '-' {
            is_in |= (inside[at]..=inside[at + 2]).contains(&letter);
            at += 3;
        } else {
            is_in |= inside[at] == letter;
            at += 1;
        }
    }
    Some((is_in != is_negated, rest))
}

fn letters(text: &str) -> Vec<char> {
    text.trim_start_matches("./")
        .trim_end_matches('/')
        .chars()
        .collect()
}

/// Whether what was asked for includes this name.
pub fn includes(pattern: &str, name: &str) -> bool {
    from_here(&letters(pattern), &letters(name))
}

/// The same for what is to be skipped, which can start at any folder of the name.
pub fn excludes(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (letters(pattern), letters(name));
    let starts = name
        .iter()
        .enumerate()
        .filter(|(_, letter)| **letter == '/');
    let starts = starts.map(|(at, _)| at + 1);
    std::iter::once(0)
        .chain(starts)
        .any(|at| from_here(&pattern, &name[at..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(includes("a/b", "a/b/c.txt") && includes("a/b/", "./a/b/"));
        assert!(!includes("a/b", "a/bc") && !includes("b", "a/b"));
        assert!(includes("*.txt", "a/b.txt") && !includes("*.txt", "a.txts"));
        assert!(includes("[a-c]?", "bx") && !includes("[!a-c]?", "bx"));
        assert!(includes("[]a]", "]") && includes("a[b", "a[b"));
        assert!(includes(r"\*", "*") && !includes(r"\*", "a"));
        assert!(excludes("b", "a/b/c") && excludes("*.o", "x/y.o") && !excludes("c", "a/bc"));
    }
}
