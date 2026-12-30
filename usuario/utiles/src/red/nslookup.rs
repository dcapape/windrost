//! `nslookup`: asks a name server, which may be another one than the system's.

use crate::names::resolve;
use ordenes::{Failure, Result, failure, network, print, read_line, say};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const SOA: u16 = 6;
const PTR: u16 = 12;
const MX: u16 = 15;
const TXT: u16 = 16;
const AAAA: u16 = 28;
const SRV: u16 = 33;
const ANY: u16 = 255;
const KINDS: [(&str, u16); 11] = [
    ("A", A),
    ("NS", NS),
    ("CNAME", CNAME),
    ("SOA", SOA),
    ("PTR", PTR),
    ("MX", MX),
    ("TXT", TXT),
    ("AAAA", AAAA),
    ("SRV", SRV),
    ("ANY", ANY),
    ("A or AAAA", 0),
];

struct Asker {
    server: IpAddr,
    server_name: Option<String>,
    port: u16,
    /// Zero is the usual: the addresses of the two versions.
    kind: u16,
    time: Duration,
    retries: u32,
    /// Always over TCP.
    circuit: bool,
}

/// One thing the server says.
struct Record {
    name: String,
    kind: u16,
    data: Data,
}

enum Data {
    Address(IpAddr),
    /// Of the other names, how it is shown.
    Text(String),
}

struct Answer {
    code: u8,
    is_truncated: bool,
    has_authority: bool,
    records: Vec<Record>,
}

enum Problem {
    TimedOut,
    Refused(String),
}

fn question(id: u16, name: &str, kind: u16) -> Option<Vec<u8>> {
    let mut packet = id.to_be_bytes().to_vec();
    // It may ask others, and there is one question.
    packet.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for part in name.trim_end_matches('.').split('.') {
        if part.is_empty() || part.len() > 63 {
            return None;
        }
        packet.push(part.len() as u8);
        packet.extend(part.bytes());
    }
    packet.push(0);
    packet.extend(kind.to_be_bytes());
    packet.extend([0, 1]);
    Some(packet)
}

/// Reads an answer. Everything in it comes from outside: any place may be missing.
struct Reader<'a> {
    packet: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        self.at += 1;
        self.packet.get(self.at - 1).copied()
    }

    fn short(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes([self.byte()?, self.byte()?]))
    }

    fn long(&mut self) -> Option<u32> {
        Some((self.short()? as u32) << 16 | self.short()? as u32)
    }

    /// A name, which can continue in an earlier place.
    fn name(&mut self) -> Option<String> {
        let mut parts = Vec::new();
        let mut back = None;
        // Each jump goes further back, so that it ends.
        let mut limit = self.at;
        loop {
            let length = self.byte()? as usize;
            match length {
                0 => break,
                1..64 => {
                    let part = self.packet.get(self.at..self.at + length)?;
                    parts.push(String::from_utf8_lossy(part).into_owned());
                    self.at += length;
                }
                192.. => {
                    let place = (length & 63) << 8 | self.byte()? as usize;
                    back = back.or(Some(self.at));
                    if place >= limit {
                        return None;
                    }
                    (limit, self.at) = (place, place);
                }
                _ => return None,
            }
        }
        self.at = back.unwrap_or(self.at);
        Some(parts.join("."))
    }

    fn record(&mut self) -> Option<Record> {
        let name = self.name()?;
        let (kind, _class, _time, length) =
            (self.short()?, self.short()?, self.long()?, self.short()?);
        let end = self.at + length as usize;
        let bytes = self.packet.get(self.at..end)?;
        let data = match kind {
            A => Data::Address(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?).into()),
            AAAA => Data::Address(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?).into()),
            NS => Data::Text(format!("nameserver = {}", self.name()?)),
            CNAME => Data::Text(format!("canonical name = {}", self.name()?)),
            PTR => Data::Text(format!("name = {}", self.name()?)),
            MX => {
                let preference = self.short()?;
                let host = self.name()?;
                Data::Text(format!(
                    "MX preference = {preference}, mail exchanger = {host}"
                ))
            }
            TXT => {
                let mut texts = String::new();
                while self.at < end {
                    let length = self.byte()? as usize;
                    let text = self.packet.get(self.at..self.at + length)?;
                    texts += &format!("\r\n\r\n        \"{}\"", printable(text));
                    self.at += length;
                }
                Data::Text(format!("text ={texts}"))
            }
            SOA => {
                let (server, mail) = (self.name()?, self.name()?);
                let numbers = [
                    self.long()?,
                    self.long()?,
                    self.long()?,
                    self.long()?,
                    self.long()?,
                ];
                let titles = ["serial ", "refresh", "retry  ", "expire ", "default TTL"];
                let mut text = format!(
                    "\r\n        primary name server = {server}\r\n        responsible mail addr = {mail}"
                );
                for (title, number) in titles.iter().zip(numbers) {
                    text += &format!("\r\n        {title} = {number}");
                }
                Data::Text(text)
            }
            SRV => {
                let numbers = [self.short()?, self.short()?, self.short()?];
                let host = self.name()?;
                let [priority, weight, port] = numbers;
                Data::Text(format!(
                    "SRV service location:\r\n          priority       = {priority}\r\n          \
                     weight         = {weight}\r\n          port           = {port}\r\n          svr \
                     hostname   = {host}"
                ))
            }
            kind => Data::Text(format!("record of type {kind}, {length} bytes")),
        };
        self.at = end;
        Some(Record { name, kind, data })
    }
}

