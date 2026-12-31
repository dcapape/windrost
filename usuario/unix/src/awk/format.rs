//! `printf`.

use super::value::{Value, number_text};

#[derive(Default)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alternate: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

impl Spec {
    /// Fills up to the width. `number` is whether the zeros go after the sign.
    fn pad(&self, all: &mut String, text: &str, number: bool) {
        let missing = self.width.saturating_sub(text.chars().count());
        let fill = |all: &mut String, c| all.extend(std::iter::repeat_n(c, missing));
        if self.left {
            all.push_str(text);
            fill(all, ' ');
        } else if self.zero && number {
            // The zeros go after the sign, or after the `0x`.
            let after = text.trim_start_matches(['-', '+', ' ']);
            let hexadecimal = after
                .strip_prefix("0x")
                .or_else(|| after.strip_prefix("0X"));
            let start = text.len() - hexadecimal.unwrap_or(after).len();
            all.push_str(&text[..start]);
            fill(all, '0');
            all.push_str(&text[start..]);
        } else {
            fill(all, ' ');
            all.push_str(text);
        }
    }

    fn sign(&self, negative: bool) -> &'static str {
        match (negative, self.plus, self.space) {
            (true, ..) => "-",
            (_, true, _) => "+",
            (_, _, true) => " ",
            _ => "",
        }
    }
}

/// Fails if there are not enough arguments.
pub fn format(format: &str, args: &[Value], convert: &str) -> Result<String, String> {
    let mut all = String::with_capacity(format.len());
    let mut args = args.iter();
    let mut chars = format.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c != '%' {
            all.push(c);
            continue;
        }
        let missing = || "not enough arguments to satisfy format string".to_owned();
        let mut spec = Spec::default();
        while let Some((_, flag)) = chars.next_if(|(_, c)| matches!(c, '-' | '+' | ' ' | '#' | '0'))
        {
            match flag {
                '-' => spec.left = true,
                '+' => spec.plus = true,
                ' ' => spec.space = true,
                '#' => spec.alternate = true,
                _ => spec.zero = true,
            }
        }
        let mut size = || -> Result<Option<i64>, String> {
            if chars.next_if(|(_, c)| *c == '*').is_some() {
                return Ok(Some(args.next().ok_or_else(missing)?.number() as i64));
            }
            let mut value = None;
            while let Some((_, digit)) = chars.next_if(|(_, c)| c.is_ascii_digit()) {
                let digit = i64::from(digit as u8 - b'0');
                value = Some(
                    value
                        .unwrap_or(0i64)
                        .saturating_mul(10)
                        .saturating_add(digit),
                );
            }
            Ok(value)
        };
        if let Some(width) = size()? {
            spec.left |= width < 0;
            spec.width = width.unsigned_abs().min(1 << 24) as usize;
        }
        if chars.next_if(|(_, c)| *c == '.').is_some() {
            // A negative one is as if there were none.
            let precision = match chars.next_if(|(_, c)| *c == '*') {
                Some(_) => args.next().ok_or_else(missing)?.number() as i64,
                None => {
                    let mut value = 0i64;
                    while let Some((_, digit)) = chars.next_if(|(_, c)| c.is_ascii_digit()) {
                        value = value.saturating_mul(10) + i64::from(digit as u8 - b'0');
                    }
                    value
                }
            };
            spec.precision = usize::try_from(precision.min(1 << 24)).ok();
        }
        while chars
            .next_if(|(_, c)| matches!(c, 'l' | 'h' | 'L' | 'q'))
            .is_some()
        {}
        let Some((at, kind)) = chars.next() else {
            all.push_str(&format[start..]);
            break;
        };
        if kind == '%' {
            all.push('%');
            continue;
        }
        if !matches!(
            kind,
            'd' | 'i' | 'o' | 'x' | 'X' | 'u' | 'c' | 's' | 'e' | 'E' | 'f' | 'F' | 'g' | 'G'
        ) {
            all.push_str(&format[start..at + kind.len_utf8()]);
            continue;
        }
        let value = args.next().ok_or_else(missing)?;
        convert_one(&mut all, &spec, kind, value, convert);
    }
    Ok(all)
}

