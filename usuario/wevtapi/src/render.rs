//! Giving an event: its values, its XML and its text.

use super::variant::{self, Value};
use super::{
    Answer, Bool, Handle, INVALID_HANDLE, INVALID_PARAMETER, NOT_FOUND, Object, answer, event_of,
    find, give, lock, opened, paths, text,
};
use ordenes::events::messages::{self, level_text, task_text};
use ordenes::events::query::Path;
use ordenes::events::{Event, INVALID_QUERY};
use ordenes::tasks::Node;

/// What is wanted of each event.
pub enum Context {
    Values(Vec<(String, Path)>),
    System,
    User,
}

/// Those of `System`, in the order of `EVT_SYSTEM_PROPERTY_ID`, with the paths that ask for them.
const SYSTEM_PATHS: [&str; 18] = [
    "Provider/@Name",
    "Provider/@Guid",
    "EventID",
    "EventID/@Qualifiers",
    "Level",
    "Task",
    "Opcode",
    "Keywords",
    "TimeCreated/@SystemTime",
    "EventRecordID",
    "Correlation/@ActivityID",
    "Correlation/@RelatedActivityID",
    "Execution/@ProcessID",
    "Execution/@ThreadID",
    "Channel",
    "Computer",
    "Security/@UserID",
    "Version",
];

fn system_value(event: &Event, at: usize) -> Value {
    let some = |text: &String, make: fn(String) -> Value| match text.is_empty() {
        true => Value::Null,
        false => make(text.clone()),
    };
    match at {
        0 => Value::Text(event.provider.clone()),
        1 => some(&event.guid, Value::Guid),
        2 => Value::Short(event.id),
        3 if event.is_classic() => Value::Short(event.qualifiers),
        4 => Value::Byte(event.level),
        5 => Value::Short(event.task),
        6 => Value::Byte(event.opcode),
        7 => Value::Bits(event.keywords),
        8 => Value::Time(event.time),
        9 => Value::Long(event.record),
        12 => Value::Number(event.process),
        13 => Value::Number(event.thread),
        14 => Value::Text(event.channel.clone()),
        15 => Value::Text(event.computer.clone()),
        16 => some(&event.user, Value::User),
        17 => Value::Byte(event.version),
        _ => Value::Null,
    }
}

