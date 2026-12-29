//! How a drawing is painted: each element goes over the previous one, with what it inherits from
//! the ones it is in.

use super::Inside;
use super::tree::Tree;
use super::values::{self, Aspect, BLACK, Length, Paint, PathData, paint};
use crate::brush::{self, LinearProperties, Mixing, RadialProperties, Stop};
use crate::lazy::lazy;
use crate::object::{method, release};
use crate::owned::Owned;
use crate::paint::{Figure, Layer, Op};
use crate::shape::{Shape, apply};
use crate::stroke::{self, Properties};
use crate::target::{draw, state, take};
use crate::types::{
    BrushProperties, Color, Ellipse, Format, Matrix, Pixels, Point, Rect, Rounded, SAME, Size,
    multiplied,
};
use crate::{S_OK, bitmap, geometry};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// How many elements can be drawn: a few that repeat others could ask for billions.
const MOST: u32 = 200_000;
/// And how many inside others.
const DEEPEST: u32 = 300;

/// What an element passes on to those it has inside.
#[derive(Clone)]
struct Style {
    color: Color,
    fill: Paint,
    fill_opacity: f32,
    fill_winding: bool,
    clip_winding: bool,
    stroke: Paint,
    stroke_opacity: f32,
    width: Length,
    dashes: Vec<Length>,
    dash_offset: Length,
    cap: u32,
    join: u32,
    miter: f32,
    is_hidden: bool,
}

const MITER: u32 = 3;

impl Style {
    const USUAL: Self = Self {
        color: BLACK,
        fill: Paint {
            kind: paint::COLOR,
            color: BLACK,
            id: String::new(),
        },
        fill_opacity: 1.0,
        fill_winding: true,
        clip_winding: true,
        stroke: Paint::NONE,
        stroke_opacity: 1.0,
        width: Length::new(1.0),
        dashes: Vec::new(),
        dash_offset: Length::new(0.0),
        cap: 0,
        join: MITER,
        miter: 4.0,
        is_hidden: false,
    };

    /// With what an element says.
    fn with(&self, tree: &Tree, node: usize) -> Self {
        /// Changes a value if it is well written.
        fn put<T>(place: &mut T, value: Option<T>) {
            if let Some(value) = value {
                *place = value;
            }
        }
        let mut own = self.clone();
        for (name, value) in &tree.nodes[node].attributes {
            match name.as_str() {
                "color" => put(&mut own.color, values::color(value)),
                "fill" => put(&mut own.fill, Paint::parse(value)),
                "fill-opacity" => put(&mut own.fill_opacity, opacity(value)),
                "fill-rule" => put(&mut own.fill_winding, winding(value)),
                "clip-rule" => put(&mut own.clip_winding, winding(value)),
                "stroke" => put(&mut own.stroke, Paint::parse(value)),
                "stroke-opacity" => put(&mut own.stroke_opacity, opacity(value)),
                "stroke-width" => put(&mut own.width, Length::parse(value)),
                "stroke-dasharray" => put(&mut own.dashes, values::dashes(value)),
                "stroke-dashoffset" => put(&mut own.dash_offset, Length::parse(value)),
                "stroke-linecap" => put(&mut own.cap, values::word(5, value)),
                "stroke-linejoin" => put(&mut own.join, values::word(6, value)),
                "stroke-miterlimit" => {
                    let limit = value.trim().parse().ok();
                    put(&mut own.miter, limit.filter(|limit| *limit >= 1.0));
                }
                "visibility" => {
                    let word = values::word(7, value);
                    put(&mut own.is_hidden, word.map(|word| word != 0));
                }
                _ => {}
            }
        }
        own
    }
}

fn opacity(text: &str) -> Option<f32> {
    Some(Length::parse(text)?.of(1.0).clamp(0.0, 1.0))
}

fn winding(text: &str) -> Option<bool> {
    values::word(2, text).map(|word| word != 0)
}

