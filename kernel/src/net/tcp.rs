//! Una conexión TCP (RFC 9293), la inicie quien la inicie. Con ventana escalada
//! (RFC 7323), plazos de reenvío medidos (RFC 6298) y arranque lento.

use super::packet::{Link, TCP, TIME_TO_LIVE, Way, checksum, pseudo_header, u16_at, u32_at};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::nt::{Status, afd};
use core::net::{IpAddr, SocketAddr};

const FIN: u8 = 1 << 0;
const SYN: u8 = 1 << 1;
const RST: u8 = 1 << 2;
const PSH: u8 = 1 << 3;
const ACK: u8 = 1 << 4;

/// Lo que cabe en una trama Ethernet sin fragmentar. En IPv6, algo menos.
const SEGMENT: usize = 1460;
const DEFAULT_SEGMENT: usize = 536;
/// Lo que se guarda sin que el programa lo haya leído.
const RECEIVE_CAPACITY: usize = 256 * 1024;
const RECEIVE_SHIFT: u8 = 3;
pub const SEND_CAPACITY: usize = 64 * 1024;

const FIRST_TIMEOUT: u64 = TICKS_PER_SECOND;
const SHORTEST_TIMEOUT: u64 = TICKS_PER_SECOND * 3 / 10;
const LONGEST_TIMEOUT: u64 = TICKS_PER_SECOND * 16;
const MAX_RETRIES: u32 = 7;
/// Tiempo para despedirse de una conexión que el programa ya ha cerrado.
const LINGER: u64 = TICKS_PER_SECOND * 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// La ha pedido este lado.
    Connecting,
    /// La ha pedido el otro, y falta que confirme la respuesta.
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

    /// Valor de una opción de la cabecera.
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

    /// ¿Pide una conexión nueva?
    pub fn is_request(&self) -> bool {
        self.flags & (SYN | ACK | RST) == SYN
    }

    /// Rechaza un segmento que no es de ninguna conexión.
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
    /// `options` debe ocupar un múltiplo de cuatro bytes.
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
    /// Por cuántos equipos puede pasar cada paquete.
    pub hops: u8,
    /// Ha llegado a abrirse.
    connected: bool,

    /// Primer byte enviado del que no hay acuse.
    unacknowledged: u32,
    /// El siguiente que toca enviar. Retrocede al repetir.
    next_out: u32,
    /// Hasta dónde se ha llegado a enviar.
    highest: u32,
    /// Datos desde `unacknowledged`.
    outgoing: VecDeque<u8>,
    segment: usize,
    /// Lo que cabe en un paquete hasta el otro lado.
    largest: usize,
    /// Lo que admite el otro lado, y lo que se cree que admite la red.
    window: usize,
    window_shift: u8,
    congestion: usize,
    threshold: usize,
    /// No se enviará nada más; falta que lo sepa el otro lado o que lo confirme.
    closing: bool,
    close_confirmed: bool,

    /// El siguiente byte que se espera.
    next_in: u32,
    incoming: VecDeque<u8>,
    /// Trozos que han llegado antes de tiempo.
    early: Vec<(u32, Vec<u8>)>,
    /// El otro lado no enviará nada más.
    finished: bool,
    acknowledge: bool,
    receive_shift: u8,
    announced: usize,

    timer: Option<u64>,
    timeout: u64,
    retries: u32,
    /// Byte cuyo acuse se está cronometrando y cuándo se envió.
    sample: Option<(u32, u64)>,
    round_trip: Option<(u64, u64)>,
    /// El programa ya la ha cerrado: cuándo se abandona.
    abandoned: Option<u64>,
}

/// `a - b` en la aritmética circular de los números de secuencia.
fn distance(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b) as i32
}

impl Tcp {
    pub fn connect(link: &mut Link, port: u16, peer: SocketAddr, sequence: u32, hops: u8) -> Self {
        let local = SocketAddr::new(link.source_for(peer.ip()), port);
        let largest = link.segment(peer.ip());
        let mut tcp = Self::new(State::Connecting, local, peer, sequence, largest);
        tcp.hops = hops;
        tcp.send_syn(link);
        tcp
    }

