//! Several frames in a row with a single answer. The chip answers them, but it gives them as they come:
//! those that are lost arrive after the ones that followed them, and here they are put in order again. It
//! also has to be told which ones are taken and asked for.

use crate::orders::{address, half};
use crate::packet::Arrived;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi::Mac;

/// The numbers of the frames go from 0 to this one, and then they start again.
const NUMBERS: u16 = 0x1000;
/// How many there can be waiting for one that is missing.
const MOST: u16 = 64;
/// They are answered at once.
const AT_ONCE: u16 = 1 << 1;
/// The size of the news with which the network asks for it, and of the orders that ask and answer.
const ASKS: usize = 14;

/// How far a number is from another one that goes before it.
fn after(number: u16, first: u16) -> u16 {
    number.wrapping_sub(first) % NUMBERS
}

enum Place {
    Missing,
    /// It is not going to come, because the chip has done something else with it.
    Nothing,
    Here(Arrived),
}

/// Those of one priority.
struct Window {
    /// The next one to give, once one has arrived.
    first: Option<u16>,
    /// Where the network says that it begins.
    said: u16,
    /// Each place is that of a number, starting with the next one.
    places: VecDeque<Place>,
    /// Since when something has been waiting.
    since: Option<u64>,
}

impl Window {
    fn new(said: u16) -> Self {
        Self {
            first: None,
            said,
            places: (0..MOST).map(|_| Place::Missing).collect(),
            since: None,
        }
    }

    /// The next one. It is not known whether what the network said is the number or has the one of the
    /// piece below, so it is only believed if what arrives is near.
    fn first(&mut self, number: u16) -> u16 {
        let said = [self.said, self.said >> 4];
        let near = said.into_iter().find(|&one| after(number, one) < MOST);
        *self.first.get_or_insert(near.unwrap_or(number) % NUMBERS)
    }

    /// Gives the next `count` ones, or what there is of them.
    fn advance(&mut self, count: u16, given: &mut Vec<Arrived>) {
        for _ in 0..count.min(MOST) {
            if let Some(Place::Here(one)) = self.places.pop_front() {
                given.push(one);
            }
            self.places.push_back(Place::Missing);
        }
        if let Some(first) = &mut self.first {
            *first = (*first + count) % NUMBERS;
        }
    }

    /// And those that follow them, while none is missing.
    fn give_ready(&mut self, now: u64, given: &mut Vec<Arrived>) {
        let is_ready = |one: &&Place| !matches!(one, Place::Missing);
        let ready = self.places.iter().take_while(is_ready).count() as u16;
        self.advance(ready, given);
        let is_waiting = self.places.iter().any(|one| is_ready(&one));
        self.since = match is_waiting {
            false => None,
            // The one that is missing now is another one.
            true if ready > 0 => Some(now),
            true => self.since.or(Some(now)),
        };
    }

    fn take(&mut self, number: u16, place: Place, now: u64, given: &mut Vec<Arrived>) {
        let mut ahead = after(number, self.first(number));
        if ahead >= NUMBERS / 2 {
            // It has already been given, or it is no longer waited for.
            return;
        }
        if ahead >= MOST {
            // The network has gone on: the first ones are never going to arrive.
            self.advance(ahead + 1 - MOST, given);
            ahead = MOST - 1;
        }
        // The same one may arrive twice.
        if let Some(own @ Place::Missing) = self.places.get_mut(usize::from(ahead)) {
            *own = place;
        }
        self.give_ready(now, given);
    }

    /// The ones before that number do not come.
    fn skip(&mut self, number: u16, now: u64, given: &mut Vec<Arrived>) {
        let ahead = after(number, self.first(number));
        if ahead < NUMBERS / 2 {
            self.advance(ahead, given);
            self.give_ready(now, given);
        }
    }

