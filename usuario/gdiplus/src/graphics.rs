//! Where things are drawn: a bitmap or a GDI context, with its view, its clip and its modes.

use crate::bitmap::Image;
use crate::brush::Brush;
use crate::gdi::{self, Canvas};
use crate::matrix::Matrix;
use crate::path::{FLATNESS, Path, WINDING};
use crate::pen::Pen;
use crate::raster::{Area, Edges, cover, near_rectangle, next_part};
use crate::recorder::Recorder;
use crate::scans::Scans;
use crate::surface::{self, Surface};
use crate::{
    Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, discard, give, list, put,
};
use alloc::boxed::Box;
use alloc::vec::Vec;

enum Target {
    Image(*mut Image),
    Context(u64),
    /// A metafile: what is drawn is recorded.
    Recorder(Box<Recorder>),
    /// The part for GDI of a metafile.
    Trace(Trace),
}

/// Draws in a metafile that GDI records, or only finds out how much what is drawn takes up.
pub struct Trace {
    context: u64,
    is_drawn: bool,
    touched: Option<Area>,
}

impl Trace {
    pub fn new(context: u64, is_drawn: bool) -> Self {
        Self {
            context,
            is_drawn,
            touched: None,
        }
    }

    /// There are no edges, but what goes further is not worth it.
    const LIMITS: Area = Area {
        left: -(1 << 14),
        top: -(1 << 14),
        right: 1 << 14,
        bottom: 1 << 14,
    };

    fn touch(&mut self, area: Area) {
        self.touched = Some(self.touched.map_or(area, |before| Area {
            left: before.left.min(area.left),
            top: before.top.min(area.top),
            right: before.right.max(area.right),
            bottom: before.bottom.max(area.bottom),
        }));
    }
}

/// What `GdipSaveGraphics` saves.
#[derive(Clone)]
pub struct State {
    pub world: Matrix,
    /// In pixels.
    pub clip: Scans,
    /// What there was before the container: neither its matrix nor its clip can be touched.
    pub base: Matrix,
    pub outer: Scans,
    pub smoothing: i32,
    pub hint: i32,
    pub mode: i32,
    pub quality: i32,
    pub interpolation: i32,
    pub offset: i32,
    pub unit: i32,
    pub scale: f32,
    /// Where the hatches start.
    pub origin: (i32, i32),
    /// That of the letters, from 0 to 12. It is only kept.
    pub contrast: u32,
}

/// From where a brush is looked at.
pub struct Lens {
    view: Matrix,
    /// Where the center of the pixel (0, 0) is.
    center: f32,
    pub origin: (i32, i32),
    pub interpolation: i32,
}

impl Lens {
    /// From a pixel to the brush, which has its own matrix.
    pub fn back(&self, own: &Matrix) -> Option<Matrix> {
        let back = own.then(&self.view).inverse()?;
        Some(Matrix::moving(self.center, self.center).then(&back))
    }

    /// The same, to the pixels of an image, which have the center in the same place.
    pub fn back_to_image(&self, own: &Matrix) -> Option<Matrix> {
        let back = self.back(own)?;
        Some(back.then(&Matrix::moving(-self.center, -self.center)))
    }
}

pub struct Graphics {
    target: Target,
    pub state: State,
    saved: Vec<(Saved, State)>,
    pub density: f32,
    /// Where what goes to a context is drawn, before passing it on.
    canvas: Option<Canvas>,
    /// The context given to the program with `GdipGetDC`. While the program has it, drawing is not
    /// possible.
    lent: Option<Lent>,
    /// The window its context belongs to, if it is not the program's.
    window: Option<u64>,
}

impl Drop for Graphics {
    fn drop(&mut self) {
        let nothing = Target::Context(0);
        if let Target::Recorder(_) = self.target
            && let Target::Recorder(recorder) = core::mem::replace(&mut self.target, nothing)
        {
            recorder.finish();
        }
        if let (Some(window), Target::Context(context)) = (self.window, &self.target) {
            // SAFETY: it was asked of that window.
            unsafe { gdi::leave(window, *context) };
        }
    }
}

enum Lent {
    Same,
    /// A copy of the image, and the colors it had when it was given.
    Copy(Canvas, Vec<u32>),
}

impl State {
    /// How a drawing or a container starts.
    pub fn new() -> Self {
        Self {
            world: Matrix::SAME,
            clip: Scans::everything(),
            base: Matrix::SAME,
            outer: Scans::everything(),
            smoothing: NOT_SMOOTH,
            hint: 0,
            mode: 0,
            quality: 0,
            interpolation: 3,
            offset: 0,
            unit: 1,
            scale: 1.0,
            origin: (0, 0),
            contrast: 4,
        }
    }

    /// The clip of a new container, which already counts that of this state.
    pub fn inside(&self, base: Matrix) -> Self {
        Self {
            base,
            outer: self.clipped(),
            ..Self::new()
        }
    }

