//! The words of an AWK program.

use super::Error;

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Number(f64),
    Text(String),
    Regex(String),
    Name(String),
    /// A name right before a parenthesis, which is a call.
    Call(String),
    Builtin(Builtin),
    Word(Word),
    Sign(&'static str),
    Newline,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Begin,
    End,
    Function,
    If,
    Else,
    While,
    For,
    Do,
    Break,
    Continue,
    Next,
    NextFile,
    Exit,
    Return,
    Delete,
    In,
    Getline,
    Print,
    Printf,
    Switch,
    Case,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    Atan2,
    Cos,
    Sin,
    Exp,
    Log,
    Sqrt,
    Int,
    Rand,
    Srand,
    Gsub,
    Sub,
    Gensub,
    Index,
    Length,
    Match,
    Split,
    Sprintf,
    Substr,
    Tolower,
    Toupper,
    Close,
    Fflush,
    System,
    Systime,
    Strftime,
    Mktime,
    Asort,
    Asorti,
    And,
    Or,
    Xor,
    Lshift,
    Rshift,
    Compl,
    Strtonum,
    Patsplit,
    Typeof,
    Isarray,
}

const WORDS: &[(&str, Word)] = &[
    ("BEGIN", Word::Begin),
    ("END", Word::End),
    ("function", Word::Function),
    ("func", Word::Function),
    ("if", Word::If),
    ("else", Word::Else),
    ("while", Word::While),
    ("for", Word::For),
    ("do", Word::Do),
    ("break", Word::Break),
    ("continue", Word::Continue),
    ("next", Word::Next),
    ("nextfile", Word::NextFile),
    ("exit", Word::Exit),
    ("return", Word::Return),
    ("delete", Word::Delete),
    ("in", Word::In),
    ("getline", Word::Getline),
    ("print", Word::Print),
    ("printf", Word::Printf),
    ("switch", Word::Switch),
    ("case", Word::Case),
    ("default", Word::Default),
];

const BUILTINS: &[(&str, Builtin)] = &[
    ("atan2", Builtin::Atan2),
    ("cos", Builtin::Cos),
    ("sin", Builtin::Sin),
    ("exp", Builtin::Exp),
    ("log", Builtin::Log),
    ("sqrt", Builtin::Sqrt),
    ("int", Builtin::Int),
    ("rand", Builtin::Rand),
    ("srand", Builtin::Srand),
    ("gsub", Builtin::Gsub),
    ("sub", Builtin::Sub),
    ("gensub", Builtin::Gensub),
    ("index", Builtin::Index),
    ("length", Builtin::Length),
    ("match", Builtin::Match),
    ("split", Builtin::Split),
    ("sprintf", Builtin::Sprintf),
    ("substr", Builtin::Substr),
    ("tolower", Builtin::Tolower),
    ("toupper", Builtin::Toupper),
    ("close", Builtin::Close),
    ("fflush", Builtin::Fflush),
    ("system", Builtin::System),
    ("systime", Builtin::Systime),
    ("strftime", Builtin::Strftime),
    ("mktime", Builtin::Mktime),
    ("asort", Builtin::Asort),
    ("asorti", Builtin::Asorti),
    ("and", Builtin::And),
    ("or", Builtin::Or),
    ("xor", Builtin::Xor),
    ("lshift", Builtin::Lshift),
    ("rshift", Builtin::Rshift),
    ("compl", Builtin::Compl),
    ("strtonum", Builtin::Strtonum),
    ("patsplit", Builtin::Patsplit),
    ("typeof", Builtin::Typeof),
    ("isarray", Builtin::Isarray),
];

/// The longest first, so that `**=` is not read as `*`.
const SIGNS: &[(&str, &str)] = &[
    ("**=", "^="),
    ("**", "^"),
    ("+=", "+="),
    ("-=", "-="),
    ("*=", "*="),
    ("/=", "/="),
    ("%=", "%="),
    ("^=", "^="),
    ("==", "=="),
    ("<=", "<="),
    (">=", ">="),
    ("!=", "!="),
    ("!~", "!~"),
    ("++", "++"),
    ("--", "--"),
    ("&&", "&&"),
    ("||", "||"),
    (">>", ">>"),
    ("{", "{"),
    ("}", "}"),
    ("(", "("),
    (")", ")"),
    ("[", "["),
    ("]", "]"),
    (";", ";"),
    (",", ","),
    ("+", "+"),
    ("-", "-"),
    ("*", "*"),
    ("/", "/"),
    ("%", "%"),
    ("^", "^"),
    ("!", "!"),
    (">", ">"),
    ("<", "<"),
    ("|", "|"),
    ("?", "?"),
    (":", ":"),
    ("~", "~"),
    ("$", "$"),
    ("=", "="),
];

/// A token and the line it is on.
pub type Placed = (Token, usize);

