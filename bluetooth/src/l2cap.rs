//! The channels inside a connection (L2CAP), always in the basic mode, which every device has.

use crate::wire::{Reader, Write};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// The channels that are always there.
pub const SIGNALS: u16 = 1;
pub const ATTRIBUTES: u16 = 4;
const LOW_SIGNALS: u16 = 5;
pub const SECURITY: u16 = 6;
/// Those that are opened go from here.
const FIRST: u16 = 0x40;

/// What a channel is for (`PSM`).
pub mod purpose {
    pub const DISCOVERY: u16 = 0x01;
    pub const HID_CONTROL: u16 = 0x11;
    pub const HID_INTERRUPT: u16 = 0x13;
    pub const AUDIO: u16 = 0x19;
}

/// Largest message that is accepted.
const LARGEST: u16 = 1024;
/// The one there is if nobody says anything.
const USUAL: u16 = 672;

const REJECT: u8 = 0x01;
const CONNECT: u8 = 0x02;
const CONNECTED: u8 = 0x03;
const CONFIGURE: u8 = 0x04;
const CONFIGURED: u8 = 0x05;
const DISCONNECT: u8 = 0x06;
const DISCONNECTED: u8 = 0x07;
const ECHO: u8 = 0x08;
const ECHOED: u8 = 0x09;
const ASK: u8 = 0x0A;
const ANSWERED: u8 = 0x0B;
const UPDATE: u8 = 0x12;
const UPDATED: u8 = 0x13;

const MOST: u8 = 1;
const MODE: u8 = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// It has been asked for, with that number.
    Asking(u8),
    /// The other side asks for it, and whoever uses this has to say whether it can.
    Asked(u8),
    Configuring,
    Open,
    Closing,
}

#[derive(Debug)]
struct Channel {
    here: u16,
    there: u16,
    purpose: u16,
    /// Largest message that the other side accepts.
    most: u16,
    is_ours: bool,
    state: State,
    /// What each side wants has been accepted.
    sent: bool,
    received: bool,
}

#[derive(Debug, PartialEq)]
pub enum Happening {
    /// It has to be answered with `accept` or `refuse`.
    Asked { here: u16, purpose: u16 },
    Opened {
        here: u16,
        purpose: u16,
        is_ours: bool,
    },
    /// It has not been possible to open it, or it was open and no longer is.
    Closed {
        here: u16,
        purpose: u16,
        was_open: bool,
    },
    /// Those of the channels that are always there carry their number.
    Data { here: u16, data: Vec<u8> },
    /// A low energy device wants another rhythm: the shortest and longest interval, how many it can
    /// skip and how long until it is given up for lost.
    Rhythm([u16; 4]),
}

pub struct Channels {
    is_low: bool,
    channels: Vec<Channel>,
    number: u8,
    next: u16,
    /// Whole messages, with their header, that have to be sent.
    pub out: VecDeque<Vec<u8>>,
}

impl Channels {
    pub fn new(is_low: bool) -> Self {
        Self {
            is_low,
            channels: Vec::new(),
            number: 0,
            next: FIRST,
            out: VecDeque::new(),
        }
    }

    fn find(&mut self, here: u16) -> Option<&mut Channel> {
        self.channels
            .iter_mut()
            .find(|channel| channel.here == here)
    }

    /// Those that are open for something.
    pub fn open_for(&self, purpose: u16) -> Option<u16> {
        let is_that =
            |channel: &&Channel| channel.purpose == purpose && channel.state == State::Open;
        self.channels
            .iter()
            .find(is_that)
            .map(|channel| channel.here)
    }

    /// The last one of them.
    pub fn last_open_for(&self, purpose: u16) -> Option<u16> {
        let is_that =
            |channel: &&Channel| channel.purpose == purpose && channel.state == State::Open;
        self.channels
            .iter()
            .rfind(is_that)
            .map(|channel| channel.here)
    }

    /// Whether there is one for that, even if it is not open yet.
    pub fn has(&self, purpose: u16) -> bool {
        self.channels
            .iter()
            .any(|channel| channel.purpose == purpose)
    }

    /// What one that is open is for.
    pub fn purpose(&self, here: u16) -> Option<u16> {
        let channel = self.channels.iter().find(|channel| channel.here == here);
        channel.map(|channel| channel.purpose)
    }

    fn push(&mut self, there: u16, data: &[u8]) {
        let message = Vec::with_capacity(4 + data.len())
            .put((data.len() as u16).to_le_bytes())
            .put(there.to_le_bytes())
            .put(data);
        self.out.push_back(message);
    }

