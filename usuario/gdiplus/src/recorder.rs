//! Records what is drawn on a metafile: as steps of GDI+, as steps of GDI, or both.
//!
//! What GDI cannot do (transparent parts, gradients, smooth edges of images) is given to it as a
//! small image, already drawn.

use crate::attributes::Attributes;
use crate::bitmap::Image;
use crate::brush::Brush;
use crate::font::Font;
use crate::format::Format;
use crate::gdi;
use crate::graphics::{Graphics, State, Trace};
use crate::matrix::Matrix;
use crate::metafile::{BOTH, Goal, INCH, ONLY_GDI, ONLY_PLUS, PLUS};
use crate::objects;
use crate::path::{CLOSE, KIND, LINE, Path, START, WINDING};
use crate::pen::Pen;
use crate::records::{COMPRESSED, MAGIC, fill_up, floats, number, write_path, write_points};
use crate::region::Region;
use crate::{Failure, Point, Rect, Result};
use alloc::boxed::Box;
use alloc::vec::Vec;

pub struct Recorder {
    /// The one that will have what is recorded, if it is still there.
    pub image: *mut Image,
    /// The one of GDI that is recording.
    pub context: u64,
    pub kind: i32,
    pub dots: [f32; 2],
    pub logical: [i32; 2],
    goal: Goal,
    /// The steps of GDI+ that have not been given to GDI yet.
    steps: Vec<u8>,
    /// What there is in each place for objects, and the next one that will be used.
    objects: Vec<(u16, Vec<u8>)>,
    next: usize,
    /// How whoever repeats the steps is drawing.
    known: State,
    /// Where the same is drawn for GDI, or only to know how much it takes up.
    shadow: Option<Box<Graphics>>,
}

/// `ObjectType`, already in its place among the flags.
const BRUSH: u16 = 0x100;
const PEN: u16 = 0x200;
const PATH: u16 = 0x300;
const REGION: u16 = 0x400;
const IMAGE: u16 = 0x500;
const FONT: u16 = 0x600;
const FORMAT: u16 = 0x700;
const ATTRIBUTES: u16 = 0x800;

const PLACES: usize = 64;
/// The brush is a color, and it goes in its place.
const IS_COLOR: u16 = 0x8000;
const IS_SHORT: u16 = COMPRESSED as u16;
const CLOSED: u16 = 0x2000;

/// The frame in hundredths of a millimeter, without its last pixel, as GDI wants it.
fn frame_of((rect, unit): (Rect, i32), dots: [f32; 2]) -> Result<[i32; 4]> {
    let [across, down] = dots.map(|dots| match unit {
        2 => Ok(INCH / dots),
        3 => Ok(INCH / 72.0),
        4 => Ok(INCH),
        5 => Ok(INCH / 300.0),
        6 => Ok(100.0),
        7 => Ok(1.0),
        _ => Err(Failure::InvalidParameter),
    });
    let (across, down) = (across?, down?);
    let [last_across, last_down] = dots.map(|dots| INCH / dots);
    Ok([
        rect.x * across,
        rect.y * down,
        rect.right() * across - last_across,
        rect.bottom() * down - last_down,
    ]
    .map(crate::matrix::round))
}

impl Recorder {
    pub unsafe fn new(
        reference: u64,
        kind: i32,
        frame: Option<(Rect, i32)>,
        text: *const u16,
        goal: Goal,
    ) -> Result<Self> {
        if reference == 0 {
            return Err(Failure::InvalidParameter);
        }
        let (_, logical) = gdi::dots(reference)?;
        unsafe { Self::with(reference, kind, frame, text, goal, logical) }
    }

