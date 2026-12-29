//! The formats of images, and going from one to another. In between there are only two: NV12, which
//! is what comes out of the decoders, and four bytes per pixel.

use crate::common::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Nv12,
    P010,
    Yv12,
    I420,
    Yuy2,
    Uyvy,
    /// Blue, green, red and nothing.
    Rgb32,
    Argb32,
    /// Red first.
    Abgr32,
    Rgb24,
    Rgb565,
}

/// `D3DFMT_A8B8G8R8`, which has no name in Media Foundation until later.
const ABGR32: GUID = format_guid(32);

impl Format {
    pub const ALL: [Self; 11] = [
        Self::Nv12,
        Self::P010,
        Self::Yv12,
        Self::I420,
        Self::Yuy2,
        Self::Uyvy,
        Self::Rgb32,
        Self::Argb32,
        Self::Abgr32,
        Self::Rgb24,
        Self::Rgb565,
    ];

    pub fn from_guid(guid: &GUID) -> Option<Self> {
        if *guid == MFVideoFormat_IYUV {
            return Some(Self::I420);
        }
        Self::ALL.into_iter().find(|format| format.guid() == *guid)
    }

    pub fn guid(self) -> GUID {
        match self {
            Self::Nv12 => MFVideoFormat_NV12,
            Self::P010 => MFVideoFormat_P010,
            Self::Yv12 => MFVideoFormat_YV12,
            Self::I420 => MFVideoFormat_I420,
            Self::Yuy2 => MFVideoFormat_YUY2,
            Self::Uyvy => MFVideoFormat_UYVY,
            Self::Rgb32 => MFVideoFormat_RGB32,
            Self::Argb32 => MFVideoFormat_ARGB32,
            Self::Abgr32 => ABGR32,
            Self::Rgb24 => MFVideoFormat_RGB24,
            Self::Rgb565 => MFVideoFormat_RGB565,
        }
    }

    pub fn is_rgb(self) -> bool {
        matches!(
            self,
            Self::Rgb32 | Self::Argb32 | Self::Abgr32 | Self::Rgb24 | Self::Rgb565
        )
    }

    /// Bytes from one line to the next when nothing else is said.
    pub fn stride(self, width: usize) -> usize {
        let even = width.next_multiple_of(2);
        match self {
            Self::Nv12 | Self::Yv12 | Self::I420 => even,
            Self::P010 | Self::Yuy2 | Self::Uyvy => even * 2,
            Self::Rgb32 | Self::Argb32 | Self::Abgr32 => width * 4,
            Self::Rgb24 => (width * 3).next_multiple_of(4),
            Self::Rgb565 => (width * 2).next_multiple_of(4),
        }
    }

    /// Lines of that length that it takes.
    pub fn lines(self, height: usize) -> usize {
        match self {
            Self::Nv12 | Self::P010 | Self::Yv12 | Self::I420 => height.next_multiple_of(2) * 3 / 2,
            _ => height,
        }
    }

    pub fn size(self, width: usize, height: usize) -> usize {
        self.stride(width) * self.lines(height)
    }
}

/// An image in memory: where its first line is and how far the next one is, which may be before.
#[derive(Clone, Copy)]
pub struct Surface {
    pub format: Format,
    pub width: usize,
    pub height: usize,
    pub first: *mut u8,
    pub stride: isize,
}

impl Surface {
    /// One that is all together, from the top down.
    pub fn new(format: Format, width: usize, height: usize, data: &[u8]) -> Option<Self> {
        (width > 0 && height > 0 && data.len() >= format.size(width, height)).then(|| Self {
            format,
            width,
            height,
            first: data.as_ptr().cast_mut(),
            stride: format.stride(width) as isize,
        })
    }

