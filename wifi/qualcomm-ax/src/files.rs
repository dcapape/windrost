//! The file with what is known of each board.

use crate::pci::Family;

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

/// What there is for a name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum About {
    Board = 0,
    /// The rules of the countries that go with it.
    Rules = 1,
}

/// What there is for something that has that name. `Err` if the file is cut.
pub fn find<'a>(
    file: &'a [u8],
    family: Family,
    about: About,
    name: &[u8],
) -> Result<Option<&'a [u8]>, ()> {
    let start: &[u8] = match family {
        Family::Qca6390 | Family::Wcn6855 => b"QCA-ATH11K-BOARD\0",
        Family::Wcn7850 => b"QCA-ATH12K-BOARD\0",
    };
    const REST: usize = 20;
    const NAME: u32 = 0;
    const DATA: u32 = 1;
    if !file.starts_with(start) {
        return Err(());
    }
    for thing in Things(file.get(REST..).ok_or(())?) {
        let (kind, body) = thing?;
        if kind != about as u32 {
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
