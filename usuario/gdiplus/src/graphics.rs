//! Donde se dibuja: un mapa de bits o un contexto de GDI, con su vista, su recorte y sus modos.

use crate::bitmap::Image;
use crate::brush::{Brush, Pen};
use crate::gdi::{self, Canvas};
use crate::matrix::Matrix;
use crate::path::{Path, WINDING};
use crate::raster::{Area, cover};
use crate::region::Region;
use crate::surface::{self, Surface};
use crate::{
    Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, discard, give, list, put,
};
use alloc::vec::Vec;
use tiny_skia_path::{LineCap, LineJoin, PathSegment, Stroke, StrokeDash};

enum Target {
    Image(*mut Image),
    Context(u64),
}

/// Lo que guarda `GdipSaveGraphics`.
#[derive(Clone)]
pub struct State {
    world: Matrix,
    /// En píxeles.
    pub clip: Region,
    smoothing: i32,
    pub hint: i32,
    pub mode: i32,
    quality: i32,
    pub interpolation: i32,
    offset: i32,
    unit: i32,
    scale: f32,
}

pub struct Graphics {
    target: Target,
    pub state: State,
    saved: Vec<State>,
    pub density: f32,
    /// Donde se dibuja lo que va a un contexto, antes de pasarlo.
    canvas: Option<Canvas>,
    /// El contexto que se ha dado al programa con `GdipGetDC`. Mientras lo tenga, no se puede
    /// dibujar.
    lent: Option<Lent>,
}

enum Lent {
    Same,
    /// Una copia de la imagen, y los colores que tenía al darla.
    Copy(Canvas, Vec<u32>),
}

impl Graphics {
    fn new(target: Target, density: f32) -> Self {
        Self {
            target,
            state: State {
                world: Matrix::SAME,
                clip: Region::everything(),
                smoothing: 0,
                hint: 0,
                mode: 0,
                quality: 0,
                interpolation: 3,
                offset: 0,
                unit: 1,
                scale: 1.0,
            },
            saved: Vec::new(),
            density,
            canvas: None,
            lent: None,
        }
    }

    /// De las coordenadas del programa a píxeles.
    pub fn view(&self) -> Matrix {
        let State {
            world, unit, scale, ..
        } = self.state;
        let size = pixels(unit, self.density) * scale;
        match size {
            1.0 => world,
            _ => world.then(&Matrix::scaling(size, size)),
        }
    }

    /// Lo que hay que sumar para que el centro del píxel (0, 0) esté en su sitio: por
    /// defecto, en la coordenada cero; si no, en 0,5.
    pub fn half(&self) -> f32 {
        const HIGH_QUALITY: i32 = 2;
        const HALF: i32 = 4;
        match self.state.offset {
            HIGH_QUALITY | HALF => 0.0,
            _ => 0.5,
        }
    }

    fn is_smooth(&self) -> bool {
        matches!(self.state.smoothing, 2 | 4 | 5)
    }

    /// Los píxeles que se pueden tocar.
    fn limits(&self) -> Area {
        let all = match self.target {
            // SAFETY: el programa no borra la imagen mientras dibuja en ella.
            Target::Image(image) => unsafe { &*image }.area(),
            // SAFETY: ni el contexto.
            Target::Context(context) => unsafe { gdi::limits(context) },
        };
        match self.state.clip.is_everything() {
            true => all,
            false => all.within(&self.state.clip.area()),
        }
    }

    /// Dibuja en esos píxeles. Los de un contexto se copian, se cambian y se devuelven.
    pub fn draw(&mut self, area: Area, paint: impl FnOnce(&Surface, &State, Area)) -> Result {
        if self.lent.is_some() {
            return Err(Failure::Busy);
        }
        let area = area.within(&self.limits());
        if area.is_empty() {
            return Ok(());
        }
        match self.target {
            Target::Image(image) => {
                // SAFETY: es la de este dibujo, y `area` cabe en ella.
                let surface = unsafe { &*image }.surface();
                paint(&surface, &self.state, area);
            }
            Target::Context(context) => {
                let (width, height) = (area.width() as i32, area.bottom - area.top);
                let canvas = match self.canvas.take() {
                    Some(canvas) if canvas.width >= width && canvas.height >= height => canvas,
                    old => {
                        // Se redondea para no hacer otro por un píxel más.
                        let (wide, high) = old.map_or((0, 0), |old| (old.width, old.height));
                        let side = |new: i32, old: i32| (new.max(old) + 63) & !63;
                        Canvas::new(side(width, wide), side(height, high))?
                    }
                };
                // SAFETY: los contextos valen, y `area` cabe en el lienzo.
                unsafe {
                    canvas.take(context, &area);
                    let surface = Surface {
                        data: canvas.bits,
                        stride: canvas.width as isize * 4,
                        format: surface::RGB_32,
                        left: area.left,
                        top: area.top,
                    };
                    paint(&surface, &self.state, area);
                    canvas.give_back(context, &area);
                }
                self.canvas = Some(canvas);
            }
        }
        Ok(())
    }