    /// Contesta a quien pide una conexión.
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
        }
    }

    pub fn is(&self, local: SocketAddr, peer: SocketAddr) -> bool {
        self.local == local && self.peer == peer && self.state != State::Closed
    }

    pub fn local(&self) -> SocketAddr {
        self.local
    }

    /// Aún no se han puesto de acuerdo los dos lados.
    fn is_starting(&self) -> bool {
        matches!(self.state, State::Connecting | State::Accepting)
    }

    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// Estado con los números de `MIB_TCP_STATE`, o `None` si ya no hay conexión.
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

    /// Si ya se ha conectado, o por qué no puede.
    pub fn is_open(&self) -> Result<bool, Status> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(!self.is_starting()),
        }
    }

    pub fn can_send(&self) -> bool {
        !self.is_starting() && self.outgoing.len() < SEND_CAPACITY || self.error.is_some()
    }

    /// Cuánto cabe ahora mismo.
    pub fn send_room(&self) -> usize {
        SEND_CAPACITY - self.outgoing.len()
    }

    pub fn can_receive(&self) -> bool {
        !self.incoming.is_empty() || self.finished || self.error.is_some()
    }

    /// Lo que ve quien espera por ella con `\Device\Afd`, y por qué no se ha podido
    /// conectar.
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

    /// Acepta lo que quepa y devuelve cuánto ha sido.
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

    /// Lee lo que haya. `None` si hay que esperar; cero bytes, el final.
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
            // Si el otro lado se había quedado sin sitio, se le avisa de que hay.
            let room = self.room();
            if self.announced < RECEIVE_CAPACITY / 2 && room >= self.announced + 2 * SEGMENT {
                self.acknowledge = true;
                self.flush(link, false);
            }
        }
        Ok(Some(count))
    }

    /// No enviará nada más.
    pub fn finish(&mut self, link: &mut Link) {
        self.closing = true;
        if self.state == State::Open {
            self.flush(link, false);
        }
    }

    /// El programa la suelta: se termina de enviar lo pendiente y se despide.
    pub fn abandon(&mut self, link: &mut Link) {
        if self.is_starting() || !self.incoming.is_empty() {
            self.reset(link);
        } else {
            self.abandoned = Some(ticks() + LINGER);
            self.finish(link);
        }
    }

    /// Ya no hace falta recordarla.
    /// Cuántos bytes hay por leer.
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

    /// La corta sin despedirse.
    pub fn reset(&mut self, link: &mut Link) {
        if matches!(self.state, State::Open | State::Accepting) {
            self.send(link, RST | ACK, self.next_out, &[]);
        }
        self.fail(Status::CONNECTION_ABORTED);
    }

    fn fail(&mut self, error: Status) {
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
        // Tamaño máximo, relleno y escala de la ventana.
        let options = [2, 4, segment[0], segment[1], 1, 3, 3, RECEIVE_SHIFT];
        // Al contestar, la escala solo se dice si el otro la ha dicho.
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

    /// Envía lo que permitan las ventanas y, si hace falta, un acuse. Con `force`
    /// envía al menos un byte, para saber si se ha abierto una ventana cerrada.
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
            // La despedida ocupa un número más, justo detrás de los datos.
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
            self.next_out = sequence.wrapping_add((size + farewell as usize) as u32);
            if distance(self.next_out, self.highest) > 0 {
                self.highest = self.next_out;
                // Lo repetido no se cronometra: no se sabría a cuál contestan.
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

    /// Por el camino cabe menos de lo que se creía: se repite en trozos más pequeños.
    pub fn shrink(&mut self, link: &mut Link) {
        self.largest = link.segment(self.peer.ip()).min(self.largest);
        if self.segment > self.largest {
            self.segment = self.largest;
            self.sample = None;
            self.next_out = self.unacknowledged;
            self.flush(link, false);
        }
    }

    /// Repite lo que lleve demasiado tiempo sin acuse.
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
                // No le ha llegado la respuesta.
                return self.send_syn(link);
            }
            if segment.flags & ACK == 0 || segment.acknowledged != self.next_out {
                return;
            }
            self.window = (segment.window as usize) << self.window_shift;
            self.open(segment);
        }
        if segment.flags & RST != 0 {
            // Solo vale en su sitio exacto: así no puede provocarlo cualquiera.
            if segment.sequence == self.next_in {
                self.fail(Status::CONNECTION_RESET);
            }
            return;
        }
        if segment.flags & SYN != 0 || segment.flags & ACK == 0 {
            // Repetido o ajeno a la conexión: basta con decir por dónde va.
            self.acknowledge = true;
            return self.flush(link, false);
        }
        self.receive_acknowledgment(segment);
        self.receive_data(link, segment);
        self.flush(link, false);
    }

    /// Respuesta a la petición de conexión.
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
        // En este segmento la ventana aún va sin escalar.
        self.window = segment.window as usize;
        self.open(segment);
        self.acknowledge = true;
        self.flush(link, false);
    }

    /// Lo que el otro lado dice de sí mismo al empezar.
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

    /// Los dos lados están de acuerdo.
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
        // Si sobra uno, es el de la despedida.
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

    /// Ajusta el plazo de reenvío a lo que tarda en llegar un acuse.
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
        // Los que habían llegado antes de tiempo y ahora encajan.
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

    /// Añade unos datos que empiezan en `next_in` o antes, si queda sitio.
    fn append(&mut self, sequence: u32, data: &[u8]) {
        let repeated = distance(self.next_in, sequence) as usize;
        let new = data.get(repeated..).unwrap_or_default();
        let count = new.len().min(self.room());
        self.incoming.extend(&new[..count]);
        self.next_in = self.next_in.wrapping_add(count as u32);
    }
}