fn translation(x: f32, y: f32) -> Matrix {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// What percentages are of when they are neither of the width nor of the height.
fn diagonal(room: Size) -> f32 {
    libm::hypotf(room.width, room.height) / core::f32::consts::SQRT_2
}

/// The size that the percentages of an element are of.
pub fn room(tree: &Tree, node: usize, whole: Size) -> Size {
    // From the outermost drawing it is in to the innermost.
    let mut around = Vec::new();
    let mut from = tree.nodes[node].parent;
    while let Some(parent) = from {
        if tree.nodes[parent].tag == "svg" {
            around.push(parent);
        }
        from = tree.nodes[parent].parent;
    }
    around.into_iter().rev().fold(whole, |whole, node| {
        let view = tree.get(node, "viewBox").and_then(values::numbers);
        if let Some(&[_, _, width, height]) = view.as_deref() {
            return Size { width, height };
        }
        let length = |name: &str, whole: f32| {
            let own = tree.get(node, name).and_then(Length::parse);
            own.map_or(whole, |own| own.of(whole))
        };
        Size {
            width: length("width", whole.width),
            height: length("height", whole.height),
        }
    })
}

/// The part of that size that counts for each attribute.
pub fn part(name: &str, room: Size) -> f32 {
    match name {
        "x" | "width" | "rx" | "cx" | "fx" | "x1" | "x2" => room.width,
        "y" | "height" | "ry" | "cy" | "fy" | "y1" | "y2" => room.height,
        "offset" => 1.0,
        _ => diagonal(room),
    }
}

struct Painter<'a> {
    context: u64,
    factory: &'a Owned,
    tree: &'a Tree,
    images: &'a mut Vec<(String, Owned)>,
    left: u32,
    depth: u32,
}

/// Draws a document. The context is left as it was.
pub unsafe fn document(context: u64, factory: &Owned, inside: &mut Inside) {
    let Some(root) = inside.tree.root else {
        return;
    };
    // SAFETY: the caller guarantees the context.
    let before = unsafe { state(context) }.drawing.matrix;
    let mut painter = Painter {
        context,
        factory,
        tree: &inside.tree,
        images: &mut inside.images,
        left: MOST,
        depth: 0,
    };
    painter.element(root, &before, &Style::USUAL, inside.size);
    painter.set_matrix(&before);
}

