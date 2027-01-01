//! An older card in a network. The computer keeps what the newer ones keep on their own: at which speed
//! it sends, how many frames have been encrypted, and in which order they go.
//!
//! What a network encrypts with TKIP for everyone is decrypted here: the card would want to be told part
//! of the calculation of each key in advance, and it would leave the signature unchecked.

use super::air::{self as old_air, Radio, Secret};
use super::rings::FRAMES;
use super::speeds::{Speeds, slowest};
use super::{Age, orders as old};
use crate::air::{self, Decrypted};
use crate::card::{Line, Packet};
use crate::chip::{Chip, Stay};
use crate::orders::{self, Do, ONLY, Order, news};
use crate::start::word;
use crate::{Failure, Result, Slot};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use wifi::frame::{flag, kind};
use wifi::station::{Key, KeyKind, Network};
use wifi_card::air::{header, priority};
use wifi_card::network::Faster;
use wifi_card::tkip;
use wifi_card::wide::Used;

/// What is kept of the network where it is.
#[derive(Default)]
pub struct Own {
    /// What it has said of the radio for the next frame.
    radio: Option<Radio>,
    /// The key of what is sent.
    secret: Option<Secret>,
    /// The order number of the next frame of each priority.
    next: [u16; 16],
    /// Those of TKIP, with what the network signs with.
    for_all: [Option<([u8; 16], [u8; 8])>; 4],
    speeds: Option<Speeds>,
    /// In which turn of the speeds what is in each place of the queue was sent, if it went with
    /// them.
    turns: BTreeMap<u8, u32>,
    /// The number of the last time that it was asked to stay in a channel.
    stay: Option<u32>,
}

impl Own {
    fn open(&self, frame: &mut Vec<u8>) -> Option<Decrypted> {
        let is_for_all = frame[4] & 1 != 0;
        let which = frame.get(header(frame)? + 3)? >> 6;
        let (key, signing) = self.for_all[usize::from(which)]?;
        let number = is_for_all.then(|| tkip::open(&key, &signing, frame))??;
        Some(Decrypted { key: which, number })
    }
}

impl<S: Slot> Chip<S> {
    /// The antenna for what goes with only one, as bits. In the last family it is better the second one,
    /// because the first one is also that of Bluetooth.
    fn antenna(&self) -> u32 {
        const FIRST: u32 = 1 << 0;
        const SECOND: u32 = 1 << 1;
        let is_last = self.card.kind.old.is_some_and(|old| old.age == Age::Fourth);
        match self.sends & (FIRST | SECOND) {
            SECOND => SECOND,
            sends if is_last && sends & SECOND != 0 => SECOND,
            _ => FIRST,
        }
    }

    pub(crate) fn look_old(&mut self, packet: &Packet) -> Result<()> {
        let is = |(group, code): (u8, u8)| packet.is(group, code);
        if is(old::news::RADIO) {
            self.old.radio = old_air::radio(&packet.data);
        } else if is(news::FRAME) {
            self.hear_old(packet);
        } else if is(old::news::SENT) {
            self.choose_speed(packet)?;
        } else if is(news::SEARCHED) || is(old::news::SEARCHED) {
            let now = self.now();
            self.state.finish_search(now);
        } else if is(old::news::STAYS) {
            const WHICH: usize = 8;
            const WHAT: usize = 16;
            const HAS_ENDED: u32 = 1 << 1;
            if self.old.stay.is_some() && word(&packet.data, WHICH).ok() == self.old.stay {
                self.stay = match word(&packet.data, WHAT)? & HAS_ENDED {
                    0 => Stay::Yes,
                    _ => Stay::No,
                };
            }
        }
        Ok(())
    }

    fn hear_old(&mut self, packet: &Packet) {
        const FROM: core::ops::Range<usize> = 10..16;
        let by_hand = |frame: &mut Vec<u8>| self.old.open(frame);
        let is_last = self.card.kind.old.is_some_and(|old| old.age == Age::Fourth);
        let (received, beat) = if is_last {
            let Some(mut received) = air::read(&packet.data, false, by_hand) else {
                return;
            };
            if air::was_together(&packet.data) && received.frame[0] == kind::PRIORITY_DATA {
                old_air::turn_around(&mut received.frame);
            }
            let beat = air::beat(&packet.data, &received.frame, false);
            (received, beat)
        } else {
            let Some(radio) = self.old.radio else {
                return;
            };
            let Some(received) = old_air::read(&packet.data, &radio, by_hand) else {
                return;
            };
            let beat = air::Beat::read(&received.frame, radio.at);
            (received, beat)
        };
        let joined = self.state.joined();
        if beat.is_some() && joined.is_some_and(|one| one.network.mac == received.frame[FROM]) {
            self.beat = beat;
        }
        let now = self.now();
        self.state.hear(received, now);
    }

