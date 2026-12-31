//! A TCP connection (RFC 9293), whoever initiates it. With window scaling (RFC 7323), measured
//! retransmission timeouts (RFC 6298) and slow start.

use super::counters;
use super::packet::{Link, TCP, TIME_TO_LIVE, Way, checksum, pseudo_header, u16_at, u32_at};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::nt::{Status, afd, counter};
use core::net::{IpAddr, SocketAddr};

const FIN: u8 = 1 << 0;
const SYN: u8 = 1 << 1;
const RST: u8 = 1 << 2;
const PSH: u8 = 1 << 3;
const ACK: u8 = 1 << 4;

/// What fits in an Ethernet frame without fragmenting. In IPv6, somewhat less.
const SEGMENT: usize = 1460;
const DEFAULT_SEGMENT: usize = 536;
/// What is kept without the program having read it.
const RECEIVE_CAPACITY: usize = 256 * 1024;
const RECEIVE_SHIFT: u8 = 3;
pub const SEND_CAPACITY: usize = 64 * 1024;

const FIRST_TIMEOUT: u64 = TICKS_PER_SECOND;
const SHORTEST_TIMEOUT: u64 = TICKS_PER_SECOND * 3 / 10;
const LONGEST_TIMEOUT: u64 = TICKS_PER_SECOND * 16;
const MAX_RETRIES: u32 = 7;
/// Time to say goodbye to a connection that the program has already closed.
const LINGER: u64 = TICKS_PER_SECOND * 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// This side has requested it.
    Connecting,
    /// The other side has requested it, and has yet to confirm the reply.
    Accepting,
    Open,
    Closed,
}

pub struct Segment<'a> {
    pub from: u16,
    pub to: u16,
    sequence: u32,
    acknowledged: u32,
    flags: u8,
    window: u16,
    options: &'a [u8],
    data: &'a [u8],
}

impl<'a> Segment<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        if data.len() < 20 {
            return None;
        }
        let header = (data[12] >> 4) as usize * 4;
        if header < 20 || header > data.len() {
            return None;
        }
        Some(Self {
            from: u16_at(data, 0),
            to: u16_at(data, 2),
            sequence: u32_at(data, 4),
            acknowledged: u32_at(data, 8),
            flags: data[13],
            window: u16_at(data, 14),
            options: &data[20..header],
            data: &data[header..],
        })
    }

    /// Value of a header option.
    fn option(&self, wanted: u8) -> Option<&'a [u8]> {
        let mut rest = self.options;
        loop {
            match *rest {
                [] | [0, ..] => return None,
                [1, ref next @ ..] => rest = next,
                [kind, length, ..] => {
                    let value = rest.get(2..length as usize)?;
                    if kind == wanted {
                        return Some(value);
                    }
                    rest = &rest[length as usize..];
                }
                _ => return None,
            }
        }
    }

    /// Does it request a new connection?
    pub fn is_request(&self) -> bool {
        self.flags & (SYN | ACK | RST) == SYN
    }

    /// Rejects a segment that does not belong to any connection.
    pub fn refuse(&self, link: &mut Link, local: IpAddr, peer: SocketAddr) {
        if self.flags & RST != 0 {
            return;
        }
        let length = self.data.len() as u32 + (self.flags & (SYN | FIN)).count_ones();
        let (sequence, acknowledged, flags) = match self.flags & ACK {
            0 => (0, self.sequence.wrapping_add(length), RST | ACK),
            _ => (self.acknowledged, 0, RST),
        };
        let header = Header {
            from: SocketAddr::new(local, self.to),
            peer,
            sequence,
            acknowledged,
            flags,
            window: 0,
        };
        header.send(link, TIME_TO_LIVE, &[], &[]);
    }
}

struct Header {
    from: SocketAddr,
    peer: SocketAddr,
    sequence: u32,
    acknowledged: u32,
    flags: u8,
    window: u16,
}

