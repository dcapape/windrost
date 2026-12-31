//! From the words of a program to what has to be done.

use std::collections::HashMap;
use std::rc::Rc;

use super::Error;
use super::lex::{self, Builtin, Placed, Token, Word};
use super::value::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    Global(usize),
    Local(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Less,
    LessEqual,
    Equal,
    Different,
    Greater,
    GreaterEqual,
}

#[derive(Debug)]
pub enum Place {
    Var(Var),
    Field(Box<Expr>),
    Item(Var, Vec<Expr>),
}

#[derive(Debug)]
pub enum Source {
    /// The files of the program.
    Main,
    File(Box<Expr>),
    Command(Box<Expr>),
}

#[derive(Debug)]
pub enum Expr {
    Constant(Value),
    /// On its own, it is whether the record has it.
    Regex(Rc<str>),
    Get(Place),
    Assign(Place, Box<Expr>),
    Update(Place, Op, Box<Expr>),
    /// What it adds, and whether its value is the one before adding.
    Step(Place, f64, bool),
    Arithmetic(Op, Box<Expr>, Box<Expr>),
    Compare(Compare, Box<Expr>, Box<Expr>),
    Join(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Negative(Box<Expr>),
    Positive(Box<Expr>),
    Choose(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Whether it has to match, the text and the expression.
    Match(bool, Box<Expr>, Box<Expr>),
    In(Vec<Expr>, Var),
    Call(usize, Vec<Expr>),
    Builtin(Builtin, Vec<Expr>),
    Getline(Option<Place>, Source),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    File,
    Append,
    Command,
}

pub type Output = Option<(Kind, Expr)>;

#[derive(Debug)]
pub enum Stmt {
    Expr(Expr),
    Print(Vec<Expr>, Output),
    Printf(Vec<Expr>, Output),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    Do(Box<Stmt>, Expr),
    For(
        Option<Box<Stmt>>,
        Option<Expr>,
        Option<Box<Stmt>>,
        Box<Stmt>,
    ),
    ForIn(Var, Var, Box<Stmt>),
    /// Each case is a value, or none for `default`, and where its statements start.
    Switch(Expr, Vec<(Option<Expr>, usize)>, Vec<Stmt>),
    Block(Vec<Stmt>),
    Next,
    NextFile,
    Exit(Option<Expr>),
    Return(Option<Expr>),
    Break,
    Continue,
    Delete(Var, Vec<Expr>),
}

#[derive(Debug)]
pub enum Pattern {
    Always,
    When(Expr),
    /// The number is its place in the list of the ranges that are open.
    Range(Expr, Expr, usize),
}

#[derive(Debug, Default)]
pub struct Function {
    pub name: String,
    pub params: usize,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Default)]
pub struct Program {
    pub begin: Vec<Vec<Stmt>>,
    pub rules: Vec<(Pattern, Option<Vec<Stmt>>)>,
    pub end: Vec<Vec<Stmt>>,
    pub functions: Vec<Function>,
    pub globals: Vec<String>,
    pub ranges: usize,
}

struct Parser {
    tokens: Vec<Placed>,
    at: usize,
    program: Program,
    globals: HashMap<String, usize>,
    functions: HashMap<String, usize>,
    defined: Vec<bool>,
    /// The line of the first call to each one.
    called: Vec<usize>,
    locals: Vec<String>,
    /// Inside a `print` without parentheses, `>` is where to write.
    no_greater: bool,
    /// In the first part of a `for`.
    no_in: bool,
    in_function: bool,
    loops: usize,
}

type Parsed<T = Expr> = Result<T, Error>;

pub fn parse(text: &str, known: &[&str]) -> Parsed<Program> {
    let mut parser = Parser {
        tokens: lex::tokens(text)?,
        at: 0,
        program: Program::default(),
        globals: HashMap::new(),
        functions: HashMap::new(),
        defined: vec![],
        called: vec![],
        locals: vec![],
        no_greater: false,
        no_in: false,
        in_function: false,
        loops: 0,
    };
    for name in known {
        parser.global(name);
    }
    parser.items()?;
    if let Some(missing) = parser.defined.iter().position(|is_defined| !is_defined) {
        let name = &parser.program.functions[missing].name;
        let text = format!("function '{name}' not defined");
        return Err(Error::at(parser.called[missing], &text));
    }
    Ok(parser.program)
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.at].0
    }

    fn line(&self) -> usize {
        self.tokens[self.at].1
    }

    fn next(&mut self) -> Token {
        let token = self.tokens[self.at].0.clone();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    fn is(&self, sign: &str) -> bool {
        matches!(self.peek(), Token::Sign(found) if *found == sign)
    }

    fn is_word(&self, word: Word) -> bool {
        *self.peek() == Token::Word(word)
    }

    fn take(&mut self, sign: &str) -> bool {
        let found = self.is(sign);
        if found {
            self.next();
        }
        found
    }

    fn take_word(&mut self, word: Word) -> bool {
        let found = self.is_word(word);
        if found {
            self.next();
        }
        found
    }

    fn expect(&mut self, sign: &str) -> Parsed<()> {
        if self.take(sign) {
            Ok(())
        } else {
            Err(self.unexpected())
        }
    }

    fn unexpected(&self) -> Error {
        let what = match self.peek() {
            Token::End => "unexpected end of the program".into(),
            Token::Newline => "unexpected newline".into(),
            Token::Sign(sign) => format!("unexpected '{sign}'"),
            Token::Name(name) | Token::Call(name) => format!("unexpected '{name}'"),
            Token::Text(text) => format!("unexpected \"{text}\""),
            Token::Regex(regex) => format!("unexpected /{regex}/"),
            Token::Number(number) => format!("unexpected {number}"),
            Token::Word(word) => format!("unexpected '{}'", format!("{word:?}").to_lowercase()),
            Token::Builtin(name) => format!("unexpected '{}'", format!("{name:?}").to_lowercase()),
        };
        Error::at(self.line(), &format!("syntax error: {what}"))
    }

    fn newlines(&mut self) {
        while *self.peek() == Token::Newline {
            self.next();
        }
    }

    /// Newlines and semicolons.
    fn separators(&mut self) {
        while *self.peek() == Token::Newline || self.is(";") {
            self.next();
        }
    }

    fn global(&mut self, name: &str) -> usize {
        if let Some(index) = self.globals.get(name) {
            return *index;
        }
        let index = self.program.globals.len();
        self.program.globals.push(name.into());
        self.globals.insert(name.into(), index);
        index
    }

    fn var(&mut self, name: &str) -> Var {
        match self.locals.iter().position(|local| local == name) {
            Some(index) => Var::Local(index),
            None => Var::Global(self.global(name)),
        }
    }

    fn function(&mut self, name: &str) -> usize {
        if let Some(index) = self.functions.get(name) {
            return *index;
        }
        let index = self.program.functions.len();
        self.program.functions.push(Function {
            name: name.into(),
            ..Function::default()
        });
        self.functions.insert(name.into(), index);
        self.defined.push(false);
        self.called.push(self.line());
        index
    }

    fn items(&mut self) -> Parsed<()> {
        loop {
            self.separators();
            match self.peek() {
                Token::End => return Ok(()),
                Token::Word(Word::Begin) => {
                    self.next();
                    let body = self.block()?;
                    self.program.begin.push(body);
                }
                Token::Word(Word::End) => {
                    self.next();
                    let body = self.block()?;
                    self.program.end.push(body);
                }
                Token::Word(Word::Function) => self.definition()?,
                Token::Sign("{") => {
                    let body = self.block()?;
                    self.program.rules.push((Pattern::Always, Some(body)));
                }
                _ => {
                    let first = self.expr()?;
                    let pattern = if self.take(",") {
                        self.newlines();
                        let last = self.expr()?;
                        self.program.ranges += 1;
                        Pattern::Range(first, last, self.program.ranges - 1)
                    } else {
                        Pattern::When(first)
                    };
                    let body = if self.is("{") {
                        Some(self.block()?)
                    } else {
                        None
                    };
                    if body.is_none() && *self.peek() != Token::Newline && !self.is(";") {
                        return Err(self.unexpected());
                    }
                    self.program.rules.push((pattern, body));
                }
            }
        }
    }

    fn definition(&mut self) -> Parsed<()> {
        self.next();
        let line = self.line();
        let (Token::Name(name) | Token::Call(name)) = self.next() else {
            self.at -= 1;
            return Err(self.unexpected());
        };
        let index = self.function(&name);
        if self.defined[index] {
            return Err(Error::at(
                line,
                &format!("function name '{name}' previously defined"),
            ));
        }
        self.defined[index] = true;
        self.expect("(")?;
        while !self.take(")") {
            let Token::Name(param) = self.next() else {
                self.at -= 1;
                return Err(self.unexpected());
            };
            self.locals.push(param);
            if !self.is(")") {
                self.expect(",")?;
                self.newlines();
            }
        }
        self.newlines();
        self.in_function = true;
        let body = self.block()?;
        self.in_function = false;
        let function = &mut self.program.functions[index];
        function.params = self.locals.len();
        function.body = body;
        self.locals.clear();
        Ok(())
    }

    fn block(&mut self) -> Parsed<Vec<Stmt>> {
        self.expect("{")?;
        let mut all = vec![];
        loop {
            self.separators();
            if self.take("}") {
                return Ok(all);
            }
            all.push(self.statement()?);
        }
    }

    /// The end of a simple statement. A closing brace also ends it, but is not taken.
    fn end(&mut self) -> Parsed<()> {
        match self.peek() {
            Token::Newline | Token::Sign(";") => {
                self.next();
                Ok(())
            }
            Token::Sign("}") | Token::End => Ok(()),
            _ => Err(self.unexpected()),
        }
    }

    /// The one of an `if` or a loop, which can be on the next line, or be only `;`.
    fn body(&mut self) -> Parsed<Box<Stmt>> {
        self.newlines();
        if self.take(";") {
            return Ok(Box::new(Stmt::Block(vec![])));
        }
        Ok(Box::new(self.statement()?))
    }

    fn loop_body(&mut self) -> Parsed<Box<Stmt>> {
        self.loops += 1;
        let body = self.body();
        self.loops -= 1;
        body
    }

    fn statement(&mut self) -> Parsed<Stmt> {
        let line = self.line();
        let Token::Word(word) = *self.peek() else {
            if self.is("{") {
                return Ok(Stmt::Block(self.block()?));
            }
            let statement = Stmt::Expr(self.expr()?);
            self.end()?;
            return Ok(statement);
        };
        match word {
            Word::If => {
                self.next();
                let condition = self.condition()?;
                let then = self.body()?;
                // The `else` can be on another line.
                let before = self.at;
                self.separators();
                if self.take_word(Word::Else) {
                    let other = self.body()?;
                    return Ok(Stmt::If(condition, then, Some(other)));
                }
                self.at = before;
                return Ok(Stmt::If(condition, then, None));
            }
            Word::While => {
                self.next();
                let condition = self.condition()?;
                return Ok(Stmt::While(condition, self.loop_body()?));
            }
            Word::Do => {
                self.next();
                let body = self.loop_body()?;
                self.separators();
                if !self.take_word(Word::While) {
                    return Err(self.unexpected());
                }
                let condition = self.condition()?;
                self.end()?;
                return Ok(Stmt::Do(body, condition));
            }
            Word::For => return self.for_loop(),
            Word::Switch => return self.switch(),
            _ => {}
        }
        let statement = match word {
            Word::Break | Word::Continue if self.loops == 0 => {
                let name = if word == Word::Break {
                    "break"
                } else {
                    "continue"
                };
                let text = format!("'{name}' is not allowed outside a loop");
                return Err(Error::at(line, &text));
            }
            Word::Return if !self.in_function => {
                return Err(Error::at(line, "'return' used outside function context"));
            }
            Word::Getline => Stmt::Expr(self.expr()?),
            Word::Break => self.simple(Stmt::Break),
            Word::Continue => self.simple(Stmt::Continue),
            Word::Next => self.simple(Stmt::Next),
            Word::NextFile => self.simple(Stmt::NextFile),
            Word::Exit => {
                self.next();
                Stmt::Exit(self.optional()?)
            }
            Word::Return => {
                self.next();
                Stmt::Return(self.optional()?)
            }
            Word::Delete => {
                self.next();
                let parens = self.take("(");
                let Token::Name(name) = self.next() else {
                    self.at -= 1;
                    return Err(self.unexpected());
                };
                let array = self.var(&name);
                let index = if self.is("[") { self.index()? } else { vec![] };
                if parens {
                    self.expect(")")?;
                }
                Stmt::Delete(array, index)
            }
            Word::Print | Word::Printf => self.print(word)?,
            _ => return Err(self.unexpected()),
        };
        self.end()?;
        Ok(statement)
    }

    fn simple(&mut self, statement: Stmt) -> Stmt {
        self.next();
        statement
    }

    fn optional(&mut self) -> Parsed<Option<Expr>> {
        if matches!(self.peek(), Token::Newline | Token::End) || self.is(";") || self.is("}") {
            return Ok(None);
        }
        self.expr().map(Some)
    }

    fn condition(&mut self) -> Parsed {
        self.expect("(")?;
        let condition = self.free()?;
        self.expect(")")?;
        Ok(condition)
    }

    fn for_loop(&mut self) -> Parsed<Stmt> {
        self.next();
        self.expect("(")?;
        // `for (name in array)`, and nothing more.
        if let [
            (Token::Name(name), _),
            (Token::Word(Word::In), _),
            (Token::Name(array), _),
            (Token::Sign(")"), _),
            ..,
        ] = &self.tokens[self.at..]
        {
            let (name, array) = (name.clone(), array.clone());
            self.at += 4;
            let (var, array) = (self.var(&name), self.var(&array));
            return Ok(Stmt::ForIn(var, array, self.loop_body()?));
        }
        let first = self.for_part(";")?;
        self.expect(";")?;
        self.newlines();
        let condition = if self.is(";") {
            None
        } else {
            Some(self.free()?)
        };
        self.expect(";")?;
        self.newlines();
        let step = self.for_part(")")?;
        self.expect(")")?;
        Ok(Stmt::For(first, condition, step, self.loop_body()?))
    }

    fn for_part(&mut self, end: &str) -> Parsed<Option<Box<Stmt>>> {
        if self.is(end) {
            return Ok(None);
        }
        if let Token::Word(word @ (Word::Print | Word::Printf)) = *self.peek() {
            return Ok(Some(Box::new(self.print(word)?)));
        }
        Ok(Some(Box::new(Stmt::Expr(self.free()?))))
    }

    fn switch(&mut self) -> Parsed<Stmt> {
        self.next();
        let value = self.condition()?;
        self.newlines();
        self.expect("{")?;
        let (mut cases, mut body) = (vec![], vec![]);
        self.loops += 1;
        loop {
            self.separators();
            if self.take("}") {
                break;
            }
            if self.take_word(Word::Case) {
                cases.push((Some(self.primary()?), body.len()));
                self.expect(":")?;
            } else if self.take_word(Word::Default) {
                cases.push((None, body.len()));
                self.expect(":")?;
            } else if cases.is_empty() {
                return Err(self.unexpected());
            } else {
                body.push(self.statement()?);
            }
        }
        self.loops -= 1;
        Ok(Stmt::Switch(value, cases, body))
    }

    fn print(&mut self, word: Word) -> Parsed<Stmt> {
        self.next();
        let mut args = vec![];
        let start = self.at;
        if self.take("(") {
            // It is the list if nothing but the output follows it.
            if let Ok(list) = self.list(")") {
                let ends = [">", ">>", "|", ";", "}"].iter().any(|sign| self.is(sign));
                if ends || matches!(self.peek(), Token::Newline | Token::End) {
                    args = list;
                }
            }
            if args.is_empty() {
                self.at = start;
            }
        }
        let is_end = |parser: &Self| {
            [">", ">>", "|", ";", "}"]
                .iter()
                .any(|sign| parser.is(sign))
                || matches!(parser.peek(), Token::Newline | Token::End)
        };
        if args.is_empty() && !is_end(self) {
            let before = std::mem::replace(&mut self.no_greater, true);
            loop {
                args.push(self.expr()?);
                if !self.take(",") {
                    break;
                }
                self.newlines();
            }
            self.no_greater = before;
        }
        let kind = match self.peek() {
            Token::Sign(">") => Some(Kind::File),
            Token::Sign(">>") => Some(Kind::Append),
            Token::Sign("|") => Some(Kind::Command),
            _ => None,
        };
        let output = match kind {
            Some(kind) => {
                self.next();
                let before = std::mem::replace(&mut self.no_greater, true);
                let target = self.join()?;
                self.no_greater = before;
                Some((kind, target))
            }
            None => None,
        };
        if word == Word::Print {
            return Ok(Stmt::Print(args, output));
        }
        if args.is_empty() {
            return Err(Error::at(self.line(), "printf: no arguments"));
        }
        Ok(Stmt::Printf(args, output))
    }

    /// Inside parentheses or brackets, where nothing is forbidden.
    fn free(&mut self) -> Parsed {
        let greater = std::mem::replace(&mut self.no_greater, false);
        let no_in = std::mem::replace(&mut self.no_in, false);
        let expr = self.expr();
        (self.no_greater, self.no_in) = (greater, no_in);
        expr
    }

    /// Some separated by commas, until the closing sign, which it takes.
    fn list(&mut self, end: &str) -> Parsed<Vec<Expr>> {
        let mut all = vec![];
        self.newlines();
        while !self.take(end) {
            all.push(self.free()?);
            self.newlines();
            if !self.is(end) {
                self.expect(",")?;
                self.newlines();
            }
        }
        Ok(all)
    }

    fn index(&mut self) -> Parsed<Vec<Expr>> {
        self.expect("[")?;
        let index = self.list("]")?;
        if index.is_empty() {
            return Err(self.unexpected());
        }
        if self.is("[") {
            return Err(Error::at(
                self.line(),
                "arrays inside arrays are not supported",
            ));
        }
        Ok(index)
    }

    fn expr(&mut self) -> Parsed {
        let condition = self.or()?;
        if !self.take("?") {
            return Ok(condition);
        }
        self.newlines();
        let yes = self.expr()?;
        self.newlines();
        self.expect(":")?;
        self.newlines();
        let no = self.expr()?;
        Ok(Expr::Choose(condition.into(), yes.into(), no.into()))
    }

    fn or(&mut self) -> Parsed {
        let mut left = self.and()?;
        while self.take("||") {
            self.newlines();
            left = Expr::Or(left.into(), self.and()?.into());
        }
        Ok(left)
    }

    fn and(&mut self) -> Parsed {
        let mut left = self.membership()?;
        while self.take("&&") {
            self.newlines();
            left = Expr::And(left.into(), self.membership()?.into());
        }
        Ok(left)
    }

    fn membership(&mut self) -> Parsed {
        let mut left = self.matching()?;
        while !self.no_in && self.take_word(Word::In) {
            left = Expr::In(vec![left], self.array()?);
        }
        Ok(left)
    }

    fn array(&mut self) -> Parsed<Var> {
        match self.next() {
            Token::Name(name) => Ok(self.var(&name)),
            _ => {
                self.at -= 1;
                Err(self.unexpected())
            }
        }
    }

    fn matching(&mut self) -> Parsed {
        let mut left = self.comparison()?;
        loop {
            let is_match = if self.take("~") {
                true
            } else if self.take("!~") {
                false
            } else {
                return Ok(left);
            };
            left = Expr::Match(is_match, left.into(), self.comparison()?.into());
        }
    }

    fn comparison(&mut self) -> Parsed {
        let left = self.piped()?;
        let compare = match self.peek() {
            Token::Sign("<") => Compare::Less,
            Token::Sign("<=") => Compare::LessEqual,
            Token::Sign("==") => Compare::Equal,
            Token::Sign("!=") => Compare::Different,
            Token::Sign(">") if !self.no_greater => Compare::Greater,
            Token::Sign(">=") => Compare::GreaterEqual,
            _ => return Ok(left),
        };
        self.next();
        Ok(Expr::Compare(compare, left.into(), self.piped()?.into()))
    }

    /// `"command" | getline`.
    fn piped(&mut self) -> Parsed {
        let mut left = self.join()?;
        while self.is("|") && self.tokens[self.at + 1].0 == Token::Word(Word::Getline) {
            self.at += 2;
            let place = self.getline_place()?;
            // What follows is done with its result.
            let result = Expr::Getline(place, Source::Command(left.into()));
            left = self.product_with(result)?;
            left = self.sum_with(left)?;
            left = self.join_with(left)?;
        }
        Ok(left)
    }

    fn getline_place(&mut self) -> Parsed<Option<Place>> {
        if !matches!(self.peek(), Token::Name(_)) && !self.is("$") {
            return Ok(None);
        }
        self.place().map(Some)
    }

    fn join(&mut self) -> Parsed {
        let left = self.sum()?;
        self.join_with(left)
    }

    fn join_with(&mut self, mut left: Expr) -> Parsed {
        loop {
            let starts = match self.peek() {
                Token::Number(_) | Token::Text(_) | Token::Regex(_) => true,
                Token::Name(_) | Token::Call(_) | Token::Builtin(_) => true,
                Token::Sign(sign) => matches!(*sign, "$" | "(" | "-" | "+" | "++" | "--" | "!"),
                _ => false,
            };
            if !starts {
                return Ok(left);
            }
            left = Expr::Join(left.into(), self.sum()?.into());
        }
    }

    fn sum(&mut self) -> Parsed {
        let left = self.product()?;
        self.sum_with(left)
    }

    fn sum_with(&mut self, mut left: Expr) -> Parsed {
        loop {
            let op = match self.peek() {
                Token::Sign("+") => Op::Add,
                Token::Sign("-") => Op::Subtract,
                _ => return Ok(left),
            };
            self.next();
            left = Expr::Arithmetic(op, left.into(), self.product()?.into());
        }
    }

    fn product(&mut self) -> Parsed {
        let left = self.unary()?;
        self.product_with(left)
    }

    fn product_with(&mut self, mut left: Expr) -> Parsed {
        loop {
            let op = match self.peek() {
                Token::Sign("*") => Op::Multiply,
                Token::Sign("/") => Op::Divide,
                Token::Sign("%") => Op::Remainder,
                _ => return Ok(left),
            };
            self.next();
            left = Expr::Arithmetic(op, left.into(), self.unary()?.into());
        }
    }

    fn unary(&mut self) -> Parsed {
        if self.take("!") {
            return Ok(Expr::Not(self.unary()?.into()));
        }
        if self.take("-") {
            return Ok(Expr::Negative(self.unary()?.into()));
        }
        if self.take("+") {
            return Ok(Expr::Positive(self.unary()?.into()));
        }
        self.power()
    }

    fn power(&mut self) -> Parsed {
        let base = self.postfix()?;
        if !self.take("^") {
            return Ok(base);
        }
        // It groups to the right, and can be negative.
        let exponent = if self.is("-") || self.is("+") || self.is("!") {
            self.unary()?
        } else {
            self.power()?
        };
        Ok(Expr::Arithmetic(Op::Power, base.into(), exponent.into()))
    }

    fn postfix(&mut self) -> Parsed {
        for (sign, step) in [("++", 1.0), ("--", -1.0)] {
            if self.take(sign) {
                return Ok(Expr::Step(self.place()?, step, false));
            }
        }
        if !matches!(self.peek(), Token::Name(_)) && !self.is("$") {
            return self.primary();
        }
        let place = self.place()?;
        for (sign, step) in [("++", 1.0), ("--", -1.0)] {
            if self.take(sign) {
                return Ok(Expr::Step(place, step, true));
            }
        }
        let op = match self.peek() {
            Token::Sign("=") => None,
            Token::Sign("+=") => Some(Op::Add),
            Token::Sign("-=") => Some(Op::Subtract),
            Token::Sign("*=") => Some(Op::Multiply),
            Token::Sign("/=") => Some(Op::Divide),
            Token::Sign("%=") => Some(Op::Remainder),
            Token::Sign("^=") => Some(Op::Power),
            _ => return Ok(Expr::Get(place)),
        };
        self.next();
        self.newlines();
        let value = self.expr()?.into();
        Ok(match op {
            None => Expr::Assign(place, value),
            Some(op) => Expr::Update(place, op, value),
        })
    }

    /// Something that can be assigned.
    fn place(&mut self) -> Parsed<Place> {
        if self.take("$") {
            for (sign, step) in [("++", 1.0), ("--", -1.0)] {
                if self.take(sign) {
                    let index = Expr::Step(self.place()?, step, false);
                    return Ok(Place::Field(index.into()));
                }
            }
            let index = if self.take("-") {
                Expr::Negative(self.primary()?.into())
            } else if matches!(self.peek(), Token::Name(_)) || self.is("$") {
                Expr::Get(self.place()?)
            } else {
                self.primary()?
            };
            return Ok(Place::Field(index.into()));
        }
        let Token::Name(name) = self.next() else {
            self.at -= 1;
            return Err(self.unexpected());
        };
        let var = self.var(&name);
        if self.is("[") {
            return Ok(Place::Item(var, self.index()?));
        }
        Ok(Place::Var(var))
    }

    fn primary(&mut self) -> Parsed {
        let line = self.line();
        Ok(match self.next() {
            Token::Number(number) => Expr::Constant(Value::Number(number)),
            Token::Text(text) => Expr::Constant(Value::text(&text)),
            Token::Regex(regex) => Expr::Regex(regex.as_str().into()),
            Token::Sign("(") => {
                let mut list = self.list(")")?;
                if list.len() > 1 {
                    if !self.take_word(Word::In) {
                        return Err(self.unexpected());
                    }
                    return Ok(Expr::In(list, self.array()?));
                }
                match list.pop() {
                    // On its own in parentheses it is no longer something to assign to.
                    Some(expr) => expr,
                    None => return Err(self.unexpected()),
                }
            }
            Token::Sign("-") => Expr::Negative(self.primary()?.into()),
            Token::Sign("+") => Expr::Positive(self.primary()?.into()),
            Token::Name(_) | Token::Sign("$") => {
                self.at -= 1;
                Expr::Get(self.place()?)
            }
            Token::Call(name) => {
                let function = self.function(&name);
                self.next();
                Expr::Call(function, self.list(")")?)
            }
            Token::Builtin(Builtin::Length) if !self.is("(") => {
                Expr::Builtin(Builtin::Length, vec![])
            }
            Token::Builtin(builtin) => {
                self.expect("(")?;
                let args = self.list(")")?;
                let (least, most) = arguments(builtin);
                if args.len() < least || args.len() > most {
                    let name = format!("{builtin:?}").to_lowercase();
                    let text = format!(
                        "{} is invalid as number of arguments for {name}",
                        args.len()
                    );
                    return Err(Error::at(line, &text));
                }
                Expr::Builtin(builtin, args)
            }
            Token::Word(Word::Getline) => {
                let place = self.getline_place()?;
                let source = if self.take("<") {
                    Source::File(self.postfix_only()?.into())
                } else {
                    Source::Main
                };
                Expr::Getline(place, source)
            }
            _ => {
                self.at -= 1;
                return Err(self.unexpected());
            }
        })
    }

    /// The file of a `getline`, which ends before anything that would be joined to it.
    fn postfix_only(&mut self) -> Parsed {
        if matches!(self.peek(), Token::Name(_)) || self.is("$") {
            return Ok(Expr::Get(self.place()?));
        }
        self.primary()
    }
}

/// The fewest and the most.
fn arguments(builtin: Builtin) -> (usize, usize) {
    match builtin {
        Builtin::Rand | Builtin::Systime => (0, 0),
        Builtin::Length | Builtin::Srand | Builtin::Fflush => (0, 1),
        Builtin::Atan2 | Builtin::Index | Builtin::Lshift | Builtin::Rshift => (2, 2),
        Builtin::And | Builtin::Or | Builtin::Xor => (2, usize::MAX),
        Builtin::Sub | Builtin::Gsub | Builtin::Substr | Builtin::Match => (2, 3),
        Builtin::Gensub => (3, 4),
        Builtin::Split | Builtin::Patsplit => (2, 4),
        Builtin::Sprintf => (1, usize::MAX),
        Builtin::Close | Builtin::Mktime => (1, 2),
        Builtin::Strftime => (0, 3),
        Builtin::Asort | Builtin::Asorti => (1, 3),
        _ => (1, 1),
    }
}
