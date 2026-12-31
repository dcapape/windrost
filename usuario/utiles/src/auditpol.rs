//! `auditpol`: says what is noted in the security log, and changes it. What can be chosen is what
//! is done with the files and with the keys; for the rest it says what windrost does, and it is an error
//! to ask for something else.

use comun::audit::{CATEGORIES, FAILURE, KEYS, Noted, SUCCESS, Subcategory};
use comun::service::operation as what;
use ordenes::line::Output;
use ordenes::manager::{Parts, Reader, ask};
use ordenes::{Failure, Result, ask_letter, elevation, failure, help, say};
use std::fs;

/// What is chosen: for the files and for the keys.
type Policy = [u32; 2];

const DONE: &str = "The command was successfully executed.";
const HEADER: &str = "Machine Name,Policy Target,Subcategory,Subcategory GUID,Inclusion \
                      Setting,Exclusion Setting,Setting Value";

fn wrong() -> Failure {
    failure(
        87,
        "Error 0x00000057 occurred:\r\nThe parameter is incorrect.",
    )
}

fn failed(code: u32) -> Failure {
    let text = crate::sc::words(code);
    failure(1, format!("Error 0x{code:08X} occurred:\r\n{text}"))
}

fn read() -> Result<Policy> {
    let answer = ask(what::AUDIT_POLICY, Parts::default().text("")).map_err(failed)?;
    let mut reader = Reader(&answer);
    let mut next = || reader.small().map_err(failed);
    Ok([next()?, next()?])
}

fn write(new: Policy) -> Result {
    let parts = Parts::default().text("").number(new[0]).number(new[1]);
    ask(what::SET_AUDIT_POLICY, parts).map(drop).map_err(failed)
}

fn guid(number: u8) -> String {
    format!("{{0CCE92{number:02X}-69AE-11D9-BED3-505054503030}}")
}

fn category_guid(at: usize) -> String {
    format!("{{6997984{at:X}-797A-11D9-BED3-505054503030}}")
}

fn place(name: &str) -> usize {
    usize::from(name == KEYS)
}

fn setting(one: &Subcategory, policy: Policy) -> u32 {
    match one.noted {
        Noted::Never => 0,
        Noted::Always(bits) => bits,
        Noted::Chosen(name) => policy[place(name)],
    }
}

fn words(bits: u32) -> &'static str {
    match (bits & SUCCESS != 0, bits & FAILURE != 0) {
        (false, false) => "No Auditing",
        (true, false) => "Success",
        (false, true) => "Failure",
        (true, true) => "Success and Failure",
    }
}

/// Its name or its GUID, with or without braces.
fn is_called(text: &str, name: &str, guid: &str) -> bool {
    let bare = |guid: &str| guid.trim_matches(['{', '}']).to_uppercase();
    text.eq_ignore_ascii_case(name) || bare(text) == bare(guid)
}

/// The chosen ones, each one with the place of its category.
#[derive(Default)]
struct Chosen(Vec<(usize, &'static Subcategory)>);

impl Chosen {
    /// `*` is all of them, and several go with commas between them.
    fn add(&mut self, text: &str, is_category: bool) -> Result {
        for text in text.split(',').map(str::trim) {
            let mut found = false;
            for (at, category) in CATEGORIES.iter().enumerate() {
                let fits = text == "*" || is_called(text, category.name, &category_guid(at));
                let all = category.all.iter();
                let all = all.filter(|one| match is_category {
                    true => fits,
                    false => text == "*" || is_called(text, one.name, &guid(one.number)),
                });
                for one in all {
                    found = true;
                    if self.0.iter().all(|(_, known)| known.number != one.number) {
                        self.0.push((at, one));
                    }
                }
            }
            if !found {
                return Err(wrong());
            }
        }
        Ok(())
    }
}

/// What the arguments say, with their names in lowercase.
struct Options(Vec<(String, Option<String>)>);

impl Options {
    fn parse(arguments: &[String], known: &[&str]) -> Result<Self> {
        let mut all = Vec::new();
        for argument in arguments {
            let argument = argument.strip_prefix(['/', '-']).ok_or_else(wrong)?;
            let (name, value) = match argument.split_once(':') {
                Some((name, value)) => (name, Some(value.trim_matches('"').to_owned())),
                None => (argument, None),
            };
            let name = name.to_lowercase();
            if !known.contains(&name.as_str()) {
                return Err(wrong());
            }
            all.push((name, value));
        }
        Ok(Self(all))
    }

    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|one| one.0 == name)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.0.iter().find(|one| one.0 == name)?.1.as_deref()
    }

    fn chosen(&self) -> Result<Chosen> {
        let mut chosen = Chosen::default();
        for (name, value) in &self.0 {
            if name == "category" || name == "subcategory" {
                chosen.add(value.as_deref().ok_or_else(wrong)?, name == "category")?;
            }
        }
        match chosen.0.is_empty() {
            true => Err(wrong()),
            false => Ok(chosen),
        }
    }
}

