//! Agreeing with a loudspeaker or with headphones how the sound is sent (AVDTP), and wrapping it up.
//! Either of the two sides can start: the headphones do it when they are turned on.

use crate::sbc;
use crate::wire::Write;
use alloc::vec::Vec;

const DISCOVER: u8 = 0x01;
const CAPABILITIES: u8 = 0x02;
const SET: u8 = 0x03;
const GET: u8 = 0x04;
const OPEN: u8 = 0x06;
const START: u8 = 0x07;
const CLOSE: u8 = 0x08;
const SUSPEND: u8 = 0x09;
const ABORT: u8 = 0x0A;
const ALL_CAPABILITIES: u8 = 0x0C;
const DELAY: u8 = 0x0D;

const COMMAND: u8 = 0;
const NOT_KNOWN: u8 = 1;
const ACCEPTED: u8 = 2;
const REJECTED: u8 = 3;

/// The kinds of things that an end can do.
const TRANSPORT: u8 = 1;
const CODEC: u8 = 7;
const AUDIO: u8 = 0;
const SBC: u8 = 0;

/// The only end there is here, unless this is a loudspeaker.
const OUR_END: u8 = 1;
/// 48 kHz, both sides together, sixteen blocks, eight bands and giving more to what is heard more.
const FORMAT: [u8; 2] = [0x11, 0x15];
/// More does not sound better, and does not fit in a bad connection.
const LARGEST_POOL: u8 = 51;
const SMALLEST_POOL: u8 = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Idle,
    /// Waiting for the answer to one of ours.
    Asking(u8),
    Configured,
    /// It is agreed; only the channel of the sound is missing.
    Opened,
    Streaming,
    Failed,
}

pub struct Session {
    /// This one plays the sound, which only happens in the made-up devices.
    is_sink: bool,
    pub state: State,
    label: u8,
    /// Their end, and those that have not been looked at yet.
    end: u8,
    ends: Vec<u8>,
    pool: u8,
    /// The channel of the sound has to be opened from here.
    pub opens_media: bool,
    pub out: Vec<Vec<u8>>,
}

impl Session {
    pub fn new(is_sink: bool) -> Self {
        Self {
            is_sink,
            state: State::Idle,
            label: 0,
            end: 0,
            ends: Vec::new(),
            pool: LARGEST_POOL,
            opens_media: false,
            out: Vec::new(),
        }
    }

    fn ask(&mut self, signal: u8, parameters: &[u8]) {
        self.label = (self.label + 1) & 0xF;
        self.state = State::Asking(signal);
        self.out
            .push(Vec::from([self.label << 4 | COMMAND, signal]).put(parameters));
    }

    /// Starts from here, if the other side has not done it.
    pub fn begin(&mut self) {
        if self.state == State::Idle {
            self.ask(DISCOVER, &[]);
        }
    }

    pub fn start(&mut self) {
        if self.state == State::Opened {
            self.ask(START, &[self.end << 2]);
        }
    }

    pub fn suspend(&mut self) {
        if self.state == State::Streaming {
            self.ask(SUSPEND, &[self.end << 2]);
        }
    }

    /// The room that each frame has.
    pub fn pool(&self) -> u8 {
        self.pool
    }

    pub fn receive(&mut self, data: &[u8]) {
        let &[header, ref rest @ ..] = data else {
            return;
        };
        let (label, is_whole, kind) = (header >> 4, header >> 2 & 0b11 == 0, header & 0b11);
        // All that matters here fits in one piece.
        let (true, &[signal, ref parameters @ ..]) = (is_whole, rest) else {
            return;
        };
        let signal = signal & 0x3F;
        if kind == COMMAND {
            let (kind, answer) = match self.obey(signal, parameters) {
                Some(Ok(answer)) => (ACCEPTED, answer),
                Some(Err(error)) => (REJECTED, error),
                None => (NOT_KNOWN, Vec::new()),
            };
            self.out
                .push(Vec::from([label << 4 | kind, signal]).put(answer));
        } else if label == self.label && self.state == State::Asking(signal) {
            self.answered(signal, kind == ACCEPTED, parameters);
        }
    }