    fn release(&mut self, now: u64, given: &mut Vec<Arrived>) {
        /// In milliseconds.
        const PATIENCE: u64 = 100;
        let is_late = |since: u64| now.saturating_sub(since) >= PATIENCE;
        if self.since.is_some_and(is_late) {
            let is_missing = |one: &&Place| matches!(one, Place::Missing);
            let missing = self.places.iter().take_while(is_missing).count() as u16;
            self.advance(missing, given);
            self.give_ready(now, given);
        }
    }
}

/// What this computer sends in a row, of one priority.
#[derive(Clone, Copy, PartialEq, Default)]
enum Sending {
    #[default]
    Alone,
    Asked,
    InARow,
    /// The network does not want.
    Refused,
}

#[derive(Default)]
pub(crate) struct Rows {
    windows: [Option<Window>; 8],
    sending: [Sending; 8],
    /// How many have gone out alone since the last time that it was asked.
    counts: [u16; 8],
    tries: [u8; 8],
    token: u8,
}

impl Rows {
    /// The network is going to send them. Returns what the chip has to be told.
    pub fn begin(
        &mut self,
        asks: &[u8],
        network: Mac,
        given: &mut Vec<Arrived>,
    ) -> Option<Vec<u8>> {
        const REFUSED: u16 = 37;
        const CAN_HAVE_SEVERAL: u16 = 1;
        const PRIORITY: u16 = 0b1111 << 2;
        let asks = asks.get(..ASKS)?;
        let how = half(asks, 8)?;
        let priority = how >> 2 & 0xF;
        let is_right = address(asks, 1)? == network && priority < 8 && how & AT_ONCE != 0;
        if is_right {
            let window = Window::new(half(asks, 12)?);
            self.end(priority as u8, given);
            self.windows[usize::from(priority)] = Some(window);
        }
        let status = if is_right { 0 } else { REFUSED };
        let mut answer = Vec::from([0]);
        answer.extend(&asks[1..8]);
        answer.extend(status.to_le_bytes());
        answer.extend((how & (CAN_HAVE_SEVERAL | AT_ONCE | PRIORITY) | MOST << 6).to_le_bytes());
        answer.extend(&asks[10..]);
        Some(answer)
    }

    /// What the chip says of what it was told: it may not have been able to.
    pub fn began(&mut self, is_right: bool, answer: &[u8], given: &mut Vec<Arrived>) {
        let Some(how) = half(answer, 10) else {
            return;
        };
        if !is_right || answer[0] != 0 {
            self.end((how >> 2 & 7) as u8, given);
        }
    }

    /// The network is not going to send them any more. What was waiting is given.
    fn end(&mut self, priority: u8, given: &mut Vec<Arrived>) {
        if let Some(window) = self.windows[usize::from(priority & 7)].take() {
            given.extend(window.places.into_iter().filter_map(|one| match one {
                Place::Here(one) => Some(one),
                _ => None,
            }));
        }
    }

    /// The network ends one, in whichever direction.
    pub fn ended(&mut self, news: &[u8], network: Mac, given: &mut Vec<Arrived>) {
        const IS_SENDER: u16 = 1 << 11;
        let (Some(from), Some(how)) = (address(news, 1), half(news, 7)) else {
            return;
        };
        let priority = usize::from(how >> 12);
        if from != network || priority >= 8 {
            return;
        }
        if how & IS_SENDER != 0 {
            self.end(priority as u8, given);
        } else {
            self.stop_sending(priority);
        }
    }

    fn stop_sending(&mut self, priority: usize) {
        self.sending[priority] = Sending::Alone;
        self.counts[priority] = 0;
    }

