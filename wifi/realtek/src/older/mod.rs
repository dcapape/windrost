//! The older generation, with a smaller processor: the RTL8812A and the RTL8821A, which only go by USB.
//! What they share with the others is how a frame, an order and a key are said to them. How they are
//! turned on, given their program, tuned and measured is their own. The RTL8723D also has its program
//! given and its memory shared out in this way.

mod bluetooth;
mod firmware;
mod measure;
mod power;
mod radio;
mod start;
mod warmth;

use crate::Model;
use crate::air::speed;
pub(crate) use firmware::read as read_program;
pub(crate) use warmth::Rests;

/// What has to be remembered of one.
#[derive(Default)]
pub(crate) struct Care {
    pub rests: Rests,
    /// In which of the two ways it says how strongly it hears 802.11b.
    pub is_high: bool,
    /// How many times in a row its Bluetooth has done nothing.
    pub still: u8,
    /// What was found of what an RTL8723D sends through each of its two ways out.
    pub found: Option<[[u32; 2]; 2]>,
}

/// The amplifiers that its board has besides those of the chip: for each band, to hear and to send.
pub(crate) const HEARS_TWO: u8 = 1 << 0;
pub(crate) const SPEAKS_TWO: u8 = 1 << 1;
pub(crate) const HEARS_FIVE: u8 = 1 << 2;
pub(crate) const SPEAKS_FIVE: u8 = 1 << 3;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Amplifiers {
    pub which: u8,
    /// Those that the lists of the radio ask about, which are believed with less.
    pub asked: u8,
    /// What kind each one is, a byte for each, in the same order.
    pub kinds: u32,
}

impl Amplifiers {
    pub const NONE: Self = Self {
        which: 0,
        asked: 0,
        kinds: 0,
    };

    pub fn has(self, one: u8) -> bool {
        self.which & one != 0
    }

    /// From the three bytes that say it: those that send, those that hear 2.4 GHz and those that hear 5.
    pub fn read(model: Model, written: [u8; 3]) -> Self {
        const NOT_WRITTEN: u8 = 0xFF;
        let known = written.map(|one| if one == NOT_WRITTEN { 0 } else { one });
        let asked = with_amplifiers(known, [0x08, 0x10, 0x08, 0x01]);
        if model != Model::Rtl8812a {
            return Self {
                which: asked,
                asked,
                kinds: 0,
            };
        }
        let [_, two, five] = written;
        let hears = |byte: u8| byte >> 4 << 2 & 0b1100 | byte & 0b11;
        let speaks = |byte: u8| byte >> 6 << 2 & 0b100 | byte >> 2 & 1;
        let mut kinds = [hears(two), speaks(two), hears(five), speaks(five)];
        let which = with_amplifiers(written, IN_BOTH);
        for (at, kind) in kinds.iter_mut().enumerate() {
            if which >> at & 1 == 0 {
                *kind = 0;
            }
        }
        Self {
            which: with_amplifiers(known, IN_BOTH),
            asked,
            kinds: u32::from_le_bytes(kinds),
        }
    }
}

/// The bits that say that there is one in each of the two radios.
const IN_BOTH: [u8; 4] = [0x88, 0x30, 0x88, 0x03];

fn with_amplifiers([sends, two, five]: [u8; 3], bits: [u8; 4]) -> u8 {
    let all = [two, sends, five, sends].into_iter().zip(bits);
    let has = all.map(|(byte, bits)| byte & bits == bits);
    (0..)
        .zip(has)
        .fold(0, |all, (at, has)| all | u8::from(has) << at)
}

/// Which of the boards that are known an RTL8812A is on.
pub(crate) fn board(said: u8, written: [u8; 3]) -> u8 {
    const NOT_WRITTEN: u8 = 0xFF;
    const BY_AMPLIFIERS: u8 = 1 << 7;
    let which = with_amplifiers(written, IN_BOTH);
    let has = |one| which & one != 0;
    match said {
        NOT_WRITTEN => 0,
        _ if said & BY_AMPLIFIERS != 0 => match (has(HEARS_FIVE), has(SPEAKS_FIVE)) {
            (true, true) if has(HEARS_TWO) && has(SPEAKS_TWO) => 3,
            (true, true) => 0,
            (true, false) => 2,
            (false, _) => 4,
        },
        _ => match said & 0x3F {
            4 if which != 0 => 0,
            board => board,
        },
    }
}

