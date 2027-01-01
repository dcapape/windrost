//! Several frames in a row with a single answer. Those that are lost come later, after the ones that
//! followed them, and here they are put in order again (10.25 of the standard).

use crate::air::Received;
use alloc::vec::Vec;
use wifi::frame::Frame;

/// Something for the network, and whether it goes encrypted.
pub type Sent = (Vec<u8>, bool);

/// The numbers of the frames go from 0 to this one, and then they start again.
const NUMBERS: u16 = 0x1000;
/// How many there can be waiting for one that is missing.
pub const MOST: u16 = 64;
/// How long, in milliseconds.
const PATIENCE: u64 = 100;
/// The orders that are about this.
const BLOCKS: u8 = 3;

/// The network is going to send several in a row, all of them with a priority.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Begin {
    pub priority: u8,
    /// The number of the first one.
    pub first: u16,
    /// How many can be waiting at most.
    pub size: u16,
    /// So that the network knows what it is being answered.
    token: u8,
    timeout: [u8; 2],
}

/// What there is to do about this, because of what the network says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    Begin(Begin),
    /// It is not going to send them any more.
    End(u8),
    /// It takes those that this computer sends in a row.
    Accept {
        priority: u8,
        /// The number of the first one.
        first: u16,
        /// How many at most.
        size: u16,
    },
    /// It does not take them, or it no longer does.
    Refuse(u8),
}

impl Order {
    /// `None` if it is about something else.
    pub fn read(body: &[u8]) -> Option<Self> {
        const ASKS: u8 = 0;
        const ENDS: u8 = 2;
        /// The frames that are lost are sent again at once, which is what everyone does now.
        const AT_ONCE: u16 = 1 << 1;
        const IS_SENDER: u16 = 1 << 11;
        let half = |at: usize| Some(u16::from_le_bytes([*body.get(at)?, *body.get(at + 1)?]));
        match *body {
            [BLOCKS, ASKS, token, _, _, a, b, ..] => {
                let how = half(3)?;
                let size = match how >> 6 {
                    0 => MOST,
                    size => size.min(MOST),
                };
                let priority = (how >> 2 & 0xF) as u8;
                (how & AT_ONCE != 0 && priority < 8).then_some(Self::Begin(Begin {
                    priority,
                    first: half(7)? >> 4,
                    size,
                    token,
                    timeout: [a, b],
                }))
            }
            [BLOCKS, ENDS, ..] => {
                let how = half(2)?;
                let priority = (how >> 12) as u8;
                let is_sender = how & IS_SENDER != 0;
                (priority < 8).then_some(match is_sender {
                    true => Self::End(priority),
                    false => Self::Refuse(priority),
                })
            }
            _ => None,
        }
    }
}

impl Begin {
    /// What the network is answered. Each one goes alone, without others inside.
    pub fn answer(&self) -> Vec<u8> {
        const ANSWERS: u8 = 1;
        const AT_ONCE: u16 = 1 << 1;
        let how = AT_ONCE | u16::from(self.priority) << 2 | self.size << 6;
        let mut body = Vec::from([BLOCKS, ANSWERS, self.token, 0, 0]);
        body.extend(how.to_le_bytes());
        body.extend(self.timeout);
        body
    }
}

/// The network does not send again the ones before a number, and they are not waited for any more. It
/// is one of the short frames that the card may give or not.
pub fn read_skip(frame: &[u8]) -> Option<([u8; 6], u8, u16)> {
    const ASKS_WHICH: u8 = 0x84;
    const HAS_THEM_AS_NUMBERS: u16 = 1 << 2;
    let frame: &[u8; 20] = frame.first_chunk()?;
    let how = u16::from_le_bytes([frame[16], frame[17]]);
    let first = u16::from_le_bytes([frame[18], frame[19]]) >> 4;
    let from = frame[10..16].try_into().ok()?;
    let is_one = frame[0] == ASKS_WHICH && how & HAS_THEM_AS_NUMBERS != 0;
    (is_one && how >> 12 < 8).then_some((from, (how >> 12) as u8, first))
}

/// How far a number is from another one that goes before it.
fn after(number: u16, first: u16) -> u16 {
    number.wrapping_sub(first) % NUMBERS
}

