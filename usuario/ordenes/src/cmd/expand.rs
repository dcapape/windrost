//! The changes made to texts: `%VARIABLE%`, `!VARIABLE!` and the letters of `for`.

use crate::batch::Batch;
use crate::inside::real_case;
use ordenes::words;
use std::env;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

/// What the variables that `cmd` computes need.
pub struct Values {
    pub error_level: i32,
    /// The line it was opened with.
    pub line: String,
    /// The running batch files. The last one is the current one.
    pub batches: Vec<Batch>,
}

pub fn current_folder() -> String {
    let folder = env::current_dir().unwrap_or_default();
    folder.display().to_string()
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut [u16; 8]);
    fn GetTickCount64() -> u64;
}

fn now() -> [u16; 8] {
    let mut now = [0; 8];
    // SAFETY: the pointer is valid during the call.
    unsafe { GetLocalTime(&mut now) };
    now
}

pub fn date() -> String {
    let [year, month, _, day, ..] = now();
    format!("{day:02}/{month:02}/{year:04}")
}

pub fn time() -> String {
    let [_, _, _, _, hour, minute, second, ms] = now();
    format!("{hour:2}:{minute:02}:{second:02},{:02}", ms / 10)
}

impl Values {
    /// The value of a variable. Those of the environment hide the computed ones.
    fn get(&self, name: &str) -> Option<String> {
        if name.is_empty() || name.contains(['\0', '=']) {
            return None;
        }
        if let Some(value) = env::var_os(name) {
            return Some(value.to_string_lossy().into_owned());
        }
        Some(match name.to_ascii_uppercase().as_str() {
            "CD" => current_folder(),
            "DATE" => date(),
            "TIME" => time(),
            "RANDOM" => {
                // SAFETY: it has no requirements.
                let ticks = unsafe { GetTickCount64() };
                let mixed = (ticks ^ now()[7] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                (mixed >> 49).to_string()
            }
            "ERRORLEVEL" => self.error_level.to_string(),
            "CMDCMDLINE" => self.line.clone(),
            "CMDEXTVERSION" => "2".to_owned(),
            _ => return None,
        })
    }

    /// The value of what is between two marks: a name and perhaps `:~2,3` or `:a=b`.
    fn resolve(&self, inside: &str) -> Option<String> {
        if let Some(value) = self.get(inside) {
            return Some(value);
        }
        let (name, change) = inside.split_once(':')?;
        let value = self.get(name)?;
        match change.strip_prefix('~') {
            Some(range) => Some(slice(&value, range)),
            None => {
                let (from, to) = change.split_once('=')?;
                Some(replace(&value, from, to))
            }
        }
    }

    /// The same in a batch file, where what does not exist disappears. `text` starts after the
    /// mark; returns the value and what is left after it.
    fn resolve_in_batch<'a>(&self, text: &'a str, mark: char) -> (String, &'a str) {
        let nothing = (String::new(), text);
        let Some(end) = text.find([mark, ':']) else {
            return nothing;
        };
        let (name, rest) = text.split_at(end);
        if name.is_empty() {
            return nothing;
        }
        // A colon right before the mark is part of the name.
        let rest =
            rest.strip_prefix(':').map_or(
                rest,
                |after| {
                    if after.starts_with(mark) { after } else { rest }
                },
            );
        if let Some(after) = rest.strip_prefix(mark) {
            let name = &text[..text.len() - rest.len()];
            return (self.get(name).unwrap_or_default(), after);
        }
        if self.get(name).is_none() {
            return (String::new(), &rest[1..]);
        }
        let changed = text.split_once(mark);
        let changed = changed.and_then(|(inside, after)| Some((self.resolve(inside)?, after)));
        changed.unwrap_or(nothing)
    }