impl Painter<'_> {
    fn set_matrix(&self, matrix: &Matrix) {
        // SAFETY: whoever draws keeps the context.
        unsafe { draw(self.context, |state| state.drawing.matrix = *matrix) };
    }

    fn take(&self, op: Op) {
        // SAFETY: the same.
        unsafe { take(self.context, op) };
    }

    fn length(&self, node: usize, name: &str, whole: f32) -> Option<f32> {
        Some(Length::parse(self.tree.get(node, name)?)?.of(whole))
    }

    /// The element that an attribute speaks about.
    fn linked(&self, node: usize) -> Option<usize> {
        let link = self.tree.get(node, "xlink:href")?;
        self.tree.find(link.strip_prefix('#')?)
    }

    fn own_matrix(&self, node: usize) -> Option<Matrix> {
        match self.tree.get(node, "transform") {
            Some(text) => values::matrix(text),
            None => Some(SAME),
        }
    }

    /// One more, if it is not too many.
    fn enter(&mut self) -> bool {
        if self.left == 0 || self.depth == DEEPEST {
            return false;
        }
        self.left -= 1;
        self.depth += 1;
        true
    }

    fn element(&mut self, node: usize, matrix: &Matrix, style: &Style, room: Size) {
        if self.enter() {
            self.element_inside(node, matrix, style, room);
            self.depth -= 1;
        }
    }

    fn element_inside(&mut self, node: usize, matrix: &Matrix, style: &Style, room: Size) {
        let tag = self.tree.nodes[node].tag.as_str();
        let is_drawn = !matches!(
            tag,
            "defs" | "title" | "desc" | "stop" | "clipPath" | "linearGradient" | "radialGradient"
        );
        if !is_drawn || self.tree.get(node, "display") == Some("none") {
            return;
        }
        // One that cannot be undone, such as with a zero scale, is not seen.
        let Some(own) = self.own_matrix(node) else {
            return;
        };
        let matrix = &multiplied(&own, matrix);
        if matrix[0] * matrix[3] == matrix[1] * matrix[2] {
            return;
        }
        let style = &style.with(self.tree, node);
        let alpha = self.tree.get(node, "opacity").and_then(opacity);
        let mut alpha = alpha.unwrap_or(1.0);
        if alpha == 0.0 {
            return;
        }
        let clips = match self.clips(node, room) {
            Some(clips) => clips,
            // Nothing is left inside.
            None => return,
        };
        let mut layers = clips.len();
        self.set_matrix(matrix);
        for shape in clips {
            self.push(Some(shape), 1.0);
        }
        // With a single coat of paint, there is no need to set it apart.
        let is_single = style.fill.kind == paint::NONE || style.stroke.kind == paint::NONE;
        let is_group = matches!(tag, "svg" | "g" | "use");
        if alpha < 1.0 && (is_group || !is_single) {
            self.push(None, alpha);
            layers += 1;
            alpha = 1.0;
        }
        match tag {
            "svg" => self.svg(node, matrix, style, room, None),
            "g" => self.children(node, matrix, style, room),
            "use" => self.repeated(node, matrix, style, room),
            "image" if !style.is_hidden => self.image(node, matrix, alpha, room),
            "image" => {}
            _ if style.is_hidden => {}
            _ => {
                if let Some(mut shape) = self.shape(node, room) {
                    shape.winding = style.fill_winding;
                    self.paint(shape, style, alpha, room);
                }
            }
        }
        for _ in 0..layers {
            self.take(Op::PopLayer);
        }
    }

    fn children(&mut self, node: usize, matrix: &Matrix, style: &Style, room: Size) {
        let tree = self.tree;
        for &child in &tree.nodes[node].children {
            self.element(child, matrix, style, room);
        }
    }

    /// From here to `PopLayer`, what is drawn is set apart.
    fn push(&self, mask: Option<Shape>, opacity: f32) {
        let mask = mask.map(|shape| Owned(geometry::from_shape(self.factory, shape)));
        self.take(Op::PushLayer(Layer {
            bounds: Rect::INFINITE,
            mask: mask.unwrap_or(Owned(0)),
            is_rough: 0,
            matrix: SAME,
            opacity,
            brush: Owned(0),
        }));
    }

    /// The area of an `svg` or of an image, or `None` if it is not seen.
    fn area(&self, node: usize, room: Size, usual: Size) -> Option<Rect> {
        let is_outer = self.tree.nodes[node].parent.is_none();
        let at = |name: &str, whole: f32| match is_outer {
            true => 0.0,
            false => self.length(node, name, whole).unwrap_or(0.0),
        };
        let (left, top) = (at("x", room.width), at("y", room.height));
        let width = self.length(node, "width", room.width);
        let height = self.length(node, "height", room.height);
        let (width, height) = (width.unwrap_or(usual.width), height.unwrap_or(usual.height));
        (width > 0.0 && height > 0.0).then_some(Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        })
    }

    fn aspect(&self, node: usize) -> Aspect {
        let text = self.tree.get(node, "preserveAspectRatio");
        text.and_then(Aspect::parse).unwrap_or(Aspect::USUAL)
    }

    /// A drawing inside another one, or the whole one. `given` is the size that a `use` says.
    fn svg(
        &mut self,
        node: usize,
        matrix: &Matrix,
        style: &Style,
        room: Size,
        given: Option<[Option<f32>; 2]>,
    ) {
        let [width, height] = given.unwrap_or_default();
        let Some(mut area) = self.area(node, room, room) else {
            return;
        };
        if let Some(width) = width {
            area.right = area.left + width;
        }
        if let Some(height) = height {
            area.bottom = area.top + height;
        }
        if area.is_empty() {
            return;
        }
        let size = Size {
            width: area.right - area.left,
            height: area.bottom - area.top,
        };
        let view = self.tree.get(node, "viewBox").and_then(values::numbers);
        let view = view.and_then(|view| <[f32; 4]>::try_from(view).ok());
        let (own, inner) = match view {
            Some([_, _, width, height]) if width <= 0.0 || height <= 0.0 => return,
            Some(view) => {
                let [_, _, width, height] = view;
                (self.aspect(node).place(view, size), Size { width, height })
            }
            None => (SAME, size),
        };
        let own = multiplied(&own, &translation(area.left, area.top));
        // The outermost one is never cut.
        let is_cut = self.tree.nodes[node].parent.is_some()
            && self.tree.get(node, "overflow") != Some("visible");
        if is_cut {
            self.cut(&area, matrix);
        }
        self.children(node, &multiplied(&own, matrix), style, inner);
        if is_cut {
            self.uncut(matrix);
        }
    }

    /// If it is not leaning, a cut is enough, which is cheaper than a layer.
    fn cut(&self, area: &Rect, matrix: &Matrix) {
        self.set_matrix(matrix);
        match is_straight(matrix) {
            true => self.take(Op::PushClip(*area, 0)),
            false => self.push(Some(Shape::rectangle(area)), 1.0),
        }
    }

    fn uncut(&self, matrix: &Matrix) {
        self.take(match is_straight(matrix) {
            true => Op::PopClip,
            false => Op::PopLayer,
        });
    }

    /// Another element, as if it were here.
    fn repeated(&mut self, node: usize, matrix: &Matrix, style: &Style, room: Size) {
        let Some(other) = self.linked(node).filter(|&other| {
            // It cannot have itself inside.
            !self.tree.is_within(node, other)
        }) else {
            return;
        };
        let at = |name: &str, whole: f32| self.length(node, name, whole).unwrap_or(0.0);
        let (x, y) = (at("x", room.width), at("y", room.height));
        let matrix = &multiplied(&translation(x, y), matrix);
        if self.tree.nodes[other].tag != "svg" {
            self.element(other, matrix, style, room);
            return;
        }
        let size = [
            self.length(node, "width", room.width),
            self.length(node, "height", room.height),
        ];
        if self.enter() {
            let style = style.with(self.tree, other);
            self.svg(other, matrix, &style, room, Some(size));
            self.depth -= 1;
        }
    }

    // --- Figures ---

    fn shape(&self, node: usize, room: Size) -> Option<Shape> {
        let tree = self.tree;
        let (wide, high) = (room.width, room.height);
        let at = |name: &str, whole: f32| self.length(node, name, whole).unwrap_or(0.0);
        let round = |x: f32, y: f32| {
            let center = Point {
                x: at("cx", wide),
                y: at("cy", high),
            };
            (x > 0.0 && y > 0.0).then(|| Shape::ellipse(&Ellipse { center, x, y }))
        };
        match tree.nodes[node].tag.as_str() {
            "path" => Some(PathData::parse(tree.get(node, "d")?).shape(true)),
            "rect" => {
                let (left, top) = (at("x", wide), at("y", high));
                let (width, height) = (at("width", wide), at("height", high));
                if !(width > 0.0 && height > 0.0) {
                    return None;
                }
                let rect = Rect {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                };
                // The one that is missing is like the other.
                let radius = |name: &str, whole: f32| {
                    self.length(node, name, whole).filter(|own| *own >= 0.0)
                };
                let (x, y) = (radius("rx", wide), radius("ry", high));
                Some(Shape::rounded(&Rounded {
                    rect,
                    x: x.or(y).unwrap_or(0.0),
                    y: y.or(x).unwrap_or(0.0),
                }))
            }
            "circle" => {
                let radius = at("r", diagonal(room));
                round(radius, radius)
            }
            "ellipse" => round(at("rx", wide), at("ry", high)),
            "line" => {
                let [from, to] = [["x1", "y1"], ["x2", "y2"]].map(|[x, y]| Point {
                    x: at(x, wide),
                    y: at(y, high),
                });
                Some(Shape::line(from, to))
            }
            tag @ ("polyline" | "polygon") => {
                let points = values::points(tree.get(node, "points")?)?;
                let mut figure = crate::shape::Figure::new(*points.first()?);
                let lines = points[1..].iter();
                let lines = lines.map(|&to| (crate::shape::Segment::Line(to), 0));
                figure.segments.extend(lines);
                figure.closed = tag == "polygon";
                Some(Shape {
                    figures: alloc::vec![figure],
                    winding: true,
                })
            }
            _ => None,
        }
    }

    /// The figures of an element and of those it has inside, moved to where they are.
    fn gather(
        &mut self,
        node: usize,
        matrix: &Matrix,
        style: &Style,
        room: Size,
        target: &mut Vec<Shape>,
    ) {
        if !self.enter() {
            return;
        }
        let tree = self.tree;
        let own = self.own_matrix(node);
        let is_there = tree.get(node, "display") != Some("none");
        if let Some(own) = own.filter(|_| is_there) {
            let matrix = &multiplied(&own, matrix);
            let style = &style.with(tree, node);
            match tree.nodes[node].tag.as_str() {
                "g" | "svg" => {
                    for &child in &tree.nodes[node].children {
                        self.gather(child, matrix, style, room, target);
                    }
                }
                "use" => {
                    let at = |name: &str, whole: f32| self.length(node, name, whole);
                    let x = at("x", room.width).unwrap_or(0.0);
                    let y = at("y", room.height).unwrap_or(0.0);
                    let other = self.linked(node);
                    if let Some(other) = other.filter(|&other| !tree.is_within(node, other)) {
                        let matrix = multiplied(&translation(x, y), matrix);
                        self.gather(other, &matrix, style, room, target);
                    }
                }
                "image" => {
                    let nothing = Size::default();
                    if let Some(area) = self.area(node, room, nothing) {
                        target.push(Shape::rectangle(&area).moved(matrix));
                    }
                }
                _ => {
                    if let Some(mut shape) = self.shape(node, room) {
                        shape.winding = style.clip_winding;
                        target.push(shape.moved(matrix));
                    }
                }
            }
        }
        self.depth -= 1;
    }

    /// What an element takes up, without its own transformation.
    fn bounds(&mut self, node: usize, room: Size) -> Option<Rect> {
        let mut shapes = Vec::new();
        let tree = self.tree;
        match tree.nodes[node].tag.as_str() {
            "g" | "svg" => {
                for &child in &tree.nodes[node].children {
                    self.gather(child, &SAME, &Style::USUAL, room, &mut shapes);
                }
            }
            _ => {
                self.gather(node, &SAME, &Style::USUAL, room, &mut shapes);
                let own = self.own_matrix(node)?;
                let back = inverted(&own)?;
                shapes = shapes.into_iter().map(|shape| shape.moved(&back)).collect();
            }
        }
        let all = shapes.iter().filter_map(Shape::bounds);
        all.reduce(|one, other| one.joined(&other))
    }

    /// What an element is cut out with. `None` if nothing is left of it.
    fn clips(&mut self, node: usize, room: Size) -> Option<Vec<Shape>> {
        let mut clips = Vec::new();
        let tree = self.tree;
        let mut from = node;
        // The one that cuts can in turn be cut.
        for _ in 0..8 {
            let Some((id, _)) = tree.get(from, "clip-path").and_then(values::reference) else {
                break;
            };
            let Some(clip) = tree
                .find(id)
                .filter(|&clip| tree.nodes[clip].tag == "clipPath")
            else {
                break;
            };
            let mut matrix = self.own_matrix(clip)?;
            if units(tree, clip, "clipPathUnits", 0) == 1 {
                matrix = multiplied(&matrix, &boxed(&self.bounds(node, room)?));
            }
            let style = Style::USUAL.with(tree, clip);
            let mut shapes = Vec::new();
            for &child in &tree.nodes[clip].children {
                if !matches!(tree.nodes[child].tag.as_str(), "g" | "svg" | "image") {
                    self.gather(child, &matrix, &style, room, &mut shapes);
                }
            }
            let is_alone = shapes.len() == 1;
            let mut whole = Shape {
                figures: Vec::new(),
                winding: true,
            };
            for shape in shapes {
                whole.winding = !is_alone || shape.winding;
                whole.figures.extend(shape.figures);
            }
            if whole.figures.is_empty() {
                return None;
            }
            clips.push(whole);
            from = clip;
        }
        Some(clips)
    }

    // --- Paint ---

    fn paint(&mut self, shape: Shape, style: &Style, alpha: f32, room: Size) {
        // A line has no inside.
        let is_filled = shape.figures.iter().any(|figure| figure.filled);
        let bounds = shape.bounds();
        let geometry = Owned(geometry::from_shape(self.factory, shape));
        let figure = Figure::Geometry(geometry);
        let brush =
            |paint: &Paint, opacity: f32| self.brush(paint, opacity * alpha, style, bounds, room);
        if is_filled && let Some(brush) = brush(&style.fill, style.fill_opacity) {
            self.take(Op::Fill(figure.clone(), brush, Owned(0)));
        }
        let whole = diagonal(room);
        let width = style.width.of(whole);
        if width <= 0.0 {
            return;
        }
        if let Some(brush) = brush(&style.stroke, style.stroke_opacity) {
            let pen = self.pen(style, width, whole);
            self.take(Op::Draw(figure, brush, width, pen));
        }
    }

    fn pen(&self, style: &Style, width: f32, whole: f32) -> Owned {
        let mut dashes: Vec<f32> = style.dashes.iter().map(|dash| dash.of(whole)).collect();
        // If one is negative or they are all nothing, it is a whole line.
        if dashes.iter().any(|dash| *dash < 0.0) || dashes.iter().sum::<f32>() <= 0.0 {
            dashes.clear();
        }
        if dashes.len() % 2 == 1 {
            dashes.extend_from_within(..);
        }
        // Direct2D measures them in widths of the pen.
        for dash in &mut dashes {
            *dash /= width;
        }
        let offset = style.dash_offset.of(whole) / width;
        let properties = Properties::new(style.cap, style.join, style.miter, &dashes, offset);
        let (mut made, count) = (0, dashes.len() as u32);
        let dashes = match count {
            0 => core::ptr::null(),
            _ => dashes.as_ptr(),
        };
        // SAFETY: the dashes last for the whole call.
        unsafe { stroke::create(self.factory.clone(), properties, dashes, count, &mut made) };
        Owned(made)
    }

    /// `None` if there is nothing to paint.
    fn brush(
        &self,
        given: &Paint,
        opacity: f32,
        style: &Style,
        bounds: Option<Rect>,
        room: Size,
    ) -> Option<Owned> {
        let solid = |color: Color| {
            let properties = BrushProperties {
                opacity,
                matrix: SAME,
            };
            // SAFETY: the properties last for the whole call.
            Owned(unsafe { brush::new_solid(self.factory, color, &properties) })
        };
        if given.kind >= paint::URI
            && let Some(node) = self.tree.find(&given.id)
        {
            let tag = self.tree.nodes[node].tag.as_str();
            if matches!(tag, "linearGradient" | "radialGradient") {
                return self.gradient(node, opacity, bounds, room, solid);
            }
        }
        match given.kind {
            // If the other one does not exist, it is black.
            paint::COLOR | paint::URI | paint::URI_COLOR => Some(solid(given.color)),
            paint::CURRENT | paint::URI_CURRENT => Some(solid(style.color)),
            _ => None,
        }
    }

    fn gradient(
        &self,
        node: usize,
        opacity: f32,
        bounds: Option<Rect>,
        room: Size,
        solid: impl Fn(Color) -> Owned,
    ) -> Option<Owned> {
        let tree = self.tree;
        // What it does not say is said by the one it speaks about, and so on.
        let mut chain = alloc::vec![node];
        while let Some(next) = self.linked(chain[chain.len() - 1]) {
            if chain.contains(&next) {
                break;
            }
            chain.push(next);
        }
        let find = |name: &str| chain.iter().find_map(|&node| tree.get(node, name));
        let is_stop = |&node: &usize| tree.nodes[node].tag == "stop";
        let stops: Vec<usize> = chain.iter().find_map(|&node| {
            let own = tree.nodes[node].children.iter().copied();
            let own: Vec<usize> = own.filter(is_stop).collect();
            (!own.is_empty()).then_some(own)
        })?;
        let mut last = 0.0;
        let stops: Vec<Stop> = stops
            .into_iter()
            .map(|node| {
                let offset = tree.get(node, "offset").and_then(self::opacity);
                last = offset.unwrap_or(0.0).max(last);
                Stop {
                    position: last,
                    color: self.stop_color(node),
                }
            })
            .collect();
        if stops.len() == 1 {
            return Some(solid(stops[0].color));
        }
        let own = match find("gradientTransform") {
            Some(text) => values::matrix(text)?,
            None => SAME,
        };
        // Percentages are of the figure, or of the drawing.
        let is_boxed = find("gradientUnits").and_then(|text| values::word(9, text)) != Some(0);
        let (matrix, room) = match is_boxed {
            true => {
                let bounds = bounds.filter(|own| !own.is_empty())?;
                let one = Size {
                    width: 1.0,
                    height: 1.0,
                };
                (multiplied(&own, &boxed(&bounds)), one)
            }
            false => (own, room),
        };
        let length = |name: &str, usual: Length, whole: f32| {
            let own = find(name).and_then(Length::parse);
            own.unwrap_or(usual).of(whole)
        };
        let point = |x: &str, y: &str, usual: [Length; 2]| Point {
            x: length(x, usual[0], room.width),
            y: length(y, usual[1], room.height),
        };
        let extend = find("spreadMethod").and_then(|text| values::word(10, text));
        let mut made = 0;
        // SAFETY: the stops last for the whole call.
        let status = unsafe {
            let (all, count) = (stops.as_ptr(), stops.len() as u32);
            let extend = extend.unwrap_or(0);
            brush::new_stops(self.factory, all, count, Mixing::old(0), extend, &mut made)
        };
        if status < 0 {
            return None;
        }
        let made = Owned(made);
        let properties = BrushProperties { opacity, matrix };
        let zero = Length::percent(0.0);
        if tree.nodes[node].tag == "linearGradient" {
            let line = LinearProperties {
                start: point("x1", "y1", [zero, zero]),
                end: point("x2", "y2", [Length::percent(100.0), zero]),
            };
            // SAFETY: the properties last for the whole call.
            let brush = unsafe { brush::new_linear(self.factory, &line, made, &properties) };
            return Some(Owned(brush));
        }
        let half = Length::percent(50.0);
        let center = point("cx", "cy", [half, half]);
        let radius = length("r", half, diagonal(room));
        if radius <= 0.0 {
            return Some(solid(stops[stops.len() - 1].color));
        }
        // By default, the light comes from the center.
        let focus = Point {
            x: find("fx").map_or(center.x, |_| length("fx", half, room.width)),
            y: find("fy").map_or(center.y, |_| length("fy", half, room.height)),
        };
        let round = RadialProperties {
            center,
            offset: Point {
                x: focus.x - center.x,
                y: focus.y - center.y,
            },
            x: radius,
            y: radius,
        };
        // SAFETY: the properties last for the whole call.
        let brush = unsafe { brush::new_radial(self.factory, &round, made, &properties) };
        Some(Owned(brush))
    }

    fn stop_color(&self, node: usize) -> Color {
        let tree = self.tree;
        let own = tree.get(node, "stop-color").unwrap_or("black");
        let mut color = match own.trim() {
            "currentColor" => {
                // The nearest one that says so.
                let mut from = Some(node);
                let mut found = None;
                while let Some(node) = from.filter(|_| found.is_none()) {
                    found = tree.get(node, "color").and_then(values::color);
                    from = tree.nodes[node].parent;
                }
                found
            }
            text => values::color(text),
        }
        .unwrap_or(BLACK);
        let own = tree.get(node, "stop-opacity").and_then(opacity);
        color[3] *= own.unwrap_or(1.0);
        color
    }

    // --- Images ---

    fn image(&mut self, node: usize, matrix: &Matrix, alpha: f32, room: Size) {
        let tree = self.tree;
        let Some(link) = tree.get(node, "xlink:href") else {
            return;
        };
        let bitmap = match self.images.iter().find(|(own, _)| own == link) {
            Some((_, bitmap)) => bitmap.clone(),
            None => {
                let made = decoded(link).and_then(|bytes| read_image(self.factory, &bytes));
                // If it cannot be read, it is not tried again.
                let made = made.unwrap_or(Owned(0));
                self.images.push((link.into(), made.clone()));
                made
            }
        };
        if bitmap.0 == 0 {
            return;
        }
        // SAFETY: it is a bitmap of ours, which is still alive.
        let size = unsafe { bitmap::Bitmap::at(bitmap.0) }.data.size;
        let own = Size {
            width: size.width as f32,
            height: size.height as f32,
        };
        let Some(area) = self.area(node, room, own) else {
            return;
        };
        let inside = Size {
            width: area.right - area.left,
            height: area.bottom - area.top,
        };
        let aspect = self.aspect(node);
        let place = aspect.place([0.0, 0.0, own.width, own.height], inside);
        let is_cut = aspect.covers != 0 && aspect.align != 0;
        if is_cut {
            self.cut(&area, matrix);
        }
        let start = apply(&place, Point::default());
        let end = apply(
            &place,
            Point {
                x: own.width,
                y: own.height,
            },
        );
        self.take(Op::Bitmap {
            bitmap,
            area: Some(Rect {
                left: area.left + start.x,
                top: area.top + start.y,
                right: area.left + end.x,
                bottom: area.top + end.y,
            }),
            opacity: alpha,
            how: 1,
            part: None,
            lean: None,
        });
        if is_cut {
            self.uncut(matrix);
        }
    }
}

