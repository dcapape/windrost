//! The manifests that a program has loaded: the XML with which a provider describes its events.

use crate::Guid;
use crate::format::Map;
use crate::schema::{
    Amount, Descriptor, Kind, Property, Schema, source, usual_level, usual_opcode, usual_output,
};
use comun::mof::{input, output};
use ordenes::tasks::xml::Node;
use std::collections::HashMap;

/// One of the names that the numbers of an event have.
#[derive(Clone)]
pub struct Name {
    pub name: String,
    pub value: u64,
    pub message: Option<String>,
}

impl Name {
    /// What it is called: the text for people, if there is one.
    fn shown(&self) -> String {
        self.message.as_ref().unwrap_or(&self.name).clone()
    }
}

struct Task {
    name: Name,
    opcodes: Vec<Name>,
}

struct Template {
    properties: Vec<Property>,
    top: usize,
}

struct Event {
    descriptor: Descriptor,
    template: Option<String>,
    message: Option<String>,
}

pub struct Provider {
    pub guid: Guid,
    pub name: String,
    message: Option<String>,
    levels: Vec<Name>,
    opcodes: Vec<Name>,
    tasks: Vec<Task>,
    keywords: Vec<Name>,
    channels: Vec<Name>,
    maps: HashMap<String, Map>,
    templates: HashMap<String, Template>,
    events: Vec<Event>,
    pub has_filters: bool,
}

