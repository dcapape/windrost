//! In which channel the radio is.

use crate::card::{Card, Done};
use crate::link::Link;
use crate::names::*;
use crate::parts::{Chan, ChannelHelpParams};
use wifi::Band;
use wifi_card::wide::{Place, Width};

/// The place as the guide says it.
pub(crate) fn channel(place: Place) -> Chan {
    let (center, own) = (place.center(), place.channel.number);
    let is_two = place.channel.band == Band::Two;
    let part = match center {
        _ if is_two => RTW89_CH_2G,
        100..=144 => RTW89_CH_5G_BAND_3,
        149.. => RTW89_CH_5G_BAND_4,
        _ => RTW89_CH_5G_BAND_1,
    };
    let kind = match center {
        _ if is_two => RTW89_TX_COMP_BAND_2GHZ,
        149.. => RTW89_TX_COMP_BAND_5GHZ_H,
        _ => RTW89_TX_COMP_BAND_5GHZ_L,
    };
    // Those that are over the middle and those that are under it are counted from there.
    let far = u32::from(own.abs_diff(center)).saturating_sub(2) / 4 * 2;
    let which = match place.width {
        Width::Twenty => RTW89_SC_DONT_CARE,
        _ if own > center => RTW89_SC_20_UPPER + far,
        _ => RTW89_SC_20_LOWER + far,
    };
    Chan {
        channel: center,
        primary_channel: own,
        band_type: if is_two { RTW89_BAND_2G } else { RTW89_BAND_5G },
        band_width: match place.width {
            Width::Twenty => RTW89_CHANNEL_WIDTH_20,
            Width::Forty => RTW89_CHANNEL_WIDTH_40,
            Width::Eighty => RTW89_CHANNEL_WIDTH_80,
        },
        freq: match is_two {
            true if center == 14 => 2484,
            true => 2407 + u32::from(center) * 5,
            false => 5000 + u32::from(center) * 5,
        },
        subband_type: part,
        tx_comp_band: kind,
        pri_ch_idx: which,
        pri_sb_idx: part_of(own, center, place.width),
    }
}

/// Which 20 MHz of the whole its own channel is, from below.
fn part_of(own: u8, center: u8, width: Width) -> u8 {
    let lowest = match width {
        Width::Twenty => 0,
        Width::Forty => 2,
        Width::Eighty => 6,
    };
    (lowest + own - center) / 4
}

impl<L: Link> Card<L> {
    /// What is remembered of where it is.
    pub fn set_place(&mut self, chan: Chan) {
        self.channel = chan;
        self.hal.chanctx[0].chan = chan;
    }

    /// Takes the radio there. In another band it also has to change how it measures its power.
    pub fn go(&mut self, place: Place, is_first: bool) -> Done<L> {
        let chan = channel(place);
        let is_new = is_first || self.channel.band_type != chan.band_type;
        self.set_place(chan);
        for half in 0..self.chip.halves() {
            let mut kept = ChannelHelpParams::NONE;
            self.hold_for_channel(true, &mut kept, &chan, half)?;
            self.change_channel(&chan, half)?;
            self.set_powers(&chan, half)?;
            self.hold_for_channel(false, &mut kept, &chan, half)?;
            if is_new {
                self.calibrate_band(&chan, half)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wifi::Channel;

    fn five(number: u8, width: Width) -> Chan {
        let channel = Channel {
            band: Band::Five,
            number,
        };
        super::channel(Place { channel, width })
    }

    #[test]
    fn where_the_channel_is_in_the_whole() {
        let own = |number, width| five(number, width).pri_ch_idx;
        assert_eq!([36, 40].map(|one| own(one, Width::Forty)), [2, 1]);
        let four = [36, 40, 44, 48].map(|one| own(one, Width::Eighty));
        assert_eq!(four, [4, 2, 1, 3]);
        assert_eq!(own(36, Width::Twenty), 0);
        let part = |number, width| five(number, width).pri_sb_idx;
        assert_eq!([36, 40].map(|one| part(one, Width::Forty)), [0, 1]);
        let parts = [36, 40, 44, 48].map(|one| part(one, Width::Eighty));
        assert_eq!((parts, part(36, Width::Twenty)), ([0, 1, 2, 3], 0));
        let chan = five(157, Width::Eighty);
        assert_eq!((chan.channel, chan.primary_channel), (155, 157));
        assert_eq!((chan.freq, chan.subband_type), (5775, RTW89_CH_5G_BAND_4));
    }
}
