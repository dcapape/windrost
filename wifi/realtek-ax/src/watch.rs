//! What has to be looked after now and then, because nobody else does it: how much the radio listens,
//! how hot it is, how its clock differs from that of the network, and which speeds are worth trying.

use crate::air::Way;
use crate::card::{Card, Done};
use crate::chip::Chip;
use crate::link::{Link, Queue};
use crate::names::*;
use crate::order::Speeds;
use crate::parts::{CcxParaInfo, RxPhyPpdu};
use crate::start::Turns;
use crate::{Failure, Result, mac, mac_be, phy, phy_be};
use wifi::Band;
use wifi_card::network::ability;
use wifi_card::wide::{Used, Width, ability as wide};

/// An average that changes little by little. It keeps some more bits than it says.
#[derive(Clone, Copy, Default)]
pub(crate) struct Average(Option<u32>);

impl Average {
    const MORE: u32 = 10;

    pub fn add(&mut self, value: u8, weight: u32) {
        let value = u32::from(value) << Self::MORE;
        self.0 = Some(match self.0 {
            None => value,
            Some(before) => (before * (weight - 1) + value) / weight,
        });
    }

    pub fn read(self) -> u8 {
        self.0.map_or(0, |value| (value >> Self::MORE) as u8)
    }
}

#[derive(Default)]
pub(crate) struct Watch {
    next: u64,
    /// When it is next asked whether its program has failed.
    next_failure: u64,
    /// How the network is heard, as the chip says it.
    pub signal: Average,
    heats: [Average; 2],
}

impl Watch {
    pub fn start(&mut self, now: u64) {
        *self = Self {
            next: now + EACH,
            ..Self::default()
        };
    }
}

/// Between two times, in milliseconds.
const EACH: u64 = 2000;

/// What is known of how to speak to the network where it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Spoken {
    speeds: Speeds,
    antennas: u8,
    is_two: bool,
    /// How many of them the network takes in a row, and how long it needs between two.
    limits: u8,
    row: Option<u16>,
}

const OLD: u64 = 0xF;
const USUAL: u64 = 0xFF0;
const FASTER: u32 = 12;
const EACH_ANTENNA: u32 = 12;

impl Spoken {
    /// `legacy` are the speeds of before 802.11n, as bits, always with those of 802.11b.
    pub fn new(legacy: u16, used: &Used, antennas: u8, is_two: bool) -> Self {
        const SHORT_WITH_FORTY: u16 = 1 << 6;
        const IS_FASTER: u8 = 4;
        const IS_FASTEST: u8 = 8;
        let width = used.place.width;
        let mut which = u64::from(legacy);
        let mut kinds = u8::from(which & OLD != 0) | u8::from(!is_two || which & USUAL != 0) << 1;
        for antenna in 0..antennas.min(2) {
            let own = match (&used.fastest, &used.faster) {
                (Some(fastest), _) => fastest.speeds(antenna + 1, width),
                (None, Some(faster)) => faster.speeds[usize::from(antenna)].into(),
                (None, None) => 0,
            };
            which |= u64::from(own) << (FASTER + EACH_ANTENNA * u32::from(antenna));
        }
        let abilities = used.faster.as_ref().map_or(0, |faster| faster.abilities);
        let more = used.fastest.map(|fastest| fastest.abilities);
        kinds |= match (more, used.faster) {
            (Some(_), _) => IS_FASTEST,
            (None, Some(_)) => IS_FASTER,
            (None, None) => 0,
        };
        let has_two = which >> (FASTER + EACH_ANTENNA) != 0;
        Self {
            speeds: Speeds {
                kinds,
                which,
                width: width as u8,
                has_two,
                has_short_pause: match (width, more) {
                    (Width::Twenty, _) => abilities & ability::SHORT_PAUSE != 0,
                    (Width::Forty, _) => abilities & SHORT_WITH_FORTY != 0,
                    (Width::Eighty, own) => own.unwrap_or(0) & wide::SHORT_PAUSE != 0,
                },
                has_correction: match more {
                    Some(own) => own & wide::CORRECTION != 0,
                    None => abilities & ability::CORRECTION != 0,
                },
                start: 0,
            },
            antennas,
            is_two,
            limits: used.faster.as_ref().map_or(0, |faster| faster.limits),
            row: None,
        }
    }

    /// The network takes so many frames in a row, or none.
    pub fn send_in_a_row(&mut self, size: Option<u16>) {
        self.row = size.filter(|&size| size > 1);
    }

    /// How many less one, and the pause between two.
    pub fn group(&self) -> Option<(u8, u8)> {
        let most = self.row?.min(64) - 1;
        Some((most as u8, self.limits >> 2 & 7))
    }

