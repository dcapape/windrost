//! The items of a view in groups: those with the same letter, from the same week…

use super::State;
use super::entries::Entry;
use super::native::*;
use crate::columns::{self, Facts};
use crate::text::*;
use crate::wininet::dates::SystemTime;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Some consecutive items with the same title.
pub struct Group {
    title: String,
    first: usize,
    count: usize,
}

/// Which group something belongs to: its order and its title.
#[derive(Clone, PartialEq)]
struct Key(u32, Vec<u16>);

/// What says nothing always goes at the end.
const UNKNOWN: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimeAsFileTime(target: *mut u64);
}

/// Puts them in groups, without changing the order within each one.
pub fn arrange(this: &State, entries: &mut Vec<Entry>) -> Vec<Group> {
    let Some(column) = this.group.get() else {
        return Vec::new();
    };
    let is_down = this.groups_descending.get();
    let mut now = 0;
    // SAFETY: the destination is valid.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let today = columns::local(now);
    let mut all: Vec<(Key, Entry)> = core::mem::take(entries)
        .into_iter()
        // SAFETY: the folder is that of the view.
        .map(|entry| (unsafe { key(this, &entry, column, &today) }, entry))
        .collect();
    all.sort_by(|(one, _), (other, _)| {
        let is_known = one.0 == UNKNOWN;
        let by_known = is_known.cmp(&(other.0 == UNKNOWN));
        let by_title = || columns::by_name(&one.1, &other.1);
        let order = one.0.cmp(&other.0).then_with(by_title);
        by_known.then(if is_down { order.reverse() } else { order })
    });
    let mut groups: Vec<(Key, Group)> = Vec::new();
    for (at, (key, entry)) in all.into_iter().enumerate() {
        entries.push(entry);
        match groups.last_mut() {
            Some((last, group)) if last.0 == key.0 && is_same(&last.1, &key.1) => group.count += 1,
            _ => {
                let title = String::from_utf16_lossy(&key.1);
                let group = Group {
                    title,
                    first: at,
                    count: 1,
                };
                groups.push((key, group));
            }
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

fn is_same(one: &[u16], other: &[u16]) -> bool {
    columns::by_name(one, other) == Ordering::Equal
}

unsafe fn key(this: &State, entry: &Entry, column: usize, today: &SystemTime) -> Key {
    let named = |order: u32, title: &str| Key(order, wide(title));
    match (column, &entry.facts) {
        (columns::NAME, _) => by_letter(&entry.name),
        (columns::SIZE, Some(facts)) if !facts.is_folder() => by_size(facts.size),
        (columns::TIME, Some(facts)) if !entry.is_drive() && facts.time != 0 => {
            by_date(facts, today)
        }
        (columns::SIZE | columns::TIME, Some(_)) => named(UNKNOWN, "Sin especificar"),
        // The rest, by what is read in the column. SAFETY: the caller guarantees it.
        _ => match unsafe { super::entries::text(this.folder.0, entry, column) } {
            text if text.is_empty() => named(UNKNOWN, "Sin especificar"),
            text => Key(0, text),
        },
    }
}

fn by_letter(name: &[u16]) -> Key {
    let first = name.first().copied().unwrap_or(0);
    let first = char::from_u32(first as u32).unwrap_or(' ');
    // Accented letters go with their plain ones.
    let plain = match first.to_lowercase().next().unwrap_or(' ') {
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'å' | 'æ' | 'ç' | 'é' | 'è' | 'ë' | 'ê' => 'a',
        'í' | 'ì' | 'ï' | 'î' | 'ñ' | 'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'ø' => 'i',
        'ú' | 'ù' | 'ü' | 'û' | 'ý' | 'ÿ' => 'q',
        other => other,
    };
    let (order, title) = match plain {
        '0'..='9' => (1, "0 - 9"),
        'a'..='h' => (2, "A - H"),
        'i'..='p' => (3, "I - P"),
        'q'..='z' => (4, "Q - Z"),
        other if other.is_alphabetic() => (5, "Otros"),
        _ => (0, "Símbolos"),
    };
    Key(order, wide(title))
}

fn by_size(size: u64) -> Key {
    const MEGA: u64 = 1 << 20;
    const GIGA: u64 = 1 << 30;
    let (order, title) = match size {
        0 => (0, "Vacío (0 KB)"),
        1..=0x4000 => (1, "Muy pequeño (0 - 16 KB)"),
        size if size <= MEGA => (2, "Pequeño (16 KB - 1 MB)"),
        size if size <= 128 * MEGA => (3, "Mediano (1 - 128 MB)"),
        size if size <= GIGA => (4, "Grande (128 MB - 1 GB)"),
        size if size <= 4 * GIGA => (5, "Muy grande (1 - 4 GB)"),
        _ => (6, "Enorme (>4 GB)"),
    };
    Key(order, wide(title))
}

/// The days since a starting point, to subtract them.
fn day(date: &SystemTime) -> i64 {
    let (year, month) = (date.year as i64, date.month as i64);
    // The year starts in March, so the extra day ends up at the end.
    let (year, month) = match month {
        ..=2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400;
    days + (month * 306 + 5) / 10 + date.day as i64
}

fn by_date(facts: &Facts, today: &SystemTime) -> Key {
    let date = columns::local(facts.time);
    let (now, then) = (day(today), day(&date));
    // The week starts on Monday, and here Sunday is zero.
    let monday = now - (today.week_day as i64 + 6) % 7;
    let month = |date: &SystemTime| date.year as i64 * 12 + date.month as i64;
    let months = month(today) - month(&date);
    // From oldest to newest.
    let (order, title) = match now - then {
        ..0 => (9, "Más adelante"),
        0 => (8, "Hoy"),
        1 => (7, "Ayer"),
        _ if then >= monday => (6, "A principios de esta semana"),
        _ if then >= monday - 7 => (5, "La semana pasada"),
        _ if months == 0 => (4, "A principios de este mes"),
        _ if months == 1 => (3, "El mes pasado"),
        _ if date.year == today.year => (2, "A principios de este año"),
        _ => (1, "Hace mucho tiempo"),
    };
    Key(order, wide(title))
}

/// Puts the titles in the list, which already knows how many items there are.
pub fn show(this: &State, groups: &[Group]) {
    /// `LVGROUP`.
    #[repr(C)]
    #[derive(Default)]
    struct Raw {
        size: u32,
        mask: u32,
        header: u64,
        header_room: i32,
        footer: u64,
        footer_room: i32,
        id: i32,
        state_mask: u32,
        state: u32,
        align: u32,
        /// The other three texts, with their room.
        texts: [u64; 6],
        below: u64,
        below_room: i32,
        images: [i32; 2],
        first: i32,
        count: u32,
        subset: u64,
        subset_room: i32,
    }
    const { assert!(size_of::<Raw>() == 152) };
    const HEADER: u32 = 1;
    const STATE: u32 = 4;
    const ID: u32 = 0x10;
    const ITEMS: u32 = 0x4000;
    const COLLAPSIBLE: u32 = 8;
    const LAST: u64 = u64::MAX;
    this.send(list::USE_GROUPS, 0, 0);
    this.send(list::REMOVE_GROUPS, 0, 0);
    if groups.is_empty() {
        return;
    }
    for (id, group) in (0..).zip(groups) {
        let title = terminated(&wide(&alloc::format!("{} ({})", group.title, group.count)));
        let raw = Raw {
            size: size_of::<Raw>() as u32,
            mask: HEADER | STATE | ID | ITEMS,
            header: title.as_ptr() as u64,
            id,
            state_mask: COLLAPSIBLE,
            state: COLLAPSIBLE,
            first: group.first as i32,
            count: group.count as u32,
            ..Raw::default()
        };
        this.send(list::INSERT_GROUP, LAST, &raw const raw as u64);
    }
    this.send(list::USE_GROUPS, 1, 0);
}

/// Changes which column they are grouped by. Without any, they are no longer grouped.
pub unsafe fn set(this: &State, column: Option<usize>, descending: bool) {
    this.group.set(column);
    this.groups_descending.set(descending);
    if this.control.get() != 0 {
        // SAFETY: the caller guarantees it.
        unsafe { super::reload(this) };
    }
}