/// The one of all the data that this computer sends.
const USUAL: u8 = 0;

/// What this computer sends in a row. While the network answers whether it takes them, nothing else
/// goes out: the card starts counting where it was said.
#[derive(Default)]
pub(crate) struct Sending {
    /// The network knows how to take them.
    pub is_possible: bool,
    stage: Stage,
    /// How many have gone out, which is the number of the next one.
    count: u16,
    tries: u8,
    held: Vec<Sent>,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Stage {
    #[default]
    Alone,
    Asked {
        until: u64,
    },
    /// The card is being told how it has gone.
    Known,
    InARow,
}

impl Sending {
    /// Before a frame goes out: true if it is kept for later. Then there may be something to ask the
    /// network, which is returned too.
    pub fn hold(&mut self, frame: &[u8], is_protected: bool, now: u64) -> (bool, Option<Vec<u8>>) {
        /// With less than this, it is not worth it.
        const LEAST: u16 = 16;
        const TRIES: u8 = 3;
        const ANSWER: u64 = 500;
        let is_one = frame.first() == Some(&wifi::frame::kind::PRIORITY_DATA)
            && crate::air::priority(frame) == Some(USUAL);
        if !is_one {
            return (false, None);
        }
        let is_waiting = matches!(self.stage, Stage::Asked { .. } | Stage::Known);
        let asks = self.is_possible && self.stage == Stage::Alone && self.tries < TRIES;
        // Each time that it does not want, it is asked later.
        if asks && self.count >= LEAST << (4 * self.tries) {
            self.tries += 1;
            self.held.push((frame.into(), is_protected));
            self.stage = Stage::Asked {
                until: now + ANSWER,
            };
            return (true, Some(self.question()));
        }
        if is_waiting {
            /// Those of a while: the rest are lost, as in any other queue that is full.
            const MOST: usize = 256;
            if self.held.len() < MOST {
                self.held.push((frame.into(), is_protected));
            }
            return (true, None);
        }
        self.count = (self.count + 1) % NUMBERS;
        (false, None)
    }

    fn question(&self) -> Vec<u8> {
        const ASKS: u8 = 0;
        const AT_ONCE: u16 = 1 << 1;
        let how = AT_ONCE | u16::from(USUAL) << 2 | MOST << 6;
        let mut body = Vec::from([BLOCKS, ASKS, self.tries]);
        body.extend(how.to_le_bytes());
        body.extend([0, 0]);
        body.extend((self.count << 4).to_le_bytes());
        body
    }

    /// Its answer, if this is it.
    pub fn answered(&mut self, body: &[u8]) -> Option<Order> {
        const ANSWERS: u8 = 1;
        let &[BLOCKS, ANSWERS, token, a, b, c, d, ..] = body else {
            return None;
        };
        if !matches!(self.stage, Stage::Asked { .. }) || token != self.tries {
            return None;
        }
        self.stage = Stage::Known;
        let how = u16::from_le_bytes([c, d]);
        let is_accepted = [a, b] == [0, 0] && how >> 6 != 0;
        Some(match is_accepted {
            true => Order::Accept {
                priority: USUAL,
                first: self.count,
                size: (how >> 6).min(MOST),
            },
            false => Order::Refuse(USUAL),
        })
    }

    /// The network no longer takes them. False if it did not before either.
    pub fn stop(&mut self) -> bool {
        let is_in_a_row = self.stage == Stage::InARow;
        if is_in_a_row {
            self.stage = Stage::Known;
        }
        is_in_a_row
    }

    pub fn is_late(&mut self, now: u64) -> bool {
        let is_late = matches!(self.stage, Stage::Asked { until } if now >= until);
        if is_late {
            self.stage = Stage::Known;
        }
        is_late
    }