pub fn tokens(program: &str) -> Result<Vec<Placed>, Error> {
    let mut all: Vec<Placed> = vec![];
    let mut rest = program;
    let mut line = 1;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '\r']);
        let Some(first) = rest.chars().next() else {
            all.push((Token::Newline, line));
            all.push((Token::End, line));
            return Ok(all);
        };
        let token = if first == '\n' {
            rest = &rest[1..];
            all.push((Token::Newline, line));
            line += 1;
            continue;
        } else if first == '#' {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            continue;
        } else if let Some(next) = rest.strip_prefix('\\') {
            let next = next.strip_prefix('\r').unwrap_or(next);
            let error = || Error::at(line, "backslash not last character on line");
            rest = next.strip_prefix('\n').ok_or_else(error)?;
            line += 1;
            continue;
        } else if first == '"' {
            let (text, length) =
                quoted(&rest[1..], '"').ok_or_else(|| Error::at(line, "unterminated string"))?;
            line += text.matches('\n').count();
            rest = &rest[1 + length..];
            Token::Text(unescape(text))
        } else if first.is_ascii_digit()
            || first == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())
        {
            let (number, length) = number(rest);
            rest = &rest[length..];
            Token::Number(number)
        } else if first.is_ascii_alphabetic() || first == '_' {
            let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
            let length = rest.find(|c| !is_part(c)).unwrap_or(rest.len());
            let (name, after) = rest.split_at(length);
            rest = after;
            if let Some((_, word)) = WORDS.iter().find(|(known, _)| *known == name) {
                Token::Word(*word)
            } else if let Some((_, builtin)) = BUILTINS.iter().find(|(known, _)| *known == name) {
                Token::Builtin(*builtin)
            } else if after.starts_with('(') {
                Token::Call(name.into())
            } else {
                Token::Name(name.into())
            }
        } else if first == '/' && !all.last().is_some_and(|(last, _)| is_operand(last)) {
            let (text, length) =
                regex(&rest[1..]).ok_or_else(|| Error::at(line, "unterminated regexp"))?;
            line += text.matches('\n').count();
            rest = &rest[1 + length..];
            Token::Regex(text.replace("\\\r\n", "").replace("\\\n", ""))
        } else if let Some((sign, meaning)) = SIGNS.iter().find(|(sign, _)| rest.starts_with(sign))
        {
            rest = &rest[sign.len()..];
            Token::Sign(meaning)
        } else {
            return Err(Error::at(
                line,
                &format!("invalid char '{first}' in expression"),
            ));
        };
        all.push((token, line));
    }
}

/// Whether a `/` after it divides.
fn is_operand(token: &Token) -> bool {
    match token {
        Token::Number(_) | Token::Text(_) | Token::Regex(_) | Token::Name(_) => true,
        Token::Builtin(_) => true,
        Token::Sign(sign) => matches!(*sign, ")" | "]" | "$" | "++" | "--"),
        _ => false,
    }
}

/// What there is until the closing `end`, and how much it takes with it.
fn quoted(text: &str, end: char) -> Option<(&str, usize)> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == end => return Some((&text[..at], at + 1)),
            _ => {}
        }
    }
    None
}

/// Inside brackets, a `/` does not finish it.
fn regex(text: &str) -> Option<(&str, usize)> {
    let mut chars = text.char_indices().peekable();
    let mut bracket = false;
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                if chars.next().is_some_and(|(_, c)| c == '\r') {
                    chars.next_if(|(_, c)| *c == '\n');
                }
            }
            '\n' => return None,
            '[' if bracket => {
                // `[:alpha:]`, whose `]` does not close either.
                if text[at + 1..].starts_with([':', '.', '=']) {
                    let close = format!("{}]", &text[at + 1..at + 2]);
                    let end = text[at + 2..].find(&close).map(|end| at + 2 + end + 1);
                    while end.is_some_and(|end| chars.peek().is_some_and(|(next, _)| *next <= end))
                    {
                        chars.next();
                    }
                }
            }
            '[' => {
                bracket = true;
                chars.next_if(|(_, c)| *c == '^');
                chars.next_if(|(_, c)| *c == ']');
            }
            ']' => bracket = false,
            '/' if !bracket => return Some((&text[..at], at + 1)),
            _ => {}
        }
    }
    None
}

fn number(text: &str) -> (f64, usize) {
    if let Some(digits) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        let length = digits
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(digits.len());
        if length > 0 {
            let value = digits[..length].chars().filter_map(|c| c.to_digit(16));
            return (
                value.fold(0.0, |all, digit| all * 16.0 + f64::from(digit)),
                2 + length,
            );
        }
    }
    let length = super::value::number_length(text);
    // With a zero at the start it is octal, if it can be.
    let is_octal = |digit: u8| (b'0'..=b'7').contains(&digit);
    if length > 1 && text.starts_with('0') && text[..length].bytes().all(is_octal) {
        let digits = text[..length].bytes().map(|digit| f64::from(digit - b'0'));
        return (digits.fold(0.0, |all, digit| all * 8.0 + digit), length);
    }
    (text[..length].parse().unwrap_or(0.0), length)
}

/// What the escapes of a string mean. The ones that are not known keep their backslash, for the
/// regular expressions.
pub fn unescape(text: &str) -> String {
    let mut all = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            all.push(c);
            continue;
        }
        let Some(c) = chars.next() else {
            all.push('\\');
            break;
        };
        match c {
            'n' => all.push('\n'),
            't' => all.push('\t'),
            'r' => all.push('\r'),
            'a' => all.push('\x07'),
            'b' => all.push('\x08'),
            'f' => all.push('\x0C'),
            'v' => all.push('\x0B'),
            '\\' => all.push('\\'),
            '"' => all.push('"'),
            '/' => all.push('/'),
            '\n' => {}
            '0'..='7' => {
                let mut value = c.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    let Some(digit) = chars.peek().and_then(|c| c.to_digit(8)) else {
                        break;
                    };
                    value = value * 8 + digit;
                    chars.next();
                }
                all.push(super::value::byte(value as u8));
            }
            'x' => {
                let mut value = None;
                while let Some(digit) = chars.peek().and_then(|c| c.to_digit(16)) {
                    value = Some(value.unwrap_or(0u32) * 16 + digit);
                    chars.next();
                    if value.is_some_and(|value| value > 0xF) {
                        break;
                    }
                }
                match value {
                    Some(value) => all.push(super::value::byte(value as u8)),
                    None => all.push_str("\\x"),
                }
            }
            _ => {
                all.push('\\');
                all.push(c);
            }
        }
    }
    all
}