/// `win:` and the like.
fn plain(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn number(text: &str) -> Option<u64> {
    let text = text.trim();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(digits) => u64::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

fn guid(text: &str) -> Option<Guid> {
    let digits: String = text.chars().filter(|one| !"{}-".contains(*one)).collect();
    let value = u128::from_str_radix(&digits, 16).ok()?;
    if digits.len() != 32 {
        return None;
    }
    let mut bytes = value.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    Some(bytes)
}

/// How each type is called, and its number.
const INPUTS: [(&str, u16); 24] = [
    ("UnicodeString", input::UNICODE_STRING),
    ("AnsiString", input::ANSI_STRING),
    ("Int8", input::INT8),
    ("UInt8", input::UINT8),
    ("Int16", input::INT16),
    ("UInt16", input::UINT16),
    ("Int32", input::INT32),
    ("UInt32", input::UINT32),
    ("Int64", input::INT64),
    ("UInt64", input::UINT64),
    ("Float", input::FLOAT),
    ("Double", input::DOUBLE),
    ("Boolean", input::BOOLEAN),
    ("Binary", input::BINARY),
    ("GUID", input::GUID),
    ("Pointer", input::POINTER),
    ("FILETIME", input::FILE_TIME),
    ("SYSTEMTIME", input::SYSTEM_TIME),
    ("SID", input::SID),
    ("HexInt32", input::HEX32),
    ("HexInt64", input::HEX64),
    ("CountedUnicodeString", input::MANIFEST_COUNTED_STRING),
    ("CountedAnsiString", input::MANIFEST_COUNTED_ANSI_STRING),
    ("CountedBinary", input::MANIFEST_COUNTED_BINARY),
];

const OUTPUTS: [(&str, u16); 36] = [
    ("string", output::STRING),
    ("dateTime", output::DATE_TIME),
    ("byte", output::BYTE),
    ("unsignedByte", output::UNSIGNED_BYTE),
    ("short", output::SHORT),
    ("unsignedShort", output::UNSIGNED_SHORT),
    ("int", output::INT),
    ("unsignedInt", output::UNSIGNED_INT),
    ("long", output::LONG),
    ("unsignedLong", output::UNSIGNED_LONG),
    ("float", output::FLOAT),
    ("double", output::DOUBLE),
    ("boolean", output::BOOLEAN),
    ("GUID", output::GUID),
    ("hexBinary", output::HEX_BINARY),
    ("HexInt8", output::HEX8),
    ("HexInt16", output::HEX16),
    ("HexInt32", output::HEX32),
    ("HexInt64", output::HEX64),
    ("PID", output::PID),
    ("TID", output::TID),
    ("Port", output::PORT),
    ("IPv4", output::IPV4),
    ("IPv6", output::IPV6),
    ("SocketAddress", output::SOCKET_ADDRESS),
    ("CIMDateTime", output::CIM_DATE_TIME),
    ("ETWTIME", output::ETW_TIME),
    ("Xml", output::XML),
    ("ErrorCode", output::ERROR_CODE),
    ("Win32Error", output::WIN32_ERROR),
    ("NTSTATUS", output::NT_STATUS),
    ("HResult", output::HRESULT),
    ("DateTimeCultureInsensitive", output::PLAIN_DATE_TIME),
    ("Json", output::JSON),
    ("Utf8", output::UTF8),
    ("Pkcs7WithTypeInfo", output::PKCS7),
];

fn known(list: &[(&str, u16)], name: &str) -> Option<u16> {
    let name = plain(name);
    let found = list.iter().find(|one| one.0.eq_ignore_ascii_case(name))?;
    Some(found.1)
}

/// The texts of the manifest: `$(string.name)`.
struct Texts<'a>(HashMap<&'a str, &'a str>);

impl<'a> Texts<'a> {
    /// Those of the language of the user, or else of English, or else the first ones.
    fn new(root: &'a Node) -> Self {
        let all = root.child("localization").map(|one| &one.children[..]);
        let all = all.unwrap_or(&[]);
        let own = user_language();
        let is_like = |one: &&Node, wanted: &str| {
            let culture = one.attribute("culture").unwrap_or("").to_lowercase();
            culture == wanted || culture.split('-').next() == wanted.split('-').next()
        };
        let exact = all.iter().find(|one| {
            one.attribute("culture")
                .is_some_and(|name| name.eq_ignore_ascii_case(&own))
        });
        let found = exact
            .or_else(|| all.iter().find(|one| is_like(one, &own)))
            .or_else(|| all.iter().find(|one| is_like(one, "en-us")))
            .or(all.first());
        let table = found.and_then(|one| one.child("stringTable"));
        let strings = table.map_or(&[][..], |one| &one.children[..]);
        let pair = |one: &'a Node| Some((one.attribute("id")?, one.attribute("value")?));
        Self(strings.iter().filter_map(pair).collect())
    }

    fn of(&self, node: &Node) -> Option<String> {
        let text = node.attribute("message")?;
        let id = text
            .strip_prefix("$(string.")
            .and_then(|rest| rest.strip_suffix(')'));
        match id {
            Some(id) => self.0.get(id).map(|text| (*text).into()),
            None => Some(text.into()),
        }
    }
}

/// In lower case.
fn user_language() -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultLocaleName(name: *mut u16, room: i32) -> i32;
    }
    let mut name = [0; 85];
    // SAFETY: there is room.
    let size = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), 85) };
    let size = (size as usize).saturating_sub(1).min(name.len());
    String::from_utf16_lossy(&name[..size]).to_lowercase()
}

/// The children of a list, such as `levels`. There may be several.
fn children<'a>(node: &'a Node, list: &'a str) -> impl Iterator<Item = &'a Node> {
    let lists = node.children.iter().filter(move |one| one.name == list);
    lists.flat_map(|one| &one.children)
}

fn names(node: &Node, list: &str, value: &str, texts: &Texts) -> Option<Vec<Name>> {
    let one = |node: &Node| {
        Some(Name {
            name: node.attribute("name")?.into(),
            value: number(node.attribute(value)?)?,
            message: texts.of(node),
        })
    };
    children(node, list).map(one).collect()
}

/// Those that are there without being told start at 16.
fn channels(node: &Node, texts: &Texts) -> Option<Vec<(String, Name)>> {
    let mut next = 16;
    let mut all = Vec::new();
    for one in children(node, "channels") {
        let name = one.attribute("name")?;
        let value = match one.attribute("value") {
            Some(value) => number(value)?,
            None => next,
        };
        next = next.max(value + 1);
        let own = Name {
            name: name.into(),
            value,
            message: texts.of(one),
        };
        all.push((one.attribute("chid").unwrap_or(name).into(), own));
    }
    Some(all)
}

