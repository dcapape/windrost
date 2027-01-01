//! What is only of the newer ones, like the MT7925: they are given nearly all their orders in another
//! way, they do not have a table that has to be filled from here, and their program does not go to the
//! channel of a network until it is asked for a turn to stay there.

mod air;
mod network;
mod records;
mod start;
mod stay;

pub use air::{read, released, write};
pub use records::{key, row};
pub use stay::Stay;

use crate::message::News;
use wifi::Band;

/// Which of the newer ones it is.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Family {
    /// The MT7925.
    #[default]
    First,
    /// The MT7927: each half of its radio is of some bands, and it has to be told which one it uses.
    Double,
    /// The MT7928.
    Last,
}

impl Family {
    pub fn of(model: u32) -> Self {
        match model {
            0x7927 => Self::Double,
            0x7928 => Self::Last,
            _ => Self::First,
        }
    }

    /// The half of the radio for a band, if it does not choose it.
    pub fn half(self, band: Band) -> Option<u8> {
        (self == Self::Double).then_some(u8::from(band != Band::Two))
    }
}

/// What is only known of these.
#[derive(Default)]
pub struct Known {
    pub stay: Stay,
    /// The network has already been told with which encryption it goes.
    is_protected: bool,
    has_priorities: bool,
    /// The half of the radio that the card has been told to use, if it has to be told.
    half: Option<u8>,
}

/// The parts of what its program tells, each with its number. It ends at the first one that makes no
/// sense.
fn parts(data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = data;
    core::iter::from_fn(move || {
        let (&[a, b, c, d], _) = rest.split_first_chunk::<4>()?;
        let size = usize::from(u16::from_le_bytes([c, d]));
        let (own, more) = rest.split_at_checked(size.max(4))?;
        if size < 4 {
            return None;
        }
        rest = more;
        Some((u16::from_le_bytes([a, b]), &own[4..]))
    })
}

/// What it tells without having been asked.
pub fn news(kind: u8, body: &[u8]) -> News {
    const FALLEN: u8 = 0x0A;
    const SEARCH: u8 = 0x0E;
    const STAY: u8 = 0x27;
    /// Of both, the part that matters: that it has finished, and that it stays.
    const MAIN: u16 = 0;
    let mut own = parts(body.get(4..).unwrap_or(&[])).filter(|one| one.0 == MAIN);
    match kind {
        FALLEN => News::Fallen,
        SEARCH if own.next().is_some() => News::Scanned,
        STAY => match own.next() {
            // Whose it is, its number, how it has gone, where it is, and how long at most.
            Some((_, &[_, number, _, _, _, _, _, _, _, _, _, _, a, b, c, d, ..])) => News::Stays {
                number,
                most: u32::from_le_bytes([a, b, c, d]),
            },
            _ => News::Other,
        },
        _ => News::Other,
    }
}
