//! The HLSL preprocessor: directives, macros and `#include`.
//!
//! It comes from `d3dcompiler/preprocess.rs` of WIE, changed: comments and lines that go on with `\`
//! are resolved first, a macro call may take several lines, arguments are expanded before replacing
//! them, and `##` joins.
//!
//! It gives text, which is what `D3DPreprocess` has to return. The lines keep their number: where
//! they stop matching, there is a `#line`.

use super::{At, Problem};
use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// How deep files and macros can go inside one another.
const MAX_DEPTH: usize = 64;
const MAX_OUTPUT: usize = 64 * 1024 * 1024;

/// Whoever finds the files of the `#include`.
pub trait Include {
    /// The text and the name to show, or why not. `is_system` is for `<name>`.
    fn open(&mut self, name: &str, is_system: bool) -> Result<(String, String), String>;
    /// The last one opened is no longer being read.
    fn close(&mut self);
}

#[derive(Clone)]
struct Macro {
    /// Those that take parameters.
    parameters: Option<Vec<String>>,
    body: String,
}

/// An open `#if`.
#[derive(Clone, Copy)]
struct Conditional {
    outer: bool,
    active: bool,
    taken: bool,
    seen_else: bool,
}

struct Preprocessor<'a> {
    macros: BTreeMap<String, Macro>,
    include: &'a mut dyn Include,
    /// Those being expanded, which do not expand again inside themselves.
    expanding: BTreeSet<String>,
    conditionals: Vec<Conditional>,
    file: String,
    line: u32,
    output: String,
    depth: usize,
    /// Files with `#pragma once`.
    once: BTreeSet<String>,
}

/// A name as `#line` has it.
fn escaped(name: &str) -> String {
    name.replace('\\', "\\\\")
}

/// The other way round.
pub fn name_in(text: &str) -> String {
    text.trim().trim_matches('"').replace("\\\\", "\\")
}

type Result<T = (), E = String> = core::result::Result<T, E>;

/// Gives the text ready to be read, or the message of the error.
pub fn preprocess(
    source: &str,
    file: &str,
    macros: &[(String, String)],
    include: &mut dyn Include,
) -> Result<String> {
    let given = macros.iter().map(|(name, body)| {
        // They can also have parameters, written in the name.
        let (name, parameters) = match name.split_once('(') {
            Some((name, rest)) => (name, Some(parameters(rest.trim_end_matches(')')))),
            None => (&name[..], None),
        };
        let body = body.clone();
        (name.trim().to_string(), Macro { parameters, body })
    });
    let mut preprocessor = Preprocessor {
        macros: given.collect(),
        include,
        expanding: BTreeSet::new(),
        conditionals: Vec::new(),
        file: file.to_string(),
        line: 1,
        output: String::new(),
        depth: 0,
        once: BTreeSet::new(),
    };
    preprocessor.run(source, file)?;
    Ok(preprocessor.output)
}

