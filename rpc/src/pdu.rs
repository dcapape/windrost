//! The messages of the connection-oriented protocol, version 5 (chapter 12 of C706, and MS-RPCE).
//! Numbers are always written with the smallest part first, and the same is asked of the others.

use crate::{Result, Syntax, error};
use alloc::vec::Vec;

pub const HEADER: usize = 16;
/// The largest one that is sent and accepted: the one of Windows.
pub const LARGEST: u16 = 5840;
/// What everyone has to accept.
pub const SMALLEST: u16 = 1432;

pub mod kind {
    pub const REQUEST: u8 = 0;
    pub const RESPONSE: u8 = 2;
    pub const FAULT: u8 = 3;
    pub const BIND: u8 = 11;
    pub const BIND_ACK: u8 = 12;
    pub const BIND_NAK: u8 = 13;
    pub const ALTER: u8 = 14;
    pub const ALTER_ACK: u8 = 15;
    pub const SHUTDOWN: u8 = 17;
    pub const CANCEL: u8 = 18;
    pub const ORPHANED: u8 = 19;
}

pub mod flag {
    pub const FIRST: u8 = 1;
    pub const LAST: u8 = 2;
    pub const DID_NOT_EXECUTE: u8 = 0x20;
    /// Nobody waits for an answer.
    pub const MAYBE: u8 = 0x40;
    pub const OBJECT: u8 = 0x80;
}

/// What a fault says when it is not an error of Windows.
pub mod fault {
    pub const OPERATION_OUT_OF_RANGE: u32 = 0x1C01_0002;
    pub const UNKNOWN_INTERFACE: u32 = 0x1C01_0003;
    pub const PROTOCOL: u32 = 0x1C01_000B;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Header {
    pub kind: u8,
    pub flags: u8,
    /// Of the whole message, with this.
    pub size: u16,
    pub security: u16,
    pub call: u32,
}

impl Header {
    pub fn read(bytes: &[u8; HEADER]) -> Result<Self> {
        let pair = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let header = Self {
            kind: bytes[2],
            flags: bytes[3],
            size: pair(8),
            security: pair(10),
            call: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        };
        // The fifth byte says that the smallest part goes first, and that the text is ASCII.
        match bytes[0] == 5 && bytes[4] == 0x10 && usize::from(header.size) >= HEADER {
            true => Ok(header),
            false => Err(error::PROTOCOL),
        }
    }

    pub fn is_first(&self) -> bool {
        self.flags & flag::FIRST != 0
    }

    pub fn is_last(&self) -> bool {
        self.flags & flag::LAST != 0
    }
}

/// A message that is being written. Its size goes in when it is finished.
struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u8, flags: u8, call: u32) -> Self {
        let mut bytes = alloc::vec![5, 0, kind, flags, 0x10, 0, 0, 0, 0, 0, 0, 0];
        bytes.extend(call.to_le_bytes());
        Self(bytes)
    }

    fn pair(mut self, value: u16) -> Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn number(mut self, value: u32) -> Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn put(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }

    fn end(mut self) -> Vec<u8> {
        let size = self.0.len() as u16;
        self.0[8..10].copy_from_slice(&size.to_le_bytes());
        self.0
    }
}

/// What is left to read of the body of a message.
struct Reader<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(all: &'a [u8]) -> Self {
        Self { all, at: 0 }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(size).ok_or(error::PROTOCOL)?;
        let found = self.all.get(self.at..end).ok_or(error::PROTOCOL)?;
        self.at = end;
        Ok(found)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| error::PROTOCOL)
    }

    fn pair(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn number(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn syntax(&mut self) -> Result<Syntax> {
        self.array().map(|bytes| Syntax::read(&bytes))
    }

    /// The body comes after a header whose size is a multiple of this.
    fn align(&mut self, to: usize) -> Result {
        let missing = self.at.next_multiple_of(to) - self.at;
        self.take(missing).map(|_| ())
    }

    fn rest(self) -> &'a [u8] {
        &self.all[self.at..]
    }
}

/// An interface that a client wants to use in this connection, and the formats that it knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub id: u16,
    pub interface: Syntax,
    pub formats: Vec<Syntax>,
}

/// The start of a connection, or another interface for one that there is already.
#[derive(Clone, Debug, PartialEq)]
pub struct Bind {
    pub most_sent: u16,
    pub most_received: u16,
    /// The connections of the same client to the same server share it. Zero asks for a new one.
    pub group: u32,
    pub contexts: Vec<Context>,
}

impl Bind {
    /// `kind` is `BIND` or `ALTER`.
    pub fn write(&self, kind: u8, call: u32) -> Vec<u8> {
        let mut writer = Writer::new(kind, flag::FIRST | flag::LAST, call)
            .pair(self.most_sent)
            .pair(self.most_received)
            .number(self.group)
            .put(&[self.contexts.len() as u8, 0, 0, 0]);
        for context in &self.contexts {
            writer = writer
                .pair(context.id)
                .put(&[context.formats.len() as u8, 0])
                .put(&context.interface.bytes());
            for format in &context.formats {
                writer = writer.put(&format.bytes());
            }
        }
        writer.end()
    }