fn row(one: &Subcategory, bits: u32) -> String {
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WINDROST".into());
    let (name, guid) = (one.name, guid(one.number));
    format!("{computer},System,{name},{guid},{},,{bits}", words(bits))
}

fn get(arguments: &[String]) -> Result<u8> {
    let options = Options::parse(arguments, &["category", "subcategory", "r"])?;
    let chosen = options.chosen()?;
    let policy = read()?;
    let mut output = Output::new();
    if options.has("r") {
        // This one does not say the number, which is only for the copies.
        let short = |line: &str| line.rsplit_once(',').map_or("", |parts| parts.0).to_owned();
        output.line(&short(HEADER));
        for (_, one) in &chosen.0 {
            output.line(&short(&row(one, setting(one, policy))));
        }
        return Ok(0);
    }
    output.line("System audit policy");
    output.line(&format!("{:<42}Setting", "Category/Subcategory"));
    let mut last = None;
    for (at, one) in &chosen.0 {
        if last.replace(at) != Some(at) {
            output.line(CATEGORIES[*at].name);
        }
        let state = words(setting(one, policy));
        output.line(&format!("  {:<40}{state}", one.name));
    }
    Ok(0)
}

fn set(arguments: &[String]) -> Result<u8> {
    let known = ["category", "subcategory", "success", "failure"];
    let options = Options::parse(arguments, &known)?;
    let chosen = options.chosen()?;
    let wanted = |name: &str| match options.value(name).map(str::to_lowercase).as_deref() {
        Some("enable") => Ok(Some(true)),
        Some("disable") => Ok(Some(false)),
        None if !options.has(name) => Ok(None),
        _ => Err(wrong()),
    };
    // Without any of the two, it is that of what goes well.
    let (success, failure_too) = match (wanted("success")?, wanted("failure")?) {
        (None, None) => (Some(true), None),
        both => both,
    };
    let mut new = read()?;
    for (_, one) in &chosen.0 {
        let old = setting(one, new);
        let put = |bits: u32, bit: u32, wanted: Option<bool>| match wanted {
            Some(true) => bits | bit,
            Some(false) => bits & !bit,
            None => bits,
        };
        let bits = put(put(old, SUCCESS, success), FAILURE, failure_too);
        match one.noted {
            Noted::Chosen(name) => new[place(name)] = bits,
            _ if bits == old => {}
            _ => {
                return Err(failure(
                    50,
                    format!(
                        "Error 0x00000032 occurred:\r\nThe request is not supported: windrost \
                         always leaves \"{}\" at \"{}\". Nothing has been changed.",
                        one.name,
                        words(old)
                    ),
                ));
            }
        }
    }
    write(new)?;
    say!("{DONE}");
    Ok(0)
}

fn list(arguments: &[String]) -> Result<u8> {
    let options = Options::parse(arguments, &["category", "subcategory", "v"])?;
    let is_long = options.has("v");
    let mut output = Output::new();
    let mut line = |name: &str, guid: String| match is_long {
        true => output.line(&format!("{name:<42}{guid}")),
        false => output.line(name),
    };
    if options.has("subcategory") {
        let mut chosen = Chosen::default();
        chosen.add(options.value("subcategory").unwrap_or("*"), true)?;
        line("Category/Subcategory", "GUID".into());
        let mut last = None;
        for (at, one) in chosen.0 {
            if last.replace(at) != Some(at) {
                line(CATEGORIES[at].name, category_guid(at));
            }
            line(&format!("  {}", one.name), guid(one.number));
        }
        return Ok(0);
    }
    if !options.has("category") {
        return Err(wrong());
    }
    line("Category/Subcategory", "GUID".into());
    for (at, category) in CATEGORIES.iter().enumerate() {
        line(category.name, category_guid(at));
    }
    Ok(0)
}

fn clear(arguments: &[String]) -> Result<u8> {
    let options = Options::parse(arguments, &["y"])?;
    let question = "Are you sure (Press N to cancel or any other key to continue)? ";
    if !options.has("y") && ask_letter(question) == 'N' {
        return Ok(0);
    }
    write([0; 2])?;
    say!("{DONE}");
    Ok(0)
}