    unsafe fn line(&self, index: usize, length: usize) -> &[u8] {
        // SAFETY: the caller guarantees that the line is there.
        unsafe { slice(self.first.offset(self.stride * index as isize), length) }
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn line_mut(&self, index: usize, length: usize) -> &mut [u8] {
        // SAFETY: the same, and nobody else has it.
        unsafe {
            let start = self.first.offset(self.stride * index as isize);
            std::slice::from_raw_parts_mut(start, length)
        }
    }

    /// The lines of the color of those that have it in two planes: `YV12` and `I420`.
    unsafe fn color_line(&self, plane: usize, index: usize) -> *mut u8 {
        let half = self.height.div_ceil(2);
        let base = self.stride * self.height.next_multiple_of(2) as isize;
        let stride = self.stride / 2;
        // SAFETY: the same.
        unsafe {
            self.first
                .offset(base + stride * (plane * half + index) as isize)
        }
    }
}

/// How the colors are written: with which weights, and whether they use all the values.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Colors {
    /// `matrix_coefficients` of the standards, or zero if it is not known.
    pub matrix: u32,
    pub is_full: bool,
}

impl Colors {
    /// How much red and blue weigh in the brightness. When a video does not say it, those of
    /// standard definition up to 576 lines and, from there, those of high definition.
    fn shares(self, height: usize) -> (f64, f64) {
        match self.matrix {
            1 => (0.2126, 0.0722),
            4 => (0.30, 0.11),
            5 | 6 => (0.299, 0.114),
            7 => (0.212, 0.087),
            9 | 10 => (0.2627, 0.0593),
            _ if height > 576 => (0.2126, 0.0722),
            _ => (0.299, 0.114),
        }
    }

    /// The first brightness, how many there are and how many of each color.
    fn ranges(self) -> (i32, f64, f64) {
        if self.is_full {
            (0, 255.0, 255.0)
        } else {
            (16, 219.0, 224.0)
        }
    }
}

/// An image in NV12, without gaps.
#[derive(Default, Clone)]
pub struct Nv12 {
    pub colors: Colors,
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Nv12 {
    pub fn stride(&self) -> usize {
        self.width.next_multiple_of(2)
    }

    pub fn surface(&self) -> Surface {
        Surface {
            format: Format::Nv12,
            width: self.width,
            height: self.height,
            first: self.data.as_ptr().cast_mut(),
            stride: self.stride() as isize,
        }
    }
}

/// What each part is multiplied by, with 16 bits after the point.
#[derive(Clone, Copy)]
struct Weights {
    first: i32,
    bright: i32,
    red: i32,
    green: [i32; 2],
    blue: i32,
}

impl Weights {
    fn of(colors: Colors, height: usize) -> Self {
        let (kr, kb) = colors.shares(height);
        let (first, bright, range) = colors.ranges();
        let kg = 1.0 - kr - kb;
        let one = |value: f64| (value * 255.0 / range * 65536.0).round() as i32;
        Self {
            first,
            bright: (255.0 / bright * 65536.0).round() as i32,
            red: one(2.0 * (1.0 - kr)),
            green: [
                one(-2.0 * (1.0 - kb) * kb / kg),
                one(-2.0 * (1.0 - kr) * kr / kg),
            ],
            blue: one(2.0 * (1.0 - kb)),
        }
    }