    /// The ones that are worth trying, from how the network is heard.
    pub fn worth_trying(&self, signal: u8) -> Speeds {
        const FASTER_ALL: u64 = 0xFF;
        const FASTEST_ALL: u64 = 0x3FF;
        const LEAST_USUAL: u64 = 0x10;
        const LEAST_OLD: u64 = 0x5;
        const STEPS: [u8; 7] = [30, 44, 48, 52, 56, 60, 100];
        const MARGIN: u8 = 3;
        let all = self.speeds.which;
        let kinds = self.speeds.kinds;
        let mut which = all;
        if kinds >= 4 {
            let own = if kinds & 8 != 0 {
                FASTEST_ALL
            } else {
                FASTER_ALL
            };
            let mut mask = own << FASTER;
            if self.antennas > 1 {
                mask |= own << (FASTER + EACH_ANTENNA);
            }
            mask |= if kinds & 2 != 0 { LEAST_USUAL } else { 0 };
            mask |= if kinds & 1 != 0 { LEAST_OLD } else { 0 };
            which &= mask;
        } else if kinds & 2 != 0 {
            which &= USUAL | LEAST_OLD;
        }
        let signal = signal >> 1;
        if kinds != 1 {
            let level = STEPS.iter().position(|step| signal < step + MARGIN);
            which &= match level {
                Some(0) | None => !0,
                Some(1) => !0xF,
                Some(2) => !0x101F,
                Some(3) => !0x303F,
                Some(4) => !0x707F,
                Some(_) => !0xF0FF,
            };
        }
        if which & !(OLD | USUAL) == 0 {
            which |= all & !(OLD | USUAL);
        }
        if which == 0 {
            which |= all;
        }
        let start = match signal {
            41.. => 1,
            21.. => 2,
            2.. => 3,
            _ => 0,
        };
        Speeds {
            which,
            start,
            ..self.speeds
        }
    }
}

/// How each frame goes: `queue` and priority, the slowest speed and, if there are several in a row, how
/// they go.
pub(crate) fn way(queue: Queue, priority: u8, speed: u16) -> Way {
    Way {
        queue,
        priority,
        speed,
        is_fixed: queue == Queue::Management,
        number: 0,
        is_for_all: false,
        is_slow: false,
        group: None,
    }
}

impl<L: Link> Chip<L> {
    /// Everything that is looked after, if it is already time.
    pub(crate) fn look_after(&mut self) -> Result<(), L::Error> {
        let now = self.card.wire.now();
        if now < self.watch.next || self.place.is_none() {
            return Ok(());
        }
        self.watch.next = now + EACH;
        let is_in = self.is_in();
        if !is_in {
            // What it looks at is what it hears.
            self.card.give_antennas(Turns::Ours)?;
        }
        self.card.read_heats_now(&mut self.watch.heats)?;
        let signal = self.watch.signal.read();
        self.card.bb.ch_info.rssi_min = if is_in { signal } else { u8::MAX };
        self.card.measure_noise()?;
        self.card.hear_enough()?;
        self.card.follow_calibrations()?;
        if is_in && let Some(spoken) = &self.spoken {
            let speeds = Speeds {
                start: 0,
                ..spoken.worth_trying(signal)
            };
            self.card.order_speeds(&speeds, false)?;
        }
        self.card.follow_network()
    }

    /// Its program says that something has failed. Some things it mends by itself.
    pub(crate) fn look_at_failure(&mut self) -> Result<(), L::Error> {
        const EACH: u64 = 100;
        let now = self.card.wire.now();
        if now < self.watch.next_failure {
            return Ok(());
        }
        self.watch.next_failure = now + EACH;
        if self.card.read(R_AX_HALT_C2H_CTRL)? == 0 {
            return Ok(());
        }
        let failure = self.card.read(R_AX_HALT_C2H)?;
        self.card.write(R_AX_HALT_C2H_CTRL, 0)?;
        match failure {
            MAC_AX_ERR_L0_ERR_CMAC0 | MAC_AX_ERR_L0_ERR_CMAC1 | MAC_AX_ERR_L0_RESET_DONE => Ok(()),
            _ => Err(Failure::Fallen),
        }
    }
}

/// Does the same thing with the part of the signal of the usual ones, or with that of those of wifi 7.
macro_rules! either {
    ($card:ident, $usual:ident | $seven:ident, $($call:tt)*) => {
        match $card.chip.is_seven() {
            true => $seven::$($call)*,
            false => $usual::$($call)*,
        }
    };
}

impl<L: Link> Card<L> {
    /// How much its clock differs from that of the network, in the last frame.
    pub fn hear_drift(&mut self, drift: i16) -> Done<L> {
        let about = RxPhyPpdu { mac_id: 0 };
        either!(self, phy | phy_be, phy_cfo_parse(self, drift, &about))
    }

