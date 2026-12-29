//! What can be drawn, and how it ends up in the pixels. Each thing is an `Op`, which is done right
//! away or stored in a list (`ID2D1CommandList`).

use crate::bitmap::{self, Bitmap, in_units};
use crate::error::{CANNOT_DRAW, POP_DID_NOT_MATCH, UNBALANCED, WRONG_BRUSH, WRONG_STATE};
use crate::image::{self, Image, Scene};
use crate::lean::{Border, Lean, lean_with, placed};
use crate::owned::Owned;
use crate::patches::Patch;
use crate::picture::{self, Cells, Picture};
use crate::shape::Shape;
use crate::state::Drawing;
use crate::target::{Entry, Kept, State};
use crate::types::{
    Color, Ellipse, Format, Matrix, Point, Rect, Rounded, SAME, matrix_of, multiplied, transform,
};
use crate::{
    E_INVALIDARG, S_OK, brush, geometry, ink, list, metafile, patches, raster, stroke, text,
};
use alloc::sync::Arc;
use comun::window::Rect as Area;
use tiny_skia::{
    BlendMode, FillRule, Mask, Paint, Path, Pattern, Pixmap, PixmapPaint, Shader, SpreadMode,
    Transform,
};

#[derive(Clone)]
pub enum Figure {
    Line(Point, Point),
    Rectangle(Rect),
    Rounded(Rounded),
    Ellipse(Ellipse),
    Geometry(Owned),
    Mesh(Owned),
    /// The line and the nib.
    Ink(Owned, Owned),
}

impl Figure {
    pub fn shape(&self) -> Result<Shape, i32> {
        Ok(match self {
            Self::Line(from, to) => Shape::line(*from, *to),
            Self::Rectangle(rect) => Shape::rectangle(rect),
            Self::Rounded(rounded) => Shape::rounded(rounded),
            Self::Ellipse(ellipse) => Shape::ellipse(ellipse),
            // SAFETY: the objects are alive for as long as the figure is.
            Self::Geometry(geometry) => unsafe { geometry::shape(geometry.0) }?,
            Self::Mesh(mesh) if mesh.0 == 0 => return Err(E_INVALIDARG),
            // SAFETY: the same.
            Self::Mesh(mesh) => unsafe { geometry::mesh_shape(mesh.0) },
            // SAFETY: the same.
            Self::Ink(line, style) => unsafe { ink::shape(line.0, style.0) }?,
        })
    }
}

/// `D2D1_LAYER_PARAMETERS`, with its objects.
#[derive(Clone)]
pub struct Layer {
    pub bounds: Rect,
    pub mask: Owned,
    pub is_rough: u32,
    pub matrix: Matrix,
    pub opacity: f32,
    pub brush: Owned,
}

#[derive(Clone)]
pub enum Op {
    Clear(Option<Color>),
    /// The brush and, if it is not zero, the opacity one.
    Fill(Figure, Owned, Owned),
    /// The brush, the width and the style.
    Draw(Figure, Owned, f32, Owned),
    /// The bitmap that says how much is painted, the brush, where and which piece.
    Mask(Owned, Owned, Option<Rect>, Option<Rect>),
    Bitmap {
        bitmap: Owned,
        area: Option<Rect>,
        opacity: f32,
        how: u32,
        part: Option<Rect>,
        lean: Option<[f32; 16]>,
    },
    Glyphs(text::Run, Point, Owned),
    /// An underline, which is painted like the glyphs.
    Bar(Rect, Point, Owned),
    Image {
        image: Owned,
        at: Option<Point>,
        part: Option<Rect>,
        how: u32,
        mode: u32,
    },
    Gradients(Owned),
    /// Either moved somewhere, or a piece of it stretched to fill a rectangle.
    Metafile {
        file: Owned,
        at: Option<Point>,
        area: Option<Rect>,
        part: Option<Rect>,
    },
    PushClip(Rect, u32),
    PopClip,
    PushLayer(Layer),
    PopLayer,
}

impl Op {
    /// The same one with the brushes as they are now: the program can change them later.
    pub fn frozen(self) -> Self {
        // SAFETY: the brushes are alive for as long as the operation is.
        let own = |brush: Owned| unsafe { brush::copy(&brush) };
        match self {
            Self::Fill(figure, brush, opacity) => Self::Fill(figure, own(brush), own(opacity)),
            Self::Draw(figure, brush, width, style) => Self::Draw(figure, own(brush), width, style),
            Self::Mask(bitmap, brush, area, part) => Self::Mask(bitmap, own(brush), area, part),
            Self::Glyphs(run, origin, brush) => Self::Glyphs(run, origin, own(brush)),
            Self::Bar(rect, origin, brush) => Self::Bar(rect, origin, own(brush)),
            Self::PushLayer(layer) => Self::PushLayer(Layer {
                brush: own(layer.brush),
                ..layer
            }),
            other => other,
        }
    }
}