    /// With other dots per inch for whoever draws.
    pub unsafe fn with(
        reference: u64,
        kind: i32,
        frame: Option<(Rect, i32)>,
        text: *const u16,
        goal: Goal,
        logical: [i32; 2],
    ) -> Result<Self> {
        if !(ONLY_GDI..=BOTH).contains(&kind) {
            return Err(Failure::InvalidParameter);
        }
        let (dots, _) = gdi::dots(reference)?;
        let frame = frame.map(|frame| frame_of(frame, dots)).transpose()?;
        let mut name = match text.is_null() {
            true => Vec::new(),
            false => unsafe { crate::string::units(text, -1) }?.to_vec(),
        };
        if !name.is_empty() {
            name.extend([0, 0]);
        }
        let context = gdi::record(reference, frame, &name)?;
        let trace = Trace::new(context, kind != ONLY_PLUS);
        let mut recorder = Self {
            image: core::ptr::null_mut(),
            context,
            kind,
            dots,
            logical,
            goal,
            steps: Vec::new(),
            objects: Vec::new(),
            next: 0,
            known: State::new(),
            shadow: Some(Box::new(Graphics::traced(trace, logical[0] as f32))),
        };
        if recorder.has_plus() {
            const ON_SCREEN: u32 = 1;
            let [across, down] = logical;
            let mut own = Vec::new();
            [MAGIC, ON_SCREEN, across as u32, down as u32]
                .into_iter()
                .for_each(|value| number(&mut own, value));
            recorder.step(0x4001, (kind == BOTH) as u16, &own);
            recorder.flush()?;
        }
        Ok(recorder)
    }

    pub fn dots(&self) -> [f32; 2] {
        self.dots
    }

    fn has_plus(&self) -> bool {
        self.kind != ONLY_GDI
    }

    fn step(&mut self, kind: u16, flags: u16, data: &[u8]) {
        const HEAD: usize = 12;
        let length = data.len().next_multiple_of(4);
        self.steps.extend(kind.to_le_bytes());
        self.steps.extend(flags.to_le_bytes());
        number(&mut self.steps, (HEAD + length) as u32);
        number(&mut self.steps, length as u32);
        self.steps.extend(data);
        fill_up(&mut self.steps);
    }

    /// Gives GDI the steps there are, as a comment.
    fn flush(&mut self) -> Result {
        if self.steps.is_empty() {
            return Ok(());
        }
        let own = core::mem::take(&mut self.steps);
        gdi::comment(self.context, &[&PLUS[..], &own].concat())
    }

    /// Stores an object, if it is not there already, and says in which place.
    fn object(&mut self, kind: u16, write: impl FnOnce(&mut Vec<u8>)) -> u16 {
        let mut data = Vec::new();
        write(&mut data);
        fill_up(&mut data);
        let same = |(other, own): &(u16, Vec<u8>)| *other == kind && *own == data;
        if let Some(place) = self.objects.iter().position(same) {
            return place as u16;
        }
        let place = self.next;
        self.next = (place + 1) % PLACES;
        self.step(0x4008, kind | place as u16, &data);
        match self.objects.get_mut(place) {
            Some(object) => *object = (kind, data),
            None => self.objects.push((kind, data)),
        }
        place as u16
    }

    /// The flag and the number of a brush.
    fn brush(&mut self, brush: &Brush) -> (u16, u32) {
        match brush {
            Brush::Solid(color) => (IS_COLOR, *color),
            _ => (0, self.object(BRUSH, |data| brush.write(data)) as u32),
        }
    }

    /// Records what has changed since the last time in how it is drawn.
    fn follow(&mut self, state: &State, density: f32) {
        let known = core::mem::replace(&mut self.known, state.clone());
        for (kind, is_same, value) in [
            (0x401F, state.hint == known.hint, state.hint),
            (
                0x4020,
                state.contrast == known.contrast,
                state.contrast as i32,
            ),
            (
                0x4021,
                state.interpolation == known.interpolation,
                state.interpolation,
            ),
            (0x4022, state.offset == known.offset, state.offset),
            (0x4023, state.mode == known.mode, state.mode),
            (0x4024, state.quality == known.quality, state.quality),
        ] {
            if !is_same {
                self.step(kind, value as u16, &[]);
            }
        }
        if state.smoothing != known.smoothing {
            let flags = state.smoothing << 1 | state.is_smooth() as i32;
            self.step(0x401E, flags as u16, &[]);
        }
        if state.origin != known.origin {
            let (x, y) = state.origin;
            self.step(0x401D, 0, &[x, y].map(i32::to_le_bytes).concat());
        }
        // Containers are not recorded: what they do is already in the rest.
        let placed = |state: &State| match state.base == Matrix::SAME {
            true => (state.world, (state.unit, state.scale)),
            false => (state.view(density), (1, 1.0)),
        };
        let (mut before, after) = (placed(&known), placed(state));
        let (clip, old_clip) = (state.clipped(), known.clipped());
        if clip != old_clip {
            if clip.is_everything() {
                self.step(0x4031, 0, &[]);
            } else {
                // It is in pixels.
                self.place(&mut before, (Matrix::SAME, (1, 1.0)));
                let region = Region::of(&clip);
                let place = self.object(REGION, |data| region.write_all(data));
                self.step(0x4034, place, &[]);
            }
        }
        self.place(&mut before, after);
    }

