//! From keyboard codes to Windows virtual keys and characters, with the layout in use, and what the
//! accessibility options do with the keys before anyone sees them.

use crate::layouts;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::keyboard::{
    Given, KeyboardOptions, Layout, NEXT, PREVIOUS, SPANISH, flag, header, mark,
};
use comun::nt::console::{
    CAPS_LOCK, ENHANCED, InputRecord, LEFT_ALT, LEFT_CONTROL, NUM_LOCK, RIGHT_ALT, RIGHT_CONTROL,
    SCROLL_LOCK, SHIFT,
};

pub mod key {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const PAUSE: u16 = 0x13;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;
    pub const NUMPAD0: u16 = 0x60;
    pub const DECIMAL: u16 = 0x6E;
    pub const NUM_LOCK: u16 = 0x90;
    pub const SCROLL: u16 = 0x91;
}

/// A key as it is on the keyboard: its code, and whether it is one of the extended ones.
type Place = (u8, bool);

/// Those that go with others: Shift, Control, Alt and Windows, on both sides.
const WITH_OTHERS: [Place; 8] = [
    (0x2A, false),
    (0x36, false),
    (0x1D, false),
    (0x1D, true),
    (0x38, false),
    (0x38, true),
    (0x5B, true),
    (0x5C, true),
];

/// One of those that stay pressed on their own.
struct Stuck {
    place: Place,
    /// Until it is pressed again, and not only for the next key.
    is_locked: bool,
}

