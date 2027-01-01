//! How deaf the chip has to be. If it believes that it hears the start of a frame too often, and there is
//! none, it is made to pay attention only to what is stronger; if it hardly ever happens, the other way
//! round.

use crate::link::Link;
use crate::radio::Radio;
use crate::registers::*;
use crate::tables::old_registers as old;
use crate::{Kind, Result};

/// The numbers that it had at the start: what is changed is counted from them.
#[derive(Clone, Copy, Default)]
struct Usual {
    weak: [u32; 10],
    first: u32,
    first_low: u32,
    cycle: u32,
    cycle_beside: u32,
}

type Part = (u32, u32);

/// Where everything that is changed is.
struct Places {
    /// The ten numbers that decide whether a weak signal is one, and what they are so that it never is.
    weak: [(Part, u32); 10],
    uses_itself: Part,
    first: Part,
    first_low: Part,
    cycle: Part,
    cycle_beside: Part,
}

const NEW: Places = Places {
    weak: [
        ((AR_PHY_SFCORR_LOW, AR_PHY_SFCORR_LOW_M1_THRESH_LOW), 127),
        ((AR_PHY_SFCORR_LOW, AR_PHY_SFCORR_LOW_M2_THRESH_LOW), 127),
        ((AR_PHY_SFCORR, AR_PHY_SFCORR_M1_THRESH), 127),
        ((AR_PHY_SFCORR, AR_PHY_SFCORR_M2_THRESH), 127),
        ((AR_PHY_SFCORR, AR_PHY_SFCORR_M2COUNT_THR), 31),
        ((AR_PHY_SFCORR_LOW, AR_PHY_SFCORR_LOW_M2COUNT_THR_LOW), 63),
        ((AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_M1_THRESH_LOW), 127),
        ((AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_M2_THRESH_LOW), 127),
        ((AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_M1_THRESH), 127),
        ((AR_PHY_SFCORR_EXT, AR_PHY_SFCORR_EXT_M2_THRESH), 127),
    ],
    uses_itself: (AR_PHY_SFCORR_LOW, AR_PHY_SFCORR_LOW_USE_SELF_CORR_LOW),
    first: (AR_PHY_FIND_SIG, AR_PHY_FIND_SIG_FIRSTEP),
    first_low: (AR_PHY_FIND_SIG_LOW, AR_PHY_FIND_SIG_LOW_FIRSTEP_LOW),
    cycle: (AR_PHY_TIMING5, AR_PHY_TIMING5_CYCPWR_THR1),
    cycle_beside: (AR_PHY_EXT_CCA, AR_PHY_EXT_CYCPWR_THR1),
};

/// Of the older chips.
const OLD: Places = Places {
    weak: [
        (
            (old::AR_PHY_SFCORR_LOW, old::AR_PHY_SFCORR_LOW_M1_THRESH_LOW),
            127,
        ),
        (
            (old::AR_PHY_SFCORR_LOW, old::AR_PHY_SFCORR_LOW_M2_THRESH_LOW),
            127,
        ),
        ((old::AR_PHY_SFCORR, old::AR_PHY_SFCORR_M1_THRESH), 127),
        ((old::AR_PHY_SFCORR, old::AR_PHY_SFCORR_M2_THRESH), 127),
        ((old::AR_PHY_SFCORR, old::AR_PHY_SFCORR_M2COUNT_THR), 31),
        (
            (
                old::AR_PHY_SFCORR_LOW,
                old::AR_PHY_SFCORR_LOW_M2COUNT_THR_LOW,
            ),
            63,
        ),
        (
            (old::AR_PHY_SFCORR_EXT, old::AR_PHY_SFCORR_EXT_M1_THRESH_LOW),
            127,
        ),
        (
            (old::AR_PHY_SFCORR_EXT, old::AR_PHY_SFCORR_EXT_M2_THRESH_LOW),
            127,
        ),
        (
            (old::AR_PHY_SFCORR_EXT, old::AR_PHY_SFCORR_EXT_M1_THRESH),
            127,
        ),
        (
            (old::AR_PHY_SFCORR_EXT, old::AR_PHY_SFCORR_EXT_M2_THRESH),
            127,
        ),
    ],
    uses_itself: (
        old::AR_PHY_SFCORR_LOW,
        old::AR_PHY_SFCORR_LOW_USE_SELF_CORR_LOW,
    ),
    first: (old::AR_PHY_FIND_SIG, old::AR_PHY_FIND_SIG_FIRSTEP),
    first_low: (old::AR_PHY_FIND_SIG_LOW, old::AR_PHY_FIND_SIG_FIRSTEP_LOW),
    cycle: (old::AR_PHY_TIMING5, old::AR_PHY_TIMING5_CYCPWR_THR1),
    cycle_beside: (old::AR_PHY_EXT_CCA, old::AR_PHY_EXT_CCA_CYCPWR_THR1),
};

