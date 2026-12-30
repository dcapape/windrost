//! From a line to what has to be done: quoted texts, `^`, redirections, `&`, `|`, parentheses, `if`
//! and `for`. Variables between `%` come already replaced with their value.

/// What is sent somewhere else, such as `2>&1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Redirection {
    /// 0 is the input; 1, the output, and 2, the errors.
    pub from: usize,
    pub kind: Kind,
    /// A file or, if it is `Same`, another number.
    pub target: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Read,
    Write,
    Append,
    Same,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    Exist(String),
    Defined(String),
    ErrorLevel(String),
    Version(String),
    Compare(String, String, String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loop {
    /// A list of words and files.
    Plain,
    /// `/d`: wildcards give folders.
    Folders,
    /// `/r`: in a folder and in all those inside it.
    Tree,
    /// `/l`: a count.
    Count,
    /// `/f`: lines of a file or of a command.
    Lines,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Nothing,
    Simple(String, Vec<Redirection>),
    Remark(String),
    /// With `@` in front: it is not shown before running it.
    Quiet(Box<Node>),
    Block(Box<Node>, Vec<Redirection>),
    /// `uno & dos`, and the same with `&&`, `||` and `|`.
    Both(Box<Node>, Box<Node>),
    /// Two lines of a parenthesis.
    Lines(Box<Node>, Box<Node>),
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Pipe(Box<Node>, Box<Node>),
    If {
        fold: bool,
        negated: bool,
        test: Test,
        then: Box<Node>,
        otherwise: Option<Box<Node>>,
    },
    For {
        kind: Loop,
        /// The options of `/f` or the folder of `/r`.
        options: String,
        variable: char,
        set: String,
        body: Box<Node>,
    },
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// Something is extra or missing: what was found.
    Unexpected(String),
    /// A closing parenthesis is missing, or the line continues on the next one.
    Unfinished,
}

type Result<T> = std::result::Result<T, Error>;

/// What separates words, besides the end of the line.
pub fn is_separator(c: char) -> bool {
    matches!(c, ' ' | '\t' | ',' | ';' | '=' | '\x0b' | '\x0c' | '\u{a0}')
}

/// Each number goes to a single place: the last one given.
fn add(list: &mut Vec<Redirection>, new: Redirection) {
    list.retain(|other| other.from != new.from);
    list.push(new);
}

struct Parser {
    text: Vec<char>,
    at: usize,
    /// How many parentheses are open.
    depth: usize,
    /// Whether a `^` has joined the last line with another that is not there.
    is_cut: bool,
}

pub fn parse(text: &str) -> Result<Node> {
    parse_part(text, true)
}

/// If it is not complete, a `^` at the end asks for another line.
pub fn parse_part(text: &str, is_whole: bool) -> Result<Node> {
    let mut parser = Parser {
        text: text.chars().filter(|&c| c != '\r').collect(),
        at: 0,
        depth: 0,
        is_cut: false,
    };
    let node = parser.whole();
    match parser.is_cut && !is_whole {
        true => Err(Error::Unfinished),
        false => node,
    }
}

impl Parser {
    fn whole(&mut self) -> Result<Node> {
        let parser = self;
        parser.skip_lines();
        // A closing parenthesis that was not opened makes the rest be ignored.
        if matches!(parser.peek(), None | Some(')')) {
            return Ok(Node::Nothing);
        }
        let node = parser.sequence()?;
        parser.skip();
        match parser.peek() {
            None | Some(')' | '\n') => Ok(node),
            Some(_) => Err(parser.unexpected()),
        }
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    fn ahead(&self, distance: usize) -> Option<char> {
        self.text.get(self.at + distance).copied()
    }

    /// Separators do not count before a command.
    fn skip(&mut self) {
        while self.peek().is_some_and(is_separator) {
            self.at += 1;
        }
    }

    fn skip_lines(&mut self) {
        while self.peek().is_some_and(|c| c == '\n' || is_separator(c)) {
            self.at += 1;
        }
    }

    /// What does not fit: an operator or a word.
    fn unexpected(&mut self) -> Error {
        let start = self.at;
        match self.peek() {
            None if self.depth > 0 => return Error::Unfinished,
            None => return Error::Unexpected(String::new()),
            Some(c @ ('&' | '|')) => self.at += 1 + (self.ahead(1) == Some(c)) as usize,
            Some('(' | ')' | '<' | '>' | '\n') => self.at += 1,
            Some(_) => {
                let _ = self.word();
            }
        }
        Error::Unexpected(self.text[start..self.at].iter().collect())
    }

    /// Checks whether a word comes next, ignoring case, and skips it.
    fn keyword(&mut self, word: &str) -> bool {
        let end = self.at + word.len();
        let is_there = self.text.get(self.at..end).is_some_and(|found| {
            let mut pairs = found.iter().zip(word.chars());
            pairs.all(|(a, b)| a.eq_ignore_ascii_case(&b))
        });
        let ends = |c: char| is_separator(c) || "()/\"\n&|<>".contains(c);
        let is_there = is_there && self.text.get(end).is_none_or(|&c| ends(c));
        if is_there {
            self.at = end;
        }
        is_there
    }

    /// `if /?` and `for /?`, which would not be understood.
    fn asks_help(&mut self) -> Option<&'static str> {
        let start = self.at;
        for name in ["if", "for"] {
            if self.keyword(name) {
                self.skip();
                let is_help = self.text[self.at..].starts_with(&['/', '?']);
                if is_help {
                    self.at += 2;
                    return Some(name);
                }
                self.at = start;
            }
        }
        None
    }

    /// The lines of a parenthesis or, outside it, a single one.
    fn sequence(&mut self) -> Result<Node> {
        let left = self.line()?;
        self.skip();
        if self.depth == 0 || self.peek() != Some('\n') {
            return Ok(left);
        }
        self.skip_lines();
        if matches!(self.peek(), None | Some(')')) {
            return Ok(left);
        }
        Ok(Node::Lines(Box::new(left), Box::new(self.sequence()?)))
    }

    /// Commands joined by `&`, which binds the least, `||`, `&&` and `|`.
    fn line(&mut self) -> Result<Node> {
        self.skip();
        if self.peek() == Some('@') {
            self.at += 1;
            return Ok(Node::Quiet(Box::new(self.line()?)));
        }
        let left = self.alternatives()?;
        self.skip();
        if self.peek() != Some('&') {
            return Ok(left);
        }
        self.at += 1;
        self.skip();
        match self.peek() {
            Some('\n') if self.depth > 0 => return Err(self.unexpected()),
            None | Some(')' | '\n') => return Ok(left),
            _ => {}
        }
        Ok(Node::Both(Box::new(left), Box::new(self.line()?)))
    }

    /// If that double operator comes next, skips it.
    fn double(&mut self, operator: char) -> bool {
        self.skip();
        let is_there = self.peek() == Some(operator) && self.ahead(1) == Some(operator);
        self.at += 2 * is_there as usize;
        is_there
    }

    fn alternatives(&mut self) -> Result<Node> {
        let left = self.conjunction()?;
        if !self.double('|') {
            return Ok(left);
        }
        Ok(Node::Or(Box::new(left), Box::new(self.alternatives()?)))
    }

    fn conjunction(&mut self) -> Result<Node> {
        let left = self.pipeline()?;
        if !self.double('&') {
            return Ok(left);
        }
        Ok(Node::And(Box::new(left), Box::new(self.conjunction()?)))
    }

    fn pipeline(&mut self) -> Result<Node> {
        let left = self.command()?;
        self.skip();
        if self.peek() != Some('|') || self.ahead(1) == Some('|') {
            return Ok(left);
        }
        self.at += 1;
        Ok(Node::Pipe(Box::new(left), Box::new(self.pipeline()?)))
    }

    fn command(&mut self) -> Result<Node> {
        self.skip();
        match self.peek() {
            Some('@') => {
                self.at += 1;
                return Ok(Node::Quiet(Box::new(self.command()?)));
            }
            Some('(') => return self.block(Vec::new()),
            // The redirections of a parenthesis can also go before it.
            Some(c) if "<>0123456789".contains(c) => {
                let start = self.at;
                let mut redirections = Vec::new();
                self.more_redirections(&mut redirections)?;
                self.skip();
                if !redirections.is_empty() && self.peek() == Some('(') {
                    return self.block(redirections);
                }
                self.at = start;
            }
            None | Some('&' | '|' | ')' | '\n') => return Err(self.unexpected()),
            _ => {}
        }
        if let Some(name) = self.asks_help() {
            return Ok(Node::Simple(format!("{name} /?"), Vec::new()));
        }
        if self.keyword("if") {
            return self.condition();
        }
        if self.keyword("for") {
            return self.repetition();
        }
        if self.keyword("rem") {
            let start = self.at;
            while self.peek().is_some_and(|c| c != '\n') {
                self.at += 1;
            }
            return Ok(Node::Remark(self.text[start..self.at].iter().collect()));
        }
        self.simple()
    }

    fn block(&mut self, mut redirections: Vec<Redirection>) -> Result<Node> {
        self.at += 1;
        self.depth += 1;
        self.skip_lines();
        let inside = self.sequence()?;
        self.skip_lines();
        if self.peek() != Some(')') {
            return Err(self.unexpected());
        }
        self.at += 1;
        self.depth -= 1;
        self.more_redirections(&mut redirections)?;
        Ok(Node::Block(Box::new(inside), redirections))
    }

    /// The redirections that follow one another.
    fn more_redirections(&mut self, list: &mut Vec<Redirection>) -> Result<()> {
        while self.skip_to_redirection() {
            let from = self.peek().and_then(|c| c.to_digit(10));
            self.at += from.is_some() as usize;
            add(list, self.redirection(from)?);
        }
        Ok(())
    }

    /// If there is another redirection after some separators, skips them.
    fn skip_to_redirection(&mut self) -> bool {
        let start = self.at;
        self.skip();
        let has_number = self.peek().is_some_and(|c| c.is_ascii_digit());
        let found = matches!(self.ahead(has_number as usize), Some('<' | '>'));
        if !found {
            self.at = start;
        }
        found
    }

    /// A character after `^`. At the end of the line, `^` joins it with the next one.
    fn escaped(&mut self) -> Option<char> {
        self.at += 1;
        if self.peek() == Some('\n') {
            self.at += 1;
            self.is_cut |= self.peek().is_none();
        }
        let c = self.peek()?;
        self.at += 1;
        // An end of line can also be that character, and then the command continues.
        self.is_cut |= c == '\n' && self.peek().is_none();
        Some(c)
    }

    /// An ordinary command: its text, without the `^`, and where it goes.
    fn simple(&mut self) -> Result<Node> {
        let mut text = String::new();
        let mut redirections = Vec::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            match c {
                '\n' => break,
                '"' => quoted = !quoted,
                _ if quoted => {}
                '^' => {
                    text.extend(self.escaped());
                    continue;
                }
                '&' | '|' => break,
                ')' if self.depth > 0 => break,
                '<' | '>' => {
                    // The number is attached, and separated from what comes before.
                    let mut before = text.chars().rev();
                    let from = before.next().and_then(|c| c.to_digit(10));
                    let from = from.filter(|_| before.next().is_none_or(is_separator));
                    if from.is_some() {
                        text.pop();
                    }
                    add(&mut redirections, self.redirection(from)?);
                    self.more_redirections(&mut redirections)?;
                    continue;
                }
                _ => {}
            }
            text.push(c);
            self.at += 1;
        }
        Ok(Node::Simple(text, redirections))
    }

    fn redirection(&mut self, from: Option<u32>) -> Result<Redirection> {
        let is_input = self.peek() == Some('<');
        self.at += 1;
        let mut kind = if is_input { Kind::Read } else { Kind::Write };
        if !is_input && self.peek() == Some('>') {
            self.at += 1;
            kind = Kind::Append;
        }
        let from = from.map_or(!is_input as usize, |from| from as usize);
        if self.peek() == Some('&') {
            self.at += 1;
            self.skip();
            let digit = self.peek().filter(char::is_ascii_digit);
            let target = digit.ok_or_else(|| self.unexpected())?.to_string();
            self.at += 1;
            kind = Kind::Same;
            return Ok(Redirection { from, kind, target });
        }
        self.skip();
        let target = self.word()?;
        Ok(Redirection { from, kind, target })
    }

    /// A word, with its quotes.
    fn word(&mut self) -> Result<String> {
        let mut word = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            match c {
                '\n' => break,
                '"' => quoted = !quoted,
                _ if quoted => {}
                '^' => {
                    word.extend(self.escaped());
                    continue;
                }
                '&' | '|' | '<' | '>' => break,
                ')' if self.depth > 0 => break,
                c if is_separator(c) => break,
                _ => {}
            }
            word.push(c);
            self.at += 1;
        }
        match word.is_empty() {
            true => Err(self.unexpected()),
            false => Ok(word),
        }
    }

    fn next_word(&mut self) -> Result<String> {
        self.skip();
        self.word()
    }

    fn condition(&mut self) -> Result<Node> {
        self.skip();
        let fold = self.keyword("/i");
        self.skip();
        let negated = self.keyword("not");
        self.skip();
        let test = if self.keyword("exist") {
            Test::Exist(self.next_word()?)
        } else if self.keyword("defined") {
            Test::Defined(self.next_word()?)
        } else if self.keyword("errorlevel") {
            Test::ErrorLevel(self.next_word()?)
        } else if self.keyword("cmdextversion") {
            Test::Version(self.next_word()?)
        } else {
            const OPERATORS: [&str; 6] = ["EQU", "NEQ", "LSS", "LEQ", "GTR", "GEQ"];
            let left = self.word()?;
            while self.peek().is_some_and(|c| c != '=' && is_separator(c)) {
                self.at += 1;
            }
            let operator = if self.peek() == Some('=') && self.ahead(1) == Some('=') {
                self.at += 2;
                "=="
            } else {
                let found = OPERATORS.into_iter().find(|name| self.keyword(name));
                found.ok_or_else(|| self.unexpected())?
            };
            Test::Compare(left, operator.to_owned(), self.next_word()?)
        };
        self.skip();
        let is_block = self.peek() == Some('(');
        let then = Box::new(self.line()?);
        self.skip();
        // Without parentheses, `else` is part of the command.
        let otherwise = match is_block && self.keyword("else") {
            true => Some(Box::new(self.line()?)),
            false => None,
        };
        Ok(Node::If {
            fold,
            negated,
            test,
            then,
            otherwise,
        })
    }

    fn repetition(&mut self) -> Result<Node> {
        self.skip();
        let mut kind = Loop::Plain;
        for (option, found) in [
            ("/d", Loop::Folders),
            ("/r", Loop::Tree),
            ("/l", Loop::Count),
            ("/f", Loop::Lines),
        ] {
            if self.keyword(option) {
                kind = found;
                self.skip();
            }
        }
        let mut options = String::new();
        if matches!(kind, Loop::Tree | Loop::Lines) && self.peek() != Some('%') {
            options = self.word()?;
            self.skip();
        }
        let variable = self.ahead(1).filter(|_| self.peek() == Some('%'));
        let variable = variable.filter(|_| self.ahead(2).is_some_and(is_separator));
        let variable = variable.ok_or_else(|| self.unexpected())?;
        self.at += 2;
        self.skip();
        if !self.keyword("in") {
            return Err(self.unexpected());
        }
        self.skip();
        if self.peek() != Some('(') {
            return Err(self.unexpected());
        }
        self.at += 1;
        self.depth += 1;
        let mut set = String::new();
        let mut quoted = false;
        loop {
            let Some(c) = self.peek() else {
                return Err(Error::Unfinished);
            };
            match c {
                ')' if !quoted => break,
                '^' if !quoted => {
                    set.extend(self.escaped());
                    continue;
                }
                '"' => quoted = !quoted,
                _ => {}
            }
            set.push(if c == '\n' { ' ' } else { c });
            self.at += 1;
        }
        self.at += 1;
        self.depth -= 1;
        self.skip();
        if !self.keyword("do") {
            return Err(self.unexpected());
        }
        Ok(Node::For {
            kind,
            options,
            variable,
            set,
            body: Box::new(self.line()?),
        })
    }
}

