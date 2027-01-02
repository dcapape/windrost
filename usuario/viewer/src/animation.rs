//! The frames of a GIF or of a PNG with movement (APNG). Each one is given as a file of its own, that
//! the codecs of the system know how to open: GDI+ does not know that a PNG can move, and of a GIF it
//! draws all the previous frames again for each one. Here they are only put one on top of another.

use crate::scale::over;

/// What is done with a frame before the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    Keep,
    Clear,
    GoBack,
}

pub struct Frame {
    /// A whole file, with only this frame.
    pub file: Vec<u8>,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    pub milliseconds: u32,
    after: After,
    /// It takes the place of what there was, instead of going on top.
    replaces: bool,
}

pub struct Animation {
    pub width: usize,
    pub height: usize,
    pub frames: Vec<Frame>,
    /// How many times it is seen, or zero if it has no end.
    pub times: u32,
}

/// More than this is not a picture.
const MOST_PIXELS: usize = 1 << 28;

impl Animation {
    /// `None` if it does not move.
    pub fn open(data: &[u8]) -> Option<Self> {
        let found = if data.starts_with(b"GIF8") {
            read_gif(data)
        } else {
            read_png(data)
        }?;
        let pixels = found.width.checked_mul(found.height)?;
        let is_good = found.frames.len() > 1 && (1..=MOST_PIXELS).contains(&pixels);
        is_good.then_some(found)
    }
}

/// Where the frames are put one on top of another.
pub struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

impl Canvas {
    pub fn new(animation: &Animation) -> Self {
        let (width, height) = (animation.width, animation.height);
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    /// The places of the rows of a frame, here and in it.
    fn each_row(&mut self, frame: &Frame, mut change: impl FnMut(&mut [u32], usize)) {
        let left = frame.left.min(self.width);
        let right = (frame.left + frame.width).min(self.width);
        for row in 0..frame.height.min(self.height.saturating_sub(frame.top)) {
            let start = (frame.top + row) * self.width;
            change(&mut self.pixels[start + left..start + right], row);
        }
    }

    /// Adds a frame, whose pixels are those that come out of its file, and gives what is seen.
    pub fn add(&mut self, frame: &Frame, width: usize, pixels: &[u32]) -> Vec<u32> {
        let before = (frame.after == After::GoBack).then(|| self.pixels.clone());
        self.each_row(frame, |target, row| {
            let source = pixels.get(row * width..).unwrap_or_default();
            for (target, &color) in target.iter_mut().zip(source.iter().take(width)) {
                *target = if frame.replaces {
                    color
                } else {
                    over(*target, color)
                };
            }
        });
        let seen = self.pixels.clone();
        match (frame.after, before) {
            (After::GoBack, Some(before)) => self.pixels = before,
            (After::Clear, _) => self.each_row(frame, |target, _| target.fill(0)),
            _ => {}
        }
        seen
    }
}

/// What is left to read of a file.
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

    /// The pieces that follow, with their sizes, up to the empty one.
    fn blocks(&mut self) -> Option<&'a [u8]> {
        let start = self.0;
        loop {
            let size = self.byte()?;
            if size == 0 {
                return Some(&start[..start.len() - self.0.len()]);
            }
            self.take(size.into())?;
        }
    }
}

fn little(bytes: &[u8]) -> usize {
    u16::from_le_bytes([bytes[0], bytes[1]]).into()
}

// --- GIF ---

/// The size of the color table that some flags say, in bytes.
fn colors(flags: u8) -> usize {
    match flags & 0x80 {
        0 => 0,
        _ => 3 << ((flags & 7) + 1),
    }
}