/// How many or how much: a number, or the name of another one that goes before.
fn amount(text: Option<&str>, before: &[Property], from: usize) -> Option<Amount> {
    let Some(text) = text else {
        return Some(Amount::Unknown);
    };
    match text.trim().parse() {
        Ok(fixed) => Some(Amount::Fixed(fixed)),
        Err(_) => {
            let own = before.get(from..)?.iter().rposition(|one| one.name == text);
            let own = own.map(|at| from + at);
            let found = own.or_else(|| before.iter().position(|one| one.name == text))?;
            Some(Amount::Other(found))
        }
    }
}

fn property(node: &Node, before: &[Property], from: usize) -> Option<Property> {
    let kind = known(&INPUTS, node.attribute("inType")?)?;
    let shown = match node.attribute("outType") {
        Some(name) => known(&OUTPUTS, name)?,
        None => usual_output(kind),
    };
    let mut one = Property::value(node.attribute("name")?, kind, shown);
    one.kind = Kind::Value(kind, shown, node.attribute("map").map(Into::into));
    one.count = amount(node.attribute("count"), before, from)?;
    one.length = amount(node.attribute("length"), before, from)?;
    if kind == input::BINARY && shown == output::IPV6 && one.length == Amount::Unknown {
        one.length = Amount::Fixed(16);
    }
    Some(one)
}

fn template(node: &Node) -> Option<Template> {
    let mut properties = Vec::new();
    let is_one = |one: &&Node| matches!(&one.name[..], "data" | "struct");
    let items: Vec<_> = node.children.iter().filter(is_one).collect();
    for one in &items {
        if one.name == "data" {
            let own = property(one, &properties, 0)?;
            properties.push(own);
            continue;
        }
        let mut own = Property::value(one.attribute("name")?, 0, 0);
        own.kind = Kind::Struct(0, 0);
        own.count = amount(one.attribute("count"), &properties, 0)?;
        properties.push(own);
    }
    let top = properties.len();
    for (index, one) in items
        .iter()
        .enumerate()
        .filter(|one| one.1.name == "struct")
    {
        let start = properties.len();
        for data in one.children.iter().filter(|one| one.name == "data") {
            let own = property(data, &properties, start)?;
            properties.push(own);
        }
        properties[index].kind = Kind::Struct(start, properties.len() - start);
    }
    Some(Template { properties, top })
}

fn map(node: &Node, texts: &Texts) -> Option<(String, Map)> {
    let entry = |one: &Node| {
        let value = number(one.attribute("value")?)?;
        // Those of a manifest have a space at the end.
        Some((value as u32, texts.of(one).unwrap_or_default() + " "))
    };
    let entries = node.children.iter().filter(|one| one.name == "map");
    let own = Map {
        is_bits: node.name == "bitMap",
        entries: entries.map(entry).collect::<Option<_>>()?,
    };
    Some((node.attribute("name")?.into(), own))
}

