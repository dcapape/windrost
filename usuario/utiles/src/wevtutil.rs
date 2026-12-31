//! `wevtutil`, which shows and changes the event log, and `eventcreate`, which writes in it. The
//! options and what they write are those of Windows.

use ordenes::events::messages::{self, level_text, publishers, task_text};
use ordenes::events::query::Query;
use ordenes::events::{
    self, APPLICATION, CHANNEL_NOT_FOUND, CLASSIC, CLASSIC_KEY, Event, INVALID_QUERY, Info, SYSTEM,
    Walk, export, level, load, write_time,
};
use ordenes::manager::Answer;
use ordenes::registry::{DWORD, EXPAND_SZ, Path, WRITE, text_data};
use ordenes::{Failure, Result, failure, language, say};

fn words(code: u32) -> String {
    match code {
        CHANNEL_NOT_FOUND => "The specified channel could not be found.".into(),
        INVALID_QUERY => "The specified query is invalid.".into(),
        1500 => "The event log file is corrupted.".into(),
        15002 => "The publisher metadata cannot be found in the resource.".into(),
        other => crate::sc::words(other),
    }
}

fn because<'a>(what: &'a str) -> impl Fn(u32) -> Failure + 'a {
    move |code| failure(code as u8, format!("{what} {}", words(code)))
}

fn wrong(argument: &str) -> Failure {
    failure(
        87,
        format!(
            "Invalid option {argument}. Option is not supported or not specified properly.\r\n\
             The parameter is incorrect."
        ),
    )
}