/// State of the keyboard between one code and the next.
pub struct Keyboard {
    /// The rest of a key of several codes is yet to arrive.
    extended: bool,
    skip: u8,
    /// Pressed modifiers and active locks.
    state: u32,
    /// The virtual keys that are held, one bit each.
    held: [u32; 8],
    accent: Option<u16>,
    /// What has been completed and nobody has taken yet.
    ready: VecDeque<InputRecord>,
    stuck: Vec<Stuck>,
    /// The one of those that go with others that has been pressed without any other.
    alone: Option<Place>,
    /// The keys that are physically held and count, with when each one last did.
    down: Vec<(Place, u64)>,
    /// The last one that was released, and when.
    released: Option<(Place, u64)>,
    /// A key that has not been held for long enough yet, and since when.
    waiting: Option<(Place, u64)>,
    /// Whether the one held has already repeated.
    has_repeated: bool,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            extended: false,
            skip: 0,
            // PCs boot with the numeric keypad enabled.
            state: NUM_LOCK,
            held: [0; 8],
            accent: None,
            ready: VecDeque::new(),
            stuck: Vec::new(),
            alone: None,
            down: Vec::new(),
            released: None,
            waiting: None,
            has_repeated: false,
        }
    }

    /// The next event, if there is any.
    pub fn take(&mut self) -> Option<InputRecord> {
        self.ready.pop_front()
    }

    /// Handles a code of the keyboard. `now` is in milliseconds.
    pub fn feed(&mut self, code: u8, now: u64) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        match code {
            0xE0 => {
                self.extended = true;
                return;
            }
            // Pause: E1 1D 45, and the same on release.
            0xE1 => {
                self.skip = 2;
                return;
            }
            // Replies of the keyboard to the commands.
            0xFA | 0xFE | 0x00 | 0xFF => return,
            _ => {}
        }
        let extended = core::mem::take(&mut self.extended);
        let place = (code & 0x7F, extended);
        if extended && matches!(place.0, 0x2A | 0x36) {
            return; // fake shifts around the editing keys
        }
        let options = layouts::options();
        self.filter(place, code & 0x80 == 0, &options, now);
    }

    /// Handles a key of another keyboard, which has already been made out.
    pub fn handle(&mut self, place: (u8, bool), down: bool, now: u64) {
        self.filter(place, down, &layouts::options(), now);
    }

    /// The lights that a keyboard has to have on, as the USB ones are told.
    pub fn lights(&self) -> u8 {
        let lights = [NUM_LOCK, CAPS_LOCK, SCROLL_LOCK].into_iter().enumerate();
        lights
            .filter(|(_, lock)| self.state & lock != 0)
            .fold(0, |all, (bit, _)| all | 1 << bit)
    }

    /// Leaves out the short and the repeated presses, if asked to.
    fn filter(&mut self, place: Place, down: bool, options: &KeyboardOptions, now: u64) {
        let is_filtered = options.filter & flag::ON != 0;
        let is_held = self.down.iter().any(|(held, _)| *held == place);
        if !down {
            if self.waiting.is_some_and(|(waiting, _)| waiting == place) {
                self.waiting = None;
                return;
            }
            self.released = Some((place, now));
            // One that was left out when pressed is also left out when released.
            if is_held || !is_filtered {
                self.down.retain(|(held, _)| *held != place);
                self.stick(place, false, options);
            }
            return;
        }
        if !is_filtered {
            if !is_held {
                self.down.push((place, now));
            }
            self.stick(place, true, options);
            return;
        }
        if is_held {
            let since = |(held, at): &(Place, u64)| (*held == place).then(|| now - at);
            let passed = self.down.iter().find_map(since).unwrap_or(0);
            let least = match self.has_repeated {
                true => options.repeat,
                false => options.repeat_delay,
            };
            // With the bounces left out, the times of the repetition are those of the keyboard.
            if options.bounce != 0 || least != 0 && passed >= least as u64 {
                self.has_repeated = true;
                self.down.retain(|(held, _)| *held != place);
                self.down.push((place, now));
                self.stick(place, true, options);
            }
            return;
        }
        let is_bounce =
            |(last, at): (Place, u64)| last == place && now - at < options.bounce as u64;
        if self.released.is_some_and(is_bounce) {
            return;
        }
        if options.wait != 0 {
            if self.waiting.is_none_or(|(waiting, _)| waiting != place) {
                self.waiting = Some((place, now));
            }
            return;
        }
        self.accept(place, options, now);
    }

    fn accept(&mut self, place: Place, options: &KeyboardOptions, now: u64) {
        self.has_repeated = false;
        self.down.push((place, now));
        self.stick(place, true, options);
    }

    /// When the one that is waiting will have been held for long enough.
    pub fn due(&self) -> Option<u64> {
        let (_, since) = self.waiting?;
        Some(since + layouts::options().wait as u64)
    }

    /// Time has gone by.
    pub fn check(&mut self, now: u64) {
        if self.due().is_some_and(|due| now >= due)
            && let Some((place, _)) = self.waiting.take()
        {
            self.accept(place, &layouts::options(), now);
        }
    }

    /// Those that go with others stay pressed until the next key, if asked to.
    fn stick(&mut self, place: Place, down: bool, options: &KeyboardOptions) {
        if options.sticky & flag::ON == 0 {
            self.release(true);
            self.press(place.0, place.1, down);
            return;
        }
        let is_with_others = WITH_OTHERS.contains(&place);
        let at = self.stuck.iter().position(|stuck| stuck.place == place);
        if !is_with_others {
            self.alone = None;
            let is_together = down && self.down.iter().any(|(held, _)| WITH_OTHERS.contains(held));
            self.press(place.0, place.1, down);
            if is_together && options.sticky & flag::TOGETHER_OFF != 0 {
                let sticky = options.sticky & !flag::ON;
                _ = layouts::set_options(KeyboardOptions { sticky, ..*options });
                self.release(true);
            } else if down {
                self.release(false);
            }
            return;
        }
        if down {
            let is_repeated = self.alone == Some(place);
            self.alone = Some(place);
            // The one that is stuck is still pressed for everybody.
            if at.is_none() && !is_repeated {
                self.press(place.0, place.1, true);
            }
            return;
        }
        let was_alone = self.alone.take() == Some(place);
        match at {
            _ if !was_alone => {
                if let Some(at) = at {
                    self.stuck.remove(at);
                }
                self.press(place.0, place.1, false);
            }
            None => self.stuck.push(Stuck {
                place,
                is_locked: false,
            }),
            Some(at) if !self.stuck[at].is_locked && options.sticky & flag::LOCKS != 0 => {
                self.stuck[at].is_locked = true;
            }
            Some(at) => {
                self.stuck.remove(at);
                self.press(place.0, place.1, false);
            }
        }
    }

    /// Releases those that were pressed for only one key, or all of them.
    pub fn release(&mut self, all: bool) {
        let mut at = 0;
        while at < self.stuck.len() {
            if all || !self.stuck[at].is_locked {
                let (scan, extended) = self.stuck.remove(at).place;
                self.press(scan, extended, false);
            } else {
                at += 1;
            }
        }
    }

    /// A key that counts, from the keyboard or from a program.
    pub fn press(&mut self, scan: u8, extended: bool, down: bool) {
        let words = layouts::current();
        let layout = Layout::new(&words).or(Layout::new(&SPANISH));
        let layout = layout.expect("la española siempre vale");
        let Some(key) = self.identify(&layout, scan, extended) else {
            return;
        };
        self.update_state(&layout, key, extended, down);
        let given = self.given(&layout, key);
        let mut units: [u16; 2] = [0; 2];
        let mut several: &[u16] = &units[..1];
        match given {
            Given::Character(unit) if !down => {
                units[0] = unit;
                several = &units[..1];
            }
            Given::Character(unit) => {
                let count = self.after_accent(&layout, key, unit, &mut units);
                several = &units[..count.max(1)];
            }
            Given::Accent(unit) if down => {
                let count = self.accent(&layout, unit, &mut units);
                several = &units[..count.max(1)];
            }
            Given::Several(all) if down && !all.is_empty() => {
                self.accent = None;
                several = all;
            }
            _ => {}
        }
        // What does not fit in one key is typed by another one like it.
        for &character in several {
            self.ready.push_back(InputRecord {
                kind: InputRecord::KEY,
                down: down as u32,
                repeat: 1,
                key,
                scan: scan as u16,
                character,
                state: self.state | if extended { ENHANCED } else { 0 },
                ..InputRecord::default()
            });
        }
    }

    /// Its virtual key. Those that are on both sides have only one, as in the messages.
    fn identify(&self, layout: &Layout, scan: u8, extended: bool) -> Option<u16> {
        const BREAK: Place = (0x46, true);
        if (scan, extended) == BREAK {
            return Some(key::PAUSE);
        }
        let found = layout.key(scan, extended);
        let own = found & 0xFF;
        // The numeric keypad types numbers or, without its lock or with Shift, moves the cursor.
        let is_number =
            found & mark::NUMERIC != 0 && self.state & NUM_LOCK != 0 && self.state & SHIFT == 0;
        Some(match own {
            0 => return None,
            0xA0 | 0xA1 => key::SHIFT,
            0xA2 | 0xA3 => key::CONTROL,
            0xA4 | 0xA5 => key::MENU,
            key::DELETE if is_number => key::DECIMAL,
            _ if is_number => {
                const DIGITS: [u16; 10] = [
                    key::INSERT,
                    key::END,
                    key::DOWN,
                    key::NEXT,
                    key::LEFT,
                    0x0C,
                    key::RIGHT,
                    key::HOME,
                    key::UP,
                    key::PRIOR,
                ];
                let digit = DIGITS.iter().position(|&other| other == own);
                digit.map_or(own, |digit| key::NUMPAD0 + digit as u16)
            }
            _ => own,
        })
    }

    fn is_held(&self, key: u16) -> bool {
        self.held[key as usize / 32 % 8] & 1 << (key % 32) != 0
    }

    fn update_state(&mut self, layout: &Layout, key: u16, extended: bool, down: bool) {
        let is_repeated = down && self.is_held(key);
        let held = &mut self.held[key as usize / 32 % 8];
        match down {
            true => *held |= 1 << (key % 32),
            false => *held &= !(1 << (key % 32)),
        }
        let held = match (key, extended) {
            (key::SHIFT, _) => SHIFT,
            (key::CONTROL, false) => LEFT_CONTROL,
            (key::CONTROL, true) => RIGHT_CONTROL,
            (key::MENU, false) => LEFT_ALT,
            // AltGr is equivalent to Control and Alt at once.
            (key::MENU, true) if layout.has(header::HAS_ALT_GR) => RIGHT_ALT | LEFT_CONTROL,
            (key::MENU, true) => RIGHT_ALT,
            _ => 0,
        };
        if !down {
            // It may have been pressed with a layout in which it was something else.
            let more = if (key, extended) == (key::MENU, true) && !self.is_held(key::CONTROL) {
                LEFT_CONTROL
            } else {
                0
            };
            self.state &= !(held | more);
            return;
        }
        self.state |= held;
        let shift_unlocks = layout.has(header::SHIFT_UNLOCKS);
        let lock = match key {
            key::CAPITAL if shift_unlocks => {
                self.state |= CAPS_LOCK;
                return;
            }
            key::SHIFT if shift_unlocks => {
                self.state &= !CAPS_LOCK;
                return;
            }
            key::CAPITAL => CAPS_LOCK,
            key::NUM_LOCK => NUM_LOCK,
            key::SCROLL => SCROLL_LOCK,
            _ => return,
        };
        // While it is held it only counts once.
        if is_repeated {
            return;
        }
        self.state ^= lock;
        if layouts::options().toggle & flag::ON != 0 {
            const HIGH: u32 = 1000;
            const LOW: u32 = 500;
            crate::sound::beep(if self.state & lock != 0 { HIGH } else { LOW });
        }
    }

    /// What a key gives, without taking the accents into account.
    fn given<'a>(&self, layout: &Layout<'a>, key: u16) -> Given<'a> {
        let is_held = |other: u8| match other as u16 {
            key::SHIFT => self.state & SHIFT != 0,
            key::CONTROL => self.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0,
            key::MENU => self.state & (LEFT_ALT | RIGHT_ALT) != 0,
            other => self.is_held(other),
        };
        let has_capitals = self.state & CAPS_LOCK != 0;
        layout.give(key as u8, layout.combination(is_held), has_capitals)
    }

    /// Puts what a character types after the accent that was waiting, and says how much it is.
    fn after_accent(
        &mut self,
        layout: &Layout,
        key: u16,
        unit: u16,
        target: &mut [u16; 2],
    ) -> usize {
        target[0] = unit;
        let Some(accent) = self.accent.take() else {
            return 1;
        };
        if matches!(key, key::BACK | key::ESCAPE) {
            target[0] = 0;
            return 0;
        }
        match layout.compose(accent, unit) {
            Some((both, false)) => {
                target[0] = both;
                1
            }
            Some((both, true)) => {
                self.accent = Some(both);
                target[0] = 0;
                0
            }
            // They do not combine: both, one after the other.
            None => {
                *target = [accent, unit];
                2
            }
        }
    }

    fn accent(&mut self, layout: &Layout, unit: u16, target: &mut [u16; 2]) -> usize {
        let Some(before) = self.accent.replace(unit) else {
            return 0;
        };
        match layout.compose(before, unit) {
            Some((both, true)) => {
                self.accent = Some(both);
                0
            }
            Some((both, false)) => {
                self.accent = None;
                target[0] = both;
                1
            }
            None => {
                self.accent = None;
                *target = [before, unit];
                2
            }
        }
    }
}

