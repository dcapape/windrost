//! Las condiciones de los paquetes (`NOT Installed AND VersionNT >= 601`) y los textos con
//! propiedades dentro (`[INSTALLFOLDER]app.exe`), como los describe Microsoft en «Conditional
//! Statement Syntax» y en «Formatted».

/// De dónde salen los valores.
pub trait Scope {
    /// Una propiedad, o `None` si no está o está vacía.
    fn property(&self, name: &str) -> Option<String>;
    /// La ruta de un archivo del paquete, o la de la carpeta de un componente.
    fn file(&self, key: &str) -> Option<String>;
    fn component(&self, key: &str) -> Option<String>;
    /// Lo que se va a hacer con un componente (`$`) o una característica (`&`), y cómo están
    /// ahora (`?` y `!`).
    fn state(&self, mark: char, name: &str) -> i64;
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

// --- Textos ---

/// Lo que hay hasta el cierre que corresponde, y lo que sigue.
fn enclosed(text: &str, open: char, close: char) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        if c == close && depth == 0 {
            return Some((&text[..at], &text[at + c.len_utf8()..]));
        }
        depth += (c == open) as usize;
        depth -= (c == close) as usize;
    }
    None
}

fn value(scope: &dyn Scope, name: &str) -> Option<String> {
    if name == "~" {
        return Some("\0".into());
    }
    let mut rest = name.chars();
    match rest.next()? {
        '\\' => rest.next().map(String::from),
        '%' => environment(rest.as_str()),
        '#' | '!' => scope.file(rest.as_str()),
        '$' => scope.component(rest.as_str()),
        _ => scope.property(name),
    }
}

/// Pone los valores, y dice si había alguno y si ha faltado.
fn expand(scope: &dyn Scope, text: &str, used: &mut bool, missing: &mut bool) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['[', '{']) {
        result += &rest[..at];
        let (open, after) = rest[at..].split_at(1);
        rest = after;
        if open == "[" {
            // Con `[\[]` se escribe un corchete.
            let escaped = rest.strip_prefix('\\').and_then(|after| {
                let c = after.chars().next()?;
                Some((c, after[c.len_utf8()..].strip_prefix(']')?))
            });
            if let Some((c, after)) = escaped {
                result.push(c);
                rest = after;
            } else if let Some((name, after)) = enclosed(rest, '[', ']') {
                let name = expand(scope, name, &mut false, &mut false);
                *used = true;
                match value(scope, &name) {
                    Some(value) => result += &value,
                    None => *missing = true,
                }
                rest = after;
            } else {
                result += open;
            }
        } else if let Some((group, after)) = enclosed(rest, '{', '}') {
            let (mut inner_used, mut inner_missing) = (false, false);
            let group = expand(scope, group, &mut inner_used, &mut inner_missing);
            // Sin propiedades dentro son llaves corrientes, como las de un GUID.
            if !inner_used {
                result += &format!("{{{group}}}");
            } else if !inner_missing {
                result += &group;
            }
            rest = after;
        } else {
            result += open;
        }
    }
    result + rest
}

pub fn text(scope: &dyn Scope, text: &str) -> String {
    expand(scope, text, &mut false, &mut false)
}

// --- Condiciones ---

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Number(i64),
    Sign(&'static str),
}

#[derive(Clone)]
enum Value {
    Text(String),
    Number(i64),
}

/// Los más largos, delante.
const SIGNS: [&str; 20] = [
    "~<>", "~<=", "~>=", "~><", "~<<", "~>>", "~=", "~<", "~>", "<>", "<=", ">=", "><", "<<", ">>",
    "=", "<", ">", "(", ")",
];