fn places(kind: Kind) -> &'static Places {
    if kind.is_old() { &OLD } else { &NEW }
}

/// How much of each thing there is in each step: what repeats, the start of a frame, and weak signals.
const FAST: [(usize, usize, bool); 10] = [
    (0, 0, true),
    (1, 1, true),
    (2, 2, true),
    (3, 2, true),
    (4, 3, true),
    (5, 4, true),
    (6, 5, true),
    (7, 6, true),
    (7, 7, true),
    (7, 8, false),
];
/// The same for 802.11b: the start of a frame, and whether it adds up what each antenna hears.
const SLOW: [(usize, bool); 9] = [
    (0, true),
    (1, true),
    (2, true),
    (3, true),
    (4, false),
    (5, false),
    (6, false),
    (7, false),
    (8, false),
];
const USUAL_FAST: usize = 3;
const USUAL_SLOW: usize = 2;
const FIRST: [i32; 9] = [-4, -2, 0, 2, 4, 6, 8, 10, 12];
const USUAL_FIRST: usize = 2;
const CYCLE: [i32; 8] = [-6, -4, -2, 0, 2, 4, 6, 8];
const USUAL_CYCLE: usize = 3;

pub struct Ani {
    usual: Usual,
    fast: usize,
    slow: usize,
    is_turn_of_fast: bool,
    cycle: usize,
    first: usize,
    is_weak_heard: bool,
    adds_up: bool,
    listened: u32,
    /// How strong the network comes, in decibels over the noise.
    pub strength: i32,
}

impl Ani {
    pub fn new() -> Self {
        Self {
            usual: Usual::default(),
            fast: USUAL_FAST,
            slow: USUAL_SLOW,
            is_turn_of_fast: true,
            cycle: USUAL_CYCLE,
            first: USUAL_FIRST,
            is_weak_heard: true,
            adds_up: true,
            listened: 0,
            strength: 0,
        }
    }
}

impl<L: Link> Radio<L> {
    /// After the numbers of the start have been written.
    pub fn remember_usual(&mut self) -> Result<(), L::Error> {
        let places = places(self.kind);
        let link = &mut self.link;
        let own = &mut self.ani;
        let mut get = |(register, mask): Part| link.get(register, mask);
        for (value, (part, _)) in own.usual.weak.iter_mut().zip(places.weak) {
            *value = get(part)?;
        }
        own.usual.first = get(places.first)?;
        own.usual.first_low = get(places.first_low)?;
        own.usual.cycle = get(places.cycle)?;
        own.usual.cycle_beside = get(places.cycle_beside)?;
        own.cycle = USUAL_CYCLE;
        own.first = USUAL_FIRST;
        own.is_weak_heard = true;
        own.adds_up = true;
        Ok(())
    }

    fn hear_weak(&mut self, does: bool) -> Result<(), L::Error> {
        if !self.kind.has_bluetooth() {
            let all = places(self.kind).weak.into_iter();
            for (((register, mask), deaf), usual) in all.zip(self.ani.usual.weak) {
                self.link
                    .put(register, mask, if does { usual } else { deaf })?;
            }
        }
        let (register, mask) = places(self.kind).uses_itself;
        self.link.put(register, mask, does.into())?;
        self.ani.is_weak_heard = does;
        Ok(())
    }