fn convert_one(all: &mut String, spec: &Spec, kind: char, value: &Value, convert: &str) {
    match kind {
        's' => {
            let text = value.string(convert);
            let end = spec
                .precision
                .and_then(|most| text.char_indices().nth(most))
                .map_or(text.len(), |(at, _)| at);
            spec.pad(all, &text[..end], false);
        }
        'c' => {
            let c = match value {
                Value::Number(number) | Value::Both(_, number) => char::from_u32(*number as u32)
                    .unwrap_or('\u{FFFD}')
                    .to_string(),
                _ => value.string(convert).chars().take(1).collect(),
            };
            spec.pad(all, &c, false);
        }
        _ if !value.number().is_finite() => {
            let text = not_finite(value.number(), true);
            spec.pad(all, text, false);
        }
        'd' | 'i' | 'u' | 'o' | 'x' | 'X' => {
            let number = value.number().trunc();
            // What does not fit in a whole number is written in full.
            let fits = (0.0..18_446_744_073_709_551_616.0).contains(&number);
            let digits = match kind {
                'o' if fits => format!("{:o}", number as u64),
                'x' if fits => format!("{:x}", number as u64),
                'X' if fits => format!("{:X}", number as u64),
                _ => format!("{:.0}", number.abs()),
            };
            let zeros = spec.precision.unwrap_or(1).saturating_sub(digits.len());
            let prefix = match kind {
                'o' if spec.alternate
                    && zeros == 0
                    && (number != 0.0 || spec.precision == Some(0)) =>
                {
                    "0"
                }
                'x' if spec.alternate && number != 0.0 => "0x",
                'X' if spec.alternate && number != 0.0 => "0X",
                _ => "",
            };
            let digits = if spec.precision == Some(0) && number == 0.0 {
                ""
            } else {
                &digits
            };
            // Those that have no sign do not show it.
            let sign = match kind {
                'd' | 'i' => spec.sign(number < 0.0),
                _ if number < 0.0 => "-",
                _ => "",
            };
            let text = format!("{sign}{prefix}{}{digits}", "0".repeat(zeros));
            spec.pad(all, &text, spec.precision.is_none());
        }
        _ => {
            let number = value.number();
            let text = float(
                number.abs(),
                kind,
                spec.precision.unwrap_or(6),
                spec.alternate,
            );
            let sign = spec.sign(number.is_sign_negative());
            spec.pad(all, &format!("{sign}{text}"), true);
        }
    }
}

/// GNU's `awk` puts a sign on them.
pub fn not_finite(number: f64, sign: bool) -> &'static str {
    match (number.is_nan(), number.is_sign_negative()) {
        (true, false) if sign => "+nan",
        (true, _) => "-nan",
        (_, true) => "-inf",
        _ if sign => "+inf",
        _ => "inf",
    }
}

fn float(number: f64, kind: char, precision: usize, alternate: bool) -> String {
    let upper = kind.is_ascii_uppercase();
    // With `#` the point is there even if nothing follows it.
    let point = |digits: String| match digits.split_once('e') {
        _ if !alternate || digits.contains('.') => digits,
        Some((digits, power)) => format!("{digits}.e{power}"),
        None => digits + ".",
    };
    let text = match kind.to_ascii_lowercase() {
        'f' => point(format!("{number:.precision$}")),
        'e' => point(exponent(number, precision)),
        _ => {
            let precision = precision.max(1);
            let scientific = exponent(number, precision - 1);
            let power: i32 = scientific
                .rsplit_once('e')
                .and_then(|(_, power)| power.parse().ok())
                .unwrap_or(0);
            let small = power < -4 || power >= precision as i32;
            let text = if small {
                scientific
            } else {
                let decimals = (precision as i32 - 1 - power).max(0) as usize;
                format!("{number:.decimals$}")
            };
            if alternate {
                point(text)
            } else {
                let (digits, power) = match text.split_once('e') {
                    Some((digits, power)) => (digits, Some(power)),
                    None => (text.as_str(), None),
                };
                let digits = match digits.contains('.') {
                    true => digits.trim_end_matches('0').trim_end_matches('.'),
                    false => digits,
                };
                match power {
                    Some(power) => format!("{digits}e{power}"),
                    None => digits.into(),
                }
            }
        }
    };
    if upper { text.to_uppercase() } else { text }
}

/// As C writes it: with a sign and at least two digits.
fn exponent(number: f64, precision: usize) -> String {
    let text = format!("{number:.precision$e}");
    let Some((digits, power)) = text.split_once('e') else {
        return text;
    };
    let (sign, power) = match power.strip_prefix('-') {
        Some(power) => ('-', power),
        None => ('+', power),
    };
    format!("{digits}e{sign}{power:0>2}")
}

/// What `print` writes for a value.
pub fn print(value: &Value, format: &str) -> std::rc::Rc<str> {
    match value {
        Value::Number(number) => number_text(*number, format).into(),
        _ => value.string(format),
    }
}
