//! GIF images, with their frames.

use crate::bitmap::Image;
use crate::codec::room;
use crate::properties::{LONG, Property, SHORT};
use crate::surface::ARGB;
use crate::{Failure, Result};
use alloc::vec::Vec;
use weezl::BitOrder;

struct Frame<'a> {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    colors: &'a [[u8; 3]],
    transparent: Option<u8>,
    /// What to do with it before drawing the next one.
    disposal: u8,
    /// Hundredths of a second.
    delay: u16,
    is_interlaced: bool,
    code_size: u8,
    /// The blocks the data comes in, each one preceded by its size.
    data: &'a [u8],
}

pub struct File<'a> {
    width: usize,
    height: usize,
    frames: Vec<Frame<'a>>,
    /// How many times it repeats; 0, forever.
    repeats: u16,
}

/// Reads from start to end.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn half(&mut self) -> Option<usize> {
        Some(u16::from_le_bytes(*self.take(2)?.first_chunk()?) as usize)
    }

    /// A list of colors, if the bits say there is one.
    fn colors(&mut self, flags: u8) -> Option<&'a [[u8; 3]]> {
        if flags & 0x80 == 0 {
            return Some(&[]);
        }
        Some(self.take(3 << ((flags & 7) + 1))?.as_chunks().0)
    }

    /// Blocks up to an empty one. It gives them all together, with their sizes.
    fn blocks(&mut self) -> &'a [u8] {
        let start = self.0;
        while let Some(size) = self.byte() {
            if size == 0 || self.take(size as usize).is_none() {
                break;
            }
        }
        &start[..start.len() - self.0.len()]
    }
}

/// What some blocks contain, without their sizes.
fn joined(mut blocks: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity(blocks.len());
    while let Some((&size, rest)) = blocks.split_first() {
        let (part, rest) = rest.split_at(rest.len().min(size as usize));
        data.extend_from_slice(part);
        blocks = rest;
    }
    data
}

impl<'a> File<'a> {
    pub fn new(data: &'a [u8]) -> Option<Self> {
        const EXTENSION: u8 = 0x21;
        const IMAGE: u8 = 0x2C;
        const CONTROL: u8 = 0xF9;
        const APPLICATION: u8 = 0xFF;
        let mut reader = Reader(data);
        if !reader.take(6)?.starts_with(b"GIF8") {
            return None;
        }
        let (width, height) = (reader.half()?, reader.half()?);
        let flags = reader.byte()?;
        reader.take(2)?;
        let shared = reader.colors(flags)?;
        let mut file = Self {
            width,
            height,
            frames: Vec::new(),
            repeats: 1,
        };
        let mut control = (0, 0, None);
        // If it comes truncated, it is left with whatever frames there are.
        loop {
            match reader.byte() {
                Some(EXTENSION) => {
                    let kind = reader.byte();
                    let blocks = reader.blocks();
                    match (kind, blocks) {
                        (Some(CONTROL), &[4, flags, low, high, index, ..]) => {
                            let transparent = (flags & 1 != 0).then_some(index);
                            let delay = u16::from_le_bytes([low, high]);
                            control = (flags >> 2 & 7, delay, transparent);
                        }
                        (Some(APPLICATION), &[11, ref rest @ ..])
                            if rest.starts_with(b"NETSCAPE2.0") =>
                        {
                            if let Some(&[3, 1, low, high]) = rest.get(11..15) {
                                file.repeats = u16::from_le_bytes([low, high]);
                            }
                        }
                        _ => {}
                    }
                }
                Some(IMAGE) => {
                    let Some(frame) = Self::frame(&mut reader, shared, control) else {
                        break;
                    };
                    file.frames.push(frame);
                    control = (0, 0, None);
                }
                _ => break,
            }
        }
        (!file.frames.is_empty() && width > 0 && height > 0).then_some(file)
    }