fn backup(arguments: &[String]) -> Result<u8> {
    let options = Options::parse(arguments, &["file"])?;
    let file = options.value("file").ok_or_else(wrong)?;
    let policy = read()?;
    let all = CATEGORIES.iter().flat_map(|category| category.all);
    let rows = all.map(|one| row(one, setting(one, policy)));
    let lines: Vec<String> = [HEADER.to_owned()].into_iter().chain(rows).collect();
    fs::write(file, lines.join("\r\n") + "\r\n")?;
    say!("{DONE}");
    Ok(0)
}

/// The number of each subcategory in a copy, which may be of Windows.
fn parse_copy(text: &str) -> Option<Vec<(&'static Subcategory, u32)>> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines();
    // Only the first columns have to be there: the language of the computer changes their names.
    let columns = lines.next()?.split(',').count();
    let all = || CATEGORIES.iter().flat_map(|category| category.all);
    let mut found = Vec::new();
    for line in lines.filter(|line| !line.trim().is_empty()) {
        let cells: Vec<&str> = line.split(',').map(str::trim).collect();
        if cells.len() != columns || columns < 5 {
            return None;
        }
        let one = all().find(|one| is_called(cells[3], one.name, &guid(one.number)));
        // The rest are options that windrost does not have, and that nobody sets.
        let Some(one) = one else { continue };
        let bits: u32 = cells.last()?.parse().ok()?;
        found.push((one, bits & (SUCCESS | FAILURE)));
    }
    (!found.is_empty()).then_some(found)
}

fn restore(arguments: &[String]) -> Result<u8> {
    let options = Options::parse(arguments, &["file"])?;
    let file = options.value("file").ok_or_else(wrong)?;
    let text = read_text(file)?;
    let copy = parse_copy(&text).ok_or_else(|| failed(13))?;
    let mut new = read()?;
    let mut left = Vec::new();
    for (one, bits) in copy {
        match one.noted {
            Noted::Chosen(name) => new[place(name)] = bits,
            _ if setting(one, new) == bits => {}
            _ => left.push(one.name),
        }
    }
    write(new)?;
    if left.is_empty() {
        say!("{DONE}");
        return Ok(0);
    }
    say!("Only what windrost can audit has been restored. These have been left as they were:");
    for name in left {
        say!("  {name}");
    }
    Ok(1)
}

/// The copies of Windows are in UTF-16 or in the letters of the system.
fn read_text(file: &str) -> Result<String> {
    let data = fs::read(file)?;
    Ok(match data.strip_prefix(&[0xFF, 0xFE]) {
        Some(rest) => {
            let units = rest.as_chunks::<2>().0;
            let units: Vec<u16> = units.iter().map(|two| u16::from_le_bytes(*two)).collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(&data).into_owned(),
    })
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let Some((first, rest)) = arguments.split_first() else {
        help::show("auditpol");
        return Ok(1);
    };
    let order = first.to_lowercase();
    let order = order.strip_prefix(['/', '-']).unwrap_or(&order);
    if order == "list" {
        return list(rest);
    }
    let act = match order {
        "get" => get,
        "set" => set,
        "clear" => clear,
        "backup" => backup,
        "restore" => restore,
        "remove" | "resourcesacl" => {
            return Err(failure(
                50,
                "Error 0x00000032 occurred:\r\nThe request is not supported: windrost only has \
                 the policy of the whole system.",
            ));
        }
        _ => return Err(wrong()),
    };
    elevation::need()?;
    act(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen() {
        let mut chosen = Chosen::default();
        assert!(chosen.add("file system,Registry", false).is_ok());
        assert!(
            chosen
                .add("{0cce921d-69ae-11d9-bed3-505054503030}", false)
                .is_ok()
        );
        assert_eq!(chosen.0.len(), 2);
        assert!(chosen.add("object access", true).is_ok());
        assert_eq!(chosen.0.len(), 14);
        assert!(chosen.add("nothing", true).is_err());
    }

    #[test]
    fn copies() {
        let all = CATEGORIES.iter().flat_map(|category| category.all);
        let rows: Vec<String> = all.map(|one| row(one, 3)).collect();
        let copy = parse_copy(&format!("{HEADER}\r\n{}\r\n", rows.join("\r\n"))).unwrap();
        assert_eq!(copy.len(), rows.len());
        assert!(copy.iter().all(|(_, bits)| *bits == 3));
        assert!(parse_copy("hello").is_none());
    }
}