    fn put_both(
        &mut self,
        which: fn(&Places) -> [Part; 2],
        values: [u32; 2],
    ) -> Result<(), L::Error> {
        for ((register, mask), value) in which(places(self.kind)).into_iter().zip(values) {
            self.link.put(register, mask, value)?;
        }
        Ok(())
    }

    fn set_first(&mut self, step: usize) -> Result<(), L::Error> {
        const MOST: i32 = 20;
        let more = FIRST[step] - FIRST[USUAL_FIRST];
        let value = |usual: u32| (usual as i32 + more).clamp(0, MOST) as u32;
        let usual = self.ani.usual;
        let mut values = [value(usual.first), value(usual.first_low)];
        if self.kind.is_old() {
            // In them it does not count from what there was.
            values = [2 * step as u32; 2];
        }
        self.put_both(|places| [places.first, places.first_low], values)?;
        self.ani.first = step;
        Ok(())
    }

    fn set_cycle(&mut self, step: usize) -> Result<(), L::Error> {
        const MOST: i32 = 22;
        let more = CYCLE[step] - CYCLE[USUAL_CYCLE];
        let value = |usual: u32| (usual as i32 + more).clamp(0, MOST) as u32;
        let usual = self.ani.usual;
        let mut values = [value(usual.cycle), value(usual.cycle_beside)];
        if self.kind.is_old() {
            let own = 2 * (step as u32 + 1);
            values = [own, own - 1];
        }
        self.put_both(|places| [places.cycle, places.cycle_beside], values)?;
        self.ani.cycle = step;
        Ok(())
    }

    fn add_up(&mut self, does: bool) -> Result<(), L::Error> {
        const ONE: u8 = 1;
        if self.hears == ONE {
            return Ok(());
        }
        let link = &mut self.link;
        link.put(AR_PHY_MRC_CCK_CTRL, AR_PHY_MRC_CCK_ENABLE, does.into())?;
        link.put(AR_PHY_MRC_CCK_CTRL, AR_PHY_MRC_CCK_MUX_REG, does.into())?;
        self.ani.adds_up = does;
        Ok(())
    }

    fn set_fast(&mut self, step: usize) -> Result<(), L::Error> {
        const STRONG: i32 = 40;
        self.ani.fast = step;
        let (cycle, first, hears_weak) = FAST[step];
        if self.ani.cycle != cycle {
            self.set_cycle(cycle)?;
        }
        if self.ani.first != first && first >= SLOW[self.ani.slow].0 {
            self.set_first(first)?;
        }
        // If the network comes weak, it has to be heard anyway.
        const LAST_OF_OLD: usize = 7;
        let hears_weak = hears_weak && !(self.kind.is_old() && step > LAST_OF_OLD)
            || self.ani.strength <= STRONG;
        if self.ani.is_weak_heard != hears_weak {
            self.hear_weak(hears_weak)?;
        }
        Ok(())
    }

    fn set_slow(&mut self, step: usize) -> Result<(), L::Error> {
        const WEAK: i32 = 7;
        const MOST_IF_WEAK: usize = SLOW.len() - 3;
        let step = if self.ani.strength <= WEAK {
            step.min(MOST_IF_WEAK)
        } else {
            step
        };
        self.ani.slow = step;
        let (first, adds_up) = SLOW[step];
        if self.ani.first != first && first >= FAST[self.ani.fast].1 {
            self.set_first(first)?;
        }
        let can_add = !self.kind.is_9485() && !self.kind.is_9565() && !self.kind.is_old();
        if can_add && self.ani.adds_up != adds_up {
            self.add_up(adds_up)?;
        }
        Ok(())
    }

