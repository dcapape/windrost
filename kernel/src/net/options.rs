//! What a program changes in its sockets: how far what it sends goes, and what it wants to know
//! about what it receives.

use super::packet::{TIME_TO_LIVE, Way};
use super::{Class, Kind, Message, ORPHAN, Result, STACK, Socket, Stack};
use alloc::vec::Vec;
use comun::nt::{Arrival, Status, network};
use core::net::IpAddr;

#[derive(Clone, Copy)]
pub struct Options {
    pub hops: u8,
    group_hops: u8,
    group_returns: bool,
    whole: bool,
    /// In those of whole packets.
    pub own_header: bool,
    pub watch: bool,
    pub nobody_fails: bool,
    pub far_fails: bool,
    tells_place: bool,
    tells_hops: bool,
}

impl Options {
    /// As they start in Windows. Group traffic does not leave the network.
    pub const NORMAL: Self = Self {
        hops: TIME_TO_LIVE,
        group_hops: 1,
        group_returns: true,
        whole: false,
        own_header: false,
        watch: false,
        nobody_fails: true,
        far_fails: true,
        tells_place: false,
        tells_hops: false,
    };

    pub fn way(&self, to: IpAddr) -> Way {
        Way {
            hops: match to.is_multicast() {
                true => self.group_hops,
                false => self.hops,
            },
            whole: self.whole,
            returns: self.group_returns,
        }
    }

    /// What has been asked to be known about a message, in several `WSACMSGHDR`.
    pub(super) fn control(&self, message: &Message) -> Vec<u8> {
        /// The levels of the two versions, and what is said.
        const SHORT: u32 = 0;
        const LONG: u32 = 41;
        const PLACE: u32 = 19;
        // The IPv4 one is that of the option that sets them.
        const HOPS: [u32; 2] = [4, 21];
        const HEADER: usize = 16;
        let mut all = Vec::new();
        let level = if message.to.is_ipv4() { SHORT } else { LONG };
        let mut add = |kind: u32, data: &[u8]| {
            all.extend((HEADER + data.len()).to_le_bytes());
            all.extend(level.to_le_bytes());
            all.extend(kind.to_le_bytes());
            all.extend_from_slice(data);
            all.resize(all.len().next_multiple_of(8), 0);
        };
        if self.tells_place {
            let card = match message.to.is_loopback() {
                true => 1,
                false => network::CARD,
            };
            let place = match message.to {
                IpAddr::V4(to) => to.octets().to_vec(),
                IpAddr::V6(to) => to.octets().to_vec(),
            };
            add(PLACE, &[&place[..], &card.to_le_bytes()].concat());
        }
        if self.tells_hops {
            let kind = HOPS[(level == LONG) as usize];
            add(kind, &(message.hops as u32).to_le_bytes());
        }
        debug_assert!(all.len() <= Arrival::MOST);
        all
    }
}

impl Stack {
    /// Records whether someone wants to see what goes out.
    pub(super) fn mind_watchers(&mut self) {
        let mut sockets = self.sockets.values();
        self.link.is_watched = sockets.any(|entry| entry.options.watch);
        if !self.link.is_watched {
            self.link.seen.clear();
        }
    }
}

impl Socket {
    pub fn set_option(&self, option: u32, value: u64) -> Result {
        let mut stack = STACK.lock();
        let stack = stack.as_mut().ok_or(Status::NETWORK_UNREACHABLE)?;
        if option == network::REUSE {
            return stack.reuse(self.id);
        }
        let entry = stack.entry(self.id).0;
        let is_raw = matches!(
            &entry.kind,
            Kind::Udp {
                class: Class::Raw(_),
                ..
            }
        );
        let (is_on, options) = (value != 0, &mut entry.options);
        let hops = u8::try_from(value).map_err(|_| Status::INVALID_PARAMETER);
        match option {
            network::HOPS => {
                options.hops = hops?;
                let hops = options.hops;
                if let Some(tcp) = entry.tcp() {
                    tcp.hops = hops;
                }
            }
            network::GROUP_HOPS => options.group_hops = hops?,
            network::GROUP_RETURNS => options.group_returns = is_on,
            network::WHOLE => options.whole = is_on,
            network::OWN_HEADER if is_raw => options.own_header = is_on,
            network::WATCH if is_raw => options.watch = is_on,
            network::NOBODY_FAILS => options.nobody_fails = is_on,
            network::FAR_FAILS => options.far_fails = is_on,
            network::TELLS_PLACE => options.tells_place = is_on,
            network::TELLS_HOPS => options.tells_hops = is_on,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        stack.mind_watchers();
        Ok(())
    }
}

impl Stack {
    /// Says goodbye to the connection and leaves the socket as if newly opened, with the port it
    /// had been given.
    fn reuse(&mut self, id: u64) -> Result {
        let (entry, link) = self.entry(id);
        let Kind::Tcp(tcp) = &mut entry.kind else {
            return Err(Status::CONNECTION_INVALID);
        };
        tcp.abandon(link);
        let is_over = tcp.is_over();
        let kind = core::mem::replace(&mut entry.kind, Kind::Idle);
        let (port, address) = (entry.port, entry.address);
        let (family, owner, nowhere) = (entry.family, entry.owner, entry.nowhere().ip());
        if entry.is_accepted {
            entry.is_accepted = false;
            entry.port = 0;
            entry.address = nowhere;
        }
        if !is_over {
            // The connection finishes saying goodbye on its own.
            let new = self.add(kind, family, owner);
            let mut old = self.sockets.remove(&new).expect("se acaba de poner");
            (old.port, old.address, old.is_accepted) = (port, address, true);
            self.sockets.insert(new | ORPHAN, old);
        }
        self.settle(true);
        Ok(())
    }
}