/// Without the characters that would move the cursor or change its color.
fn printable(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn parse(packet: &[u8]) -> Option<Answer> {
    let mut reader = Reader { packet, at: 2 };
    let flags = reader.short()?;
    let counts = [reader.short()?, reader.short()?, reader.short()?];
    reader.short()?;
    for _ in 0..counts[0] {
        reader.name()?;
        reader.long()?;
    }
    let mut records = Vec::new();
    for _ in 0..counts[1] {
        // A bad one spoils only those after it.
        let Some(mut record) = reader.record() else {
            break;
        };
        record.name = printable(record.name.as_bytes());
        records.push(record);
    }
    Some(Answer {
        code: (flags & 15) as u8,
        is_truncated: flags & 0x200 != 0,
        has_authority: flags & 0x400 != 0,
        records,
    })
}

impl Asker {
    fn send(&self, packet: &[u8]) -> io::Result<Vec<u8>> {
        let to = SocketAddr::new(self.server, self.port);
        let mut answer = vec![0; 4096];
        if !self.circuit {
            let own: IpAddr = match self.server {
                IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
            };
            let socket = UdpSocket::bind((own, 0))?;
            socket.set_read_timeout(Some(self.time))?;
            // Only what comes from that server is received.
            socket.connect(to)?;
            socket.send(packet)?;
            loop {
                let size = socket.recv(&mut answer)?;
                // Something late from an earlier question is not the answer.
                if answer[..size].starts_with(&packet[..2]) {
                    answer.truncate(size);
                    break;
                }
            }
            if !parse(&answer).is_some_and(|answer| answer.is_truncated) {
                return Ok(answer);
            }
        }
        let mut stream = TcpStream::connect_timeout(&to, self.time)?;
        stream.set_read_timeout(Some(self.time))?;
        let length = (packet.len() as u16).to_be_bytes();
        stream.write_all(&[&length, packet].concat())?;
        let mut length = [0; 2];
        stream.read_exact(&mut length)?;
        let mut answer = vec![0; u16::from_be_bytes(length) as usize];
        stream.read_exact(&mut answer)?;
        Ok(answer)
    }

    fn ask(&self, name: &str, kind: u16) -> std::result::Result<Answer, Problem> {
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let id = (since.subsec_nanos() >> 4) as u16;
        let bad = || Problem::Refused("Unspecified error".to_owned());
        let packet = question(id, name, kind).ok_or_else(bad)?;
        for _ in 0..=self.retries {
            match self.send(&packet) {
                Ok(answer) => return parse(&answer).ok_or_else(bad),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    say!("DNS request timed out.");
                    say!("    timeout was {} seconds.", self.time.as_secs());
                }
                Err(_) => return Err(Problem::Refused("No response from server".to_owned())),
            }
        }
        Err(Problem::TimedOut)
    }

    /// What the server calls that address. If it does not answer, the question itself says so.
    fn name_of(&self, address: IpAddr) -> Option<String> {
        let packet = question(1, &reversed(address), PTR)?;
        let answer = parse(&self.send(&packet).ok()?)?;
        answer.records.iter().find_map(|record| match &record.data {
            Data::Text(text) if record.kind == PTR => Some(text.strip_prefix("name = ")?.into()),
            _ => None,
        })
    }

    fn title(&self) -> String {
        self.server_name
            .clone()
            .unwrap_or_else(|| "UnKnown".to_owned())
    }

    fn show_server(&self) {
        say!("Server:  {}", self.title());
        say!("Address:  {}", self.server);
        say!("");
    }

    fn find(&self, name: &str) -> Result<u8> {
        self.show_server();
        let address = name.parse::<IpAddr>().ok();
        let (question, kinds) = match address {
            Some(address) => (reversed(address), vec![PTR]),
            None if self.kind == 0 => (name.to_owned(), vec![A, AAAA]),
            None => (name.to_owned(), vec![self.kind]),
        };
        let mut records = Vec::new();
        let mut has_authority = true;
        for kind in &kinds {
            let answer = match self.ask(&question, *kind) {
                Ok(answer) => answer,
                Err(Problem::TimedOut) => {
                    return Err(failure(
                        1,
                        format!("*** Request to {} timed-out", self.title()),
                    ));
                }
                Err(Problem::Refused(text)) => return Err(self.not_found(name, &text)),
            };
            let text = match answer.code {
                0 => {
                    has_authority &= answer.has_authority;
                    records.extend(answer.records);
                    continue;
                }
                1 => "Format error",
                2 => "Server failed",
                3 => "Non-existent domain",
                4 => "Not implemented",
                5 => "Query refused",
                _ => "Unspecified error",
            };
            return Err(self.not_found(name, text));
        }
        if records.is_empty() {
            let kind = KINDS
                .iter()
                .find(|(_, kind)| *kind == self.kind)
                .map_or("", |kind| kind.0);
            say!("*** No {kind} records available for {name}");
            return Ok(1);
        }
        if !has_authority && address.is_none() {
            say!("Non-authoritative answer:");
        }
        if self.kind == 0 || self.kind == A || self.kind == AAAA {
            show_addresses(name, address, &records);
        } else {
            for record in &records {
                match &record.data {
                    Data::Address(address) => say!("{}\tinternet address = {address}", record.name),
                    Data::Text(text) => say!("{}\t{text}", record.name),
                }
            }
        }
        say!("");
        Ok(0)
    }

    fn not_found(&self, name: &str, text: &str) -> Failure {
        failure(1, format!("*** {} can't find {name}: {text}", self.title()))
    }

    /// Asks another server from now on.
    fn change(&mut self, server: &str) -> Result {
        let missing = || {
            failure(
                1,
                format!("*** Can't find address for server {server}: Non-existent domain"),
            )
        };
        let (address, _) = resolve(server, None).ok_or_else(missing)?;
        self.server = address;
        self.server_name = match server.parse::<IpAddr>() {
            Ok(address) => self.name_of(address),
            Err(_) => Some(server.to_owned()),
        };
        Ok(())
    }

    /// `type=mx`, `timeout=5`…
    fn set(&mut self, option: &str) -> Result {
        let bad = || failure(1, format!("*** Invalid option: {option}"));
        let lower = option.to_lowercase();
        let (name, value) = lower.split_once('=').unwrap_or((&lower, ""));
        match name {
            "type" | "q" | "querytype" | "ty" => {
                let kind = KINDS
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(value));
                self.kind = kind
                    .ok_or_else(|| failure(1, format!("unknown query type: {value}")))?
                    .1;
            }
            "timeout" | "ti" => {
                let time = value.parse().ok().filter(|&time| time > 0);
                self.time = Duration::from_secs(time.ok_or_else(bad)?);
            }
            "retry" | "ret" => self.retries = value.parse().map_err(|_| bad())?,
            "port" | "po" => self.port = value.parse().map_err(|_| bad())?,
            "vc" => self.circuit = true,
            "novc" => self.circuit = false,
            // They change nothing here: it neither adds domains nor explains itself.
            "debug" | "nodebug" | "d2" | "nod2" | "recurse" | "norecurse" | "search"
            | "nosearch" | "defname" | "nodefname" | "ignoretc" | "noignoretc" => {}
            _ => return Err(bad()),
        }
        Ok(())
    }

    /// Without arguments it asks for them.
    fn talk(&mut self) -> Result<u8> {
        self.show_server_again();
        loop {
            print(format_args!("> "));
            let Some(line) = read_line() else {
                return Ok(0);
            };
            let words: Vec<&str> = line.split_whitespace().collect();
            let done = match words[..] {
                [] => Ok(()),
                ["exit"] => return Ok(0),
                ["help" | "?"] => {
                    ordenes::help::show("nslookup");
                    Ok(())
                }
                ["server" | "lserver", server] => {
                    let done = self.change(server);
                    if done.is_ok() {
                        self.show_server_again();
                    }
                    done
                }
                ["set", option] => self.set(option),
                [name] => self.find(name).map(drop),
                [name, server] => {
                    let before = (self.server, self.server_name.clone());
                    let done = self.change(server).and_then(|()| self.find(name).map(drop));
                    (self.server, self.server_name) = before;
                    done
                }
                _ => Err(failure(1, format!("Unrecognized command: {line}"))),
            };
            if let Err(failure) = done {
                say!("{}", failure.text);
            }
        }
    }

    fn show_server_again(&self) {
        say!("Default Server:  {}", self.title());
        say!("Address:  {}", self.server);
        say!("");
    }
}

