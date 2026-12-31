//! `cmd.exe`: the command interpreter that many Windows programs call, almost always with `cmd /c
//! orden`. It does the same as that of Windows 10, which is compared line by line in
//! `ejemplos/src/bin/interprete.rs`, and the `.bat` and `.cmd` files, in `lotes.rs`.
//!
//! A line goes through these changes, in this order:
//!
//! 1. `%VARIABLE%` is replaced with its value (`expand.rs`).
//! 2. It is split into commands and the `^` are removed (`parse.rs`).
//! 3. When running each command, the letters of the `for` are replaced and, with `/v:on`, `!VARIABLE!`.

mod arithmetic;
mod assoc;
mod batch;
mod complete;
mod expand;
mod inside;
mod launch;
mod links;
mod loops;
mod parse;

use batch::{Batch, INTERRUPTED};
use complete::Typed;
use expand::{Values, letters};
use launch::{Child, Redirected};
use ordenes::pages;
use parse::{Error, Node, Redirection, Test, is_separator};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::{env, slice};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

/// Writes a message where the errors go.
fn complain(text: &str) {
    let _ = pages::write(&mut io::stderr(), &format!("{text}\r\n"));
}

/// Writes without a line break.
fn put(text: &str) {
    ordenes::print(format_args!("{text}"));
}

pub struct Shell {
    values: Values,
    /// Whether it shows the commands of the `for` before running them.
    echo: bool,
    /// Whether `!VARIABLE!` is enabled.
    delayed: bool,
    /// The letters of the running `for`.
    letters: Vec<(char, String)>,
    /// The folders of `pushd`.
    folders: Vec<inside::Pushed>,
    /// That the rest of the line is not to be run: it has jumped to another part of the batch file,
    /// or has left it.
    stopping: bool,
    /// That all the running files are to be abandoned, because one is badly written.
    broken: bool,
}

impl Shell {
    /// Replaces what is replaced when running a command.
    fn change(&self, text: &str) -> String {
        let text = letters(text, &self.letters);
        match self.delayed {
            true => self.values.delayed(&text),
            false => text,
        }
    }

    /// Runs a line and returns its code.
    fn line(&mut self, text: &str) -> Result<i32, Error> {
        // Outside a batch file this does not fail.
        let text = self.values.percent(text).unwrap_or_default();
        let node = parse::parse(&text)?;
        let code = self.run(&node);
        self.stopping = false;
        self.broken = false;
        Ok(code)
    }

    /// The same, and says so if it is not understood.
    fn whole_line(&mut self, text: &str) -> i32 {
        self.line(text).unwrap_or_else(|error| {
            self.values.error_level = 1;
            explain(&error);
            1
        })
    }

    /// Records the code of a command where `if errorlevel` and `%ERRORLEVEL%` see it.
    fn set(&mut self, code: i32) -> i32 {
        self.values.error_level = code;
        code
    }

    fn redirect(&self, list: &[Redirection]) -> Option<Redirected> {
        let list: Vec<_> = list
            .iter()
            .map(|redirection| Redirection {
                target: self.change(&redirection.target),
                ..*redirection
            })
            .collect();
        launch::redirect(&list)
            .inspect_err(|error| complain(error))
            .ok()
    }

    fn run(&mut self, node: &Node) -> i32 {
        match node {
            Node::Nothing | Node::Remark(_) => 0,
            Node::Quiet(inside) => self.run(inside),
            Node::Simple(text, redirections) => match self.redirect(redirections) {
                Some(_redirected) => self.simple(&self.change(text), false),
                None => 1,
            },
            Node::Block(inside, redirections) => match self.redirect(redirections) {
                Some(_redirected) => self.run(inside),
                None => 1,
            },
            Node::Both(first, second) | Node::Lines(first, second) => match self.run(first) {
                code if self.stopping => code,
                _ => self.run(second),
            },
            Node::And(first, second) => match self.run(first) {
                0 if !self.stopping => self.run(second),
                code => code,
            },
            Node::Or(first, second) => match self.run(first) {
                0 => 0,
                code if self.stopping => code,
                code => {
                    self.set(code);
                    self.run(second)
                }
            },
            Node::Pipe(..) => self.pipeline(node),
            Node::If {
                fold,
                negated,
                test,
                then,
                otherwise,
            } => {
                if self.test(test, *fold) != *negated {
                    return self.run(then);
                }
                otherwise.as_ref().map_or(0, |node| self.run(node))
            }
            Node::For {
                kind,
                options,
                variable,
                set,
                body,
            } => self.repeat(*kind, options, *variable, set, body),
        }
    }