impl Header {
    /// `options` must take up a multiple of four bytes.
    fn send(&self, link: &mut Link, hops: u8, options: &[u8], data: &[u8]) {
        let mut header = Vec::with_capacity(20 + options.len());
        header.extend(self.from.port().to_be_bytes());
        header.extend(self.peer.port().to_be_bytes());
        header.extend(self.sequence.to_be_bytes());
        header.extend(self.acknowledged.to_be_bytes());
        header.push(((20 + options.len()) as u8 / 4) << 4);
        header.push(self.flags);
        header.extend(self.window.to_be_bytes());
        header.extend([0; 4]);
        header.extend_from_slice(options);
        let (from, to) = (self.from.ip(), self.peer.ip());
        let length = header.len() + data.len();
        let pseudo = pseudo_header(from, to, TCP, length);
        let sum = checksum(&[&pseudo, &header, data]);
        header[16..18].copy_from_slice(&sum.to_be_bytes());
        counters::add(to, counter::SEGMENTS_SENT);
        if self.flags & RST != 0 {
            counters::add(to, counter::REFUSALS);
        }
        let way = Way {
            whole: true,
            ..Way::with_hops(hops)
        };
        link.send(from, to, TCP, way, &[&header, data]);
    }
}

pub struct Tcp {
    local: SocketAddr,
    peer: SocketAddr,
    state: State,
    error: Option<Status>,
    /// How many machines each packet can go through.
    pub hops: u8,
    /// Ha llegado a abrirse.
    connected: bool,

    /// First byte sent that has not been acknowledged.
    unacknowledged: u32,
    /// The next one to send. It goes back on retransmission.
    next_out: u32,
    /// How far sending has got.
    highest: u32,
    /// Datos desde `unacknowledged`.
    outgoing: VecDeque<u8>,
    segment: usize,
    /// What fits in a packet to the other side.
    largest: usize,
    /// What the other side accepts, and what the network is believed to accept.
    window: usize,
    window_shift: u8,
    congestion: usize,
    threshold: usize,
    /// Nothing else will be sent; the other side has yet to know it or to confirm it.
    closing: bool,
    close_confirmed: bool,

    /// The next byte expected.
    next_in: u32,
    incoming: VecDeque<u8>,
    /// Pieces that have arrived ahead of time.
    early: Vec<(u32, Vec<u8>)>,
    /// The other side will not send anything else.
    finished: bool,
    acknowledge: bool,
    receive_shift: u8,
    announced: usize,

    timer: Option<u64>,
    timeout: u64,
    retries: u32,
    /// Byte whose acknowledgment is being timed and when it was sent.
    sample: Option<(u32, u64)>,
    round_trip: Option<(u64, u64)>,
    /// The program has already closed it: when it is abandoned.
    abandoned: Option<u64>,
    /// The traces have been told that it is open.
    pub is_told: bool,
}

