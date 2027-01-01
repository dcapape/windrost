//! What was written in each card when it was made: who it is, and what was measured of its radio.

use wifi::Mac;

/// How much of it is read.
pub(crate) const INSIDE: usize = 256;

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Fuse {
    /// Its address, if it has a right one.
    pub mac: Option<Mac>,
    /// How the crystal has to be corrected.
    pub trim: u8,
    /// How much what is heard is amplified.
    pub gain: u8,
    /// What has to be taken from what the chip says of how strongly something is heard.
    pub less: i8,
    /// The power in each channel.
    pub powers: [u8; 14],
    /// And in each speed, as the chip wants it, for those that were measured.
    pub speeds: [Option<u32>; 5],
}

impl Fuse {
    pub const EMPTY: Self = Self {
        mac: None,
        trim: 0,
        gain: 0,
        less: 0,
        powers: [LOW; 14],
        speeds: [None; 5],
    };

    pub fn read(all: &[u8; INSIDE]) -> Self {
        const MAC: usize = 0x04;
        const TRIM: usize = 0x3A;
        const GAIN: usize = 0x44;
        const LESS: usize = 0x46;
        const POWERS: usize = 0x52;
        const SPEEDS: usize = 0xDE;
        /// Neither 0 nor what is for many.
        const IS_FOR_MANY: u8 = 1 << 0;
        let written = |byte: u8| if byte == 0xFF { 0 } else { byte };
        let mac = all[MAC..].first_chunk().copied();
        let less = all[LESS] as i8;
        let mut powers = [LOW; 14];
        for (power, &own) in powers.iter_mut().zip(&all[POWERS..]) {
            *power = if own <= MOST { own } else { LOW };
        }
        let mut speeds = [None; 5];
        for (speed, four) in speeds.iter_mut().zip(all[SPEEDS..].as_chunks().0) {
            *speed = Some(u32::from_le_bytes(*four)).filter(|&own| own != !0);
        }
        Self {
            mac: mac.filter(|mac: &Mac| mac[0] & IS_FOR_MANY == 0 && *mac != [0; 6]),
            trim: written(all[TRIM]),
            gain: written(all[GAIN]),
            less: if (-10..=10).contains(&less) { less } else { 0 },
            powers,
            speeds,
        }
    }

    /// How strongly something was heard, in dBm, from what the chip says of it.
    pub fn signal(&self, heard: u8) -> Option<i8> {
        const NEAREST: i32 = -12;
        let signal = NEAREST - i32::from(self.less) + i32::from(self.gain) - i32::from(heard);
        (heard != 0).then_some(signal.clamp(-128, 0) as i8)
    }
}

/// The most that can be asked for, and what is asked for when what is written is not right.
const MOST: u8 = 27;
const LOW: u8 = 5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_without_anything_written_speaks_low() {
        for value in [0, 0xFF] {
            let fuse = Fuse::read(&[value; INSIDE]);
            assert_eq!((fuse.mac, fuse.trim, fuse.gain), (None, 0, 0));
            assert!(fuse.powers.iter().all(|&power| power <= LOW));
            assert!([0, -1].contains(&fuse.less));
        }
        assert_eq!(Fuse::read(&[0xFF; INSIDE]).speeds, [None; 5]);
    }

    #[test]
    fn how_strongly_it_is_heard() {
        let mut inside = [0; INSIDE];
        (inside[0x44], inside[0x46]) = (4, 0xFD);
        let fuse = Fuse::read(&inside);
        assert_eq!(fuse.signal(50), Some(-12 + 3 + 4 - 50));
        assert_eq!((fuse.signal(0), fuse.signal(0xFF)), (None, Some(-128)));
    }
}