/// A key that is not on the keyboard and only types a character (`VK_PACKET`).
pub fn packet(character: u16, down: bool) -> InputRecord {
    InputRecord {
        kind: InputRecord::KEY,
        down: down as u32,
        repeat: 1,
        key: 0xE7,
        character,
        ..InputRecord::default()
    }
}

/// Follows Alt with Shift, which changes the keyboard if nothing else is pressed in between.
pub struct Switch {
    is_armed: bool,
}

impl Switch {
    pub const fn new() -> Self {
        Self { is_armed: false }
    }

    /// Returns whether the key was the one that changes it, and nobody else should see it.
    pub fn watch(&mut self, record: &InputRecord, has_windows: bool) -> bool {
        const SPACE: u16 = 0x20;
        let down = record.down != 0;
        if !layouts::has_several() {
            self.is_armed = false;
            return false;
        }
        if record.key == SPACE && has_windows {
            if down {
                let is_back = record.state & SHIFT != 0;
                switch(if is_back { PREVIOUS } else { NEXT });
            }
            return true;
        }
        let state = record.state & (SHIFT | LEFT_ALT | RIGHT_ALT | LEFT_CONTROL | RIGHT_CONTROL);
        match record.key {
            key::SHIFT | key::MENU if down => self.is_armed = state == SHIFT | LEFT_ALT,
            key::SHIFT | key::MENU => {
                if core::mem::take(&mut self.is_armed) {
                    switch(NEXT);
                }
            }
            _ => self.is_armed = false,
        }
        false
    }
}

fn switch(to: u32) {
    // With only one there is nothing to change.
    _ = layouts::switch(to);
}
