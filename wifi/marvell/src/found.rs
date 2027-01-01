//! What the chip says of the networks that it finds. There are two ways, one for each generation.

use crate::orders::{address, attached, half, long};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, kind};
use wifi::{Band, Channel, EVERYONE, Mac};

/// A network that the chip has found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Found {
    pub mac: Mac,
    pub channel: Channel,
    pub signal: i8,
    /// The clock of the network, and that of the chip when it heard it.
    pub stamp: u64,
    pub time: u64,
    interval: u16,
    abilities: u16,
    pub elements: Vec<u8>,
}

/// What is common to both ways: from the clock of the network on.
struct Said<'a> {
    mac: Mac,
    stamp: u64,
    interval: u16,
    abilities: u16,
    elements: &'a [u8],
}

impl<'a> Said<'a> {
    fn read(mac: Mac, data: &'a [u8]) -> Option<Self> {
        const ELEMENTS: usize = 12;
        let elements = data.get(ELEMENTS..)?;
        let whole: usize = element::read(elements).map(|one| one.whole.len()).sum();
        // One that has some that goes past the end is not believed.
        (whole == elements.len()).then_some(Self {
            mac,
            stamp: long(data, 0)?,
            interval: half(data, 8)?,
            abilities: half(data, 10)?,
            elements,
        })
    }

    /// With where it has been heard, if the chip says it. If not, the network may.
    fn place(self, said: Option<(u8, u8)>, signal: i16, time: u64) -> Option<Found> {
        let own = element::find(self.elements, piece::CHANNEL);
        let own = own.or_else(|| element::find(self.elements, piece::HT_OPERATION));
        let own = own.and_then(|one| one.body.first().copied());
        let (band, number) = match said {
            Some((band, number)) => (band & 3, number),
            None => (u8::from(own? > 14), own?),
        };
        let band = match band {
            0 => Band::Two,
            1 => Band::Five,
            _ => return None,
        };
        let channel = Channel { band, number };
        channel.frequency()?;
        Some(Found {
            mac: self.mac,
            channel,
            signal: signal.clamp(-128, 0) as i8,
            stamp: self.stamp,
            time,
            interval: self.interval,
            abilities: self.abilities,
            elements: self.elements.to_vec(),
        })
    }
}

impl Found {
    /// The beacon that it could have been.
    pub fn beacon(&self) -> Vec<u8> {
        let mut body = Vec::from(self.stamp.to_le_bytes());
        body.extend(self.interval.to_le_bytes());
        body.extend(self.abilities.to_le_bytes());
        body.extend(&self.elements);
        frame::management(kind::BEACON, EVERYONE, self.mac, self.mac, &body)
    }

    /// It does not say its name. Some fill it with zeros.
    pub fn is_hidden(&self) -> bool {
        let name = element::find(&self.elements, piece::NAME);
        name.is_none_or(|name| name.body.iter().all(|&byte| byte == 0))
    }
}

/// All those that come in the answer to a search of the old kind.
pub(crate) fn in_answer(answer: &[u8]) -> Vec<Found> {
    const TIMES: u16 = 0x113;
    const PLACES: u16 = 0x12A;
    let mut all = Vec::new();
    let (Some(size), Some(&count)) = (half(answer, 0), answer.get(2)) else {
        return all;
    };
    let Some((mut list, more)) = answer[3..].split_at_checked(size.into()) else {
        return all;
    };
    let find = |kind| attached(more).find(|one| one.0 == kind).map(|one| one.1);
    let (times, places) = (find(TIMES).unwrap_or(&[]), find(PLACES).unwrap_or(&[]));
    for at in 0..usize::from(count) {
        let one = half(list, 0).and_then(|size| list[2..].split_at_checked(size.into()));
        let Some((one, rest)) = one else {
            break;
        };
        list = rest;
        let place = places
            .get(2 * at..2 * at + 2)
            .map(|both| (both[0], both[1]));
        let time = long(times, 8 * at).unwrap_or_default();
        let read = || {
            // How weak it is, without its sign.
            let signal = -i16::from(*one.get(6)?);
            Said::read(address(one, 0)?, &one[7..])?.place(place, signal, time)
        };
        all.extend(read());
    }
    all
}

/// All those that come in a piece of news of a search of the new kind, and whether there are more to come.
pub(crate) fn in_news(news: &[u8]) -> (Vec<Found>, bool) {
    const NETWORK: u16 = 0x156;
    const HOW: u16 = 0x157;
    let mut all = Vec::new();
    let has_more = news.first().is_some_and(|&byte| byte != 0);
    let size = half(news, 4).unwrap_or_default();
    let pieces = news.get(7..).unwrap_or(&[]);
    let pieces = &pieces[..pieces.len().min(size.into())];
    let mut pieces = attached(pieces).peekable();
    while let Some((kind, value)) = pieces.next() {
        if kind != NETWORK {
            continue;
        }
        // How it has been heard goes after it, if it goes.
        let how = pieces
            .next_if(|one| one.0 == HOW)
            .map_or(&[][..], |one| one.1);
        let place = how.get(5..7).map(|both| (both[0], both[1]));
        /// When it is not said, as if it were hardly heard.
        const WEAK: i16 = -90;
        let signal = half(how, 0).map_or(WEAK, |signal| signal as i16);
        let time = long(how, 8).unwrap_or_default();
        let read = || Said::read(address(value, 0)?, &value[6..])?.place(place, signal, time);
        all.extend(read());
    }
    (all, has_more)
}