    /// All that is clipped.
    pub fn clipped(&self) -> Scans {
        match self.outer.is_everything() {
            true => self.clip.clone(),
            false => self.clip.within(&self.outer),
        }
    }

    pub fn edges(&self) -> Edges {
        const FINEST: i32 = 5;
        match self.smoothing {
            NOT_SMOOTH => Edges::Sharp,
            FINEST => Edges::Smoothest,
            _ => Edges::Smooth,
        }
    }

    pub fn is_smooth(&self) -> bool {
        self.smoothing != NOT_SMOOTH
    }

    pub fn set_smoothing(&mut self, mode: i32) -> Result {
        // The first three are names for others.
        self.smoothing = match mode {
            0 | 1 => NOT_SMOOTH,
            2 => SMOOTH,
            3..=5 => mode,
            _ => return Err(Failure::InvalidParameter),
        };
        Ok(())
    }

    pub fn set_interpolation(&mut self, mode: i32) -> Result {
        // The first three are names for others.
        self.interpolation = match mode {
            0 | 1 => 3,
            2 => 7,
            3..=7 => mode,
            _ => return Err(Failure::InvalidParameter),
        };
        Ok(())
    }

    /// From program coordinates to pixels.
    pub fn view(&self, density: f32) -> Matrix {
        let size = self.page(density);
        let page = match size {
            1.0 => self.world,
            _ => self.world.then(&Matrix::scaling(size, size)),
        };
        match self.base == Matrix::SAME {
            true => page,
            false => page.then(&self.base),
        }
    }

    /// From page units to pixels, without counting the containers.
    pub fn page(&self, density: f32) -> f32 {
        pixels(self.unit, density) * self.scale
    }
}

/// `SmoothingModeNone` and `SmoothingModeAntiAlias`.
const NOT_SMOOTH: i32 = 3;
const SMOOTH: i32 = 4;

/// What was saved is recovered with the function that corresponds to how it was saved.
#[derive(Clone, Copy, PartialEq)]
pub enum Saved {
    State,
    Container,
}

impl Graphics {
    fn new(target: Target, density: f32) -> Self {
        Self {
            target,
            state: State::new(),
            saved: Vec::new(),
            density,
            canvas: None,
            lent: None,
            window: None,
        }
    }

    /// On the pixels of an image, which has to last longer.
    pub fn on(image: &mut Image) -> Self {
        Self::new(Target::Image(image), 96.0)
    }

    pub fn traced(trace: Trace, density: f32) -> Self {
        Self::new(Target::Trace(trace), density)
    }

    /// The only drawing there can be on a metafile, while it is new.
    pub fn on_metafile(image: &mut Image) -> Result<Self> {
        let place: *mut Image = image;
        let metafile = image.metafile.as_mut().ok_or(Failure::InvalidParameter)?;
        let mut recorder = metafile.start()?;
        recorder.image = place;
        let density = recorder.logical[0] as f32;
        Ok(Self::new(Target::Recorder(recorder), density))
    }

    /// The image is deleted before the drawing.
    pub fn forget_image(&mut self) {
        if let Target::Recorder(recorder) = &mut self.target {
            recorder.image = core::ptr::null_mut();
        }
    }

