//! Los sockets que ven los paquetes enteros (`SOCK_RAW`). En IPv4 los reciben con su cabecera,
//! y en IPv6 sin ella, como en Windows.

use super::packet::{ICMP6, Packet};
use super::{Class, Entry, Kind, Message, Result, Stack, discovery};
use comun::nt::Status;
use core::net::{IpAddr, SocketAddr};

/// Lo que ve de un paquete.
fn message(packet: &Packet) -> Message {
    let data = match packet.to.is_ipv4() {
        true => packet.whole,
        false => packet.data,
    };
    Message {
        from: SocketAddr::new(packet.from, 0),
        to: packet.to,
        hops: packet.hops,
        data: Ok(data.to_vec()),
    }
}

/// ¿Le interesa ese protocolo?
fn wants(entry: &Entry, packet: &Packet) -> bool {
    let Kind::Udp { class, peer, .. } = &entry.kind else {
        return false;
    };
    let Class::Raw(protocol) = *class else {
        return false;
    };
    let is_peer = peer.is_none_or(|peer| peer.ip() == packet.from || entry.options.watch);
    (protocol == 0 || protocol == packet.protocol) && is_peer && entry.admits(packet.to)
}

impl Stack {
    /// Da un paquete que ha llegado a quien quiera verlo.
    pub fn deliver_raw(&mut self, packet: &Packet) {
        let is_for_all = !self.link.is_here(packet.to) && self.link.accepts(packet.to);
        for entry in self.sockets.values_mut() {
            let reaches = entry.attends(packet.to) || is_for_all || entry.options.watch;
            if reaches && wants(entry, packet) {
                entry.push(message(packet));
            }
        }
    }

    /// Enseña lo que ha salido a quien vigila la tarjeta. Dice si había algo.
    pub fn show_sent(&mut self) -> bool {
        let seen = core::mem::take(&mut self.link.seen);
        let packets = seen.iter().filter_map(|data| Packet::parse(data));
        let mut any = false;
        for packet in packets {
            for entry in self.sockets.values_mut() {
                if entry.options.watch && wants(entry, &packet) {
                    entry.push(message(&packet));
                    any = true;
                }
            }
        }
        any
    }

    /// Envía un paquete de un protocolo, o uno que ya trae su cabecera.
    pub fn send_raw(&mut self, id: u64, protocol: u8, to: IpAddr, data: &[u8]) -> Result {
        let entry = self.entry(id).0;
        let (way, own) = (entry.way(to), entry.address);
        if entry.options.own_header {
            let IpAddr::V4(to) = to else {
                return Err(Status::INVALID_PARAMETER);
            };
            return self.link.send_own(to, data.to_vec(), way);
        }
        let from = match own.is_unspecified() {
            true => self.link.source_for(to),
            false => own,
        };
        // La suma del ICMP de IPv6 cuenta también las direcciones: la pone el sistema.
        if protocol == ICMP6 && to.is_ipv6() && data.len() >= 4 {
            let (kind, code) = (data[0], data[1]);
            let message = discovery::message(from, to, kind, code, &[&data[4..]]);
            self.link.send(from, to, protocol, way, &[&message]);
        } else {
            self.link.send(from, to, protocol, way, &[data]);
        }
        Ok(())
    }
}