fn read_gif(data: &[u8]) -> Option<Animation> {
    const EXTENSION: u8 = 0x21;
    const IMAGE: u8 = 0x2C;
    const CONTROL: u8 = 0xF9;
    const APPLICATION: u8 = 0xFF;
    let mut reader = Reader(data);
    let head = reader.take(13)?;
    let flags = head[10];
    let shared = reader.take(colors(flags))?;
    let mut animation = Animation {
        width: little(&head[6..]),
        height: little(&head[8..]),
        frames: Vec::new(),
        times: 1,
    };
    // Flags, two bytes of time and the transparent color.
    let mut control = [0; 4];
    // If it is cut, what there is until then is seen.
    while let Some(kind) = reader.byte() {
        match kind {
            EXTENSION => {
                let Some(label) = reader.byte() else { break };
                let Some(blocks) = reader.blocks() else { break };
                match label {
                    CONTROL if blocks.len() >= 5 => control.copy_from_slice(&blocks[1..5]),
                    APPLICATION => {
                        let name = blocks.get(1..12).unwrap_or_default();
                        if let (b"NETSCAPE2.0" | b"ANIMEXTS1.0", Some([3, 1, low, high])) =
                            (name, blocks.get(12..16))
                        {
                            // It says how many times it is repeated.
                            let repeats = u32::from(u16::from_le_bytes([*low, *high]));
                            animation.times = if repeats == 0 { 0 } else { repeats + 1 };
                        }
                    }
                    _ => {}
                }
            }
            IMAGE => {
                let Some(frame) = read_gif_frame(&mut reader, flags, shared, control) else {
                    break;
                };
                control = [0; 4];
                if frame.width > 0 && frame.height > 0 {
                    animation.frames.push(frame);
                }
            }
            _ => break,
        }
    }
    Some(animation)
}

fn read_gif_frame(
    reader: &mut Reader,
    shared_flags: u8,
    shared: &[u8],
    control: [u8; 4],
) -> Option<Frame> {
    /// Without a time, or with nearly none, browsers use this one.
    const USUAL: u32 = 100;
    let place = reader.take(9)?;
    let own = reader.take(colors(place[8]))?;
    let code_size = reader.byte()?;
    let blocks = reader.blocks()?;
    let (width, height) = (little(&place[4..]), little(&place[6..]));
    // As if the frame were the whole image.
    let mut file = b"GIF89a".to_vec();
    file.extend_from_slice(&place[4..8]);
    file.extend([shared_flags, 0, 0]);
    file.extend_from_slice(shared);
    file.extend([0x21, 0xF9, 4, control[0] & 1, 0, 0, control[3], 0]);
    file.extend([0x2C, 0, 0, 0, 0]);
    file.extend_from_slice(&place[4..]);
    file.extend_from_slice(own);
    file.push(code_size);
    file.extend_from_slice(blocks);
    file.push(0x3B);
    let hundredths = little(&control[1..]) as u32;
    Some(Frame {
        file,
        left: little(place),
        top: little(&place[2..]),
        width,
        height,
        milliseconds: if hundredths <= 1 {
            USUAL
        } else {
            hundredths * 10
        },
        after: match control[0] >> 2 & 7 {
            2 => After::Clear,
            3 => After::GoBack,
            _ => After::Keep,
        },
        replaces: false,
    })
}

// --- APNG ---

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