    pub fn read(body: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        let mut bind = Self {
            most_sent: reader.pair()?,
            most_received: reader.pair()?,
            group: reader.number()?,
            contexts: Vec::new(),
        };
        let count = reader.array::<4>()?[0];
        for _ in 0..count {
            let id = reader.pair()?;
            let formats = reader.array::<2>()?[0];
            let interface = reader.syntax()?;
            let formats = (0..formats)
                .map(|_| reader.syntax())
                .collect::<Result<_>>()?;
            bind.contexts.push(Context {
                id,
                interface,
                formats,
            });
        }
        Ok(bind)
    }
}

/// What the server says of each interface that was asked for, in the same order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Accepted(Syntax),
    /// For the reason that it says.
    Rejected(u16),
}

pub mod reason {
    pub const UNKNOWN_INTERFACE: u16 = 1;
    pub const UNKNOWN_FORMAT: u16 = 2;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Accepted {
    pub most_sent: u16,
    pub most_received: u16,
    pub group: u32,
    /// Where else the server can be found: its endpoint.
    pub address: Vec<u8>,
    pub verdicts: Vec<Verdict>,
}

impl Accepted {
    /// `kind` is `BIND_ACK` or `ALTER_ACK`.
    pub fn write(&self, kind: u8, call: u32) -> Vec<u8> {
        // It ends in a zero, which is counted, unless there is none.
        let (address, end): (&[u8], &[u8]) = match self.address.is_empty() {
            true => (&[], &[]),
            false => (&self.address, &[0]),
        };
        let mut writer = Writer::new(kind, flag::FIRST | flag::LAST, call)
            .pair(self.most_sent)
            .pair(self.most_received)
            .number(self.group)
            .pair((address.len() + end.len()) as u16)
            .put(address)
            .put(end);
        while writer.0.len() % 4 != 0 {
            writer.0.push(0);
        }
        writer = writer.put(&[self.verdicts.len() as u8, 0, 0, 0]);
        for verdict in &self.verdicts {
            writer = match verdict {
                Verdict::Accepted(format) => writer.number(0).put(&format.bytes()),
                Verdict::Rejected(reason) => writer.pair(2).pair(*reason).put(&[0; 20]),
            };
        }
        writer.end()
    }

    pub fn read(body: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        let (most_sent, most_received) = (reader.pair()?, reader.pair()?);
        let group = reader.number()?;
        let size = reader.pair()?;
        let address = reader.take(size.into())?;
        let address = address.strip_suffix(&[0]).unwrap_or(address).to_vec();
        reader.align(4)?;
        let count = reader.array::<4>()?[0];
        let verdicts = (0..count)
            .map(|_| {
                let (result, reason) = (reader.pair()?, reader.pair()?);
                let format = reader.syntax()?;
                Ok(match result {
                    0 => Verdict::Accepted(format),
                    _ => Verdict::Rejected(reason),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            most_sent,
            most_received,
            group,
            address,
            verdicts,
        })
    }
}

/// The connection is refused.
pub fn refuse(call: u32, reason: u16) -> Vec<u8> {
    // The versions that there are: only one.
    Writer::new(kind::BIND_NAK, flag::FIRST | flag::LAST, call)
        .pair(reason)
        .put(&[1, 5, 0])
        .end()
}

/// A piece of the arguments of a call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request<'a> {
    pub context: u16,
    pub operation: u16,
    pub object: Option<[u8; 16]>,
    pub data: &'a [u8],
}

impl<'a> Request<'a> {
    pub fn read(header: &Header, body: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        reader.number()?;
        Ok(Self {
            context: reader.pair()?,
            operation: reader.pair()?,
            object: match header.flags & flag::OBJECT {
                0 => None,
                _ => Some(reader.array()?),
            },
            data: reader.rest(),
        })
    }

    /// All the messages that it takes, none of them larger than `most`.
    pub fn write(&self, call: u32, most: u16, flags: u8) -> Vec<Vec<u8>> {
        let flags = flags | self.object.map_or(0, |_| flag::OBJECT);
        let own = HEADER + 8 + self.object.map_or(0, |object| object.len());
        split(self.data, most, own, |piece, left, place| {
            Writer::new(kind::REQUEST, place | flags, call)
                .number(left)
                .pair(self.context)
                .pair(self.operation)
                .put(self.object.as_ref().map_or(&[], |object| &object[..]))
                .put(piece)
                .end()
        })
    }
}

/// What a call leaves, which also comes in pieces.
pub struct Response<'a> {
    pub data: &'a [u8],
}

impl<'a> Response<'a> {
    pub fn read(body: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        reader.take(8)?;
        Ok(Self {
            data: reader.rest(),
        })
    }