/// The name under which the name of an address is looked for.
fn reversed(address: IpAddr) -> String {
    match address {
        IpAddr::V4(address) => {
            let [a, b, c, d] = address.octets();
            format!("{d}.{c}.{b}.{a}.in-addr.arpa")
        }
        IpAddr::V6(address) => {
            let digits = address.octets().into_iter().rev();
            let digits = digits.flat_map(|byte| [byte & 15, byte >> 4]);
            digits
                .map(|digit| format!("{digit:x}."))
                .collect::<String>()
                + "ip6.arpa"
        }
    }
}

fn show_addresses(name: &str, address: Option<IpAddr>, records: &[Record]) {
    if let Some(address) = address {
        let names = records.iter().filter_map(|record| match &record.data {
            Data::Text(text) if record.kind == PTR => text.strip_prefix("name = "),
            _ => None,
        });
        for name in names {
            say!("Name:    {name}");
        }
        say!("Address:  {address}");
        return;
    }
    let mut addresses: Vec<IpAddr> = Vec::new();
    let mut real = name;
    for record in records {
        if let Data::Address(address) = record.data {
            addresses.push(address);
            real = &record.name;
        }
    }
    // The IPv6 ones go first.
    addresses.sort_by_key(IpAddr::is_ipv4);
    say!("Name:    {real}");
    for (index, address) in addresses.iter().enumerate() {
        match (index, addresses.len()) {
            (0, 1) => say!("Address:  {address}"),
            (0, _) => say!("Addresses:  {address}"),
            _ => say!("\t  {address}"),
        }
    }
    let mut aliases = records
        .iter()
        .filter(|record| record.kind == CNAME)
        .peekable();
    if aliases.peek().is_some() {
        let names: Vec<_> = aliases.map(|record| record.name.as_str()).collect();
        say!("Aliases:  {}", names.join("\r\n\t  "));
    }
}

