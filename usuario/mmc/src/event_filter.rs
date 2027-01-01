//! Which events of a log are shown, and the dialog that asks for it.

use crate::form::*;
use crate::native::*;
use crate::properties::{COMBO, DROP_DOWN, chosen, put_choices};
use ordenes::either;
use ordenes::events::{AUDIT_FAILURE, AUDIT_SUCCESS, Event, level, now};
use std::cell::RefCell;
use std::ops::RangeInclusive;

const SINCE: u16 = 100;
const SOURCES: u16 = 101;
const NUMBERS: u16 = 102;
const TEXT: u16 = 103;
/// Plus the place in `KINDS`.
const KIND: u16 = 110;
const CLEAR: u16 = 130;

const HOUR: u64 = 3600;
/// How far back, in seconds. Zero is everything.
const TIMES: [u64; 6] = [0, HOUR, 12 * HOUR, 24 * HOUR, 7 * 24 * HOUR, 30 * 24 * HOUR];

/// What an event is, which is what goes in its first column.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Critical,
    Error,
    Warning,
    Information,
    Verbose,
    Success,
    Failure,
}

const KINDS: [Kind; 7] = [
    Kind::Critical,
    Kind::Error,
    Kind::Warning,
    Kind::Information,
    Kind::Verbose,
    Kind::Success,
    Kind::Failure,
];

impl Kind {
    /// As `messages::level_text` puts it.
    fn of(event: &Event) -> Self {
        match event.level {
            level::CRITICAL => Self::Critical,
            level::ERROR => Self::Error,
            level::WARNING => Self::Warning,
            level::VERBOSE => Self::Verbose,
            _ if event.keywords & AUDIT_FAILURE != 0 => Self::Failure,
            _ if event.keywords & AUDIT_SUCCESS != 0 => Self::Success,
            _ => Self::Information,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Critical => either!("&Crítico", "&Critical"),
            Self::Error => either!("&Error", "&Error"),
            Self::Warning => either!("&Advertencia", "&Warning"),
            Self::Information => either!("&Información", "&Information"),
            Self::Verbose => either!("&Detallado", "Ver&bose"),
            Self::Success => either!("Auditoría c&orrecta", "Audit &Success"),
            Self::Failure => either!("Error de a&uditoría", "Audit &Failure"),
        }
    }
}

/// With nothing in it, everything fits.
#[derive(Clone, Default, PartialEq)]
pub struct Filter {
    kinds: Vec<Kind>,
    /// The place in `TIMES`.
    since: usize,
    sources: Vec<String>,
    wanted: Vec<RangeInclusive<u16>>,
    unwanted: Vec<RangeInclusive<u16>>,
    /// As it was written, to change it afterwards.
    numbers: String,
    /// What some of its data has.
    text: String,
}

/// `1,3,5-99,-76`: those with a minus in front are the ones that are not wanted.
type Ranges = (Vec<RangeInclusive<u16>>, Vec<RangeInclusive<u16>>);

