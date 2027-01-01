//! What was written in the board when it was made: what is soldered in it, and how much each speed can be
//! pushed. It is in a small memory of its own, or in one that the chip has inside and can be written only
//! once.

use crate::board::Board;
use crate::link::Link;
use crate::phy::PATIENCE;
use crate::radio::Radio;
use crate::registers::*;
use crate::tables::boards::{self, SIZE};
use crate::{Failure, Kind, Result};
use alloc::vec::Vec;

const HEAD: usize = 4;
const SUM: usize = 2;

/// A piece of what there is written, which starts from one of the usual boards.
struct Head {
    how: u8,
    from: u8,
    size: usize,
}

impl Head {
    /// `None` where nothing has been written.
    fn read(head: [u8; HEAD]) -> Option<Self> {
        let [a, b, c, _] = head;
        (head != [0; HEAD] && head != [0xFF; HEAD]).then(|| Self {
            how: a >> 5,
            from: a & 0x1F | b >> 2 & 0x20,
            size: usize::from(b & 0x7F) << 4 | usize::from(c >> 4),
        })
    }
}

/// One of the usual boards.
fn usual(which: u8) -> Option<&'static [u8; SIZE]> {
    let all = [
        (2, &boards::DEFAULT),
        (3, &boards::H112),
        (4, &boards::H116),
        (5, &boards::X112),
        (6, &boards::X113),
    ];
    all.into_iter()
        .find_map(|(own, board)| (own == which).then_some(board))
}

/// Puts what a piece says in what there was.
fn apply(head: &Head, piece: &[u8], board: &mut [u8]) {
    const WHOLE: u8 = 0;
    const CHANGES: u8 = 3;
    match head.how {
        WHOLE => {
            if piece.len() == board.len() {
                board.copy_from_slice(piece);
            }
        }
        CHANGES => {
            match (head.from, usual(head.from)) {
                (0, _) => {}
                (_, Some(from)) => board.copy_from_slice(from),
                (_, None) => return,
            }
            let (mut rest, mut at) = (piece, 0);
            while let [skips, size, after @ ..] = rest {
                at += usize::from(*skips);
                let size = usize::from(*size);
                let Some((new, next)) = after.split_at_checked(size) else {
                    return;
                };
                rest = next;
                if let Some(target) = board.get_mut(at..at + size) {
                    target.copy_from_slice(new);
                } else if size > 0 {
                    return;
                }
                at += size;
            }
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
enum Place {
    Beside,
    Inside,
}

impl<L: Link> Radio<L> {
    fn read_beside(&mut self, address: usize) -> Result<Option<u8>, L::Error> {
        const START: u32 = 0x2000;
        const NOT_YET: u32 = AR_EEPROM_STATUS_DATA_BUSY | AR_EEPROM_STATUS_DATA_PROT_ACCESS;
        let link = &mut self.link;
        link.read(START + (address as u32 / 2) * 4)?;
        if !link.settles(AR_EEPROM_STATUS_DATA, NOT_YET, 0, PATIENCE)? {
            return Ok(None);
        }
        let value = link.get(AR_EEPROM_STATUS_DATA, AR_EEPROM_STATUS_DATA_VAL)?;
        Ok(Some((value >> (8 * (address % 2))) as u8))
    }

    /// One of the numbers of the memory that it has inside.
    pub fn read_inside(&mut self, address: u32) -> Result<Option<u32>, L::Error> {
        const SOON: u64 = 2;
        let link = &mut self.link;
        link.read(AR9300_OTP_BASE + 4 * address)?;
        let is_read = link.settles(
            AR9300_OTP_STATUS,
            AR9300_OTP_STATUS_TYPE,
            AR9300_OTP_STATUS_VALID,
            SOON,
        )?;
        if !is_read {
            return Ok(None);
        }
        Ok(Some(link.read(AR9300_OTP_READ_DATA)?))
    }

    /// It is written backwards: from `last` down.
    fn read_back(
        &mut self,
        place: Place,
        last: usize,
        size: usize,
    ) -> Result<Option<Vec<u8>>, L::Error> {
        if size > last + 1 {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(size);
        for address in (last + 1 - size..=last).rev() {
            let byte = match place {
                Place::Beside => self.read_beside(address)?,
                Place::Inside => self
                    .read_inside(address as u32 / 4)?
                    .map(|word| (word >> (8 * (address % 4))) as u8),
            };
            let Some(byte) = byte else {
                return Ok(None);
            };
            bytes.push(byte);
        }
        Ok(Some(bytes))
    }

    fn read_head(&mut self, place: Place, last: usize) -> Result<Option<Head>, L::Error> {
        let head = self.read_back(place, last, HEAD)?;
        let head = head.and_then(|bytes| bytes.try_into().ok());
        Ok(head.and_then(Head::read))
    }

    /// Where the first piece ends.
    fn find_written(&mut self) -> Result<(Place, usize), L::Error> {
        let kind: Kind = self.kind;
        let first = if kind.is_9485() { 0x3FF } else { 0xFFF };
        let places = [
            (Place::Beside, first),
            (Place::Beside, 0x3FF),
            (Place::Beside, 0x1FF),
            (Place::Inside, 0xFFF),
            (Place::Inside, 0x1FF),
        ];
        for (place, last) in places {
            if self.read_head(place, last)?.is_some() {
                return Ok((place, last));
            }
        }
        // Without this it is not known how much power it bears.
        Err(Failure::Model(0))
    }

    pub fn read_board(&mut self) -> Result<Board, L::Error> {
        const PIECES: usize = 100;
        let (place, mut last) = self.find_written()?;
        let most = if self.kind.is_9485() { SIZE } else { 1023 };
        let mut board = boards::DEFAULT.to_vec();
        let mut has_any = false;
        for _ in 0..PIECES {
            let Some(head) = self.read_head(place, last)? else {
                break;
            };
            let whole = HEAD + head.size + SUM;
            if head.size > most || whole > last + 1 {
                let Some(next) = last.checked_sub(HEAD) else {
                    break;
                };
                last = next;
                continue;
            }
            let Some(bytes) = self.read_back(place, last, whole)? else {
                break;
            };
            let (piece, sum) = bytes[HEAD..].split_at(head.size);
            let own = piece
                .iter()
                .fold(0_u16, |sum, &byte| sum.wrapping_add(byte.into()));
            if sum == own.to_le_bytes() {
                apply(&head, piece, &mut board);
                has_any = true;
            }
            let Some(next) = last.checked_sub(whole) else {
                break;
            };
            last = next;
        }
        // The numbers of another board could spoil this one.
        if !has_any {
            return Err(Failure::Model(1));
        }
        Ok(Board::new(board, self.kind))
    }
}
