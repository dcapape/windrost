//! `awk`, as POSIX describes it and with what is most used of GNU's.

mod array;
mod builtins;
mod files;
mod format;
mod lex;
mod parse;
mod run;
mod time;
mod value;

use std::fmt;
use std::fs;

use value::Value;

/// The hour of a moment, or its day if it is not today.
pub fn moment(seconds: i64) -> String {
    let day = |seconds| time::strftime("%F", seconds, false);
    let format = if day(seconds) == day(time::now()) {
        "%H:%M:%S"
    } else {
        "%b %e"
    };
    time::strftime(format, seconds, false)
}

/// The seconds since 1970 of a local date.
pub fn local_seconds([year, month, day]: [u16; 3], [hour, minute, second]: [u16; 3]) -> i64 {
    time::mktime(
        &format!("{year} {month} {day} {hour} {minute} {second}"),
        false,
    ) as i64
}

/// What is wrong, already with the line.
#[derive(Debug)]
pub struct Error(String);

impl Error {
    fn at(line: usize, text: &str) -> Self {
        Self(format!("line {line}: {text}"))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const HELP: &str = "\
Usage: awk [options] 'program' [file ...]
       awk [options] -f program [file ...]
Options:
  -f file, --file=file            read the program from the file
  -e text, --source=text          another part of the program
  -F fs, --field-separator=fs     what separates the fields
  -v name=value, --assign=...     give a variable a value before starting
  -i file, --include=file         the same as -f, before the program
  -h, --help                      show this
  -V, --version                   show the version
";

struct Options {
    program: String,
    assignments: Vec<(String, String)>,
    separator: Option<String>,
    operands: Vec<String>,
}

enum Order {
    Run(Options),
    Say(String),
}

fn options(args: Vec<String>) -> Result<Order, String> {
    let mut args = args.into_iter();
    let mut parts: Vec<String> = vec![];
    let mut has_program = false;
    let (mut assignments, mut separator, mut operands) = (vec![], None, vec![]);
    let long = |name: &str| match name {
        "file" => Some('f'),
        "include" => Some('i'),
        "source" => Some('e'),
        "field-separator" => Some('F'),
        "assign" => Some('v'),
        _ => None,
    };
    while let Some(arg) = args.next() {
        let (option, value) = if arg == "--" {
            break;
        } else if let Some(name) = arg.strip_prefix("--") {
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (name, None),
            };
            match name {
                "help" => return Ok(Order::Say(HELP.into())),
                "version" => return Ok(Order::Say(version())),
                // What they change is already so, or does not matter here.
                "posix"
                | "traditional"
                | "re-interval"
                | "characters-as-bytes"
                | "sandbox"
                | "lint"
                | "optimize"
                | "no-optimize" => continue,
                _ => {}
            }
            let option = long(name).ok_or_else(|| format!("unrecognized option '--{name}'"))?;
            (option, value)
        } else if arg.len() > 1 && arg.starts_with('-') {
            let mut letters = arg[1..].chars();
            let option = letters.next().unwrap_or('-');
            let value = letters.as_str();
            match option {
                'h' => return Ok(Order::Say(HELP.into())),
                'V' => return Ok(Order::Say(version())),
                'b' | 'P' | 'c' | 'r' | 'O' | 's' if value.is_empty() => continue,
                'f' | 'i' | 'e' | 'F' | 'v' => {}
                _ => return Err(format!("invalid option -- '{option}'")),
            }
            (option, (!value.is_empty()).then(|| value.to_owned()))
        } else {
            operands.push(arg);
            break;
        };
        let value = value.or_else(|| args.next());
        let value = value.ok_or_else(|| format!("option requires an argument -- '{option}'"))?;
        match option {
            'f' | 'i' => {
                has_program |= option == 'f';
                let bytes = if value == "-" {
                    std::io::read_to_string(std::io::stdin()).map(String::into_bytes)
                } else {
                    fs::read(crate::path(&value))
                };
                let error = |error: std::io::Error| {
                    format!(
                        "cannot open source file '{value}': {}",
                        crate::reason(&error)
                    )
                };
                parts.push(value::decode(&bytes.map_err(error)?).into_owned());
            }
            'e' => {
                has_program = true;
                parts.push(value);
            }
            'F' => separator = Some(value),
            _ => {
                let (name, value) = assignment(&value)
                    .ok_or_else(|| format!("'{value}' argument to '-v' not in 'var=value' form"))?;
                assignments.push((name.to_owned(), value.to_owned()));
            }
        }
    }
    operands.extend(args);
    if !has_program {
        if operands.is_empty() {
            return Err(format!("no program text\n{HELP}"));
        }
        parts.push(operands.remove(0));
    }
    Ok(Order::Run(Options {
        program: parts.join("\n"),
        assignments,
        separator,
        operands,
    }))
}

fn version() -> String {
    format!("awk (windrost) {}\n", env!("CARGO_PKG_VERSION"))
}

/// The parts of `name=value`, which can also be among the files.
fn assignment(text: &str) -> Option<(&str, &str)> {
    let (name, value) = text.split_once('=')?;
    let mut chars = name.chars();
    let starts = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    (starts && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some((name, value))
}

pub fn main(args: Vec<String>) -> i32 {
    let options = match options(args) {
        Ok(Order::Run(options)) => options,
        Ok(Order::Say(text)) => {
            crate::say(&text);
            return 0;
        }
        Err(error) => {
            eprintln!("awk: {error}");
            return 2;
        }
    };
    // The programs that call themselves many times need more than what a program starts with.
    let thread = std::thread::Builder::new().stack_size(256 << 20);
    let running = thread.spawn(move || start(&options));
    match running.map(|thread| thread.join()) {
        Ok(Ok(code)) => code,
        _ => 2,
    }
}

fn start(options: &Options) -> i32 {
    let program = match parse::parse(&options.program, run::SPECIAL) {
        Ok(program) => program,
        Err(error) => {
            eprintln!("awk: cmd. {error}");
            return 1;
        }
    };
    let mut state = run::State::new(&program, &options.operands);
    if let Some(separator) = &options.separator {
        let separator = if separator == "t" { "\t" } else { separator };
        state.assign("FS", Value::text(&lex::unescape(separator)));
    }
    for (name, value) in &options.assignments {
        if program
            .functions
            .iter()
            .any(|function| function.name == *name)
        {
            eprintln!("awk: cannot use function '{name}' as variable name");
            return 2;
        }
        state.assign(name, Value::read(&lex::unescape(value)));
    }
    state.run()
}