    /// The card knows it: what was waiting goes out.
    pub fn go_on(&mut self, is_in_a_row: bool) -> Vec<Sent> {
        self.stage = if is_in_a_row {
            Stage::InARow
        } else {
            Stage::Alone
        };
        let held = core::mem::take(&mut self.held);
        self.count = (self.count + held.len() as u16) % NUMBERS;
        held
    }
}

/// Those of one priority.
struct Window {
    /// The next one to give.
    first: u16,
    /// Each place is that of a number, starting with the next one. A frame may bring several, and that
    /// is why there is a list.
    places: Vec<Vec<Received>>,
    /// Since when something has been waiting.
    since: Option<u64>,
    /// The first one of those that came together was not one that had already arrived.
    keeps: bool,
}

impl Window {
    fn new(begin: &Begin) -> Self {
        let mut places = Vec::new();
        places.resize_with(begin.size.clamp(1, MOST).into(), Vec::new);
        Self {
            first: begin.first % NUMBERS,
            places,
            since: None,
            keeps: false,
        }
    }

    /// Gives the next `count` ones, or what there is of them.
    fn advance(&mut self, count: u16, given: &mut Vec<Received>) {
        for place in self.places.iter_mut().take(count.into()) {
            given.append(place);
        }
        self.first = (self.first + count) % NUMBERS;
        let size = self.places.len();
        self.places.rotate_left(usize::from(count).min(size) % size);
    }

    /// And those that follow them, while none is missing.
    fn give_ready(&mut self, now: u64, given: &mut Vec<Received>) {
        let ready = self.places.iter().take_while(|one| !one.is_empty());
        let ready = ready.count() as u16;
        if ready > 0 {
            self.advance(ready, given);
        }
        let is_waiting = self.places.iter().any(|one| !one.is_empty());
        self.since = match is_waiting {
            false => None,
            // The one that is missing now is another one.
            true if ready > 0 => Some(now),
            true => self.since.or(Some(now)),
        };
    }

    fn take(&mut self, received: Received, number: u16, now: u64, given: &mut Vec<Received>) {
        let size = self.places.len() as u16;
        if received.is_next && !self.keeps {
            return;
        }
        if !received.is_next {
            self.give_ready(now, given);
        }
        let mut ahead = after(number, self.first);
        if ahead >= NUMBERS / 2 {
            // It has already been given, or it is no longer waited for, but the rest of the last one
            // may be coming.
            self.keeps = received.is_next;
            if received.is_next {
                given.push(received);
            }
            return;
        }
        if ahead >= size {
            // The network has gone on: the first ones are never going to arrive.
            self.advance(ahead + 1 - size, given);
            ahead = size - 1;
        }
        let place = &mut self.places[usize::from(ahead)];
        // The same one may arrive twice.
        self.keeps = received.is_next || place.is_empty();
        if self.keeps {
            place.push(received);
        }
        // The rest of this one may be about to arrive, and it goes before those that follow it, which
        // wait for the next one or for `release`.
        if ahead == 0 {
            self.advance(1, given);
            self.since = None;
        }
        self.since = self.since.or(Some(now));
    }

    fn skip(&mut self, first: u16, now: u64, given: &mut Vec<Received>) {
        let ahead = after(first, self.first);
        if ahead < NUMBERS / 2 {
            self.advance(ahead, given);
            self.give_ready(now, given);
        }
    }

    fn release(&mut self, now: u64, given: &mut Vec<Received>) {
        self.give_ready(now, given);
        let is_late = |since: u64| now.saturating_sub(since) >= PATIENCE;
        if self.since.is_some_and(is_late) {
            let missing = self.places.iter().take_while(|one| one.is_empty());
            let missing = missing.count() as u16;
            self.advance(missing, given);
            self.give_ready(now, given);
        }
    }
}

/// Those of all the priorities.
#[derive(Default)]
pub(crate) struct Windows([Option<Window>; 8]);

impl Windows {
    pub fn begin(&mut self, begin: &Begin) {
        self.0[usize::from(begin.priority & 7)] = Some(Window::new(begin));
    }

    /// What was waiting is given.
    pub fn end(&mut self, priority: u8, given: &mut Vec<Received>) {
        if let Some(window) = self.0[usize::from(priority & 7)].take() {
            given.extend(window.places.into_iter().flatten());
        }
    }

