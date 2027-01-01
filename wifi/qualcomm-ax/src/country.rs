//! Where it may be and with how much power, as the program of the card says from the rules of the
//! country for which it was made.

use alloc::vec::Vec;
use wifi::{Band, Channel};
use wifi_card::air::channels;

/// The most that is sent with in any case, in dBm.
pub const POWER: u8 = 20;

/// What a piece of the air allows, in MHz.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rule {
    pub from: u16,
    pub to: u16,
    /// In dBm.
    pub power: u8,
    pub flags: u16,
}

/// A channel where it may be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Allowed {
    pub channel: Channel,
    pub power: u8,
    /// There may be radars.
    pub has_radars: bool,
}

mod flag {
    pub const IS_FORBIDDEN: u16 = 1 << 0;
    pub const HAS_RADARS: u16 = 1 << 3;
    /// Only the speeds of 802.11b.
    pub const ONLY_OLD: u16 = 1 << 6;
}

/// The channels that some rule allows.
pub fn allowed(rules: &[Rule], has_five: bool) -> Vec<Allowed> {
    const HALF: u32 = 10;
    channels(has_five)
        .filter_map(|channel| {
            let middle = crate::wmi::frequency(channel);
            let is_inside = |rule: &&Rule| {
                u32::from(rule.from) + HALF <= middle && middle + HALF <= rule.to.into()
            };
            let rule = rules.iter().find(is_inside)?;
            let is_closed = rule.flags & (flag::IS_FORBIDDEN | flag::ONLY_OLD) != 0;
            (!is_closed && rule.power != 0).then(|| Allowed {
                channel,
                power: rule.power.min(POWER),
                has_radars: rule.flags & flag::HAS_RADARS != 0,
            })
        })
        .collect()
}

/// Those that can be used in all the countries, if the program does not say anything. In 5 GHz it is
/// the network that has to speak first.
pub fn everywhere(has_five: bool) -> Vec<Allowed> {
    channels(has_five)
        .filter(|one| match one.band {
            Band::Two => one.is_free(),
            _ => matches!(one.number, 36..=64 | 149..=165),
        })
        .map(|channel| Allowed {
            channel,
            power: POWER,
            has_radars: channel.band == Band::Five && matches!(channel.number, 52..=144),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_rules_allow() {
        let rule = |from, to, power, flags| Rule {
            from,
            to,
            power,
            flags,
        };
        let rules = [
            rule(2402, 2472, 30, 0),
            rule(5170, 5250, 17, 0),
            rule(5250, 5330, 24, flag::HAS_RADARS),
            rule(5490, 5730, 24, flag::IS_FORBIDDEN),
            rule(5735, 5835, 0, 0),
        ];
        let all = allowed(&rules, true);
        let numbers: Vec<u8> = all.iter().map(|one| one.channel.number).collect();
        assert_eq!(numbers[..11], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(numbers[11..], [36, 40, 44, 48, 52, 56, 60, 64]);
        assert_eq!((all[0].power, all[11].power, all[15].power), (20, 17, 20));
        assert!(all[15].has_radars && !all[11].has_radars);
        assert_eq!(allowed(&rules, false).len(), 11);
        assert_eq!(everywhere(true).len(), 11 + 8 + 5);
    }
}