    pub fn write(data: &[u8], context: u16, call: u32, most: u16) -> Vec<Vec<u8>> {
        split(data, most, HEADER + 8, |piece, left, place| {
            Writer::new(kind::RESPONSE, place, call)
                .number(left)
                .pair(context)
                .pair(0)
                .put(piece)
                .end()
        })
    }
}

/// The pieces are multiples of eight, so that what they have stays aligned.
fn split(
    data: &[u8],
    most: u16,
    own: usize,
    write: impl Fn(&[u8], u32, u8) -> Vec<u8>,
) -> Vec<Vec<u8>> {
    let room = (usize::from(most.max(SMALLEST)) - own) & !7;
    let count = data.len().div_ceil(room).max(1);
    (0..count)
        .map(|at| {
            let start = at * room;
            let piece = &data[start..data.len().min(start + room)];
            let first = if at == 0 { flag::FIRST } else { 0 };
            let last = if at + 1 == count { flag::LAST } else { 0 };
            write(piece, (data.len() - start) as u32, first | last)
        })
        .collect()
}

/// The call has failed. `ran` says whether the function got to be called.
pub fn write_fault(status: u32, context: u16, call: u32, ran: bool) -> Vec<u8> {
    let flags = if ran { 0 } else { flag::DID_NOT_EXECUTE };
    Writer::new(kind::FAULT, flag::FIRST | flag::LAST | flags, call)
        .number(0)
        .pair(context)
        .pair(0)
        .number(status)
        .number(0)
        .end()
}

pub fn read_fault(body: &[u8]) -> Result<u32> {
    let mut reader = Reader::new(body);
    reader.take(8)?;
    reader.number()
}

/// A message without a body.
pub fn simple(kind: u8, call: u32) -> Vec<u8> {
    Writer::new(kind, flag::FIRST | flag::LAST, call).end()
}

/// Why a connection was refused.
pub fn read_refusal(body: &[u8]) -> Result<u16> {
    Reader::new(body).pair()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn open(message: &[u8]) -> (Header, &[u8]) {
        let header = Header::read(message[..HEADER].try_into().unwrap()).unwrap();
        assert_eq!(usize::from(header.size), message.len());
        (header, &message[HEADER..])
    }

    const INTERFACE: Syntax = Syntax {
        id: [7; 16],
        major: 3,
        minor: 1,
    };

    #[test]
    fn starting() {
        let bind = Bind {
            most_sent: LARGEST,
            most_received: LARGEST,
            group: 9,
            contexts: vec![Context {
                id: 2,
                interface: INTERFACE,
                formats: vec![Syntax::NDR, INTERFACE],
            }],
        };
        let message = bind.write(kind::BIND, 1);
        let (header, body) = open(&message);
        assert_eq!((header.kind, header.call), (kind::BIND, 1));
        assert_eq!(Bind::read(body).unwrap(), bind);
        // Cut anywhere, it is refused instead of read as something else.
        for size in 0..body.len() {
            assert!(Bind::read(&body[..size]).is_err());
        }
    }

    #[test]
    fn accepting() {
        for address in [&b""[..], b"135", b"epmapper"] {
            let accepted = Accepted {
                most_sent: 4096,
                most_received: 2048,
                group: 5,
                address: address.to_vec(),
                verdicts: vec![
                    Verdict::Accepted(Syntax::NDR),
                    Verdict::Rejected(reason::UNKNOWN_FORMAT),
                ],
            };
            let message = accepted.write(kind::BIND_ACK, 1);
            assert_eq!(Accepted::read(open(&message).1).unwrap(), accepted);
        }
    }

    #[test]
    fn pieces() {
        let data: Vec<u8> = (0..20_000u32).map(|at| at as u8).collect();
        for object in [None, Some([3; 16])] {
            let request = Request {
                context: 1,
                operation: 4,
                object,
                data: &data,
            };
            let all = request.write(8, 2000, 0);
            let mut whole: Vec<u8> = Vec::new();
            for (at, message) in all.iter().enumerate() {
                assert!(message.len() <= 2000);
                let (header, body) = open(message);
                assert_eq!(header.is_first(), at == 0);
                assert_eq!(header.is_last(), at + 1 == all.len());
                let piece = Request::read(&header, body).unwrap();
                assert_eq!((piece.operation, piece.object), (4, object));
                assert!(whole.len() % 8 == 0);
                whole.extend(piece.data);
            }
            assert_eq!(whole, data);
        }
        // Without arguments there is a message all the same.
        assert_eq!(Response::write(&[], 0, 1, LARGEST).len(), 1);
    }

    #[test]
    fn faults() {
        let message = write_fault(5, 0, 3, false);
        let (header, body) = open(&message);
        assert_eq!(header.flags & flag::DID_NOT_EXECUTE, flag::DID_NOT_EXECUTE);
        assert_eq!(read_fault(body), Ok(5));
    }

    #[test]
    fn others() {
        let mut message = simple(kind::SHUTDOWN, 0);
        message[4] = 0;
        assert!(Header::read(message[..HEADER].try_into().unwrap()).is_err());
    }
}