    fn signal(&mut self, code: u8, number: u8, data: &[u8]) {
        let channel = if self.is_low { LOW_SIGNALS } else { SIGNALS };
        let message = Vec::from([code, number])
            .put((data.len() as u16).to_le_bytes())
            .put(data);
        self.push(channel, &message);
    }

    fn number(&mut self) -> u8 {
        self.number = self.number % 255 + 1;
        self.number
    }

    fn add(&mut self, there: u16, purpose: u16, state: State) -> u16 {
        let here = self.next;
        self.next = if here == u16::MAX { FIRST } else { here + 1 };
        self.channels.push(Channel {
            here,
            there,
            purpose,
            most: USUAL,
            is_ours: there == 0,
            state,
            sent: false,
            received: false,
        });
        here
    }

    pub fn open(&mut self, purpose: u16) -> u16 {
        let number = self.number();
        let here = self.add(0, purpose, State::Asking(number));
        let message = Vec::new()
            .put(purpose.to_le_bytes())
            .put(here.to_le_bytes());
        self.signal(CONNECT, number, &message);
        here
    }

    fn answer(&mut self, here: u16, number: u8, result: u16, status: u16) {
        let there = self.find(here).map_or(0, |channel| channel.there);
        let message = Vec::new()
            .put(here.to_le_bytes())
            .put(there.to_le_bytes())
            .put(result.to_le_bytes())
            .put(status.to_le_bytes());
        self.signal(CONNECTED, number, &message);
    }

    /// It will be accepted or refused later, when it is known who is on the other side.
    pub fn hold(&mut self, here: u16) {
        const PENDING: u16 = 1;
        const AUTHENTICATING: u16 = 1;
        if let Some(State::Asked(number)) = self.find(here).map(|channel| channel.state) {
            self.answer(here, number, PENDING, AUTHENTICATING);
        }
    }

    pub fn accept(&mut self, here: u16) {
        let Some(channel) = self.find(here) else {
            return;
        };
        let State::Asked(number) = channel.state else {
            return;
        };
        channel.state = State::Configuring;
        self.answer(here, number, 0, 0);
        self.configure(here);
    }

    pub fn refuse(&mut self, here: u16) {
        const NO_SUCH_PURPOSE: u16 = 2;
        if let Some(State::Asked(number)) = self.find(here).map(|channel| channel.state) {
            self.answer(here, number, NO_SUCH_PURPOSE, 0);
            self.channels.retain(|channel| channel.here != here);
        }
    }

    fn configure(&mut self, here: u16) {
        let Some(there) = self.find(here).map(|channel| channel.there) else {
            return;
        };
        let number = self.number();
        let message = Vec::new()
            .put(there.to_le_bytes())
            .put([0, 0, MOST, 2])
            .put(LARGEST.to_le_bytes());
        self.signal(CONFIGURE, number, &message);
    }

    pub fn close(&mut self, here: u16) {
        let Some(channel) = self.find(here) else {
            return;
        };
        if channel.there == 0 || channel.state == State::Closing {
            return;
        }
        channel.state = State::Closing;
        let ends = Vec::new()
            .put(channel.there.to_le_bytes())
            .put(here.to_le_bytes());
        let number = self.number();
        self.signal(DISCONNECT, number, &ends);
    }

    /// Largest message that fits in a channel.
    pub fn room(&self, here: u16) -> usize {
        let channel = self.channels.iter().find(|channel| channel.here == here);
        channel.map_or(0, |channel| channel.most as usize)
    }

    pub fn send(&mut self, here: u16, data: &[u8]) {
        let there = match here {
            0..FIRST => here,
            _ => match self.find(here) {
                Some(channel) if channel.state == State::Open => channel.there,
                _ => return,
            },
        };
        self.push(there, data);
    }

    /// A whole message, with its header.
    pub fn receive(&mut self, message: &[u8]) -> Vec<Happening> {
        let mut happenings = Vec::new();
        let mut reader = Reader(message);
        let (Some(size), Some(here)) = (reader.u16(), reader.u16()) else {
            return happenings;
        };
        let Some(data) = reader.take(size as usize) else {
            return happenings;
        };
        match here {
            SIGNALS | LOW_SIGNALS => {
                let mut reader = Reader(data);
                while self.signalled(&mut reader, &mut happenings).is_some() {}
            }
            0..FIRST => happenings.push(Happening::Data {
                here,
                data: data.into(),
            }),
            _ => {
                if self
                    .find(here)
                    .is_some_and(|channel| channel.state == State::Open)
                {
                    let data = data.into();
                    happenings.push(Happening::Data { here, data });
                }
            }
        }
        happenings
    }

