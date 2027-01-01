//! One chip, with what is known of it and what it has been told.

use crate::air;
use crate::ani::Ani;
use crate::board::Board;
use crate::calibration::Samples;
use crate::ini::sent_gain;
use crate::link::Link;
use crate::mci::Mci;
use crate::noise::Noise;
use crate::old::{Amplifier, GAINS, Sums};
use crate::queue;
use crate::reset::Place;
use crate::retention::Kept;
use crate::tables::boards::DEFAULT;
use crate::{Kind, Model, Result};
use wifi_card::network::Wait;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Channel(pub u8);

impl Channel {
    pub fn is_five(self) -> bool {
        self.0 > 14
    }

    /// In megahertz.
    pub fn frequency(self) -> u32 {
        match self.0 {
            14 => 2484,
            number @ 0..14 => 2407 + 5 * u32::from(number),
            number => 5000 + 5 * u32::from(number),
        }
    }
}

/// What has been found out of a channel, and is worth keeping while it stays there.
pub struct Known {
    pub channel: Channel,
    pub noise: Noise,
    /// Whether the difference between the two halves of what is heard has been put right.
    pub is_even: bool,
    pub kept: Kept,
}

pub struct Radio<L> {
    pub link: L,
    pub kind: Kind,
    pub board: Board,
    /// The antennas that it can use, one in each bit.
    pub hears: u8,
    pub speaks: u8,
    pub channel: Channel,
    pub known: Known,
    pub samples: Samples,
    pub ani: Ani,
    pub mci: Mci,
    /// What goes in the register that makes up for the mistakes of the link with the computer. It
    /// cannot be read while the chip sleeps.
    pub bus_fixes: u32,
    pub is_asleep: bool,
    /// Whether it ever had to be told not to begin again in the middle of a frame.
    pub hangs: bool,
    /// How much the network lets it speak, in half decibels.
    pub limit: u8,
    pub place: Place,
    /// Where its network is, whose channel is worth remembering while it is in others.
    pub home: Option<Channel>,
    pub resting: Option<Known>,
    /// The time between two turns to speak, in microseconds, and how long each queue waits.
    pub slot: u8,
    pub waits: [Wait; queue::COUNT],
    /// Of the older ones: what is known of its amplifier, the steps of amplification that it had at the
    /// start, and how much less they are because of the heat.
    pub amplifier: Amplifier,
    pub gains: [u8; GAINS],
    pub heat: i32,
    /// Of the AR9160: what it has measured of the two halves of what it hears.
    pub sums: Sums,
}

/// How long each queue waits before the network says anything.
const USUAL_WAIT: Wait = Wait {
    slots: 2,
    least: 15,
    longest: 1023,
    most: 0,
};
const USUAL_SLOT: u8 = 9;
/// 20 dBm, which is what is allowed almost everywhere.
const USUAL_LIMIT: u8 = 40;

impl<L: Link> Radio<L> {
    /// Nothing is known yet of its board.
    pub fn new(link: L, model: Model) -> Self {
        let kind = Kind::expected(model);
        let board = Board::new(DEFAULT.to_vec(), kind);
        let channel = Channel(1);
        Self {
            link,
            kind,
            known: Known::nothing(kind, &board, channel),
            board,
            hears: 1,
            speaks: 1,
            channel,
            samples: Samples::default(),
            ani: Ani::new(),
            mci: Mci::new(),
            bus_fixes: 0,
            is_asleep: true,
            hangs: false,
            limit: USUAL_LIMIT,
            place: Place::default(),
            home: None,
            resting: None,
            slot: USUAL_SLOT,
            waits: [USUAL_WAIT; queue::COUNT],
            amplifier: Amplifier::default(),
            gains: [0; GAINS],
            heat: 0,
            sums: Sums::default(),
        }
    }

    /// What it was doing no longer matters: it is going to begin again.
    pub fn forget(&mut self) {
        self.leave_place();
        self.ani = Ani::new();
        let is_on = self.mci.is_on;
        self.mci = Mci::new();
        self.mci.is_on = is_on;
        self.is_asleep = true;
        self.known = self.nothing_known(self.channel);
    }

    fn leave_place(&mut self) {
        self.place = Place {
            mac: self.place.mac,
            ..Place::default()
        };
        (self.home, self.resting) = (None, None);
        (self.slot, self.limit) = (USUAL_SLOT, USUAL_LIMIT);
        self.waits = [USUAL_WAIT; queue::COUNT];
        self.ani.strength = 0;
    }

    /// It is no longer in any network.
    pub fn leave(&mut self) -> Result<(), L::Error> {
        self.leave_place();
        self.say_network()?;
        for number in 0..queue::COUNT {
            self.set_queue(number as u32)?;
        }
        Ok(())
    }

    /// Whether its board asks for numbers that there are for this chip.
    pub fn has_tables(&self) -> bool {
        self.kind.is_old() || sent_gain(self.kind, self.board.sent_gain()).is_some()
    }

    /// The antennas with which a speed is sent. With several streams they are all needed.
    pub fn chains_for(&self, rate: u8) -> u8 {
        const THREE_STREAMS: u8 = 0x90;
        let all = self.speaks;
        if self.board.saves_chains()
            && self.channel.is_five()
            && all == 0b111
            && rate < THREE_STREAMS
        {
            0b011
        } else if self.has_mci() && self.kind.is_9462() && air::is_old(rate) && all == 0b11 {
            // The other one is of Bluetooth too.
            0b10
        } else {
            all
        }
    }

    /// How strong the beacons of the network come.
    pub fn follow_strength(&mut self, strength: i32) {
        const PARTS: i32 = 10;
        const LEAST: i32 = -20;
        if strength < LEAST {
            return;
        }
        let before = self.ani.strength;
        self.ani.strength = match before {
            0 => strength.max(1),
            before => {
                let sum = before * (PARTS - 1) + strength;
                // So that it does not stay a little short.
                (sum + if strength > before { PARTS - 1 } else { 0 }) / PARTS
            }
        }
        .max(1);
    }

    /// How many antennas one can have, whatever the board says.
    pub fn most_chains(kind: Kind) -> u8 {
        match kind.model {
            Model::Ar9485 | Model::Ar9565 => 0b001,
            Model::Ar9285 | Model::Ar2427 | Model::Ar9271 => 0b001,
            Model::Ar9462 | Model::Ar9280 | Model::Ar9287 => 0b011,
            Model::Ar9280Usb | Model::Ar9287Usb => 0b011,
            Model::Ar9300 | Model::Ar9580 => 0b111,
            Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => 0b111,
        }
    }

    /// How many things at once can go with some antennas.
    pub fn streams(&self, mask: u8) -> u8 {
        let most = if self.kind.is_old() { 2 } else { 3 };
        (mask.count_ones() as u8).min(most)
    }

    pub fn chains(mask: u8) -> impl Iterator<Item = u32> {
        (0..3).filter(move |chain| mask >> chain & 1 != 0)
    }

    /// Those that can keep what they have found out while they sleep or change channel.
    pub fn retains(&self) -> bool {
        self.kind.is_9462()
    }

    pub fn has_mci(&self) -> bool {
        self.mci.is_on
    }
}