    fn frame(
        reader: &mut Reader<'a>,
        shared: &'a [[u8; 3]],
        (disposal, delay, transparent): (u8, u16, Option<u8>),
    ) -> Option<Frame<'a>> {
        let (left, top) = (reader.half()?, reader.half()?);
        let (width, height) = (reader.half()?, reader.half()?);
        let flags = reader.byte()?;
        let own = reader.colors(flags)?;
        let code_size = reader.byte()?;
        if !(1..=11).contains(&code_size) {
            return None;
        }
        Some(Frame {
            left,
            top,
            width,
            height,
            colors: if own.is_empty() { shared } else { own },
            transparent,
            disposal,
            delay,
            is_interlaced: flags & 0x40 != 0,
            code_size,
            data: reader.blocks(),
        })
    }

    pub fn count(&self) -> u32 {
        self.frames.len() as u32
    }

    /// A frame as it is seen: on top of what the previous ones leave.
    pub fn decode(&self, index: u32) -> Result<Image> {
        const CLEAR: u8 = 2;
        const GO_BACK: u8 = 3;
        let frames = self.frames.get(..=index as usize).ok_or(Failure::Win32)?;
        let mut canvas = room(self.width * self.height)?;
        for (at, frame) in frames.iter().enumerate() {
            let is_last = at == index as usize;
            let before = (frame.disposal == GO_BACK && !is_last).then(|| canvas.clone());
            self.draw(frame, &mut canvas);
            if let Some(before) = before {
                canvas = before;
            } else if frame.disposal == CLEAR && !is_last {
                self.each_row(frame, |_, place| canvas[place].fill(0));
            }
        }
        let (width, height) = (self.width as i32, self.height as i32);
        let mut image = Image::from_colors(width, height, ARGB, &canvas)?;
        image.properties = self.properties();
        Ok(image)
    }

    /// The place of each row of a frame in the image, without what falls outside.
    fn each_row(&self, frame: &Frame, mut done: impl FnMut(usize, core::ops::Range<usize>)) {
        let left = frame.left.min(self.width);
        let right = (frame.left + frame.width).min(self.width);
        for row in 0..frame.height.min(self.height.saturating_sub(frame.top)) {
            let start = (frame.top + row) * self.width;
            done(row, start + left..start + right);
        }
    }

    fn draw(&self, frame: &Frame, canvas: &mut [u32]) {
        let mut indexes = Vec::new();
        let mut decoder = weezl::decode::Decoder::new(BitOrder::Lsb, frame.code_size);
        let data = joined(frame.data);
        // What could be read is valid, even if it ends badly.
        let _ = decoder.into_vec(&mut indexes).decode_all(&data).status;
        // If interlaced, one row out of every eight comes first.
        let mut order: Vec<usize> = Vec::new();
        if frame.is_interlaced {
            for (first, step) in [(0, 8), (4, 8), (2, 4), (1, 2)] {
                order.extend((first..frame.height).step_by(step));
            }
        }
        let mut rows: Vec<&[u8]> = alloc::vec![&[]; frame.height];
        for (at, row) in indexes
            .chunks(frame.width.max(1))
            .take(frame.height)
            .enumerate()
        {
            rows[order.get(at).copied().unwrap_or(at)] = row;
        }
        self.each_row(frame, |row, place| {
            for (pixel, &index) in canvas[place].iter_mut().zip(rows[row]) {
                if frame.transparent != Some(index) {
                    let [r, g, b] = frame
                        .colors
                        .get(index as usize)
                        .copied()
                        .unwrap_or_default();
                    *pixel = u32::from_be_bytes([255, r, g, b]);
                }
            }
        });
    }

    /// How long each frame lasts and how many times they repeat.
    fn properties(&self) -> Vec<Property> {
        const FRAME_DELAY: u32 = 0x5100;
        const LOOP_COUNT: u32 = 0x5101;
        let delays = self.frames.iter().map(|frame| frame.delay as u32);
        alloc::vec![
            Property {
                id: FRAME_DELAY,
                kind: LONG,
                value: delays.flat_map(u32::to_le_bytes).collect(),
            },
            Property {
                id: LOOP_COUNT,
                kind: SHORT,
                value: self.repeats.to_le_bytes().to_vec(),
            },
        ]
    }
}