    fn answered(&mut self, signal: u8, is_accepted: bool, parameters: &[u8]) {
        match (signal, is_accepted) {
            (DISCOVER, true) => {
                let ends = parameters.as_chunks::<2>().0.iter();
                let is_useful = |&&[end, kind]: &&[u8; 2]| {
                    let (is_busy, is_sink) = (end & 2 != 0, kind & 8 != 0);
                    !is_busy && is_sink != self.is_sink && kind >> 4 == AUDIO
                };
                self.ends = ends.filter(is_useful).map(|[end, _]| end >> 2).collect();
                self.look_at_next();
            }
            (CAPABILITIES, true) => match self.choose(parameters) {
                Some(format) => {
                    let ends = [self.end << 2, OUR_END << 2];
                    let message = Vec::from(ends).put(format);
                    self.ask(SET, &message);
                }
                None => self.look_at_next(),
            },
            (CAPABILITIES, false) => self.look_at_next(),
            (SET, true) => self.ask(OPEN, &[self.end << 2]),
            (OPEN, true) => {
                self.state = State::Opened;
                self.opens_media = true;
            }
            (START, true) => self.state = State::Streaming,
            (SUSPEND, true) | (START | SUSPEND, false) => self.state = State::Opened,
            _ => self.state = State::Failed,
        }
    }

    fn look_at_next(&mut self) {
        match self.ends.pop() {
            Some(end) => {
                self.end = end;
                self.ask(CAPABILITIES, &[end << 2]);
            }
            None => self.state = State::Failed,
        }
    }

    /// The format, if with those abilities there is one that both know.
    fn choose(&mut self, mut abilities: &[u8]) -> Option<Vec<u8>> {
        while let &[kind, size, ref rest @ ..] = abilities {
            let (own, rest) = rest.split_at_checked(size as usize)?;
            abilities = rest;
            if let (CODEC, &[media, SBC, first, second, least, most]) = (kind, own)
                && media >> 4 == AUDIO
                && first & FORMAT[0] == FORMAT[0]
                && second & FORMAT[1] == FORMAT[1]
            {
                self.pool = most.min(LARGEST_POOL).max(least);
                let format = [AUDIO << 4, SBC, FORMAT[0], FORMAT[1], least, self.pool];
                return Some(Vec::from([TRANSPORT, 0, CODEC, 6]).put(format));
            }
        }
        None
    }

    fn obey(&mut self, signal: u8, parameters: &[u8]) -> Option<Result<Vec<u8>, Vec<u8>>> {
        const BAD_END: u8 = 0x12;
        const BUSY: u8 = 0x13;
        const BAD_FORMAT: u8 = 0x29;
        const BAD_STATE: u8 = 0x31;
        let able = [TRANSPORT, 0, CODEC, 6, AUDIO << 4, SBC];
        let is_ours = parameters.first().is_some_and(|end| end >> 2 == OUR_END);
        let is_set = matches!(
            self.state,
            State::Configured | State::Opened | State::Streaming | State::Asking(START | SUSPEND)
        );
        let check = |is_right: bool| {
            if is_right {
                Ok(Vec::new())
            } else {
                Err([BAD_STATE].into())
            }
        };
        Some(match signal {
            DISCOVER => {
                let busy = if is_set { 2 } else { 0 };
                let sink = if self.is_sink { 8 } else { 0 };
                Ok([OUR_END << 2 | busy, AUDIO << 4 | sink].into())
            }
            CAPABILITIES | ALL_CAPABILITIES | GET if !is_ours => Err([BAD_END].into()),
            CAPABILITIES | ALL_CAPABILITIES => Ok(Vec::from(able)
                .put(FORMAT)
                .put([SMALLEST_POOL, LARGEST_POOL])),
            GET => Ok(Vec::from(able).put(FORMAT).put([SMALLEST_POOL, self.pool])),
            SET => {
                let &[_, theirs, ref abilities @ ..] = parameters else {
                    return Some(Err([0, BAD_STATE].into()));
                };
                if is_set || !is_ours {
                    return Some(Err([0, if is_set { BUSY } else { BAD_END }].into()));
                }
                if self.choose(abilities).is_none() {
                    return Some(Err([CODEC, BAD_FORMAT].into()));
                }
                // If both have started at once, the other one goes first.
                self.end = theirs >> 2;
                self.state = State::Configured;
                Ok(Vec::new())
            }
            OPEN => {
                let is_right = self.state == State::Configured;
                if is_right {
                    self.state = State::Opened;
                }
                check(is_right)
            }
            START | SUSPEND => {
                if !matches!(
                    self.state,
                    State::Opened | State::Streaming | State::Asking(START | SUSPEND)
                ) {
                    return Some(Err([OUR_END << 2, BAD_STATE].into()));
                }
                self.state = if signal == START {
                    State::Streaming
                } else {
                    State::Opened
                };
                Ok(Vec::new())
            }
            CLOSE | ABORT => {
                self.state = State::Idle;
                Ok(Vec::new())
            }
            DELAY => check(is_ours),
            _ => return None,
        })
    }
}

