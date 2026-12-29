//! From what each decoder gives to the only two formats that come out: NV12 and P010.

/// A plane of samples: where each line starts and how far apart they are.
#[derive(Clone, Copy)]
pub struct Plane<'a, T> {
    pub data: &'a [T],
    pub stride: usize,
}

impl<'a, T> Plane<'a, T> {
    pub fn new(data: &'a [T], stride: usize) -> Self {
        Self { data, stride }
    }

    fn line(&self, index: usize, width: usize) -> &'a [T] {
        let start = index * self.stride;
        &self.data[start..start + width]
    }
}

/// A decoded image before turning it into one of ours.
pub struct Planes<'a, T> {
    pub width: usize,
    pub height: usize,
    pub depth: u32,
    pub bright: Plane<'a, T>,
    /// Without them it is black and white.
    pub color: Option<[Plane<'a, T>; 2]>,
    /// By how much the color is narrower and lower: 0 or 1.
    pub less: [usize; 2],
}

/// The finished image.
#[derive(Default)]
pub struct Picture {
    pub time: i64,
    pub width: usize,
    pub height: usize,
    pub is_deep: bool,
    pub data: Vec<u8>,
}

pub trait Sample: Copy + Default {
    fn value(self) -> u32;
}

impl Sample for u8 {
    fn value(self) -> u32 {
        self as u32
    }
}

impl Sample for u16 {
    fn value(self) -> u32 {
        self as u32
    }
}

/// How a sample is written: one byte, or two with the useful bits at the top.
trait Writer {
    fn put(&self, out: &mut Vec<u8>, value: u32);
}

struct Plain;

impl Writer for Plain {
    #[inline(always)]
    fn put(&self, out: &mut Vec<u8>, value: u32) {
        out.push(value as u8);
    }
}

struct Deep(u32);

impl Writer for Deep {
    #[inline(always)]
    fn put(&self, out: &mut Vec<u8>, value: u32) {
        out.extend(((value << self.0) as u16).to_le_bytes());
    }
}

impl<T: Sample> Planes<'_, T> {
    /// `recycled` is a vector that is no longer needed, so as not to ask for memory each time.
    pub fn finish(&self, time: i64, recycled: Vec<u8>) -> Picture {
        let mut data = recycled;
        data.clear();
        let is_deep = self.depth > 8;
        let (wide, high) = (
            self.width.next_multiple_of(2),
            self.height.next_multiple_of(2),
        );
        data.reserve(wide * high * 3 / 2 * if is_deep { 2 } else { 1 });
        if is_deep {
            self.write(&mut data, Deep(16 - self.depth));
        } else {
            self.write(&mut data, Plain);
        }
        Picture {
            time,
            width: self.width,
            height: self.height,
            is_deep,
            data,
        }
    }

    fn write(&self, out: &mut Vec<u8>, writer: impl Writer) {
        let (width, height) = (self.width, self.height);
        for y in 0..height.next_multiple_of(2) {
            let line = self.bright.line(y.min(height - 1), width);
            line.iter()
                .for_each(|sample| writer.put(out, sample.value()));
            if width % 2 != 0 {
                writer.put(out, line[width - 1].value());
            }
        }
        let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
        let Some(color) = &self.color else {
            let middle = 1 << (self.depth - 1);
            for _ in 0..half_width * half_height * 2 {
                writer.put(out, middle);
            }
            return;
        };
        if self.less == [1, 1] {
            for y in 0..half_height {
                let [blue, red] = color.map(|plane| plane.line(y, half_width));
                for (blue, red) in blue.iter().zip(red) {
                    writer.put(out, blue.value());
                    writer.put(out, red.value());
                }
            }
            return;
        }
        // With more color than fits, the average of the ones that fall in each place.
        let (across, down) = (2 >> self.less[0], 2 >> self.less[1]);
        let own_width = width.div_ceil(1 << self.less[0]);
        let own_height = height.div_ceil(1 << self.less[1]);
        for y in 0..half_height {
            for x in 0..half_width {
                for plane in color {
                    let mut sum = 0;
                    for row in 0..down {
                        let line = plane.line((y * down + row).min(own_height - 1), own_width);
                        for column in 0..across {
                            sum += line[(x * across + column).min(own_width - 1)].value();
                        }
                    }
                    let count = (across * down) as u32;
                    writer.put(out, (sum + count / 2) / count);
                }
            }
        }
    }
}

/// From red, green and blue, with the weights of standard definition or of high definition.
pub fn from_rgb(
    width: usize,
    height: usize,
    time: i64,
    recycled: Vec<u8>,
    pixel: impl Fn(usize, usize) -> [u8; 3],
) -> Picture {
    let is_high = height > 576;
    let (kr, kb) = if is_high {
        (0.2126, 0.0722)
    } else {
        (0.299, 0.114)
    };
    let one = |value: f64| (value * 65536.0).round() as i32;
    let range = 219.0 / 255.0;
    let bright = [
        one(kr * range),
        one((1.0 - kr - kb) * range),
        one(kb * range),
    ];
    let color = 112.0 / 255.0;
    let blue = [
        one(-kr / (1.0 - kb) * color),
        one(-(1.0 - kr - kb) / (1.0 - kb) * color),
        one(color),
    ];
    let red = [
        one(color),
        one(-(1.0 - kr - kb) / (1.0 - kr) * color),
        one(-kb / (1.0 - kr) * color),
    ];
    let mix = |weights: [i32; 3], [r, g, b]: [i32; 3], base: i32| {
        let sum = weights[0] * r + weights[1] * g + weights[2] * b;
        ((sum + 32768 >> 16) + base).clamp(0, 255) as u8
    };
    let mut data = recycled;
    data.clear();
    let (wide, high) = (width.next_multiple_of(2), height.next_multiple_of(2));
    data.reserve(wide * high * 3 / 2);
    let at = |x: usize, y: usize| pixel(x.min(width - 1), y.min(height - 1)).map(i32::from);
    for y in 0..high {
        data.extend((0..wide).map(|x| mix(bright, at(x, y), 16)));
    }
    for y in (0..high).step_by(2) {
        for x in (0..wide).step_by(2) {
            let near = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            let mean = [0, 1, 2].map(|part| near.iter().map(|p| p[part]).sum::<i32>() / 4);
            data.push(mix(blue, mean, 128));
            data.push(mix(red, mean, 128));
        }
    }
    Picture {
        time,
        width,
        height,
        is_deep: false,
        data,
    }
}
