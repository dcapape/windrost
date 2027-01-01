//! The event log: what an event is, and how `services.exe`, which has them, is asked for them. The
//! XML of the events is that of Windows.

pub mod messages;
pub mod query;
mod walk;

pub use walk::{Walk, export, load};

use crate::manager::{Answer, Parts, Reader, ask};
use crate::tasks::time::{DAY, date_of, day_number};
use crate::tasks::xml::Node;
use comun::service::operation as what;

pub const NAMESPACE: &str = "http://schemas.microsoft.com/win/2004/08/events/event";

/// The channels that there always are.
pub const APPLICATION: &str = "Application";
pub const SECURITY: &str = "Security";
pub const SYSTEM: &str = "System";
pub const TASKS: &str = "Microsoft-Windows-TaskScheduler/Operational";
pub const DEVICES: &str = "Microsoft-Windows-Kernel-PnP/Configuration";
pub const CHANNELS: [&str; 5] = [APPLICATION, SECURITY, SYSTEM, TASKS, DEVICES];

/// Whether it is one of windrost with the names of its data, as they are since Windows Vista.
pub fn is_modern(channel: &str) -> bool {
    [TASKS, DEVICES].contains(&channel)
}

/// Where the ones that are asked for by the name of their sources are, and the others.
pub const CLASSIC_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\EventLog";
pub const CHANNELS_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WINEVT\Channels";

pub const CHANNEL_NOT_FOUND: u32 = 15007;
pub const INVALID_QUERY: u32 = 15001;

/// What marks those that come from the functions of before Windows Vista.
pub const CLASSIC: u64 = 0x80_0000_0000_0000;
pub const AUDIT_SUCCESS: u64 = 0x20_0000_0000_0000;
pub const AUDIT_FAILURE: u64 = 0x10_0000_0000_0000;

pub mod level {
    pub const CRITICAL: u8 = 1;
    pub const ERROR: u8 = 2;
    pub const WARNING: u8 = 3;
    pub const INFORMATION: u8 = 4;
    pub const VERBOSE: u8 = 5;
}

/// An event. The times are hundreds of nanoseconds since 1601, of the universal clock.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub record: u64,
    pub time: u64,
    pub channel: String,
    pub provider: String,
    /// Between braces, or empty.
    pub guid: String,
    pub id: u16,
    /// The upper half of the number of a classic one.
    pub qualifiers: u16,
    pub version: u8,
    pub level: u8,
    pub task: u16,
    pub opcode: u8,
    pub keywords: u64,
    pub process: u32,
    pub thread: u32,
    pub computer: String,
    pub user: String,
    /// The names are empty in the classic ones.
    pub data: Vec<(String, String)>,
    pub binary: Vec<u8>,
}

impl Event {
    pub fn write(&self) -> Vec<u8> {
        let parts = Parts::default().number(self.record).number(self.time);
        let texts = [
            &self.channel,
            &self.provider,
            &self.guid,
            &self.computer,
            &self.user,
        ];
        let parts = texts
            .into_iter()
            .fold(parts, |parts, text| parts.text(text));
        let numbers = [
            self.id as u64,
            self.qualifiers as u64,
            self.version as u64,
            self.level as u64,
            self.task as u64,
            self.opcode as u64,
            self.keywords,
            self.process as u64,
            self.thread as u64,
            self.data.len() as u64,
        ];
        let numbers = numbers.iter().flat_map(|number| number.to_le_bytes());
        let parts = parts.put(&numbers.collect::<Vec<u8>>());
        let parts = self
            .data
            .iter()
            .fold(parts, |parts, (name, value)| parts.text(name).text(value));
        parts.put(&self.binary).0
    }

    pub fn read(data: &[u8]) -> Answer<Self> {
        const INVALID_DATA: u32 = 13;
        let reader = &mut Reader(data);
        let (record, time) = (reader.number()?, reader.number()?);
        let mut text = || reader.text();
        let texts = [text()?, text()?, text()?, text()?, text()?];
        let [channel, provider, guid, computer, user] = texts;
        let numbers = reader.take()?.as_chunks::<8>().0;
        let numbers: Vec<u64> = numbers.iter().map(|one| u64::from_le_bytes(*one)).collect();
        let numbers: [u64; 10] = numbers.try_into().map_err(|_| INVALID_DATA)?;
        let data = (0..numbers[9]).map(|_| Ok((reader.text()?, reader.text()?)));
        Ok(Self {
            record,
            time,
            channel,
            provider,
            guid,
            computer,
            user,
            id: numbers[0] as u16,
            qualifiers: numbers[1] as u16,
            version: numbers[2] as u8,
            level: numbers[3] as u8,
            task: numbers[4] as u16,
            opcode: numbers[5] as u8,
            keywords: numbers[6],
            process: numbers[7] as u32,
            thread: numbers[8] as u32,
            data: data.collect::<Answer<_>>()?,
            binary: reader.take()?.to_vec(),
        })
    }

