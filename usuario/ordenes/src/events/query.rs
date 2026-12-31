//! Which events are wanted: the part of XPath that Windows understands, alone or in a `QueryList`.

use super::{Event, parse_time};
use crate::tasks::xml::Node;

#[derive(Clone, Debug, PartialEq)]
struct Step {
    /// `None` is any of them.
    name: Option<String>,
    is_attribute: bool,
    conditions: Vec<Condition>,
}

/// From where it is, or from the whole event.
#[derive(Clone, Debug, PartialEq)]
pub struct Path(Vec<Step>);

#[derive(Clone, Debug, PartialEq)]
enum Condition {
    Any(Vec<Condition>),
    All(Vec<Condition>),
    Not(Box<Condition>),
    Exists(Path),
    Compare(Operand, Sign, Value),
    /// `band` alone: whether it has any of the bits.
    HasBits(Path, u64),
}

#[derive(Clone, Debug, PartialEq)]
enum Operand {
    Path(Path),
    Bits(Path, u64),
    /// Milliseconds from then until now, or until that date.
    Elapsed(Path, Option<u64>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sign {
    Equal,
    Different,
    Less,
    AtMost,
    More,
    AtLeast,
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Text(String),
    Number(i128),
}

const SIGNS: [(&str, Sign); 6] = [
    ("!=", Sign::Different),
    ("<=", Sign::AtMost),
    (">=", Sign::AtLeast),
    ("=", Sign::Equal),
    ("<", Sign::Less),
    (">", Sign::More),
];

/// How deep the conditions can go.
const DEEPEST: usize = 32;

struct Reader<'a> {
    rest: &'a str,
    depth: usize,
}

impl<'a> Reader<'a> {
    fn eat(&mut self, mark: &str) -> bool {
        self.rest = self.rest.trim_start();
        match self.rest.strip_prefix(mark) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn need(&mut self, mark: &str) -> Option<()> {
        self.eat(mark).then_some(())
    }

    fn name(&mut self) -> Option<&'a str> {
        self.rest = self.rest.trim_start();
        let is_part = |c: char| c.is_alphanumeric() || "_-.:".contains(c);
        let end = self.rest.find(|c| !is_part(c)).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        (!name.is_empty()).then_some(name)
    }

    /// A word such as `and`, and not the start of a name.
    fn word(&mut self, word: &str) -> bool {
        let before = self.rest;
        if self
            .name()
            .is_some_and(|name| name.eq_ignore_ascii_case(word))
        {
            return true;
        }
        self.rest = before;
        false
    }

    /// `name(`, such as `not(`.
    fn function(&mut self, name: &str) -> bool {
        let before = self.rest;
        if self.word(name) && self.eat("(") {
            return true;
        }
        self.rest = before;
        false
    }

    fn step(&mut self) -> Option<Step> {
        let is_attribute = self.eat("@");
        let name = match self.eat("*") {
            true => None,
            false => Some(self.name()?.to_owned()),
        };
        let mut conditions = Vec::new();
        while self.eat("[") {
            conditions.push(self.condition()?);
            self.need("]")?;
        }
        Some(Step {
            name,
            is_attribute,
            conditions,
        })
    }

    fn path(&mut self) -> Option<Path> {
        self.eat("/");
        let mut steps = vec![self.step()?];
        while self.eat("/") {
            steps.push(self.step()?);
        }
        Some(Path(steps))
    }

    fn condition(&mut self) -> Option<Condition> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let mut any = vec![self.all()?];
        while self.word("or") {
            any.push(self.all()?);
        }
        self.depth -= 1;
        match any.len() {
            1 => any.pop(),
            _ => Some(Condition::Any(any)),
        }
    }

    fn all(&mut self) -> Option<Condition> {
        let mut all = vec![self.one()?];
        while self.word("and") {
            all.push(self.one()?);
        }
        match all.len() {
            1 => all.pop(),
            _ => Some(Condition::All(all)),
        }
    }