impl Provider {
    fn new(node: &Node, texts: &Texts) -> Option<Self> {
        let levels = names(node, "levels", "value", texts)?;
        let opcodes = names(node, "opcodes", "value", texts)?;
        let keywords = names(node, "keywords", "mask", texts)?;
        let channels = channels(node, texts)?;
        let task = |one: &Node| {
            Some(Task {
                name: Name {
                    name: one.attribute("name")?.into(),
                    value: number(one.attribute("value")?)?,
                    message: texts.of(one),
                },
                opcodes: names(one, "opcodes", "value", texts)?,
            })
        };
        let tasks: Vec<_> = children(node, "tasks").map(task).collect::<Option<_>>()?;
        let templates = children(node, "templates")
            .map(|one| Some((one.attribute("tid")?.into(), template(one)?)))
            .collect::<Option<_>>()?;
        let maps = children(node, "maps")
            .filter(|one| matches!(&one.name[..], "valueMap" | "bitMap"))
            .map(|one| map(one, texts))
            .collect::<Option<_>>()?;
        let mut provider = Self {
            guid: guid(node.attribute("guid")?)?,
            name: node.attribute("name")?.into(),
            message: texts.of(node),
            levels,
            opcodes,
            tasks,
            keywords,
            channels: channels.iter().map(|one| one.1.clone()).collect(),
            maps,
            templates,
            events: Vec::new(),
            has_filters: children(node, "filters").next().is_some(),
        };
        let is_event = |one: &&Node| one.name == "event";
        provider.events = children(node, "events")
            .filter(is_event)
            .map(|one| provider.event(one, &channels, texts))
            .collect::<Option<_>>()?;
        Some(provider)
    }

    fn event(&self, node: &Node, channels: &[(String, Name)], texts: &Texts) -> Option<Event> {
        let own = |list: &[Name], name: &str| {
            let found = list.iter().find(|one| one.name == name);
            found.map(|one| one.value)
        };
        let small = |name| match node.attribute(name) {
            Some(text) => u8::try_from(number(text)?).ok(),
            None => Some(0),
        };
        let level = match node.attribute("level") {
            Some(name) => own(&self.levels, name).or_else(|| winmeta_level(name))?,
            None => 0,
        };
        let task = match node.attribute("task") {
            Some(name) => {
                let found = self.tasks.iter().find(|one| one.name.name == name);
                let found = found.map(|one| (one.name.value, &one.opcodes[..]));
                found.or((plain(name) == "None").then_some((0, &[][..])))?
            }
            None => (0, &[][..]),
        };
        let opcode = match node.attribute("opcode") {
            Some(name) => own(task.1, name)
                .or_else(|| own(&self.opcodes, name))
                .or_else(|| winmeta_opcode(name))?,
            None => 0,
        };
        let mut keyword = 0;
        for name in node.attribute("keywords").unwrap_or("").split_whitespace() {
            keyword |= own(&self.keywords, name).or_else(|| winmeta_keyword(name))?;
        }
        let mut channel = 0;
        if let Some(id) = node.attribute("channel") {
            let at = channels
                .iter()
                .position(|one| one.0 == id || one.1.name == id)?;
            channel = channels[at].1.value;
            // Each one also has its bit, from the highest one down.
            keyword |= (1_u64 << 63).checked_shr(at as u32).unwrap_or(0);
        }
        let template = node.attribute("template").map(str::to_owned);
        if template
            .as_ref()
            .is_some_and(|tid| !self.templates.contains_key(tid))
        {
            return None;
        }
        Some(Event {
            descriptor: Descriptor {
                id: number(node.attribute("value")?)?.try_into().ok()?,
                version: small("version")?,
                channel: channel.try_into().ok()?,
                level: level.try_into().ok()?,
                opcode: opcode.try_into().ok()?,
                task: task.0.try_into().ok()?,
                keyword,
            },
            template,
            message: texts.of(node),
        })
    }

