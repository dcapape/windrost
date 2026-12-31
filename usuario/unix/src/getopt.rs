//! `getopt`: puts the options of a script in order.

use std::collections::VecDeque;

struct Long {
    name: String,
    /// 0 without a value, 1 with it and 2 if it is optional.
    value: u8,
}

fn values(text: &str) -> (&str, u8) {
    match text.strip_suffix("::") {
        Some(name) => (name, 2),
        None => text.strip_suffix(':').map_or((text, 0), |name| (name, 1)),
    }
}

/// For `sh` to read it again as it was.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    // The old way, without options of its own: `getopt ab:c "$@"`.
    let is_old = args.first().is_some_and(|arg| !arg.starts_with('-'));
    let mut args: VecDeque<String> = args.into();
    let (mut short, mut long) = (None, vec![]);
    let (mut name, mut is_quiet, mut only_check, mut is_plain) =
        ("getopt".to_owned(), false, false, is_old);
    let mut is_alternative = false;
    if is_old {
        short = args.pop_front();
        if args.front().is_some_and(|arg| arg == "--") {
            args.pop_front();
        }
    }
    while !is_old && let Some(arg) = args.pop_front() {
        let (option, stuck) = match arg.strip_prefix("--") {
            Some("") => break,
            Some(rest) => {
                let (option, value) = rest
                    .split_once('=')
                    .map_or((rest, None), |(o, v)| (o, Some(v)));
                (option.to_owned(), value.map(str::to_owned))
            }
            None if arg.len() > 1 && arg.starts_with('-') => {
                let (letter, rest) = arg[1..].split_at(1);
                (
                    letter.to_owned(),
                    (!rest.is_empty()).then(|| rest.to_owned()),
                )
            }
            None => {
                args.push_front(arg);
                break;
            }
        };
        let mut value = || {
            stuck
                .clone()
                .or_else(|| args.pop_front())
                .unwrap_or_default()
        };
        match option.as_str() {
            "o" | "options" => short = Some(value()),
            "l" | "longoptions" | "long" => {
                long.extend(
                    value()
                        .split([',', ' '])
                        .filter(|name| !name.is_empty())
                        .map(|text| {
                            let (name, value) = values(text);
                            Long {
                                name: name.into(),
                                value,
                            }
                        }),
                );
            }
            "n" | "name" => name = value(),
            "q" | "quiet" => is_quiet = true,
            "Q" | "quiet-output" => only_check = true,
            "u" | "unquoted" => is_plain = true,
            "a" | "alternative" => is_alternative = true,
            "s" | "shell" => {
                value();
            }
            // Its scripts look at it to know that it is the new one.
            "T" | "test" => return 4,
            "h" | "help" => {
                crate::say(
                    "Usage: getopt [-a] [-n name] [-q] [-Q] [-u] -o letters [-l names] -- argument ...\n",
                );
                return 0;
            }
            _ => {
                eprintln!("getopt: unrecognized option '{arg}'");
                return 2;
            }
        }
    }
    let Some(short) = short.or_else(|| args.pop_front()) else {
        eprintln!("getopt: missing optstring argument");
        return 2;
    };
    // `+` stops at the first operand and `-` leaves them where they are.
    let stops = short.starts_with('+') || std::env::var_os("POSIXLY_CORRECT").is_some();
    let keeps = short.starts_with('-');
    let short = short.trim_start_matches(['+', '-']);
    let (mut output, mut operands, mut code) = (vec![], vec![], 0);
    let mut fail = |text: String| {
        code = 1;
        if !is_quiet {
            eprintln!("{name}: {text}");
        }
    };
    let quote = |text: &str| {
        if is_plain {
            text.to_owned()
        } else {
            quote(text)
        }
    };
    while let Some(arg) = args.pop_front() {
        if arg == "--" {
            operands.extend(args.drain(..));
            break;
        }
        let long_name = arg.strip_prefix("--").or_else(|| {
            arg.strip_prefix('-')
                .filter(|rest| is_alternative && rest.chars().count() > 1)
        });
        if let Some(rest) = long_name {
            let (option, value) = rest
                .split_once('=')
                .map_or((rest, None), |(o, v)| (o, Some(v)));
            let exact: Vec<_> = long.iter().filter(|long| long.name == option).collect();
            let like: Vec<_> = long
                .iter()
                .filter(|long| long.name.starts_with(option))
                .collect();
            let found = match (exact.as_slice(), like.as_slice()) {
                ([one, ..], _) | ([], [one]) => *one,
                ([], []) => {
                    fail(format!("unrecognized option '--{option}'"));
                    continue;
                }
                _ => {
                    fail(format!("option '--{option}' is ambiguous"));
                    continue;
                }
            };
            let value = match (found.value, value) {
                (0, Some(_)) => {
                    fail(format!(
                        "option '--{}' doesn't allow an argument",
                        found.name
                    ));
                    continue;
                }
                (0, None) => None,
                (1, None) => match args.pop_front() {
                    Some(value) => Some(value),
                    None => {
                        fail(format!("option '--{}' requires an argument", found.name));
                        continue;
                    }
                },
                (_, value) => Some(value.unwrap_or_default().to_owned()),
            };
            output.push(format!("--{}", found.name));
            output.extend(value.map(|value| quote(&value)));
        } else if arg.len() > 1 && arg.starts_with('-') {
            let mut letters = arg[1..].chars();
            while let Some(letter) = letters.next() {
                let Some(at) = short.find(letter).filter(|_| letter != ':') else {
                    fail(format!("invalid option -- '{letter}'"));
                    continue;
                };
                let after = &short[at + letter.len_utf8()..];
                if !after.starts_with(':') {
                    output.push(format!("-{letter}"));
                    continue;
                }
                let stuck = letters.as_str().to_owned();
                let value = if !stuck.is_empty() || after.starts_with("::") {
                    Some(stuck)
                } else {
                    args.pop_front()
                };
                match value {
                    Some(value) => output.extend([format!("-{letter}"), quote(&value)]),
                    None => fail(format!("option requires an argument -- '{letter}'")),
                }
                break;
            }
        } else if keeps {
            output.push(quote(&arg));
        } else {
            operands.push(arg);
            if stops {
                operands.extend(args.drain(..));
            }
        }
    }
    output.push("--".into());
    output.extend(operands.iter().map(|operand| quote(operand)));
    if !only_check {
        crate::say(&format!(" {}\n", output.join(" ")));
    }
    code
}
