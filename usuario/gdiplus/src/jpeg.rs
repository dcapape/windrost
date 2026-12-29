//! Writing JPEG images, of the plain kind, with the tables that the standard proposes (T.81, annex
//! K). `zune-jpeg` does the reading.

use crate::bitmap::Image;
use alloc::vec::Vec;
use core::f32::consts::PI;

/// By how much each frequency is divided, with a quality of 50.
const LUMINANCE: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMINANCE: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// The order in which the frequencies go, from the lowest to the highest.
pub const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The codes of a table: how many there are of each length, and what they stand for.
type Table = ([u8; 16], &'static [u8]);

const SIZES: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
/// First the constant part and then the rest, of the luminance and of the chrominance.
const TABLES: [[Table; 2]; 2] = [
    [
        ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], SIZES),
        (
            [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125],
            &[
                0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51,
                0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1,
                0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18,
                0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
                0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57,
                0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75,
                0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92,
                0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7,
                0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3,
                0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8,
                0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2,
                0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
            ],
        ),
    ],
    [
        ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], SIZES),
        (
            [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119],
            &[
                0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07,
                0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09,
                0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25,
                0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38,
                0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56,
                0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74,
                0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
                0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5,
                0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA,
                0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6,
                0xD7, 0xD8, 0xD9, 0xDA, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF2,
                0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
            ],
        ),
    ],
];

/// The code of each value and its length.
type Codes = [(u16, u8); 256];

fn codes((counts, values): Table) -> Codes {
    let mut codes = [(0, 0); 256];
    let mut values = values.iter();
    let mut code = 0u16;
    for (length, &count) in (1u8..).zip(&counts) {
        for &value in values.by_ref().take(count as usize) {
            codes[value as usize] = (code, length);
            code += 1;
        }
        code <<= 1;
    }
    codes
}

struct Writer {
    file: Vec<u8>,
    rest: u32,
    count: u8,
}

impl Writer {
    fn bits(&mut self, value: u16, length: u8) {
        self.rest = self.rest << length | value as u32;
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.rest >> self.count) as u8;
            self.file.push(byte);
            // So that it does not look like a mark.
            if byte == 0xFF {
                self.file.push(0);
            }
        }
    }

    /// A value: first how many bits it takes up, with the zeros before it, and then the bits.
    fn value(&mut self, codes: &Codes, zeros: u8, value: i32) {
        let size = (32 - value.unsigned_abs().leading_zeros()) as u8;
        let (code, length) = codes[(zeros << 4 | size) as usize];
        self.bits(code, length);
        let value = if value < 0 { value - 1 } else { value };
        self.bits(value as u16 & ((1u32 << size) - 1) as u16, size);
    }

    fn segment(&mut self, kind: u8, body: &[u8]) {
        self.file.extend_from_slice(&[0xFF, kind]);
        let size = (body.len() + 2) as u16;
        self.file.extend_from_slice(&size.to_be_bytes());
        self.file.extend_from_slice(body);
    }
}

const SIDE: usize = 8;
type Block = [f32; SIDE * SIDE];

/// How much of each frequency there is in eight points.
struct Waves([[f32; SIDE]; SIDE]);

impl Waves {
    fn new() -> Self {
        Self(core::array::from_fn(|frequency| {
            core::array::from_fn(|at| {
                let angle = (2 * at + 1) as f32 * frequency as f32 * PI / 16.0;
                let by = if frequency == 0 { 0.353_553_4 } else { 0.5 };
                libm::cosf(angle) * by
            })
        }))
    }

    /// Along the rows, leaving the result with rows and columns swapped.
    fn turn(&self, block: &Block) -> Block {
        let mut result = [0.0; SIDE * SIDE];
        for (y, row) in block.as_chunks::<SIDE>().0.iter().enumerate() {
            for (frequency, wave) in self.0.iter().enumerate() {
                result[frequency * SIDE + y] = row.iter().zip(wave).map(|(a, b)| a * b).sum();
            }
        }
        result
    }
}

/// A channel of the image, with its size.
struct Plane {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl Plane {
    /// Eight by eight points. Past the edge, the last ones are repeated.
    fn block(&self, left: usize, top: usize) -> Block {
        core::array::from_fn(|at| {
            let x = (left + at % SIDE).min(self.width - 1);
            let y = (top + at / SIDE).min(self.height - 1);
            self.data[y * self.width + x]
        })
    }

    /// Half as wide and half as high.
    fn halved(&self) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut data = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = |y: usize| &self.data[y.min(self.height - 1) * self.width..][..self.width];
            let (one, other) = (row(y * 2), row(y * 2 + 1));
            for x in 0..width {
                let next = (x * 2 + 1).min(self.width - 1);
                data.push((one[x * 2] + one[next] + other[x * 2] + other[next]) / 4.0);
            }
        }
        Self {
            width,
            height,
            data,
        }
    }
}