    pub fn recorder(&mut self) -> Option<&mut Recorder> {
        match &mut self.target {
            Target::Recorder(recorder) => Some(recorder),
            _ => None,
        }
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.target, Target::Recorder(_))
    }

    /// What has been drawn, if it was only a trace.
    pub fn touched(&self) -> Option<Area> {
        match &self.target {
            Target::Trace(trace) => trace.touched,
            _ => None,
        }
    }

    /// Records something: `write` for GDI+ and `play` for GDI.
    pub fn record(
        &mut self,
        write: impl FnOnce(&mut Recorder),
        play: impl FnOnce(&mut Self) -> Result,
    ) -> Result {
        if self.lent.is_some() {
            return Err(Failure::Busy);
        }
        let Target::Recorder(recorder) = &mut self.target else {
            return Err(Failure::Generic);
        };
        recorder.draw(&self.state, self.density, write, play)
    }

    /// From program coordinates to pixels.
    pub fn view(&self) -> Matrix {
        self.state.view(self.density)
    }

    pub fn save(&mut self, kind: Saved) -> u32 {
        self.saved.push((kind, self.state.clone()));
        self.saved.len() as u32
    }

    /// Goes back to how it was when saved, and forgets whatever was saved afterwards.
    pub fn restore(&mut self, kind: Saved, saved: u32) {
        let index = (saved as usize).wrapping_sub(1);
        if let Some((own, state)) = self.saved.get(index)
            && *own == kind
        {
            self.state = state.clone();
            self.saved.truncate(index);
        }
    }

    /// What has to be added for the center of pixel (0, 0) to be in its place: by default, at
    /// coordinate zero; otherwise, at 0.5.
    pub fn half(&self) -> f32 {
        const HIGH_QUALITY: i32 = 2;
        const HALF: i32 = 4;
        match self.state.offset {
            HIGH_QUALITY | HALF => 0.0,
            _ => 0.5,
        }
    }

    pub fn lens(&self) -> Lens {
        Lens {
            view: self.view(),
            center: 0.5 - self.half(),
            origin: self.state.origin,
            interpolation: self.state.interpolation,
        }
    }

    /// The pixels that can be touched.
    pub fn limits(&self) -> Area {
        let all = match self.target {
            // SAFETY: the program does not delete the image while it draws on it.
            Target::Image(image) => unsafe { &*image }.area(),
            // SAFETY: nor the context.
            Target::Context(context) => unsafe { gdi::limits(context) },
            Target::Recorder(_) | Target::Trace(_) => Trace::LIMITS,
        };
        let clip = self.state.clipped();
        match clip.is_everything() {
            true => all,
            false => all.within(&clip.area()),
        }
    }

    /// Draws on those pixels. Those of a context are copied, changed and returned.
    pub fn draw(&mut self, area: Area, paint: impl FnOnce(&Surface, &State, Area)) -> Result {
        if self.lent.is_some() {
            return Err(Failure::Busy);
        }
        let area = area.within(&self.limits());
        if area.is_empty() {
            return Ok(());
        }
        let whole;
        let state = match self.state.outer.is_everything() {
            true => &self.state,
            false => {
                whole = State {
                    clip: self.state.clipped(),
                    ..self.state.clone()
                };
                &whole
            }
        };
        match &mut self.target {
            Target::Image(image) => {
                let image = *image;
                // SAFETY: it is the one of this drawing, and `area` fits in it.
                let surface = unsafe { &*image }.surface();
                paint(&surface, state, area);
            }
            // What has no steps of its own is recorded as an image.
            Target::Recorder(_) => {
                let image = painted(area, state, paint)?;
                let state = State::new();
                let before = core::mem::replace(&mut self.state, state);
                let answer = self.place(&image, area.left, area.top);
                self.state = before;
                return answer;
            }
            Target::Trace(trace) => {
                trace.touch(area);
                if trace.is_drawn {
                    let image = painted(area, state, paint)?;
                    let rows = (0..image.height).flat_map(|y| image.row(y));
                    let colors: Vec<u32> = rows.map(surface::multiply).collect();
                    gdi::blend(trace.context, &area, &colors)?;
                }
            }
            Target::Context(context) => {
                let context = *context;
                let (width, height) = (area.width() as i32, area.bottom - area.top);
                let canvas = match self.canvas.take() {
                    Some(canvas) if canvas.width >= width && canvas.height >= height => canvas,
                    old => {
                        // It is rounded so as not to make another one for one more pixel.
                        let (wide, high) = old.map_or((0, 0), |old| (old.width, old.height));
                        let side = |new: i32, old: i32| (new.max(old) + 63) & !63;
                        Canvas::new(side(width, wide), side(height, high))?
                    }
                };
                // SAFETY: the contexts are valid, and `area` fits in the canvas.
                unsafe {
                    canvas.take(context, &area);
                    let surface = Surface {
                        data: canvas.bits,
                        stride: canvas.width as isize * 4,
                        format: surface::RGB_32,
                        palette: &[],
                        left: area.left,
                        top: area.top,
                    };
                    paint(&surface, state, area);
                    canvas.give_back(context, &area);
                }
                self.canvas = Some(canvas);
            }
        }
        Ok(())
    }

    /// Fills polygons that are already in pixels.
    fn fill(&mut self, polygons: &[Vec<Point>], mode: i32, edges: Edges, brush: &Brush) -> Result {
        const COPY: i32 = surface::COPY;
        if let Target::Trace(trace) = &mut self.target {
            // Windows counts what is clipped too.
            let whole = Area::around(polygons).within(&Trace::LIMITS);
            if !whole.is_empty() {
                trace.touch(whole);
            }
        }
        // GDI knows how to fill with a color that hides what is below.
        let color = match (brush, self.state.mode) {
            (Brush::Solid(color), COPY) => Some(*color),
            _ => brush.opaque(),
        };
        if let (Target::Trace(trace), Some(color)) = (&mut self.target, color) {
            let clip = self.state.clipped();
            let whole = Area::around(polygons).within(&Trace::LIMITS);
            let area = match clip.is_everything() {
                true => whole,
                false => whole.within(&clip.area()),
            };
            if area.is_empty() || !trace.is_drawn {
                return Ok(());
            }
            let clip = (!clip.is_everything()).then_some(&clip);
            return gdi::polygons(trace.context, polygons, mode == WINDING, color, clip);
        }
        let paint = brush.ready(&self.lens());
        let placed;
        let mut polygons = polygons;
        if edges != Edges::Letters {
            placed = next_part(polygons);
            polygons = &placed;
        }
        self.draw(Area::around(polygons), |surface, state, area| {
            cover(polygons, mode == WINDING, edges, &area, |y, mask| {
                state.clip.clip(y, area.left, mask);
                let color = |x: usize| paint.color(area.left + x as i32, y);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, mask, state.mode, color) };
            });
        })
    }

    pub fn fill_path(&mut self, path: &Path, brush: &Brush) -> Result {
        if self.is_recording() {
            return self.record(
                |recorder| recorder.fill(path, brush),
                |shadow| shadow.fill_path(path, brush),
            );
        }
        let half = self.half();
        let view = self.view().then(&Matrix::moving(half, half));
        let edges = self.state.edges();
        let mut polygons = path.polygons(&view);
        if edges == Edges::Sharp {
            near_rectangle(&mut polygons);
        }
        self.fill(&polygons, path.mode, edges, brush)
    }

    /// The same with letters, which have their own mode for the edges.
    pub fn fill_text(&mut self, path: &Path, brush: &Brush) -> Result {
        let is_sharp = matches!(self.state.hint, 1 | 2);
        let edges = if is_sharp {
            Edges::Sharp
        } else {
            Edges::Letters
        };
        self.fill(&path.polygons(&self.view()), path.mode, edges, brush)
    }

    /// Strokes a path with a pen.
    pub fn stroke(&mut self, path: &Path, pen: &Pen) -> Result {
        if self.is_recording() {
            return self.record(
                |recorder| recorder.stroke(path, pen),
                |shadow| shadow.stroke(path, pen),
            );
        }
        let view = self.view();
        if pen.unit == 0 {
            return self.stroke_in(path, pen, pen.width, view);
        }
        // The width does not change with the scale of the drawing.
        let mut placed = path.clone();
        placed.transform(&view);
        let width = pen.width * pixels(pen.unit, self.density);
        self.stroke_in(&placed, pen, width, Matrix::SAME)
    }

    fn stroke_in(&mut self, path: &Path, pen: &Pen, width: f32, view: Matrix) -> Result {
        let scale = view.scale();
        let is_smooth = self.state.is_smooth();
        let is_thin = width * scale <= 1.0;
        // Less than one pixel is not visible: GDI+ always strokes at least one.
        let width = match is_thin && scale > 0.0 {
            true => 1.0 / scale,
            false => width,
        };
        // Pixel by pixel it would not be possible to enlarge it.
        let is_traced = matches!(self.target, Target::Trace(_));
        if is_thin && !is_smooth && !is_traced {
            let mut figures = pen.lines(path.flatten(&Matrix::SAME, 0.25 / scale), width);
            for point in figures.iter_mut().flat_map(|figure| &mut figure.points) {
                *point = view.apply(*point);
            }
            let mut dots = Vec::new();
            // The last pixel of each dash is not shown; otherwise, it would cover the gap.
            let is_dashed = !pen.dashes().is_empty();
            for figure in figures {
                let count = figure.points.len();
                let next = |at: usize| match at + 1 {
                    next if next < count => Some(figure.points[next]),
                    _ if figure.is_closed => Some(figure.points[0]),
                    _ => None,
                };
                for at in 0..count {
                    if let Some(to) = next(at) {
                        let is_open = is_dashed && at + 2 == count && !figure.is_closed;
                        thin_line(figure.points[at], to, is_open, &mut dots);
                    }
                }
            }
            return self.fill(&dots, WINDING, Edges::Sharp, &pen.brush);
        }
        let half = self.half();
        let to_pixels = view.then(&Matrix::moving(half, half));
        if let (true, &[from, to]) = (is_thin && pen.is_plain(), path.points()) {
            let ends = [from, to].map(|point| to_pixels.apply(point));
            return self.fill(
                &[thin_smooth_line(ends)],
                WINDING,
                self.state.edges(),
                &pen.brush,
            );
        }
        let figures = path.flatten(&Matrix::SAME, FLATNESS / scale);
        let polygons = pen.outline(figures, width).polygons(&to_pixels);
        self.fill(&polygons, WINDING, self.state.edges(), &pen.brush)
    }
}