/// The options, `/name:value`, by their short names, and the rest.
struct Options {
    options: Vec<(&'static str, String)>,
    rest: Vec<String>,
}

impl Options {
    /// `known` are the short and the long name of each one.
    fn read(arguments: &[String], known: &[(&'static str, &str)]) -> Result<Self> {
        let (mut options, mut rest) = (Vec::new(), Vec::new());
        for argument in arguments {
            let Some(option) = argument.strip_prefix(['/', '-']) else {
                rest.push(argument.clone());
                continue;
            };
            let (name, value) = option.split_once(':').ok_or_else(|| wrong(argument))?;
            let name = name.to_lowercase();
            // Other computers.
            if ["r", "u", "p", "a", "remote", "username", "password"].contains(&name.as_str()) {
                return Err(failure(50, "The request is not supported."));
            }
            let found = known
                .iter()
                .find(|(short, long)| name == *short || name == *long);
            let (short, _) = found.ok_or_else(|| wrong(argument))?;
            options.push((*short, value.to_owned()));
        }
        Ok(Self { options, rest })
    }

    fn get(&self, name: &str) -> Option<&str> {
        let found = self.options.iter().find(|(own, _)| *own == name);
        found.map(|(_, value)| value.as_str())
    }

    fn flag(&self, name: &str) -> Result<Option<bool>> {
        match self.get(name).map(str::to_lowercase).as_deref() {
            None => Ok(None),
            Some("true" | "t" | "1") => Ok(Some(true)),
            Some("false" | "f" | "0") => Ok(Some(false)),
            Some(other) => Err(wrong(&format!("{name}:{other}"))),
        }
    }

    fn number(&self, name: &str) -> Result<Option<u64>> {
        let text = self.get(name);
        text.map(|text| text.parse().map_err(|_| wrong(&format!("{name}:{text}"))))
            .transpose()
    }

    fn one(&self) -> Result<&str> {
        match &self.rest[..] {
            [one] => Ok(one),
            [] => Err(failure(87, "The parameter is incorrect.")),
            [_, second, ..] => Err(wrong(second)),
        }
    }
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let Some((order, rest)) = arguments.split_first() else {
        ordenes::help::show("wevtutil");
        return Ok(0);
    };
    match order.to_lowercase().as_str() {
        "el" | "enum-logs" => {
            let mut all = events::channels().map_err(because("Failed to list the logs."))?;
            all.sort_by_key(|name| name.to_lowercase());
            all.iter().for_each(|name| say!("{name}"));
        }
        "gl" | "get-log" => configuration(rest)?,
        "sl" | "set-log" => change(rest)?,
        "ep" | "enum-publishers" => {
            let mut names: Vec<_> = publishers().into_iter().map(|one| one.0).collect();
            names.sort();
            names.dedup();
            names.iter().for_each(|name| say!("{name}"));
        }
        "gp" | "get-publisher" => publisher(rest)?,
        "qe" | "query-events" => query(rest)?,
        "gli" | "get-log-info" => information(rest)?,
        "epl" | "export-log" => save(rest)?,
        "cl" | "clear-log" => {
            let options = Options::read(rest, &[("bu", "backup")])?;
            let name = options.one()?;
            let failed = because("Failed to clear log.");
            if let Some(path) = options.get("bu") {
                let mut walk = walk(name, "", false, false).map_err(&failed)?;
                export(&mut walk, path, false).map_err(&failed)?;
            }
            events::clear(name).map_err(&failed)?;
        }
        "im" | "install-manifest" | "um" | "uninstall-manifest" | "al" | "archive-log" => {
            return Err(failure(50, "The request is not supported."));
        }
        _ => return Err(wrong(order)),
    }
    Ok(0)
}

fn walk(path: &str, text: &str, is_file: bool, is_backwards: bool) -> Answer<Walk> {
    let query = Query::parse(path, text).ok_or(INVALID_QUERY)?;
    match is_file {
        true => Ok(Walk::of(load(path)?, query, is_backwards)),
        false => Walk::new(query, is_backwards),
    }
}

fn configuration(arguments: &[String]) -> Result {
    let options = Options::read(arguments, &[("f", "format")])?;
    let name = options.one()?;
    let failed = "Failed to read configuration for log.";
    let info = events::info(name).map_err(because(failed))?;
    let (is_classic, is_xml) = (info.is_classic, is_xml(&options)?);
    let kind = if is_classic { "Admin" } else { "Operational" };
    let group = match name.eq_ignore_ascii_case(SYSTEM) {
        true => "System",
        false => "Application",
    };
    let (file, largest) = (&info.file, info.largest);
    if is_xml {
        say!(
            "<channel name=\"{name}\" enabled=\"{}\" type=\"{kind}\" isolation=\"{group}\">\r\n  \
             <logging>\r\n    <logFileName>{file}</logFileName>\r\n    \
             <retention>false</retention>\r\n    <autoBackup>false</autoBackup>\r\n    \
             <maxSize>{largest}</maxSize>\r\n  </logging>\r\n</channel>",
            info.is_enabled
        );
        return Ok(());
    }
    say!(
        "name: {name}\r\nenabled: {}\r\ntype: {kind}",
        info.is_enabled
    );
    say!("owningPublisher: \r\nisolation: {group}\r\nlogging:");
    say!("  logFileName: {file}\r\n  retention: false\r\n  autoBackup: false");
    say!("  maxSize: {largest}");
    Ok(())
}

fn is_xml(options: &Options) -> Result<bool> {
    match options.get("f").map(str::to_lowercase).as_deref() {
        None | Some("text") => Ok(false),
        Some("xml") => Ok(true),
        Some(other) => Err(wrong(&format!("f:{other}"))),
    }
}

fn change(arguments: &[String]) -> Result {
    let known = [
        ("e", "enabled"),
        ("ms", "maxsize"),
        ("rt", "retention"),
        ("ab", "autobackup"),
    ];
    let options = Options::read(arguments, &known)?;
    let failed = because("Failed to save configuration or activate log.");
    // The oldest ones always go.
    if options.flag("rt")? == Some(true) || options.flag("ab")? == Some(true) {
        return Err(failure(50, "The request is not supported."));
    }
    let (is_enabled, largest) = (options.flag("e")?, options.number("ms")?);
    events::change(options.one()?, is_enabled, largest).map_err(failed)
}

fn publisher(arguments: &[String]) -> Result {
    let known = [("ge", "getevents"), ("gm", "getmessage"), ("f", "format")];
    let options = Options::read(arguments, &known)?;
    let name = options.one()?;
    let all = publishers();
    let own = all.iter().filter(|(own, _)| own.eq_ignore_ascii_case(name));
    let own: Vec<_> = own.collect();
    let Some((name, _)) = own.first() else {
        return Err(because("Failed to open publisher metadata.")(15002));
    };
    say!("name: {name}\r\nguid: 00000000-0000-0000-0000-000000000000");
    say!("helpLink: ");
    let files = own
        .iter()
        .flat_map(|one| messages::files_of(&one.1, &one.0));
    say!("messageFileName: {}", files.collect::<Vec<_>>().join(";"));
    say!("channels:");
    for (_, channel) in own {
        say!("  channel:\r\n    name: {channel}");
    }
    Ok(())
}

fn information(arguments: &[String]) -> Result {
    let options = Options::read(arguments, &[("lf", "logfile")])?;
    let name = options.one()?;
    let failed = because("Failed to get log status information.");
    let info = match options.flag("lf")? {
        Some(true) => {
            let all = load(name).map_err(&failed)?;
            Info {
                count: all.len() as u64,
                oldest: all.first().map_or(0, |event| event.record),
                size: std::fs::metadata(name).map_or(0, |data| data.len()),
                ..Info::default()
            }
        }
        _ => events::info(name).map_err(&failed)?,
    };
    if info.created != 0 {
        say!("creationTime: {}", write_time(info.created));
        say!("lastAccessTime: {}", write_time(info.written));
        say!("lastWriteTime: {}", write_time(info.written));
    }
    say!("fileSize: {}\r\nattributes: 32", info.size);
    say!("numberOfLogRecords: {}", info.count);
    if info.count > 0 {
        say!("oldestRecordNumber: {}", info.oldest);
    }
    Ok(())
}

const QUERY_OPTIONS: [(&str, &str); 9] = [
    ("lf", "logfile"),
    ("sq", "structuredquery"),
    ("q", "query"),
    ("rd", "reversedirection"),
    ("f", "format"),
    ("l", "locale"),
    ("c", "count"),
    ("e", "element"),
    ("ow", "overwrite"),
];

fn walk_of(options: &Options, path: &str) -> Result<Walk> {
    let failed = because("Failed to read events.");
    let text;
    let query = match options.flag("sq")? {
        // The path is that of a file with the query.
        Some(true) => {
            let data = std::fs::read(path).map_err(|error| ordenes::line::explain(&error))?;
            text = ordenes::pages::decode(&data).into_owned();
            &text
        }
        _ => options.get("q").unwrap_or_default(),
    };
    let is_file = options.flag("lf")?.unwrap_or(false);
    let is_backwards = options.flag("rd")?.unwrap_or(false);
    walk(path, query, is_file, is_backwards).map_err(failed)
}

fn query(arguments: &[String]) -> Result {
    let options = Options::read(arguments, &QUERY_OPTIONS)?;
    let failed = because("Failed to read events.");
    let mut walk = walk_of(&options, options.one()?)?;
    let format = options.get("f").unwrap_or("XML").to_lowercase();
    if !["xml", "text", "renderedxml"].contains(&format.as_str()) {
        return Err(wrong(&format!("f:{format}")));
    }
    let most = options.number("c")?.unwrap_or(u64::MAX);
    // It is always written in English, whatever the language of the machine is.
    language::use_english();
    if let Some(name) = options.get("e") {
        say!("<{name}>");
    }
    for number in 0..most {
        let Some(event) = walk.take().map_err(&failed)? else {
            break;
        };
        match format.as_str() {
            "text" => as_text(number, &event),
            "xml" => say!("{}", event.xml()),
            _ => say!("{}", event.rendered_xml()),
        }
    }
    if let Some(name) = options.get("e") {
        say!("</{name}>");
    }
    Ok(())
}

fn as_text(number: u64, event: &Event) {
    let or_none = |text: &str| match text.is_empty() {
        true => "N/A".to_owned(),
        false => text.to_owned(),
    };
    let user = match event.user.as_str() {
        "" => "N/A".into(),
        user => ordenes::registry::account(user),
    };
    say!("Event[{number}]:\r\n  Log Name: {}", event.channel);
    say!(
        "  Source: {}\r\n  Date: {}",
        event.provider,
        write_time(event.time)
    );
    say!(
        "  Event ID: {}\r\n  Task: {}",
        event.id,
        or_none(task_text(event))
    );
    say!("  Level: {}\r\n  Opcode: Info", level_text(event));
    let keyword = if event.is_classic() { "Classic" } else { "N/A" };
    say!("  Keyword: {keyword}\r\n  User: {}", or_none(&event.user));
    say!("  User Name: {user}\r\n  Computer: {}", event.computer);
    say!("  Description: \r\n{}\r\n", messages::text_or_data(event));
}

fn save(arguments: &[String]) -> Result {
    let options = Options::read(arguments, &QUERY_OPTIONS)?;
    let [path, target] = &options.rest[..] else {
        return Err(failure(87, "The parameter is incorrect."));
    };
    let is_replaced = options.flag("ow")?.unwrap_or(false);
    let mut walk = walk_of(&options, path)?;
    let saved = export(&mut walk, target, is_replaced);
    saved.map_err(because("Failed to export log."))
}

// --- `eventcreate` ---

pub fn create(arguments: &[String]) -> Result<u8> {
    let error = |text: &str| failure(1, format!("ERROR: {text}"));
    let usage = "Type \"EVENTCREATE /?\" for usage.";
    let (mut log, mut source, mut kind, mut id, mut text) = (None, None, None, None, None);
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        let target = match argument.to_lowercase().as_str() {
            "/l" => &mut log,
            "/so" => &mut source,
            "/t" => &mut kind,
            "/id" => &mut id,
            "/d" => &mut text,
            "/s" | "/u" | "/p" => return Err(error("The request is not supported.")),
            _ => {
                let text = format!("Invalid argument/option - '{argument}'.\r\n{usage}");
                return Err(error(&text));
            }
        };
        let value = rest.next().ok_or_else(|| {
            error(&format!(
                "Invalid syntax. Value expected for '{argument}'.\r\n{usage}"
            ))
        })?;
        *target = Some(value.as_str());
    }
    let missing = |name: &str| {
        error(&format!(
            "Invalid syntax. Mandatory option '{name}' is missing.\r\n{usage}"
        ))
    };
    let kind = kind.ok_or_else(|| missing("T"))?.to_uppercase();
    let id: u16 = id
        .ok_or_else(|| missing("ID"))?
        .parse()
        .ok()
        .filter(|id| (1..=1000).contains(id))
        .ok_or_else(|| error("Invalid value for /ID option. It must be between 1 and 1000."))?;
    let text = text.ok_or_else(|| missing("D"))?;
    let (level, keywords) = match kind.as_str() {
        "SUCCESS" | "INFORMATION" => (level::INFORMATION, 0),
        "WARNING" => (level::WARNING, 0),
        "ERROR" => (level::ERROR, 0),
        _ => return Err(error("Invalid value for /T option.")),
    };
    let channel = match log.unwrap_or(APPLICATION).to_uppercase().as_str() {
        "APPLICATION" => APPLICATION,
        "SYSTEM" => SYSTEM,
        _ => return Err(error("The log name specified is invalid.")),
    };
    let source = source.unwrap_or("EventCreate");
    // One that something else has already made is not touched.
    let others = publishers();
    let other = others
        .iter()
        .find(|(own, _)| own.eq_ignore_ascii_case(source));
    match other {
        Some((own, log)) => {
            let files = messages::files_of(log, own);
            let is_own = |file: &String| file.to_lowercase().ends_with("eventcreate.exe");
            if log != channel || !files.iter().any(is_own) {
                return Err(error(
                    "Source parameter is used to identify custom applications/scripts only \
                     (not installed applications).",
                ));
            }
        }
        None => {
            let own = |code| error(&words(code));
            let key = Path::parse(CLASSIC_KEY).ok_or_else(|| own(87))?;
            let (key, _) = key
                .child(channel)
                .child(source)
                .create(WRITE)
                .map_err(own)?;
            let file = r"%SystemRoot%\System32\EventCreate.exe";
            key.set("EventMessageFile", EXPAND_SZ, &text_data(file))
                .map_err(own)?;
            key.set("CustomSource", DWORD, &1_u32.to_le_bytes())
                .map_err(own)?;
            key.set("TypesSupported", DWORD, &7_u32.to_le_bytes())
                .map_err(own)?;
        }
    }
    let event = Event {
        provider: source.into(),
        channel: channel.into(),
        id,
        level,
        keywords: CLASSIC | keywords,
        user: ordenes::tasks::user_sid().into(),
        data: vec![(String::new(), text.into())],
        ..Event::default()
    };
    events::write(&event).map_err(|code| error(&words(code)))?;
    say!(
        "\r\nSUCCESS: An event of type '{kind}' was created in the '{channel}' log with '{source}' as the source."
    );
    Ok(0)
}