    /// Replaces `%UNO%` with its value and, in a batch file, also `%1` and `%*`. Fails if the
    /// modifiers of an argument are wrong.
    pub fn percent(&self, text: &str) -> Result<String, String> {
        let Some(batch) = self.batches.last() else {
            return Ok(self.percent_outside(text));
        };
        let mut result = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('%') {
            result += before;
            let mut next = after.chars();
            let first = next.next();
            if first == Some('%') {
                result.push('%');
                rest = next.as_str();
            } else if first == Some('*') {
                result += batch.all();
                rest = next.as_str();
            } else if let Some(value) = first.and_then(|c| batch.argument(c, false)) {
                result += value;
                rest = next.as_str();
            } else if first == Some('~') {
                let get = |name, modified| batch.argument(name, modified);
                let (value, left) = modified(after, &get).ok_or_else(|| {
                    format!("Estos modificadores de un argumento no son válidos: %{after}")
                })?;
                result += &value;
                rest = left;
            } else {
                let (value, left) = self.resolve_in_batch(after, '%');
                result += &value;
                rest = left;
            }
        }
        Ok(result + rest)
    }

    /// Outside a batch file, what does not exist stays as it is.
    fn percent_outside(&self, text: &str) -> String {
        let mut result = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('%') {
            result += before;
            let found = after.split_once('%');
            match found.and_then(|(inside, next)| Some((self.resolve(inside)?, next))) {
                Some((value, next)) => {
                    result += &value;
                    rest = next;
                }
                None => {
                    result.push('%');
                    rest = after;
                }
            }
        }
        result + rest
    }

    /// Replaces `!UNO!` with its value, right before using it. Also removes the `^`.
    pub fn delayed(&self, text: &str) -> String {
        if !text.contains('!') {
            return text.to_owned();
        }
        let mut result = String::new();
        let mut rest = text;
        while let Some(place) = rest.find(['!', '^']) {
            result += &rest[..place];
            let after = &rest[place + 1..];
            if rest[place..].starts_with('^') {
                let mut left = after.chars();
                result.extend(left.next());
                rest = left.as_str();
                continue;
            }
            if !self.batches.is_empty() {
                let (value, left) = self.resolve_in_batch(after, '!');
                result += &value;
                rest = left;
                continue;
            }
            let found = after.split_once('!');
            match found.and_then(|(inside, next)| Some((self.resolve(inside)?, next))) {
                Some((value, next)) => {
                    result += &value;
                    rest = next;
                }
                None => {
                    result.push('!');
                    rest = after;
                }
            }
        }
        result + rest
    }
}

/// `inicio,cuántos`. Negative ones count from the end.
fn slice(value: &str, range: &str) -> String {
    let letters: Vec<char> = value.chars().collect();
    let size = letters.len() as i64;
    let number = |text: &str| text.trim().parse::<i64>().unwrap_or(0);
    let place = |from: i64, number: i64| match number < 0 {
        true => (size + number).clamp(0, size),
        false => from.saturating_add(number).min(size),
    };
    let (start, count) = match range.split_once(',') {
        Some((start, count)) => (start, Some(count)),
        None => (range, None),
    };
    let start = place(0, number(start));
    let end = count.map_or(size, |count| place(start, number(count)));
    letters[start as usize..end.max(start) as usize]
        .iter()
        .collect()
}

/// Replaces one text with another, ignoring case. With `*` in front, everything before it is
/// replaced too.
fn replace(value: &str, from: &str, to: &str) -> String {
    let (from, whole) = match from.strip_prefix('*') {
        Some(from) => (from, true),
        None => (from, false),
    };
    if from.is_empty() {
        return value.to_owned();
    }
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let wanted: Vec<char> = from.chars().map(lower).collect();
    let letters: Vec<char> = value.chars().collect();
    let mut result = String::new();
    let mut at = 0;
    while at < letters.len() {
        let found = letters.get(at..at + wanted.len());
        if !found.is_some_and(|found| found.iter().map(|&c| lower(c)).eq(wanted.iter().copied())) {
            result.push(letters[at]);
            at += 1;
            continue;
        }
        at += wanted.len();
        if whole {
            return to.to_owned() + &letters[at..].iter().collect::<String>();
        }
        result += to;
    }
    result
}

/// Removes the quotes that surround a text.
pub fn unquoted(text: &str) -> &str {
    let text = text.strip_prefix('"').unwrap_or(text);
    text.strip_suffix('"').unwrap_or(text)
}