fn is_straight(matrix: &Matrix) -> bool {
    (matrix[1] == 0.0 && matrix[2] == 0.0) || (matrix[0] == 0.0 && matrix[3] == 0.0)
}

fn inverted(matrix: &Matrix) -> Option<Matrix> {
    let inverse = crate::types::transform(matrix).invert()?;
    Some(crate::types::matrix_of(&inverse))
}

/// Is it of the drawing (0) or of the figure (1)?
fn units(tree: &Tree, node: usize, name: &str, usual: u32) -> u32 {
    let own = tree.get(node, name);
    own.and_then(|text| values::word(9, text)).unwrap_or(usual)
}

/// From one by one to where a figure is.
fn boxed(bounds: &Rect) -> Matrix {
    [
        bounds.right - bounds.left,
        0.0,
        0.0,
        bounds.bottom - bounds.top,
        bounds.left,
        bounds.top,
    ]
}

/// The bytes of a `data:` link. Those in files or on the network are not read.
fn decoded(link: &str) -> Option<Vec<u8>> {
    let (kind, data) = link.trim().strip_prefix("data:")?.split_once(',')?;
    if !kind.trim_end().ends_with(";base64") {
        return None;
    }
    let (mut bytes, mut bits, mut count) = (Vec::new(), 0_u32, 0);
    for byte in data.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ if byte.is_ascii_whitespace() => continue,
            _ => return None,
        };
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