    /// Runs the body of a `for` with the corresponding values.
    fn turn(&mut self, values: impl IntoIterator<Item = (char, String)>, body: &Node) -> i32 {
        let before = self.letters.len();
        self.letters.extend(values);
        if self.echo && !matches!(body, Node::Quiet(_)) {
            let letters = &self.letters;
            let text = parse::write(body, true, &mut |text| expand::letters(text, letters));
            put(&format!("\r\n{}{text}\r\n", inside::prompt()));
        }
        let code = self.run(body);
        self.letters.truncate(before);
        code
    }

    fn test(&self, test: &Test, fold: bool) -> bool {
        let number = |text: &String| self.change(text).trim().parse::<i32>().unwrap_or(0);
        match test {
            Test::Exist(path) => {
                !ordenes::words::expand(&self.change(path).replace('"', "")).is_empty()
            }
            Test::Defined(name) => env::var_os(self.change(name)).is_some(),
            Test::ErrorLevel(text) => self.values.error_level >= number(text),
            Test::Version(text) => 2 >= number(text),
            Test::Compare(left, operator, right) => {
                let (left, right) = (self.change(left), self.change(right));
                let (left, right) = match fold {
                    true => (left.to_lowercase(), right.to_lowercase()),
                    false => (left, right),
                };
                if operator == "==" {
                    return left == right;
                }
                let order = match (integer(&left), integer(&right)) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    // As in dictionaries: uppercase letters, after their lowercase one.
                    _ => {
                        let key = |text: &str| text.to_lowercase();
                        key(&left).cmp(&key(&right)).then(right.cmp(&left))
                    }
                };
                match operator.as_str() {
                    "EQU" => order.is_eq(),
                    "NEQ" => order.is_ne(),
                    "LSS" => order.is_lt(),
                    "LEQ" => order.is_le(),
                    "GTR" => order.is_gt(),
                    _ => order.is_ge(),
                }
            }
        }
    }

    /// A command with nothing else: one of those here or a program. `called` is whether it comes
    /// from `call`, which in a batch file waits for another to end.
    fn simple(&mut self, text: &str, called: bool) -> i32 {
        let text = text.trim_start_matches(is_separator);
        if text.is_empty() {
            return 0;
        }
        // The only thing of these that gets here.
        if let "if /?" | "for /?" = text {
            ordenes::help::show(text.trim_end_matches(" /?"));
            return self.set(0);
        }
        if let Some((name, rest)) = inside::split(text) {
            return self.inside(name, rest);
        }
        let word = text.trim_end();
        if word.len() == 2 && word.ends_with(':') {
            let code = inside::change_drive(word);
            return self.set(code);
        }
        let (name, rest) = split_name(text);
        let opened = match locate(name) {
            Ok(path) if is_batch(&path) => {
                return self.run_batch(Batch::new(&path, name, rest), called);
            }
            Ok(path) => spawn(&path, name, rest, None),
            Err(error) => Err(error),
        };
        match opened {
            Ok(child) => {
                let code = child.wait();
                self.set(code)
            }
            Err(error) => {
                complain(&error.text);
                self.values.error_level = error.level;
                1
            }
        }
    }

    /// Opens a program from what was written to call it.
    fn open(&self, text: &str, folder: Option<&str>) -> Result<Child, CannotOpen> {
        let (name, rest) = split_name(text);
        let path = locate(name)?;
        match is_batch(&path) {
            true => self.another("/s /d /c", text, folder),
            false => spawn(&path, name, rest, folder),
        }
    }

    /// Like `open`, but a document is opened too, with its program.
    fn open_any(&self, text: &str, folder: Option<&str>) -> Result<Child, CannotOpen> {
        let (name, rest) = split_name(text);
        match launch::find(name) {
            Some(path) if !is_program(&path) => open_with_its_program(&path, rest, folder),
            _ => self.open(text, folder),
        }
    }

    /// Everything joined by `|`, at the same time. The code of the last one counts.
    fn pipeline(&mut self, node: &Node) -> i32 {
        let mut sides = Vec::new();
        let mut rest = node;
        while let Node::Pipe(left, right) = rest {
            sides.push(&**left);
            rest = right;
        }
        sides.push(rest);
        let last = sides.len() - 1;
        let mut children = Vec::new();
        let mut input = None;
        for (index, side) in sides.into_iter().enumerate() {
            let mut redirected = Redirected::default();
            if let Some(reader) = input.take() {
                redirected.set(0, reader);
            }
            if index < last {
                match launch::pipe() {
                    Ok((reader, writer)) => {
                        redirected.set(1, writer);
                        input = Some(reader);
                    }
                    Err(error) => {
                        complain(&error.to_string());
                        return self.set(1);
                    }
                }
            }
            match self.side(side) {
                Some(child) => children.push(child),
                // If one is missing, the rest are not opened.
                None => {
                    drop(input);
                    drop(redirected);
                    children.into_iter().for_each(|child| _ = child.wait());
                    return self.set(255);
                }
            }
        }
        let mut code = 0;
        for child in children {
            code = child.wait();
        }
        self.set(code)
    }

    /// Opens one side of a pipe. What is not a program is run by another `cmd`.
    fn side(&self, node: &Node) -> Option<Child> {
        let opened = |child: Result<Child, CannotOpen>| {
            child.inspect_err(|error| complain(&error.text)).ok()
        };
        let text = match node {
            Node::Simple(text, redirections) => {
                let command = self.change(text);
                let command = command.trim_start_matches(is_separator);
                if inside::split(command).is_none() && !command.is_empty() {
                    let _redirected = self.redirect(redirections)?;
                    return opened(self.open(command, None));
                }
                let change = &mut |text: &str| self.change(text);
                let text = parse::write_redirections(redirections, change);
                let command = match text.as_str() {
                    "" => command,
                    _ => command.strip_suffix(' ').unwrap_or(command),
                };
                command.to_owned() + &text
            }
            _ => parse::write(node, false, &mut |text| letters(text, &self.letters)),
        };
        opened(self.another("/s /d /c", &text, None))
    }

    /// Opens another `cmd` like this one.
    fn another(
        &self,
        options: &str,
        text: &str,
        folder: Option<&str>,
    ) -> Result<Child, CannotOpen> {
        let error = |text| CannotOpen { text, level: 1 };
        let own = env::current_exe().map_err(|problem| error(problem.to_string()))?;
        let line = match text {
            "" => format!("\"{}\"", own.display()),
            _ => format!("\"{}\" {options}\"{text}\"", own.display()),
        };
        launch::spawn(&own, &line, folder).map_err(|problem| error(launch::explain(&problem)))
    }

    /// Prompts and runs commands until there are no more or one is `exit`.
    fn talk(&mut self) -> i32 {
        let echoes = !io::stdin().is_terminal();
        let mut was_blank = false;
        loop {
            let space = if was_blank { "" } else { "\r\n" };
            put(&format!("{space}{}", inside::prompt()));
            let mut text = String::new();
            loop {
                let typed = match echoes {
                    true => ordenes::read_line().map_or(Typed::End, Typed::Line),
                    false => complete::read_line(),
                };
                let line = match typed {
                    Typed::Line(line) => line,
                    Typed::Interrupted => {
                        text.clear();
                        break;
                    }
                    Typed::End => return self.values.error_level,
                };
                if echoes && self.echo {
                    put(&format!("{line}\r\n"));
                }
                text += &line;
                let expanded = self.values.percent(&text).unwrap_or_default();
                if parse::parse(&expanded) != Err(Error::Unfinished) {
                    break;
                }
                text.push('\n');
                put("¿Más? ");
            }
            was_blank = text.trim().is_empty();
            if !was_blank {
                INTERRUPTED.store(false, Ordering::Relaxed);
                self.whole_line(&text);
            }
        }
    }
}