    fn choose_speed(&mut self, packet: &Packet) -> Result<()> {
        let Some(turn) = self.old.turns.remove(&packet.place) else {
            return Ok(());
        };
        let Some(speeds) = &mut self.old.speeds else {
            return Ok(());
        };
        let Some((has_arrived, repeated)) = old_air::sent(&packet.data) else {
            return Ok(());
        };
        if speeds.answer(turn, has_arrived, repeated) {
            let table = speeds.table();
            self.tell(Order::SPEEDS_OLD, &table)?;
        }
        Ok(())
    }

    /// Starts to send at the slowest speed of those that there are.
    pub(crate) fn start_speeds(&mut self, network: &Network, faster: Option<Faster>) -> Result<()> {
        let speeds = Speeds::new(network, faster, self.antennas, self.antenna());
        let table = speeds.table();
        self.old.speeds = Some(speeds);
        self.old.turns.clear();
        self.tell(Order::SPEEDS_OLD, &table)
    }

    pub(crate) fn search_old(&mut self, name: &[u8], age: Age) -> Result<()> {
        /// 6 Mb/s in both bands.
        const SPEED: u32 = 13;
        let faster = self.faster();
        let search = old::Search {
            channels: &self.channels,
            name,
            own: self.mac,
            faster: self.is_faster.then_some(&faster),
            is_in_network: self.state.joined().is_some(),
            receives: self.receives,
            speeds: [SPEED | self.antenna() << 14; 2],
        };
        let (order, search) = match age < Age::Third {
            true => (Order::SEARCH_OLD, search.early()),
            false => (Order::SEARCH, search.late(age)),
        };
        self.tell(order, &search)
    }

    pub(crate) fn join_old(&mut self, network: &Network, age: Age) -> Result<()> {
        const TOGETHER: u32 = 0;
        const IS_THERE: u32 = 1;
        self.tell_place(ONLY, network.channel, Do::Change, 1)?;
        let now = self.now();
        self.state.join(network, now);
        let own = orders::network(network, self.mac, Do::Add, false, false, None, true);
        self.tell(Order::NETWORK, &own)?;
        self.ask_for(Order::TOGETHER, &together(Do::Add), TOGETHER)?;
        let peer = orders::peer(Some(network.mac), &Used::little(network.channel));
        self.ask_for(Order::PEER, &old::peer(age, peer, FRAMES), IS_THERE)?;
        self.start_speeds(network, None)?;

        const PATIENCE: u64 = 200;
        const WHICH: usize = 8;
        const IS_RIGHT: u32 = 0;
        let time = crate::chip::time_to_stay(network);
        let answer = self.ask(Order::STAY_OLD, &old::stay(network, time))?;
        if word(&answer, 0)? != IS_RIGHT {
            return Err(Failure::Nonsense);
        }
        self.old.stay = Some(word(&answer, WHICH)?);
        self.stay = Stay::Asked;
        self.look_until(PATIENCE, |chip| chip.stay != Stay::Asked)
    }

    /// From now on it has all the time of the card, or none.
    pub(crate) fn tell_turns(&mut self, age: Age, is_in_network: bool) -> Result<()> {
        // The last family shares it out on its own.
        if age == Age::Fourth {
            return Ok(());
        }
        self.tell(Order::TURNS, &old::turns(age, is_in_network))
    }

