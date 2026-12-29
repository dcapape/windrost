//! Repeats what a metafile has, step by step: those of GDI+ are drawn here, and those of GDI, by
//! GDI.

use crate::attributes::Attributes;
use crate::bitmap::Image;
use crate::brush::Brush;
use crate::curves::through;
use crate::font::Font;
use crate::format::Format;
use crate::gdi;
use crate::graphics::{Graphics, Saved, rectangle};
use crate::matrix::Matrix;
use crate::metafile::{END, HEADER, Metafile, OLD, Place};
use crate::path::{Path, WINDING};
use crate::pen::Pen;
use crate::raster::Area;
use crate::records::{COMPRESSED, Reader, matrix, read_path};
use crate::region::Region;
use crate::scans::Scans;
use crate::surface::OVER;
use crate::{
    Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, driver, list, objects, sample,
    string,
};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// What a step can use, stored in one of 64 places.
enum Object {
    Brush(Brush),
    Pen(Pen),
    Path(Path),
    Region(Region),
    Image(Box<Image>),
    Font(Font),
    Format(Format),
    Attributes(Attributes),
}

impl Object {
    /// `ObjectType`.
    fn read(kind: u16, data: &mut Reader) -> Result<Self> {
        Ok(match kind {
            1 => Self::Brush(Brush::read(data)?),
            2 => Self::Pen(Pen::read(data)?),
            3 => Self::Path(read_path(data)?),
            4 => Self::Region(Region::read_all(data)?),
            5 => Self::Image(Box::new(objects::read_image(data)?)),
            6 => Self::Font(Font::read(data)?),
            7 => Self::Format(Format::read(data)?),
            8 => Self::Attributes(objects::read_attributes(data)?),
            _ => return Err(Failure::InvalidParameter),
        })
    }
}

const PLACES: usize = 64;

pub struct Player {
    graphics: *mut Graphics,
    /// From the pixels of the metafile to those of the drawing.
    view: Matrix,
    bounds: Rect,
    objects: Vec<Option<Object>>,
    /// An object that comes in several steps, and what it will measure.
    partial: Vec<u8>,
    /// With what number each state was saved, and with which one it is here.
    saved: Vec<(u32, u32)>,
    /// The header of the metafile and the box of the old ones, for the steps of GDI.
    header: Vec<u8>,
    place: Option<Place>,
    /// The steps of GDI that have not been drawn yet, and how many.
    pending: (Vec<u8>, u32),
    has_plus: bool,
    /// What there was before starting.
    container: u32,
    density: f32,
}

/// The points of a step, which say how they are in the flags.
fn points(reader: &mut Reader, flags: u16) -> Result<Vec<Point>> {
    let count = reader.count()?;
    reader.points(count, flags as u32)
}

fn is_short(flags: u16) -> bool {
    flags as u32 & COMPRESSED != 0
}

/// `CombineMode`, in the flags of the steps that clip.
fn combine(flags: u16) -> i32 {
    (flags >> 8 & 0xF) as i32
}

impl Player {
    /// Whatever is in `source` will be seen in the parallelogram of those corners.
    pub fn new(
        graphics: &mut Graphics,
        metafile: &Metafile,
        [first, right, below]: [Point; 3],
        source: Rect,
    ) -> Result<Self> {
        metafile.check()?;
        // As in GDI, the last pixel of one goes to the last pixel of the other.
        let own = graphics.view();
        let corner = own.apply(first);
        let [across, down] = [(right, source.width), (below, source.height)].map(|(end, size)| {
            let end = own.apply(end);
            let (x, y) = (end.x - corner.x, end.y - corner.y);
            let length = libm::hypotf(x, y);
            let scale = match length > 1.0 && size > 1.0 {
                true => (length - 1.0) / length / (size - 1.0),
                false => 1.0 / size,
            };
            [x * scale, y * scale]
        });
        let [a, b] = across;
        let [c, d] = down;
        let view =
            Matrix::moving(-source.x, -source.y).then(&Matrix([a, b, c, d, corner.x, corner.y]));
        let density = graphics.density;
        let container = graphics.enter(view);
        // Nothing is seen outside the frame.
        let last = Point::new(right.x + below.x - first.x, right.y + below.y - first.y);
        let mut path = Path::new(WINDING);
        path.polygon(&[first, right, last, below]);
        let frame = Scans::of_path(&path, &own);
        graphics.state.outer = graphics.state.outer.within(&frame);
        graphics.density = metafile.density();
        let place = metafile.place();
        let size = if place.is_some() { 18 } else { 0 };
        Ok(Self {
            graphics,
            view,
            bounds: metafile.bounds(),
            objects: (0..PLACES).map(|_| None).collect(),
            partial: Vec::new(),
            saved: Vec::new(),
            header: metafile.bytes()[..size].to_vec(),
            place,
            pending: (Vec::new(), 0),
            has_plus: metafile.has_plus(),
            container,
            density,
        })
    }