/// Why a program could not be opened, and what is recorded in `ERRORLEVEL`.
struct CannotOpen {
    text: String,
    level: i32,
}

/// Says what is wrong in a line.
fn explain(error: &Error) {
    match error {
        Error::Unfinished => {}
        Error::Unexpected(text) if text.trim().is_empty() => {
            complain("La sintaxis del comando no es correcta.");
        }
        Error::Unexpected(text) => complain(&format!("No se esperaba {text} ahora.")),
    }
}

/// Searches for a program, a batch file, a shortcut or a console such as `services.msc`.
fn locate(name: &str) -> Result<PathBuf, CannotOpen> {
    let path = launch::find(name).ok_or_else(|| {
        let text = format!(
            "\"{}\" no se reconoce como un comando interno o externo,\r\n\
             programa o archivo por lotes ejecutable.",
            name.replace('"', "")
        );
        CannotOpen { text, level: 9009 }
    })?;
    if is_program(&path) {
        return Ok(path);
    }
    let text = format!("{}: no es un programa.", path.display());
    Err(CannotOpen { text, level: 1 })
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().unwrap_or_default();
    let mut extensions = extensions.iter();
    extensions.any(|other| extension.eq_ignore_ascii_case(other))
}

fn is_batch(path: &Path) -> bool {
    has_extension(path, &["bat", "cmd"])
}

