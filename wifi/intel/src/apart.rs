//! How the newest programs are told of a network: the card itself, what joins it to the network and the
//! access point go in an order each, where those before them have it all mixed in others. There can be
//! several of each thing, because these cards can be in a network through several places at the same
//! time; here there is always only one.
//!
//! Adapted from the `iwlwifi` driver of Linux, under its BSD license, which is in `LICENSE-iwx`.

use crate::chip::Chip;
use crate::orders::{Do, NONE, ONLY, Order, QUEUES, answers, protection};
use crate::{Result, Slot};
use alloc::vec::Vec;
use wifi::station::Network;
use wifi::{Band, Mac};
use wifi_card::network::{Body, every, waits};
use wifi_card::wide::{Used, ability};

/// The card, which is a guest of the network. `number` is what the network has called it, if it is
/// already in it.
fn own(mac: Mac, action: Do, number: Option<u16>) -> Vec<u8> {
    const IS_GUEST: u32 = 5;
    const TAKES_GROUPS: u32 = 1 << 2;
    const TAKES_BEACONS: u32 = 1 << 3;
    /// It cannot answer several frames at once if they do not all come in a row.
    const ANSWERS_AS_BEFORE: u32 = 1;
    const SIZE: usize = 52;
    let start = Body::default().word(ONLY).word(action as u32);
    if action == Do::Remove {
        return start.zeros(SIZE - 8).0;
    }
    let takes = TAKES_GROUPS | if number.is_none() { TAKES_BEACONS } else { 0 };
    let body = start.word(IS_GUEST).bytes(&mac).zeros(2);
    // Neither 802.11ax nor what came after it.
    let body = body.word(takes).zeros(8).word(ANSWERS_AS_BEFORE);
    let body = body.bytes(&[number.is_some().into(), 0]).half(0);
    let body = body.half(number.unwrap_or(0) & 0x3FFF);
    let size = SIZE - body.0.len();
    body.zeros(size).0
}

/// What joins it to the network, and which part of it changes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Join {
    Begin,
    /// It now has a channel.
    Place,
    /// It can be used, or it no longer can.
    Open,
    Close,
    /// What is known when the network has accepted.
    Know,
    End,
}

/// How the network wants it to be used.
struct Way<'a> {
    network: &'a Network,
    mac: Mac,
    has_priorities: bool,
    is_faster: bool,
    /// Whether it is one of the newest cards, whose queues inside have other numbers.
    is_newest: bool,
    /// What the network has answered.
    answered: &'a [u8],
}

impl Way<'_> {
    fn write(&self, join: Join) -> Vec<u8> {
        const SIZE: usize = 208;
        const OPENS: u32 = 1 << 0;
        const SPEEDS: u32 = 1 << 1;
        const PROTECTION: u32 = 1 << 2;
        const PRIORITIES: u32 = 1 << 3;
        const BEACONS: u32 = 1 << 4;
        const SHORT_START: u16 = 1 << 5;
        const SHORT_SLOT: u16 = 1 << 10;
        const HAS_PRIORITIES: u32 = 1 << 0;
        const IS_FASTER: u32 = 1 << 1;
        let (action, place) = match join {
            Join::Begin => (Do::Add, NONE),
            Join::End => (Do::Remove, NONE),
            _ => (Do::Change, ONLY),
        };
        let changes = match join {
            Join::Begin | Join::Place | Join::End => 0,
            Join::Open => OPENS | SPEEDS,
            Join::Close => OPENS,
            Join::Know => SPEEDS | PROTECTION | PRIORITIES | BEACONS,
        };
        let body = Body::default().word(action as u32).word(ONLY).word(ONLY);
        let body = body.word(place).bytes(&self.mac).zeros(2).word(changes);
        let is_open = matches!(join, Join::Open | Join::Know);
        let body = body.word(is_open.into()).word(0);
        if matches!(join, Join::Begin | Join::End) {
            let size = SIZE - body.0.len();
            return body.zeros(size).0;
        }

        let network = self.network;
        let is_two = network.channel.band == Band::Two;
        let has = |ability: u16| network.abilities & ability != 0;
        let [old, new] = answers(network);
        let body = body.word(old).word(new);
        let body = body.word((is_two && has(SHORT_START)).into());
        let body = body.word((!is_two || has(SHORT_SLOT)).into());
        let [from_old, when_faster] = protection(&network.elements, self.is_faster);
        // The last one is for each of the two widths.
        let body = body.word(u32::from(from_old) | if when_faster { 0b110 } else { 0 });
        let mut how = if self.has_priorities {
            HAS_PRIORITIES
        } else {
            0
        };
        how |= if self.is_faster { IS_FASTER } else { 0 };
        let mut body = body.word(how);
        for one in priorities(network, self.answered, self.has_priorities, self.is_newest) {
            body = body.bytes(&one);
        }
        let interval = u32::from(network.interval);
        // What goes before it is for 802.11ax, and what goes after it, for several networks in one.
        let body = body.zeros(4 + 4 * 8).word(interval);
        let body = body.word(interval * u32::from(every(network)));
        let size = SIZE - body.0.len();
        body.zeros(size).0
    }
}