fn values(context: &Context, event: &Event) -> Vec<Value> {
    let one = |(name, path): &(String, Path)| {
        let own = name.trim_start_matches('/');
        let system = own.strip_prefix("Event/System/");
        let at = SYSTEM_PATHS.iter().position(|path| Some(*path) == system);
        match at {
            Some(at) => system_value(event, at),
            None => path.value(event).map_or(Value::Null, Value::Text),
        }
    };
    match context {
        Context::Values(paths) => paths.iter().map(one).collect(),
        Context::System => (0..SYSTEM_PATHS.len())
            .map(|at| system_value(event, at))
            .collect(),
        Context::User => {
            let data = event.data.iter();
            data.map(|(_, value)| Value::Text(value.clone())).collect()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtCreateRenderContext(
    count: u32,
    wanted: *const *const u16,
    flags: u32,
) -> Handle {
    let context = || match flags {
        0 if wanted.is_null() || count == 0 => Err(INVALID_PARAMETER),
        0 => {
            let own = (0..count as usize).map(|at| unsafe { text(*wanted.add(at)) });
            paths(&own.collect::<Vec<_>>()).map(Context::Values)
        }
        1 => Ok(Context::System),
        2 => Ok(Context::User),
        _ => Err(INVALID_PARAMETER),
    };
    opened(context().map(Object::Context))
}

pub fn parse_bookmark(xml: &str) -> Answer<Vec<(String, u64)>> {
    if xml.is_empty() {
        return Ok(Vec::new());
    }
    let list = Node::parse(xml).ok_or(INVALID_QUERY)?;
    let mut places = Vec::new();
    for one in &list.children {
        let number = one.attribute("RecordId").and_then(|id| id.parse().ok());
        let channel = one.attribute("Channel").ok_or(INVALID_QUERY)?;
        places.push((channel.to_owned(), number.ok_or(INVALID_QUERY)?));
    }
    Ok(places)
}

fn write_bookmark(places: &[(String, u64)]) -> String {
    let mut list = Node::new("BookmarkList");
    for (at, (channel, number)) in places.iter().enumerate() {
        let mut one = Node::new("Bookmark");
        one.attributes = vec![
            ("Channel".into(), channel.clone()),
            ("RecordId".into(), number.to_string()),
        ];
        if at + 1 == places.len() {
            one.attributes.push(("IsCurrent".into(), "true".into()));
        }
        list.children.push(one);
    }
    list.write_flat()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtRender(
    context: Handle,
    fragment: Handle,
    flags: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
    count: *mut u32,
) -> Bool {
    const VALUES: u32 = 0;
    const XML: u32 = 1;
    const BOOKMARK: u32 = 2;
    answer((|| {
        if !count.is_null() {
            unsafe { *count = 0 };
        }
        let xml = match flags {
            VALUES => {
                let event = event_of(fragment)?;
                let values = match context {
                    0 => values(&Context::User, &event),
                    context => match &*find(context)? {
                        Object::Context(context) => values(context, &event),
                        _ => return Err(INVALID_HANDLE),
                    },
                };
                if !count.is_null() {
                    unsafe { *count = values.len() as u32 };
                }
                return unsafe { variant::write(&values, room, target, used) };
            }
            XML => event_of(fragment)?.xml(),
            BOOKMARK => match &*find(fragment)? {
                Object::Bookmark(places) => write_bookmark(&lock(places)),
                _ => return Err(INVALID_HANDLE),
            },
            _ => return Err(INVALID_PARAMETER),
        };
        let bytes: Vec<u8> = wide(&xml).into_iter().flat_map(u16::to_le_bytes).collect();
        unsafe { give(&bytes, room, target, used) }
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtFormatMessage(
    publisher: Handle,
    event: Handle,
    id: u32,
    count: u32,
    values: *const [u64; 2],
    flags: u32,
    room: u32,
    target: *mut u16,
    used: *mut u32,
) -> Bool {
    const MESSAGE_NOT_FOUND: u32 = 15027;
    const TEXT_OF_ID: u32 = 8;
    let found = || -> Answer<String> {
        if flags == TEXT_OF_ID {
            let Object::Publisher(name) = &*find(publisher)? else {
                return Err(INVALID_HANDLE);
            };
            let given = (0..if values.is_null() { 0 } else { count as usize }).map(|at| {
                // SAFETY: the caller guarantees them. Only the texts are looked at.
                let [value, kind] = unsafe { *values.add(at) };
                match kind >> 32 {
                    1 => unsafe { text(value as *const u16) },
                    _ => value.to_string(),
                }
            });
            let given: Vec<String> = given.collect();
            let given: Vec<&str> = given.iter().map(String::as_str).collect();
            let files = super::publishers::files(name);
            let found = files.iter().find_map(|file| messages::from_file(file, id));
            let found = found.ok_or(MESSAGE_NOT_FOUND)?;
            return Ok(messages::fill(&found, &given));
        }
        ordenes::language::follow_user();
        let event = event_of(event)?;
        let some = |text: &str| match text.is_empty() {
            true => Err(NOT_FOUND),
            false => Ok(text.to_owned()),
        };
        match flags {
            1 => messages::text(&event).ok_or(MESSAGE_NOT_FOUND),
            2 => some(level_text(&event)),
            3 => some(task_text(&event)),
            4 => some(ordenes::either!("Información", "Info")),
            // A list, with a null after each one.
            5 => match event.words() {
                words if words.is_empty() => Err(NOT_FOUND),
                words => Ok(words.iter().map(|word| format!("{word}\0")).collect()),
            },
            6 => some(&event.channel),
            7 => some(&event.provider),
            9 => Ok(event.rendered_xml()),
            _ => Err(INVALID_PARAMETER),
        }
    };
    answer(found().and_then(|text| unsafe { give(&wide(&text), room, target, used) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetEventInfo(
    event: Handle,
    property: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
) -> Bool {
    answer(event_of(event).and_then(|event| {
        let value = match property {
            // The queries that it comes from.
            0 => Value::Null,
            1 => Value::Text(event.channel),
            _ => return Err(INVALID_PARAMETER),
        };
        unsafe { variant::write(&[value], room, target, used) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EvtGetQueryInfo(
    results: Handle,
    property: u32,
    room: u32,
    target: *mut u8,
    used: *mut u32,
) -> Bool {
    answer(find(results).and_then(|object| {
        let names: Vec<String> = match &*object {
            Object::Results(walk) => lock(walk).channels().map(str::to_owned).collect(),
            Object::Subscription(one) => one.channels(),
            _ => return Err(INVALID_HANDLE),
        };
        let value = match property {
            0 => Value::Texts(names),
            // How each one went: a list of numbers, which are all zero.
            1 => Value::Null,
            _ => return Err(INVALID_PARAMETER),
        };
        unsafe { variant::write(&[value], room, target, used) }
    }))
}
