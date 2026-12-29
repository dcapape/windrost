//! GIF images, with their frames.

use crate::bitmap::Image;
use crate::codec::room;
use crate::properties::{BYTE, LONG, Property, SHORT};
use crate::surface::{ARGB, BIT_8, is_indexed};
use crate::{Failure, Result, convert, decode};
use alloc::vec::Vec;
use weezl::BitOrder;

/// `PropertyTagFrameDelay` and the ones that follow.
const FRAME_DELAY: u32 = 0x5100;
const LOOP_COUNT: u32 = 0x5101;
const PALETTE: u32 = 0x5102;
const BACKGROUND: u32 = 0x5103;
const TRANSPARENT: u32 = 0x5104;

/// Bits of the numbers of the colors when writing.
const CODE_SIZE: u8 = 8;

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
    /// It says how many times.
    has_repeats: bool,
    /// Those that all share, and which one is behind.
    colors: &'a [[u8; 3]],
    background: u8,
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
        let background = reader.byte()?;
        reader.byte()?;
        let shared = reader.colors(flags)?;
        let mut file = Self {
            width,
            height,
            frames: Vec::new(),
            repeats: 1,
            has_repeats: false,
            colors: shared,
            background,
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
                                file.has_repeats = true;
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

    /// Its frames are pieces of the same image: nothing says that they follow one another in time.
    fn is_still(&self) -> bool {
        !self.has_repeats && self.frames.iter().all(|frame| frame.delay == 0)
    }

    pub fn count(&self) -> u32 {
        if self.is_still() {
            1
        } else {
            self.frames.len() as u32
        }
    }

    /// The only frame, if it covers the whole image: it keeps its palette.
    fn alone(&self) -> Result<Option<Image>> {
        let [frame] = &self.frames[..] else {
            return Ok(None);
        };
        let is_whole = (frame.left, frame.top) == (0, 0)
            && frame.width >= self.width
            && frame.height >= self.height;
        if !is_whole || frame.colors.is_empty() {
            return Ok(None);
        }
        let mut image = Image::new(self.width as i32, self.height as i32, BIT_8)?;
        image.palette = frame
            .colors
            .iter()
            .map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b]))
            .collect();
        if let Some(clear) = frame.transparent
            && let Some(color) = image.palette.get_mut(clear as usize)
        {
            *color &= 0xFF_FFFF;
        }
        self.read(frame, |row, _, indexes| {
            for (x, &index) in indexes.iter().take(self.width).enumerate() {
                image.set_index(x as i32, row as i32, index);
            }
        });
        Ok(Some(image))
    }

    /// A frame as it is seen: on top of what the previous ones leave.
    pub fn decode(&self, index: u32) -> Result<Image> {
        const CLEAR: u8 = 2;
        const GO_BACK: u8 = 3;
        if let (0, Some(mut image)) = (index, self.alone()?) {
            image.properties = self.properties();
            image.flags = Some(decode::flags(&image, false, true));
            return Ok(image);
        }
        let index = match self.is_still() {
            true if index == 0 => self.frames.len() as u32 - 1,
            true => return Err(Failure::Win32),
            false => index,
        };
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
        // It is only said to be transparent if the first frame is.
        let is_clear = self.frames[0].transparent.is_some();
        let mut flags = decode::flags(&image, false, true);
        if !is_clear {
            flags &= !decode::ALPHA;
        }
        image.flags = Some(flags);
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

    /// Gives the colors of each row: which one it is, its place in the image and their numbers.
    fn read(&self, frame: &Frame, mut done: impl FnMut(usize, core::ops::Range<usize>, &[u8])) {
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
        self.each_row(frame, |row, place| done(row, place, rows[row]));
    }

    fn draw(&self, frame: &Frame, canvas: &mut [u32]) {
        self.read(frame, |_, place, indexes| {
            for (pixel, &index) in canvas[place].iter_mut().zip(indexes) {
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
        let delays = self.frames.iter().map(|frame| frame.delay as u32);
        let mut properties = alloc::vec![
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
        ];
        if !self.colors.is_empty() {
            properties.push(Property {
                id: PALETTE,
                kind: BYTE,
                value: self.colors.concat(),
            });
        }
        properties.push(Property {
            id: BACKGROUND,
            kind: BYTE,
            value: [self.background].to_vec(),
        });
        if let Some(clear) = self.frames[0].transparent {
            properties.push(Property {
                id: TRANSPARENT,
                kind: BYTE,
                value: [clear].to_vec(),
            });
        }
        properties
    }
}

/// A file to which frames are added.
pub struct Writer {
    frames: Vec<Written>,
    /// Hundredths of a second that each one lasts, if the first image says so.
    delays: Vec<u16>,
    repeats: Option<u16>,
}

struct Written {
    width: u16,
    height: u16,
    palette: Vec<u32>,
    /// Already compressed.
    data: Vec<u8>,
}

impl Writer {
    pub fn new(properties: &[Property]) -> Self {
        let value = |id: u32| {
            let found = properties.iter().find(|property| property.id == id);
            found.map_or(&[][..], |property| &property.value)
        };
        let words = value(FRAME_DELAY).as_chunks::<4>().0;
        let first = value(LOOP_COUNT).first_chunk();
        Self {
            frames: Vec::new(),
            delays: words
                .iter()
                .map(|&word| u32::from_le_bytes(word) as u16)
                .collect(),
            repeats: first.map(|&bytes| u16::from_le_bytes(bytes)),
        }
    }

    pub fn add(&mut self, image: &Image) -> Result {
        let side = |side: i32| u16::try_from(side).map_err(|_| Failure::InvalidParameter);
        let (width, height) = (side(image.width)?, side(image.height)?);
        let reduced = match is_indexed(image.format) {
            true => None,
            false => Some(convert::reduce(image, BIT_8)?),
        };
        let image = reduced.as_ref().unwrap_or(image);
        let indexes: Vec<u8> = (0..image.height).flat_map(|y| image.indexes(y)).collect();
        let mut encoder = weezl::encode::Encoder::new(BitOrder::Lsb, CODE_SIZE);
        self.frames.push(Written {
            width,
            height,
            palette: image.palette.clone(),
            data: encoder.encode(&indexes).map_err(|_| Failure::Generic)?,
        });
        Ok(())
    }

    pub fn file(&self) -> Vec<u8> {
        /// There is a list of 256 colors.
        const COLORS: u8 = 0x87;
        let list = |palette: &[u32]| -> Vec<u8> {
            let color = |at: usize| {
                let [_, r, g, b] = palette.get(at).copied().unwrap_or(0).to_be_bytes();
                [r, g, b]
            };
            (0..256).flat_map(color).collect()
        };
        let mut file = b"GIF89a".to_vec();
        let most = |side: fn(&Written) -> u16| self.frames.iter().map(side).max().unwrap_or(1);
        file.extend_from_slice(&most(|frame| frame.width).to_le_bytes());
        file.extend_from_slice(&most(|frame| frame.height).to_le_bytes());
        file.extend_from_slice(&[COLORS | 0x70, 0, 0]);
        let shared = self.frames.first().map_or(&[][..], |frame| &frame.palette);
        file.extend_from_slice(&list(shared));
        if let Some(repeats) = self.repeats.filter(|&count| count != 1) {
            file.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01");
            file.extend_from_slice(&repeats.to_le_bytes());
            file.push(0);
        }
        for (at, frame) in self.frames.iter().enumerate() {
            let clear = frame.palette.iter().position(|color| color >> 24 == 0);
            // One that is cut out does not leave the previous one behind it.
            let is_loose = clear.is_some() && self.frames.len() > 1;
            let flags = (is_loose as u8) << 3 | clear.is_some() as u8;
            let delay = self
                .delays
                .get(at)
                .or(self.delays.last())
                .copied()
                .unwrap_or(0);
            file.extend_from_slice(&[0x21, 0xF9, 4, flags]);
            file.extend_from_slice(&delay.to_le_bytes());
            file.extend_from_slice(&[clear.unwrap_or(0) as u8, 0]);
            file.extend_from_slice(&[0x2C, 0, 0, 0, 0]);
            file.extend_from_slice(&frame.width.to_le_bytes());
            file.extend_from_slice(&frame.height.to_le_bytes());
            match frame.palette == shared {
                true => file.push(0),
                false => {
                    file.push(COLORS);
                    file.extend_from_slice(&list(&frame.palette));
                }
            }
            file.push(CODE_SIZE);
            for block in frame.data.chunks(255) {
                file.push(block.len() as u8);
                file.extend_from_slice(block);
            }
            file.push(0);
        }
        file.push(0x3B);
        file
    }
}