    pub fn is_classic(&self) -> bool {
        self.keywords & CLASSIC != 0
    }

    /// The value of one of its data.
    pub fn value(&self, name: &str) -> Option<&str> {
        let found = self.data.iter().find(|(own, _)| own == name);
        found.map(|(_, value)| value.as_str())
    }

    /// Its number, as the functions of before Windows Vista give it.
    pub fn full_id(&self) -> u32 {
        (self.qualifiers as u32) << 16 | self.id as u32
    }

    pub fn node(&self) -> Node {
        let with = |name: &str, attributes: &[(&str, &str)]| {
            let own = attributes.iter().filter(|(_, value)| !value.is_empty());
            Node {
                attributes: own
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
                ..Node::new(name)
            }
        };
        let number = |name: &str, number: u64| Node::with_text(name, number.to_string());
        let mut id = number("EventID", self.id.into());
        if self.is_classic() {
            let own = self.qualifiers.to_string();
            id.attributes.push(("Qualifiers".into(), own));
        }
        let (process, thread) = (self.process.to_string(), self.thread.to_string());
        let mut system = Node::new("System");
        system.children = vec![
            with(
                "Provider",
                &[("Name", &self.provider), ("Guid", &self.guid)],
            ),
            id,
            number("Version", self.version.into()),
            number("Level", self.level.into()),
            number("Task", self.task.into()),
            number("Opcode", self.opcode.into()),
            Node::with_text("Keywords", format!("{:#x}", self.keywords)),
            with("TimeCreated", &[("SystemTime", &write_time(self.time))]),
            number("EventRecordID", self.record),
            Node::new("Correlation"),
            with(
                "Execution",
                &[("ProcessID", &process), ("ThreadID", &thread)],
            ),
            Node::with_text("Channel", &self.channel),
            Node::with_text("Computer", &self.computer),
            with("Security", &[("UserID", &self.user)]),
        ];
        let mut data = Node::new("EventData");
        data.children = self
            .data
            .iter()
            .map(|(name, value)| Node {
                text: value.clone(),
                ..with("Data", &[("Name", name)])
            })
            .collect();
        if !self.binary.is_empty() {
            let digits = self.binary.iter().map(|byte| format!("{byte:02X}"));
            data.children
                .push(Node::with_text("Binary", digits.collect::<String>()));
        }
        let mut whole = with("Event", &[("xmlns", NAMESPACE)]);
        whole.children = vec![system, data];
        whole
    }

    /// The other way round, for the copies in files.
    pub fn from_node(node: &Node) -> Option<Self> {
        let system = node.child("System")?;
        let number = |name: &str| {
            let text = system.text_of(name).unwrap_or_default();
            match text.strip_prefix("0x") {
                Some(digits) => u64::from_str_radix(digits, 16),
                None => text.parse(),
            }
            .unwrap_or(0)
        };
        let attribute = |name: &str, own: &str| {
            let found = system.child(name).and_then(|node| node.attribute(own));
            found.unwrap_or_default().to_owned()
        };
        let small = |name: &str, own: &str| attribute(name, own).parse().unwrap_or(0);
        let text = |name: &str| system.text_of(name).unwrap_or_default().to_owned();
        let data = node.child("EventData");
        let data = data.map_or(&[][..], |data| &data.children);
        let values = data.iter().filter(|one| one.name == "Data").map(|one| {
            let name = one.attribute("Name").unwrap_or_default();
            (name.to_owned(), one.text.clone())
        });
        let binary = data.iter().find(|one| one.name == "Binary");
        let binary = binary.map_or(Vec::new(), |one| {
            let digits = one.text.as_bytes().as_chunks::<2>().0.iter();
            let pair =
                |pair: &[u8; 2]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
            digits.filter_map(pair).collect()
        });
        Some(Self {
            record: number("EventRecordID"),
            time: parse_time(&attribute("TimeCreated", "SystemTime"))?,
            channel: text("Channel"),
            provider: attribute("Provider", "Name"),
            guid: attribute("Provider", "Guid"),
            id: number("EventID") as u16,
            qualifiers: small("EventID", "Qualifiers") as u16,
            version: number("Version") as u8,
            level: number("Level") as u8,
            task: number("Task") as u16,
            opcode: number("Opcode") as u8,
            keywords: number("Keywords"),
            process: small("Execution", "ProcessID"),
            thread: small("Execution", "ThreadID"),
            computer: text("Computer"),
            user: attribute("Security", "UserID"),
            data: values.collect(),
            binary,
        })
    }