/// What it can be told about how to do it.
pub struct Choices {
    /// From 0 to 100.
    pub quality: u32,
    /// By how much to divide, if the program says so: luminance and chrominance.
    pub tables: [Option<[u16; 64]>; 2],
}

/// What each table has with a quality.
fn divisors(table: &[u8; 64], quality: u32) -> [u16; 64] {
    let quality = quality.clamp(1, 100);
    let by = if quality < 50 {
        5000 / quality
    } else {
        200 - quality * 2
    };
    table.map(|value| ((value as u32 * by + 50) / 100).clamp(1, 255) as u16)
}

pub fn write(image: &Image, choices: &Choices, exif: Option<&[u8]>) -> Vec<u8> {
    let (width, height) = (image.width as usize, image.height as usize);
    let mut planes = [const { Vec::new() }; 3].map(|data| Plane {
        width,
        height,
        data,
    });
    for plane in &mut planes {
        plane.data.reserve_exact(width * height);
    }
    for y in 0..image.height {
        for color in image.row(y) {
            let [_, r, g, b] = color.to_be_bytes().map(f32::from);
            planes[0]
                .data
                .push(0.299 * r + 0.587 * g + 0.114 * b - 128.0);
            planes[1]
                .data
                .push(-0.168_736 * r - 0.331_264 * g + 0.5 * b);
            planes[2].data.push(0.5 * r - 0.418_688 * g - 0.081_312 * b);
        }
    }
    let [light, blue, red] = planes;
    let planes = [light, blue.halved(), red.halved()];

    let mut writer = Writer {
        file: [0xFF, 0xD8].to_vec(),
        rest: 0,
        count: 0,
    };
    let [across, down] =
        [image.density.0, image.density.1].map(|value| ((value + 0.5) as u16).to_be_bytes());
    let mut header = b"JFIF\0\x01\x01\x01".to_vec();
    header.extend_from_slice(&[across[0], across[1], down[0], down[1], 0, 0]);
    writer.segment(0xE0, &header);
    // What the camera said, if it fits.
    if let Some(exif) = exif.filter(|exif| exif.len() < 0xFFF0) {
        writer.segment(0xE1, &[b"Exif\0\0", exif].concat());
    }
    let own = [&LUMINANCE, &CHROMINANCE];
    let divisors: [[u16; 64]; 2] = core::array::from_fn(|which| {
        let given = choices.tables[which].map(|table| table.map(|value| value.clamp(1, 255)));
        given.unwrap_or_else(|| divisors(own[which], choices.quality))
    });
    for (which, table) in (0u8..).zip(&divisors) {
        let mut body = [which].to_vec();
        body.extend(ZIGZAG.iter().map(|&at| table[at as usize] as u8));
        writer.segment(0xDB, &body);
    }
    let [wide, high] = [width as u16, height as u16].map(u16::to_be_bytes);
    writer.segment(
        0xC0,
        &[
            8, high[0], high[1], wide[0], wide[1], 3, //
            1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1,
        ],
    );
    for (which, tables) in (0u8..).zip(&TABLES) {
        for (class, (counts, values)) in (0u8..).zip(tables) {
            let body = [&[class << 4 | which], counts.as_slice(), values].concat();
            writer.segment(0xC4, &body);
        }
    }
    writer.segment(0xDA, &[3, 1, 0, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let codes = TABLES.map(|tables| tables.map(codes));
    let waves = Waves::new();
    let mut last = [0i32; 3];
    let mut put = |channel: usize, left: usize, top: usize| {
        let block = waves.turn(&waves.turn(&planes[channel].block(left, top)));
        let which = (channel != 0) as usize;
        let [constant, others] = &codes[which];
        let value = |at: usize| {
            let at = ZIGZAG[at] as usize;
            libm::roundf(block[at] / divisors[which][at] as f32) as i32
        };
        let first = value(0);
        writer.value(constant, 0, first - last[channel]);
        last[channel] = first;
        let mut zeros = 0;
        for at in 1..SIDE * SIDE {
            let value = value(at);
            if value == 0 {
                zeros += 1;
                continue;
            }
            while zeros > 15 {
                writer.value(others, 15, 0);
                zeros -= 16;
            }
            writer.value(others, zeros, value);
            zeros = 0;
        }
        if zeros > 0 {
            writer.value(others, 0, 0);
        }
    };
    for top in (0..height).step_by(SIDE * 2) {
        for left in (0..width).step_by(SIDE * 2) {
            put(0, left, top);
            put(0, left + SIDE, top);
            put(0, left, top + SIDE);
            put(0, left + SIDE, top + SIDE);
            put(1, left / 2, top / 2);
            put(2, left / 2, top / 2);
        }
    }
    writer.bits(0x7F, 7);
    writer.file.extend_from_slice(&[0xFF, 0xD9]);
    writer.file
}