fn parameters(text: &str) -> Vec<String> {
    let names = text.split(',').map(str::trim);
    names
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// Without comments, and with the lines that go on already joined. Those that are missing are left
/// empty afterwards, so that the count does not change.
fn clean(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut characters = source.chars().peekable();
    let mut owed = 0;
    let mut in_text = false;
    while let Some(character) = characters.next() {
        match (character, characters.peek()) {
            ('\r', Some('\n')) => {}
            ('\\', Some('\n')) => {
                characters.next();
                owed += 1;
            }
            ('\\', Some('\r')) => {
                characters.next();
                characters.next_if_eq(&'\n');
                owed += 1;
            }
            ('\n' | '\r', _) => {
                in_text = false;
                out.extend(core::iter::repeat_n('\n', owed + 1));
                owed = 0;
            }
            ('"', _) => {
                in_text = !in_text;
                out.push('"');
            }
            ('/', Some('/')) if !in_text => {
                while characters.next_if(|next| *next != '\n').is_some() {}
            }
            ('/', Some('*')) if !in_text => {
                characters.next();
                let mut last = ' ';
                for next in characters.by_ref() {
                    if last == '*' && next == '/' {
                        break;
                    }
                    if next == '\n' {
                        owed += 1;
                    }
                    last = next;
                }
                out.push(' ');
            }
            _ => out.push(character),
        }
    }
    out
}

impl Preprocessor<'_> {
    fn run(&mut self, source: &str, file: &str) -> Result {
        if self.depth >= MAX_DEPTH {
            return Err(self.error("X1507", "too many nested #includes"));
        }
        self.depth += 1;
        let outer_file = core::mem::replace(&mut self.file, file.to_string());
        let outer_line = core::mem::replace(&mut self.line, 1);
        let open = self.conditionals.len();
        self.output
            .push_str(&format!("#line 1 \"{}\"\n", escaped(file)));
        let source = clean(source);
        let mut lines = source.split('\n');
        while let Some(line) = lines.next() {
            let mut whole = line.to_owned();
            let mut taken = 1;
            let is_directive = line.trim_start().starts_with('#');
            // A macro call that goes on below.
            while !is_directive
                && self.emitting()
                && self.is_call_open(&whole)
                && let Some(next) = lines.next()
            {
                whole.push(' ');
                whole.push_str(next);
                taken += 1;
            }
            self.line(&whole)?;
            self.output.extend(core::iter::repeat_n('\n', taken - 1));
            self.line += taken as u32;
        }
        if self.conditionals.len() > open {
            return Err(self.error("X1506", "unexpected end of file, missing #endif"));
        }
        self.depth -= 1;
        self.file = outer_file;
        self.line = outer_line;
        if self.depth > 0 {
            let next = format!("#line {} \"{}\"\n", self.line, escaped(&self.file));
            self.output.push_str(&next);
        }
        Ok(())
    }

    fn emitting(&self) -> bool {
        self.conditionals
            .last()
            .is_none_or(|one| one.outer && one.active)
    }

    /// Does a call to a macro with parameters start that does not end?
    fn is_call_open(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let Some(end) = word_end(bytes, at) else {
                at += 1;
                continue;
            };
            let takes = self.macros.get(&text[at..end]);
            at = end;
            if takes.is_none_or(|one| one.parameters.is_none()) {
                continue;
            }
            let open = skip_spaces(bytes, end);
            if bytes.get(open) == Some(&b'(') && split_arguments(text, open).is_none() {
                return true;
            }
        }
        false
    }

    /// A line: a directive, or text to expand.
    fn line(&mut self, line: &str) -> Result {
        if let Some(directive) = line.trim_start().strip_prefix('#') {
            let before = self.output.len();
            self.directive(directive.trim_start())?;
            // Those that say nothing leave their line empty.
            if self.output.len() == before {
                self.output.push('\n');
            }
            return Ok(());
        }
        if self.emitting() {
            let expanded = self.expand(line, 0)?;
            self.output.push_str(&expanded);
        }
        self.output.push('\n');
        if self.output.len() > MAX_OUTPUT {
            return Err(self.error("X1000", "the text is too long"));
        }
        Ok(())
    }

    fn directive(&mut self, directive: &str) -> Result {
        let (name, rest) = split_word(directive);
        let is_emitting = self.emitting();
        match name {
            "if" => {
                let value = is_emitting && self.condition(rest)?;
                self.open_conditional(value);
            }
            "ifdef" => {
                let value = self.macros.contains_key(split_word(rest).0);
                self.open_conditional(value);
            }
            "ifndef" => {
                let value = !self.macros.contains_key(split_word(rest).0);
                self.open_conditional(value);
            }
            "elif" | "else" => {
                let Some(one) = self.conditionals.last().copied() else {
                    return Err(self.error("X1505", format!("unexpected #{name}")));
                };
                if one.seen_else {
                    return Err(self.error("X1505", format!("#{name} after #else")));
                }
                let is_open = one.outer && !one.taken;
                let active = is_open && (name == "else" || self.condition(rest)?);
                if let Some(one) = self.conditionals.last_mut() {
                    one.active = active;
                    one.taken |= active;
                    one.seen_else = name == "else";
                }
            }
            "endif" => {
                if self.conditionals.pop().is_none() {
                    return Err(self.error("X1505", "unexpected #endif"));
                }
            }
            _ if !is_emitting => {}
            "define" => self.define(rest)?,
            "undef" => {
                self.macros.remove(split_word(rest).0);
            }
            "include" => self.include(rest)?,
            "line" => {
                let rest = self.expand(rest, 0)?;
                let (line, file) = split_word(rest.trim());
                let Ok(line) = line.parse::<u32>() else {
                    return Err(self.error("X1504", "invalid #line"));
                };
                if !file.trim().is_empty() {
                    self.file = name_in(file);
                }
                let text = format!("#line {line} \"{}\"\n", escaped(&self.file));
                self.output.push_str(&text);
                self.line = line.wrapping_sub(1);
            }
            "error" => return Err(self.error("X1500", rest.trim())),
            "pragma" => match split_word(rest) {
                ("once", _) => {
                    self.once.insert(self.file.clone());
                }
                // This one changes what comes after: it is left for the parser.
                ("pack_matrix", how) => {
                    self.output.push_str(&format!("#pragma pack_matrix{how}\n"));
                }
                _ => {}
            },
            "" | "warning" => {}
            _ => {
                let message = format!("invalid preprocessor command '{name}'");
                return Err(self.error("X3000", message));
            }
        }
        Ok(())
    }

    fn open_conditional(&mut self, value: bool) {
        self.conditionals.push(Conditional {
            outer: self.emitting(),
            active: value,
            taken: value,
            seen_else: false,
        });
    }

    fn define(&mut self, rest: &str) -> Result {
        let (name, after) = split_word(rest);
        if name.is_empty() {
            return Err(self.error("X1503", "#define without a name"));
        }
        // The parenthesis goes right after the name.
        let (taken, body) = match after.strip_prefix('(') {
            Some(list) => {
                let Some((list, body)) = list.split_once(')') else {
                    return Err(self.error("X1503", "unterminated list of macro parameters"));
                };
                (Some(parameters(list)), body)
            }
            None => (None, after),
        };
        let entry = Macro {
            parameters: taken,
            body: body.trim().to_string(),
        };
        self.macros.insert(name.to_string(), entry);
        Ok(())
    }

    fn include(&mut self, rest: &str) -> Result {
        let expanded;
        let mut wanted = rest.trim();
        if !wanted.starts_with(['"', '<']) {
            expanded = self.expand(wanted, 0)?;
            wanted = expanded.trim();
        }
        let is_system = wanted.starts_with('<');
        let name = wanted.strip_prefix(['"', '<']).unwrap_or("");
        let name = name.split(['"', '>']).next().unwrap_or("").to_string();
        if name.is_empty() {
            return Err(self.error("X1502", "#include without a file name"));
        }
        let opened = self.include.open(&name, is_system);
        let (text, shown) = opened.map_err(|message| self.error("X1507", message))?;
        let result = match self.once.contains(&shown) {
            true => Ok(()),
            false => {
                // The text goes on after this line.
                self.line += 1;
                let result = self.run(&text, &shown);
                self.line -= 1;
                result
            }
        };
        self.include.close();
        result
    }

    /// Replaces each macro with its text.
    fn expand(&mut self, text: &str, depth: usize) -> Result<String> {
        if depth > MAX_DEPTH {
            return Err(self.error("X1509", "macros too nested"));
        }
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at].is_ascii_digit() {
                // The letters of `1e5f` and `0xFF` are not names.
                let end = number_end(bytes, at);
                out.push_str(&text[at..end]);
                at = end;
                continue;
            }
            if bytes[at] == b'"' {
                let end = text[at + 1..]
                    .find('"')
                    .map_or(bytes.len(), |end| at + end + 2);
                out.push_str(&text[at..end]);
                at = end;
                continue;
            }
            let Some(end) = word_end(bytes, at) else {
                let character = text[at..].chars().next().unwrap_or(' ');
                out.push(character);
                at += character.len_utf8();
                continue;
            };
            let word = &text[at..end];
            at = end;
            match word {
                "__LINE__" => {
                    out.push_str(&self.line.to_string());
                    continue;
                }
                "__FILE__" => {
                    out.push_str(&format!("\"{}\"", self.file));
                    continue;
                }
                _ => {}
            }
            let found = self.macros.get(word).cloned();
            let Some(entry) = found.filter(|_| !self.expanding.contains(word)) else {
                out.push_str(word);
                continue;
            };
            let body = match &entry.parameters {
                None => entry.body,
                Some(names) => {
                    let open = skip_spaces(bytes, at);
                    if bytes.get(open) != Some(&b'(') {
                        out.push_str(word);
                        continue;
                    }
                    let Some((arguments, next)) = split_arguments(text, open) else {
                        let message = format!("unterminated call to macro '{word}'");
                        return Err(self.error("X1508", message));
                    };
                    at = next;
                    self.substitute(&entry.body, names, &arguments, depth)?
                }
            };
            self.expanding.insert(word.to_string());
            let expanded = self.expand(&body, depth + 1);
            self.expanding.remove(word);
            // Two numbers or names never end up joined by accident.
            out.push(' ');
            out.push_str(&expanded?);
            out.push(' ');
        }
        Ok(out)
    }

    /// The body of a macro with its arguments in place.
    fn substitute(
        &mut self,
        body: &str,
        names: &[String],
        arguments: &[String],
        depth: usize,
    ) -> Result<String> {
        let bytes = body.as_bytes();
        let mut out = String::with_capacity(body.len());
        let mut at = 0;
        while at < bytes.len() {
            if body[at..].starts_with("##") {
                out.truncate(out.trim_end().len());
                at = skip_spaces(bytes, at + 2);
                continue;
            }
            let Some(end) = word_end(bytes, at) else {
                let character = body[at..].chars().next().unwrap_or(' ');
                out.push(character);
                at += character.len_utf8();
                continue;
            };
            let word = &body[at..end];
            match names.iter().position(|name| name == word) {
                Some(index) => {
                    let argument = arguments.get(index).map_or("", |one| one);
                    let is_joined = body[..at].trim_end().ends_with("##")
                        || body[end..].trim_start().starts_with("##");
                    match is_joined {
                        true => out.push_str(argument),
                        false => out.push_str(&self.expand(argument, depth + 1)?),
                    }
                }
                None => out.push_str(word),
            }
            at = end;
        }
        Ok(out)
    }

    fn condition(&mut self, expression: &str) -> Result<bool> {
        // The `defined` ones go first: expanding their name would change the answer.
        let bytes = expression.as_bytes();
        let mut resolved = String::new();
        let mut at = 0;
        while at < bytes.len() {
            let Some(end) = word_end(bytes, at) else {
                resolved.push(bytes[at] as char);
                at += 1;
                continue;
            };
            if &expression[at..end] != "defined" {
                resolved.push_str(&expression[at..end]);
                at = end;
                continue;
            }
            let mut start = skip_spaces(bytes, end);
            let has_parenthesis = bytes.get(start) == Some(&b'(');
            if has_parenthesis {
                start = skip_spaces(bytes, start + 1);
            }
            let stop = word_end(bytes, start).unwrap_or(start);
            let is_defined = self.macros.contains_key(&expression[start..stop]);
            resolved.push(if is_defined { '1' } else { '0' });
            at = stop;
            if has_parenthesis {
                at = skip_spaces(bytes, at) + 1;
            }
        }
        let expanded = self.expand(&resolved, 0)?;
        let tokens = condition_tokens(&expanded);
        let mut parser = Condition { tokens, at: 0 };
        match parser.binary(0) {
            Some(value) if parser.at == parser.tokens.len() => Ok(value != 0),
            _ => Err(self.error("X1501", "invalid #if expression")),
        }
    }

    fn error(&self, code: &'static str, message: impl Into<String>) -> String {
        let at = At {
            file: 0,
            line: self.line,
            column: 1,
        };
        Problem::new(at, code, message).text(core::slice::from_ref(&self.file))
    }
}