    fn signalled(&mut self, reader: &mut Reader, all: &mut Vec<Happening>) -> Option<()> {
        let (code, number, size) = (reader.u8()?, reader.u8()?, reader.u16()?);
        let data = reader.take(size as usize)?;
        if self.obey(code, number, data, all).is_none() {
            const NOT_UNDERSTOOD: [u8; 2] = [0; 2];
            // An answer is never answered.
            if matches!(
                code,
                CONNECT | CONFIGURE | DISCONNECT | ASK | UPDATE | 0x14..
            ) {
                self.signal(REJECT, number, &NOT_UNDERSTOOD);
            }
        }
        Some(())
    }

    fn obey(&mut self, code: u8, number: u8, data: &[u8], all: &mut Vec<Happening>) -> Option<()> {
        let mut data = Reader(data);
        match code {
            CONNECT => {
                let (purpose, there) = (data.u16()?, data.u16()?);
                let here = self.add(there, purpose, State::Asked(number));
                self.find(here)?.is_ours = false;
                all.push(Happening::Asked { here, purpose });
            }
            CONNECTED => {
                const PENDING: u16 = 1;
                let (there, here, result) = (data.u16()?, data.u16()?, data.u16()?);
                let channel = self.find(here)?;
                if channel.state != State::Asking(number) {
                    return None;
                }
                match result {
                    PENDING => {}
                    0 => {
                        channel.there = there;
                        channel.state = State::Configuring;
                        self.configure(here);
                    }
                    _ => self.forget(here, all),
                }
            }
            CONFIGURE => self.configured(number, &mut data, all)?,
            CONFIGURED => {
                let (here, _flags, result) = (data.u16()?, data.u16()?, data.u16()?);
                let channel = self.find(here)?;
                match result {
                    0 => channel.sent = true,
                    // The only thing that was asked for is the size, which is only news.
                    _ => {
                        self.close(here);
                        return Some(());
                    }
                }
                self.check_open(here, all);
            }
            DISCONNECT => {
                let (here, there) = (data.u16()?, data.u16()?);
                if self.find(here)?.there != there {
                    return None;
                }
                let ends = Vec::new().put(here.to_le_bytes()).put(there.to_le_bytes());
                self.signal(DISCONNECTED, number, &ends);
                self.forget(here, all);
            }
            DISCONNECTED => {
                let (_there, here) = (data.u16()?, data.u16()?);
                self.forget(here, all);
            }
            ECHO => self.signal(ECHOED, number, data.0),
            ASK => {
                const FEATURES: u16 = 2;
                const FIXED: u16 = 3;
                const NOT_SUPPORTED: u16 = 1;
                let what = data.u16()?;
                let answer = Vec::new().put(what.to_le_bytes());
                let answer = match what {
                    // Only that there are channels that are always there, and which: this one.
                    FEATURES => answer.put([0, 0, 0x80, 0, 0, 0]),
                    FIXED => answer.put([0, 0, 1 << SIGNALS, 0, 0, 0, 0, 0, 0, 0]),
                    _ => answer.put(NOT_SUPPORTED.to_le_bytes()),
                };
                self.signal(ANSWERED, number, &answer);
            }
            UPDATE => {
                let rhythm = [data.u16()?, data.u16()?, data.u16()?, data.u16()?];
                self.signal(UPDATED, number, &[0, 0]);
                all.push(Happening::Rhythm(rhythm));
            }
            REJECT => {
                // Whatever it was, there will be no channel.
                let is_that = |channel: &&Channel| channel.state == State::Asking(number);
                let here = self.channels.iter().find(is_that)?.here;
                self.forget(here, all);
            }
            ANSWERED | ECHOED | UPDATED => {}
            _ => return None,
        }
        Some(())
    }