fn parse_numbers(text: &str) -> Option<Ranges> {
    let (mut wanted, mut unwanted) = (Vec::new(), Vec::new());
    let parts = text.split([',', ';']).map(str::trim);
    for part in parts.filter(|part| !part.is_empty()) {
        let (target, part) = match part.strip_prefix('-') {
            Some(part) => (&mut unwanted, part),
            None => (&mut wanted, part),
        };
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let number = |text: &str| text.trim().parse::<u16>().ok();
        let (first, last) = (number(first)?, number(last)?);
        if first > last {
            return None;
        }
        target.push(first..=last);
    }
    Some((wanted, unwanted))
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn fits(&self, event: &Event) -> bool {
        self.fits_at(event, now())
    }

    fn fits_at(&self, event: &Event, now: u64) -> bool {
        const TICKS: u64 = 10_000_000;
        let has = |all: &[RangeInclusive<u16>]| all.iter().any(|one| one.contains(&event.id));
        let is_source = |name: &String| name.eq_ignore_ascii_case(&event.provider);
        let text = self.text.to_lowercase();
        let has_text = |value: &str| value.to_lowercase().contains(&text);
        (self.kinds.is_empty() || self.kinds.contains(&Kind::of(event)))
            && (self.since == 0 || now.saturating_sub(event.time) <= TIMES[self.since] * TICKS)
            && (self.sources.is_empty() || self.sources.iter().any(is_source))
            && (self.wanted.is_empty() || has(&self.wanted))
            && !has(&self.unwanted)
            && (text.is_empty() || event.data.iter().any(|(_, value)| has_text(value)))
    }

    /// Asks for another one. `None` if it is canceled.
    pub fn ask(&self, owner: Window) -> Option<Self> {
        let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
        let mut items = vec![
            label(either!("&Registrado:", "&Logged:"), [10, 12, 76, 10]),
            item(COMBO, DROP_DOWN, SINCE, "", [88, 10, 172, 90]),
            label(either!("Nivel:", "Event level:"), [10, 31, 76, 10]),
        ];
        for (at, kind) in KINDS.iter().enumerate() {
            let (column, row) = ((at % 2) as i16, (at / 2) as i16);
            let area = [88 + column * 88, 31 + row * 12, 84, 10];
            items.push(check(kind.name(), KIND + at as u16, area));
        }
        items.extend([
            label(either!("Orí&genes:", "E&vent sources:"), [10, 84, 76, 10]),
            field(ws::TAB_STOP, SOURCES, [88, 82, 172, 13]),
            label(
                either!("&Id. del evento:", "Event &IDs:"),
                [10, 102, 76, 10],
            ),
            field(ws::TAB_STOP, NUMBERS, [88, 100, 172, 13]),
            label(
                either!(
                    "Con comas y guiones. Un menos delante los quita: 1,3,5-99,-76",
                    "With commas and dashes. A minus in front excludes them: 1,3,5-99,-76"
                ),
                [88, 115, 172, 18],
            ),
            label(
                either!("Sus da&tos tienen:", "Data con&tains:"),
                [10, 137, 76, 10],
            ),
            field(ws::TAB_STOP, TEXT, [88, 135, 172, 13]),
            button(CLEAR, either!("&Borrar todo", "Clea&r"), [10, 158, 54, 15]),
            accept(either!("Aceptar", "OK"), [147, 158, 54, 15]),
            button(CANCEL, either!("Cancelar", "Cancel"), [206, 158, 54, 15]),
        ]);
        let put = |dialog: Window, filter: &Self| {
            for (at, kind) in KINDS.iter().enumerate() {
                set_checked(dialog, KIND + at as u16, filter.kinds.contains(kind));
            }
            dialog.item(SOURCES).set_text(&filter.sources.join(", "));
            dialog.item(NUMBERS).set_text(&filter.numbers);
            dialog.item(TEXT).set_text(&filter.text);
        };
        let start = |dialog: Window| {
            let times = [
                either!("En cualquier momento", "Any time"),
                either!("Última hora", "Last hour"),
                either!("Últimas 12 horas", "Last 12 hours"),
                either!("Últimas 24 horas", "Last 24 hours"),
                either!("Últimos 7 días", "Last 7 days"),
                either!("Últimos 30 días", "Last 30 days"),
            ];
            put_choices(dialog.item(SINCE), times.into_iter(), self.since);
            put(dialog, self);
        };
        let found = RefCell::new(None);
        let mut act = |dialog: Window, id: u16| {
            const SET_CHOSEN: u32 = 0x14E;
            match id {
                CLEAR => {
                    dialog.item(SINCE).send(SET_CHOSEN, 0, 0);
                    put(dialog, &Self::default());
                }
                OK => {
                    let text = |id: u16| dialog.item(id).text().trim().to_owned();
                    let numbers = text(NUMBERS);
                    let Some((wanted, unwanted)) = parse_numbers(&numbers) else {
                        dialog.error(either!(
                            "Los números no están bien escritos. Por ejemplo: 1,3,5-99,-76",
                            "The numbers are not well written. For example: 1,3,5-99,-76"
                        ));
                        return None;
                    };
                    let all = text(SOURCES);
                    let sources = all.split([',', ';']).map(str::trim);
                    let kinds = KINDS.iter().enumerate();
                    let kinds = kinds.filter(|(at, _)| is_checked(dialog, KIND + *at as u16));
                    *found.borrow_mut() = Some(Self {
                        kinds: kinds.map(|(_, kind)| *kind).collect(),
                        since: chosen(dialog, SINCE),
                        sources: sources
                            .filter(|one| !one.is_empty())
                            .map(str::to_owned)
                            .collect(),
                        wanted,
                        unwanted,
                        numbers,
                        text: text(TEXT),
                    });
                    return Some(1);
                }
                _ => {}
            }
            None
        };
        let title = either!("Filtrar registro actual", "Filter Current Log");
        open(owner, title, [270, 181], &items, &start, &mut act);
        found.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        let (wanted, unwanted) = parse_numbers("1, 3,5-99,-76").unwrap();
        assert_eq!(wanted, [1..=1, 3..=3, 5..=99]);
        assert_eq!(unwanted, [76..=76]);
        assert!(parse_numbers("").is_some());
        assert!(parse_numbers("a").is_none());
        assert!(parse_numbers("9-1").is_none());
    }

    #[test]
    fn fits() {
        let event = Event {
            id: 80,
            time: 5,
            provider: "Some".into(),
            level: level::ERROR,
            data: vec![(String::new(), "Hello".into())],
            ..Event::default()
        };
        let (wanted, unwanted) = parse_numbers("5-99,-76").unwrap();
        let filter = Filter {
            kinds: vec![Kind::Error],
            since: 1,
            sources: vec!["some".into()],
            wanted,
            unwanted,
            text: "hell".into(),
            ..Filter::default()
        };
        assert!(filter.fits_at(&event, 6));
        assert!(!filter.fits_at(&event, u64::MAX));
        assert!(!filter.fits_at(
            &Event {
                id: 76,
                ..event.clone()
            },
            6
        ));
        assert!(!filter.fits_at(&Event { level: 4, ..event }, 6));
        assert!(Filter::default().is_empty());
    }
}