    /// Rellena polígonos que ya están en píxeles.
    fn fill(
        &mut self,
        polygons: &[Vec<Point>],
        mode: i32,
        is_smooth: bool,
        brush: &Brush,
    ) -> Result {
        self.draw(Area::around(polygons), |surface, state, area| {
            cover(polygons, mode == WINDING, is_smooth, &area, |y, mask| {
                state.clip.clip(y, area.left, mask);
                let color = |x: usize| brush.color(area.left + x as i32, y);
                // SAFETY: la fila está dentro de `area`.
                unsafe { surface.paint(area.left, y, mask, state.mode, color) };
            });
        })
    }

    pub fn fill_path(&mut self, path: &Path, brush: &Brush) -> Result {
        let half = self.half();
        let view = self.view().then(&Matrix::moving(half, half));
        self.fill(&path.polygons(&view), path.mode, self.is_smooth(), brush)
    }

    /// Traza un camino con una pluma.
    pub fn stroke(&mut self, path: &Path, pen: &Pen) -> Result {
        let view = self.view();
        if pen.unit == 0 {
            return self.stroke_in(path, pen, pen.width, view);
        }
        // El ancho no cambia con la escala del dibujo.
        let mut placed = path.clone();
        placed.transform(&view);
        let width = pen.width * pixels(pen.unit, self.density);
        self.stroke_in(&placed, pen, width, Matrix::SAME)
    }

    fn stroke_in(&mut self, path: &Path, pen: &Pen, width: f32, view: Matrix) -> Result {
        let scale = view.scale();
        let is_smooth = self.is_smooth();
        let is_thin = width * scale <= 1.0;
        // Menos de un píxel no se ve: GDI+ traza siempre al menos uno.
        let width = match is_thin && scale > 0.0 {
            true => 1.0 / scale,
            false => width,
        };
        let Some(mut line) = path.build() else {
            return Ok(());
        };
        if !pen.dashes().is_empty() {
            let dashes = pen.dashes().iter().map(|dash| dash * width).collect();
            let dash = StrokeDash::new(even(dashes), pen.offset * width);
            match dash.and_then(|dash| line.dash(&dash, scale)) {
                Some(dashed) => line = dashed,
                None => return Ok(()),
            }
        }
        if is_thin && !is_smooth {
            let figures = from_segments(&line).flatten(&view, 0.25);
            let mut dots = Vec::new();
            // De cada trazo no se ve el último píxel; si no, taparía el hueco.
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
            return self.fill(&dots, WINDING, false, &pen.brush);
        }
        let half = self.half();
        let to_pixels = view.then(&Matrix::moving(half, half));
        let is_whole = is_thin && pen.dashes().is_empty();
        if let (true, &[from, to]) = (is_whole, path.points()) {
            let ends = [from, to].map(|point| to_pixels.apply(point));
            return self.fill(&[thin_smooth_line(ends)], WINDING, true, &pen.brush);
        }
        let stroke = Stroke {
            width,
            miter_limit: pen.miter,
            line_cap: match pen.start {
                1 => LineCap::Square,
                2 => LineCap::Round,
                _ => LineCap::Butt,
            },
            line_join: match pen.join {
                1 => LineJoin::Bevel,
                2 => LineJoin::Round,
                _ => LineJoin::Miter,
            },
            dash: None,
        };
        let Some(outline) = line.stroke(&stroke, scale) else {
            return Ok(());
        };
        let polygons = from_segments(&outline).polygons(&to_pixels);
        self.fill(&polygons, WINDING, is_smooth, &pen.brush)
    }
}

/// Las rayas y los huecos van por parejas: una lista impar se repite.
fn even(mut dashes: Vec<f32>) -> Vec<f32> {
    if dashes.len() % 2 != 0 {
        dashes.extend_from_within(..);
    }
    dashes
}

/// Cuántos píxeles mide una unidad.
pub fn pixels(unit: i32, density: f32) -> f32 {
    match unit {
        3 => density / 72.0,
        4 => density,
        5 => density / 300.0,
        6 => density / 25.4,
        _ => 1.0,
    }
}

fn from_segments(path: &tiny_skia_path::Path) -> Path {
    let mut result = Path::new(WINDING);
    let mut last = Point::default();
    let convert = |point: tiny_skia_path::Point| Point::new(point.x, point.y);
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(to) => {
                result.start();
                last = convert(to);
                result.lines(&[last]);
            }
            PathSegment::LineTo(to) => {
                last = convert(to);
                result.lines(&[last]);
            }
            PathSegment::QuadTo(by, to) => {
                let (by, to) = (convert(by), convert(to));
                let near = |end: Point| {
                    let mix = |end: f32, by: f32| end + (by - end) * 2.0 / 3.0;
                    Point::new(mix(end.x, by.x), mix(end.y, by.y))
                };
                result.curve([last, near(last), near(to), to]);
                last = to;
            }
            PathSegment::CubicTo(one, other, to) => {
                result.curve([last, convert(one), convert(other), convert(to)]);
                last = convert(to);
            }
            PathSegment::Close => result.close(),
        }
    }
    result
}

