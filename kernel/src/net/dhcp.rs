//! Cliente DHCP (RFC 2131): pide la dirección, la puerta de enlace y el DNS.

use super::packet::{Config, Link, Way, address_at, u32_at};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use core::net::{Ipv4Addr, SocketAddr};

const SERVER_PORT: u16 = 67;
pub const CLIENT_PORT: u16 = 68;

const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACCEPTED: u8 = 5;
const REJECTED: u8 = 6;

/// Las opciones van detrás de este número, a esta distancia del principio.
const MAGIC: [u8; 4] = [99, 130, 83, 99];
const OPTIONS: usize = 240;

const RETRY: u64 = 2 * TICKS_PER_SECOND;

#[derive(Clone, Copy)]
enum State {
    Searching,
    /// Con la dirección que se ha elegido y el servidor que la ofrece.
    Requesting(Ipv4Addr, Ipv4Addr),
    /// Hasta el tic en el que deja de valer.
    Bound(u64),
}

pub struct Dhcp {
    state: State,
    transaction: u32,
    /// Cuándo hay que volver a enviar algo.
    next: u64,
    attempts: u32,
}

impl Dhcp {
    pub fn new(transaction: u32) -> Self {
        Self {
            state: State::Searching,
            transaction,
            next: 0,
            attempts: 0,
        }
    }

    pub fn tick(&mut self, link: &mut Link) {
        let now = ticks();
        if now < self.next {
            return;
        }
        self.next = now + RETRY;
        match self.state {
            State::Searching => self.send(link, DISCOVER, &[]),
            State::Requesting(address, server) => {
                self.attempts += 1;
                if self.attempts > 3 {
                    self.state = State::Searching;
                    return self.send(link, DISCOVER, &[]);
                }
                let options = [&[50, 4][..], &address.octets(), &[54, 4], &server.octets()];
                self.send(link, REQUEST, &options.concat());
            }
            State::Bound(until) if now >= until => {
                link.configure(Config::NONE);
                self.state = State::Searching;
                self.send(link, DISCOVER, &[]);
            }
            // Mediado el plazo se pide que lo alarguen, con la dirección en uso.
            State::Bound(_) => self.send(link, REQUEST, &[]),
        }
    }

    fn send(&mut self, link: &mut Link, kind: u8, extra: &[u8]) {
        let mut message = Vec::with_capacity(300);
        message.extend([1, 1, 6, 0]); // petición por Ethernet
        message.extend(self.transaction.to_be_bytes());
        // Hasta tener dirección, la respuesta solo puede llegar por difusión.
        let ready = link.config.is_ready();
        message.extend([0, 0, if ready { 0 } else { 0x80 }, 0]);
        message.extend(link.config.address.octets());
        message.resize(28, 0);
        message.extend(link.mac());
        message.resize(OPTIONS - MAGIC.len(), 0);
        message.extend(MAGIC);
        message.extend([53, 1, kind]);
        message.extend_from_slice(extra);
        // Lo que se pide: máscara, puerta de enlace, DNS y duración.
        message.extend([55, 4, 1, 3, 6, 51, 255]);
        message.resize(message.len().max(300), 0);
        let server = SocketAddr::new(Ipv4Addr::BROADCAST.into(), SERVER_PORT);
        link.send_udp(CLIENT_PORT, server, Way::NORMAL, &message);
    }

    pub fn receive(&mut self, link: &mut Link, data: &[u8]) {
        let ours = data.len() > OPTIONS
            && data[0] == 2
            && u32_at(data, 4) == self.transaction
            && data[28..34] == link.mac()
            && data[OPTIONS - 4..OPTIONS] == MAGIC;
        if !ours {
            return;
        }
        let address = address_at(data, 16);
        let option = |wanted| find_option(&data[OPTIONS..], wanted);
        let option_address = |wanted| {
            let value = option(wanted).filter(|value| value.len() >= 4);
            value.map_or(Ipv4Addr::UNSPECIFIED, |value| address_at(value, 0))
        };
        match (self.state, option(53)) {
            (State::Searching, Some(&[OFFER])) => {
                self.state = State::Requesting(address, option_address(54));
                self.attempts = 0;
                self.next = 0;
                self.tick(link);
            }
            (State::Requesting(..) | State::Bound(_), Some(&[ACCEPTED])) => {
                const DAY: u64 = 24 * 60 * 60;
                let seconds = option(51).filter(|value| value.len() == 4);
                let seconds = seconds.map_or(DAY, |value| u32_at(value, 0) as u64);
                let lease = seconds.max(60) * TICKS_PER_SECOND;
                self.state = State::Bound(ticks() + lease);
                self.next = ticks() + lease / 2;
                link.configure(Config {
                    address,
                    mask: option_address(1),
                    gateway: option_address(3),
                    dns: option_address(6),
                });
            }
            (State::Requesting(..) | State::Bound(_), Some(&[REJECTED])) => {
                link.configure(Config::NONE);
                self.state = State::Searching;
                self.next = 0;
            }
            _ => {}
        }
    }
}

fn find_option(mut options: &[u8], wanted: u8) -> Option<&[u8]> {
    loop {
        match *options {
            [] | [255, ..] => return None,
            [0, ref rest @ ..] => options = rest,
            [kind, length, ref rest @ ..] => {
                let value = rest.get(..length as usize)?;
                if kind == wanted {
                    return Some(value);
                }
                options = &rest[length as usize..];
            }
            _ => return None,
        }
    }
}
