//! What a network and this computer have in common, and how it is written for a card.

use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::station::Network;

/// Writes the numbers one after another.
#[derive(Default, Clone)]
pub struct Body(pub Vec<u8>);

impl Body {
    pub fn new(bytes: &[u8]) -> Self {
        Self(bytes.into())
    }

    pub fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self
    }

    pub fn half(self, number: u16) -> Self {
        self.bytes(&number.to_le_bytes())
    }

    pub fn word(self, number: u32) -> Self {
        self.bytes(&number.to_le_bytes())
    }

    pub fn zeros(mut self, count: usize) -> Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }
}

/// The speeds, as bits: first those of 802.11b, if the band has them, and then those of 802.11a.
pub fn speeds(network: &Network) -> Speeds {
    let all = wifi::station::rates(network.channel.band);
    let mut speeds = Speeds { all: 0, needed: 0 };
    let elements = element::read(&network.elements);
    for one in elements.filter(|one| [piece::RATES, piece::MORE_RATES].contains(&one.kind)) {
        for &rate in one.body {
            const IS_NEEDED: u8 = 0x80;
            if let Some(at) = all.iter().position(|&own| own == rate & !IS_NEEDED) {
                speeds.all |= 1 << at;
                speeds.needed |= u16::from(rate & IS_NEEDED != 0) << at;
            }
        }
    }
    speeds
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Speeds {
    pub all: u16,
    pub needed: u16,
}

/// What an access point can do beyond 802.11g, or this card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Faster {
    pub abilities: u16,
    /// How much it takes in a row, and with how much time between two.
    pub limits: u8,
    pub speeds: [u8; 10],
}

pub mod ability {
    /// The good correction of errors.
    pub const CORRECTION: u16 = 1 << 0;
    /// How it saves power with several antennas: it does not.
    pub const ANTENNAS: u16 = 0b11 << 2;
    pub const SHORT_PAUSE: u16 = 1 << 5;
}

impl Faster {
    /// Those of the card, with 20 MHz.
    pub fn own(antennas: u8, has_correction: bool) -> Self {
        let mut speeds = [0; 10];
        speeds[..usize::from(antennas.clamp(1, 4))].fill(0xFF);
        let correction = if has_correction {
            ability::CORRECTION
        } else {
            0
        };
        Self {
            abilities: ability::ANTENNAS | ability::SHORT_PAUSE | correction,
            // 64 KB, and 4 µs.
            limits: 3 | 5 << 2,
            speeds,
        }
    }

    /// As it is said to the network.
    pub fn element(&self) -> Vec<u8> {
        /// It sends with the same speeds with which it receives.
        const ARE_THE_SAME: u8 = 1;
        let body = Body::default().half(self.abilities).bytes(&[self.limits]);
        let body = body.bytes(&self.speeds).zeros(2).bytes(&[ARE_THE_SAME]);
        let mut element = Vec::new();
        // The rest is about antennas, and what is not done.
        element::write(&mut element, piece::HT, &body.zeros(3 + 2 + 4 + 1).0);
        element
    }

    /// What this card and the network have in common, if it has anything of this.
    pub fn shared(&self, elements: &[u8]) -> Option<Self> {
        let theirs = element::find(elements, piece::HT)?.body;
        let (&[low, high, limits], rest) = theirs.split_first_chunk()?;
        let abilities = u16::from_le_bytes([low, high]);
        let mut speeds = *rest.first_chunk::<10>()?;
        for (speed, own) in speeds.iter_mut().zip(self.speeds) {
            *speed &= own;
        }
        let kept = self.abilities & !ability::ANTENNAS;
        Some(Self {
            abilities: abilities & (kept | ability::ANTENNAS),
            limits,
            speeds,
        })
    }
}

/// How long each kind of traffic waits before it is sent.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wait {
    /// How many slots, at least.
    pub slots: u8,
    /// And how many more by chance, which grow from one to the other.
    pub least: u16,
    pub longest: u16,
    /// How much can be sent in a row, in units of 32 µs.
    pub most: u16,
}

/// The waits of the usual traffic, of that of the background, of that of video and of that of voice.
/// The network says them, or else they are what the standard says.
pub fn waits(elements: &[u8], has_priorities: bool) -> [Wait; 4] {
    const SAID: [u8; 6] = [0x00, 0x50, 0xF2, 2, 1, 1];
    // How many slots, the two exponents and how much can be sent in a row.
    const USUAL: [(u8, u8, u8, u16); 4] =
        [(3, 4, 10, 0), (7, 4, 10, 0), (2, 3, 4, 94), (2, 2, 3, 47)];
    let mut all = USUAL;
    let vendors = element::read(elements).filter(|one| one.kind == piece::VENDOR);
    let said = vendors.filter_map(|one| one.body.strip_prefix(&SAID));
    if !has_priorities {
        all = [(2, 4, 10, 0); 4];
    } else if let Some(said) = said.into_iter().next()
        && let Some(four) = said.get(2..18)
    {
        for &[slots, waits, low, high] in four.as_chunks::<4>().0 {
            let slots_least = (slots & 0xF).max(1);
            let most = u16::from_le_bytes([low, high]);
            all[usize::from(slots >> 5 & 3)] = (slots_least, waits & 0xF, waits >> 4, most);
        }
    }
    let wait = |exponent: u8| ((1_u32 << exponent) - 1) as u16;
    all.map(|(slots, least, longest, most)| Wait {
        slots,
        least: wait(least),
        longest: wait(longest),
        most,
    })
}

/// Every how many beacons the network sends what is for everyone.
pub fn every(network: &Network) -> u8 {
    let traffic = element::find(&network.elements, piece::TRAFFIC);
    let every = traffic.and_then(|one| one.body.get(1).copied());
    every.unwrap_or(1).max(1)
}