/// How long each traffic waits, by the queue inside the chip that it goes through.
fn priorities(
    network: &Network,
    answered: &[u8],
    has_priorities: bool,
    is_newest: bool,
) -> [[u8; 8]; 5] {
    let said = crate::orders::said_priorities(network, answered);
    let mut all = [[0; 8]; 5];
    for (queue, wait) in QUEUES.into_iter().zip(waits(said, has_priorities)) {
        // They are told in the same order, but each one says its own number.
        let number = queue - usize::from(is_newest);
        let one = Body::default().half(wait.least).half(wait.longest);
        let one = one.bytes(&[wait.slots, 1 << number]);
        let one = one.half(wait.most.saturating_mul(32));
        all[queue - 1].copy_from_slice(&one.0);
    }
    all
}

/// Where in the order of the access point it says that what protects the orders may be needed.
const PROTECTS: usize = 36;

/// The access point. Until it trusts it, everything is taken as if its orders were protected.
fn peer(network: Mac, number: u16, has_priorities: bool, used: &Used) -> Vec<u8> {
    const SIZE: usize = 96;
    const IS_POINT: u32 = 0;
    const MOST_IN_A_ROW: u32 = 128;
    let body = Body::default().word(ONLY).word(ONLY);
    let body = body.bytes(&network).zeros(2).bytes(&network).zeros(2);
    let body = body.word(IS_POINT).word((number & 0x3FFF).into()).word(0);
    let (mut has_two, mut between, mut longest) = (false, 0, 0);
    if let Some(faster) = used.faster {
        has_two = faster.speeds[1] != 0;
        between = u32::from(faster.limits >> 2 & 7);
        longest = u32::from(faster.limits & 3);
    }
    if let Some(fastest) = used.fastest {
        has_two = fastest.antennas() > 1;
        longest = (fastest.abilities & ability::IN_A_ROW) >> 23;
    }
    let body = body.word(1).word(has_two.into()).zeros(4 * 3);
    let body = body.word(between).word(longest);
    let body = body.word(if has_priorities { MOST_IN_A_ROW } else { 0 });
    let size = SIZE - body.0.len();
    body.zeros(size).0
}

impl<S: Slot> Chip<S> {
    fn way<'a>(&self, network: &'a Network) -> Way<'a> {
        Way {
            network,
            mac: self.mac,
            has_priorities: false,
            is_faster: false,
            is_newest: self.card.kind.is_newest,
            answered: &[],
        }
    }

    fn tell_join(&mut self, way: &Way, join: Join) -> Result<()> {
        self.tell(Order::JOIN, &way.write(join))
    }

    fn tell_peer(&mut self, peer: Vec<u8>) -> Result<()> {
        self.tell(Order::POINT, &peer)?;
        self.peer = peer;
        Ok(())
    }

    /// It is going to speak with that network, whose channel it already has.
    pub(crate) fn join_apart(&mut self, network: &Network) -> Result<()> {
        self.tell(Order::OWN, &own(self.mac, Do::Add, None))?;
        let way = self.way(network);
        for join in [Join::Begin, Join::Place, Join::Open] {
            self.tell_join(&way, join)?;
        }
        let little = Used::little(network.channel);
        self.tell_peer(peer(network.mac, 0, false, &little))
    }

    /// The network has accepted, and called it by that number.
    pub(crate) fn enter_apart(
        &mut self,
        network: &Network,
        number: u16,
        answered: &[u8],
        has_priorities: bool,
        used: &Used,
    ) -> Result<()> {
        self.tell_peer(peer(network.mac, number, has_priorities, used))?;
        self.tell(Order::OWN, &own(self.mac, Do::Change, Some(number)))?;
        let way = Way {
            has_priorities,
            is_faster: used.faster.is_some(),
            answered,
            ..self.way(network)
        };
        self.tell_join(&way, Join::Know)
    }

    /// There is nothing left to know of it: what comes from it is now as it says that it is.
    pub(crate) fn trust(&mut self) -> Result<()> {
        let is_said = self.peer.get(PROTECTS) == Some(&self.protects_orders.into());
        if !self.card.kind.is_apart || self.peer.is_empty() || is_said {
            return Ok(());
        }
        let mut peer = core::mem::take(&mut self.peer);
        peer[PROTECTS] = self.protects_orders.into();
        self.tell_peer(peer)
    }

    /// It is no longer in the network, although it still has its channel.
    pub(crate) fn go_out_apart(&mut self) -> Result<()> {
        self.tell(Order::OWN, &own(self.mac, Do::Change, None))
    }

    /// Forgets everything that it was told in [`Self::join_apart`]. Its queues are already closed.
    pub(crate) fn forget_apart(&mut self, network: &Network) -> Result<()> {
        self.peer = Vec::new();
        self.tell(Order::FORGET_POINT, &Body::default().word(ONLY).0)?;
        let way = self.way(network);
        for join in [Join::Close, Join::End] {
            self.tell_join(&way, join)?;
        }
        self.tell(Order::OWN, &own(self.mac, Do::Remove, None))
    }
}
