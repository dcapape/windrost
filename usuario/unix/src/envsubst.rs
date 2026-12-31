//! `envsubst`: puts the variables of the environment in a text.

/// The variables of a text: where each one is, and its name.
fn variables(text: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut all = vec![];
    let mut from = 0;
    while let Some(at) = text[from..].find('$') {
        let start = from + at;
        let rest = &text[start + 1..];
        let (inner, extra) = match rest.strip_prefix('{') {
            Some(inner) => (inner, 1),
            None => (rest, 0),
        };
        let length = inner.find(|c| !is_part(c)).unwrap_or(inner.len());
        let name = &inner[..length];
        let is_name = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
        from = start + 1;
        if is_name && (extra == 0 || inner[length..].starts_with('}')) {
            from = start + 1 + length + 2 * extra;
            all.push((start..from, name));
        }
    }
    all
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    let mut only = None;
    let mut lists = false;
    for arg in &args {
        match arg.as_str() {
            "-h" | "--help" => {
                crate::say(
                    "Usage: envsubst [-v] ['$NAME ${OTHER}'] < text\n\
                     Changes the variables by their value, or only those of the argument.\n\
                     \x20 -v, --variables  say which ones there are in the argument\n",
                );
                return 0;
            }
            "-v" | "--variables" => lists = true,
            _ if arg.starts_with('-') || only.is_some() => {
                eprintln!("envsubst: invalid argument '{arg}'");
                return 1;
            }
            _ => only = Some(arg),
        }
    }
    let only = only.map(|text| variables(text).into_iter().map(|(_, name)| name));
    let only: Option<Vec<_>> = only.map(Iterator::collect);
    if lists {
        only.unwrap_or_default()
            .iter()
            .for_each(|name| crate::say(&format!("{name}\n")));
        return 0;
    }
    let Ok(data) = crate::read("-") else {
        return 1;
    };
    let text = String::from_utf8_lossy(&data);
    let (mut output, mut last) = (String::with_capacity(text.len()), 0);
    for (span, name) in variables(&text) {
        if only.as_ref().is_some_and(|only| !only.contains(&name)) {
            continue;
        }
        output.push_str(&text[last..span.start]);
        output.push_str(&std::env::var(name).unwrap_or_default());
        last = span.end;
    }
    output.push_str(&text[last..]);
    crate::say(&output);
    0
}