    /// Returns in `given` those that are already in order.
    pub fn take(&mut self, received: Received, now: u64, given: &mut Vec<Received>) {
        const HAS_PRIORITY: u8 = 0x80;
        const IS_EMPTY: u8 = 0x40;
        const IS_DATA: u8 = 0x08;
        let frame = &received.frame;
        let is_one = frame[0] & (0x0C | HAS_PRIORITY | IS_EMPTY) == IS_DATA | HAS_PRIORITY;
        let is_for_all = frame[4] & 1 != 0;
        let window = match crate::air::priority(frame) {
            Some(priority) if is_one && !is_for_all && priority < 8 => {
                self.0[usize::from(priority)].as_mut()
            }
            _ => None,
        };
        let number = Frame::read(frame).map(|one| one.sequence >> 4);
        match (window, number) {
            (Some(window), Some(number)) => window.take(received, number, now, given),
            _ => given.push(received),
        }
    }

    pub fn skip(&mut self, priority: u8, first: u16, now: u64, given: &mut Vec<Received>) {
        if let Some(window) = &mut self.0[usize::from(priority & 7)] {
            window.skip(first, now, given);
        }
    }

    /// Those that are ready, and those that have waited too long for one that is missing. It has to be
    /// called each time that there is nothing else to read.
    pub fn release(&mut self, now: u64, given: &mut Vec<Received>) {
        for window in self.0.iter_mut().flatten() {
            window.release(now, given);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wifi::{Band, Channel};

    fn one(number: u16, is_next: bool) -> Received {
        let mut frame = Vec::from([0x88, 2, 0, 0]);
        frame.extend([2; 18]);
        frame.extend((number << 4).to_le_bytes());
        frame.extend([5, 0]);
        Received {
            frame,
            channel: Channel {
                band: Band::Five,
                number: 36,
            },
            signal: -40,
            was_protected: false,
            key: 0,
            number: None,
            is_next,
        }
    }

    fn numbers(given: &mut Vec<Received>) -> Vec<u16> {
        let number = |one: Received| u16::from_le_bytes([one.frame[22], one.frame[23]]) >> 4;
        given.drain(..).map(number).collect()
    }

    fn windows(first: u16) -> (Windows, impl FnMut(&mut Windows, u16, u64) -> Vec<u16>) {
        let mut windows = Windows::default();
        let asks = [3, 0, 7, 2 | 5 << 2, 0, 0, 0, 0, 0];
        let Some(Order::Begin(mut begin)) = Order::read(&asks) else {
            panic!("it asks");
        };
        assert_eq!((begin.priority, begin.size), (5, 64));
        begin.first = first;
        windows.begin(&begin);
        let mut given = Vec::new();
        let hear = move |windows: &mut Windows, number: u16, now: u64| {
            windows.take(one(number, false), now, &mut given);
            windows.release(now, &mut given);
            numbers(&mut given)
        };
        (windows, hear)
    }

    #[test]
    fn they_are_put_in_order() {
        let (mut windows, mut hear) = windows(4094);
        assert_eq!(hear(&mut windows, 4094, 0), [4094]);
        assert_eq!(hear(&mut windows, 0, 0), []);
        assert_eq!(hear(&mut windows, 1, 0), []);
        // The same one again, and one that has already been given.
        assert_eq!(hear(&mut windows, 1, 0), []);
        assert_eq!(hear(&mut windows, 4094, 0), []);
        assert_eq!(hear(&mut windows, 4095, 0), [4095, 0, 1]);
        assert_eq!(hear(&mut windows, 2, 0), [2]);
    }

    #[test]
    fn one_that_never_arrives() {
        let (mut windows, mut hear) = windows(10);
        assert_eq!(hear(&mut windows, 11, 50), []);
        assert_eq!(hear(&mut windows, 13, 60), []);
        let mut given = Vec::new();
        windows.release(149, &mut given);
        assert_eq!(numbers(&mut given), []);
        windows.release(150, &mut given);
        assert_eq!(numbers(&mut given), [11]);
        // The next one has its own time.
        windows.release(249, &mut given);
        assert_eq!(numbers(&mut given), []);
        windows.release(250, &mut given);
        assert_eq!(numbers(&mut given), [13]);
        // The network goes on, or says it.
        assert_eq!(hear(&mut windows, 15, 300), []);
        assert_eq!(hear(&mut windows, 14 + 64, 300), [15]);
        windows.skip(5, 14 + 65, 300, &mut given);
        assert_eq!(numbers(&mut given), [78]);
        assert_eq!(hear(&mut windows, 1000, 300), []);
        windows.end(5, &mut given);
        assert_eq!(numbers(&mut given), [1000]);
        // Without that, they are given as they come.
        assert_eq!(hear(&mut windows, 3, 300), [3]);
    }

    #[test]
    fn several_in_the_same_one() {
        let (mut windows, _) = windows(0);
        let mut given = Vec::new();
        for (number, is_next) in [(1, false), (1, true), (0, false), (0, true), (1, true)] {
            windows.take(one(number, is_next), 0, &mut given);
        }
        assert_eq!(numbers(&mut given), [0, 0, 1, 1, 1]);
        // The whole of it again.
        for is_next in [false, true, true] {
            windows.take(one(1, is_next), 0, &mut given);
        }
        assert_eq!(numbers(&mut given), []);
    }

    #[test]
    fn what_is_sent() {
        let mut sending = Sending {
            is_possible: true,
            ..Sending::default()
        };
        let frame = [&[0x88, 1][..], &[0; 22], &[0, 0, 7]].concat();
        for _ in 0..16 {
            assert_eq!(sending.hold(&frame, true, 0), (false, None));
        }
        // It asks, and nothing else goes out meanwhile, except what is not of this.
        let asks = Vec::from([3, 0, 1, 2, 16, 0, 0, 0, 1]);
        assert_eq!(sending.hold(&frame, true, 0), (true, Some(asks)));
        assert_eq!(sending.hold(&frame, true, 0), (true, None));
        assert_eq!(sending.hold(&[0xD0; 30], false, 0), (false, None));
        assert_eq!(sending.answered(&[3, 1, 9, 0, 0, 2, 8, 0, 0]), None);
        let accepts = Order::Accept {
            priority: 0,
            first: 16,
            size: 32,
        };
        assert_eq!(
            sending.answered(&[3, 1, 1, 0, 0, 2, 8, 0, 0]),
            Some(accepts)
        );
        assert_eq!(sending.hold(&frame, true, 0), (true, None));
        assert_eq!(sending.go_on(true).len(), 3);
        assert_eq!((sending.count, sending.is_late(1000)), (19, false));
        assert_eq!(sending.hold(&frame, true, 0), (false, None));
        // It no longer wants them. Later it is asked again, and it says nothing.
        assert!(sending.stop());
        assert!(sending.go_on(false).is_empty());
        for _ in 20..256 {
            assert_eq!(sending.hold(&frame, true, 0), (false, None));
        }
        assert!(sending.hold(&frame, true, 0).1.is_some());
        assert!(!sending.is_late(499));
        assert!(sending.is_late(500));
        assert_eq!(sending.go_on(false).len(), 1);
    }

    #[test]
    fn what_is_said() {
        let asks = [3, 0, 9, 2 | 1 << 2 | 1 << 6, 1, 4, 5, 0x30, 0x12, 0];
        let Some(Order::Begin(begin)) = Order::read(&asks) else {
            panic!("it asks");
        };
        assert_eq!((begin.priority, begin.size, begin.first), (1, 5, 0x123));
        let answer = [3, 1, 9, 0, 0, 2 | 1 << 2 | 1 << 6, 1, 4, 5];
        assert_eq!(begin.answer(), answer);
        let ends = [3, 2, 0, 1 << 3 | 6 << 4, 1, 0];
        assert_eq!(Order::read(&ends), Some(Order::End(6)));
        let refuses = [3, 2, 0, 6 << 4, 1, 0];
        assert_eq!(Order::read(&refuses), Some(Order::Refuse(6)));
        for body in [&[3, 2, 0][..], &[3, 0, 1], &[3], &[], &[4, 0, 0]] {
            assert_eq!(Order::read(body), None);
        }
        let mut skips = [0; 20];
        (skips[0], skips[16], skips[17]) = (0x84, 1 << 2, 5 << 4);
        (skips[10..16]).fill(7);
        skips[18..].copy_from_slice(&[0x30, 0x12]);
        assert_eq!(read_skip(&skips), Some(([7; 6], 5, 0x123)));
        assert_eq!(read_skip(&skips[..19]), None);
    }
}