/// A stored operation, with the drawing state at the time.
#[derive(Clone)]
pub struct Step {
    pub drawing: Drawing,
    pub op: Op,
}

fn path_of(rect: &Rect) -> Option<Path> {
    Shape::rectangle(rect).path(false)
}

fn rule(shape: &Shape) -> FillRule {
    match shape.winding {
        true => FillRule::Winding,
        false => FillRule::EvenOdd,
    }
}

/// Paints a whole image.
fn fill_all(pixels: &mut Pixmap, shader: Shader, how: BlendMode, mask: Option<&Mask>) {
    let (width, height) = (pixels.width() as f32, pixels.height() as f32);
    let paint = Paint {
        shader,
        blend_mode: how,
        anti_alias: false,
        ..Paint::default()
    };
    if let Some(all) = tiny_skia::Rect::from_ltrb(0.0, 0.0, width, height) {
        pixels.fill_rect(all, &paint, Transform::identity(), mask);
    }
}

/// `D2D1_PRIMITIVE_BLEND`: how a figure is put over what is there.
mod blend {
    pub const OVER: u32 = 0;
    pub const COPY: u32 = 1;
    pub const LEAST: u32 = 2;
    pub const ADD: u32 = 3;
}

/// Blends two bytes according to how much is covered.
fn blended(how: u32, source: &[u8; 4], target: &[u8; 4], covered: u32) -> [u8; 4] {
    let over = |a: u32, b: u32| (a * b + 127) / 255;
    core::array::from_fn(|part| {
        let (own, before) = (source[part] as u32, target[part] as u32);
        let made = match how {
            blend::OVER => {
                // Coverage counts as opacity.
                let left = 255 - over(source[3] as u32, covered);
                return (over(own, covered) + over(before, left)).min(255) as u8;
            }
            blend::COPY => own,
            // The missing opacity does not count.
            blend::LEAST => {
                let left = 255 - over(source[3] as u32, covered);
                return (over(own, covered) + left).min(before) as u8;
            }
            blend::ADD => return (over(own, covered) + before).min(255) as u8,
            _ => return over(own, covered).max(before) as u8,
        };
        (over(made, covered) + over(before, 255 - covered)).min(255) as u8
    })
}

impl State {
    /// From the program's units to pixels.
    pub fn place(&self) -> Transform {
        let [x, y] = self.scale();
        transform(&self.drawing.matrix).post_scale(x, y)
    }

    /// The pixels in each unit.
    pub fn scale(&self) -> [f32; 2] {
        match self.drawing.in_pixels {
            0 => self.dpi.map(|dpi| dpi / 96.0),
            _ => [1.0; 2],
        }
    }

    /// The size of the pixels that really exist.
    pub fn room(&self) -> (u32, u32) {
        (self.size.width.max(1), self.size.height.max(1))
    }

    /// Does one thing, or stores it if drawing on a list.
    pub fn take(&mut self, op: Op) {
        let Some(list) = self.list() else {
            self.run(&op);
            return;
        };
        match &op {
            Op::PushClip(..) => self.stack.push(Entry::Clip(None)),
            Op::PushLayer(_) => self.stack.push(Entry::Layer(None, None)),
            Op::PopClip => self.pop_rect(),
            Op::PopLayer => self.pop_layer(),
            _ => {}
        }
        // SAFETY: the list is alive while it is being drawn on.
        unsafe {
            list::add(
                list.0,
                Step {
                    drawing: self.drawing,
                    op: op.frozen(),
                },
            );
        }
    }

