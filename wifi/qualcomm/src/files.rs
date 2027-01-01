//! The files: the program of the chip, and what is known of each board.

/// A list of things, each one with its kind and its size before it, and padded to four bytes.
struct Things<'a>(&'a [u8]);

impl<'a> Iterator for Things<'a> {
    /// `Err` if it is cut.
    type Item = Result<(u32, &'a [u8]), ()>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let whole = core::mem::take(&mut self.0);
        let Some((&start, rest)) = whole.split_first_chunk::<8>() else {
            return Some(Err(()));
        };
        let [kind, size] = [0, 4].map(|at| word(&start, at).unwrap_or(0));
        let Some(body) = rest.get(..size as usize) else {
            return Some(Err(()));
        };
        self.0 = rest.get(body.len().next_multiple_of(4)..).unwrap_or(&[]);
        Some(Ok((kind, body)))
    }
}

pub fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*four))
}

/// How the program is talked to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dialect {
    /// The one of the QCA6174: everything has its size before it.
    Tagged,
    /// The one of the QCA988X, version 10.2.4.
    Plain,
}

pub mod feature {
    /// What is received that is not data has more about its signal.
    pub const LONG_MANAGEMENT: u32 = 1 << 0;
    /// What the first program says of the board does not matter.
    pub const IGNORES_FIRST: u32 = 1 << 7;
    pub const KEEPS_CLOCK: u32 = 1 << 9;
    /// It protects what is not data.
    pub const PROTECTS_ORDERS: u32 = 1 << 12;
}

/// The program of the chip.
#[derive(Clone, Copy)]
pub struct Program<'a> {
    pub features: u32,
    pub dialect: Dialect,
    /// The first one, that reads what was recorded in the chip when it was made.
    pub first: &'a [u8],
    pub code: &'a [u8],
}

impl<'a> Program<'a> {
    pub fn read(file: &'a [u8]) -> Option<Self> {
        const START: &[u8] = b"QCA-ATH10K\0";
        const REST: usize = 12;
        const FEATURES: u32 = 2;
        const CODE: u32 = 3;
        const FIRST: u32 = 4;
        const DIALECT: u32 = 5;
        /// Code that is left in the memory of the computer, which none of these has.
        const LEFT_OUTSIDE: u32 = 7;
        const PLAIN: u32 = 5;
        const TAGGED: u32 = 4;
        if !file.starts_with(START) {
            return None;
        }
        let (mut features, mut dialect) = (0, None);
        let (mut first, mut code): (&[u8], &[u8]) = (&[], &[]);
        for thing in Things(file.get(REST..)?) {
            let (kind, body) = thing.ok()?;
            match kind {
                FEATURES => {
                    let bytes = body.iter().take(4).rev();
                    features = bytes.fold(0, |all, &byte| all << 8 | u32::from(byte));
                }
                CODE => code = body,
                FIRST => first = body,
                DIALECT => {
                    dialect = match word(body, 0)? {
                        TAGGED => Some(Dialect::Tagged),
                        PLAIN => Some(Dialect::Plain),
                        _ => return None,
                    }
                }
                LEFT_OUTSIDE => return None,
                _ => {}
            }
        }
        if code.is_empty() || first.is_empty() {
            return None;
        }
        Some(Self {
            features,
            dialect: dialect?,
            first,
            code,
        })
    }
}

/// What is known of the board that has that name. `Err` if the file is cut.
pub fn board<'a>(file: &'a [u8], name: &[u8]) -> Result<Option<&'a [u8]>, ()> {
    const START: &[u8] = b"QCA-ATH10K-BOARD\0";
    const REST: usize = 20;
    const BOARD: u32 = 0;
    const NAME: u32 = 0;
    const DATA: u32 = 1;
    if !file.starts_with(START) {
        return Err(());
    }
    for thing in Things(file.get(REST..).ok_or(())?) {
        let (kind, body) = thing?;
        if kind != BOARD {
            continue;
        }
        // Several names may go before what is of all of them.
        let mut is_it = false;
        for part in Things(body) {
            match part? {
                (NAME, one) => is_it |= one == name,
                (DATA, data) if is_it => return Ok(Some(data)),
                _ => {}
            }
        }
    }
    Ok(None)
}