/// Encodes the sound and puts it in packets.
#[derive(Default)]
pub struct Packer {
    encoder: sbc::Encoder,
    sound: Vec<[i16; 2]>,
    encoded: Vec<u8>,
    count: u8,
    number: u16,
    time: u32,
}

/// The one of the packets, plus how many frames there are.
const HEADER: usize = 13;

impl Packer {
    /// Leaves out what was waiting to fill a packet.
    pub fn clear(&mut self) {
        self.sound.clear();
        self.encoded.clear();
        self.count = 0;
    }

    pub fn push(&mut self, sound: &[[i16; 2]], pool: u8, room: usize) -> Vec<Vec<u8>> {
        const MOST: usize = 15;
        const KIND: u8 = 0x60;
        let each = sbc::size(pool);
        let most = (room.saturating_sub(HEADER) / each).clamp(1, MOST);
        let mut packets = Vec::new();
        self.sound.extend_from_slice(sound);
        let (whole, rest) = self.sound.as_chunks::<{ sbc::FRAMES }>();
        for sound in whole {
            self.encoded.extend(self.encoder.encode(sound, pool));
            self.count += 1;
            if self.count as usize >= most {
                let packet = Vec::with_capacity(HEADER + self.encoded.len())
                    .put([0x80, KIND])
                    .put(self.number.to_be_bytes())
                    .put(self.time.to_be_bytes())
                    .put([0, 0, 0, 1])
                    .put([self.count])
                    .put(&self.encoded);
                packets.push(packet);
                self.number = self.number.wrapping_add(1);
                self.time = self
                    .time
                    .wrapping_add(u32::from(self.count) * sbc::FRAMES as u32);
                self.count = 0;
                self.encoded.clear();
            }
        }
        self.sound = rest.into();
        packets
    }
}

/// The frames that a packet carries.
#[cfg(any(test, feature = "simulator"))]
pub fn unpack(packet: &[u8]) -> Option<impl Iterator<Item = &[u8]>> {
    let count = *packet.get(HEADER - 1)? as usize;
    let frames = &packet[HEADER..];
    let size = sbc::size(*frames.get(2)?);
    (frames.len() == count * size).then(|| frames.chunks_exact(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(a: &mut Session, b: &mut Session) {
        while !a.out.is_empty() || !b.out.is_empty() {
            for message in core::mem::take(&mut a.out) {
                b.receive(&message);
            }
            for message in core::mem::take(&mut b.out) {
                a.receive(&message);
            }
        }
    }

    #[test]
    fn either_side_starts() {
        for starts_here in [true, false] {
            let (mut computer, mut speaker) = (Session::new(false), Session::new(true));
            let (first, second) = match starts_here {
                true => (&mut computer, &mut speaker),
                false => (&mut speaker, &mut computer),
            };
            first.begin();
            talk(first, second);
            assert_eq!((first.state, second.state), (State::Opened, State::Opened));
            assert_eq!((first.opens_media, second.opens_media), (true, false));
            computer.start();
            talk(&mut computer, &mut speaker);
            assert_eq!(
                (computer.state, speaker.state),
                (State::Streaming, State::Streaming)
            );
            computer.suspend();
            talk(&mut computer, &mut speaker);
            assert_eq!(
                (computer.state, speaker.state),
                (State::Opened, State::Opened)
            );
            assert_eq!(computer.pool(), LARGEST_POOL);
        }
    }

    #[test]
    fn no_loudspeaker() {
        let (mut a, mut b) = (Session::new(false), Session::new(false));
        a.begin();
        talk(&mut a, &mut b);
        assert_eq!(a.state, State::Failed);
        for message in [
            &[][..],
            &[0],
            &[0, SET],
            &[0, SET, 4],
            &[0, START],
            &[0, 0x3F],
            &[2, 9],
        ] {
            b.receive(message);
        }
        assert_eq!(b.state, State::Idle);
    }

    #[test]
    fn packets() {
        let mut packer = Packer::default();
        let packets = packer.push(&[[100, -100]; 480 * 4], 51, 672);
        assert_eq!(packets.len(), 3);
        for (number, packet) in packets.iter().enumerate() {
            assert_eq!((packet[3], packet[12]), (number as u8, 5));
            assert_eq!(unpack(packet).unwrap().count(), 5);
        }
    }
}