fn is_program(path: &Path) -> bool {
    is_batch(path) || has_extension(path, &["exe", "com", "lnk", "msc"])
}

/// Opens a shortcut, a document or an address.
fn open_with_its_program(
    path: &Path,
    rest: &str,
    folder: Option<&str>,
) -> Result<Child, CannotOpen> {
    launch::follow(path, rest, folder).map_err(|text| CannotOpen { text, level: 1 })
}

fn spawn(path: &Path, name: &str, rest: &str, folder: Option<&str>) -> Result<Child, CannotOpen> {
    const ELEVATION_REQUIRED: i32 = 740;
    if has_extension(path, &["lnk", "msc"]) {
        return open_with_its_program(path, rest, folder);
    }
    // Windows always puts a space after the name, even if there is already another.
    let line = match rest.is_empty() {
        true => name.to_owned(),
        false => format!("{name} {rest}"),
    };
    launch::spawn(path, &line, folder).or_else(|error| match error.raw_os_error() {
        // The user is asked, and it has its own console.
        Some(ELEVATION_REQUIRED) => open_with_its_program(path, rest, folder),
        _ => Err(CannotOpen {
            text: launch::explain(&error),
            level: 1,
        }),
    })
}

/// A number like those of C, or nothing.
fn integer(text: &str) -> Option<i64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text),
    };
    let value = match digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        Some(digits) => i64::from_str_radix(digits, 16),
        None if digits.len() > 1 && digits.starts_with('0') => i64::from_str_radix(digits, 8),
        None => digits.parse(),
    };
    value
        .ok()
        .filter(|_| !digits.starts_with('+'))
        .map(|value| sign * value)
}

/// Separates the name of a program from what follows it.
fn split_name(text: &str) -> (&str, &str) {
    let mut quoted = false;
    let end = text.find(|c| {
        quoted ^= c == '"';
        !quoted && (c == '/' || is_separator(c))
    });
    text.split_at(end.unwrap_or(text.len()))
}

/// The quotes that surround what goes after `/c` are removed, unless they are those of a program
/// with spaces in its name.
fn strip_quotes(text: &str, always: bool) -> String {
    let text = text.trim_start();
    let Some(inside) = text.strip_prefix('"') else {
        return text.to_owned();
    };
    let Some((before, after)) = inside.rsplit_once('"') else {
        return inside.to_owned();
    };
    let is_program = !always
        && !before.contains('"')
        && !before.contains(['&', '<', '>', '(', ')', '@', '^', '|'])
        && before.contains(char::is_whitespace)
        && launch::find(before).is_some();
    match is_program {
        true => text.to_owned(),
        false => format!("{before}{after}"),
    }
}