    /// What is missing is drawn, and the drawing goes back to how it was.
    pub fn finish(mut self) -> Result {
        let answer = self.draw_pending();
        // SAFETY: the drawing is still there.
        let graphics = unsafe { at(self.graphics) }?;
        graphics.restore(Saved::Container, self.container);
        graphics.density = self.density;
        answer
    }

    /// A step: its number, its flags and its data.
    pub fn play(&mut self, kind: u32, flags: u16, data: &[u8]) -> Result {
        const PLUS: core::ops::RangeInclusive<u32> = 0x4001..=0x403A;
        if PLUS.contains(&kind) {
            self.draw_pending()?;
            // SAFETY: the drawing is still there.
            let graphics = unsafe { at(self.graphics) }?;
            return self.step(graphics, kind, flags, &mut Reader::new(data));
        }
        match (kind, self.place.is_some()) {
            (HEADER, false) => self.header = data.to_vec(),
            (END, false) => {}
            (_, true) if kind & OLD != 0 => {
                let size = (data.len() + 6).div_ceil(2) as u32;
                let (steps, count) = &mut self.pending;
                steps.extend(size.to_le_bytes());
                steps.extend((kind as u16).to_le_bytes());
                steps.extend(data);
                steps.resize(steps.len().next_multiple_of(2), 0);
                *count += 1;
            }
            (_, false) => {
                let (steps, count) = &mut self.pending;
                let size = (data.len() + 8).next_multiple_of(4);
                steps.extend(kind.to_le_bytes());
                steps.extend((size as u32).to_le_bytes());
                steps.extend(data);
                steps.resize(steps.len().next_multiple_of(4), 0);
                *count += 1;
            }
            _ => return Err(Failure::InvalidParameter),
        }
        Ok(())
    }