    fn run(&mut self, op: &Op) {
        // SAFETY: the objects are alive for as long as the operation is.
        unsafe {
            match op {
                Op::Clear(color) => self.clear(*color),
                Op::Fill(figure, brush, opacity) => match figure.shape() {
                    Ok(_) if opacity.0 != 0 && !brush::is_bitmap(brush.0) => {
                        self.fail(WRONG_BRUSH);
                    }
                    Ok(shape) if opacity.0 != 0 => self.masked(
                        |state| state.fill_shape(&shape, brush.0),
                        |state, pixels| state.keep_brush(pixels, opacity.0, state.place()),
                    ),
                    Ok(shape) => self.fill_shape(&shape, brush.0),
                    Err(status) => self.fail(status),
                },
                Op::Draw(figure, brush, width, style) => match figure.shape() {
                    Ok(shape) => self.draw_shape(&shape, brush.0, *width, style.0),
                    Err(status) => self.fail(status),
                },
                Op::Mask(mask, brush, area, part) => {
                    let (area, part) = (area.as_ref(), part.as_ref());
                    self.with_bitmap(mask.0, area, part, (1.0, 1), |state, path, shader| {
                        state.masked(
                            |state| state.fill(path, FillRule::Winding, brush.0),
                            |_, pixels| fill_all(pixels, shader, BlendMode::DestinationIn, None),
                        );
                    });
                }
                Op::Bitmap {
                    bitmap,
                    area,
                    opacity,
                    how,
                    part,
                    lean,
                } => {
                    if *how > brush::BEST {
                        self.fail(E_INVALIDARG);
                        return;
                    }
                    let (area, part) = (area.as_ref(), part.as_ref());
                    match lean {
                        Some(lean) => self.leaning(bitmap.0, area, part, (*opacity, *how), lean),
                        None => self.with_bitmap(
                            bitmap.0,
                            area,
                            part,
                            (*opacity, *how),
                            |state, path, shader| state.fill_with(path, FillRule::Winding, shader),
                        ),
                    }
                }
                Op::Glyphs(run, origin, brush) => {
                    if let Some(shape) = run.outline() {
                        self.cover(shape, *origin, brush.0);
                    }
                }
                Op::Bar(rect, origin, brush) => {
                    self.cover(Shape::rectangle(rect), *origin, brush.0);
                }
                Op::Image {
                    image,
                    at,
                    part,
                    how,
                    mode,
                } => {
                    let status = self.image(image.0, *at, *part, *how, *mode);
                    self.fail(status);
                }
                Op::Gradients(mesh) => match patches::of(mesh.0) {
                    Some(patches) => self.gradients(patches),
                    None => self.fail(E_INVALIDARG),
                },
                Op::Metafile {
                    file,
                    at,
                    area,
                    part,
                } => {
                    let status = match metafile::of(file.0) {
                        Ok(data) => self.metafile(data, *at, *area, *part),
                        Err(status) => status,
                    };
                    self.fail(status);
                }
                Op::PushClip(rect, is_rough) => self.push_rect(rect, *is_rough != 0),
                Op::PopClip => self.pop_rect(),
                Op::PushLayer(layer) => self.push_layer(layer),
                Op::PopLayer => self.pop_layer(),
            }
        }
    }

    /// Repeats a list starting from the current drawing state.
    pub fn repeat(&mut self, steps: &[Step]) {
        let outer = self.drawing;
        // What is in the list is already in its units.
        for step in steps {
            self.drawing = Drawing {
                matrix: multiplied(&step.drawing.matrix, &outer.matrix),
                in_pixels: outer.in_pixels,
                tags: outer.tags,
                ..step.drawing
            };
            self.run(&step.op);
        }
        self.drawing = outer;
    }

    /// Where drawing goes now: the last layer that has an image of its own, or the usual one.
    fn on_pixels<T>(&mut self, make: impl FnOnce(&mut Pixmap, Option<&Mask>) -> T) -> T {
        let layers = self.stack.iter_mut().rev();
        let mut kept = layers.filter_map(|entry| match entry {
            Entry::Layer(_, Some(kept)) => Some(&mut kept.pixels),
            _ => None,
        });
        let mask = self.clip.as_deref();
        match kept.next() {
            Some(pixels) => make(pixels, mask),
            None => make(&mut self.pixels.lock(), mask),
        }
    }

    fn fill_with(&mut self, path: &Path, rule: FillRule, shader: Shader) {
        let is_rough = self.drawing.is_rough != 0;
        let same = Transform::identity();
        let blend_mode = match self.drawing.blend {
            blend::OVER => BlendMode::SourceOver,
            // `tiny-skia` cannot do the rest when the edge covers partially.
            _ => {
                let (width, height) = self.room();
                let made = (Mask::new(width, height), Pixmap::new(width, height));
                let (Some(mut mask), Some(mut colors)) = made else {
                    return;
                };
                mask.fill_path(path, rule, !is_rough, same);
                fill_all(&mut colors, shader, BlendMode::Source, None);
                let all = Area::new(0, 0, width as i32, height as i32);
                self.blend(&all, &colors, |at| mask.data()[at] as u32);
                return;
            }
        };
        let paint = Paint {
            shader,
            blend_mode,
            anti_alias: !is_rough,
            ..Paint::default()
        };
        self.on_pixels(|pixels, mask| pixels.fill_path(path, &paint, rule, same, mask));
    }