    /// The words for some of its bits.
    pub fn words(&self) -> Vec<&'static str> {
        let mut words = Vec::new();
        if self.is_classic() {
            words.push(crate::either!("Clásico", "Classic"));
        }
        if self.level == 0 && self.keywords & !CLASSIC != 0 {
            words.push(messages::level_text(self));
        }
        words
    }

    /// With its texts.
    pub fn rendered_xml(&self) -> String {
        let mut node = self.node();
        let mut info = Node::new("RenderingInfo");
        let culture = crate::either!("es-ES", "en-US").to_owned();
        info.attributes = vec![("Culture".into(), culture)];
        let words = self.words().into_iter();
        let mut list = Node::new("Keywords");
        list.children = words.map(|word| Node::with_text("Keyword", word)).collect();
        info.children = vec![
            Node::with_text("Message", messages::text_or_data(self)),
            Node::with_text("Level", messages::level_text(self)),
            Node::with_text("Task", messages::task_text(self)),
            Node::with_text("Opcode", crate::either!("Información", "Info")),
            Node::with_text("Channel", self.channel.as_str()),
            Node::with_text("Provider", self.provider.as_str()),
            list,
        ];
        node.children.push(info);
        node.write_flat()
    }

    /// In one line, as Windows gives it.
    pub fn xml(&self) -> String {
        self.node().write_flat()
    }
}

const TICKS: u64 = 10_000_000;
/// The days from 1601 to 1970.
const EPOCH: i64 = 134_774;

/// `2026-12-31T10:00:00.1234567Z`.
pub fn write_time(time: u64) -> String {
    let (seconds, rest) = ((time / TICKS) as i64, time % TICKS);
    let [year, month, day] = date_of(seconds / DAY - EPOCH);
    let time = seconds % DAY;
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{rest:07}Z")
}

pub fn parse_time(text: &str) -> Option<u64> {
    let (date, time) = text.trim().trim_end_matches('Z').split_once('T')?;
    let numbers = |text: &str, mark: char| -> Option<Vec<i64>> {
        text.split(mark).map(|part| part.parse().ok()).collect()
    };
    let (whole, fraction) = time.split_once('.').unwrap_or((time, ""));
    let (date, whole) = (numbers(date, '-')?, numbers(whole, ':')?);
    let (&[year, month, day], &[hour, minute, second]) = (&date[..], &whole[..]) else {
        return None;
    };
    let is_right = (1601..=30_000).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..24).contains(&hour)
        && (0..60).contains(&minute)
        && (0..60).contains(&second)
        && fraction.bytes().all(|digit| digit.is_ascii_digit());
    if !is_right {
        return None;
    }
    let seconds = (day_number(year, month, day) + EPOCH) * DAY + hour * 3600 + minute * 60 + second;
    let fraction: u64 = format!("{fraction:0<7}")[..7].parse().ok()?;
    Some(seconds as u64 * TICKS + fraction)
}

/// The clock of now, in the same units.
pub fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let since = since.unwrap_or_default();
    (EPOCH * DAY) as u64 * TICKS + since.as_nanos() as u64 / 100
}

/// Seconds since 1970 of the clock on the wall, as the tasks have them.
pub fn local_seconds(time: u64) -> i64 {
    (time / TICKS) as i64 - EPOCH * DAY + crate::tasks::offset()
}

/// How a channel is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub count: u64,
    /// The number of the oldest one, or zero.
    pub oldest: u64,
    pub size: u64,
    pub largest: u64,
    pub is_enabled: bool,
    pub is_classic: bool,
    pub file: String,
    pub created: u64,
    pub written: u64,
}