/// `a - b` in the circular arithmetic of sequence numbers.
fn distance(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

impl Tcp {
    pub fn connect(link: &mut Link, port: u16, peer: SocketAddr, sequence: u32, hops: u8) -> Self {
        let local = SocketAddr::new(link.source_for(peer.ip()), port);
        let largest = link.segment(peer.ip());
        let mut tcp = Self::new(State::Connecting, local, peer, sequence, largest);
        tcp.hops = hops;
        counters::add(peer.ip(), counter::OPENED);
        tcp.send_syn(link);
        tcp
    }

    /// Answers whoever requests a connection.
    pub fn accept(
        link: &mut Link,
        local: SocketAddr,
        peer: SocketAddr,
        request: &Segment,
        sequence: u32,
    ) -> Self {
        let largest = link.segment(peer.ip());
        let mut tcp = Self::new(State::Accepting, local, peer, sequence, largest);
        tcp.read_options(request);
        counters::add(peer.ip(), counter::ACCEPTED);
        tcp.send_syn(link);
        tcp
    }

    fn new(
        state: State,
        local: SocketAddr,
        peer: SocketAddr,
        sequence: u32,
        largest: usize,
    ) -> Self {
        Self {
            local,
            peer,
            state,
            error: None,
            hops: TIME_TO_LIVE,
            connected: false,
            unacknowledged: sequence,
            next_out: sequence.wrapping_add(1),
            highest: sequence.wrapping_add(1),
            outgoing: VecDeque::new(),
            segment: DEFAULT_SEGMENT.min(largest),
            largest,
            window: 0,
            window_shift: 0,
            congestion: 0,
            threshold: usize::MAX,
            closing: false,
            close_confirmed: false,
            next_in: 0,
            incoming: VecDeque::new(),
            early: Vec::new(),
            finished: false,
            acknowledge: false,
            receive_shift: 0,
            announced: 0,
            timer: None,
            timeout: FIRST_TIMEOUT,
            retries: 0,
            sample: Some((sequence.wrapping_add(1), ticks())),
            round_trip: None,
            abandoned: None,
            is_told: false,
        }
    }

    pub fn is(&self, local: SocketAddr, peer: SocketAddr) -> bool {
        self.local == local && self.peer == peer && self.state != State::Closed
    }

    pub fn local(&self) -> SocketAddr {
        self.local
    }

    /// The next byte that the program will send, and the next one that it will read.
    pub fn sequences(&self) -> [u32; 2] {
        [
            self.unacknowledged.wrapping_add(self.outgoing.len() as u32),
            self.next_in.wrapping_sub(self.incoming.len() as u32),
        ]
    }

    /// How many times the same thing has been sent again.
    pub fn retries(&self) -> u32 {
        self.retries
    }

    /// The two sides have not agreed yet.
    fn is_starting(&self) -> bool {
        matches!(self.state, State::Connecting | State::Accepting)
    }

    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// State with the numbers of `MIB_TCP_STATE`, or `None` if there is no connection any more.
    pub fn state_number(&self) -> Option<u32> {
        Some(match self.state {
            State::Closed => return None,
            State::Connecting => 3,
            State::Accepting => 4,
            State::Open => match (self.closing, self.close_confirmed, self.finished) {
                (false, _, false) => 5,
                (false, _, true) => 8,
                (true, false, false) => 6,
                (true, true, false) => 7,
                (true, false, true) => 10,
                (true, true, true) => 11,
            },
        })
    }

    /// Whether it has connected, or why it cannot.
    pub fn is_open(&self) -> Result<bool, Status> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(!self.is_starting()),
        }
    }

    pub fn can_send(&self) -> bool {
        !self.is_starting() && self.outgoing.len() < SEND_CAPACITY || self.error.is_some()
    }

    /// How much fits right now.
    pub fn send_room(&self) -> usize {
        SEND_CAPACITY - self.outgoing.len()
    }

    pub fn can_receive(&self) -> bool {
        !self.incoming.is_empty() || self.finished || self.error.is_some()
    }

    /// What is seen by whoever waits on it with `\Device\Afd`, and why it could not connect.
    pub fn events(&self) -> (u32, Status) {
        let mut events = 0;
        if !self.incoming.is_empty() {
            events |= afd::RECEIVE;
        }
        match self.error {
            Some(error) if !self.connected => return (afd::CONNECT_FAIL, error),
            Some(_) => return (events | afd::ABORT, Status::SUCCESS),
            None => {}
        }
        if self.finished {
            events |= afd::DISCONNECT;
        }
        if self.connected {
            events |= afd::CONNECT;
        }
        if self.can_send() {
            events |= afd::SEND;
        }
        (events, Status::SUCCESS)
    }

    /// Accepts whatever fits and returns how much it was.
    pub fn write(&mut self, link: &mut Link, data: &[u8]) -> Result<usize, Status> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.closing {
            return Err(Status::CONNECTION_DISCONNECTED);
        }
        let count = data.len().min(SEND_CAPACITY - self.outgoing.len());
        self.outgoing.extend(&data[..count]);
        self.flush(link, false);
        Ok(count)
    }

    /// Reads whatever there is. `None` if it has to wait; zero bytes, the end.
    pub fn read(
        &mut self,
        link: &mut Link,
        target: &mut [u8],
        peek: bool,
    ) -> Result<Option<usize>, Status> {
        if self.incoming.is_empty() {
            return match (self.finished, self.error) {
                (true, _) => Ok(Some(0)),
                (_, Some(error)) => Err(error),
                _ => Ok(None),
            };
        }
        let count = target.len().min(self.incoming.len());
        for (to, from) in target.iter_mut().zip(&self.incoming) {
            *to = *from;
        }
        if !peek {
            self.incoming.drain(..count);
            // If the other side had run out of room, it is told that there is some.
            let room = self.room();
            if self.announced < RECEIVE_CAPACITY / 2 && room >= self.announced + 2 * SEGMENT {
                self.acknowledge = true;
                self.flush(link, false);
            }
        }
        Ok(Some(count))
    }

    /// It will not send anything else.
    pub fn finish(&mut self, link: &mut Link) {
        self.closing = true;
        if self.state == State::Open {
            self.flush(link, false);
        }
    }

    /// The program lets go of it: what is pending is sent and it says goodbye.
    pub fn abandon(&mut self, link: &mut Link) {
        if self.is_starting() || !self.incoming.is_empty() {
            self.reset(link);
        } else {
            self.abandoned = Some(ticks() + LINGER);
            self.finish(link);
        }
    }

    /// It no longer needs to be remembered. How many bytes there are to read.
    pub fn available(&self) -> usize {
        self.incoming.len()
    }

    pub fn is_over(&self) -> bool {
        let Some(until) = self.abandoned else {
            return self.state == State::Closed;
        };
        let agreed = self.close_confirmed && self.finished;
        self.state == State::Closed || agreed || ticks() >= until
    }

    /// Cuts it without saying goodbye.
    pub fn reset(&mut self, link: &mut Link) {
        if matches!(self.state, State::Open | State::Accepting) {
            self.send(link, RST | ACK, self.next_out, &[]);
        }
        self.fail(Status::CONNECTION_ABORTED);
    }

    fn fail(&mut self, error: Status) {
        if self.is_starting() {
            counters::add(self.peer.ip(), counter::FAILED);
        } else if self.state == State::Open {
            counters::add(self.peer.ip(), counter::CUT);
        }
        self.state = State::Closed;
        self.error = Some(error);
        self.timer = None;
        self.outgoing.clear();
        self.early.clear();
    }

    fn room(&self) -> usize {
        RECEIVE_CAPACITY - self.incoming.len()
    }

    fn send_syn(&mut self, link: &mut Link) {
        let segment = (self.largest as u16).to_be_bytes();
        // Maximum size, padding and window scale.
        let options = [2, 4, segment[0], segment[1], 1, 3, 3, RECEIVE_SHIFT];
        // When answering, the scale is only given if the other side has given it.
        let (flags, options) = match self.state {
            State::Accepting if self.receive_shift == 0 => (SYN | ACK, &options[..4]),
            State::Accepting => (SYN | ACK, &options[..]),
            _ => (SYN, &options[..]),
        };
        let header = Header {
            from: self.local,
            peer: self.peer,
            sequence: self.unacknowledged,
            acknowledged: self.next_in,
            flags,
            window: u16::MAX,
        };
        header.send(link, self.hops, options, &[]);
        self.timer = Some(ticks() + self.timeout);
    }

    fn send(&mut self, link: &mut Link, flags: u8, sequence: u32, data: &[u8]) {
        let window = (self.room() >> self.receive_shift).min(u16::MAX as usize);
        self.announced = window << self.receive_shift;
        self.acknowledge = false;
        let header = Header {
            from: self.local,
            peer: self.peer,
            sequence,
            acknowledged: self.next_in,
            flags,
            window: window as u16,
        };
        header.send(link, self.hops, &[], data);
    }

    /// Sends what the windows allow and, if needed, an acknowledgment. With `force` it sends at
    /// least one byte, to find out whether a closed window has opened.
    pub fn flush(&mut self, link: &mut Link, force: bool) {
        if self.state != State::Open {
            return;
        }
        let mut allowed = self.window.min(self.congestion);
        if force {
            allowed = allowed.max(1);
        }
        loop {
            let sent = distance(self.next_out, self.unacknowledged) as usize;
            let size = self
                .segment
                .min(self.outgoing.len().saturating_sub(sent))
                .min(allowed.saturating_sub(sent));
            // The goodbye takes up one more number, right after the data.
            let last = sent + size == self.outgoing.len();
            let farewell = self.closing && last;
            if size == 0 && !farewell {
                break;
            }
            let data: Vec<u8> = self.outgoing.range(sent..sent + size).copied().collect();
            let mut flags = ACK;
            if last {
                flags |= PSH;
            }
            if farewell {
                flags |= FIN;
            }
            let sequence = self.next_out;
            if distance(sequence, self.highest) < 0 {
                counters::add(self.peer.ip(), counter::REPEATED);
            }
            self.next_out = sequence.wrapping_add((size + farewell as usize) as u32);
            if distance(self.next_out, self.highest) > 0 {
                self.highest = self.next_out;
                // Retransmissions are not timed: there would be no knowing which one is being
                // answered.
                self.sample.get_or_insert((self.next_out, ticks()));
            }
            self.send(link, flags, sequence, &data);
            if farewell {
                break;
            }
        }
        let pending = self.next_out != self.unacknowledged || !self.outgoing.is_empty();
        if pending && self.timer.is_none() {
            self.timer = Some(ticks() + self.timeout);
        }
        if self.acknowledge {
            self.send(link, ACK, self.next_out, &[]);
        }
    }

    /// Less fits along the way than was believed: it is repeated in smaller pieces.
    pub fn shrink(&mut self, link: &mut Link) {
        self.largest = link.segment(self.peer.ip()).min(self.largest);
        if self.segment > self.largest {
            self.segment = self.largest;
            self.sample = None;
            self.next_out = self.unacknowledged;
            self.flush(link, false);
        }
    }

    /// Repeats what has gone too long without an acknowledgment.
    /// When it will have something to repeat.
    pub fn timer(&self) -> Option<u64> {
        self.timer
    }

    pub fn tick(&mut self, link: &mut Link) {
        if self.timer.is_none_or(|timer| ticks() < timer) {
            return;
        }
        self.retries += 1;
        if self.retries > MAX_RETRIES {
            return self.fail(Status::IO_TIMEOUT);
        }
        self.timeout = (self.timeout * 2).min(LONGEST_TIMEOUT);
        self.timer = None;
        self.sample = None;
        if self.is_starting() {
            counters::add(self.peer.ip(), counter::REPEATED);
            return self.send_syn(link);
        }
        self.threshold = (self.congestion / 2).max(2 * self.segment);
        self.congestion = self.segment;
        self.next_out = self.unacknowledged;
        self.flush(link, true);
    }

    pub fn receive(&mut self, link: &mut Link, segment: &Segment) {
        if self.state == State::Connecting {
            return self.receive_answer(link, segment);
        }
        if self.state == State::Accepting && segment.flags & RST == 0 {
            if segment.flags & SYN != 0 {
                // The reply has not reached it.
                return self.send_syn(link);
            }
            if segment.flags & ACK == 0 || segment.acknowledged != self.next_out {
                return;
            }
            self.window = (segment.window as usize) << self.window_shift;
            self.open(segment);
        }
        if segment.flags & RST != 0 {
            // It is only valid at its exact place: that way not just anyone can cause it.
            if segment.sequence == self.next_in {
                self.fail(Status::CONNECTION_RESET);
            }
            return;
        }
        if segment.flags & SYN != 0 || segment.flags & ACK == 0 {
            // Repeated or foreign to the connection: it is enough to say how far it has got.
            self.acknowledge = true;
            return self.flush(link, false);
        }
        self.receive_acknowledgment(segment);
        self.receive_data(link, segment);
        self.flush(link, false);
    }

    /// Reply to the connection request.
    fn receive_answer(&mut self, link: &mut Link, segment: &Segment) {
        let valid = segment.flags & ACK != 0 && segment.acknowledged == self.next_out;
        if !valid {
            return;
        }
        if segment.flags & RST != 0 {
            return self.fail(Status::CONNECTION_REFUSED);
        }
        if segment.flags & SYN == 0 {
            return;
        }
        self.read_options(segment);
        // In this segment the window is still unscaled.
        self.window = segment.window as usize;
        self.open(segment);
        self.acknowledge = true;
        self.flush(link, false);
    }

    /// What the other side says about itself at the start.
    fn read_options(&mut self, segment: &Segment) {
        self.next_in = segment.sequence.wrapping_add(1);
        if let Some(&[high, low]) = segment.option(2) {
            let theirs = u16::from_be_bytes([high, low]) as usize;
            self.segment = theirs.clamp(DEFAULT_SEGMENT, self.largest);
        }
        if let Some(&[shift]) = segment.option(3) {
            self.window_shift = shift.min(14);
            self.receive_shift = RECEIVE_SHIFT;
        }
    }

    /// Both sides agree.
    fn open(&mut self, segment: &Segment) {
        self.state = State::Open;
        self.connected = true;
        self.unacknowledged = segment.acknowledged;
        self.congestion = 10 * self.segment;
        self.measure(segment.acknowledged);
        self.timer = None;
        self.retries = 0;
    }

    fn receive_acknowledgment(&mut self, segment: &Segment) {
        let advance = distance(segment.acknowledged, self.unacknowledged);
        if advance < 0 || distance(segment.acknowledged, self.highest) > 0 {
            return;
        }
        self.window = (segment.window as usize) << self.window_shift;
        if advance == 0 {
            return;
        }
        let data = (advance as usize).min(self.outgoing.len());
        self.outgoing.drain(..data);
        // If there is one too many, it is that of the goodbye.
        self.close_confirmed |= advance as usize > data;
        self.unacknowledged = segment.acknowledged;
        if distance(self.unacknowledged, self.next_out) > 0 {
            self.next_out = self.unacknowledged;
        }
        self.congestion += if self.congestion < self.threshold {
            data.min(self.segment)
        } else {
            (self.segment * self.segment / self.congestion).max(1)
        };
        self.measure(segment.acknowledged);
        self.retries = 0;
        self.timer = (self.next_out != self.unacknowledged).then(|| ticks() + self.timeout);
    }

    /// Adjusts the retransmission timeout to how long an acknowledgment takes to arrive.
    fn measure(&mut self, acknowledged: u32) {
        let Some((sequence, start)) = self.sample else {
            return;
        };
        if distance(acknowledged, sequence) < 0 {
            return;
        }
        self.sample = None;
        let elapsed = ticks() - start;
        let (mean, deviation) = match self.round_trip {
            None => (elapsed, elapsed / 2),
            Some((mean, deviation)) => (
                (7 * mean + elapsed) / 8,
                (3 * deviation + mean.abs_diff(elapsed)) / 4,
            ),
        };
        self.round_trip = Some((mean, deviation));
        self.timeout = (mean + 4 * deviation).clamp(SHORTEST_TIMEOUT, LONGEST_TIMEOUT);
    }

    fn receive_data(&mut self, link: &mut Link, segment: &Segment) {
        let farewell = segment.flags & FIN != 0;
        if segment.data.is_empty() && !farewell {
            return;
        }
        self.acknowledge = true;
        if self.finished {
            return;
        }
        if self.abandoned.is_some() && !segment.data.is_empty() {
            // Nadie va a leerlo.
            return self.reset(link);
        }
        let end = segment.sequence.wrapping_add(segment.data.len() as u32);
        if distance(segment.sequence, self.next_in) > 0 {
            let held: usize = self.early.iter().map(|(_, data)| data.len()).sum();
            let ahead = distance(end, self.next_in) as usize;
            let known = self.early.iter().any(|(at, _)| *at == segment.sequence);
            let fits = ahead <= self.room() && held + segment.data.len() <= RECEIVE_CAPACITY;
            if fits && !known && !segment.data.is_empty() {
                self.early.push((segment.sequence, segment.data.to_vec()));
            }
            return;
        }
        self.append(segment.sequence, segment.data);
        // Those that had arrived ahead of time and now fit in.
        while let Some(index) = self
            .early
            .iter()
            .position(|(at, _)| distance(*at, self.next_in) <= 0)
        {
            let (at, data) = self.early.swap_remove(index);
            self.append(at, &data);
        }
        if farewell && end == self.next_in {
            self.next_in = self.next_in.wrapping_add(1);
            self.finished = true;
        }
    }

    /// Adds some data that starts at `next_in` or before, if there is room left.
    fn append(&mut self, sequence: u32, data: &[u8]) {
        let repeated = distance(self.next_in, sequence) as usize;
        let new = data.get(repeated..).unwrap_or_default();
        let count = new.len().min(self.room());
        self.incoming.extend(&new[..count]);
        self.next_in = self.next_in.wrapping_add(count as u32);
    }
}