    /// Puts some colors according to the coverage of each pixel of a piece.
    fn blend(&mut self, area: &Area, colors: &Pixmap, covered: impl Fn(usize) -> u32) {
        let (width, all) = (area.width() as usize, self.room().0 as usize);
        let how = self.drawing.blend;
        self.on_pixels(|pixels, mask| {
            for (at, source) in colors.data().as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (at % width, at / width);
                let place = (area.top as usize + y) * all + area.left as usize + x;
                let mut covered = covered(at);
                if let Some(mask) = mask {
                    covered = (covered * mask.data()[place] as u32 + 127) / 255;
                }
                if covered != 0 {
                    let target = &mut pixels.data_mut().as_chunks_mut::<4>().0[place];
                    *target = blended(how, source, target, covered);
                }
            }
        });
    }

    /// Fills a path that is already in pixels.
    unsafe fn fill(&mut self, path: &Path, rule: FillRule, brush: u64) {
        let (place, own) = (self.place(), self.pixels.clone());
        let (room, scale) = (self.room(), self.scale());
        // SAFETY: the caller guarantees it.
        let status = unsafe {
            brush::with_shader(brush, place, room, scale, &own, |shader| {
                self.fill_with(path, rule, shader);
            })
        };
        self.fail(status);
    }

    unsafe fn fill_shape(&mut self, shape: &Shape, brush: u64) {
        let path = shape.path(false);
        if let Some(path) = path.and_then(|path| path.transform(self.place())) {
            unsafe { self.fill(&path, rule(shape), brush) };
        }
    }

    unsafe fn draw_shape(&mut self, shape: &Shape, brush: u64, width: f32, style: u64) {
        // SAFETY: the caller guarantees it.
        let style = unsafe { stroke::of(style) };
        let place = self.place();
        let scale = tiny_skia::PathStroker::compute_resolution_scale(&place);
        let path = match style.properties.scaling {
            0 => {
                // Without smoothing, the thinnest is one pixel.
                let least = if self.drawing.is_rough != 0 {
                    1.0 / scale
                } else {
                    0.0
                };
                let path = stroke::outline(shape, width.max(least), style, scale);
                path.and_then(|path| path.transform(place))
            }
            how => {
                // The width does not follow the transformation, only the dots per inch.
                let width = if how == 1 {
                    width * self.scale()[0]
                } else {
                    1.0
                };
                let whole = matrix_of(&place);
                stroke::outline(&shape.clone().moved(&whole), width, style, 1.0)
            }
        };
        if let Some(path) = path {
            unsafe { self.fill(&path, FillRule::Winding, brush) };
        }
    }

    /// Paints some glyphs, or something that goes with them.
    unsafe fn cover(&mut self, shape: Shape, origin: Point, brush: u64) {
        /// `D2D1_TEXT_ANTIALIAS_MODE_ALIASED`.
        const ROUGH: u32 = 3;
        let place = self.place().pre_translate(origin.x, origin.y);
        let lines = shape.moved(&matrix_of(&place)).flat(0.05);
        let around = raster::bounds(&lines);
        let (width, height) = self.room();
        let area = Area {
            left: around.left.max(0),
            top: around.top.max(0),
            right: around.right.min(width as i32),
            bottom: around.bottom.min(height as i32),
        };
        if area.left >= area.right || area.top >= area.bottom {
            return;
        }
        let mut covered = raster::cover(&lines, &area);
        if self.drawing.text_mode == ROUGH {
            for part in &mut covered {
                *part = if *part >= 0.5 { 1.0 } else { 0.0 };
            }
        }
        // SAFETY: the caller guarantees it.
        unsafe { self.paint(&area, &covered, brush) };
    }

    /// Paints with a brush according to the coverage of each pixel of a piece.
    unsafe fn paint(&mut self, area: &Area, covered: &[f32], brush: u64) {
        let (width, height) = (area.width() as u32, area.height() as u32);
        let place = self.place();
        let place = place.post_translate(-area.left as f32, -area.top as f32);
        let Some(mut colors) = Pixmap::new(width, height) else {
            return;
        };
        let (own, scale) = (self.pixels.clone(), self.scale());
        // SAFETY: the caller guarantees it.
        let status = unsafe {
            brush::with_shader(brush, place, (width, height), scale, &own, |shader| {
                fill_all(&mut colors, shader, BlendMode::Source, None);
            })
        };
        self.fail(status);
        self.blend(area, &colors, |at| (covered[at] * 255.0 + 0.5) as u32);
    }

    /// Draws something separately and does something else with the result.
    fn apart(&mut self, draw: impl FnOnce(&mut Self)) -> Option<Pixmap> {
        let (width, height) = self.room();
        let kept = Kept {
            pixels: Pixmap::new(width, height)?,
            opacity: 1.0,
            brush: Owned(0),
            place: Transform::identity(),
        };
        let before = self.clip.take();
        let blend = core::mem::take(&mut self.drawing.blend);
        self.stack.push(Entry::Layer(None, Some(kept)));
        let depth = self.stack.len();
        draw(self);
        self.stack.truncate(depth);
        let entry = self.stack.pop();
        self.clip = before;
        self.drawing.blend = blend;
        match entry {
            Some(Entry::Layer(_, Some(kept))) => Some(kept.pixels),
            _ => None,
        }
    }

    /// Draws something separately, keeps only what something else says and puts it on top.
    fn masked(&mut self, draw: impl FnOnce(&mut Self), keep: impl FnOnce(&mut Self, &mut Pixmap)) {
        if let Some(mut pixels) = self.apart(draw) {
            keep(self, &mut pixels);
            self.put(&pixels, 1.0);
        }
    }

    /// Puts an image of the same size on top.
    fn put(&mut self, image: &Pixmap, opacity: f32) {
        let paint = PixmapPaint {
            opacity,
            ..PixmapPaint::default()
        };
        self.on_pixels(|pixels, mask| {
            pixels.draw_pixmap(0, 0, image.as_ref(), &paint, Transform::identity(), mask);
        });
    }

    /// What can be touched, if it also has to stay within a path that is already in pixels.
    fn clipped(&self, path: Option<Path>, rule: FillRule, is_rough: bool) -> Option<Arc<Mask>> {
        let (width, height) = self.room();
        let mut mask = Mask::new(width, height)?;
        if let Some(path) = path {
            mask.fill_path(&path, rule, !is_rough, Transform::identity());
        }
        if let Some(before) = &self.clip {
            for (own, before) in mask.data_mut().iter_mut().zip(before.data()) {
                *own = ((*own as u32 * *before as u32 + 127) / 255) as u8;
            }
        }
        Some(Arc::new(mask))
    }

    /// The same with a rectangle of the program, which, if rotated, counts by what it takes up. One
    /// that covers everything changes nothing.
    fn clipped_rect(&self, rect: &Rect, is_rough: bool) -> Option<Arc<Mask>> {
        let around = around(rect, &matrix_of(&self.place()));
        let (width, height) = self.room();
        let (width, height) = (width as f32, height as f32);
        let inside = Rect {
            left: around.left.clamp(0.0, width),
            top: around.top.clamp(0.0, height),
            right: around.right.clamp(0.0, width),
            bottom: around.bottom.clamp(0.0, height),
        };
        let whole = Rect {
            left: 0.0,
            top: 0.0,
            right: width,
            bottom: height,
        };
        if inside == whole {
            return self.clip.clone();
        }
        let is_empty = inside.left >= inside.right || inside.top >= inside.bottom;
        let path = if is_empty { None } else { path_of(&inside) };
        self.clipped(path, FillRule::Winding, is_rough)
    }

    fn push_rect(&mut self, rect: &Rect, is_rough: bool) {
        let clip = self.clipped_rect(rect, is_rough);
        let before = core::mem::replace(&mut self.clip, clip);
        self.stack.push(Entry::Clip(before));
    }

    fn pop_rect(&mut self) {
        match self.stack.pop() {
            Some(Entry::Clip(before)) => self.clip = before,
            Some(other) => {
                self.stack.push(other);
                self.fail(POP_DID_NOT_MATCH);
            }
            None => self.fail(UNBALANCED),
        }
    }

    unsafe fn push_layer(&mut self, given: &Layer) {
        let is_rough = given.is_rough != 0;
        let before = self.clip.clone();
        self.clip = self.clipped_rect(&given.bounds, is_rough);
        if given.mask.0 != 0 {
            // SAFETY: the caller guarantees it.
            match unsafe { geometry::shape(given.mask.0) } {
                Ok(shape) => {
                    let place = transform(&given.matrix).post_concat(self.place());
                    let path = shape.path(false).and_then(|path| path.transform(place));
                    self.clip = self.clipped(path, rule(&shape), is_rough);
                }
                Err(status) => self.fail(status),
            }
        }
        // If the whole does not need transparency, what it covers is enough.
        let (width, height) = self.room();
        let needs_own = given.opacity < 1.0 || given.brush.0 != 0;
        let pixels = needs_own.then(|| Pixmap::new(width, height)).flatten();
        let kept = pixels.map(|pixels| Kept {
            pixels,
            opacity: given.opacity.max(0.0),
            brush: given.brush.clone(),
            place: self.place(),
        });
        self.stack.push(Entry::Layer(before, kept));
    }

    fn pop_layer(&mut self) {
        match self.stack.pop() {
            Some(Entry::Layer(before, kept)) => {
                if let Some(mut kept) = kept {
                    if kept.brush.0 != 0 {
                        // SAFETY: the brush is alive for as long as the layer is.
                        unsafe { self.keep_brush(&mut kept.pixels, kept.brush.0, kept.place) };
                    }
                    // It has already been drawn without going outside: what counts here is what was
                    // there before, so as not to apply the edge twice.
                    self.clip = None;
                    self.put(&kept.pixels, kept.opacity);
                }
                self.clip = before;
            }
            Some(other) => {
                self.stack.push(other);
                self.fail(POP_DID_NOT_MATCH);
            }
            None => self.fail(UNBALANCED),
        }
    }

    fn clear(&mut self, color: Option<Color>) {
        let mut color = color.unwrap_or([0.0; 4]);
        if self.format.alpha == Format::IGNORED {
            color[3] = 1.0;
        }
        let color = brush::swapped(color, 1.0);
        self.on_pixels(|pixels, mask| match mask {
            None => pixels.fill(color),
            mask => fill_all(pixels, Shader::SolidColor(color), BlendMode::Source, mask),
        });
    }

    /// Keeps of an image what the opacity of a brush says.
    unsafe fn keep_brush(&mut self, pixels: &mut Pixmap, brush: u64, place: Transform) {
        let (own, scale) = (self.pixels.clone(), self.scale());
        // SAFETY: the caller guarantees it.
        let status = unsafe {
            brush::with_shader(brush, place, self.room(), scale, &own, |shader| {
                fill_all(pixels, shader, BlendMode::DestinationIn, None);
            })
        };
        self.fail(status);
    }

    /// The bitmap, if it can be used now.
    unsafe fn usable<'a>(&mut self, bitmap: u64) -> Option<&'a bitmap::Data> {
        if bitmap == 0 {
            self.fail(E_INVALIDARG);
            return None;
        }
        // SAFETY: the caller guarantees it.
        let bitmap = unsafe { &Bitmap::at(bitmap).data };
        if Arc::ptr_eq(&bitmap.pixels, &self.pixels) {
            self.fail(WRONG_STATE);
            return None;
        }
        if bitmap.options & bitmap::CANNOT_DRAW != 0 {
            self.fail(CANNOT_DRAW);
            return None;
        }
        bitmap.refresh();
        Some(bitmap)
    }

    /// A bitmap, or a piece, stretched to fill a rectangle.
    unsafe fn with_bitmap(
        &mut self,
        bitmap: u64,
        area: Option<&Rect>,
        part: Option<&Rect>,
        (opacity, how): (f32, u32),
        draw: impl FnOnce(&mut Self, &Path, Shader),
    ) {
        // SAFETY: the caller guarantees it.
        let Some(bitmap) = (unsafe { self.usable(bitmap) }) else {
            return;
        };
        let (area, place) = laid(bitmap, area, part);
        let place = place.post_concat(self.place());
        let path = path_of(&area).and_then(|path| path.transform(self.place()));
        let Some(path) = path.filter(|_| place.is_valid()) else {
            return;
        };
        let pixels = bitmap.pixels.lock();
        let shader = Pattern::new(
            pixels.as_ref(),
            SpreadMode::Pad,
            brush::quality(how),
            opacity.clamp(0.0, 1.0),
            place,
        );
        draw(self, &path, shader);
    }

    /// A bitmap seen at an angle, with a four-by-four matrix.
    unsafe fn leaning(
        &mut self,
        bitmap: u64,
        area: Option<&Rect>,
        part: Option<&Rect>,
        (opacity, how): (f32, u32),
        lean: &[f32; 16],
    ) {
        // SAFETY: the caller guarantees it.
        let Some(bitmap) = (unsafe { self.usable(bitmap) }) else {
            return;
        };
        let (area, place) = laid(bitmap, area, part);
        let whole = Lean::flat(&matrix_of(&place))
            .then(&Lean::of(lean))
            .then(&Lean::flat(&matrix_of(&self.place())));
        let source = {
            let pixels = bitmap.pixels.lock();
            let all = Cells::new(0, 0, pixels.width() as i32, pixels.height() as i32);
            Picture::from_pixmap(&pixels, all)
        };
        // What is seen of it, in its pixels.
        let Some(back) = place.invert() else {
            return;
        };
        let edges = around(&area, &matrix_of(&back));
        let (width, height) = self.room();
        let cells = Cells::new(0, 0, width as i32, height as i32);
        let Some(made) = whole.sampled(&source, &edges, cells, how, false) else {
            return;
        };
        if let Some(pixels) = made.to_pixmap() {
            self.put(&pixels, opacity.clamp(0.0, 1.0));
        }
    }

    /// `DrawImage`.
    unsafe fn image(
        &mut self,
        object: u64,
        at: Option<Point>,
        part: Option<Rect>,
        how: u32,
        mode: u32,
    ) -> i32 {
        if how > brush::BEST || !picture::is_mode(mode) {
            return E_INVALIDARG;
        }
        // SAFETY: the caller guarantees it.
        let Some(own) = (unsafe { Image::of(object) }) else {
            return E_INVALIDARG;
        };
        if matches!(own, Image::Bitmap(bitmap) if Arc::ptr_eq(&bitmap.pixels, &self.pixels)) {
            return WRONG_STATE;
        }
        if matches!(own, Image::Bitmap(bitmap) if bitmap.options & bitmap::CANNOT_DRAW != 0) {
            return CANNOT_DRAW;
        }
        let scene = Scene::new(self.scale());
        let bounds = match own.bounds(&scene) {
            Ok(bounds) => bounds,
            Err(status) => return status,
        };
        let shown = part.map_or(bounds, |part| part.within(&bounds));
        let at = at.unwrap_or_default();
        // The corner of the piece goes to the stated place.
        let corner = part.map_or(Point::default(), |part| Point {
            x: part.left,
            y: part.top,
        });
        let before = self.drawing.matrix;
        let shift = [1.0, 0.0, 0.0, 1.0, at.x - corner.x, at.y - corner.y];
        self.drawing.matrix = multiplied(&shift, &before);
        let status = match &own {
            Image::List(list) => {
                self.repeat_list(list, &shown, mode);
                S_OK
            }
            _ => self.put_image(&own, &scene, &shown, part, how, mode),
        };
        self.drawing.matrix = before;
        status
    }

    fn gradients(&mut self, patches: &[Patch]) {
        let place = matrix_of(&self.place());
        let taken = image::outer(&patches::bounds(patches, &place)).grown(1, 1);
        let cells = taken.within(&image::outer(&self.visible()));
        if cells.is_empty() {
            return;
        }
        if let Some(colors) = patches::paint(patches, &place, cells).to_pixmap() {
            let area = Area::new(cells.left, cells.top, cells.right, cells.bottom);
            self.blend(&area, &colors, |_| 255);
        }
    }

    /// GDI draws it with as many pixels as will be seen.
    fn metafile(
        &mut self,
        data: &[u8],
        at: Option<Point>,
        area: Option<Rect>,
        part: Option<Rect>,
    ) -> i32 {
        let whole = metafile::taken(data).unwrap_or_default();
        let part = part.unwrap_or(whole);
        let at = at.unwrap_or_default();
        let area = area.unwrap_or(part.moved(at.x, at.y));
        let (x, y) = (
            (area.right - area.left) / (part.right - part.left),
            (area.bottom - area.top) / (part.bottom - part.top),
        );
        if !x.is_finite() || !y.is_finite() {
            return S_OK;
        }
        let shift = [area.left - part.left * x, area.top - part.top * y];
        let before = self.drawing.matrix;
        self.drawing.matrix = multiplied(&[x, 0.0, 0.0, y, shift[0], shift[1]], &before);
        let [a, b, c, d, ..] = matrix_of(&self.place());
        let scale = [libm::hypotf(a, b), libm::hypotf(c, d)].map(|scale| scale.max(1e-3));
        let own = Image::Metafile(data);
        let shown = part.within(&whole);
        let status = self.put_image(&own, &Scene::new(scale), &shown, None, 1, picture::OVER);
        self.drawing.matrix = before;
        status
    }

    /// A list is repeated at its own size, with no pixels in between.
    fn repeat_list(&mut self, list: &list::Data, shown: &Rect, mode: u32) {
        let steps = list.steps();
        let draw = |state: &mut Self| {
            state.push_rect(shown, false);
            state.repeat(&steps);
            state.pop_rect();
        };
        if let Some(pixels) = self.apart(draw) {
            let (width, height) = self.room();
            let whole = Cells::new(0, 0, width as i32, height as i32);
            self.compose(&Picture::from_pixmap(&pixels, whole), mode, None);
        }
    }

    /// An image or the output of an effect. The edge blends with what is around it.
    fn put_image(
        &mut self,
        own: &Image,
        scene: &Scene,
        shown: &Rect,
        part: Option<Rect>,
        how: u32,
        mode: u32,
    ) -> i32 {
        let place = matrix_of(&self.place());
        // From the image's pixels to the ones here.
        let [x, y] = scene.scale;
        let lean = Lean::flat(&[1.0 / x, 0.0, 0.0, 1.0 / y, 0.0, 0.0]).then(&Lean::flat(&place));
        let area = image::in_cells(shown, scene);
        let edges = image::outer(&area);
        let visible = image::outer(&self.visible());
        let cells = image::outer(&placed(&lean, &area, how, Border::Soft)).within(&visible);
        let make = |cells: Cells| own.render(cells.within(&edges), scene);
        let made = match lean_with(&make, &area, &lean, cells, how, Border::Soft) {
            Ok(made) => made,
            Err(status) => return status,
        };
        // If it is a piece, what is outside is not touched.
        let bounds = part
            .filter(|_| mode == picture::BOUNDED_COPY)
            .map(|part| image::outer(&around(&part, &place)));
        self.compose(&made, mode, bounds);
        S_OK
    }

    /// What is seen, in pixels.
    fn visible(&self) -> Rect {
        let (width, height) = self.room();
        Rect {
            left: 0.0,
            top: 0.0,
            right: width as f32,
            bottom: height as f32,
        }
    }

    /// Puts an image in one of the `D2D1_COMPOSITE_MODE` ways.
    fn compose(&mut self, image: &Picture, mode: u32, bounds: Option<Cells>) {
        let width = self.room().0 as usize;
        let is_opaque = self.format.alpha == Format::IGNORED;
        self.on_pixels(|pixels, mask| {
            let targets = pixels.data_mut().as_chunks_mut::<4>().0;
            for (at, target) in targets.iter_mut().enumerate() {
                let (x, y) = ((at % width) as i32, (at / width) as i32);
                let covered = mask.map_or(1.0, |mask| mask.data()[at] as f32 / 255.0);
                if covered == 0.0 || bounds.is_some_and(|bounds| !bounds.has(x, y)) {
                    continue;
                }
                let source = image.at(x, y);
                // On top, emptiness changes nothing.
                if mode == picture::OVER && source == picture::CLEAR {
                    continue;
                }
                let before = picture::load(target);
                let made = picture::composite(mode, source, before);
                *target = picture::store(&picture::mix(before, made, covered));
                if is_opaque {
                    target[3] = 255;
                }
            }
        });
    }
}