impl Info {
    pub fn write(&self) -> Parts {
        let numbers = [
            self.count,
            self.oldest,
            self.size,
            self.largest,
            self.is_enabled as u64,
            self.is_classic as u64,
            self.created,
            self.written,
        ];
        let parts = numbers
            .into_iter()
            .fold(Parts::default(), |parts, number| parts.number(number));
        parts.text(&self.file)
    }

    pub fn read(reader: &mut Reader) -> Answer<Self> {
        Ok(Self {
            count: reader.number()?,
            oldest: reader.number()?,
            size: reader.number()?,
            largest: reader.number()?,
            is_enabled: reader.number()? != 0,
            is_classic: reader.number()? != 0,
            created: reader.number()?,
            written: reader.number()?,
            file: reader.text()?,
        })
    }
}

fn named(channel: &str) -> Parts {
    Parts::default().text(channel)
}

pub fn channels() -> Answer<Vec<String>> {
    Reader(&ask(what::CHANNELS, named(""))?).list()
}

pub fn info(channel: &str) -> Answer<Info> {
    Info::read(&mut Reader(&ask(what::CHANNEL, named(channel))?))
}

/// Up to `most` of a channel, from that number on, or from it backwards.
pub fn read(channel: &str, from: u64, most: u64, is_backwards: bool) -> Answer<Vec<Event>> {
    let parts = named(channel).number(from).number(most);
    let answer = ask(what::READ_EVENTS, parts.number(is_backwards))?;
    let mut reader = Reader(&answer);
    let mut all = Vec::new();
    while !reader.is_empty() {
        all.push(Event::read(reader.take()?)?);
    }
    Ok(all)
}

/// Only what the program can say of an event counts: the rest is put by `services.exe`. Without a
/// channel, it is that of its source.
pub fn write(event: &Event) -> Answer {
    ask(what::WRITE_EVENT, named(&event.channel).put(&event.write())).map(drop)
}

pub fn clear(channel: &str) -> Answer {
    ask(what::CLEAR_EVENTS, named(channel)).map(drop)
}

/// `None` leaves it as it is.
pub fn change(channel: &str, is_enabled: Option<bool>, largest: Option<u64>) -> Answer {
    const SAME: u64 = u64::MAX;
    let is_enabled = is_enabled.map_or(SAME, u64::from);
    let parts = named(channel).number(is_enabled);
    ask(what::CHANGE_CHANNEL, parts.number(largest.unwrap_or(SAME))).map(drop)
}

/// Waits until there are more than `known` since the machine was turned on, or a while. Returns how
/// many there are now.
pub fn wait(known: u64) -> Answer<u64> {
    Reader(&ask(what::WAIT_EVENTS, named("").number(known))?).number()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sample() -> Event {
        Event {
            record: 7,
            time: parse_time("2026-12-31T09:30:15.25Z").unwrap(),
            channel: SYSTEM.into(),
            provider: "Some <one>".into(),
            id: 7036,
            qualifiers: 0x4000,
            level: level::INFORMATION,
            keywords: CLASSIC,
            process: 4,
            thread: 8,
            computer: "WINDROST".into(),
            user: "S-1-5-18".into(),
            data: vec![
                (String::new(), "one".into()),
                ("param2".into(), "two & 2".into()),
            ],
            binary: vec![1, 0xAB],
            ..Event::default()
        }
    }

    #[test]
    fn it_goes_and_comes_back() {
        let event = sample();
        assert_eq!(Event::read(&event.write()), Ok(event.clone()));
        assert_eq!(write_time(event.time), "2026-12-31T09:30:15.2500000Z");
        assert_eq!(parse_time("2026-13-31T09:30:15Z"), None);
        let data = event.write();
        for cut in 0..data.len() {
            assert!(Event::read(&data[..cut]).is_err());
        }
    }

    #[test]
    fn its_xml() {
        let xml = sample().xml();
        assert!(xml.starts_with(&format!(
            "<Event xmlns='{NAMESPACE}'><System><Provider Name='Some &lt;one&gt;'/>\
             <EventID Qualifiers='16384'>7036</EventID><Version>0</Version><Level>4</Level>"
        )));
        assert!(xml.ends_with(
            "<Security UserID='S-1-5-18'/></System><EventData><Data>one</Data>\
             <Data Name='param2'>two &amp; 2</Data><Binary>01AB</Binary></EventData></Event>"
        ));
        let node = Node::parse(&xml).unwrap();
        assert_eq!(Event::from_node(&node), Some(sample()));
    }
}