    fn place(&mut self, before: &mut (Matrix, (i32, f32)), after: (Matrix, (i32, f32))) {
        if before.1 != after.1 {
            let (unit, scale) = after.1;
            self.step(0x4030, unit as u16, &scale.to_le_bytes());
        }
        if before.0 != after.0 {
            let mut data = Vec::new();
            floats(&mut data, &after.0.0);
            match after.0 == Matrix::SAME {
                true => self.step(0x402B, 0, &[]),
                false => self.step(0x402A, 0, &data),
            }
        }
        *before = after;
    }

    /// Something to be drawn: it is recorded for GDI+, and drawn for GDI.
    pub fn draw(
        &mut self,
        state: &State,
        density: f32,
        write: impl FnOnce(&mut Self),
        play: impl FnOnce(&mut Graphics) -> Result,
    ) -> Result {
        if self.has_plus() {
            self.follow(state, density);
            write(self);
            // So that in the file they are together: first for GDI+ and then for GDI.
            if self.kind == BOTH {
                self.flush()?;
            }
        }
        let shadow = self.shadow.as_mut().ok_or(Failure::Generic)?;
        shadow.state = state.clone();
        play(shadow)
    }

    pub fn fill(&mut self, path: &Path, brush: &Brush) {
        let (flag, brush) = self.brush(brush);
        let mut data = Vec::new();
        number(&mut data, brush);
        if let Some(rect) = rect_of(path) {
            number(&mut data, 1);
            let is_short = write_rect(&mut data, rect);
            return self.step(0x400A, flag | is_short, &data);
        }
        let place = self.object(PATH, |data| write_path(path, data));
        self.step(0x4014, flag | place, &data);
    }

    pub fn stroke(&mut self, path: &Path, pen: &Pen) {
        let pen = self.object(PEN, |data| pen.write(data));
        let mut data = Vec::new();
        if let Some(rect) = rect_of(path) {
            number(&mut data, 1);
            let is_short = write_rect(&mut data, rect);
            return self.step(0x400B, pen | is_short, &data);
        }
        if let Some(is_closed) = is_lines(path) {
            number(&mut data, path.points().len() as u32);
            let is_short = write_points(&mut data, path.points());
            let short = if is_short { IS_SHORT } else { 0 };
            let closed = if is_closed { CLOSED } else { 0 };
            return self.step(0x400D, pen | short | closed, &data);
        }
        let place = self.object(PATH, |data| write_path(path, data));
        self.step(0x4015, place, &(pen as u32).to_le_bytes());
    }

    pub fn fill_region(&mut self, region: &Region, brush: &Brush) {
        let (flag, brush) = self.brush(brush);
        let place = self.object(REGION, |data| region.write_all(data));
        self.step(0x4013, flag | place, &brush.to_le_bytes());
    }

    pub fn clear(&mut self, color: u32) {
        self.step(0x4009, 0, &color.to_le_bytes());
    }

    pub fn image(
        &mut self,
        image: &Image,
        corners: [Point; 3],
        source: Rect,
        attributes: &Attributes,
    ) {
        /// `UnitPixel`.
        const PIXEL: u32 = 2;
        let place = self.object(IMAGE, |data| objects::write_image(image, data));
        let attributes = match attributes.is_usual() {
            true => u32::MAX,
            false => {
                let write = |data: &mut Vec<u8>| objects::write_attributes(attributes, data);
                self.object(ATTRIBUTES, write) as u32
            }
        };
        let mut data = Vec::new();
        number(&mut data, attributes);
        number(&mut data, PIXEL);
        floats(
            &mut data,
            &[source.x, source.y, source.width, source.height],
        );
        number(&mut data, corners.len() as u32);
        let is_short = write_points(&mut data, &corners);
        self.step(0x401B, place | if is_short { IS_SHORT } else { 0 }, &data);
    }

