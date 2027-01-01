//! With how much power it speaks. The card says how much for each speed, and nobody goes above that.

use crate::Result;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::register;
use crate::model::Kind;
use wifi::Band;

/// What the rules let leave the antenna in every channel, in dBm.
const LIMIT: i32 = 20;
/// The largest that the registers take.
const MOST: i32 = 0xC;

/// How much is taken from what the card says, by how warm it is. The colder, the less what is measured:
/// this only takes away, it never gives more than what was measured when the card was made.
pub(crate) fn warmth(bounds: [u8; 9], step: u8, measured: u8) -> i32 {
    let below = (0..4).find(|&at| measured > bounds[at]);
    let place = below.unwrap_or_else(|| {
        let above = (5..=8).rev().find(|&at| measured < bounds[at]);
        above.unwrap_or(4)
    });
    ((place as i32 - 4) * i32::from(step)).min(0)
}

/// The power of a speed, from what the card says of it.
pub(crate) fn power(own: u8, less: i32, limit: Option<Limit>, is_oldest: bool) -> u8 {
    let own = i32::from(own);
    let over = limit.map_or(0, |limit| {
        // Those of 802.11b leave with four more.
        let more = if is_oldest { 4 } else { 0 };
        let leaves = i32::from(limit.leaves) + own - i32::from(limit.at) + more + less;
        (leaves - LIMIT).max(0)
    });
    (own + less - over).clamp(0, MOST) as u8
}

/// How much leaves the antenna, and with which power that was measured.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limit {
    pub leaves: u8,
    pub at: u8,
}

impl<L: Link> Chip<L> {
    pub(crate) fn set_powers(&mut self, band: Band) -> Result<(), L::Error> {
        let mut less = match self.which.kind {
            Kind::Rt2860
            | Kind::Rt2872
            | Kind::Rt3070
            | Kind::Rt3071
            | Kind::Rt3090
            | Kind::Rt3572 => match self.fuse.warmth(band) {
                Some((bounds, step)) => warmth(bounds, step, self.read_base(49)?),
                None => 0,
            },
            _ => 0,
        };
        // It can take six or twelve away from everything at once.
        let whole = match less {
            ..=-12 => 2,
            -11..=-6 => 1,
            _ => 0,
        };
        less += 6 * i32::from(whole);
        self.change_base(1, 0b11, whole)?;

        let speeds = self.fuse.speeds();
        let limit = self.fuse.has_limit.then(|| Limit {
            leaves: self.fuse.limit(band),
            at: speeds[1] as u8 & 0xF,
        });
        for (at, four) in speeds.chunks(2).enumerate() {
            let mut value = 0;
            for (place, word) in four.iter().enumerate() {
                let is_oldest = at == 0 && place == 0;
                for nibble in 0..4 {
                    let own = (word >> (nibble * 4)) as u8 & 0xF;
                    let own = power(own, less, limit, is_oldest);
                    value |= u32::from(own) << (place * 16 + nibble * 4);
                }
            }
            self.link.write(register::POWERS + 4 * at as u16, value)?;
        }
        Ok(())
    }
}