/// The end of the name that starts there, if there is one.
fn word_end(bytes: &[u8], at: usize) -> Option<usize> {
    let is_start = |byte: &u8| byte.is_ascii_alphabetic() || *byte == b'_';
    bytes.get(at).filter(|byte| is_start(byte))?;
    let rest = bytes[at..].iter();
    Some(
        at + rest
            .take_while(|byte| is_start(byte) || byte.is_ascii_digit())
            .count(),
    )
}

fn number_end(bytes: &[u8], at: usize) -> usize {
    let is_part = |byte: &&u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_');
    at + bytes[at..].iter().take_while(is_part).count()
}

fn skip_spaces(bytes: &[u8], at: usize) -> usize {
    let rest = bytes.get(at..).unwrap_or(&[]).iter();
    at + rest.take_while(|byte| matches!(byte, b' ' | b'\t')).count()
}

/// The first word, and the rest as it comes.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_at(word_end(text.as_bytes(), 0).unwrap_or(0))
}

/// The arguments of the call whose parenthesis is at `open`, and where it ends.
fn split_arguments(text: &str, open: usize) -> Option<(Vec<String>, usize)> {
    let (mut depth, mut start) = (0, open + 1);
    let mut arguments = Vec::new();
    for (at, byte) in text.bytes().enumerate().skip(start) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' if depth == 0 => {
                arguments.push(text[start..at].trim().to_string());
                return Some((arguments, at + 1));
            }
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                arguments.push(text[start..at].trim().to_string());
                start = at + 1;
            }
            _ => {}
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Token {
    Number(i64),
    Sign(&'static str),
}

/// From the loosest to the tightest.
const LEVELS: [&[&str]; 10] = [
    &["||"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];

fn condition_tokens(text: &str) -> Vec<Token> {
    const SIGNS: [&str; 22] = [
        "||", "&&", "==", "!=", "<=", ">=", "<<", ">>", "(", ")", "!", "<", ">", "+", "-", "*",
        "/", "%", "&", "|", "^", "~",
    ];
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_digit() {
            let end = number_end(bytes, at);
            let digits = text[at..end].trim_end_matches(['u', 'U', 'l', 'L']);
            let hexadecimal = digits.strip_prefix("0x").or(digits.strip_prefix("0X"));
            let value = match hexadecimal {
                Some(digits) => i64::from_str_radix(digits, 16),
                None => digits.split('.').next().unwrap_or("").parse(),
            };
            tokens.push(Token::Number(value.unwrap_or(0)));
            at = end;
        } else if let Some(end) = word_end(bytes, at) {
            // Those that are not macros count as zero.
            tokens.push(Token::Number((&text[at..end] == "true") as i64));
            at = end;
        } else if let Some(sign) = SIGNS.iter().find(|sign| text[at..].starts_with(**sign)) {
            tokens.push(Token::Sign(sign));
            at += sign.len();
        } else {
            at += text[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    tokens
}

struct Condition {
    tokens: Vec<Token>,
    at: usize,
}

impl Condition {
    fn eat(&mut self, sign: &str) -> bool {
        let is_it = matches!(self.tokens.get(self.at), Some(Token::Sign(found)) if *found == sign);
        self.at += is_it as usize;
        is_it
    }

    fn binary(&mut self, level: usize) -> Option<i64> {
        let Some(signs) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some(sign) = signs.iter().find(|sign| self.eat(sign)) {
            let right = self.binary(level + 1)?;
            left = match *sign {
                "||" => (left != 0 || right != 0) as i64,
                "&&" => (left != 0 && right != 0) as i64,
                "|" => left | right,
                "^" => left ^ right,
                "&" => left & right,
                "==" => (left == right) as i64,
                "!=" => (left != right) as i64,
                "<=" => (left <= right) as i64,
                ">=" => (left >= right) as i64,
                "<" => (left < right) as i64,
                ">" => (left > right) as i64,
                "<<" => left.wrapping_shl(right as u32),
                ">>" => left.wrapping_shr(right as u32),
                "+" => left.wrapping_add(right),
                "-" => left.wrapping_sub(right),
                "*" => left.wrapping_mul(right),
                "/" => left.checked_div(right)?,
                _ => left.checked_rem(right)?,
            };
        }
        Some(left)
    }

    fn unary(&mut self) -> Option<i64> {
        if self.eat("!") {
            return Some((self.unary()? == 0) as i64);
        }
        if self.eat("-") {
            return Some(self.unary()?.wrapping_neg());
        }
        if self.eat("~") {
            return Some(!self.unary()?);
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("(") {
            let value = self.binary(0)?;
            return self.eat(")").then_some(value);
        }
        let Some(&Token::Number(value)) = self.tokens.get(self.at) else {
            return None;
        };
        self.at += 1;
        Some(value)
    }
}
