//! The compact form of the C++ exception tables, which current compilers use: `__CxxFrameHandler4`.
//!
//! They say the same as the others, but with numbers of variable length, one after the other. Each
//! `catch` has its own tables, with its own states.

use crate::cxx::{Catch, Try};

/// Reads numbers in a row.
#[derive(Clone, Copy, PartialEq)]
pub struct Reader(*const u8);

impl Reader {
    unsafe fn byte(&mut self) -> u8 {
        unsafe {
            let byte = *self.0;
            self.0 = self.0.add(1);
            byte
        }
    }

    unsafe fn whole(&mut self) -> i32 {
        unsafe {
            let value = self.0.cast::<i32>().read_unaligned();
            self.0 = self.0.add(4);
            value
        }
    }

    /// The low bits of the first byte say how many it takes: from one to five.
    unsafe fn number(&mut self) -> u32 {
        unsafe {
            let first = *self.0;
            let length = (first.trailing_ones() as usize).min(4) + 1;
            if length == 5 {
                self.0 = self.0.add(1);
                return self.whole() as u32;
            }
            let mut bytes = [0; 4];
            for byte in &mut bytes[..length] {
                *byte = self.byte();
            }
            u32::from_le_bytes(bytes) >> length
        }
    }
}

mod header {
    pub const CATCH: u8 = 1;
    /// The function is split in pieces that are not together.
    pub const SEPARATED: u8 = 2;
    pub const PROFILE: u8 = 4;
    pub const UNWIND: u8 = 8;
    pub const TRIES: u8 = 0x10;
    pub const ONLY_CXX: u8 = 0x20;
    pub const NOEXCEPT: u8 = 0x40;
}

/// What has to be done on leaving a state.
pub enum Action {
    Nothing,
    /// Run a piece of the function.
    Run(u64),
    /// Call a destructor with an object of the frame, or with the one a pointer there says.
    Destroy {
        code: u64,
        object: u32,
        pointer: bool,
    },
}

/// Main table of a function.
#[derive(Clone, Copy)]
pub struct Compact {
    image: u64,
    header: u8,
    unwind: Option<Reader>,
    tries: Option<Reader>,
    ranges: Reader,
    /// Where the frame of a `catch` stores that of its function.
    parent: u32,
}

impl Compact {
    pub unsafe fn new(image: u64, table: u32) -> Self {
        unsafe {
            let at = |offset: i32| Reader((image + offset as u32 as u64) as *const u8);
            let mut reader = at(table as i32);
            let header = reader.byte();
            if header & header::PROFILE != 0 {
                reader.number();
            }
            let mut optional = |bit: u8| (header & bit != 0).then(|| at(reader.whole()));
            let unwind = optional(header::UNWIND);
            let tries = optional(header::TRIES);
            let ranges = at(reader.whole());
            let parent = if header & header::CATCH != 0 {
                reader.number()
            } else {
                0
            };
            Self {
                image,
                header,
                unwind,
                tries,
                ranges,
                parent,
            }
        }
    }

    pub fn only_cxx(&self) -> bool {
        self.header & header::ONLY_CXX != 0
    }

    pub fn noexcept(&self) -> bool {
        self.header & header::NOEXCEPT != 0
    }

    /// Frame of the function: that of a `catch` is not the one its code uses.
    pub unsafe fn function(&self, frame: u64) -> u64 {
        if self.header & header::CATCH != 0 {
            unsafe { *((frame + self.parent as u64) as *const u64) }
        } else {
            frame
        }
    }

    /// State at an address, `pc`, of the piece of function that starts at `begin`.
    pub unsafe fn state(&self, begin: u32, pc: u32) -> i32 {
        unsafe {
            let mut ranges = self.ranges;
            if self.header & header::SEPARATED != 0 {
                let pieces = ranges.number();
                let piece = (0..pieces)
                    .map(|_| (ranges.whole() as u32, ranges.whole()))
                    .find(|piece| piece.0 == begin);
                let Some((_, table)) = piece else {
                    return -1;
                };
                ranges = Reader((self.image + table as u32 as u64) as *const u8);
            }
            let (mut start, mut state) = (begin, -1);
            for _ in 0..ranges.number() {
                start += ranges.number();
                if start > pc {
                    break;
                }
                state = ranges.number() as i32 - 1;
            }
            state
        }
    }