fn tokens(mut text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    loop {
        text = text.trim_start();
        let Some(first) = text.chars().next() else {
            return Some(tokens);
        };
        if let Some(rest) = text.strip_prefix('"') {
            let (inside, rest) = rest.split_once('"')?;
            tokens.push(Token::Text(inside.into()));
            text = rest;
        } else if let Some(sign) = SIGNS.into_iter().find(|sign| text.starts_with(sign)) {
            tokens.push(Token::Sign(sign));
            text = &text[sign.len()..];
        } else {
            // Delante puede llevar lo que dice de quién es: `%`, `$`, `?`, `&` o `!`.
            let after =
                text[first.len_utf8()..].find(|c: char| !c.is_alphanumeric() && !"_.".contains(c));
            let (word, rest) = text.split_at(after.map_or(text.len(), |at| at + first.len_utf8()));
            if !first.is_alphanumeric() && !"_%$?&!-".contains(first) {
                return None;
            }
            tokens.push(match word.parse() {
                Ok(number) => Token::Number(number),
                Err(_) => Token::Word(word.into()),
            });
            text = rest;
        }
    }
}

struct Parser<'a> {
    scope: &'a dyn Scope,
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
}

type Join = fn(bool, bool) -> bool;

/// De la que menos une a la que más, detrás de las cuales va `NOT`.
const JOINS: [(&str, Join); 5] = [
    ("IMP", |a, b| !a || b),
    ("EQV", |a, b| a == b),
    ("XOR", |a, b| a != b),
    ("OR", |a, b| a || b),
    ("AND", |a, b| a && b),
];

impl Parser<'_> {
    fn takes(&mut self, name: &str) -> bool {
        let is = |token: &Token| matches!(token, Token::Word(w) if w.eq_ignore_ascii_case(name));
        self.tokens.next_if(is).is_some()
    }

    fn joined(&mut self, level: usize) -> Option<bool> {
        let Some((name, join)) = JOINS.get(level) else {
            return match self.takes("NOT") {
                true => self.joined(level).map(|value| !value),
                false => self.term(),
            };
        };
        let mut result = self.joined(level + 1)?;
        while self.takes(name) {
            result = join(result, self.joined(level + 1)?);
        }
        Some(result)
    }

    fn value(&mut self) -> Option<Value> {
        Some(match self.tokens.next()? {
            Token::Text(text) => Value::Text(text),
            Token::Number(number) => Value::Number(number),
            Token::Sign(_) => return None,
            Token::Word(word) => {
                let first = word.chars().next()?;
                let rest = &word[first.len_utf8()..];
                match first {
                    '%' => Value::Text(environment(rest).unwrap_or_default()),
                    '$' | '?' | '&' | '!' => Value::Number(self.scope.state(first, rest)),
                    _ => Value::Text(self.scope.property(&word).unwrap_or_default()),
                }
            }
        })
    }

    fn term(&mut self) -> Option<bool> {
        if self.tokens.next_if_eq(&Token::Sign("(")).is_some() {
            let result = self.joined(0)?;
            return (self.tokens.next()? == Token::Sign(")")).then_some(result);
        }
        let left = self.value()?;
        let is_comparison = |t: &Token| matches!(t, Token::Sign(sign) if !"()".contains(sign));
        let Some(Token::Sign(sign)) = self.tokens.next_if(is_comparison) else {
            return Some(match left {
                Value::Text(text) => !text.is_empty(),
                Value::Number(number) => number != 0,
            });
        };
        Some(compare(left, sign, self.value()?))
    }
}

fn compare(left: Value, sign: &str, right: Value) -> bool {
    let number = |value: &Value| match value {
        Value::Text(text) => text.trim().parse().ok(),
        Value::Number(number) => Some(*number),
    };
    if let (Value::Text(a), Value::Text(b)) = (&left, &right) {
        let (sign, a, b) = match sign.strip_prefix('~') {
            Some(sign) => (sign, a.to_lowercase(), b.to_lowercase()),
            None => (sign, a.clone(), b.clone()),
        };
        return match sign {
            "><" => a.contains(&b),
            "<<" => a.starts_with(&b),
            ">>" => a.ends_with(&b),
            _ => ordered(sign, a.cmp(&b)),
        };
    }
    let sign = sign.trim_start_matches('~');
    // Un número y algo que no lo es solo pueden ser distintos.
    let (Some(a), Some(b)) = (number(&left), number(&right)) else {
        return sign == "<>";
    };
    match sign {
        "><" => a & b != 0,
        "<<" => a >> 16 & 0xFFFF == b,
        ">>" => a & 0xFFFF == b,
        _ => ordered(sign, a.cmp(&b)),
    }
}