    fn count_again(&mut self) -> Result<(), L::Error> {
        self.ani.listened = 0;
        let link = &mut self.link;
        link.write(AR_PHY_ERR_1, 0)?;
        link.write(AR_PHY_ERR_2, 0)?;
        link.write(AR_PHY_ERR_MASK_1, AR_PHY_ERR_OFDM_TIMING)?;
        link.write(AR_PHY_ERR_MASK_2, AR_PHY_ERR_CCK_TIMING)?;
        // These go back to zero when they are read.
        for register in [
            AR_RTS_OK,
            AR_RTS_FAIL,
            AR_ACK_FAIL,
            AR_FCS_FAIL,
            AR_BEACON_CNT,
        ] {
            link.read(register)?;
        }
        Ok(())
    }

    /// After coming to a channel. Where it is going to stay, it goes on as it was if it was deafer.
    pub fn begin_ani(&mut self, stays: bool) -> Result<(), L::Error> {
        let (fast, slow) = if stays {
            (self.ani.fast.max(USUAL_FAST), self.ani.slow.max(USUAL_SLOW))
        } else {
            (USUAL_FAST, USUAL_SLOW)
        };
        let before = (self.ani.fast, self.ani.slow);
        (self.ani.fast, self.ani.slow) = (fast, slow);
        self.set_fast(fast)?;
        self.set_slow(slow)?;
        if !stays {
            (self.ani.fast, self.ani.slow) = before;
        }
        let link = &mut self.link;
        link.write(AR_FILT_OFDM, 0)?;
        link.write(AR_FILT_CCK, 0)?;
        link.write(AR_MIBC, 0)?;
        self.count_again()
    }

    /// For how long it has been listening since the last time, in milliseconds.
    fn listening(&mut self) -> Result<u32, L::Error> {
        /// How many times its clock goes in a millisecond.
        const THOUSAND: u32 = 1000;
        let clock = self.clock() * THOUSAND;
        let link = &mut self.link;
        link.write(AR_MIBC, AR_MIBC_FMC)?;
        let all = link.read(AR_CCCNT)?;
        let heard = link.read(AR_RFCNT)?;
        let sent = link.read(AR_TFCNT)?;
        for register in [AR_CCCNT, AR_RFCNT, AR_RCCNT, AR_TFCNT] {
            link.write(register, 0)?;
        }
        link.write(AR_MIBC, 0)?;
        Ok(all.saturating_sub(heard).saturating_sub(sent) / clock)
    }

    /// Once in a while, in the channel where it stays.
    pub fn look_at_ani(&mut self) -> Result<(), L::Error> {
        const PERIOD: u32 = 300;
        let is_old = self.kind.is_old();
        let (slow_most, slow_least) = if is_old { (200, 100) } else { (600, 300) };
        let listened = self.listening()?;
        if listened == 0 {
            return self.count_again();
        }
        self.ani.listened = self.ani.listened.saturating_add(listened);
        let listened = self.ani.listened;
        let per_second = |count: u32| u64::from(count) * 1000 / u64::from(listened);
        let fast = per_second(self.link.read(AR_PHY_ERR_1)?);
        let slow = per_second(self.link.read(AR_PHY_ERR_2)?);
        if listened <= PERIOD {
            return Ok(());
        }
        let (most, least) = if is_old {
            (500, 200)
        } else if self.ani.fast >= USUAL_FAST {
            (3500, 900)
        } else {
            (1000, 400)
        };
        if slow < slow_least && fast < least {
            if self.ani.fast > 0 && (self.ani.is_turn_of_fast || self.ani.slow == 0) {
                self.set_fast(self.ani.fast - 1)?;
            } else if self.ani.slow > 0 {
                self.set_slow(self.ani.slow - 1)?;
            }
            self.ani.is_turn_of_fast = !self.ani.is_turn_of_fast;
        } else if fast > most {
            if self.ani.fast + 1 < FAST.len() {
                self.set_fast(self.ani.fast + 1)?;
            }
            self.ani.is_turn_of_fast = false;
        } else if slow > slow_most {
            if self.ani.slow + 1 < SLOW.len() {
                self.set_slow(self.ani.slow + 1)?;
            }
            self.ani.is_turn_of_fast = true;
        } else {
            return Ok(());
        }
        self.count_again()
    }
}
