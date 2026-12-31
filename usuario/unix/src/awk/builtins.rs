//! The functions that AWK already has.

use std::cmp::Ordering;
use std::ops::Range;
use std::rc::Rc;

use super::array::Array;
use super::lex::Builtin;
use super::parse::{Expr, Place, Var};
use super::run::{FPAT, RLENGTH, RSTART, Result, State};
use super::value::{self, Value};
use super::{files, time};

impl<'a> State<'a> {
    fn arg_text(&mut self, args: &'a [Expr], index: usize) -> Result<Rc<str>> {
        let value = self.eval(&args[index])?;
        Ok(self.string(&value))
    }

    fn arg_number(&mut self, args: &'a [Expr], index: usize) -> Result<f64> {
        Ok(self.eval(&args[index])?.number())
    }

    fn arg_array(&mut self, args: &'a [Expr], index: usize) -> Result<super::run::Shared> {
        match &args[index] {
            Expr::Get(Place::Var(var)) => self.array(*var),
            _ => Err("an argument is not an array".into()),
        }
    }

    pub fn builtin(&mut self, builtin: Builtin, args: &'a [Expr]) -> Result {
        let float = |state: &mut Self, function: fn(f64) -> f64| -> Result {
            Ok(function(state.arg_number(args, 0)?).into())
        };
        Ok(match builtin {
            Builtin::Cos => float(self, f64::cos)?,
            Builtin::Sin => float(self, f64::sin)?,
            Builtin::Exp => float(self, f64::exp)?,
            Builtin::Log => float(self, f64::ln)?,
            Builtin::Sqrt => float(self, f64::sqrt)?,
            Builtin::Int => float(self, f64::trunc)?,
            Builtin::Atan2 => {
                let y = self.arg_number(args, 0)?;
                y.atan2(self.arg_number(args, 1)?).into()
            }
            Builtin::Rand => {
                // Xorshift, which is enough for a program like these.
                self.random ^= self.random << 13;
                self.random ^= self.random >> 7;
                self.random ^= self.random << 17;
                ((self.random >> 11) as f64 / (1u64 << 53) as f64).into()
            }
            Builtin::Srand => {
                let seed = match args {
                    [] => time::now() as f64,
                    _ => self.arg_number(args, 0)?,
                };
                let old = std::mem::replace(&mut self.seed, seed);
                let mixed = seed.to_bits().wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                self.random = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB) | 1;
                old.into()
            }
            Builtin::Sub | Builtin::Gsub => self.substitute(args, builtin == Builtin::Gsub)?,
            Builtin::Gensub => self.general_substitute(args)?,
            Builtin::Index => {
                let text = self.arg_text(args, 0)?;
                let what = self.arg_text(args, 1)?;
                let at = text.find(what.as_ref());
                at.map_or(0.0, |at| characters(&text[..at]) as f64 + 1.0)
                    .into()
            }
            Builtin::Length => match args {
                [] => {
                    let record = self.record();
                    (characters(&record) as f64).into()
                }
                [Expr::Get(Place::Var(var))] if self.is_array(*var) => {
                    (self.array(*var)?.borrow().len() as f64).into()
                }
                _ => (characters(&self.arg_text(args, 0)?) as f64).into(),
            },
            Builtin::Match => self.find(args)?,
            Builtin::Split => {
                let text = self.arg_text(args, 0)?;
                let array = self.arg_array(args, 1)?;
                let separators = match args.len() {
                    4 => Some(self.arg_array(args, 3)?),
                    _ => None,
                };
                let (mut parts, mut between) = (vec![], vec![]);
                let by_blanks = self.split_text(&text, args.get(2), |part, separator| {
                    parts.push(Value::read(part));
                    between.push(Value::text(separator));
                })?;
                let count = parts.len() as f64;
                *array.borrow_mut() = numbered(1, parts);
                if let Some(separators) = separators {
                    if matches!(between.last(), Some(Value::Text(last)) if last.is_empty()) {
                        between.pop();
                    }
                    let mut between = numbered(1, between);
                    // The blanks of the beginning have no field before them.
                    let blanks = text.len() - text.trim_start_matches([' ', '\t', '\n']).len();
                    if by_blanks && blanks > 0 {
                        between.set("0", Value::text(&text[..blanks]));
                    }
                    *separators.borrow_mut() = between;
                }
                count.into()
            }
            Builtin::Patsplit => {
                let text = self.arg_text(args, 0)?;
                let array = self.arg_array(args, 1)?;
                let pattern = match args.get(2) {
                    Some(pattern) => self.pattern(pattern)?,
                    None => {
                        let text = self.text(FPAT);
                        self.dynamic(&text)?
                    }
                };
                let found = pattern.all(&text);
                let parts = found.iter().map(|found| Value::read(&text[found.clone()]));
                *array.borrow_mut() = numbered(1, parts);
                if args.len() == 4 {
                    // What is before the first one is the number 0.
                    let ends = found.iter().map(|found| found.end);
                    let starts = found.iter().map(|found| found.start).chain([text.len()]);
                    let between = [0].into_iter().chain(ends).zip(starts);
                    let between = between.map(|(start, end)| Value::text(&text[start..end]));
                    *self.arg_array(args, 3)?.borrow_mut() = numbered(0, between);
                }
                (found.len() as f64).into()
            }
            Builtin::Isarray => match &args[0] {
                Expr::Get(Place::Var(var)) => self.is_array(*var).into(),
                _ => false.into(),
            },
            Builtin::Typeof => Value::text(match &args[0] {
                Expr::Get(Place::Var(var)) if self.is_array(*var) => "array",
                Expr::Get(Place::Var(var)) if self.is_new(*var) => "untyped",
                arg => match self.eval(arg)? {
                    Value::Nothing => "unassigned",
                    Value::Number(_) => "number",
                    Value::Text(_) => "string",
                    Value::Both(..) => "strnum",
                },
            }),
            Builtin::Sprintf => Value::Text(self.formatted(args)?.into()),
            Builtin::Substr => {
                let text = self.arg_text(args, 0)?;
                // Before the first one is the first one, and the decimals do not count.
                let first = self.arg_number(args, 1)?.max(1.0) as usize - 1;
                let count = match args.len() {
                    3 => self.arg_number(args, 2)? as usize,
                    _ => usize::MAX,
                };
                Value::text(part(&text, first, count))
            }
            Builtin::Tolower => Value::Text(self.arg_text(args, 0)?.to_lowercase().into()),
            Builtin::Toupper => Value::Text(self.arg_text(args, 0)?.to_uppercase().into()),
            Builtin::Close => {
                let name = self.arg_text(args, 0)?;
                f64::from(self.files.close(&name)).into()
            }
            Builtin::Fflush => {
                if args.is_empty() {
                    self.files.flush_all()?;
                    return Ok(0.0.into());
                }
                let name = self.arg_text(args, 0)?;
                if name.is_empty() {
                    self.files.flush_all()?;
                    return Ok(0.0.into());
                }
                if self.files.flush(&name) { 0.0 } else { -1.0 }.into()
            }
            Builtin::System => {
                let command = self.arg_text(args, 0)?;
                self.files.flush_all()?;
                let status = files::shell(&command).status();
                f64::from(status.map_or(127, files::code)).into()
            }
            Builtin::Systime => (time::now() as f64).into(),
            Builtin::Strftime => {
                let format = match args.is_empty() {
                    true => time::DEFAULT.into(),
                    false => self.arg_text(args, 0)?,
                };
                let when = match args.len() > 1 {
                    true => self.arg_number(args, 1)? as i64,
                    false => time::now(),
                };
                let utc = args.len() > 2 && self.is_true(&args[2])?;
                Value::Text(time::strftime(&format, when, utc).into())
            }
            Builtin::Mktime => {
                let text = self.arg_text(args, 0)?;
                let utc = args.len() > 1 && self.is_true(&args[1])?;
                time::mktime(&text, utc).into()
            }
            Builtin::Asort | Builtin::Asorti => self.sort(args, builtin == Builtin::Asorti)?,
            Builtin::And => self.bits(args, |left, right| left & right)?,
            Builtin::Or => self.bits(args, |left, right| left | right)?,
            Builtin::Xor => self.bits(args, |left, right| left ^ right)?,
            Builtin::Lshift => self.bits(args, |left, right| {
                left.checked_shl(right.min(64) as u32).unwrap_or(0)
            })?,
            Builtin::Rshift => self.bits(args, |left, right| {
                left.checked_shr(right.min(64) as u32).unwrap_or(0)
            })?,
            // GNU's works with the bits that a number can hold exactly.
            Builtin::Compl => {
                let number = self.arg_number(args, 0)?;
                if number < 0.0 {
                    return Err("compl: negative value is not allowed".into());
                }
                ((!(number as u64) & ((1 << 53) - 1)) as f64).into()
            }
            Builtin::Strtonum => match self.eval(&args[0])? {
                Value::Text(text) | Value::Both(text, _) => strtonum(&text).into(),
                value => value.number().into(),
            },
        })
    }

    fn bits(&mut self, args: &'a [Expr], join: fn(u64, u64) -> u64) -> Result {
        let mut all = None;
        for index in 0..args.len() {
            let number = self.arg_number(args, index)?;
            if number < 0.0 {
                return Err("the functions of bits do not allow negative values".into());
            }
            let number = number as u64;
            all = Some(all.map_or(number, |all| join(all, number)));
        }
        Ok((all.unwrap_or(0) as f64).into())
    }

    fn substitute(&mut self, args: &'a [Expr], every: bool) -> Result {
        let pattern = self.pattern(&args[0])?;
        let replacement = self.arg_text(args, 1)?;
        let target = args.get(2);
        let text = match target {
            Some(target) => {
                let value = self.eval(target)?;
                self.string(&value)
            }
            None => self.record(),
        };
        let found = match every {
            true => pattern.all(&text),
            false => pattern.find(&text, 0).into_iter().collect(),
        };
        if found.is_empty() {
            return Ok(0.0.into());
        }
        let mut all = String::with_capacity(text.len());
        let mut last = 0;
        for found in &found {
            all.push_str(&text[last..found.start]);
            replace(&mut all, &replacement, &text, &[Some(found.clone())], false);
            last = found.end;
        }
        all.push_str(&text[last..]);
        // On something that is not a variable, the result is lost.
        match target {
            Some(Expr::Get(place)) => self.set(place, Value::Text(all.into()))?,
            Some(_) => {}
            None => self.set_text(&all),
        }
        Ok((found.len() as f64).into())
    }

    fn general_substitute(&mut self, args: &'a [Expr]) -> Result {
        let pattern = self.pattern(&args[0])?;
        let replacement = self.arg_text(args, 1)?;
        let which = self.eval(&args[2])?;
        let every = self.string(&which).starts_with(['g', 'G']);
        let which = which.number().max(1.0) as usize;
        let text = match args.len() {
            4 => self.arg_text(args, 3)?,
            _ => self.record(),
        };
        let mut all = String::with_capacity(text.len());
        let mut last = 0;
        for (index, found) in pattern.all(&text).into_iter().enumerate() {
            if !every && index + 1 != which {
                continue;
            }
            all.push_str(&text[last..found.start]);
            replace(
                &mut all,
                &replacement,
                &text,
                &pattern.groups(&text, &found),
                true,
            );
            last = found.end;
        }
        all.push_str(&text[last..]);
        Ok(Value::Text(all.into()))
    }

    fn find(&mut self, args: &'a [Expr]) -> Result {
        let text = self.arg_text(args, 0)?;
        let pattern = self.pattern(&args[1])?;
        let found = pattern.find(&text, 0);
        let place = |span: &Range<usize>| {
            let start = characters(&text[..span.start]) as f64 + 1.0;
            (start, characters(&text[span.clone()]) as f64)
        };
        let (start, length) = found.as_ref().map_or((0.0, -1.0), place);
        self.set_var(Var::Global(RSTART), start.into())?;
        self.set_var(Var::Global(RLENGTH), length.into())?;
        if args.len() == 3 {
            let array = self.arg_array(args, 2)?;
            let mut array = array.borrow_mut();
            array.clear();
            let groups = found
                .map(|found| pattern.groups(&text, &found))
                .unwrap_or_default();
            for (index, group) in groups.iter().enumerate() {
                let Some(group) = group else {
                    continue;
                };
                let (start, length) = place(group);
                array.set(&index.to_string(), Value::read(&text[group.clone()]));
                let key = |name| format!("{index}\x1C{name}");
                array.set(&key("start"), start.into());
                array.set(&key("length"), length.into());
            }
        }
        Ok(start.into())
    }

    fn sort(&mut self, args: &'a [Expr], by_key: bool) -> Result {
        let source = self.arg_array(args, 0)?;
        let target = match args.len() {
            1 => source.clone(),
            _ => self.arg_array(args, 1)?,
        };
        let default = if by_key {
            "@ind_str_asc"
        } else {
            "@val_type_asc"
        };
        let order = match args.len() {
            3 => self.arg_text(args, 2)?,
            _ => default.into(),
        };
        let source = source.borrow().clone();
        let mut sorted = Array::default();
        for (index, key) in self
            .sorted_keys(&source, Some(&order))?
            .into_iter()
            .enumerate()
        {
            let value = match by_key {
                true => Value::Text(key),
                false => source.peek(&key).cloned().unwrap_or_default(),
            };
            sorted.set(&(index + 1).to_string(), value);
        }
        let count = sorted.len() as f64;
        *target.borrow_mut() = sorted;
        Ok(count.into())
    }

    /// In the order that `PROCINFO["sorted_in"]` or `asort` ask for.
    pub fn sorted_keys(&mut self, array: &Array, order: Option<&str>) -> Result<Vec<Rc<str>>> {
        let mut keys = array.keys();
        let order = match order {
            None | Some("" | "@unsorted") => return Ok(keys),
            Some(order) => order,
        };
        let (name, is_down) = match order.strip_suffix("_desc") {
            Some(name) => (name, true),
            None => (order.strip_suffix("_asc").unwrap_or(order), false),
        };
        let number = |key: &str| Value::text(key).number();
        let value = |key: &str| array.peek(key).cloned().unwrap_or_default();
        // The numbers go before the text.
        let class = |value: &Value| u8::from(value.is_text());
        let compare = |left: &Rc<str>, right: &Rc<str>| -> Ordering {
            match name {
                "@ind_str" => left.cmp(right),
                "@ind_num" => number(left)
                    .total_cmp(&number(right))
                    .then_with(|| left.cmp(right)),
                "@val_str" => self.string(&value(left)).cmp(&self.string(&value(right))),
                "@val_num" => value(left).number().total_cmp(&value(right).number()),
                _ => {
                    let (left, right) = (value(left), value(right));
                    class(&left)
                        .cmp(&class(&right))
                        .then_with(|| self.order(&left, &right).unwrap_or(Ordering::Equal))
                }
            }
        };
        if !matches!(
            name,
            "@ind_str" | "@ind_num" | "@val_str" | "@val_num" | "@val_type"
        ) {
            let missing = || format!("sort comparison function '{order}' is not defined");
            let function = self.function(order).ok_or_else(missing)?;
            let items = keys.into_iter().map(|key| (value(&key), key)).collect();
            let sorted = merge_sort(items, &mut |(left, left_key), (right, right_key)| {
                let key = |key: &Rc<str>| Value::read(key);
                let values = [key(left_key), left.clone(), key(right_key), right.clone()];
                Ok(self.call_with(function, &values)?.number() <= 0.0)
            })?;
            return Ok(sorted.into_iter().map(|(_, key)| key).collect());
        }
        keys.sort_by(|left, right| {
            let order = compare(left, right);
            if is_down { order.reverse() } else { order }
        });
        Ok(keys)
    }
}