fn ordered(sign: &str, order: std::cmp::Ordering) -> bool {
    match sign {
        "=" => order.is_eq(),
        "<>" => order.is_ne(),
        "<" => order.is_lt(),
        "<=" => order.is_le(),
        ">" => order.is_gt(),
        _ => order.is_ge(),
    }
}

/// `None` si está mal escrita. Vacía, se cumple.
pub fn condition(scope: &dyn Scope, text: &str) -> Option<bool> {
    let tokens = tokens(text)?;
    if tokens.is_empty() {
        return Some(true);
    }
    let mut parser = Parser {
        scope,
        tokens: tokens.into_iter().peekable(),
    };
    let result = parser.joined(0)?;
    parser.tokens.next().is_none().then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Scope for Fixed {
        fn property(&self, name: &str) -> Option<String> {
            let known = [
                ("ALLUSERS", "2"),
                ("VersionNT", "603"),
                ("A", "Uno dos"),
                ("N", "A"),
            ];
            let found = known.into_iter().find(|(other, _)| *other == name);
            found.map(|(_, value)| value.into())
        }
        fn file(&self, key: &str) -> Option<String> {
            (key == "Exe").then(|| r"C:\a\b.exe".into())
        }
        fn component(&self, key: &str) -> Option<String> {
            (key == "Comp").then(|| r"C:\a\".into())
        }
        fn state(&self, mark: char, _: &str) -> i64 {
            if mark == '&' || mark == '$' { 3 } else { 2 }
        }
    }

    #[test]
    fn conditions() {
        for (text, expected) in [
            ("", Some(true)),
            ("ALLUSERS", Some(true)),
            ("Installed", Some(false)),
            ("NOT Installed AND ALLUSERS <> 1", Some(true)),
            ("NOT Installed AND NOT ALLUSERS", Some(false)),
            ("Installed OR VersionNT >= 601", Some(true)),
            ("VersionNT64 >= 601", Some(false)),
            ("Installed <> 1", Some(true)),
            ("ALLUSERS = \"2\"", Some(true)),
            ("A = 1", Some(false)),
            ("A ~= \"UNO DOS\"", Some(true)),
            ("A = \"UNO DOS\"", Some(false)),
            ("A >< \"o d\" AND A << \"Uno\" AND A >> \"dos\"", Some(true)),
            // `AND` une más que `OR`, y `NOT`, más que nada.
            ("ALLUSERS OR Installed AND Installed", Some(true)),
            ("(ALLUSERS OR Installed) AND Installed", Some(false)),
            ("NOT ALLUSERS OR ALLUSERS", Some(true)),
            ("ALLUSERS IMP Installed", Some(false)),
            ("ALLUSERS XOR Installed", Some(true)),
            ("&Main = 3 AND NOT (!Main = 3)", Some(true)),
            ("$Comp>2", Some(true)),
            ("ALLUSERS AND", None),
            ("(ALLUSERS", None),
            ("A = \"sin cerrar", None),
        ] {
            assert_eq!(condition(&Fixed, text), expected, "{text}");
        }
    }

    #[test]
    fn texts() {
        for (given, expected) in [
            ("a[ALLUSERS]b", "a2b"),
            ("[no]", ""),
            ("[[N]]", "Uno dos"),
            ("\"[#Exe]\" \"%1\"", r#""C:\a\b.exe" "%1""#),
            ("[$Comp]x", r"C:\a\x"),
            (r"[\[]a[\]]", "[a]"),
            ("{hola [A]}{adiós [no]}", "hola Uno dos"),
            ("{25C8E169-2E44}", "{25C8E169-2E44}"),
            ("a[~]b", "a\0b"),
            ("[sin cerrar", "[sin cerrar"),
        ] {
            assert_eq!(text(&Fixed, given), expected, "{given}");
        }
    }
}
