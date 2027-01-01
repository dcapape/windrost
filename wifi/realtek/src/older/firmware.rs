//! How its program is given to it: whole, in pages that are written where its registers are, while its
//! processor is stopped.

use crate::chip::Chip;
use crate::link::Link;
use crate::{Failure, Model, Result};

const PROGRAM: u16 = 0x80;
const FUNCTIONS: u16 = 0x02;
const LOCK: u16 = 0x1C;
/// Where a page is seen, and which one is.
const PAGE_AT: u16 = 0x1000;
const PAGE: usize = 0x1000;
const WHICH: u32 = 0b111 << 16;
const HEADER: usize = 32;

/// Bits of the register of its program.
mod state {
    pub const LOADS: u8 = 1 << 0;
    pub const IS_READY: u32 = 1 << 1;
    pub const SUM: u8 = 1 << 2;
    pub const HAS_BEGUN: u32 = 1 << 6;
    pub const IS_ITS_OWN: u32 = 1 << 7;
    pub const FROM_INSIDE: u32 = 1 << 19;
}

/// The program, once the file has been checked.
pub(crate) fn read<E>(model: Model, file: &[u8]) -> Result<&[u8], E> {
    /// The pages that can be chosen.
    const MOST: usize = 8 * PAGE;
    let (header, program) = file.split_first_chunk::<HEADER>().ok_or(Failure::File)?;
    let half = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let kind = match model {
        Model::Rtl8812a => 0x9500,
        Model::Rtl8723d => 0x23D0,
        _ => 0x2100,
    };
    let is_right = half(0) & 0xFFF0 == kind
        && usize::from(half(0x0C)) == program.len()
        && (1..=MOST).contains(&program.len());
    match is_right {
        true => Ok(program),
        false => Err(Failure::File),
    }
}

impl<L: Link> Chip<L> {
    /// Its processor stops and begins again.
    fn think_again(&mut self) -> Result<(), L::Error> {
        const THINKS: u8 = 1 << 2;
        const IS_REACHED: u8 = 1 << 0;
        self.link.change_byte(FUNCTIONS + 1, THINKS, 0)?;
        self.link.change_byte(LOCK + 1, IS_REACHED, 0)?;
        self.link.change_byte(LOCK + 1, 0, IS_REACHED)?;
        self.link.change_byte(FUNCTIONS + 1, 0, THINKS)
    }

    pub(crate) fn load_older(&mut self, program: &[u8]) -> Result<(), L::Error> {
        const TRIES: u32 = 10;
        const EACH: u64 = 20;
        self.think_again()?;
        self.link.change_byte(PROGRAM, 0, state::LOADS)?;
        for _ in 0..TRIES {
            if self.link.read_byte(PROGRAM)? & state::LOADS != 0 {
                break;
            }
            self.link.change_byte(PROGRAM, 0, state::LOADS)?;
            self.link.sleep(EACH);
        }
        self.link.change(PROGRAM, state::FROM_INSIDE, 0)?;
        let result = self.load_pages(program);
        self.link.change_byte(PROGRAM, state::LOADS, 0)?;
        result?;

        const IS_WORKING: u32 =
            state::IS_READY | state::SUM as u32 | state::HAS_BEGUN | state::IS_ITS_OWN;
        self.link
            .change(PROGRAM, state::HAS_BEGUN, state::IS_READY)?;
        self.think_again()?;
        self.link
            .until(PROGRAM, IS_WORKING, IS_WORKING, EACH * u64::from(TRIES))?;
        self.link.restart()?;
        self.forget_orders();
        Ok(())
    }

    fn load_pages(&mut self, program: &[u8]) -> Result<(), L::Error> {
        // Writing it there makes it add everything up again.
        self.link.change_byte(PROGRAM, 0, state::SUM)?;
        for (which, page) in (0..).zip(program.chunks(PAGE)) {
            self.link.put(PROGRAM, WHICH, which)?;
            self.link.write_page(PAGE_AT, page)?;
        }
        const PATIENCE: u64 = 20;
        match self
            .link
            .until_byte(PROGRAM, state::SUM, state::SUM, PATIENCE)
        {
            Err(Failure::Silent) => Err(Failure::Refused),
            result => result,
        }
    }
}