    /// One has not been used for a while. Returns the order to end it, and it is ended here too.
    pub fn is_idle(
        &mut self,
        news: &[u8],
        network: Mac,
        given: &mut Vec<Arrived>,
    ) -> Option<Vec<u8>> {
        const IS_SENDER: u16 = 1 << 11;
        const TIMEOUT: u16 = 39;
        let (&priority, &is_own) = (news.first()?, news.get(7)?);
        if address(news, 1)? != network || priority >= 8 {
            return None;
        }
        let at = usize::from(priority);
        let is_sending = self.sending[at] == Sending::InARow;
        // If there is only one it is that one, whatever it says.
        let is_sender = match (is_sending, self.windows[at].is_some()) {
            (true, true) => is_own != 0,
            (true, false) => true,
            (false, true) => false,
            (false, false) => return None,
        };
        let who = if is_sender {
            self.stop_sending(at);
            IS_SENDER
        } else {
            self.end(priority, given);
            0
        };
        let mut order = Vec::from([0]);
        order.extend(network);
        order.extend((who | u16::from(priority) << 12).to_le_bytes());
        order.extend(TIMEOUT.to_le_bytes());
        order.push(0);
        Some(order)
    }

    /// Returns in `given` those that are already in order.
    pub fn take(&mut self, arrived: Arrived, now: u64, given: &mut Vec<Arrived>) {
        let window = &mut self.windows[usize::from(arrived.priority & 7)];
        match window {
            Some(window) if arrived.is_for_one() => {
                window.take(arrived.number, Place::Here(arrived), now, given);
            }
            _ => given.push(arrived),
        }
    }

    pub fn skip(&mut self, priority: u8, number: u16, now: u64, given: &mut Vec<Arrived>) {
        if let Some(window) = &mut self.windows[usize::from(priority & 7)] {
            window.skip(number, now, given);
        }
    }

    /// Some are not going to come: each one has its bit.
    pub fn never_come(&mut self, value: &[u8], network: Mac, now: u64, given: &mut Vec<Arrived>) {
        let (Some(from), Some(&priority)) = (address(value, 0), value.get(6)) else {
            return;
        };
        let (Some(first), Some(size)) = (half(value, 8), half(value, 10)) else {
            return;
        };
        // More than half of all the numbers would be about those of before.
        let size = usize::from(size).min(usize::from(NUMBERS) / 16);
        let Some(bits) = value.get(12..12 + size) else {
            return;
        };
        if from != network || priority >= 8 {
            return;
        }
        let Some(window) = &mut self.windows[usize::from(priority)] else {
            return;
        };
        for at in 0..size * 8 {
            if bits[at / 8] >> (at % 8) & 1 != 0 {
                let number = first.wrapping_add(at as u16) % NUMBERS;
                window.take(number, Place::Nothing, now, given);
            }
        }
    }

    /// Those that have waited too long for one that is missing.
    pub fn release(&mut self, now: u64, given: &mut Vec<Arrived>) {
        for window in self.windows.iter_mut().flatten() {
            window.release(now, given);
        }
    }

    /// One goes out with that priority. If it is worth it, returns the order with which the network is
    /// asked to take them in a row.
    pub fn sends(&mut self, priority: u8, network: Mac) -> Option<Vec<u8>> {
        /// With less than this, it is not worth it.
        const LEAST: u16 = 16;
        const TRIES: u8 = 3;
        /// All of them can do this at the same time.
        const TOGETHER: usize = 2;
        const NO_TIMEOUT: u16 = 0xFFFF;
        // Those of voice go better alone.
        let at = usize::from(priority);
        if at >= 6 || self.sending[at] != Sending::Alone {
            return None;
        }
        self.counts[at] = self.counts[at].saturating_add(1);
        let is_one = |one: &&Sending| matches!(one, Sending::Asked | Sending::InARow);
        let count = self.sending.iter().filter(is_one).count();
        if self.counts[at] < LEAST || count >= TOGETHER || self.tries[at] >= TRIES {
            return None;
        }
        (self.sending[at], self.counts[at]) = (Sending::Asked, 0);
        self.tries[at] += 1;
        self.token = self.token.checked_add(1).unwrap_or(1);
        let how = AT_ONCE | u16::from(priority) << 2 | MOST << 6;
        let mut order = Vec::from([0]);
        order.extend(network);
        order.push(self.token);
        for one in [how, NO_TIMEOUT, 0] {
            order.extend(one.to_le_bytes());
        }
        Some(order)
    }