/// Where a bitmap is put, and what goes from its pixels to the program's units.
fn laid(bitmap: &bitmap::Data, area: Option<&Rect>, part: Option<&Rect>) -> (Rect, Transform) {
    let size = in_units(bitmap.size, bitmap.dpi);
    let whole = Rect {
        left: 0.0,
        top: 0.0,
        right: size.width,
        bottom: size.height,
    };
    let area = area.copied().unwrap_or(whole);
    let part = part.copied().unwrap_or(whole);
    let (x, y) = (
        (area.right - area.left) / (part.right - part.left),
        (area.bottom - area.top) / (part.bottom - part.top),
    );
    let place = Transform::from_scale(96.0 / bitmap.dpi[0], 96.0 / bitmap.dpi[1])
        .post_translate(-part.left, -part.top)
        .post_scale(x, y)
        .post_translate(area.left, area.top);
    (area, place)
}

/// The rectangle that another one takes up after a matrix.
pub fn around(rect: &Rect, matrix: &Matrix) -> Rect {
    // Without reaching infinity, which cannot be rotated.
    let rect = rect.limited();
    if *matrix == SAME {
        return rect;
    }
    let corners = [
        (rect.left, rect.top),
        (rect.right, rect.top),
        (rect.left, rect.bottom),
        (rect.right, rect.bottom),
    ];
    let corners = corners.map(|(x, y)| crate::shape::apply(matrix, Point { x, y }));
    Rect::of(&corners)
}