    pub fn text(&mut self, text: &[u16], font: &Font, area: Rect, format: &Format, brush: &Brush) {
        let (flag, brush) = self.brush(brush);
        let place = self.object(FONT, |data| font.write(data));
        let format = self.object(FORMAT, |data| format.write(data));
        let mut data = Vec::new();
        [brush, format as u32, text.len() as u32]
            .into_iter()
            .for_each(|value| number(&mut data, value));
        floats(&mut data, &[area.x, area.y, area.width, area.height]);
        data.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
        self.step(0x401C, flag | place, &data);
    }

    pub fn glyphs(
        &mut self,
        text: &[u16],
        font: &Font,
        brush: &Brush,
        places: &[Point],
        options: i32,
        matrix: &Matrix,
    ) {
        let (flag, brush) = self.brush(brush);
        let place = self.object(FONT, |data| font.write(data));
        let has_matrix = *matrix != Matrix::SAME;
        let mut data = Vec::new();
        [brush, options as u32, has_matrix as u32, text.len() as u32]
            .into_iter()
            .for_each(|value| number(&mut data, value));
        data.extend(text.iter().flat_map(|unit| unit.to_le_bytes()));
        fill_up(&mut data);
        places
            .iter()
            .for_each(|place| floats(&mut data, &[place.x, place.y]));
        if has_matrix {
            floats(&mut data, &matrix.0);
        }
        self.step(0x4036, flag | place, &data);
    }

    /// Data of the program, which whoever does not know them skips.
    pub fn comment(&mut self, data: &[u8]) -> Result {
        if !self.has_plus() {
            return gdi::comment(self.context, data);
        }
        self.step(0x4003, 0, data);
        Ok(())
    }

    /// The program will draw with GDI.
    pub fn lend(&mut self) -> Result<u64> {
        if self.has_plus() {
            self.step(0x4004, 0, &[]);
            self.flush()?;
        }
        gdi::save(self.context);
        Ok(self.context)
    }

    pub fn recover(&mut self) {
        gdi::restore(self.context);
        if self.has_plus() {
            // What comes next of GDI+ is what says that it is over.
            self.step(0x4003, 0, &[]);
        }
    }

    /// Ends the metafile, and takes it where the program wanted.
    pub fn finish(mut self: Box<Self>) {
        let mut answer = self.flush();
        if let Some(area) = self.shadow.take().and_then(|shadow| shadow.touched()) {
            gdi::touch(self.context, &area);
        }
        if self.has_plus() {
            self.step(0x4002, 0, &[]);
            answer = answer.and(self.flush());
        }
        let Ok(data) = gdi::close(self.context) else {
            return;
        };
        if answer.is_ok() {
            // There is no one to tell if it cannot be written.
            let _ = self.goal.write(&data);
        }
        // SAFETY: the image warns if it is deleted before.
        if let Some(image) = unsafe { self.image.as_mut() }
            && let Some(metafile) = &mut image.metafile
        {
            metafile.finish(data);
        }
    }
}

fn write_rect(target: &mut Vec<u8>, rect: Rect) -> u16 {
    let corner = Point::new(rect.x, rect.y);
    let size = Point::new(rect.width, rect.height);
    match write_points(target, &[corner, size]) {
        true => IS_SHORT,
        false => 0,
    }
}

/// If the path is only a rectangle, which one.
fn rect_of(path: &Path) -> Option<Rect> {
    let &[a, b, c, d] = path.points() else {
        return None;
    };
    let is_right = a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x;
    let has_size = b.x > a.x && c.y > b.y;
    (is_lines(path) == Some(true) && is_right && has_size)
        .then(|| Rect::new(a.x, a.y, b.x - a.x, c.y - a.y))
}

/// If the path is only some lines in a row, whether they are closed.
fn is_lines(path: &Path) -> Option<bool> {
    let (first, rest) = path.kinds().split_first()?;
    let last = *rest.last()?;
    let is_single = path.mode == WINDING && *first & KIND == START && *first & CLOSE == 0;
    let mut middle = rest[..rest.len() - 1].iter();
    let is_right = is_single && middle.all(|&kind| kind == LINE) && last & KIND == LINE;
    is_right.then_some(last & CLOSE != 0)
}