    /// How that has gone.
    pub fn answered(&mut self, is_right: bool, answer: &[u8]) {
        const LATE: u8 = 2;
        let Some(how) = half(answer, 8) else {
            return;
        };
        let at = usize::from(how >> 2 & 7);
        if self.sending[at] != Sending::Asked {
            return;
        }
        self.sending[at] = match (is_right, answer[0]) {
            (true, 0) => {
                self.tries[at] = 0;
                Sending::InARow
            }
            (_, LATE) => Sending::Alone,
            _ => Sending::Refused,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

    fn one(number: u16) -> Arrived {
        Arrived {
            what: 0,
            number,
            priority: 5,
            signal: -40,
            data: [2; 14].into(),
        }
    }

    fn asks(first: u16) -> Vec<u8> {
        let mut asks = Vec::from([0]);
        asks.extend(NETWORK);
        asks.extend([7, 3 | 5 << 2, 0, 1, 0]);
        asks.extend(first.to_le_bytes());
        asks
    }

    fn rows(first: u16) -> Rows {
        let mut rows = Rows::default();
        let answer = rows.begin(&asks(first), NETWORK, &mut Vec::new());
        let mut expected = asks(first);
        // It is accepted, with the own size.
        expected.splice(8..8, [0, 0]);
        expected[11] = 16;
        assert_eq!(answer, Some(expected));
        rows
    }

    fn numbers(given: &mut Vec<Arrived>) -> Vec<u16> {
        given.drain(..).map(|one| one.number).collect()
    }

    fn hear(rows: &mut Rows, number: u16, now: u64) -> Vec<u16> {
        let mut given = Vec::new();
        rows.take(one(number), now, &mut given);
        numbers(&mut given)
    }

    #[test]
    fn they_are_put_in_order() {
        let mut rows = rows(4094);
        assert_eq!(hear(&mut rows, 4094, 0), [4094]);
        assert_eq!(hear(&mut rows, 0, 0), []);
        assert_eq!(hear(&mut rows, 1, 0), []);
        // The same one again, and one that has already been given.
        assert_eq!(hear(&mut rows, 1, 0), []);
        assert_eq!(hear(&mut rows, 4094, 0), []);
        assert_eq!(hear(&mut rows, 4095, 0), [4095, 0, 1]);
        assert_eq!(hear(&mut rows, 2, 0), [2]);
        // One for everyone does not wait.
        let mut given = Vec::new();
        let mut all = one(9);
        all.data[0] = 0xFF;
        rows.take(all, 0, &mut given);
        assert_eq!(numbers(&mut given), [9]);
    }

    /// The first one to arrive may not be the first one that was sent.
    #[test]
    fn where_it_begins() {
        for said in [100, 100 << 4] {
            let mut rows = rows(said);
            assert_eq!(hear(&mut rows, 102, 0), []);
            assert_eq!(hear(&mut rows, 100, 0), [100]);
            assert_eq!(hear(&mut rows, 101, 0), [101, 102]);
        }
        let mut rows = rows(3000);
        assert_eq!(hear(&mut rows, 5, 0), [5]);
    }

    #[test]
    fn one_that_never_arrives() {
        let mut rows = rows(10);
        assert_eq!(hear(&mut rows, 11, 50), []);
        assert_eq!(hear(&mut rows, 13, 60), []);
        let mut given = Vec::new();
        rows.release(149, &mut given);
        assert_eq!(numbers(&mut given), []);
        rows.release(150, &mut given);
        assert_eq!(numbers(&mut given), [11]);
        rows.release(250, &mut given);
        assert_eq!(numbers(&mut given), [13]);
        // The network goes on, or says it.
        assert_eq!(hear(&mut rows, 15, 300), []);
        assert_eq!(hear(&mut rows, 14 + 64, 300), [15]);
        rows.skip(5, 14 + 65, 300, &mut given);
        assert_eq!(numbers(&mut given), [78]);
        // Or the chip: 79, 81 and 82 are not coming.
        assert_eq!(hear(&mut rows, 80, 300), []);
        assert_eq!(hear(&mut rows, 83, 300), []);
        let mut value = Vec::from(NETWORK);
        value.extend([5, 0, 79, 0, 1, 0, 0b1101]);
        rows.never_come(&value, NETWORK, 300, &mut given);
        assert_eq!(numbers(&mut given), [80, 83]);
        assert_eq!(hear(&mut rows, 1000, 300), []);
        let mut news = Vec::from([0]);
        news.extend(NETWORK);
        news.extend([0, 5 << 4 | 8, 1, 0, 0]);
        rows.ended(&news, NETWORK, &mut given);
        assert_eq!(numbers(&mut given), [1000]);
        assert_eq!(hear(&mut rows, 3, 300), [3]);
    }

    #[test]
    fn those_that_are_not_taken() {
        let mut rows = Rows::default();
        for (at, value) in [(1, 9), (8, 1 | 5 << 2), (8, 2 | 9 << 2)] {
            let mut asks = asks(0);
            asks[at] = value;
            let answer = rows.begin(&asks, NETWORK, &mut Vec::new()).unwrap();
            assert_eq!(answer[8..10], [37, 0]);
        }
        assert_eq!(rows.begin(&asks(0)[..13], NETWORK, &mut Vec::new()), None);
        assert!(rows.windows.iter().all(Option::is_none));
        // The chip has not been able to.
        let answer = rows.begin(&asks(0), NETWORK, &mut Vec::new()).unwrap();
        rows.began(true, &answer, &mut Vec::new());
        assert!(rows.windows[5].is_some());
        rows.began(false, &answer, &mut Vec::new());
        assert!(rows.windows[5].is_none());
    }

    #[test]
    fn what_is_sent() {
        let mut rows = Rows::default();
        let many = |rows: &mut Rows, priority| {
            (0..100).find_map(|count| Some((count, rows.sends(priority, NETWORK)?)))
        };
        let (count, order) = many(&mut rows, 0).unwrap();
        assert_eq!(count, 15);
        let mut expected = Vec::from([0]);
        expected.extend(NETWORK);
        expected.extend([1, 2, 16, 0xFF, 0xFF, 0, 0]);
        assert_eq!(order, expected);
        // While it answers, and once it has.
        assert_eq!(many(&mut rows, 0), None);
        rows.answered(true, &order);
        assert_eq!(many(&mut rows, 0), None);
        assert_eq!(many(&mut rows, 6), None);
        // The network ends it, and it is asked again. It is late, and then it does not want.
        let mut news = Vec::from([0]);
        news.extend(NETWORK);
        news.extend([0, 0, 1, 0, 0]);
        rows.ended(&news, NETWORK, &mut Vec::new());
        for result in [2, 1] {
            let (_, mut order) = many(&mut rows, 0).unwrap();
            order[0] = result;
            rows.answered(false, &order);
        }
        assert_eq!(many(&mut rows, 0), None);
    }

    #[test]
    fn idle_ones() {
        let mut rows = rows(0);
        let mut news = Vec::from([5]);
        news.extend(NETWORK);
        news.push(1);
        let order = rows.is_idle(&news, NETWORK, &mut Vec::new()).unwrap();
        let mut expected = Vec::from([0]);
        expected.extend(NETWORK);
        expected.extend([0, 5 << 4, 39, 0, 0]);
        assert_eq!(order, expected);
        assert_eq!(rows.is_idle(&news, NETWORK, &mut Vec::new()), None);
    }
}
