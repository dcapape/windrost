//! Where the card can be, and what it is like.

use crate::orders::attached;
use alloc::vec::Vec;
use wifi::{Band, Channel};
use wifi_card::air::channels;

/// One of the channels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Place {
    pub channel: Channel,
    /// It has to listen there before saying anything.
    pub is_quiet: bool,
    pub has_forty: bool,
    pub has_eighty: bool,
}

/// Those that the board says that it can use, or the usual ones if it does not say it.
pub(crate) fn read(answer: Option<&[u8]>, has_five: bool) -> Vec<Place> {
    const LIST: u16 = 0x1ED;
    const ONLY_LISTENS: u8 = 1 << 0;
    const HAS_RADAR: u8 = 1 << 1;
    const NO_FORTY: u8 = 1 << 2;
    const NO_EIGHTY: u8 = 1 << 3;
    const FORBIDDEN: u8 = 1 << 7;
    let list = answer.and_then(|answer| attached(answer.get(2..)?).find(|one| one.0 == LIST));
    let list = list.map_or(&[][..], |(_, list)| list.as_chunks::<2>().0);
    // One like this says that the whole of it is worth nothing.
    let is_right = !list.is_empty() && list.iter().all(|one| one[0] != 0);
    let find = |channel: Channel| {
        // Up to 14 they are those of 2.4 GHz, and there is no other way to know.
        let how = match is_right {
            true => list.iter().find(|one| one[0] == channel.number)?[1],
            false => 0,
        };
        // What its board says may not be of the country where it is.
        let is_quiet = !channel.is_free() || how & (ONLY_LISTENS | HAS_RADAR) != 0;
        (how & FORBIDDEN == 0).then_some(Place {
            channel,
            is_quiet,
            has_forty: channel.band == Band::Five && how & NO_FORTY == 0,
            has_eighty: channel.band == Band::Five && how & (NO_FORTY | NO_EIGHTY) == 0,
        })
    };
    channels(has_five).filter_map(find).collect()
}
