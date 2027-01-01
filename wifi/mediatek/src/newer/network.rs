//! Finding networks, coming into them and leaving them.

use super::Family;
use super::records::{self, ANY_HALF, Whole};
use crate::Result;
use crate::air::NETWORK;
use crate::chip::Chip;
use crate::link::Link;
use crate::message::Order;
use crate::records::{Part, Peer, power};
use alloc::vec::Vec;
use wifi::Band;
use wifi::element;
use wifi::station::{Network, rates};
use wifi_card::Joined;
use wifi_card::air::channels;
use wifi_card::network::Body;

/// The parts of a search.
mod search {
    pub const START: u16 = 1;
    pub const STOP: u16 = 2;
    pub const NAMES: u16 = 10;
    pub const WHOSE: u16 = 11;
    pub const CHANNELS: u16 = 12;
    pub const ELEMENTS: u16 = 13;
    pub const OTHERS: u16 = 14;
}

impl<L: Link> Chip<L> {
    /// The number of a search, which also says in which half of the radio whoever asks for it is.
    fn number_of(&self, turn: u8) -> u8 {
        turn | self.known.half.unwrap_or(0) << 7
    }

    /// Tells it of the card, still without a network, with the half of its radio for that band. If it had already been told of
    /// another one, that one is undone first.
    pub fn use_half(&mut self, band: Band) -> Result<(), L::Error> {
        let half = self.family.half(band);
        if let Some(before) = core::mem::replace(&mut self.known.half, half) {
            // It may say that there was none.
            let refusals = self.refusals;
            self.ask(Order::NETWORK, &records::no_place(before))?;
            self.refusals = refusals;
            self.ask(Order::CARD, &records::card(self.mac, before, false))?;
        }
        let half = half.unwrap_or(ANY_HALF);
        self.ask(Order::CARD, &records::card(self.mac, half, true))?;
        self.ask(Order::NETWORK, &records::no_network(half))?;
        Ok(())
    }

    /// Searches networks, or only the one with that name.
    pub fn search_newer(&mut self, turn: u8, name: &[u8]) -> Result<(), L::Error> {
        const LONGEST: usize = 32;
        const NAMES: usize = 10;
        const CHANNELS: usize = 64;
        const ASKS: u8 = 1;
        const TIMES: u8 = 2;
        /// It goes back now and then to the network where it is.
        const IN_PARTS: u8 = 1 << 5;
        const THESE: u8 = 4;
        // It cannot be in two places.
        self.stop_staying()?;
        let name = if name.len() <= LONGEST { name } else { &[] };
        let has_name = !name.is_empty();
        // It already knows how long it has to be in each one.
        let start = Body::new(&[ASKS, TIMES, IN_PARTS, 0]).zeros(2 * 4 + 4);
        let which = if has_name { 1 << 2 } else { 1 << 0 };
        let names = Body::new(&[which, has_name.into(), 0, 0]);
        let names = names.word(name.len() as u32).bytes(name);
        let names = names.zeros(LONGEST - name.len() + (NAMES - 1) * (4 + LONGEST));
        let whose = Body::new(&wifi::EVERYONE).zeros(6);
        let all: Vec<[u8; 2]> = channels(self.has_five)
            .take(CHANNELS)
            .map(|one| [one.band as u8 + 1, one.number])
            .collect();
        let place = Body::new(&[THESE, all.len() as u8, 0, 0]).bytes(all.as_flattened());
        let place = place.zeros((CHANNELS - all.len()) * 2);
        let mut body = Body::new(&[self.number_of(turn), 0, 0, 0]);
        let parts = [
            start.part(search::START),
            names.part(search::NAMES),
            whose.part(search::WHOSE),
            place.part(search::CHANNELS),
            Body::default().zeros(8).part(search::OTHERS),
        ];
        body = body.bytes(&parts.concat());
        // What is said when it asks, which goes at the end because it may have any size.
        for (band, abilities) in self.abilities() {
            let mut pieces = Vec::new();
            element::write_rates(&mut pieces, rates(band));
            pieces.extend(abilities);
            let own = Body::default().half(pieces.len() as u16);
            let own = own.bytes(&[band as u8 + 1, 0]).bytes(&pieces);
            // This one wants whole words.
            let left = match self.family {
                Family::Last => pieces.len().wrapping_neg() % 4,
                _ => 0,
            };
            body = body.bytes(&own.zeros(left).part(search::ELEMENTS));
        }
        self.ask(Order::NEWER_SCAN, &body.0)?;
        Ok(())
    }

    pub fn stop_search_newer(&mut self, turn: u8) -> Result<(), L::Error> {
        let stop = Body::default().zeros(4).part(search::STOP);
        let body = Body::new(&[self.number_of(turn), 0, 0, 0]).bytes(&stop);
        self.ask(Order::NEWER_SCAN, &body.0)?;
        Ok(())
    }

    /// Tells it of the network, and where it is.
    fn tell_network(&mut self, network: &Network) -> Result<(), L::Error> {
        let whole = Whole {
            network,
            mac: self.mac,
            antennas: self.antennas,
            has_priorities: self.known.has_priorities,
            is_protected: self.known.is_protected,
            half: self.known.half.unwrap_or(ANY_HALF),
            place: self.place,
        };
        self.ask(Order::NETWORK, &whole.record())?;
        Ok(())
    }

    /// Before the first words with the network, and with it already told where it is.
    pub fn join_newer(&mut self, peer: &Peer) -> Result<(), L::Error> {
        if self.known.half.is_some() {
            self.use_half(peer.network.channel.band)?;
        }
        self.clear_counts(NETWORK.into())?;
        // It has to know the network before who is in it.
        self.tell_network(peer.network)?;
        self.ask(Order::STATION, &records::peer(peer))?;
        self.stay()
    }

    /// The network has let it in.
    pub fn enter_newer(&mut self, peer: &Peer, said: &[u8], saves: bool) -> Result<(), L::Error> {
        self.known.has_priorities = peer.has_priorities;
        self.tell_network(peer.network)?;
        self.clear_counts(NETWORK.into())?;
        self.ask(Order::STATION, &records::peer(peer))?;
        self.ask(Order::STATION, &records::everyone())?;
        let priorities = records::priorities(said, peer.has_priorities);
        self.ask(Order::NEWER_PRIORITIES, &priorities)?;
        if saves {
            self.stop_staying()?;
        }
        // If it has keys, it stays until they are agreed on.
        self.ask(Order::NETWORK, &power(saves))?;
        Ok(())
    }

    /// With the first key, the network has to be told that it has them.
    pub fn protect(&mut self, network: &Network) -> Result<(), L::Error> {
        if !core::mem::replace(&mut self.known.is_protected, true) {
            self.tell_network(network)?;
        }
        Ok(())
    }

    /// It has already forgotten where it was.
    pub fn leave_newer(&mut self, joined: &Joined) -> Result<(), L::Error> {
        self.stop_staying()?;
        self.ask(Order::STATION, &records::forget())?;
        self.clear_counts(NETWORK.into())?;
        // It may say that it was not in it, which is just what is wanted.
        let refusals = self.refusals;
        self.tell_network(&joined.network)?;
        self.refusals = refusals;
        self.known.is_protected = false;
        self.known.has_priorities = false;
        Ok(())
    }
}
