//! The pixels of a picture at any size. Smaller, they come from copies of half its size, so that no
//! pixel is left out; larger, they are mixed, until they are so large that they are seen one by one.
//!
//! Pixels are `AARRGGBB`, with the colors already multiplied by their opacity.

use crate::view::Place;

struct Level {
    width: usize,
    height: usize,
    pixels: Vec<u32>,
}

pub struct Picture {
    /// Each one is half of the previous one. They are made when they are needed.
    levels: Vec<Level>,
    is_opaque: bool,
}

/// From this size, each pixel is a square.
const SQUARES: f64 = 4.0;
/// The side of the squares that are seen behind what is transparent.
const TILE: usize = 8;

const ODD: u32 = 0xFF_00FF;

/// Between two colors, from 0 to 256.
#[inline]
fn mix(one: u32, other: u32, part: u32) -> u32 {
    let rest = 256 - part;
    let even = ((one & ODD) * rest + (other & ODD) * part) >> 8 & ODD;
    let odd = ((one >> 8 & ODD) * rest + (other >> 8 & ODD) * part) & !ODD;
    even | odd
}

/// A color on top of another one.
#[inline]
pub fn over(below: u32, color: u32) -> u32 {
    let alpha = color >> 24;
    match alpha {
        0xFF => color,
        // Nothing is seen of it.
        0 => below,
        _ => {
            let rest = 256 - alpha;
            let even = (below & ODD) * rest >> 8 & ODD;
            let odd = (below >> 8 & ODD) * rest & !ODD;
            color.wrapping_add(even | odd)
        }
    }
}