/// How strongly it has heard something, in dBm. `is_high` is one of the two ways in which the numbers of
/// 802.11b may come.
pub(crate) fn signal(
    heard: &[u8; 32],
    said: u8,
    model: Model,
    radios: u8,
    is_high: bool,
) -> Option<i8> {
    const LEAST: i16 = -120;
    if said > speed::ELEVEN {
        let of = |byte: u8| i16::from(byte & 0x7F) - 110;
        let first = of(heard[0]);
        let best = if radios > 1 {
            first.max(of(heard[1]))
        } else {
            first
        };
        return Some(best.clamp(LEAST, 0) as i8);
    }
    // What each amplifier was doing.
    let (fine, coarse) = (i16::from(heard[5] & 0x1F), heard[5] >> 5);
    let power = if model == Model::Rtl8821a {
        match coarse {
            0 => 15 - 2 * fine,
            1 => -1 - 2 * fine,
            2 => -17 - 2 * fine,
            4 => -30 - 2 * fine,
            5 => -38 - 2 * fine,
            _ => return None,
        }
    } else {
        let power = match coarse {
            7 => -94 + 2 * (27 - fine).max(0),
            6 => -42 + 2 * (2 - fine),
            5 => -36 + 2 * (7 - fine),
            4 => -30 + 2 * (7 - fine),
            3 => -18 + 2 * (7 - fine),
            2 => 2 * (5 - fine),
            1 => 14 - 2 * fine,
            _ => 20 - 2 * fine,
        };
        let from_zero = (power + 100).clamp(0, 100);
        let from_zero = match from_zero {
            _ if is_high => from_zero,
            80.. => (from_zero - 80) * 5 / 2 + 80,
            20..=78 => from_zero + 3,
            _ => from_zero,
        };
        from_zero - 100
    };
    Some(power.clamp(LEAST, 0) as i8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_amplifiers_say_which_board_it_is_on() {
        let read = |all| Amplifiers::read(Model::Rtl8812a, all);
        let (none, all) = ([0; 3], [0x33, 0b1110_1101, 0b1000_1100]);
        assert_eq!(read(none), Amplifiers::NONE);
        let own = read(all);
        assert_eq!((own.which, own.asked, own.kinds), (0xF, 0xF, 0x0100_0509));
        let boards = |written| [0xFF, 0x80, 4, 1].map(|said| board(said, written));
        assert_eq!(boards(all), [0, 3, 0, 1]);
        assert_eq!(boards(none), [0, 4, 4, 1]);
        assert_eq!(board(0x80, [0, 0, 0x88]), 2);
        assert_eq!(board(0x80, [3, 0, 0x88]), 0);
        // In only one of the radios it is only for the lists; and without having been written, nothing.
        let own = read([0x11, 0x08, 0xFF]);
        assert_eq!((own.which, own.asked), (0, 0b1011));
        let small = Amplifiers::read(Model::Rtl8821a, [0x11, 0xFF, 0x08]);
        assert_eq!((small.which, small.kinds), (0b1110, 0));
    }

    #[test]
    fn the_signal_is_worked_out() {
        let mut heard = [0; 32];
        (heard[0], heard[1]) = (0x80 | 50, 60);
        let of =
            |heard: &[u8; 32], said, radios| signal(heard, said, Model::Rtl8812a, radios, false);
        assert_eq!(of(&heard, speed::SIX, 1), Some(-60));
        assert_eq!(of(&heard, speed::SIX, 2), Some(-50));
        // The first amplifier at 4, the second one at 10.
        heard[5] = 4 << 5 | 10;
        assert_eq!(of(&heard, speed::ONE, 2), Some(-33));
        assert_eq!(signal(&heard, 0, Model::Rtl8812a, 2, true), Some(-36));
        assert_eq!(signal(&heard, 0, Model::Rtl8821a, 1, false), Some(-50));
        heard[5] = 3 << 5;
        assert_eq!(signal(&heard, 0, Model::Rtl8821a, 1, false), None);
        // Whatever comes, it is a number.
        for (byte, said) in (0..=255).flat_map(|byte| [(byte, 0), (byte, 9)]) {
            for model in [Model::Rtl8812a, Model::Rtl8821a] {
                signal(&[byte; 32], said, model, 2, false);
            }
        }
    }
}