/// Writes some redirections again, with a space before each one.
pub fn write_redirections(list: &[Redirection], change: &mut dyn FnMut(&str) -> String) -> String {
    let mut text = String::new();
    for Redirection { from, kind, target } in list {
        let operator = match kind {
            Kind::Read => "<",
            Kind::Write => ">",
            Kind::Append => ">>",
            Kind::Same if *from == 0 => "<&",
            Kind::Same => ">&",
        };
        text += &format!(" {from}{operator}{}", change(target));
    }
    text
}

/// Writes a command again, as Windows does to show it or to give it to another `cmd`. `change`
/// changes each text. If it is to show it, what has `@` does not appear.
pub fn write(node: &Node, shown: bool, change: &mut dyn FnMut(&str) -> String) -> String {
    match node {
        Node::Nothing => String::new(),
        Node::Quiet(_) if shown => String::new(),
        Node::Quiet(inside) => format!("@{}", write(inside, shown, change)),
        Node::Simple(text, redirections) => {
            let mut text = change(text);
            let redirections = write_redirections(redirections, change);
            // A command with nothing after it is shown without the space.
            if shown {
                text = text.trim_start_matches(is_separator).to_owned();
            }
            if shown && !text.contains(is_separator) {
                let space = if redirections.is_empty() { "" } else { " " };
                return format!("{text}{}{space}", redirections.trim_start());
            }
            // To give it to another one, a space is not repeated, as `echo` would write it.
            if !shown && text.ends_with(' ') {
                text.pop();
            }
            match redirections.as_str() {
                "" => text + " ",
                _ => format!("{text}{redirections} "),
            }
        }
        Node::Remark(text) if shown && text.is_empty() => "rem".to_owned(),
        Node::Remark(text) => format!("rem{} ", change(text)),
        Node::Block(inside, redirections) => {
            // Windows only separates them if the first line is a single command.
            let has_lines = shown
                && matches!(&**inside, Node::Lines(first, _) if !matches!(**first, Node::Both(..)));
            let line = if has_lines { "\r\n" } else { "" };
            let inside = write(inside, shown, change);
            format!(
                "({line}{inside}{line}){} ",
                write_redirections(redirections, change)
            )
        }
        Node::Both(a, b)
        | Node::Lines(a, b)
        | Node::And(a, b)
        | Node::Or(a, b)
        | Node::Pipe(a, b) => {
            let operator = match node {
                Node::Lines(..) if shown => "\r\n",
                Node::Lines(..) => "&",
                Node::Both(..) => "&",
                Node::And(..) => "&&",
                Node::Or(..) => "||",
                _ => "|",
            };
            let left = write(a, shown, change);
            let space = if shown { " " } else { "" };
            format!("{left}{space}{operator} {}", write(b, shown, change))
        }
        Node::If {
            fold,
            negated,
            test,
            then,
            otherwise,
        } => {
            let mut text = "if ".to_owned();
            text += if *fold { "/I " } else { "" };
            text += if *negated { "not " } else { "" };
            text += &match test {
                Test::Exist(path) => format!("exist {}", change(path)),
                Test::Defined(name) => format!("defined {}", change(name)),
                Test::ErrorLevel(number) => format!("errorlevel {}", change(number)),
                Test::Version(number) => format!("cmdextversion {}", change(number)),
                Test::Compare(a, operator, b) => {
                    format!("{} {operator} {}", change(a), change(b))
                }
            };
            text += " ";
            text += &write(then, shown, change);
            if let Some(otherwise) = otherwise {
                text += " else ";
                text += &write(otherwise, shown, change);
            }
            text
        }
        Node::For {
            kind,
            options,
            variable,
            set,
            body,
        } => {
            let option = match kind {
                Loop::Plain => "",
                Loop::Folders => "/D ",
                Loop::Tree => "/R ",
                Loop::Count => "/L ",
                Loop::Lines => "/F ",
            };
            let options = match options.is_empty() {
                true => String::new(),
                false => change(options) + " ",
            };
            let set = change(set);
            let set = match kind {
                Loop::Lines => set,
                _ => words(&set).join(" "),
            };
            // Here what has `@` is shown.
            let body = match &**body {
                Node::Quiet(inside) => format!("@{}", write(inside, shown, change)),
                _ => write(body, shown, change),
            };
            format!("for {option}{options}%{variable} in ({set}) do {body}")
        }
    }
}

/// The words of a list, with their quotes.
pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in text.chars() {
        quoted ^= c == '"';
        if quoted || !is_separator(c) {
            word.push(c);
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}