    /// Makes a metafile with the steps of GDI that have arrived, and draws it.
    fn draw_pending(&mut self) -> Result {
        let (steps, count) = core::mem::take(&mut self.pending);
        if count == 0 {
            return Ok(());
        }
        let file = match self.place {
            Some(_) => {
                let mut file = self.header.clone();
                file.extend(steps);
                file.extend([3, 0, 0, 0, 0, 0]);
                let size = (file.len() / 2) as u32;
                file[6..10].copy_from_slice(&size.to_le_bytes());
                file
            }
            None => {
                const LEAST: usize = 80;
                if self.header.len() < LEAST {
                    return Err(Failure::InvalidParameter);
                }
                let head = (self.header.len() as u32 + 8).next_multiple_of(4);
                let mut file = [HEADER, head].map(u32::to_le_bytes).concat();
                file.extend(&self.header);
                file.resize(head as usize, 0);
                file.extend(steps);
                for number in [END, 20, 0, 16, 20] {
                    file.extend(number.to_le_bytes());
                }
                let size = file.len() as u32;
                file[48..52].copy_from_slice(&size.to_le_bytes());
                file[52..56].copy_from_slice(&(count + 2).to_le_bytes());
                file
            }
        };
        // SAFETY: the drawing is still there.
        let graphics = unsafe { at(self.graphics) }?;
        let corners = [
            Point::new(self.bounds.x, self.bounds.y),
            Point::new(self.bounds.right(), self.bounds.y),
            Point::new(self.bounds.right(), self.bounds.bottom()),
            Point::new(self.bounds.x, self.bounds.bottom()),
        ];
        let corners = corners.map(|corner| self.view.apply(corner));
        let area = Area::around(&[corners.to_vec()]);
        let (view, bounds, place) = (self.view, self.bounds, self.place);
        let mut answer = Ok(());
        graphics.draw(area, |surface, state, area| {
            let colors = match gdi::seen(&file, place.as_ref(), bounds, &view, &area) {
                Ok(colors) => colors,
                Err(failure) => {
                    answer = Err(failure);
                    return;
                }
            };
            let mut mask = alloc::vec![0; area.width()];
            for (row, y) in colors.chunks_exact(area.width()).zip(area.top..) {
                mask.fill(255);
                state.clip.clip(y, area.left, &mut mask);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, &mask, OVER, |x| row[x]) };
            }
        })?;
        answer
    }

    fn step(
        &mut self,
        graphics: &mut Graphics,
        kind: u32,
        flags: u16,
        data: &mut Reader,
    ) -> Result {
        if !self.has_plus {
            return Err(Failure::InvalidParameter);
        }
        let place = flags as usize & 0xFF;
        /// The lines that end where they start, and the figures whose crossings are filled.
        const CLOSED: u16 = 0x2000;
        let mode = (flags & CLOSED != 0) as i32;
        let rects = |data: &mut Reader| -> Result<Vec<Rect>> {
            let count = data.count()?;
            (0..count)
                .map(|_| data.some_rect(is_short(flags)))
                .collect()
        };
        match kind {
            0x4008 => return self.keep(flags, data),
            0x4009 => return graphics.clear(data.number()?),
            // Figures that are filled.
            0x400A => {
                let brush = self.brush(flags, data)?;
                for rect in rects(data)? {
                    graphics.fill_path(&rectangle(rect), &brush)?;
                }
            }
            0x400C => {
                let brush = self.brush(flags, data)?;
                let mut path = Path::new(mode);
                path.polygon(&points(data, flags)?);
                graphics.fill_path(&path, &brush)?;
            }
            0x400E | 0x4010 => {
                let brush = self.brush(flags, data)?;
                let mut path = Path::new(WINDING);
                if kind == 0x400E {
                    path.ellipse(data.some_rect(is_short(flags))?);
                } else {
                    let [start, sweep] = data.floats()?;
                    path.pie(data.some_rect(is_short(flags))?, start, sweep);
                }
                graphics.fill_path(&path, &brush)?;
            }
            0x4013 => {
                let brush = self.brush(flags, data)?;
                graphics.fill_region(self.region(place)?, &brush)?;
            }
            0x4014 => {
                let brush = self.brush(flags, data)?;
                graphics.fill_path(self.path(place)?, &brush)?;
            }
            0x4016 => {
                let brush = self.brush(flags, data)?;
                let tension = data.float()?;
                let points = points(data, flags)?;
                graphics.fill_path(&curved(&points, true, tension, mode)?, &brush)?;
            }
            // Lines.
            0x400B => {
                for rect in rects(data)? {
                    graphics.stroke(&rectangle(rect), self.pen(place)?)?;
                }
            }
            0x400D | 0x4019 => {
                let mut path = Path::new(WINDING);
                let points = points(data, flags)?;
                match (kind, flags & CLOSED) {
                    (0x4019, _) if points.len() % 3 != 1 => return Err(Failure::InvalidParameter),
                    (0x4019, _) => path.curves(&points),
                    (_, 0) => path.lines(&points),
                    _ => path.polygon(&points),
                }
                graphics.stroke(&path, self.pen(place)?)?;
            }
            0x400F | 0x4011 | 0x4012 => {
                let angles = match kind {
                    0x400F => [0.0; 2],
                    _ => data.floats()?,
                };
                let rect = data.some_rect(is_short(flags))?;
                let mut path = Path::new(WINDING);
                let [start, sweep] = angles;
                match kind {
                    0x400F => path.ellipse(rect),
                    0x4011 => path.pie(rect, start, sweep),
                    _ => path.arc(rect, start, sweep),
                }
                graphics.stroke(&path, self.pen(place)?)?;
            }
            0x4015 => {
                let pen = data.number()? as usize;
                graphics.stroke(self.path(place)?, self.pen(pen)?)?;
            }
            0x4017 => {
                let tension = data.float()?;
                let points = points(data, flags)?;
                let path = curved(&points, true, tension, WINDING)?;
                graphics.stroke(&path, self.pen(place)?)?;
            }
            0x4018 => {
                let tension = data.float()?;
                let (offset, segments) = (data.number()? as usize, data.number()? as usize);
                let points = points(data, flags)?;
                if points.len() < 2 || segments == 0 {
                    return Err(Failure::InvalidParameter);
                }
                let all = through(&points, false, tension);
                let ends = offset
                    .checked_mul(3)
                    .zip(offset.saturating_add(segments).checked_mul(3));
                let part = ends.and_then(|(first, last)| all.get(first..=last));
                let mut path = Path::new(WINDING);
                path.curves(part.ok_or(Failure::InvalidParameter)?);
                graphics.stroke(&path, self.pen(place)?)?;
            }
            0x4037 => {
                let (pen, brush) = (data.number()? as usize, self.brush(flags, data)?);
                graphics.fill_path(self.path(place)?, &brush)?;
                graphics.stroke(self.path(place)?, self.pen(pen)?)?;
            }
            // Images and letters.
            0x401A | 0x401B => {
                let attributes = data.number()? as usize;
                let unit = data.whole()?;
                let source = data.rect()?;
                let corners = match kind {
                    0x401A => sample::in_rect(data.some_rect(is_short(flags))?),
                    _ => match points(data, flags)?[..] {
                        [corner, right, below] => [corner, right, below],
                        _ => return Err(Failure::InvalidParameter),
                    },
                };
                let Some(Object::Image(image)) = self.object(place) else {
                    return Err(Failure::InvalidParameter);
                };
                let attributes = match self.object(attributes) {
                    Some(Object::Attributes(attributes)) => Some(attributes),
                    _ => None,
                };
                let source = sample::in_points(image, source, unit)?;
                sample::draw(graphics, image, corners, source, attributes)?;
            }
            0x401C => {
                let brush = self.brush(flags, data)?;
                let format = match self.object(data.number()? as usize) {
                    Some(Object::Format(format)) => format,
                    _ => &string::USUAL,
                };
                let length = data.count()?;
                let area = data.rect()?;
                let text = units(data, length)?;
                string::draw(graphics, &text, self.font(place)?, area, format, &brush)?;
            }
            0x4036 => {
                let brush = self.brush(flags, data)?;
                let options = data.whole()?;
                let has_matrix = data.number()? != 0;
                let length = data.count()?;
                let text = units(data, length)?;
                if length % 2 != 0 {
                    data.short()?;
                }
                let count = if options & driver::REALIZED != 0 {
                    1
                } else {
                    length
                };
                let places = data.points(count.min(length), 0)?;
                let matrix = if has_matrix {
                    matrix(data)?
                } else {
                    Matrix::SAME
                };
                let font = self.font(place)?;
                driver::draw(graphics, &text, font, &brush, &places, options, &matrix)?;
            }
            _ => return self.change(graphics, kind, flags, data),
        }
        Ok(())
    }

    /// The steps that do not draw: they change how the next ones do it.
    fn change(
        &mut self,
        graphics: &mut Graphics,
        kind: u32,
        flags: u16,
        data: &mut Reader,
    ) -> Result {
        /// For the matrices, which one goes first.
        const LAST: u16 = 0x2000;
        let order = (flags & LAST != 0) as i32;
        let low = (flags & 0xFF) as i32;
        let state = &mut graphics.state;
        match kind {
            0x401D => state.origin = (data.whole()?, data.whole()?),
            0x401E => state.set_smoothing(low >> 1)?,
            0x401F => state.hint = low,
            0x4020 => state.contrast = (flags & 0xFFF).min(12) as u32,
            0x4021 => state.set_interpolation(low)?,
            0x4022 => state.offset = low,
            0x4023 => state.mode = low,
            0x4024 => state.quality = low,
            0x4025 => {
                let number = data.number()?;
                self.saved.push((number, graphics.save(Saved::State)));
            }
            0x4026 => self.go_back(graphics, Saved::State, data.number()?),
            0x4027 => {
                let (target, source) = (data.rect()?, data.rect()?);
                let number = data.number()?;
                let own = graphics.contain(target, source, low)?;
                self.saved.push((number, own));
            }
            0x4028 => {
                let number = data.number()?;
                let view = graphics.view();
                self.saved.push((number, graphics.enter(view)));
            }
            0x4029 => self.go_back(graphics, Saved::Container, data.number()?),
            0x402A => state.world = matrix(data)?,
            0x402B => state.world = Matrix::SAME,
            0x402C => state.world.join(&matrix(data)?, order),
            0x402D => {
                let [x, y] = data.floats()?;
                state.world.join(&Matrix::moving(x, y), order);
            }
            0x402E => {
                let [x, y] = data.floats()?;
                state.world.join(&Matrix::scaling(x, y), order);
            }
            0x402F => state.world.join(&Matrix::turning(data.float()?), order),
            0x4030 => {
                if !(1..=6).contains(&low) {
                    return Err(Failure::InvalidParameter);
                }
                (state.unit, state.scale) = (low, data.float()?);
            }
            0x4031 => state.clip = Scans::everything(),
            0x4032 => {
                let scans = Scans::of_rect(data.rect()?, &graphics.view());
                graphics.state.clip.join(&scans, combine(flags))?;
            }
            0x4033 => {
                let scans = Scans::of_path(self.path(low as usize)?, &graphics.view());
                graphics.state.clip.join(&scans, combine(flags))?;
            }
            0x4034 => {
                let scans = self.region(low as usize)?.scans(&graphics.view());
                graphics.state.clip.join(&scans, combine(flags))?;
            }
            0x4035 => {
                let [x, y] = data.floats()?;
                graphics.move_clip(x, y);
            }
            // The header, the end, the comments, what is given to GDI and what no one uses.
            0x4001..=0x4007 | 0x4038..=0x403A => {}
            _ => return Err(Failure::InvalidParameter),
        }
        Ok(())
    }

    fn go_back(&mut self, graphics: &mut Graphics, kind: Saved, number: u32) {
        let found = self.saved.iter().rposition(|&(own, _)| own == number);
        if let Some(index) = found {
            let (_, own) = self.saved[index];
            self.saved.truncate(index);
            graphics.restore(kind, own);
        }
    }

    /// `EmfPlusObject`: what the next steps will use.
    fn keep(&mut self, flags: u16, data: &mut Reader) -> Result {
        /// The caps go inside the pens.
        const CAP: u16 = 9;
        const CONTINUES: u16 = 0x8000;
        if flags & CONTINUES != 0 {
            // Each piece says what they measure all together.
            let whole = data.number()? as usize;
            self.partial.extend(data.rest());
            if self.partial.len() < whole {
                return Ok(());
            }
        }
        let kind = flags >> 8 & 0x7F;
        if kind == CAP {
            return Ok(());
        }
        let partial = core::mem::take(&mut self.partial);
        let object = match partial.is_empty() {
            true => Object::read(kind, data)?,
            false => Object::read(kind, &mut Reader::new(&partial))?,
        };
        let place = flags as usize & 0xFF;
        *self
            .objects
            .get_mut(place)
            .ok_or(Failure::InvalidParameter)? = Some(object);
        Ok(())
    }

    fn object(&self, place: usize) -> Option<&Object> {
        self.objects.get(place)?.as_ref()
    }

    /// The brush of a step: a color, or one of those stored.
    fn brush(&self, flags: u16, data: &mut Reader) -> Result<Brush> {
        const IS_COLOR: u16 = 0x8000;
        let value = data.number()?;
        if flags & IS_COLOR != 0 {
            return Ok(Brush::Solid(value));
        }
        match self.object(value as usize) {
            Some(Object::Brush(brush)) => Ok(brush.clone()),
            _ => Err(Failure::InvalidParameter),
        }
    }

    fn pen(&self, place: usize) -> Result<&Pen> {
        match self.object(place) {
            Some(Object::Pen(pen)) => Ok(pen),
            _ => Err(Failure::InvalidParameter),
        }
    }

    fn path(&self, place: usize) -> Result<&Path> {
        match self.object(place) {
            Some(Object::Path(path)) => Ok(path),
            _ => Err(Failure::InvalidParameter),
        }
    }

    fn region(&self, place: usize) -> Result<&Region> {
        match self.object(place) {
            Some(Object::Region(region)) => Ok(region),
            _ => Err(Failure::InvalidParameter),
        }
    }

    fn font(&self, place: usize) -> Result<&Font> {
        match self.object(place) {
            Some(Object::Font(font)) => Ok(font),
            _ => Err(Failure::InvalidParameter),
        }
    }
}