    pub(crate) fn install_old(&mut self, key: &Key, age: Age) -> Result<()> {
        const IS_THERE: u32 = 1;
        let which = usize::from(key.number & 0b11);
        match key.kind {
            KeyKind::Management if age == Age::Fourth => {
                let key = orders::new_management_key(key);
                return self.tell(Order::NEW_MANAGEMENT_KEY, &key);
            }
            KeyKind::Management => {
                return self.tell(Order::NEW_MANAGEMENT_KEY, &old::management_key(key));
            }
            KeyKind::Group => {
                self.old.for_all[which] = key.signing.map(|signing| {
                    let network = signing.first_chunk().expect("it is longer");
                    (key.key, *network)
                });
                if key.signing.is_some() {
                    return Ok(());
                }
            }
            KeyKind::Pairwise => {}
        }
        let own = old::key(key, self.protects_orders);
        self.ask_for(Order::NEW_KEY, &own, IS_THERE)?;
        if key.kind == KeyKind::Pairwise {
            self.old.secret = Some(Secret {
                key: key.key,
                which: key.number & 0b11,
                number: 0,
            });
        }
        Ok(())
    }

    pub(crate) fn send_old(&mut self, frame: &[u8], is_protected: bool) -> Result<()> {
        let antenna = self.antenna();
        let Some(joined) = self.state.joined() else {
            return Ok(());
        };
        let slowest = slowest(&joined.network, antenna);
        let mut frame = Vec::from(frame);
        if header(&frame).is_none_or(|header| frame.len() < header) {
            return Ok(());
        }
        let mut secret = None;
        if is_protected {
            // Without a key it does not go out at all.
            let Some(own) = &mut self.old.secret else {
                return Ok(());
            };
            own.number += 1;
            secret = Some(*own);
            frame[1] |= flag::PROTECTED;
        }
        // The card only numbers those that do not have a priority.
        if let Some(priority) = priority(&frame) {
            let next = &mut self.old.next[usize::from(priority)];
            frame[22..24].copy_from_slice(&(*next << 4).to_le_bytes());
            *next = (*next + 1) & 0xFFF;
        }
        let warns = self.old.speeds.as_ref().is_some_and(Speeds::warns);
        let Some((about, frame)) = old_air::write(frame, secret, slowest, warns) else {
            return Ok(());
        };
        let chooses = old_air::chooses_speed(&frame);
        if let Some(place) = self.card.send(Line::Rest, &about, &frame)? {
            self.old.turns.remove(&place);
            if chooses && let Some(speeds) = &self.old.speeds {
                self.old.turns.insert(place, speeds.turn);
            }
        }
        Ok(())
    }

    /// Forgets the network, from the last thing that it was told to the first one.
    pub(crate) fn leave_old(&mut self, network: &Network, is_in: bool, age: Age) -> Result<()> {
        const TOGETHER: u32 = 0;
        const IS_THERE: u32 = 1;
        self.old.speeds = None;
        let stay = core::mem::replace(&mut self.stay, Stay::No);
        if is_in {
            self.tell(Order::KEPT, &orders::kept(false, false))?;
            self.tell_turns(age, false)?;
            let own = orders::network(network, self.mac, Do::Change, false, false, None, true);
            self.tell(Order::NETWORK, &own)?;
            self.tell_place(ONLY, network.channel, Do::Change, 1)?;
        }
        // If it has already finished, there is nothing to take away.
        if stay != Stay::No
            && let Some(which) = self.old.stay.take()
        {
            self.tell(Order::STAY_OLD, &old::do_not_stay(which))?;
        }
        let drain = |is_draining| old::cut(age, orders::drain(is_draining));
        self.ask_for(Order::PEER, &drain(true), IS_THERE)?;
        self.tell(Order::EMPTY, &old::empty(FRAMES))?;
        self.card.finish_sending()?;
        self.ask_for(Order::PEER, &drain(false), IS_THERE)?;
        self.tell(Order::FORGET_PEER, &orders::forget_peer())?;
        self.ask_for(Order::TOGETHER, &together(Do::Remove), TOGETHER)?;
        let own = orders::network(network, self.mac, Do::Remove, false, false, None, true);
        self.tell(Order::NETWORK, &own)?;
        if let Some(&first) = self.channels.first() {
            self.tell_place(ONLY, first, Do::Change, 1)?;
        }
        Ok(())
    }
}

/// The network is in its place, without saying which half of the card takes care of it: here there is
/// only one.
fn together(action: Do) -> Vec<u8> {
    const SIZE: usize = 24;
    let mut together = orders::together(0, action);
    together.truncate(SIZE);
    together
}