/// What is drawn in some pixels where there was nothing.
fn painted(area: Area, state: &State, paint: impl FnOnce(&Surface, &State, Area)) -> Result<Image> {
    let mut image = Image::new(area.width() as i32, area.bottom - area.top, surface::ARGB)?;
    let mut surface = image.surface();
    (surface.left, surface.top) = (area.left, area.top);
    paint(&surface, state, area);
    image.density = (96.0, 96.0);
    Ok(image)
}

impl Graphics {
    /// Everything of a color, if it is not clipped.
    pub fn clear(&mut self, color: u32) -> Result {
        let area = match &self.target {
            Target::Recorder(_) => {
                return self.record(
                    |recorder| recorder.clear(color),
                    |shadow| shadow.clear(color),
                );
            }
            Target::Trace(trace) => {
                let (right, bottom) = gdi::size(trace.context);
                Area {
                    left: 0,
                    top: 0,
                    right,
                    bottom,
                }
            }
            _ => self.limits(),
        };
        self.draw(area, |surface, state, area| {
            let mut mask = alloc::vec![0; area.width()];
            for y in area.top..area.bottom {
                mask.fill(255);
                state.clip.clip(y, area.left, &mut mask);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, &mask, surface::COPY, |_| color) };
            }
        })
    }

    /// `GdipGetDC` of a metafile.
    pub fn lend(&mut self) -> Result<u64> {
        let context = self.recorder().ok_or(Failure::Generic)?.lend()?;
        self.lent = Some(Lent::Same);
        Ok(context)
    }

    pub fn recover(&mut self) -> Result {
        self.lent = None;
        self.recorder().ok_or(Failure::Generic)?.recover();
        Ok(())
    }
}