/// What was requested when opening it.
#[derive(Default)]
struct Options {
    /// What goes after `/c` or `/k`.
    order: Option<String>,
    /// Continue afterwards, with `/k`.
    stays: bool,
    quiet: bool,
    strips: bool,
    delayed: bool,
}

impl Options {
    /// `line` is the whole command line, untouched.
    fn parse(line: &str) -> Self {
        let mut options = Self::default();
        let mut quoted = false;
        let end = line.find(|c: char| {
            quoted ^= c == '"';
            !quoted && (c.is_whitespace() || c == '/')
        });
        let mut rest = &line[end.unwrap_or(line.len())..];
        while let Some(place) = rest.find('/') {
            rest = &rest[place + 1..];
            let mut left = rest.chars();
            let Some(option) = left.next() else {
                break;
            };
            let value = left.as_str();
            match option.to_ascii_lowercase() {
                letter @ ('c' | 'k' | 'r') => {
                    options.stays = letter == 'k';
                    options.order = Some(strip_quotes(value, options.strips));
                    break;
                }
                'q' => options.quiet = true,
                's' => options.strips = true,
                'v' => options.delayed = !value.to_ascii_lowercase().starts_with(":off"),
                _ => {}
            }
        }
        options
    }
}

fn command_line() -> String {
    // SAFETY: it is a null-terminated text that lasts as long as the process.
    unsafe {
        let line = GetCommandLineW();
        let length = (0..).take_while(|&i| *line.add(i) != 0).count();
        String::from_utf16_lossy(slice::from_raw_parts(line, length))
    }
}

/// Keyboard interrupts are for the program that is running. A batch file also asks whether to stop.
extern "system" fn ignore(_event: u32) -> i32 {
    INTERRUPTED.store(true, Ordering::Relaxed);
    1
}

fn main() {
    let line = command_line();
    if env::args_os()
        .nth(1)
        .is_some_and(|argument| argument == "/?")
    {
        ordenes::help::show("cmd");
        return;
    }
    let options = Options::parse(&line);
    // The ones `cmd` sets if nobody has set them. SAFETY: there is only one thread.
    unsafe {
        for (name, value) in [("PROMPT", "$P$G"), ("PATHEXT", ".COM;.EXE;.BAT;.CMD")] {
            if env::var_os(name).is_none() {
                env::set_var(name, value);
            }
        }
        if env::var_os("COMSPEC").is_none()
            && let Ok(own) = env::current_exe()
        {
            env::set_var("COMSPEC", own);
        }
    }
    let mut shell = Shell {
        values: Values {
            error_level: 0,
            line,
            batches: Vec::new(),
        },
        echo: !options.quiet,
        delayed: options.delayed,
        letters: Vec::new(),
        folders: Vec::new(),
        stopping: false,
        broken: false,
    };
    let stays = options.stays || options.order.is_none();
    if stays {
        // SAFETY: the function is always available.
        unsafe { SetConsoleCtrlHandler(ignore, 1) };
    }
    if options.order.is_none() {
        ordenes::report(ordenes::run("ver", &[]));
    }
    let mut code = options.order.map_or(0, |order| shell.whole_line(&order));
    if stays {
        code = shell.talk();
    }
    let _ = io::stdout().flush();
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_after_c() {
        assert_eq!(strip_quotes(" echo \"a b\"", false), "echo \"a b\"");
        assert_eq!(
            strip_quotes("\"echo a & echo b\"", false),
            "echo a & echo b"
        );
        assert_eq!(strip_quotes("\"\"a b\" \"c\"\"", true), "\"a b\" \"c\"");
        assert_eq!(strip_quotes("\"a\" b", false), "a b");
    }

    #[test]
    fn options_can_go_together() {
        let options = Options::parse(r#""C:\a b\cmd.exe" /d/s /V:ON /c "echo /q""#);
        assert!(options.strips && options.delayed && !options.quiet && !options.stays);
        assert_eq!(options.order.as_deref(), Some("echo /q"));
    }

    #[test]
    fn unquoted_only_removes_the_outside() {
        assert_eq!(expand::unquoted("\"a \"b\" c\""), "a \"b\" c");
    }
}