/// Los píxeles de una línea de un píxel de ancho, como cuadrados. Tienen los dos extremos, salvo
/// el último si es `is_open`.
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
    /// Más allá no hay ningún mapa de bits.
    const FAR: f32 = 32_768.0;
    // En la mitad exacta gana el píxel menor.
    let place = |value: f32| libm::ceilf(value.clamp(-FAR, FAR) - 0.5) as i32;
    // Entre los extremos, el que esté del lado por donde se empieza: arriba o a la izquierda.
    let between = |value: f32, is_falling: bool| match is_falling {
        true => libm::floorf(value.clamp(-FAR, FAR) + 0.5) as i32,
        false => place(value),
    };
    // Los píxeles de un extremo al otro.
    let steps = |from: i32, to: i32| {
        let end = is_open as i32;
        match from <= to {
            true => from..to + 1 - end,
            false => to + end..from + 1,
        }
    };
    let (x1, y1, x2, y2) = (place(from.x), place(from.y), place(to.x), place(to.y));
    if x1 == x2 && y1 == y2 {
        // Un punto se ve aunque empiece y acabe en el mismo píxel.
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

/// La misma línea suavizada. Su ancho se mide a lo alto o a lo ancho, no de través, así que en
/// diagonal sale más fina; y sobresale un poco por los extremos.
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

unsafe fn fill(graphics: *mut Graphics, brush: *mut Brush, path: &Path) -> Result {
    unsafe { at(graphics)?.fill_path(path, at(brush)?) }
}

unsafe fn stroke(graphics: *mut Graphics, pen: *mut Pen, path: &Path) -> Result {
    unsafe { at(graphics)?.stroke(path, at(pen)?) }
}

fn rectangle(rect: Rect) -> Path {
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

/// Una propiedad que se guarda y se lee tal cual.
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
    GdipSetSmoothingMode GdipGetSmoothingMode smoothing: i32;
    GdipSetTextRenderingHint GdipGetTextRenderingHint hint: i32;
    GdipSetCompositingMode GdipGetCompositingMode mode: i32;
    GdipSetCompositingQuality GdipGetCompositingQuality quality: i32;
    GdipSetPixelOffsetMode GdipGetPixelOffsetMode offset: i32;
    GdipSetPageScale GdipGetPageScale scale: f32;
}

api! {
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

    fn GdipGetImageGraphicsContext(image: *mut Image, target: *mut *mut Graphics) {
        let format = at(image)?.format;
        if surface::is_indexed(format) || format == surface::ARGB_1555 {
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
        // `UnitWorld` no vale aquí.
        if !(1..=6).contains(&unit) {
            return Err(Failure::InvalidParameter);
        }
        at(graphics)?.state.unit = unit;
    }

    fn GdipGetPageUnit(graphics: *mut Graphics, target: *mut i32) {
        put(target, at(graphics)?.state.unit)?;
    }

    fn GdipSetInterpolationMode(graphics: *mut Graphics, mode: i32) {
        // Los tres primeros son nombres de otros.
        at(graphics)?.state.interpolation = match mode {
            0 | 1 => 3,
            2 => 7,
            3..=7 => mode,
            _ => return Err(Failure::InvalidParameter),
        };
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
        let graphics = at(graphics)?;
        graphics.saved.push(graphics.state.clone());
        put(target, graphics.saved.len() as u32)?;
    }

    /// Vuelve a como estaba al guardar, y olvida lo que se haya guardado después.
    fn GdipRestoreGraphics(graphics: *mut Graphics, saved: u32) {
        let graphics = at(graphics)?;
        let index = (saved as usize).wrapping_sub(1);
        if let Some(state) = graphics.saved.get(index) {
            graphics.state = state.clone();
            graphics.saved.truncate(index);
        }
    }

    fn GdipGraphicsClear(graphics: *mut Graphics, color: u32) {
        let graphics = at(graphics)?;
        let area = graphics.limits();
        graphics.draw(area, |surface, state, area| {
            let mut mask = alloc::vec![0; area.width()];
            for y in area.top..area.bottom {
                mask.fill(255);
                state.clip.clip(y, area.left, &mut mask);
                // SAFETY: la fila está dentro de `area`.
                unsafe { surface.paint(area.left, y, &mask, surface::COPY, |_| color) };
            }
        })?;
    }

    fn GdipGetDC(graphics: *mut Graphics, target: *mut u64) {
        let graphics = at(graphics)?;
        if graphics.lent.is_some() {
            return Err(Failure::Busy);
        }
        let (context, lent) = match graphics.target {
            Target::Context(context) => (context, Lent::Same),
            Target::Image(image) => {
                let image = &*image;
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

    /// Lo que GDI haya cambiado en la copia pasa a la imagen. GDI no sabe de opacidad, así que
    /// lo que toca queda opaco.
    fn GdipReleaseDC(graphics: *mut Graphics, _context: u64) {
        let graphics = at(graphics)?;
        let lent = graphics.lent.take().ok_or(Failure::InvalidParameter)?;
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