    fn follow_network(&mut self) -> Done<L> {
        either!(self, phy | phy_be, phy_cfo_track(self))?;
        either!(self, phy | phy_be, whole_phy_edcca_track(self))
    }

    /// How much its receiver has to open.
    fn hear_enough(&mut self) -> Done<L> {
        either!(self, phy | phy_be, phy_dig(self))
    }

    pub fn stop_hearing_less(&mut self) -> Done<L> {
        either!(self, phy | phy_be, phy_dig_suspend(self))
    }

    pub fn hear_less_again(&mut self) -> Done<L> {
        either!(self, phy | phy_be, phy_dig_resume(self, false))
    }

    /// In a search it does not care so much whether others speak.
    pub fn set_search_care(&mut self, starts: bool) -> Done<L> {
        either!(self, phy | phy_be, phy_config_edcca(self, starts))
    }

    /// Takes only the frames that are wanted.
    pub fn filter(&mut self) -> Done<L> {
        let which = self.hal.rx_fltr;
        either!(self, mac | mac_be, mac_set_rx_fltr(self, 0, which))
    }

    pub fn read_heats_now(&mut self, heats: &mut [Average; 2]) -> Done<L> {
        const WEIGHT: u32 = 4;
        let radios = usize::from(self.chip.rf_path_num);
        for (radio, heat) in heats.iter_mut().enumerate().take(radios) {
            let now = self.read_heat(radio as u32)?;
            if now != 0 {
                heat.add(now, WEIGHT);
            }
            self.warmth[radio] = heat.read();
        }
        Ok(())
    }

    /// How often it takes for a frame what is not one, since the last time.
    fn measure_noise(&mut self) -> Done<L> {
        const TIME: u16 = 1900;
        either!(self, phy | phy_be, phy_ifs_clm_get_result(self))?;
        either!(self, phy | phy_be, phy_ccx_racing_release(self))?;
        let how = CcxParaInfo {
            mntr_time: TIME,
            rac_lv: RTW89_RAC_LV_1,
            ifs_clm_app: RTW89_IFS_CLM_BACKGROUND,
            ..CcxParaInfo::NONE
        };
        if either!(self, phy | phy_be, phy_ifs_clm_set(self, &how))? == 0 {
            let which = RTW89_PHY_ENV_MON_IFS_CLM as u8;
            either!(self, phy | phy_be, phy_ccx_trigger(self, which))?;
        }
        Ok(())
    }
}

/// The first speed of that band, with the number that the chip gives to each one.
pub(crate) fn first_speed(band: Band) -> u16 {
    const ONE: u16 = 0;
    const SIX: u16 = 4;
    match band {
        Band::Two => ONE,
        _ => SIX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wifi::Channel;
    use wifi_card::network::Faster;
    use wifi_card::wide::Own;

    fn spoken(number: u8, antennas: u8, is_wide: bool) -> Spoken {
        let band = if number < 15 { Band::Two } else { Band::Five };
        let channel = Channel { band, number };
        let own = Own::new(band, Faster::own(antennas, true), true, is_wide);
        let mut said = own.elements();
        said.extend([61, 3, number, 5, 0, 192, 5, 1, 0, 0, 0, 0]);
        let used = own.shared(channel, [&[], &said]);
        let legacy = if number < 15 { 0xFFF } else { 0xFF0 };
        Spoken::new(legacy, &used, antennas, number < 15)
    }

    #[test]
    fn the_speeds_depend_on_how_it_is_heard() {
        let own = spoken(6, 2, false);
        assert_eq!(own.speeds.which, 0xFF_0FF_FFF);
        let near = own.worth_trying(150);
        assert_eq!(
            (near.which, near.kinds, near.start),
            (0xFF_0F0_F00 & !0xF00, 7, 1)
        );
        let far = own.worth_trying(40);
        assert_eq!((far.which, far.start), (0xFF_0FF_015, 3));
        // With 802.11ac at 80 MHz there are two more.
        let own = spoken(36, 2, true);
        assert_eq!((own.speeds.kinds, own.speeds.width), (10, 2));
        assert_eq!(own.speeds.which, 0x3FF_3FF_FF0);
        assert_eq!(own.worth_trying(0).which, 0x3FF_3FF_010);
        assert!(own.speeds.has_two && own.speeds.has_short_pause);
        let own = spoken(36, 1, true);
        assert_eq!(own.speeds.which, 0x3FF_FF0);
        assert!(!own.speeds.has_two);
    }

    #[test]
    fn several_in_a_row() {
        let mut own = spoken(36, 1, false);
        for (size, group) in [(None, None), (Some(1), None), (Some(64), Some((63, 5)))] {
            own.send_in_a_row(size);
            assert_eq!(own.group(), group);
        }
    }
}