/// How many pixels a unit measures.
pub fn pixels(unit: i32, density: f32) -> f32 {
    match unit {
        3 => density / 72.0,
        4 => density,
        5 => density / 300.0,
        6 => density / 25.4,
        _ => 1.0,
    }
}

/// The pixels of a one-pixel-wide line, as squares. They include both ends, except the last one if
/// it is `is_open`.
fn thin_line(from: Point, to: Point, is_open: bool, dots: &mut Vec<Vec<Point>>) {
    let mut square = |left: i32, top: i32, right: i32, bottom: i32| {
        let [left, top, right, bottom] = [left, top, right, bottom].map(|edge| edge as f32);
        dots.push(alloc::vec![
            Point::new(left, top),
            Point::new(right, top),
            Point::new(right, bottom),
            Point::new(left, bottom),
        ]);
    };
    /// There is no bitmap beyond this.
    const FAR: f32 = 32_768.0;
    // At the exact half, the lower pixel wins.
    let place = |value: f32| libm::ceilf(value.clamp(-FAR, FAR) - 0.5) as i32;
    // Between the ends, the one on the side it starts from: top or left.
    let between = |value: f32, is_falling: bool| match is_falling {
        true => libm::floorf(value.clamp(-FAR, FAR) + 0.5) as i32,
        false => place(value),
    };
    // The pixels from one end to the other.
    let steps = |from: i32, to: i32| {
        let end = is_open as i32;
        match from <= to {
            true => from..to + 1 - end,
            false => to + end..from + 1,
        }
    };
    let (x1, y1, x2, y2) = (place(from.x), place(from.y), place(to.x), place(to.y));
    if x1 == x2 && y1 == y2 {
        // A point is visible even if it starts and ends in the same pixel.
        square(x1, y1, x1 + 1, y1 + 1);
        return;
    }
    if x1 == x2 {
        let rows = steps(y1, y2);
        square(x1, rows.start, x1 + 1, rows.end);
        return;
    }
    if y1 == y2 {
        let columns = steps(x1, x2);
        square(columns.start, y1, columns.end, y1 + 1);
        return;
    }
    let (wide, high) = (to.x - from.x, to.y - from.y);
    if f32::abs(wide) >= f32::abs(high) {
        for x in steps(x1, x2) {
            let along = ((x as f32 - from.x) / wide).clamp(0.0, 1.0);
            let y = between(from.y + along * high, wide * high < 0.0);
            square(x, y, x + 1, y + 1);
        }
    } else {
        for y in steps(y1, y2) {
            let along = ((y as f32 - from.y) / high).clamp(0.0, 1.0);
            let x = between(from.x + along * wide, wide * high < 0.0);
            square(x, y, x + 1, y + 1);
        }
    }
}

/// The same line, antialiased. Its width is measured vertically or horizontally, not across, so it
/// comes out thinner on diagonals; and it sticks out a little at the ends.
fn thin_smooth_line([from, to]: [Point; 2]) -> Vec<Point> {
    const HALF: f32 = 0.5;
    const BEYOND: f32 = 0.25;
    let (wide, high) = (to.x - from.x, to.y - from.y);
    let long = f32::abs(wide).max(f32::abs(high));
    if long == 0.0 {
        return Vec::new();
    }
    let (along, down) = (wide / long * BEYOND, high / long * BEYOND);
    let (from, to) = (
        Point::new(from.x - along, from.y - down),
        Point::new(to.x + along, to.y + down),
    );
    let (x, y) = match f32::abs(wide) >= f32::abs(high) {
        true => (0.0, HALF),
        false => (HALF, 0.0),
    };
    alloc::vec![
        Point::new(from.x - x, from.y - y),
        Point::new(to.x - x, to.y - y),
        Point::new(to.x + x, to.y + y),
        Point::new(from.x + x, from.y + y),
    ]
}