    /// An entry of the unwind table: how far back the next one is, and what to do.
    unsafe fn step(reader: &mut Reader, image: u64) -> (u32, Action) {
        unsafe {
            let first = reader.number();
            let action = match first & 3 {
                0 => Action::Nothing,
                3 => Action::Run(image + reader.whole() as u32 as u64),
                kind => Action::Destroy {
                    code: image + reader.whole() as u32 as u64,
                    object: reader.number(),
                    pointer: kind == 2,
                },
            };
            (first >> 2, action)
        }
    }

    /// On leaving a state: which one to move to and what to do.
    pub unsafe fn next(&self, state: i32) -> (i32, Action) {
        let Some(mut reader) = self.unwind else {
            return (-1, Action::Nothing);
        };
        unsafe {
            let count = reader.number() as i32;
            if state < 0 || state >= count {
                return (-1, Action::Nothing);
            }
            let first = reader;
            for _ in 0..state {
                Self::step(&mut reader, self.image);
            }
            let here = reader;
            let (back, action) = Self::step(&mut reader, self.image);
            let target = here.0.wrapping_sub(back as usize);
            // The states are the places in the table; before the first one there is none.
            let mut reader = first;
            let mut to = -1;
            for index in 0..state {
                if reader.0 == target {
                    to = index;
                    break;
                }
                Self::step(&mut reader, self.image);
            }
            (to, action)
        }
    }

    pub unsafe fn tries(&self) -> impl Iterator<Item = Try> + use<> {
        let mut reader = self.tries;
        let mut left = reader
            .as_mut()
            .map_or(0, |reader| unsafe { reader.number() });
        core::iter::from_fn(move || {
            left = left.checked_sub(1)?;
            let reader = reader.as_mut()?;
            // SAFETY: the table has as many as it says.
            unsafe {
                Some(Try {
                    low: reader.number() as i32,
                    high: reader.number() as i32,
                    catch_high: reader.number() as i32,
                    catch_count: 0,
                    catches: reader.whole() as u32,
                })
            }
        })
    }

    /// The `catch` blocks of a `try` of the piece of function that starts at `begin`.
    pub unsafe fn catches(&self, block: &Try, begin: u32) -> impl Iterator<Item = Catch> + use<> {
        let image = self.image;
        let mut reader = Reader((image + block.catches as u64) as *const u8);
        let mut left = if block.catches == 0 {
            0
        } else {
            unsafe { reader.number() }
        };
        core::iter::from_fn(move || {
            left = left.checked_sub(1)?;
            // SAFETY: the table has as many as it says.
            unsafe {
                let header = reader.byte();
                let mut has = |bit: u8, read: unsafe fn(&mut Reader) -> u32| {
                    if header & bit != 0 {
                        read(&mut reader)
                    } else {
                        0
                    }
                };
                let whole: unsafe fn(&mut Reader) -> u32 = |reader| reader.whole() as u32;
                let number: unsafe fn(&mut Reader) -> u32 = |reader| reader.number();
                let flags = has(1, number);
                let kind = has(2, whole);
                let object = has(4, number) as i32;
                let code = reader.whole() as u32;
                let mut goes_on = [0; 2];
                for place in goes_on.iter_mut().take((header >> 4 & 3) as usize) {
                    *place = image
                        + if header & 8 != 0 {
                            reader.whole() as u32
                        } else {
                            begin + reader.number()
                        } as u64;
                }
                Some(Catch {
                    flags,
                    kind,
                    object,
                    code,
                    parent: 0,
                    goes_on,
                })
            }
        })
    }
}