    fn quoted(&mut self) -> Option<&'a str> {
        self.rest = self.rest.trim_start();
        let quote = self.rest.chars().next().filter(|c| "\"'".contains(*c))?;
        let (text, rest) = self.rest[1..].split_once(quote)?;
        self.rest = rest;
        Some(text)
    }

    fn number(&mut self) -> Option<i128> {
        let is_negative = self.eat("-");
        let text = self.name()?;
        let number = parse_number(text)?;
        Some(if is_negative { -number } else { number })
    }

    fn one(&mut self) -> Option<Condition> {
        if self.function("not") {
            let inside = self.condition()?;
            self.need(")")?;
            return Some(Condition::Not(Box::new(inside)));
        }
        if self.eat("(") {
            let inside = self.condition()?;
            self.need(")")?;
            return Some(inside);
        }
        let operand = if self.function("band") {
            let path = self.path()?;
            self.need(",")?;
            let bits = self.number()? as u64;
            self.need(")")?;
            Operand::Bits(path, bits)
        } else if self.function("timediff") {
            let path = self.path()?;
            let until = match self.eat(",") {
                true => Some(parse_time(self.quoted()?)?),
                false => None,
            };
            self.need(")")?;
            Operand::Elapsed(path, until)
        } else {
            Operand::Path(self.path()?)
        };
        let sign = SIGNS.iter().find(|(mark, _)| self.eat(mark));
        let Some(&(_, sign)) = sign else {
            return match operand {
                Operand::Path(path) => Some(Condition::Exists(path)),
                Operand::Bits(path, bits) => Some(Condition::HasBits(path, bits)),
                Operand::Elapsed(..) => None,
            };
        };
        let value = match self.quoted() {
            Some(text) => Value::Text(text.into()),
            None => Value::Number(self.number()?),
        };
        Some(Condition::Compare(operand, sign, value))
    }
}

fn parse_number(text: &str) -> Option<i128> {
    let text = text.trim();
    match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => i128::from_str_radix(digits, 16).ok(),
        None => text.parse().ok(),
    }
}

/// An element, or the value of an attribute.
#[derive(Clone, Copy)]
enum Found<'a> {
    Node(&'a Node),
    Value(&'a str),
}

impl<'a> Found<'a> {
    fn text(self) -> &'a str {
        match self {
            Self::Node(node) => node.text.trim(),
            Self::Value(value) => value,
        }
    }
}

impl Path {
    /// Such as `Event/System/EventID`, for the values that a task wants.
    pub fn parse(text: &str) -> Option<Self> {
        let mut reader = Reader {
            rest: text,
            depth: 0,
        };
        let path = reader.path()?;
        reader.rest.trim().is_empty().then_some(path)
    }

    fn find<'a>(&self, from: &'a Node, now: u64) -> Vec<Found<'a>> {
        let mut found = vec![Found::Node(from)];
        for step in &self.0 {
            let mut next = Vec::new();
            for one in found {
                let Found::Node(node) = one else { continue };
                let is_it = |name: &str| step.name.as_ref().is_none_or(|own| own == name);
                if step.is_attribute {
                    let own = node.attributes.iter().filter(|(name, _)| is_it(name));
                    next.extend(own.map(|(_, value)| Found::Value(value)));
                    continue;
                }
                let own = node.children.iter().filter(|child| is_it(&child.name));
                let own =
                    own.filter(|child| step.conditions.iter().all(|one| one.is_met(child, now)));
                next.extend(own.map(Found::Node));
            }
            found = next;
        }
        found
    }

    /// The first value that it has in an event.
    pub fn value(&self, event: &Event) -> Option<String> {
        let whole = Node {
            children: vec![event.node()],
            ..Node::default()
        };
        let found = self.find(&whole, super::now());
        found.first().map(|one| one.text().to_owned())
    }
}

impl Sign {
    fn holds(self, order: std::cmp::Ordering) -> bool {
        match self {
            Self::Equal => order.is_eq(),
            Self::Different => order.is_ne(),
            Self::Less => order.is_lt(),
            Self::AtMost => order.is_le(),
            Self::More => order.is_gt(),
            Self::AtLeast => order.is_ge(),
        }
    }
}