/// Replaces `%i` and `%~nxi` with the value of that letter. The last one in the list is that of the
/// innermost `for`.
pub fn letters(text: &str, variables: &[(char, String)]) -> String {
    let get = |name: char| {
        let found = variables.iter().rev().find(|(other, _)| *other == name);
        found.map(|(_, value)| value.as_str())
    };
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        result += before;
        let mut next = after.chars();
        let first = next.next();
        if let Some(value) = first.and_then(get) {
            result += value;
            rest = next.as_str();
        } else if let Some((value, left)) = modified(after, &|name, _| get(name)) {
            result += &value;
            rest = left;
        } else {
            result.push('%');
            rest = after;
        }
    }
    result + rest
}

/// `~nxi`: returns the value and what is left after it. `get` is also told whether there are
/// modifiers besides `~`.
fn modified<'a, 'b>(
    text: &'a str,
    get: &impl Fn(char, bool) -> Option<&'b str>,
) -> Option<(String, &'a str)> {
    let text = text.strip_prefix('~')?;
    let is_modifier = |c: char| "fdpnxsatz".contains(c.to_ascii_lowercase());
    let count = text.chars().take_while(|&c| is_modifier(c)).count();
    // `~dp$PATH:i` searches for the file in the folders of that variable.
    if let Some(after) = text[count..].strip_prefix('$') {
        let (path, after) = after.split_once(':')?;
        let mut left = after.chars();
        let value = unquoted(get(left.next()?, false)?);
        let folders = words::variable(path);
        let found = folders.split(';').filter(|folder| !folder.is_empty());
        let found = found.map(|folder| Path::new(folder).join(value));
        let found = found.into_iter().find(|path| path.is_file());
        let found = found.map(|path| path.display().to_string());
        let modifiers = if count == 0 { "f" } else { &text[..count] };
        let value = found.map_or(String::new(), |path| describe(&path, modifiers));
        return Some((value, left.as_str()));
    }
    // The letter can also be that of a modifier: the last one that exists is used.
    (0..=count).rev().find_map(|count| {
        let mut left = text[count..].chars();
        let value = unquoted(get(left.next()?, count > 0)?);
        Some((describe(value, &text[..count]), left.as_str()))
    })
}

/// The parts of a path that the modifiers ask for.
fn describe(value: &str, modifiers: &str) -> String {
    if modifiers.is_empty() || value.is_empty() {
        return value.to_owned();
    }
    let modifiers = modifiers.to_ascii_lowercase();
    let has = |c: char| modifiers.contains(c);
    let path = real_case(&words::full(value));
    let (drive, rest) = path.split_at(path.find(':').map_or(0, |place| place + 1));
    let (folder, name) = rest.split_at(rest.rfind('\\').map_or(0, |place| place + 1));
    let (stem, extension) = name.split_at(name.rfind('.').unwrap_or(name.len()));
    let mut parts = Vec::new();
    let data = std::fs::metadata(&path).ok();
    if has('a') {
        const LETTERS: [(char, u32); 9] = [
            ('d', 0x10),
            ('r', 1),
            ('a', 0x20),
            ('h', 2),
            ('s', 4),
            ('c', 0x800),
            ('o', 0x1000),
            ('t', 0x100),
            ('l', 0x400),
        ];
        let bits = data.as_ref().map(|data| data.file_attributes());
        parts.extend(bits.map(|bits| {
            let letter = |(letter, bit): (char, u32)| if bits & bit != 0 { letter } else { '-' };
            LETTERS.map(letter).iter().collect::<String>() + "--"
        }));
    }
    if has('t') {
        let time = data.as_ref().map(|data| data.last_write_time());
        parts.extend(time.map(|time| ordenes::folders::date(time).replace("  ", " ")));
    }
    if has('z') {
        parts.extend(data.as_ref().map(|data| data.len().to_string()));
    }
    // There are no short names here: the one requested with `s` is the long one.
    let everything = has('f') || has('s') && !"dpnx".chars().any(has);
    let mut shown = String::new();
    for (option, part) in [('d', drive), ('p', folder), ('n', stem), ('x', extension)] {
        if everything || has(option) {
            shown += part;
        }
    }
    if !shown.is_empty() {
        parts.push(shown);
    }
    parts.join(" ")
}