    #[inline(always)]
    fn pixel(self, y: u8, u: u8, v: u8) -> [u8; 3] {
        let y = (y as i32 - self.first) * self.bright + 32768;
        let (u, v) = (u as i32 - 128, v as i32 - 128);
        let red = y + self.red * v;
        let green = y + self.green[0] * u + self.green[1] * v;
        let blue = y + self.blue * u;
        [blue, green, red].map(|value| (value >> 16).clamp(0, 255) as u8)
    }
}

/// Whatever it is, in NV12.
pub unsafe fn to_nv12(from: &Surface, colors: Colors, recycled: Vec<u8>) -> Nv12 {
    let (width, height) = (from.width, from.height);
    let (wide, high) = (width.next_multiple_of(2), height.next_multiple_of(2));
    let (half_width, half_height) = (wide / 2, high / 2);
    let mut data = recycled;
    data.clear();
    data.reserve(wide * high * 3 / 2);
    // SAFETY: the caller guarantees that it is all there.
    unsafe {
        match from.format {
            Format::Nv12 => {
                for y in 0..high * 3 / 2 {
                    data.extend_from_slice(from.line(y, wide));
                }
            }
            Format::P010 => {
                for y in 0..high * 3 / 2 {
                    let line = from.line(y, wide * 2);
                    data.extend(line.chunks_exact(2).map(|pair| pair[1]));
                }
            }
            Format::Yv12 | Format::I420 => {
                for y in 0..high {
                    data.extend_from_slice(from.line(y, wide));
                }
                let first = if from.format == Format::Yv12 { 1 } else { 0 };
                for y in 0..half_height {
                    let u = slice(from.color_line(first, y), half_width);
                    let v = slice(from.color_line(1 - first, y), half_width);
                    data.extend(u.iter().zip(v).flat_map(|(&u, &v)| [u, v]));
                }
            }
            Format::Yuy2 | Format::Uyvy => {
                let bright = if from.format == Format::Yuy2 { 0 } else { 1 };
                for y in 0..high {
                    let line = from.line(y.min(height - 1), wide * 2);
                    data.extend(line.iter().skip(bright).step_by(2));
                }
                for y in 0..half_height {
                    let above = from.line(y * 2, wide * 2);
                    let below = from.line((y * 2 + 1).min(height - 1), wide * 2);
                    let mean = |at: usize| (above[at] as u16 + below[at] as u16).div_ceil(2) as u8;
                    for x in 0..half_width {
                        data.push(mean(x * 4 + 1 - bright));
                        data.push(mean(x * 4 + 3 - bright));
                    }
                }
            }
            _ => from_rgb(from, colors, &mut data),
        }
    }
    Nv12 {
        colors,
        width,
        height,
        data,
    }
}

unsafe fn from_rgb(from: &Surface, colors: Colors, data: &mut Vec<u8>) {
    let (width, height) = (from.width, from.height);
    let (kr, kb) = colors.shares(height);
    let (first, range, color_range) = colors.ranges();
    let kg = 1.0 - kr - kb;
    let one = |value: f64, range: f64| (value * range / 255.0 * 65536.0).round() as i32;
    let bright = [one(kb, range), one(kg, range), one(kr, range)];
    let blue = [
        one(0.5, color_range),
        one(-0.5 * kg / (1.0 - kb), color_range),
        one(-0.5 * kr / (1.0 - kb), color_range),
    ];
    let red = [
        one(-0.5 * kb / (1.0 - kr), color_range),
        one(-0.5 * kg / (1.0 - kr), color_range),
        one(0.5, color_range),
    ];
    let mix = |weights: [i32; 3], [b, g, r]: [i32; 3], base: i32| {
        let sum = weights[0] * b + weights[1] * g + weights[2] * r;
        (((sum + 32768) >> 16) + base).clamp(0, 255) as u8
    };
    let (wide, high) = (width.next_multiple_of(2), height.next_multiple_of(2));
    let mut lines = [vec![0u8; wide * 4], vec![0u8; wide * 4]];
    let mut color = Vec::with_capacity(wide * high / 2);
    for y in (0..high).step_by(2) {
        for (index, line) in lines.iter_mut().enumerate() {
            // SAFETY: the caller guarantees that it is all there.
            unsafe { read_rgb(from, (y + index).min(height - 1), line) };
            // The last one again, if they are odd.
            if wide > width {
                line.copy_within(width * 4 - 4..width * 4, width * 4);
            }
            data.extend(
                line.chunks_exact(4)
                    .map(|p| mix(bright, [p[0] as i32, p[1] as i32, p[2] as i32], first)),
            );
        }
        for x in 0..wide / 2 {
            let mean = [0, 1, 2].map(|part| {
                let at = x * 8 + part;
                let sum = |line: &[u8]| line[at] as i32 + line[at + 4] as i32;
                (sum(&lines[0]) + sum(&lines[1]) + 2) / 4
            });
            color.push(mix(blue, mean, 128));
            color.push(mix(red, mean, 128));
        }
    }
    data.extend(color);
}

/// A line of one with red, green and blue, with four bytes per pixel.
unsafe fn read_rgb(from: &Surface, y: usize, target: &mut [u8]) {
    let width = from.width;
    // SAFETY: the caller guarantees that it is all there.
    unsafe {
        match from.format {
            Format::Rgb24 => {
                let line = from.line(y, width * 3);
                for (to, from) in target.chunks_exact_mut(4).zip(line.chunks_exact(3)) {
                    to.copy_from_slice(&[from[0], from[1], from[2], 255]);
                }
            }
            Format::Rgb565 => {
                let line = from.line(y, width * 2);
                for (to, from) in target.chunks_exact_mut(4).zip(line.chunks_exact(2)) {
                    let value = u16::from_le_bytes([from[0], from[1]]);
                    let (b, g, r) = (value & 31, value >> 5 & 63, value >> 11);
                    let wide = |value: u16, most: u16| (value * 255 / most) as u8;
                    to.copy_from_slice(&[wide(b, 31), wide(g, 63), wide(r, 31), 255]);
                }
            }
            Format::Abgr32 => {
                let line = from.line(y, width * 4);
                for (to, from) in target.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                    to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
                }
            }
            _ => target[..width * 4].copy_from_slice(from.line(y, width * 4)),
        }
    }
}