/// The one of the library may stop the program if what compares contradicts itself, and here it is
/// the user's.
fn merge_sort<T>(
    mut items: Vec<T>,
    is_before: &mut impl FnMut(&T, &T) -> Result<bool>,
) -> Result<Vec<T>> {
    if items.len() < 2 {
        return Ok(items);
    }
    let right = items.split_off(items.len() / 2);
    let mut left = merge_sort(items, is_before)?.into_iter().peekable();
    let mut right = merge_sort(right, is_before)?.into_iter().peekable();
    let mut all = Vec::with_capacity(left.len() + right.len());
    while let (Some(one), Some(other)) = (left.peek(), right.peek()) {
        let next = if is_before(one, other)? {
            left.next()
        } else {
            right.next()
        };
        all.extend(next);
    }
    all.extend(left);
    all.extend(right);
    Ok(all)
}

/// The elements with the numbers from that one on.
fn numbered(first: usize, values: impl IntoIterator<Item = Value>) -> Array {
    let mut array = Array::default();
    for (index, value) in values.into_iter().enumerate() {
        array.set(&(first + index).to_string(), value);
    }
    array
}

pub fn characters(text: &str) -> usize {
    if text.is_ascii() {
        text.len()
    } else {
        text.chars().count()
    }
}

/// From one character, some of them.
fn part(text: &str, first: usize, count: usize) -> &str {
    if count == 0 {
        return "";
    }
    if text.is_ascii() {
        let first = first.min(text.len());
        return &text[first..first.saturating_add(count).min(text.len())];
    }
    let mut places = text.char_indices().map(|(at, _)| at).chain([text.len()]);
    let Some(start) = places.nth(first) else {
        return "";
    };
    let end = places.nth(count - 1).unwrap_or(text.len());
    &text[start..end]
}

