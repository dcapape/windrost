//! The orders that a radio understands and what it tells: the host controller interface.

use alloc::vec::Vec;

/// What a packet carries, by the number that goes before it on a serial port (H4).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Command = 1,
    Data = 2,
    Voice = 3,
    Event = 4,
}

impl Kind {
    pub fn parse(number: u8) -> Option<Self> {
        [Self::Command, Self::Data, Self::Voice, Self::Event]
            .into_iter()
            .find(|&kind| kind as u8 == number)
    }

    /// Bytes of its header, and how much follows them.
    pub fn size(self, header: &[u8]) -> Option<usize> {
        Some(match self {
            Self::Command | Self::Voice => 3 + *header.get(2)? as usize,
            Self::Event => 2 + *header.get(1)? as usize,
            Self::Data => 4 + u16::from_le_bytes([*header.get(2)?, *header.get(3)?]) as usize,
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Packet {
    pub kind: Kind,
    pub data: Vec<u8>,
}

/// Puts together the packets that arrive in pieces, one behind another, through a serial port.
#[derive(Default)]
pub struct Assembler(Vec<u8>);

impl Assembler {
    pub fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    pub fn take(&mut self) -> Option<Packet> {
        // What does not start as it should is noise.
        let start = self.0.iter().position(|&byte| Kind::parse(byte).is_some());
        self.0.drain(..start.unwrap_or(self.0.len()));
        let kind = Kind::parse(*self.0.first()?)?;
        let size = kind.size(&self.0[1..])?;
        if self.0.len() < 1 + size {
            return None;
        }
        let data = self.0.drain(..1 + size).skip(1).collect();
        Some(Packet { kind, data })
    }
}

/// The same for the USB ones, where each kind goes through its own place.
pub struct Joiner(Kind, Vec<u8>);

impl Joiner {
    pub fn new(kind: Kind) -> Self {
        Self(kind, Vec::new())
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.1.extend_from_slice(bytes);
    }

    pub fn take(&mut self) -> Option<Packet> {
        let size = self.0.size(&self.1)?;
        (self.1.len() >= size).then(|| Packet {
            kind: self.0,
            data: self.1.drain(..size).collect(),
        })
    }
}

pub fn command(code: u16, parameters: &[u8]) -> Packet {
    let mut data = Vec::with_capacity(3 + parameters.len());
    data.extend(code.to_le_bytes());
    data.push(parameters.len() as u8);
    data.extend(parameters);
    Packet {
        kind: Kind::Command,
        data,
    }
}

pub fn event(code: u8, parameters: &[u8]) -> Packet {
    let mut data = Vec::with_capacity(2 + parameters.len());
    data.extend([code, parameters.len() as u8]);
    data.extend(parameters);
    Packet {
        kind: Kind::Event,
        data,
    }
}

/// How a piece of a message starts.
pub const PIECE_FIRST: u16 = 0b00;
pub const PIECE_NEXT: u16 = 0b01;
pub const PIECE_FIRST_RECEIVED: u16 = 0b10;

pub fn data(handle: u16, piece: u16, bytes: &[u8]) -> Packet {
    let mut data = Vec::with_capacity(4 + bytes.len());
    data.extend((handle | piece << 12).to_le_bytes());
    data.extend((bytes.len() as u16).to_le_bytes());
    data.extend(bytes);
    Packet {
        kind: Kind::Data,
        data,
    }
}

/// The orders, with the group in the six highest bits.
pub mod order {
    pub const INQUIRY: u16 = 0x0401;
    pub const INQUIRY_CANCEL: u16 = 0x0402;
    pub const CREATE_CONNECTION: u16 = 0x0405;
    pub const DISCONNECT: u16 = 0x0406;
    pub const CREATE_CONNECTION_CANCEL: u16 = 0x0408;
    pub const ACCEPT_CONNECTION: u16 = 0x0409;
    pub const REJECT_CONNECTION: u16 = 0x040A;
    pub const LINK_KEY_REPLY: u16 = 0x040B;
    pub const LINK_KEY_REFUSE: u16 = 0x040C;
    pub const PIN_REPLY: u16 = 0x040D;
    pub const PIN_REFUSE: u16 = 0x040E;
    pub const AUTHENTICATE: u16 = 0x0411;
    pub const ENCRYPT: u16 = 0x0413;
    pub const REMOTE_NAME: u16 = 0x0419;
    pub const REMOTE_NAME_CANCEL: u16 = 0x041A;
    pub const ABILITIES_REPLY: u16 = 0x042B;
    pub const CONFIRMATION_REPLY: u16 = 0x042C;
    pub const CONFIRMATION_REFUSE: u16 = 0x042D;
    pub const PASSKEY_REPLY: u16 = 0x042E;
    pub const PASSKEY_REFUSE: u16 = 0x042F;
    pub const ABILITIES_REFUSE: u16 = 0x0434;
    pub const DEFAULT_POLICY: u16 = 0x080F;
    pub const EVENT_MASK: u16 = 0x0C01;
    pub const RESET: u16 = 0x0C03;
    pub const WRITE_NAME: u16 = 0x0C13;
    pub const PAGE_TIMEOUT: u16 = 0x0C18;
    pub const SCAN_ENABLE: u16 = 0x0C1A;
    pub const WRITE_CLASS: u16 = 0x0C24;
    pub const INQUIRY_MODE: u16 = 0x0C45;
    pub const WRITE_EXTENDED: u16 = 0x0C52;
    pub const SIMPLE_PAIRING: u16 = 0x0C56;
    pub const LOW_SUPPORTED: u16 = 0x0C6D;
    pub const READ_VERSION: u16 = 0x1001;
    pub const READ_COMMANDS: u16 = 0x1002;
    pub const READ_FEATURES: u16 = 0x1003;
    pub const READ_BUFFERS: u16 = 0x1005;
    pub const READ_ADDRESS: u16 = 0x1009;
    pub const READ_KEY_SIZE: u16 = 0x1408;
    pub const LOW_EVENT_MASK: u16 = 0x2001;
    pub const LOW_READ_BUFFERS: u16 = 0x2002;
    pub const LOW_SCAN_PARAMETERS: u16 = 0x200B;
    pub const LOW_SCAN_ENABLE: u16 = 0x200C;
    pub const LOW_CREATE_CONNECTION: u16 = 0x200D;
    pub const LOW_CREATE_CANCEL: u16 = 0x200E;
    pub const LOW_UPDATE_CONNECTION: u16 = 0x2013;
    pub const LOW_ENCRYPT: u16 = 0x2019;
    pub const LOW_KEY_REFUSE: u16 = 0x201B;
    pub const LOW_PUBLIC_KEY: u16 = 0x2025;
    pub const LOW_SHARED_KEY: u16 = 0x2026;
}

/// What the radio tells.
pub mod happening {
    pub const INQUIRY_COMPLETE: u8 = 0x01;
    pub const INQUIRY_RESULT: u8 = 0x02;
    pub const CONNECTION_COMPLETE: u8 = 0x03;
    pub const CONNECTION_REQUEST: u8 = 0x04;
    pub const DISCONNECTED: u8 = 0x05;
    pub const AUTHENTICATED: u8 = 0x06;
    pub const REMOTE_NAME: u8 = 0x07;
    pub const ENCRYPTION_CHANGE: u8 = 0x08;
    pub const COMMAND_COMPLETE: u8 = 0x0E;
    pub const COMMAND_STATUS: u8 = 0x0F;
    pub const HARDWARE_ERROR: u8 = 0x10;
    pub const PACKETS_DONE: u8 = 0x13;
    pub const PIN_REQUEST: u8 = 0x16;
    pub const LINK_KEY_REQUEST: u8 = 0x17;
    pub const LINK_KEY: u8 = 0x18;
    pub const INQUIRY_RESULT_STRENGTH: u8 = 0x22;
    pub const INQUIRY_RESULT_EXTENDED: u8 = 0x2F;
    pub const KEY_REFRESHED: u8 = 0x30;
    pub const ABILITIES_REQUEST: u8 = 0x31;
    pub const ABILITIES_RESPONSE: u8 = 0x32;
    pub const CONFIRMATION_REQUEST: u8 = 0x33;
    pub const PASSKEY_REQUEST: u8 = 0x34;
    pub const PAIRING_COMPLETE: u8 = 0x36;
    pub const PASSKEY_SHOWN: u8 = 0x3B;
    pub const LOW: u8 = 0x3E;

    // Those of low energy, which go inside the last one.
    pub const LOW_CONNECTED: u8 = 0x01;
    pub const LOW_REPORT: u8 = 0x02;
    pub const LOW_KEY_REQUEST: u8 = 0x05;
    pub const LOW_PUBLIC_KEY: u8 = 0x08;
    pub const LOW_SHARED_KEY: u8 = 0x09;
}

/// Why something has failed. The last ones are not of the radio, but of this library.
pub mod failure {
    pub const NONE: u8 = 0x00;
    pub const UNKNOWN_CONNECTION: u8 = 0x02;
    pub const PAGE_TIMEOUT: u8 = 0x04;
    pub const AUTHENTICATION: u8 = 0x05;
    pub const KEY_MISSING: u8 = 0x06;
    pub const CONNECTION_TIMEOUT: u8 = 0x08;
    pub const LIMITED_RESOURCES: u8 = 0x0D;
    pub const REJECTED_ADDRESS: u8 = 0x0F;
    pub const ENDED_BY_USER: u8 = 0x13;
    pub const ENDED_HERE: u8 = 0x16;
    pub const PAIRING_NOT_ALLOWED: u8 = 0x18;
    pub const UNSPECIFIED: u8 = 0x1F;
    /// It is paired, but there is nothing in it that this can use.
    pub const NOTHING_TO_USE: u8 = 0xF0;
    /// What it has did not work.
    pub const PROFILE: u8 = 0xF1;
    pub const CANCELLED: u8 = 0xF2;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_through_a_serial_port() {
        let sent = [event(0x0E, &[1, 3, 0x0C, 0]), data(0x2A, 2, &[1, 2, 3])];
        let mut bytes = Vec::from([0xFF]);
        for packet in &sent {
            bytes.push(packet.kind as u8);
            bytes.extend(&packet.data);
        }
        let mut assembler = Assembler::default();
        let mut received = Vec::new();
        for byte in bytes {
            assembler.push(&[byte]);
            received.extend(assembler.take());
        }
        assert_eq!(received, sent);
    }
}