fn units(data: &mut Reader, count: usize) -> Result<Vec<u16>> {
    (0..count).map(|_| Ok(data.short()? as u16)).collect()
}

/// A curve that goes through some points and ends where it starts.
fn curved(points: &[Point], is_closed: bool, tension: f32, mode: i32) -> Result<Path> {
    if points.len() < 3 {
        return Err(Failure::InvalidParameter);
    }
    let mut path = Path::new(mode);
    path.curves(&through(points, is_closed, tension));
    path.close();
    Ok(path)
}

/// Draws a whole metafile. What is wrong in it is skipped.
pub fn draw(
    graphics: &mut Graphics,
    metafile: &Metafile,
    corners: [Point; 3],
    source: Rect,
) -> Result {
    let mut player = Player::new(graphics, metafile, corners, source)?;
    let data = metafile.bytes();
    for step in metafile.steps() {
        let _ = player.play(step.kind, step.flags, &data[step.data]);
    }
    player.finish()
}

/// `EnumerateMetafileProc`: number, flags, size and data of a step, and what the program wants.
type Told = unsafe extern "system" fn(u32, u32, u32, *const u8, *mut u8) -> i32;

/// Tells the program of each step, and it plays the ones it wants.
unsafe fn go_through(
    graphics: *mut Graphics,
    image: *mut Image,
    corners: impl FnOnce(&Graphics, &Image, Rect) -> Result<[Point; 3]>,
    source: Option<(Rect, i32)>,
    told: Option<Told>,
    parameter: *mut u8,
) -> Result {
    unsafe {
        let told = told.ok_or(Failure::InvalidParameter)?;
        let source = match source {
            Some((source, unit)) => sample::in_points(at(image)?, source, unit)?,
            None => at(image)?.bounds(),
        };
        let corners = corners(at(graphics)?, at(image)?, source)?;
        // The program will ask to play the steps with the same image.
        let metafile: *mut Metafile = match &mut at(image)?.metafile {
            Some(metafile) => &raw mut **metafile,
            None => return Err(Failure::InvalidParameter),
        };
        let mut player = Player::new(at(graphics)?, &*metafile, corners, source)?;
        let before = core::mem::replace(&mut (*metafile).player, &raw mut player);
        // In case the program takes it in the meantime.
        let data = (*metafile).bytes().to_vec();
        let mut is_whole = true;
        for step in (*metafile).steps() {
            let own = &data[step.data];
            let start = if own.is_empty() {
                core::ptr::null()
            } else {
                own.as_ptr()
            };
            let (flags, size) = (step.flags as u32, own.len() as u32);
            if told(step.kind, flags, size, start, parameter) == 0 {
                is_whole = false;
                break;
            }
        }
        (*metafile).player = before;
        player.finish()?;
        if is_whole {
            Ok(())
        } else {
            Err(Failure::Aborted)
        }
    }
}