lazy! { c"combase.dll":
    fn CreateStreamOnHGlobal(memory: u64, releases: i32, target: *mut u64) -> i32;
}

/// `GdiplusStartupInput`.
#[repr(C)]
pub struct Startup {
    version: u32,
    rest: [u64; 2],
}

/// `BitmapData`.
#[repr(C)]
pub struct Locked {
    width: u32,
    height: u32,
    pitch: i32,
    format: i32,
    bits: *const u8,
    reserved: u64,
}

// GDI+ already knows how to read images.
lazy! { c"gdiplus.dll":
    fn GdiplusStartup(token: *mut u64, input: *const Startup, output: u64) -> i32;
    fn GdipCreateBitmapFromStream(stream: u64, target: *mut u64) -> i32;
    fn GdipBitmapLockBits(
        image: u64, area: *const i32, mode: u32, format: i32, target: *mut Locked
    ) -> i32;
    fn GdipBitmapUnlockBits(image: u64, locked: *mut Locked) -> i32;
    fn GdipDisposeImage(image: u64) -> i32;
}

fn read_image(factory: &Owned, bytes: &[u8]) -> Option<Owned> {
    type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
    type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
    static IS_READY: AtomicBool = AtomicBool::new(false);
    /// `PixelFormat32bppPARGB`: blue, green, red and opacity, already multiplied.
    const PIXELS: i32 = 0x000E_200B;
    const READ: u32 = 1;
    // SAFETY: all the pointers last for the whole call, and what is created is released.
    unsafe {
        if !IS_READY.load(Relaxed) {
            let mut token = 0;
            let input = Startup {
                version: 1,
                rest: [0; 2],
            };
            if GdiplusStartup(&mut token, &input, 0) != 0 {
                return None;
            }
            IS_READY.store(true, Relaxed);
        }
        let mut stream = 0;
        if CreateStreamOnHGlobal(0, 1, &mut stream) != S_OK {
            return None;
        }
        let stream = Owned(stream);
        let (mut count, mut place, mut image) = (0, 0, 0);
        method::<Write>(stream.0, 4)(stream.0, bytes.as_ptr(), bytes.len() as u32, &mut count);
        method::<Seek>(stream.0, 5)(stream.0, 0, 0, &mut place);
        if GdipCreateBitmapFromStream(stream.0, &mut image) != 0 {
            return None;
        }
        let mut locked = Locked {
            width: 0,
            height: 0,
            pitch: 0,
            format: 0,
            bits: core::ptr::null(),
            reserved: 0,
        };
        let mut made = 0;
        if GdipBitmapLockBits(image, core::ptr::null(), READ, PIXELS, &mut locked) == 0 {
            let size = Pixels {
                width: locked.width,
                height: locked.height,
            };
            let format = Format {
                kind: Format::BGRA,
                alpha: Format::PREMULTIPLIED,
            };
            let given = bitmap::Whole::from(bitmap::Properties {
                format,
                dpi: [96.0; 2],
            });
            let pitch = locked.pitch as u32;
            if locked.pitch > 0
                && bitmap::create(factory, size, locked.bits, pitch, &given, &mut made) < 0
            {
                release(made);
                made = 0;
            }
            GdipBitmapUnlockBits(image, &mut locked);
        }
        GdipDisposeImage(image);
        (made != 0).then_some(Owned(made))
    }
}