    fn configured(
        &mut self,
        number: u8,
        data: &mut Reader,
        all: &mut Vec<Happening>,
    ) -> Option<()> {
        const UNACCEPTABLE: u16 = 1;
        const UNKNOWN: u16 = 3;
        /// It can be left out without saying anything.
        const HINT: u8 = 0x80;
        const BASIC: [u8; 11] = [MODE, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let (here, flags) = (data.u16()?, data.u16()?);
        let channel = self.find(here)?;
        let there = channel.there;
        let mut result = 0;
        let mut back: Vec<u8> = Vec::new();
        while let (Some(kind), Some(size)) = (data.u8(), data.u8()) {
            let value = data.take(size as usize)?;
            match kind & !HINT {
                MOST => channel.most = Reader(value).u16()?.max(48),
                MODE if value.first().is_some_and(|&mode| mode != 0) => {
                    result = UNACCEPTABLE;
                    back.extend(BASIC);
                }
                // How long it is worth keeping a message, quality and checksums.
                2..=7 => {}
                _ if kind & HINT != 0 => {}
                _ => {
                    result = UNKNOWN;
                    back.push(kind);
                }
            }
        }
        if result == 0 {
            back = Vec::from([MOST, 2]).put(channel.most.to_le_bytes());
        }
        let continues = flags & 1;
        let message = Vec::new()
            .put(there.to_le_bytes())
            .put(continues.to_le_bytes())
            .put(result.to_le_bytes())
            .put(back);
        channel.received = result == 0 && continues == 0;
        self.signal(CONFIGURED, number, &message);
        self.check_open(here, all);
        Some(())
    }

    fn check_open(&mut self, here: u16, all: &mut Vec<Happening>) {
        let Some(channel) = self.find(here) else {
            return;
        };
        if channel.state == State::Configuring && channel.sent && channel.received {
            channel.state = State::Open;
            all.push(Happening::Opened {
                here,
                purpose: channel.purpose,
                is_ours: channel.is_ours,
            });
        }
    }

    fn forget(&mut self, here: u16, all: &mut Vec<Happening>) {
        let Some(at) = self
            .channels
            .iter()
            .position(|channel| channel.here == here)
        else {
            return;
        };
        let channel = self.channels.remove(at);
        all.push(Happening::Closed {
            here,
            purpose: channel.purpose,
            was_open: matches!(channel.state, State::Open | State::Closing),
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Takes to each side what the other one sends, until there is nothing left.
    pub fn talk(a: &mut Channels, b: &mut Channels) -> (Vec<Happening>, Vec<Happening>) {
        let (mut to_a, mut to_b) = (Vec::new(), Vec::new());
        while !a.out.is_empty() || !b.out.is_empty() {
            while let Some(message) = a.out.pop_front() {
                to_b.extend(b.receive(&message));
            }
            while let Some(message) = b.out.pop_front() {
                to_a.extend(a.receive(&message));
            }
        }
        (to_a, to_b)
    }

    #[test]
    fn a_channel_from_beginning_to_end() {
        let (mut a, mut b) = (Channels::new(false), Channels::new(false));
        let here = a.open(purpose::AUDIO);
        let (_, asked) = talk(&mut a, &mut b);
        let [
            Happening::Asked {
                here: there,
                purpose: purpose::AUDIO,
            },
        ] = asked[..]
        else {
            panic!("{asked:?}");
        };
        b.hold(there);
        assert_eq!(talk(&mut a, &mut b), (Vec::new(), Vec::new()));
        b.accept(there);
        let (opened, _) = talk(&mut a, &mut b);
        assert!(matches!(
            opened[..],
            [Happening::Opened { is_ours: true, .. }]
        ));
        assert_eq!(
            (a.room(here), b.open_for(purpose::AUDIO)),
            (1024, Some(there))
        );
        a.send(here, b"hola");
        let data = b"hola".into();
        assert_eq!(
            talk(&mut a, &mut b).1,
            [Happening::Data { here: there, data }]
        );
        b.close(there);
        let closed = |happenings: &[Happening]| {
            matches!(happenings, [Happening::Closed { was_open: true, .. }])
        };
        let (a, b) = talk(&mut a, &mut b);
        assert!(closed(&a) && closed(&b));
    }

    #[test]
    fn what_is_not_wanted() {
        let (mut a, mut b) = (Channels::new(false), Channels::new(false));
        a.open(3);
        let (_, asked) = talk(&mut a, &mut b);
        let [Happening::Asked { here, .. }] = asked[..] else {
            panic!("{asked:?}");
        };
        b.refuse(here);
        let (refused, _) = talk(&mut a, &mut b);
        assert!(matches!(
            refused[..],
            [Happening::Closed {
                was_open: false,
                ..
            }]
        ));
        // Cut short, empty and with sizes that are not true.
        for message in [
            &[][..],
            &[4, 0, 1],
            &[4, 0, 1, 0, 2, 9, 9, 0],
            &[8, 0, 1, 0, 4, 1, 4, 0, 9, 9, 0, 0],
        ] {
            a.receive(message);
        }
    }
}