/// A part of an image, in pixels, and how much it is turned to the right.
#[derive(Clone, Copy)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation: u32,
}

impl View {
    pub fn whole(width: usize, height: usize) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: width as f32,
            height: height as f32,
            rotation: 0,
        }
    }
}

/// How many threads are worth it for that many pixels.
fn helpers(pixels: usize) -> usize {
    let most = std::thread::available_parallelism().map_or(1, |count| count.get());
    (pixels / 300_000).clamp(1, most.clamp(1, 4))
}

/// Draws a part of an NV12 with four bytes per pixel, blue first, at the size of the target. Between
/// pixels the four around are mixed.
pub fn draw(from: &Nv12, view: View, width: usize, height: usize, target: &mut [u8]) {
    if from.width == 0 || width == 0 || height == 0 {
        return;
    }
    let weights = Weights::of(from.colors, from.height);
    let count = helpers(width * height);
    let each = height.div_ceil(count);
    std::thread::scope(|scope| {
        for (index, part) in target.chunks_mut(each * width * 4).enumerate() {
            let first = index * each;
            // The last one is done here.
            if index + 1 == count {
                draw_part(from, view, weights, [width, height], first, part);
            } else {
                scope.spawn(move || draw_part(from, view, weights, [width, height], first, part));
            }
        }
    });
}

