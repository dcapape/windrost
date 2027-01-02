//! An address as the computers tell it to each other: a list of floors, from the interface down to
//! the network (appendix I of C706).

use crate::{Result, Syntax, error};
use alloc::string::String;
use alloc::vec::Vec;

/// The ways of reaching a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protocol {
    /// `ncalrpc`: another program of this computer.
    Local,
    /// `ncacn_np`
    Pipe,
    /// `ncacn_ip_tcp`
    Tcp,
}

impl Protocol {
    pub const ALL: [Self; 3] = [Self::Local, Self::Pipe, Self::Tcp];

    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "ncalrpc",
            Self::Pipe => "ncacn_np",
            Self::Tcp => "ncacn_ip_tcp",
        }
    }

    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|one| one.name() == name)
    }
}

mod floor {
    pub const IDENTIFIER: u8 = 0x0D;
    pub const CONNECTED: u8 = 0x0B;
    pub const LOCAL: u8 = 0x0C;
    pub const TCP: u8 = 0x07;
    pub const IP: u8 = 0x09;
    pub const PIPE: u8 = 0x0F;
    pub const LOCAL_ENDPOINT: u8 = 0x10;
    pub const COMPUTER: u8 = 0x11;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tower {
    pub interface: Syntax,
    pub format: Syntax,
    pub protocol: Protocol,
    /// Empty if it is not known, which is what is usually asked.
    pub endpoint: String,
    pub address: [u8; 4],
}

fn put(target: &mut Vec<u8>, left: &[&[u8]], right: &[u8]) {
    let size: usize = left.iter().map(|part| part.len()).sum();
    target.extend((size as u16).to_le_bytes());
    left.iter().for_each(|part| target.extend(*part));
    target.extend((right.len() as u16).to_le_bytes());
    target.extend(right);
}

fn text(text: &str) -> Vec<u8> {
    text.bytes().chain([0]).collect()
}

fn read_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&byte| byte == 0);
    String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]).into_owned()
}

impl Tower {
    pub fn write(&self) -> Vec<u8> {
        let mut all = Vec::new();
        let count: u16 = match self.protocol {
            Protocol::Local => 4,
            _ => 5,
        };
        all.extend(count.to_le_bytes());
        for syntax in [&self.interface, &self.format] {
            let bytes = syntax.bytes();
            put(
                &mut all,
                &[&[floor::IDENTIFIER], &bytes[..18]],
                &bytes[18..],
            );
        }
        let endpoint = text(&self.endpoint);
        match self.protocol {
            Protocol::Local => {
                put(&mut all, &[&[floor::LOCAL]], &[0, 0]);
                put(&mut all, &[&[floor::LOCAL_ENDPOINT]], &endpoint);
            }
            Protocol::Pipe => {
                put(&mut all, &[&[floor::CONNECTED]], &[0, 0]);
                put(&mut all, &[&[floor::PIPE]], &endpoint);
                put(&mut all, &[&[floor::COMPUTER]], &[0]);
            }
            Protocol::Tcp => {
                // These two have the largest part first.
                let port: u16 = self.endpoint.parse().unwrap_or(0);
                put(&mut all, &[&[floor::CONNECTED]], &[0, 0]);
                put(&mut all, &[&[floor::TCP]], &port.to_be_bytes());
                put(&mut all, &[&[floor::IP]], &self.address);
            }
        }
        all
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut rest = bytes;
        let mut take = |size: usize| -> Result<&[u8]> {
            let (found, left) = rest.split_at_checked(size).ok_or(error::PROTOCOL)?;
            rest = left;
            Ok(found)
        };
        let pair = |bytes: &[u8]| u16::from_le_bytes([bytes[0], bytes[1]]);
        let count = pair(take(2)?);
        let mut floors = Vec::new();
        for _ in 0..count.min(8) {
            let size = pair(take(2)?);
            let left = take(size.into())?;
            let size = pair(take(2)?);
            floors.push((left, take(size.into())?));
        }
        let syntax = |at: usize| -> Result<Syntax> {
            let (left, right) = floors.get(at).ok_or(error::PROTOCOL)?;
            let [floor::IDENTIFIER, name @ ..] = left else {
                return Err(error::PROTOCOL);
            };
            let mut all = [0; 20];
            let (first, last) = all.split_at_mut(18);
            first.copy_from_slice(name.get(..18).ok_or(error::PROTOCOL)?);
            last.copy_from_slice(right.get(..2).ok_or(error::PROTOCOL)?);
            Ok(Syntax::read(&all))
        };
        let find = |kind: u8| {
            floors
                .iter()
                .skip(2)
                .find(|one| one.0.first() == Some(&kind))
        };
        let (protocol, endpoint) = if let Some((_, name)) = find(floor::LOCAL_ENDPOINT) {
            (Protocol::Local, read_text(name))
        } else if let Some((_, name)) = find(floor::PIPE) {
            (Protocol::Pipe, read_text(name))
        } else if let Some((_, [high, low])) = find(floor::TCP) {
            let port = u16::from_be_bytes([*high, *low]);
            let text = if port == 0 {
                String::new()
            } else {
                alloc::format!("{port}")
            };
            (Protocol::Tcp, text)
        } else {
            return Err(error::PROTOCOL);
        };
        let address = find(floor::IP).and_then(|(_, right)| (*right).try_into().ok());
        Ok(Self {
            interface: syntax(0)?,
            format: syntax(1)?,
            protocol,
            endpoint,
            address: address.unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for (protocol, endpoint) in [
            (Protocol::Local, "LRPC-1234"),
            (Protocol::Pipe, r"\PIPE\epmapper"),
            (Protocol::Tcp, "49152"),
            (Protocol::Tcp, ""),
        ] {
            let tower = Tower {
                interface: Syntax {
                    id: [4; 16],
                    major: 1,
                    minor: 2,
                },
                format: Syntax::NDR,
                protocol,
                endpoint: endpoint.into(),
                address: match protocol {
                    Protocol::Tcp => [10, 0, 2, 15],
                    _ => [0; 4],
                },
            };
            let bytes = tower.write();
            assert_eq!(Tower::read(&bytes).unwrap(), tower);
            for size in 0..bytes.len() {
                _ = Tower::read(&bytes[..size]);
            }
        }
    }
}
