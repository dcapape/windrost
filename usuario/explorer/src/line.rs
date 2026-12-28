//! The command line, which is not split like the others: each option is followed by a comma, and
//! paths may contain spaces without quotes.

#[derive(Debug, Default, PartialEq)]
pub struct Request {
    /// The folder that is opened. With none, "Este equipo".
    pub folder: Option<String>,
    /// What is selected in it.
    pub chosen: Vec<String>,
}

/// Removes the name of the program.
fn arguments(line: &str) -> &str {
    let line = line.trim_start();
    let rest = match line.strip_prefix('"') {
        Some(inside) => inside.split_once('"').map_or("", |(_, rest)| rest),
        None => line
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest),
    };
    rest.trim()
}

/// The first value and what is left after its comma.
fn value(rest: &str) -> (&str, &str) {
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(inside) => {
            let (value, rest) = inside.split_once('"').unwrap_or((inside, ""));
            let rest = rest.trim_start();
            (value, rest.strip_prefix(',').unwrap_or(rest))
        }
        None => rest.split_once(',').unwrap_or((rest, "")),
    }
}

fn above(path: &str) -> Option<String> {
    let (folder, _) = path.trim_end_matches('\\').rsplit_once('\\')?;
    Some(match folder.ends_with(':') {
        true => format!("{folder}\\"),
        false => folder.to_owned(),
    })
}

pub fn parse(line: &str) -> Request {
    let (mut rest, mut selects) = (arguments(line), false);
    let mut paths = Vec::new();
    while !rest.is_empty() {
        let (one, after) = value(rest);
        let one = one.trim();
        // The options may also be separated by spaces.
        if let Some(option) = one.strip_prefix('/') {
            let (option, more) = option
                .split_once(char::is_whitespace)
                .unwrap_or((option, ""));
            selects |= option.eq_ignore_ascii_case("select");
            if !more.trim().is_empty() {
                paths.push(more.trim().to_owned());
            }
        } else if !one.is_empty() {
            paths.push(one.to_owned());
        }
        rest = after.trim_start();
    }
    match selects {
        true => Request {
            folder: paths.first().and_then(|path| above(path)),
            chosen: paths,
        },
        false => Request {
            folder: paths.into_iter().next(),
            chosen: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(line: &str, folder: Option<&str>, chosen: &[&str]) {
        let request = Request {
            folder: folder.map(str::to_owned),
            chosen: chosen.iter().map(|&path| path.to_owned()).collect(),
        };
        assert_eq!(parse(line), request, "{line}");
    }

    #[test]
    fn lines() {
        check("explorer.exe", None, &[]);
        check(r"explorer C:\Dos palabras", Some(r"C:\Dos palabras"), &[]);
        check(
            r#""C:\Windows\explorer.exe" "C:\Dos palabras""#,
            Some(r"C:\Dos palabras"),
            &[],
        );
        check(r"explorer /e,C:\Windows", Some(r"C:\Windows"), &[]);
        check(r"explorer /n,/root,C:\Windows", Some(r"C:\Windows"), &[]);
        let one = r"C:\Una carpeta\a.txt";
        check(
            &format!("explorer /select,{one}"),
            Some(r"C:\Una carpeta"),
            &[one],
        );
        check(
            &format!("explorer /select, \"{one}\",\"C:\\Una carpeta\\b,c\""),
            Some(r"C:\Una carpeta"),
            &[one, r"C:\Una carpeta\b,c"],
        );
        check(r"explorer /select,C:\a", Some(r"C:\"), &[r"C:\a"]);
    }
}