fn draw_part(
    from: &Nv12,
    view: View,
    weights: Weights,
    [width, height]: [usize; 2],
    first: usize,
    target: &mut [u8],
) {
    let stride = from.stride();
    let (bright, color) = from.data.split_at(stride * from.height.next_multiple_of(2));
    let lines = target.chunks_exact_mut(width * 4).enumerate();
    let is_exact = view.rotation == 0
        && [view.x, view.y] == [0.0; 2]
        && [view.width, view.height] == [width as f32, height as f32];
    if is_exact {
        for (index, line) in lines {
            let y = first + index;
            let bright = &bright[y * stride..][..stride];
            let color = &color[y / 2 * stride..][..stride];
            for ((pixels, y), uv) in line
                .chunks_mut(8)
                .zip(bright.chunks_exact(2))
                .zip(color.chunks_exact(2))
            {
                for (pixel, &y) in pixels.chunks_exact_mut(4).zip(y) {
                    let [b, g, r] = weights.pixel(y, uv[0], uv[1]);
                    pixel.copy_from_slice(&[b, g, r, 255]);
                }
            }
        }
        return;
    }
    // Where each pixel comes from, with eight bits after the point.
    let is_lying = view.rotation == 90 || view.rotation == 270;
    let (across, down) = if is_lying {
        (height, width)
    } else {
        (width, height)
    };
    let steps = |start: f32, length: f32, count: usize, most: usize| -> Vec<(u32, u32)> {
        (0..count)
            .map(|index| {
                let at = start + (index as f32 + 0.5) * length / count as f32 - 0.5;
                let at = (at.clamp(0.0, (most - 1) as f32) * 256.0) as u32;
                (at >> 8, at & 255)
            })
            .collect()
    };
    let columns = steps(view.x, view.width, across, from.width);
    let rows = steps(view.y, view.height, down, from.height);
    let sample = |(x, fx): (u32, u32), (y, fy): (u32, u32)| {
        let (x, y) = (x as usize, y as usize);
        let next_x = (x + 1).min(from.width - 1);
        let next_y = (y + 1).min(from.height - 1);
        let at = |x: usize, y: usize| bright[y * stride + x] as u32;
        let above = at(x, y) * (256 - fx) + at(next_x, y) * fx;
        let below = at(x, next_y) * (256 - fx) + at(next_x, next_y) * fx;
        let light = (above * (256 - fy) + below * fy) >> 16;
        // The color has half as many: the closest is enough.
        let near = (y / 2) * stride + (x & !1);
        weights.pixel(light as u8, color[near], color[near + 1])
    };
    for (index, line) in lines {
        let y = first + index;
        for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
            let (column, row) = match view.rotation {
                90 => (columns[y], rows[down - 1 - x]),
                180 => (columns[across - 1 - x], rows[down - 1 - y]),
                270 => (columns[across - 1 - y], rows[x]),
                _ => (columns[x], rows[y]),
            };
            let [b, g, r] = sample(column, row);
            pixel.copy_from_slice(&[b, g, r, 255]);
        }
    }
}

/// From any format to any other, with the size of the target. The colors are those of each one.
pub unsafe fn convert(from: &Surface, to: &Surface, colors: [Colors; 2]) {
    // SAFETY of the whole function: the caller guarantees that both are all there.
    unsafe {
        let is_same_size = from.width == to.width && from.height == to.height;
        if is_same_size && from.format == to.format {
            copy(from, to);
            return;
        }
        // Without going through NV12, which has less color.
        if is_same_size && from.format.is_rgb() && to.format.is_rgb() {
            let mut line = vec![0; from.width * 4];
            for y in 0..from.height {
                read_rgb(from, y, &mut line);
                write_rgb(to, y, &line);
            }
            return;
        }
        if is_same_size && from.format == Format::Nv12 && !to.format.is_rgb() {
            write_yuv(from, to);
            return;
        }
        let image = to_nv12(from, colors[0], Vec::new());
        if is_same_size && !to.format.is_rgb() {
            write_yuv(&image.surface(), to);
            return;
        }
        let mut pixels = vec![0; to.width * to.height * 4];
        let view = View::whole(from.width, from.height);
        draw(&image, view, to.width, to.height, &mut pixels);
        if to.format.is_rgb() {
            for (y, line) in pixels.chunks_exact(to.width * 4).enumerate() {
                write_rgb(to, y, line);
            }
            return;
        }
        if let Some(pixels) = Surface::new(Format::Rgb32, to.width, to.height, &pixels) {
            let image = to_nv12(&pixels, colors[1], Vec::new());
            write_yuv(&image.surface(), to);
        }
    }
}

