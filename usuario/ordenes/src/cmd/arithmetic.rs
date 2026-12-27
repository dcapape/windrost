//! Las cuentas de `set /a`: enteros de 32 bits, con las mismas prioridades que en C.

use ordenes::words::variable;
use std::env;

type Result<T = i32> = std::result::Result<T, Problem>;

/// Los fallos, con el número que da cada uno en Windows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    Parenthesis = 1_073_750_988,
    MissingOperand = 1_073_750_989,
    MissingOperator = 1_073_750_990,
    BadNumber = 1_073_750_991,
    TooLarge = 1_073_750_992,
    ByZero = 1_073_750_993,
}

impl Problem {
    pub fn text(self) -> &'static str {
        match self {
            Self::Parenthesis => "Paréntesis no equilibrados.",
            Self::MissingOperand => "Falta un operando.",
            Self::MissingOperator => "Falta un operador.",
            Self::BadNumber => {
                "Número no válido. Los que empiezan por 0x son hexadecimales, y por 0, octales."
            }
            Self::TooLarge => "Número no válido: solo valen los de 32 bits.",
            Self::ByZero => "Error de división por cero.",
        }
    }
}

struct Expression {
    text: Vec<char>,
    at: usize,
}

/// De menos a más prioridad, por debajo de las asignaciones.
const LEVELS: [&[&str]; 6] = [
    &["|"],
    &["^"],
    &["&"],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];
const ASSIGNMENTS: [&str; 11] = [
    "=", "*=", "/=", "%=", "+=", "-=", "&=", "^=", "|=", "<<=", ">>=",
];

/// Hace las cuentas, que pueden cambiar variables, y devuelve la última.
pub fn calculate(text: &str) -> Result {
    let mut expression = Expression {
        text: text.chars().filter(|&c| c != '"').collect(),
        at: 0,
    };
    let result = expression.list()?;
    match expression.peek() {
        None => Ok(result),
        Some(_) => Err(Problem::MissingOperator),
    }
}

/// Un número escrito como en C. Una variable puede tener cualquier cosa.
fn number(text: &str) -> Result {
    let (digits, base) = match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => (digits, 16),
        None if text.len() > 1 && text.starts_with('0') => (&text[1..], 8),
        None => (text, 10),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(base)) {
        return Err(Problem::BadNumber);
    }
    let value = i64::from_str_radix(digits, base).map_err(|_| Problem::TooLarge)?;
    // En hexadecimal se pueden escribir los 32 bits.
    match value
        <= if base == 10 {
            i32::MAX as i64
        } else {
            u32::MAX as i64
        } {
        true => Ok(value as i32),
        false => Err(Problem::TooLarge),
    }
}

/// Lo que vale una variable: lo que tenga de número, o cero.
pub fn value(name: &str) -> i32 {
    let text = variable(name);
    let text = text.trim();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1, digits),
        None => (1, text),
    };
    let end = digits.find(|c: char| !c.is_ascii_alphanumeric());
    number(&digits[..end.unwrap_or(digits.len())]).map_or(0, |value| value.wrapping_mul(sign))
}

fn operate(operator: &str, a: i32, b: i32) -> Result {
    Ok(match operator {
        "|" => a | b,
        "^" => a ^ b,
        "&" => a & b,
        "<<" => a.checked_shl(b as u32).unwrap_or(0),
        ">>" => a >> b.clamp(0, 31),
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        _ if b == 0 => return Err(Problem::ByZero),
        "/" => a.wrapping_div(b),
        _ => a.wrapping_rem(b),
    })
}

impl Expression {
    fn peek(&mut self) -> Option<char> {
        while self.text.get(self.at).is_some_and(|c| c.is_whitespace()) {
            self.at += 1;
        }
        self.text.get(self.at).copied()
    }

    fn is_next(&mut self, operator: &str) -> bool {
        self.peek();
        let found = self.text[self.at..].iter().take(operator.len());
        found.copied().eq(operator.chars())
    }

    fn accept(&mut self, operator: &str) -> bool {
        let found = self.is_next(operator);
        self.at += if found { operator.len() } else { 0 };
        found
    }

    fn list(&mut self) -> Result {
        let mut result = self.assignment()?;
        while self.accept(",") {
            result = self.assignment()?;
        }
        Ok(result)
    }

    /// Lo que no es un operador ni un espacio.
    fn word(&mut self) -> String {
        self.peek();
        let rest = self.text[self.at..].iter();
        let is_part = |c: &&char| !c.is_whitespace() && !"()!~-*/%+<>&^|=,".contains(**c);
        let word: String = rest.take_while(is_part).collect();
        self.at += word.chars().count();
        word
    }

    fn assignment(&mut self) -> Result {
        let start = self.at;
        let name = self.word();
        let is_name = !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit());
        let operator = ASSIGNMENTS
            .into_iter()
            .find(|operator| self.is_next(operator));
        let Some(operator) = operator.filter(|_| is_name) else {
            self.at = start;
            return self.level(0);
        };
        self.at += operator.len();
        let right = self.assignment()?;
        let result = match operator.trim_end_matches('=') {
            "" => right,
            operator => operate(operator, value(&name), right)?,
        };
        // SAFETY: este programa solo tiene un hilo.
        unsafe { env::set_var(name, result.to_string()) };
        Ok(result)
    }

    fn level(&mut self, level: usize) -> Result {
        let Some(operators) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut result = self.level(level + 1)?;
        while let Some(operator) = operators.iter().find(|operator| self.is_next(operator)) {
            self.at += operator.len();
            let right = self.level(level + 1)?;
            result = operate(operator, result, right)?;
        }
        Ok(result)
    }

    fn unary(&mut self) -> Result {
        if self.accept("(") {
            let result = self.list()?;
            return match self.accept(")") {
                true => Ok(result),
                false => Err(Problem::Parenthesis),
            };
        }
        if self.accept("!") {
            return Ok((self.unary()? == 0) as i32);
        }
        if self.accept("~") {
            return Ok(!self.unary()?);
        }
        if self.accept("-") {
            return Ok(self.unary()?.wrapping_neg());
        }
        if self.accept("+") {
            return self.unary();
        }
        let word = self.word();
        match word.chars().next() {
            None => Err(Problem::MissingOperand),
            Some('0'..='9') => number(&word),
            Some(_) => Ok(value(&word)),
        }
    }
}