/// Writes the replacement, where `&` is what was found. With `groups`, `\1` is a group.
fn replace(
    all: &mut String,
    replacement: &str,
    text: &str,
    found: &[Option<Range<usize>>],
    groups: bool,
) {
    let group = |index: usize| {
        let span = found.get(index).cloned().flatten();
        span.map_or("", |span| &text[span])
    };
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '&' => all.push_str(group(0)),
            '\\' if groups => match chars.next() {
                Some(digit @ '0'..='9') => all.push_str(group(digit as usize - '0' as usize)),
                Some('&') => all.push('&'),
                Some('\\') => all.push('\\'),
                Some(c) => all.extend(['\\', c]),
                None => all.push('\\'),
            },
            '\\' => {
                let mut count = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    count += 1;
                }
                // Before a `&`, each two are one, and the odd one is for it.
                if chars.peek() != Some(&'&') {
                    all.extend(std::iter::repeat_n('\\', count));
                    continue;
                }
                all.extend(std::iter::repeat_n('\\', count / 2));
                if count % 2 == 1 {
                    chars.next();
                    all.push('&');
                }
            }
            _ => all.push(c),
        }
    }
}

/// Also in hexadecimal and in octal.
fn strtonum(text: &str) -> f64 {
    let text = text.trim();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text.strip_prefix('+').unwrap_or(text)),
    };
    let base = |digits: &str, base: u32| {
        let digits = digits.chars().map_while(|c| c.to_digit(base));
        digits.fold(0.0, |all, digit| all * f64::from(base) + f64::from(digit))
    };
    let lower = digits.to_ascii_lowercase();
    if let Some(digits) = lower.strip_prefix("0x") {
        return sign * base(digits, 16);
    }
    let is_octal = lower.starts_with('0') && lower.bytes().all(|byte| matches!(byte, b'0'..=b'7'));
    if is_octal {
        return sign * base(&lower, 8);
    }
    sign * digits[..value::number_length(digits)]
        .parse()
        .unwrap_or(0.0)
}