    pub fn schema(&self, descriptor: Descriptor) -> Option<Schema> {
        let is_it = |one: &&Event| {
            (one.descriptor.id, one.descriptor.version) == (descriptor.id, descriptor.version)
        };
        let event = self.events.iter().find(is_it)?;
        let shown = |list: &[Name], value: u64| {
            let found = list.iter().find(|one| one.value == value);
            found.map(Name::shown)
        };
        let task = self
            .tasks
            .iter()
            .find(|one| one.name.value == descriptor.task.into());
        let task = task.filter(|_| descriptor.task != 0);
        let own_opcodes = task.map_or(&[][..], |one| &one.opcodes[..]);
        let opcode = descriptor.opcode.into();
        let keywords = self.keywords.iter();
        let template = event
            .template
            .as_ref()
            .and_then(|tid| self.templates.get(tid));
        Some(Schema {
            provider: self.guid,
            descriptor,
            source: source::MANIFEST,
            provider_name: Some(self.name.clone()),
            provider_message: self.message.clone(),
            level: shown(&self.levels, descriptor.level.into())
                .or_else(|| usual_level(descriptor.level).map(Into::into)),
            channel: shown(&self.channels, descriptor.channel.into())
                .filter(|_| descriptor.channel != 0),
            keywords: keywords
                .filter(|one| one.value & descriptor.keyword != 0)
                .map(Name::shown)
                .collect(),
            task: task.map(|one| one.name.shown()),
            opcode: shown(own_opcodes, opcode)
                .or_else(|| shown(&self.opcodes, opcode))
                .or_else(|| usual_opcode(descriptor.opcode).map(Into::into)),
            message: event.message.clone(),
            properties: template.map_or_else(Vec::new, |one| one.properties.clone()),
            top: template.map_or(0, |one| one.top),
            ..Schema::default()
        })
    }

    pub fn map(&self, name: &str) -> Option<&Map> {
        self.maps.get(name)
    }

    pub fn descriptors(&self) -> impl Iterator<Item = &Descriptor> {
        self.events.iter().map(|one| &one.descriptor)
    }

    /// The names of a kind of field, with the numbers of `EVENT_FIELD_TYPE`.
    pub fn fields(&self, kind: u32) -> Option<Vec<Name>> {
        Some(match kind {
            0 => self.keywords.clone(),
            1 => self.levels.clone(),
            2 => self.channels.clone(),
            3 => self.tasks.iter().map(|one| one.name.clone()).collect(),
            // The task goes in the upper half.
            4 => {
                let inside = self.tasks.iter().flat_map(|task| {
                    task.opcodes.iter().map(|one| Name {
                        value: task.name.value << 16 | one.value,
                        ..one.clone()
                    })
                });
                self.opcodes.iter().cloned().chain(inside).collect()
            }
            _ => return None,
        })
    }
}

/// Those of `Winmeta.xml`, that all have.
fn winmeta_level(name: &str) -> Option<u64> {
    let all = [
        "LogAlways",
        "Critical",
        "Error",
        "Warning",
        "Informational",
        "Verbose",
    ];
    let at = all.iter().position(|one| *one == plain(name))?;
    Some(at as u64)
}

fn winmeta_opcode(name: &str) -> Option<u64> {
    let all = [
        "Info",
        "Start",
        "Stop",
        "DC_Start",
        "DC_Stop",
        "Extension",
        "Reply",
        "Resume",
        "Suspend",
        "Send",
    ];
    match plain(name) {
        "Receive" => Some(240),
        name => all.iter().position(|one| *one == name).map(|at| at as u64),
    }
}

fn winmeta_keyword(name: &str) -> Option<u64> {
    let bit = match plain(name) {
        "AnyKeyword" => return Some(0),
        "ResponseTime" => 48,
        "WDIContext" => 49,
        "WDIDiag" => 50,
        "SQM" => 51,
        "AuditFailure" => 52,
        "AuditSuccess" => 53,
        "CorrelationHint" => 54,
        "EventlogClassic" => 55,
        _ => return None,
    };
    Some(1 << bit)
}

/// The providers of a manifest. Nothing if it is not right.
pub fn parse(text: &str) -> Option<Vec<Provider>> {
    let root = Node::parse(text)?;
    if root.name != "instrumentationManifest" {
        return None;
    }
    let texts = Texts::new(&root);
    let events = children(&root, "instrumentation").filter(|one| one.name == "events");
    let nodes = events.flat_map(|one| &one.children);
    let nodes = nodes.filter(|one| one.name == "provider");
    let all: Vec<_> = nodes
        .map(|one| Provider::new(one, &texts))
        .collect::<Option<_>>()?;
    (!all.is_empty()).then_some(all)
}