pub unsafe fn fill(graphics: *mut Graphics, brush: *mut Brush, path: &Path) -> Result {
    unsafe { at(graphics)?.fill_path(path, at(brush)?) }
}

pub unsafe fn stroke(graphics: *mut Graphics, pen: *mut Pen, path: &Path) -> Result {
    unsafe { at(graphics)?.stroke(path, at(pen)?) }
}

pub fn rectangle(rect: Rect) -> Path {
    let mut path = Path::new(WINDING);
    path.rectangle(rect);
    path
}

fn ellipse(rect: Rect) -> Path {
    let mut path = Path::new(WINDING);
    path.ellipse(rect);
    path
}

fn lines(points: &[Point]) -> Path {
    let mut path = Path::new(WINDING);
    path.lines(points);
    path
}

fn polygon(points: &[Point], mode: i32) -> Path {
    let mut path = Path::new(mode);
    path.polygon(points);
    path
}

unsafe fn whole(points: *const WholePoint, count: i32) -> Result<Vec<Point>> {
    Ok(unsafe { list(points, count) }?
        .iter()
        .map(|&point| point.into())
        .collect())
}

/// A property that is stored and read as is.
macro_rules! modes {
    ($($set:ident $get:ident $field:ident: $kind:ty;)*) => { api! { $(
        fn $set(graphics: *mut Graphics, value: $kind) {
            at(graphics)?.state.$field = value;
        }

        fn $get(graphics: *mut Graphics, target: *mut $kind) {
            put(target, at(graphics)?.state.$field)?;
        }
    )* } };
}

modes! {
    GdipSetTextRenderingHint GdipGetTextRenderingHint hint: i32;
    GdipSetCompositingMode GdipGetCompositingMode mode: i32;
    GdipSetCompositingQuality GdipGetCompositingQuality quality: i32;
    GdipSetPixelOffsetMode GdipGetPixelOffsetMode offset: i32;
    GdipSetPageScale GdipGetPageScale scale: f32;
}

