//! LZO1X, as the documentation of Linux describes it (`Documentation/staging/lzo.rst`).

use super::Output;
use alloc::vec::Vec;

struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> Option<usize> {
        let (&byte, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(byte.into())
    }

    fn pair(&mut self) -> Option<usize> {
        Some(self.byte()? | self.byte()? << 8)
    }

    /// A length, which goes on in the following bytes if it is zero.
    fn length(&mut self, short: usize, most: usize) -> Option<usize> {
        if short != 0 {
            return Some(short);
        }
        let mut length = most;
        loop {
            match self.byte()? {
                0 => length = length.checked_add(255)?,
                last => return length.checked_add(last),
            }
        }
    }

    fn copy(&mut self, out: &mut Output, count: usize) -> Option<()> {
        let (bytes, rest) = self.0.split_at_checked(count)?;
        out.extend(bytes);
        self.0 = rest;
        Some(())
    }
}

pub fn lzo(data: &[u8], most: usize) -> Option<Vec<u8>> {
    /// What came before was a long piece without repetitions.
    const LONG: usize = 4;
    let mut input = Input(data);
    let mut out = Output::new(most)?;
    // How many bytes were copied after the last repetition.
    let mut state = 0;
    if let Some(&first @ 18..) = data.first() {
        input.byte();
        let count = usize::from(first) - 17;
        input.copy(&mut out, count)?;
        state = count.min(LONG);
    }
    loop {
        let code = input.byte()?;
        let (distance, count, next) = match code {
            0..16 if state == 0 => {
                let count = input.length(code, 15)? + 3;
                input.copy(&mut out, count)?;
                state = LONG;
                continue;
            }
            0..16 => {
                let distance = (input.byte()? << 2) + (code >> 2);
                match state {
                    LONG => (distance + 2049, 3, code),
                    _ => (distance + 1, 2, code),
                }
            }
            16..32 => {
                let count = input.length(code & 7, 7)? + 2;
                let pair = input.pair()?;
                let distance = ((code & 8) << 11) + (pair >> 2);
                if distance == 0 {
                    return Some(out.data);
                }
                (distance + 16384, count, pair)
            }
            32..64 => {
                let count = input.length(code & 31, 31)? + 2;
                let pair = input.pair()?;
                ((pair >> 2) + 1, count, pair)
            }
            _ => {
                let count = match code {
                    64..128 => 3 + (code >> 5 & 1),
                    _ => 5 + (code >> 5 & 3),
                };
                let distance = (input.byte()? << 3) + (code >> 2 & 7) + 1;
                (distance, count, code)
            }
        };
        out.repeat(distance, count)?;
        state = next & 3;
        input.copy(&mut out, state)?;
    }
}