unsafe fn point_at<P: Copy + Into<Point>>(point: *const P) -> Result<Point> {
    Ok((*unsafe { point.as_ref() }.ok_or(Failure::InvalidParameter)?).into())
}

unsafe fn rect_at<R: Copy + Into<Rect>>(rect: *const R) -> Result<Rect> {
    Ok((*unsafe { rect.as_ref() }.ok_or(Failure::InvalidParameter)?).into())
}

/// With its own size.
fn from(point: Point) -> impl FnOnce(&Graphics, &Image, Rect) -> Result<[Point; 3]> {
    move |graphics, image, source| {
        let (width, height) = sample::natural(graphics, image, source);
        Ok(sample::in_rect(Rect::new(point.x, point.y, width, height)))
    }
}

fn fixed(corners: [Point; 3]) -> impl FnOnce(&Graphics, &Image, Rect) -> Result<[Point; 3]> {
    move |_, _, _| Ok(corners)
}

unsafe fn corners_at<P: Copy + Into<Point>>(points: *const P, count: i32) -> Result<[Point; 3]> {
    let points: Vec<Point> = unsafe { list(points, count) }?
        .iter()
        .map(|&point| point.into())
        .collect();
    sample::corners(&points)
}

macro_rules! enumerate {
    ($($point:ty, $rect:ty: $to_point:ident $to_rect:ident $to_points:ident
        $part_to_point:ident $part_to_rect:ident $part_to_points:ident;)*) => { api! { $(
        fn $to_point(
            graphics: *mut Graphics, image: *mut Image, target: *const $point, told: Option<Told>,
            data: *mut u8, _attributes: *const Attributes,
        ) {
            go_through(graphics, image, from(point_at(target)?), None, told, data)?;
        }

        fn $to_rect(
            graphics: *mut Graphics, image: *mut Image, target: *const $rect, told: Option<Told>,
            data: *mut u8, _attributes: *const Attributes,
        ) {
            let corners = sample::in_rect(rect_at(target)?);
            go_through(graphics, image, fixed(corners), None, told, data)?;
        }

        fn $to_points(
            graphics: *mut Graphics, image: *mut Image, target: *const $point, count: i32,
            told: Option<Told>, data: *mut u8, _attributes: *const Attributes,
        ) {
            go_through(graphics, image, fixed(corners_at(target, count)?), None, told, data)?;
        }

        fn $part_to_point(
            graphics: *mut Graphics, image: *mut Image, target: *const $point,
            source: *const $rect, unit: i32, told: Option<Told>, data: *mut u8,
            _attributes: *const Attributes,
        ) {
            let source = Some((rect_at(source)?, unit));
            go_through(graphics, image, from(point_at(target)?), source, told, data)?;
        }

        fn $part_to_rect(
            graphics: *mut Graphics, image: *mut Image, target: *const $rect,
            source: *const $rect, unit: i32, told: Option<Told>, data: *mut u8,
            _attributes: *const Attributes,
        ) {
            let source = Some((rect_at(source)?, unit));
            let corners = sample::in_rect(rect_at(target)?);
            go_through(graphics, image, fixed(corners), source, told, data)?;
        }

        fn $part_to_points(
            graphics: *mut Graphics, image: *mut Image, target: *const $point, count: i32,
            source: *const $rect, unit: i32, told: Option<Told>, data: *mut u8,
            _attributes: *const Attributes,
        ) {
            let source = Some((rect_at(source)?, unit));
            let corners = corners_at(target, count)?;
            go_through(graphics, image, fixed(corners), source, told, data)?;
        }
    )* } };
}

enumerate! {
    Point, Rect: GdipEnumerateMetafileDestPoint GdipEnumerateMetafileDestRect
        GdipEnumerateMetafileDestPoints GdipEnumerateMetafileSrcRectDestPoint
        GdipEnumerateMetafileSrcRectDestRect GdipEnumerateMetafileSrcRectDestPoints;
    WholePoint, WholeRect: GdipEnumerateMetafileDestPointI GdipEnumerateMetafileDestRectI
        GdipEnumerateMetafileDestPointsI GdipEnumerateMetafileSrcRectDestPointI
        GdipEnumerateMetafileSrcRectDestRectI GdipEnumerateMetafileSrcRectDestPointsI;
}