fn checksum(parts: [&[u8]; 2]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let (mut sum, mut bit) = (at as u32, 0);
            while bit < 8 {
                sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    let bytes = parts.into_iter().flatten();
    !bytes.fold(u32::MAX, |sum, &byte| {
        sum >> 8 ^ TABLE[(sum as u8 ^ byte) as usize]
    })
}

fn add_chunk(file: &mut Vec<u8>, kind: &[u8], body: &[u8]) {
    file.extend((body.len() as u32).to_be_bytes());
    file.extend_from_slice(kind);
    file.extend_from_slice(body);
    file.extend(checksum([kind, body]).to_be_bytes());
}

fn big(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
}

/// What `fcTL` says of a frame, without its file.
fn read_control(body: &[u8]) -> Option<Frame> {
    if body.len() < 26 {
        return None;
    }
    let part = |at: usize| u32::from(u16::from_be_bytes([body[at], body[at + 1]]));
    let (time, units) = (part(20), part(22));
    let milliseconds = time * 1000 / if units == 0 { 100 } else { units };
    Some(Frame {
        file: Vec::new(),
        width: big(body, 4),
        height: big(body, 8),
        left: big(body, 12),
        top: big(body, 16),
        // As fast as it can be, but without using a whole processor.
        milliseconds: milliseconds.max(10),
        after: match body[24] {
            1 => After::Clear,
            2 => After::GoBack,
            _ => After::Keep,
        },
        replaces: body[25] == 0,
    })
}

fn read_png(data: &[u8]) -> Option<Animation> {
    let mut reader = Reader(data.strip_prefix(SIGNATURE)?);
    let mut header = None;
    let mut times = None;
    // What is for all the frames, such as the colors.
    let mut shared = Vec::new();
    let mut frames: Vec<(Frame, Vec<u8>)> = Vec::new();
    // If it is cut, what there is until then is seen.
    while let Some(size) = reader.take(4) {
        let Some(kind) = reader.take(4) else { break };
        let Some(body) = reader.take(big(size, 0)) else {
            break;
        };
        let Some(_) = reader.take(4) else { break };
        match kind {
            b"IHDR" if body.len() == 13 => header = Some(body),
            b"acTL" if body.len() == 8 => times = Some(big(body, 4) as u32),
            b"fcTL" => frames.push((read_control(body)?, Vec::new())),
            // Before the first frame, it is an image for whoever does not know about movement.
            b"IDAT" => {
                times?;
                if let Some((_, pixels)) = frames.last_mut() {
                    pixels.extend_from_slice(body);
                }
            }
            b"fdAT" => {
                if let (Some((_, pixels)), Some(body)) = (frames.last_mut(), body.get(4..)) {
                    pixels.extend_from_slice(body);
                }
            }
            b"IEND" => break,
            _ if frames.iter().all(|(_, pixels)| pixels.is_empty()) => {
                add_chunk(&mut shared, kind, body);
            }
            _ => {}
        }
    }
    let (header, times) = (header?, times?);
    let (width, height) = (big(header, 0), big(header, 4));
    let is_good = |(frame, pixels): &(Frame, Vec<u8>)| {
        let fits = |start: usize, size: usize, whole: usize| size > 0 && start + size <= whole;
        !pixels.is_empty()
            && fits(frame.left, frame.width, width)
            && fits(frame.top, frame.height, height)
    };
    let whole = |(mut frame, pixels): (Frame, Vec<u8>)| {
        let sides = [frame.width, frame.height].map(|side| (side as u32).to_be_bytes());
        let header = [&sides.concat()[..], &header[8..]].concat();
        frame.file = SIGNATURE.to_vec();
        add_chunk(&mut frame.file, b"IHDR", &header);
        frame.file.extend_from_slice(&shared);
        add_chunk(&mut frame.file, b"IDAT", &pixels);
        add_chunk(&mut frame.file, b"IEND", &[]);
        frame
    };
    let frames = frames.into_iter().take_while(is_good).map(whole).collect();
    Some(Animation {
        width,
        height,
        frames,
        times,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;

    fn control(number: u32, place: [u32; 4], time: [u16; 2], after: u8, blend: u8) -> Vec<u8> {
        let mut body = number.to_be_bytes().to_vec();
        body.extend(place.into_iter().flat_map(u32::to_be_bytes));
        body.extend(time.into_iter().flat_map(u16::to_be_bytes));
        body.extend([after, blend]);
        body
    }

    fn png() -> Vec<u8> {
        let mut file = SIGNATURE.to_vec();
        add_chunk(&mut file, b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 2, 8, 3, 0, 0, 0]);
        add_chunk(&mut file, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 3]);
        add_chunk(&mut file, b"fcTL", &control(0, [4, 2, 0, 0], [1, 4], 0, 0));
        add_chunk(&mut file, b"PLTE", &[255, 0, 0]);
        add_chunk(&mut file, b"IDAT", b"first");
        add_chunk(&mut file, b"fcTL", &control(1, [1, 2, 3, 0], [5, 0], 2, 1));
        add_chunk(&mut file, b"fdAT", b"\0\0\0\x02sec");
        add_chunk(&mut file, b"fdAT", b"\0\0\0\x03ond");
        add_chunk(&mut file, b"IEND", b"");
        file
    }

    #[test]
    fn a_png_that_moves() {
        let found = Animation::open(&png()).unwrap();
        assert_eq!((found.width, found.height, found.times), (4, 2, 3));
        let times: Vec<_> = found
            .frames
            .iter()
            .map(|frame| frame.milliseconds)
            .collect();
        assert_eq!(times, [250, 50]);
        let second = &found.frames[1];
        assert_eq!(
            (second.left, second.after, second.replaces),
            (3, After::GoBack, false)
        );
        let mut wanted = SIGNATURE.to_vec();
        add_chunk(
            &mut wanted,
            b"IHDR",
            &[0, 0, 0, 1, 0, 0, 0, 2, 8, 3, 0, 0, 0],
        );
        add_chunk(&mut wanted, b"PLTE", &[255, 0, 0]);
        add_chunk(&mut wanted, b"IDAT", b"second");
        add_chunk(&mut wanted, b"IEND", b"");
        assert_eq!(second.file, wanted);
        // That of every PNG.
        assert!(wanted.ends_with(&[0xAE, 0x42, 0x60, 0x82]));
    }

    fn gif() -> Vec<u8> {
        let mut file = b"GIF89a\x04\0\x02\0\x80\0\0".to_vec();
        file.extend([255, 0, 0, 0, 0, 255]);
        file.extend(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x02\0\0");
        file.extend([0x21, 0xF9, 4, 0, 0, 0, 0, 0]);
        file.extend([0x2C, 0, 0, 0, 0, 4, 0, 2, 0, 0, 2, 1, 9, 0]);
        file.extend([0x21, 0xF9, 4, 2 << 2 | 1, 20, 0, 1, 0]);
        file.extend([
            0x2C, 1, 0, 0, 0, 2, 0, 1, 0, 0x80, 1, 2, 3, 4, 5, 6, 2, 1, 7, 0, 0x3B,
        ]);
        file
    }

    #[test]
    fn a_gif_that_moves() {
        let found = Animation::open(&gif()).unwrap();
        assert_eq!((found.width, found.height, found.times), (4, 2, 3));
        let [first, second] = &found.frames[..] else {
            panic!()
        };
        assert_eq!((first.milliseconds, second.milliseconds), (100, 200));
        assert_eq!((second.left, second.after), (1, After::Clear));
        let mut wanted = b"GIF89a\x02\0\x01\0\x80\0\0".to_vec();
        wanted.extend([255, 0, 0, 0, 0, 255]);
        wanted.extend([0x21, 0xF9, 4, 1, 0, 0, 1, 0]);
        wanted.extend([
            0x2C, 0, 0, 0, 0, 2, 0, 1, 0, 0x80, 1, 2, 3, 4, 5, 6, 2, 1, 7, 0, 0x3B,
        ]);
        assert_eq!(second.file, wanted);
    }

    #[test]
    fn broken_files_do_not_break_it() {
        for file in [png(), gif()] {
            for end in 0..file.len() {
                Animation::open(&file[..end]);
                for value in [0, 0x7F, 0xFF] {
                    let mut wrong = file.clone();
                    wrong[end] = value;
                    if let Some(found) =
                        Animation::open(&wrong).filter(|one| one.width * one.height < 9999)
                    {
                        let mut canvas = Canvas::new(&found);
                        for frame in &found.frames {
                            canvas.add(frame, 1, &[RED]);
                        }
                    }
                }
            }
        }
        assert!(Animation::open(b"").is_none());
    }

    #[test]
    fn one_on_top_of_another() {
        let mut found = Animation::open(&png()).unwrap();
        let mut canvas = Canvas::new(&found);
        let first = canvas.add(&found.frames[0], 4, &[RED; 8]);
        assert_eq!(first, [RED; 8]);
        let second = canvas.add(&found.frames[1], 1, &[BLUE, 0]);
        assert_eq!(second, [RED, RED, RED, BLUE, RED, RED, RED, RED]);
        // It goes back to what there was.
        assert_eq!(canvas.pixels, [RED; 8]);
        found.frames[1].after = After::Clear;
        canvas.add(&found.frames[1], 1, &[BLUE, 0]);
        assert_eq!(canvas.pixels, [RED, RED, RED, 0, RED, RED, RED, 0]);
    }
}