api! {
    fn GdipSetSmoothingMode(graphics: *mut Graphics, mode: i32) {
        at(graphics)?.state.set_smoothing(mode)?;
    }

    fn GdipGetSmoothingMode(graphics: *mut Graphics, target: *mut i32) {
        put(target, at(graphics)?.state.smoothing)?;
    }

    fn GdipSetRenderingOrigin(graphics: *mut Graphics, x: i32, y: i32) {
        at(graphics)?.state.origin = (x, y);
    }

    fn GdipGetRenderingOrigin(graphics: *mut Graphics, x: *mut i32, y: *mut i32) {
        let origin = at(graphics)?.state.origin;
        put(x, origin.0)?;
        put(y, origin.1)?;
    }

    fn GdipCreateFromHDC(context: u64, target: *mut *mut Graphics) {
        if context == 0 {
            return Err(Failure::OutOfMemory);
        }
        give(target, Graphics::new(Target::Context(context), gdi::density(context)))?;
    }

    fn GdipCreateFromHDC2(context: u64, _printer: u64, target: *mut *mut Graphics) {
        if context == 0 {
            return Err(Failure::OutOfMemory);
        }
        give(target, Graphics::new(Target::Context(context), gdi::density(context)))?;
    }

    fn GdipCreateFromHWND(window: u64, target: *mut *mut Graphics) {
        let mut graphics = Graphics::new(Target::Context(gdi::window(window)?), 96.0);
        graphics.window = Some(window);
        give(target, graphics)?;
    }

    fn GdipCreateFromHWNDICM(window: u64, target: *mut *mut Graphics) {
        let mut graphics = Graphics::new(Target::Context(gdi::window(window)?), 96.0);
        graphics.window = Some(window);
        give(target, graphics)?;
    }

    fn GdipGetImageGraphicsContext(image: *mut Image, target: *mut *mut Graphics) {
        if at(image)?.metafile.is_some() {
            let place = Box::into_raw(Box::new(Graphics::on_metafile(at(image)?)?));
            if let Some(metafile) = &mut at(image)?.metafile {
                metafile.set_graphics(place);
            }
            return put(target, place);
        }
        let format = at(image)?.format;
        if format == surface::ARGB_1555 {
            return Err(Failure::OutOfMemory);
        }
        let density = at(image)?.density.0;
        give(target, Graphics::new(Target::Image(image), density))?;
    }

    fn GdipDeleteGraphics(graphics: *mut Graphics) {
        discard(graphics)?;
    }

    fn GdipFlush(graphics: *mut Graphics, _wait: i32) {
        at(graphics)?;
    }

    fn GdipGetDpiX(graphics: *mut Graphics, target: *mut f32) {
        put(target, at(graphics)?.density)?;
    }

    fn GdipGetDpiY(graphics: *mut Graphics, target: *mut f32) {
        put(target, at(graphics)?.density)?;
    }

    fn GdipSetPageUnit(graphics: *mut Graphics, unit: i32) {
        // `UnitWorld` is not valid here.
        if !(1..=6).contains(&unit) {
            return Err(Failure::InvalidParameter);
        }
        at(graphics)?.state.unit = unit;
    }

    fn GdipGetPageUnit(graphics: *mut Graphics, target: *mut i32) {
        put(target, at(graphics)?.state.unit)?;
    }

    fn GdipSetInterpolationMode(graphics: *mut Graphics, mode: i32) {
        at(graphics)?.state.set_interpolation(mode)?;
    }

    fn GdipGetInterpolationMode(graphics: *mut Graphics, target: *mut i32) {
        put(target, at(graphics)?.state.interpolation)?;
    }

    fn GdipSetWorldTransform(graphics: *mut Graphics, matrix: *mut Matrix) {
        at(graphics)?.state.world = *at(matrix)?;
    }

    fn GdipGetWorldTransform(graphics: *mut Graphics, matrix: *mut Matrix) {
        *at(matrix)? = at(graphics)?.state.world;
    }

    fn GdipResetWorldTransform(graphics: *mut Graphics) {
        at(graphics)?.state.world = Matrix::SAME;
    }

    fn GdipMultiplyWorldTransform(graphics: *mut Graphics, matrix: *mut Matrix, order: i32) {
        let matrix = *at(matrix)?;
        at(graphics)?.state.world.join(&matrix, order);
    }

    fn GdipTranslateWorldTransform(graphics: *mut Graphics, x: f32, y: f32, order: i32) {
        at(graphics)?.state.world.join(&Matrix::moving(x, y), order);
    }

    fn GdipScaleWorldTransform(graphics: *mut Graphics, x: f32, y: f32, order: i32) {
        at(graphics)?.state.world.join(&Matrix::scaling(x, y), order);
    }

    fn GdipRotateWorldTransform(graphics: *mut Graphics, degrees: f32, order: i32) {
        at(graphics)?.state.world.join(&Matrix::turning(degrees), order);
    }

    fn GdipSaveGraphics(graphics: *mut Graphics, target: *mut u32) {
        put(target, at(graphics)?.save(Saved::State))?;
    }

    fn GdipRestoreGraphics(graphics: *mut Graphics, saved: u32) {
        at(graphics)?.restore(Saved::State, saved);
    }

    fn GdipGraphicsClear(graphics: *mut Graphics, color: u32) {
        at(graphics)?.clear(color)?;
    }

    fn GdipGetDC(graphics: *mut Graphics, target: *mut u64) {
        let graphics = at(graphics)?;
        if graphics.lent.is_some() {
            return Err(Failure::Busy);
        }
        if graphics.is_recording() {
            return put(target, graphics.lend()?);
        }
        let (context, lent) = match &graphics.target {
            Target::Context(context) => (*context, Lent::Same),
            Target::Recorder(_) | Target::Trace(_) => return Err(Failure::Generic),
            Target::Image(image) => {
                let image = &**image;
                let canvas = Canvas::new(image.width, image.height)?;
                let mut colors = Vec::new();
                for y in 0..image.height {
                    colors.extend(image.row(y));
                }
                canvas.bits.cast::<u32>().copy_from_nonoverlapping(colors.as_ptr(), colors.len());
                (canvas.context, Lent::Copy(canvas, colors))
            }
        };
        put(target, context)?;
        graphics.lent = Some(lent);
    }

    /// What GDI has changed in the copy goes to the image. GDI knows nothing about opacity, so what
    /// it touches becomes opaque.
    fn GdipReleaseDC(graphics: *mut Graphics, _context: u64) {
        let graphics = at(graphics)?;
        let lent = graphics.lent.take().ok_or(Failure::InvalidParameter)?;
        if graphics.is_recording() {
            return graphics.recover();
        }
        if let (Lent::Copy(canvas, before), Target::Image(image)) = (lent, &graphics.target) {
            let image = &mut **image;
            let after = core::slice::from_raw_parts(canvas.bits.cast::<u32>(), before.len());
            let width = image.width as usize;
            for (index, (&old, &new)) in before.iter().zip(after).enumerate() {
                if old != new {
                    image.set((index % width) as i32, (index / width) as i32, new | 0xFF00_0000);
                }
            }
        }
    }

    fn GdipFillPath(graphics: *mut Graphics, brush: *mut Brush, path: *mut Path) {
        fill(graphics, brush, at(path)?)?;
    }

    fn GdipDrawPath(graphics: *mut Graphics, pen: *mut Pen, path: *mut Path) {
        stroke(graphics, pen, at(path)?)?;
    }

    fn GdipFillRectangle(
        graphics: *mut Graphics, brush: *mut Brush, x: f32, y: f32, width: f32, height: f32,
    ) {
        fill(graphics, brush, &rectangle(Rect::new(x, y, width, height)))?;
    }

    fn GdipFillRectangleI(
        graphics: *mut Graphics, brush: *mut Brush, x: i32, y: i32, width: i32, height: i32,
    ) {
        fill(graphics, brush, &rectangle(WholeRect { x, y, width, height }.into()))?;
    }

    fn GdipFillRectangles(
        graphics: *mut Graphics, brush: *mut Brush, rects: *const Rect, count: i32,
    ) {
        for &rect in list(rects, count)? {
            fill(graphics, brush, &rectangle(rect))?;
        }
    }

    fn GdipFillRectanglesI(
        graphics: *mut Graphics, brush: *mut Brush, rects: *const WholeRect, count: i32,
    ) {
        for &rect in list(rects, count)? {
            fill(graphics, brush, &rectangle(rect.into()))?;
        }
    }

    fn GdipDrawRectangle(
        graphics: *mut Graphics, pen: *mut Pen, x: f32, y: f32, width: f32, height: f32,
    ) {
        stroke(graphics, pen, &rectangle(Rect::new(x, y, width, height)))?;
    }

    fn GdipDrawRectangleI(
        graphics: *mut Graphics, pen: *mut Pen, x: i32, y: i32, width: i32, height: i32,
    ) {
        stroke(graphics, pen, &rectangle(WholeRect { x, y, width, height }.into()))?;
    }

    fn GdipFillEllipse(
        graphics: *mut Graphics, brush: *mut Brush, x: f32, y: f32, width: f32, height: f32,
    ) {
        fill(graphics, brush, &ellipse(Rect::new(x, y, width, height)))?;
    }

    fn GdipFillEllipseI(
        graphics: *mut Graphics, brush: *mut Brush, x: i32, y: i32, width: i32, height: i32,
    ) {
        fill(graphics, brush, &ellipse(WholeRect { x, y, width, height }.into()))?;
    }

    fn GdipDrawEllipse(
        graphics: *mut Graphics, pen: *mut Pen, x: f32, y: f32, width: f32, height: f32,
    ) {
        stroke(graphics, pen, &ellipse(Rect::new(x, y, width, height)))?;
    }

    fn GdipDrawEllipseI(
        graphics: *mut Graphics, pen: *mut Pen, x: i32, y: i32, width: i32, height: i32,
    ) {
        stroke(graphics, pen, &ellipse(WholeRect { x, y, width, height }.into()))?;
    }

    fn GdipDrawLine(
        graphics: *mut Graphics, pen: *mut Pen, x1: f32, y1: f32, x2: f32, y2: f32,
    ) {
        stroke(graphics, pen, &lines(&[Point::new(x1, y1), Point::new(x2, y2)]))?;
    }

    fn GdipDrawLineI(
        graphics: *mut Graphics, pen: *mut Pen, x1: i32, y1: i32, x2: i32, y2: i32,
    ) {
        let points = [WholePoint { x: x1, y: y1 }, WholePoint { x: x2, y: y2 }];
        stroke(graphics, pen, &lines(&points.map(Point::from)))?;
    }

    fn GdipDrawLines(
        graphics: *mut Graphics, pen: *mut Pen, points: *const Point, count: i32,
    ) {
        stroke(graphics, pen, &lines(list(points, count)?))?;
    }

    fn GdipDrawLinesI(
        graphics: *mut Graphics, pen: *mut Pen, points: *const WholePoint, count: i32,
    ) {
        stroke(graphics, pen, &lines(&whole(points, count)?))?;
    }

    fn GdipDrawPolygon(
        graphics: *mut Graphics, pen: *mut Pen, points: *const Point, count: i32,
    ) {
        stroke(graphics, pen, &polygon(list(points, count)?, 0))?;
    }

    fn GdipDrawPolygonI(
        graphics: *mut Graphics, pen: *mut Pen, points: *const WholePoint, count: i32,
    ) {
        stroke(graphics, pen, &polygon(&whole(points, count)?, 0))?;
    }

    fn GdipFillPolygon(
        graphics: *mut Graphics, brush: *mut Brush, points: *const Point, count: i32, mode: i32,
    ) {
        fill(graphics, brush, &polygon(list(points, count)?, mode))?;
    }

    fn GdipFillPolygonI(
        graphics: *mut Graphics, brush: *mut Brush, points: *const WholePoint, count: i32,
        mode: i32,
    ) {
        fill(graphics, brush, &polygon(&whole(points, count)?, mode))?;
    }
}