impl Operand {
    fn path(&self) -> &Path {
        match self {
            Self::Path(path) | Self::Bits(path, _) | Self::Elapsed(path, _) => path,
        }
    }

    /// The number that is compared, from what the path has.
    fn number(&self, text: &str, now: u64) -> Option<i128> {
        match self {
            Self::Path(_) => parse_number(text),
            Self::Bits(_, bits) => parse_number(text).map(|own| (own as u64 & bits) as i128),
            Self::Elapsed(_, until) => {
                let until = until.unwrap_or(now) as i128;
                Some((until - parse_time(text)? as i128) / 10_000)
            }
        }
    }
}

impl Condition {
    fn is_met(&self, node: &Node, now: u64) -> bool {
        match self {
            Self::Any(all) => all.iter().any(|one| one.is_met(node, now)),
            Self::All(all) => all.iter().all(|one| one.is_met(node, now)),
            Self::Not(one) => !one.is_met(node, now),
            Self::Exists(path) => !path.find(node, now).is_empty(),
            Self::HasBits(path, bits) => path
                .find(node, now)
                .iter()
                .any(|one| parse_number(one.text()).is_some_and(|own| own as u64 & bits != 0)),
            Self::Compare(operand, sign, value) => {
                let number = |text: &str| operand.number(text, now);
                let path = operand.path();
                path.find(node, now).iter().any(|one| {
                    let own = one.text();
                    let order = match value {
                        Value::Number(value) => number(own).map(|own| own.cmp(value)),
                        Value::Text(value) => match (parse_time(own), parse_time(value)) {
                            (Some(own), Some(value)) => Some(own.cmp(&value)),
                            // A number between quotes still is one.
                            _ => match (number(own), parse_number(value)) {
                                (Some(own), Some(value)) => Some(own.cmp(&value)),
                                _ => Some(own.cmp(value.as_str())),
                            },
                        },
                    };
                    order.is_some_and(|order| sign.holds(order))
                })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    channel: String,
    /// `None` is all of them.
    path: Option<Path>,
    is_suppressed: bool,
}

/// What is wanted of one or more channels.
#[derive(Clone, Debug, PartialEq)]
pub struct Query(Vec<Part>);

impl Query {
    /// `channel` is that of whatever does not say its own. The text can be empty.
    pub fn parse(channel: &str, text: &str) -> Option<Self> {
        let text = text.trim().trim_start_matches('\u{FEFF}');
        if !text.starts_with('<') {
            return Some(Self(vec![Part::parse(channel, text, false)?]));
        }
        let list = Node::parse(text)?;
        let queries = list.children.iter().filter(|one| one.name == "Query");
        if list.name != "QueryList" {
            return None;
        }
        let mut parts = Vec::new();
        for query in queries {
            let of_query = query.attribute("Path").unwrap_or(channel);
            for one in &query.children {
                let is_suppressed = match one.name.as_str() {
                    "Select" => false,
                    "Suppress" => true,
                    _ => return None,
                };
                let channel = one.attribute("Path").unwrap_or(of_query);
                parts.push(Part::parse(channel, &one.text, is_suppressed)?);
            }
        }
        (!parts.is_empty()).then_some(Self(parts))
    }

    /// Those that it looks at, each one once.
    pub fn channels(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for part in self.0.iter().filter(|part| !part.is_suppressed) {
            if !all
                .iter()
                .any(|one| one.eq_ignore_ascii_case(&part.channel))
            {
                all.push(part.channel.clone());
            }
        }
        all
    }

    pub fn wants(&self, event: &Event) -> bool {
        self.wants_of(event, true)
    }

    /// The same, for those of a file: whatever channel they were of.
    pub fn fits(&self, event: &Event) -> bool {
        self.wants_of(event, false)
    }

    fn wants_of(&self, event: &Event, with_channel: bool) -> bool {
        let own = |part: &&Part| !with_channel || part.channel.eq_ignore_ascii_case(&event.channel);
        let mut own = self.0.iter().filter(own).peekable();
        if own.peek().is_none() {
            return false;
        }
        let whole = Node {
            children: vec![event.node()],
            ..Node::default()
        };
        let now = super::now();
        let mut is_wanted = false;
        for part in own {
            let is_it = match &part.path {
                None => true,
                Some(path) => !path.find(&whole, now).is_empty(),
            };
            if is_it && part.is_suppressed {
                return false;
            }
            is_wanted |= is_it;
        }
        is_wanted
    }
}

impl Part {
    fn parse(channel: &str, text: &str, is_suppressed: bool) -> Option<Self> {
        let path = match text.trim() {
            "" | "*" => None,
            text => Some(Path::parse(text)?),
        };
        Some(Self {
            channel: channel.into(),
            path,
            is_suppressed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::sample;
    use super::*;

    #[test]
    fn what_is_wanted() {
        let event = sample();
        let wants = |text: &str| Query::parse("System", text).unwrap().wants(&event);
        for text in [
            "",
            "*",
            "*[System[(EventID=7036)]]",
            "*[System[Provider[@Name='Some <one>'] and (Level=4 or Level=0)]]",
            "Event[System[EventID>7000 and EventID <= 7036]]",
            "Event/System[EventID!=1]",
            "*[System/Level=4]",
            "*[EventData[Data='one']]",
            "*[EventData[Data[@Name='param2']='two & 2']]",
            "*[EventData[Data[@Name='param2'] and not(Data='three')]]",
            "*[System[band(Keywords,36028797018963968)]]",
            "*[System[band(Keywords, 0x80000000000000) = 36028797018963968]]",
            "*[System[TimeCreated[@SystemTime>='2026-12-31T09:30:15.000Z']]]",
            "*[System[TimeCreated[timediff(@SystemTime, '2026-12-31T09:30:16Z') <= 750]]]",
        ] {
            assert!(wants(text), "{text}");
        }
        for text in [
            "*[System[(EventID=7)]]",
            "*[System[Provider[@Name='other']]]",
            "*[System[TimeCreated[timediff(@SystemTime, '2026-12-31T09:30:16Z') < 750]]]",
            "*[UserData]",
            "*[EventData[Data[@Name='param3']='two & 2']]",
        ] {
            assert!(!wants(text), "{text}");
        }
    }

    #[test]
    fn lists() {
        let event = sample();
        let list = |inside: &str| {
            let text =
                format!("<QueryList><Query Id='0' Path='System'>{inside}</Query></QueryList>");
            Query::parse("", &text)
        };
        let all =
            list("<Select Path='Application'>*</Select><Select>*[System[Level&gt;3]]</Select>");
        let all = all.unwrap();
        assert_eq!(all.channels(), ["Application", "System"]);
        assert!(all.wants(&event));
        let less = list("<Select>*</Select><Suppress>*[System[EventID=7036]]</Suppress>");
        assert!(!less.unwrap().wants(&event));
        assert_eq!(list(""), None);
        assert_eq!(list("<Other/>"), None);
    }

    #[test]
    fn what_is_wrong() {
        let deep = format!("*[{}", "(".repeat(100_000));
        for text in [
            "*[",
            "*[System[EventID=]]",
            "*[System]]",
            "[a]",
            "*[a='b]",
            &deep,
        ] {
            assert_eq!(Query::parse("System", text), None, "{:.20}", text);
        }
    }

    #[test]
    fn values() {
        let value = |path: &str| Path::parse(path).unwrap().value(&sample());
        assert_eq!(value("Event/System/EventID").as_deref(), Some("7036"));
        assert_eq!(
            value("Event/System/Provider/@Name").as_deref(),
            Some("Some <one>")
        );
        let own = "Event/EventData/Data[@Name='param2']";
        assert_eq!(value(own).as_deref(), Some("two & 2"));
        assert_eq!(value("Event/Nothing"), None);
    }
}
