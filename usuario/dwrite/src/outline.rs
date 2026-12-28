//! The outline of some glyphs, told to whoever asks for it (`ID2D1SimplifiedGeometrySink`).

use crate::analysis::{self, GlyphRun};
use crate::bold;
use crate::face::font_of;
use crate::object::method;
use crate::raster::{SLANT, floor};
use crate::{E_INVALIDARG, S_OK};
use ttf_parser::OutlineBuilder;

type Number = unsafe extern "system" fn(u64, u32);
type Begin = unsafe extern "system" fn(u64, [f32; 2], u32);
type Points = unsafe extern "system" fn(u64, *const [f32; 2], u32);

const SET_FILL_MODE: usize = 3;
const BEGIN: usize = 5;
const LINES: usize = 6;
const CURVES: usize = 7;
const END: usize = 8;
/// Inside is where the outline winds around at all.
const WINDING: u32 = 1;
const CLOSED: u32 = 1;

struct Teller {
    sink: u64,
    scale: f32,
    slant: f32,
    is_sideways: bool,
    pen: [f32; 2],
    first: [f32; 2],
    last: [f32; 2],
    /// The last straight line. One that only goes back to the start is not told.
    line: Option<[f32; 2]>,
    is_open: bool,
}

impl Teller {
    /// The vertical axis goes downwards.
    fn place(&self, x: f32, y: f32) -> [f32; 2] {
        let lean = floor(x * self.slant + 0.5) as f32 * self.scale;
        let (x, y) = (x * self.scale, y * self.scale);
        match self.is_sideways {
            true => [self.pen[0] - y + lean, self.pen[1] - x],
            false => [self.pen[0] + x + y * self.slant, self.pen[1] - y],
        }
    }

    fn finish_line(&mut self) {
        if let Some(end) = self.line.take() {
            // SAFETY: as in `curve`.
            unsafe { method::<Points>(self.sink, LINES)(self.sink, &end, 1) };
        }
    }

    fn curve(&mut self, points: [[f32; 2]; 3]) {
        self.finish_line();
        // SAFETY: the caller gives the object, and the points last for the whole call.
        unsafe { method::<Points>(self.sink, CURVES)(self.sink, points.as_ptr(), 1) };
        self.last = points[2];
    }
}

impl OutlineBuilder for Teller {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.last = self.place(x, y);
        self.first = self.last;
        // SAFETY: as in `curve`.
        unsafe { method::<Begin>(self.sink, BEGIN)(self.sink, self.last, 0) };
        self.is_open = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.finish_line();
        self.last = self.place(x, y);
        self.line = Some(self.last);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, middle, to) = (self.last, self.place(x1, y1), self.place(x, y));
        let mix = |end: [f32; 2]| [0, 1].map(|at| end[at] + (middle[at] - end[at]) * 2.0 / 3.0);
        self.curve([mix(from), mix(to), to]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.curve([self.place(x1, y1), self.place(x2, y2), self.place(x, y)]);
    }

    fn close(&mut self) {
        if self.line != Some(self.first) {
            self.finish_line();
        }
        self.line = None;
        if self.is_open {
            // SAFETY: as in `curve`.
            unsafe { method::<Number>(self.sink, END)(self.sink, CLOSED) };
            self.is_open = false;
        }
    }
}

pub unsafe extern "system" fn run_outline(
    this: u64,
    size: f32,
    glyphs: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    count: u32,
    is_sideways: i32,
    is_backwards: i32,
    sink: u64,
) -> i32 {
    if sink == 0 || (glyphs.is_null() && count != 0) {
        return E_INVALIDARG;
    }
    unsafe {
        method::<Number>(sink, SET_FILL_MODE)(sink, WINDING);
        let run = GlyphRun {
            face: this,
            size,
            count,
            glyphs,
            advances,
            offsets,
            is_sideways,
            level: (is_backwards != 0) as u32,
        };
        tell(&run, sink);
    }
    S_OK
}

/// Tells a whole run, with the pen at the origin.
pub unsafe fn tell(run: &GlyphRun, sink: u64) {
    unsafe {
        let font = font_of(run.face);
        analysis::places(run, (0.0, 0.0), |glyph, (x, y)| {
            let mut teller = Teller {
                sink,
                scale: run.size / font.units(),
                slant: if font.is_simulated { SLANT } else { 0.0 },
                is_sideways: run.is_sideways != 0,
                pen: [x, y],
                first: [0.0; 2],
                last: [0.0; 2],
                line: None,
                is_open: false,
            };
            bold::outline(font, glyph, &mut teller);
            teller.close();
        });
    }
}