pub unsafe fn copy(from: &Surface, to: &Surface) {
    let length = from.format.stride(from.width);
    let length = if from.format.is_rgb() {
        length
            .min(from.stride.unsigned_abs())
            .min(to.stride.unsigned_abs())
    } else {
        length
    };
    // SAFETY: the caller guarantees that both are all there.
    unsafe {
        if let Format::Yv12 | Format::I420 = from.format {
            for y in 0..from.height.next_multiple_of(2) {
                to.line_mut(y, length).copy_from_slice(from.line(y, length));
            }
            for y in 0..from.height.div_ceil(2) * 2 {
                let half = from.height.div_ceil(2);
                let source = from.color_line(y / half, y % half);
                to.color_line(y / half, y % half)
                    .copy_from_nonoverlapping(source, length / 2);
            }
            return;
        }
        for y in 0..from.format.lines(from.height) {
            to.line_mut(y, length).copy_from_slice(from.line(y, length));
        }
    }
}

unsafe fn write_rgb(to: &Surface, y: usize, line: &[u8]) {
    // SAFETY: the caller guarantees that it is all there.
    unsafe {
        match to.format {
            Format::Rgb24 => {
                let target = to.line_mut(y, to.width * 3);
                for (to, from) in target.chunks_exact_mut(3).zip(line.chunks_exact(4)) {
                    to.copy_from_slice(&from[..3]);
                }
            }
            Format::Rgb565 => {
                let target = to.line_mut(y, to.width * 2);
                for (to, from) in target.chunks_exact_mut(2).zip(line.chunks_exact(4)) {
                    let [b, g, r] = [
                        from[0] as u16 >> 3,
                        from[1] as u16 >> 2,
                        from[2] as u16 >> 3,
                    ];
                    to.copy_from_slice(&(r << 11 | g << 5 | b).to_le_bytes());
                }
            }
            Format::Abgr32 => {
                let target = to.line_mut(y, to.width * 4);
                for (to, from) in target.chunks_exact_mut(4).zip(line.chunks_exact(4)) {
                    to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
                }
            }
            _ => to
                .line_mut(y, to.width * 4)
                .copy_from_slice(&line[..to.width * 4]),
        }
    }
}

/// From NV12 to any of the others without red, green and blue.
unsafe fn write_yuv(from: &Surface, to: &Surface) {
    let (wide, high) = (
        from.width.next_multiple_of(2),
        from.height.next_multiple_of(2),
    );
    // SAFETY: the caller guarantees that both are all there.
    unsafe {
        match to.format {
            Format::Nv12 => copy(from, to),
            Format::P010 => {
                for y in 0..high * 3 / 2 {
                    let target = to.line_mut(y, wide * 2);
                    for (to, &from) in target.chunks_exact_mut(2).zip(from.line(y, wide)) {
                        to.copy_from_slice(&[0, from]);
                    }
                }
            }
            Format::Yv12 | Format::I420 => {
                for y in 0..high {
                    to.line_mut(y, wide).copy_from_slice(from.line(y, wide));
                }
                let first = if to.format == Format::Yv12 { 1 } else { 0 };
                for y in 0..high / 2 {
                    let color = from.line(high + y, wide);
                    let (u, v) = (to.color_line(first, y), to.color_line(1 - first, y));
                    for (x, pair) in color.chunks_exact(2).enumerate() {
                        u.add(x).write(pair[0]);
                        v.add(x).write(pair[1]);
                    }
                }
            }
            _ => {
                let bright = if to.format == Format::Yuy2 { 0 } else { 1 };
                for y in 0..to.height {
                    let light = from.line(y, wide);
                    let color = from.line(high + y / 2, wide);
                    let target = to.line_mut(y, wide * 2);
                    for (x, pixel) in target.chunks_exact_mut(2).enumerate() {
                        pixel[bright] = light[x];
                        pixel[1 - bright] = color[x];
                    }
                }
            }
        }
    }
}