/// The server the system uses.
fn own_server() -> Option<IpAddr> {
    let card = network::information().ok()??;
    if card.dns != [0; 4] {
        return Some(Ipv4Addr::from(card.dns).into());
    }
    let long = card.long.dns;
    (long != [0; 16]).then(|| Ipv6Addr::from(long).into())
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let mut asker = Asker {
        server: Ipv4Addr::UNSPECIFIED.into(),
        server_name: None,
        port: 53,
        kind: 0,
        time: Duration::from_secs(2),
        retries: 1,
        circuit: false,
    };
    let mut rest = Vec::new();
    for argument in arguments {
        match argument
            .strip_prefix('-')
            .filter(|option| !option.is_empty())
        {
            Some(option) => asker.set(option)?,
            None => rest.push(argument.as_str()),
        }
    }
    match rest.get(1) {
        Some(server) => asker.change(server)?,
        None => {
            let missing = || failure(1, "*** Default servers are not available");
            asker.server = own_server().ok_or_else(missing)?;
            asker.server_name = asker.name_of(asker.server);
        }
    }
    match rest[..] {
        [] | ["-", _] => asker.talk(),
        [name] | [name, _] => asker.find(name),
        _ => {
            ordenes::help::show("nslookup");
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read() {
        let mut packet = question(7, "a.example", A).unwrap();
        packet[2..4].copy_from_slice(&[0x81, 0x80]);
        packet[7] = 2;
        // `a.example` is an alias of `b.example`, which is at 1.2.3.4.
        packet.extend([0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 9, 0, 4, 1, b'b', 0xC0, 14]);
        packet.extend([0xC0, 39, 0, 1, 0, 1, 0, 0, 0, 9, 0, 4, 1, 2, 3, 4]);
        let answer = parse(&packet).unwrap();
        assert_eq!((answer.code, answer.records.len()), (0, 2));
        assert_eq!(answer.records[0].name, "a.example");
        assert!(
            matches!(&answer.records[0].data, Data::Text(text) if text == "canonical name = b.example")
        );
        assert_eq!(answer.records[1].name, "b.example");
        assert!(
            matches!(answer.records[1].data, Data::Address(IpAddr::V4(one)) if one.octets() == [1, 2, 3, 4])
        );
    }

    #[test]
    fn a_name_cannot_go_round() {
        // It points at itself.
        let mut reader = Reader {
            packet: &[0xC0, 0],
            at: 0,
        };
        assert_eq!(reader.name(), None);
        let mut cut = Reader {
            packet: &[5, b'a'],
            at: 0,
        };
        assert_eq!(cut.name(), None);
    }

    #[test]
    fn addresses_backwards() {
        let short = "1.2.3.4".parse().unwrap();
        assert_eq!(reversed(short), "4.3.2.1.in-addr.arpa");
        let long = reversed("2001:db8::1".parse().unwrap());
        assert!(long.starts_with("1.0.0.0.") && long.ends_with("8.b.d.0.1.0.0.2.ip6.arpa"));
    }
}