impl Level {
    fn half(&self) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = |y: usize| &self.pixels[y * self.width..][..self.width];
            let (top, bottom) = (row(2 * y), row((2 * y + 1).min(self.height - 1)));
            for x in 0..width {
                let (left, right) = (2 * x, (2 * x + 1).min(self.width - 1));
                let four = [top[left], top[right], bottom[left], bottom[right]];
                let sum = |shift: u32| four.iter().map(|c| c >> shift & ODD).sum::<u32>();
                // With half more, so that it does not get darker.
                let part = |sum: u32| (sum + 0x2_0002) >> 2 & ODD;
                pixels.push(part(sum(0)) | part(sum(8)) << 8);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

/// For a column or a row: the two pixels it is between, and how much there is of the second one.
fn steps(
    range: std::ops::Range<usize>,
    start: f64,
    scale: f64,
    count: usize,
    is_mixed: bool,
) -> Vec<(u32, u32, u32)> {
    let last = count - 1;
    let step = |at: usize| {
        let place = (at as f64 + 0.5 - start) / scale;
        if !is_mixed {
            let own = (place.max(0.0) as usize).min(last) as u32;
            return (own, own, 0);
        }
        let place = (place - 0.5).clamp(0.0, last as f64);
        let part = ((place.fract() * 256.0) as u32).min(255);
        let own = place as usize;
        (own as u32, (own + 1).min(last) as u32, part)
    };
    range.map(step).collect()
}

impl Picture {
    /// There must be a pixel for each place, and at least one.
    pub fn new(width: usize, height: usize, pixels: Vec<u32>) -> Self {
        assert!(width > 0 && pixels.len() == width * height && !pixels.is_empty());
        let is_opaque = pixels.iter().all(|color| color >> 24 == 0xFF);
        let whole = Level {
            width,
            height,
            pixels,
        };
        Self {
            levels: vec![whole],
            is_opaque,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.levels[0].width as u32, self.levels[0].height as u32)
    }

    /// The copy with the closest size that is not smaller than what will be seen.
    fn level(&mut self, scale: f64) -> usize {
        let wanted = (1.0 / scale).log2().floor().max(0.0) as usize;
        while self.levels.len() <= wanted {
            let last = self.levels.last().expect("there is always one");
            if last.width == 1 && last.height == 1 {
                break;
            }
            let half = last.half();
            self.levels.push(half);
        }
        wanted.min(self.levels.len() - 1)
    }

    /// Draws it in a window of that width. `tiles` are the two colors behind what is transparent.
    pub fn draw(&mut self, target: &mut [u32], width: usize, place: Place, tiles: [u32; 2]) {
        if width == 0 || target.len() < width {
            return;
        }
        let height = target.len() / width;
        let at = self.level(place.scale);
        let is_opaque = self.is_opaque;
        let (own_width, own_height) = self.size();
        let level = &self.levels[at];
        let scale = place.scale * (1u64 << at) as f64;
        let range = |start: f64, size: u32, window: usize| {
            let start = start.round();
            let end = (start + (f64::from(size) * place.scale).round().max(1.0)).max(0.0);
            (start.max(0.0) as usize).min(window)..(end as usize).min(window)
        };
        let columns = range(place.x, own_width, width);
        let rows = range(place.y, own_height, height);
        if columns.is_empty() {
            return;
        }
        // Without this, at its real size it would be mixed if the corner is between two pixels.
        let (x, y) = (place.x.round(), place.y.round());
        let is_mixed = scale < SQUARES;
        let across = steps(columns.clone(), x, scale, level.width, is_mixed);
        let down = steps(rows.clone(), y, scale, level.height, is_mixed);
        let is_exact = across.iter().chain(&down).all(|step| step.2 == 0);
        for (row, &(top, bottom, part)) in rows.zip(&down) {
            let line = |y: u32| &level.pixels[y as usize * level.width..][..level.width];
            let (top, bottom) = (line(top), line(bottom));
            let target = &mut target[row * width..][..width][columns.clone()];
            for ((target, &(left, right, side)), column) in
                target.iter_mut().zip(&across).zip(columns.clone())
            {
                let (left, right) = (left as usize, right as usize);
                let color = if is_exact {
                    top[left]
                } else {
                    let high = mix(top[left], top[right], side);
                    let low = mix(bottom[left], bottom[right], side);
                    mix(high, low, part)
                };
                *target = if is_opaque {
                    color
                } else {
                    over(tiles[(column / TILE + row / TILE) % 2], color)
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;
    const BACK: u32 = 0xFF12_3456;

    fn drawn(picture: &mut Picture, window: (usize, usize), place: (f64, f64, f64)) -> Vec<u32> {
        let mut target = vec![BACK; window.0 * window.1];
        let (x, y, scale) = place;
        picture.draw(
            &mut target,
            window.0,
            Place { x, y, scale },
            [0xFF00_0000, 0xFFFF_FFFF],
        );
        target
    }

    #[test]
    fn its_real_size() {
        let mut picture = Picture::new(2, 1, vec![RED, BLUE]);
        let row = [BACK, RED, BLUE, BACK];
        assert_eq!(drawn(&mut picture, (4, 1), (1.0, 0.0, 1.0)), row);
        assert_eq!(drawn(&mut picture, (4, 1), (1.3, 0.2, 1.0)), row);
        // Half of it outside.
        assert_eq!(drawn(&mut picture, (2, 1), (-1.0, 0.0, 1.0)), [BLUE, BACK]);
        assert_eq!(drawn(&mut picture, (2, 1), (-9.0, 0.0, 1.0)), [BACK, BACK]);
    }

    #[test]
    fn squares_when_it_is_large() {
        let mut picture = Picture::new(2, 1, vec![RED, BLUE]);
        let row = drawn(&mut picture, (16, 1), (0.0, 0.0, 8.0));
        assert_eq!(row, [[RED; 8], [BLUE; 8]].concat());
    }

    #[test]
    fn nothing_is_left_out_when_it_is_small() {
        // Lines of one pixel, which would be all black or all white if only some were looked at.
        let pixels = (0..64 * 64).map(|at| if at % 2 == 0 { 0xFF00_0000 } else { u32::MAX });
        let mut picture = Picture::new(64, 64, pixels.collect());
        for color in drawn(&mut picture, (8, 8), (0.0, 0.0, 0.125)) {
            assert!((0x7E..=0x82).contains(&(color & 0xFF)), "{color:08X}");
            assert_eq!(color >> 24, 0xFF);
        }
    }

    #[test]
    fn odd_sizes_and_tiny_ones() {
        for (width, height) in [(1, 1), (3, 5), (1, 999), (1023, 2)] {
            let mut picture = Picture::new(width, height, vec![RED; width * height]);
            for scale in [0.001, 0.3, 0.77, 1.0, 1.5, 63.0] {
                let target = drawn(&mut picture, (20, 20), (0.0, 0.0, scale));
                assert!(
                    target.iter().all(|&c| c == BACK || c >> 16 >= 0xFFFC),
                    "{scale}"
                );
                assert_ne!(target[0], BACK, "{width}x{height} at {scale}");
            }
        }
    }

    #[test]
    fn what_is_behind() {
        let mut picture = Picture::new(1, 1, vec![0]);
        let row = drawn(&mut picture, (16, 1), (0.0, 0.0, 16.0));
        assert_eq!(row, [[0xFF00_0000; 8], [u32::MAX; 8]].concat());
        // Half red, already multiplied.
        assert_eq!(over(0xFF00_0000, 0x8080_0000) >> 16 & 0xFF, 0x80);
        assert_eq!(over(BLUE, 0), BLUE);
        assert_eq!(over(u32::MAX, 0x8000_0000) >> 24, 0xFF);
    }
}
