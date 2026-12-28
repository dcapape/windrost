//! What the built-in effects do. Each one says what it takes up and computes the piece it is asked
//! for, in turn asking its inputs for whatever it needs.
//!
//! In here everything is in pixels, and images ignore their dots per inch.

mod blur;
mod color;
mod join;
mod light;
mod place;
mod source;
mod table;

use crate::E_INVALIDARG;
use crate::effect::{Value, kind};
use crate::error::BAD_GRAPH;
use crate::image::{Image, Scene, in_cells};
use crate::lean::{Border, Lean, lean_with, placed};
use crate::owned::Owned;
use crate::picture::{Cells, Picture, Pixel};
use crate::types::Rect;
use alloc::boxed::Box;
use alloc::vec::Vec;
pub use source::histogram_of;
pub use table::ALL;

/// What a property starts with.
pub enum Start {
    One(u32),
    Whole(&'static [u32]),
    Parts(&'static [f32]),
    /// An object that is not there yet.
    Nothing,
}

pub struct Property {
    pub name: &'static str,
    pub kind: u32,
    pub start: Start,
    /// Which numbers can be chosen from.
    pub choices: core::ops::RangeInclusive<u32>,
}

impl Property {
    /// Whether what the program gives is valid.
    pub fn check(&self, bytes: &[u8]) -> Result<(), i32> {
        let is_right = match self.start {
            Start::Nothing => bytes.len() == 8,
            Start::One(_) => bytes.len() == 4,
            _ if self.kind == kind::BYTES => {
                let is_table = self.name.ends_with("Table");
                bytes.len() % 4 == 0 && (!is_table || bytes.len() >= 8)
            }
            Start::Whole(all) => bytes.len() == all.len() * 4,
            Start::Parts(all) => bytes.len() == all.len() * 4,
        };
        let is_choice = || {
            let Ok(value) = bytes.try_into().map(u32::from_le_bytes) else {
                return false;
            };
            self.choices.contains(&value)
        };
        let is_possible = || match self.name {
            "InputDpi" => floats(bytes).all(|value| value > 0.0),
            _ => self.kind != kind::CHOICE || is_choice(),
        };
        if is_right && is_possible() {
            Ok(())
        } else {
            Err(E_INVALIDARG)
        }
    }
}

fn floats(bytes: &[u8]) -> impl Iterator<Item = f32> {
    let parts = bytes.as_chunks::<4>().0;
    parts.iter().map(|part| f32::from_le_bytes(*part))
}

/// What an effect does to a color.
type Shade<'a> = Box<dyn Fn(Pixel) -> Pixel + 'a>;

/// What an effect is going to do: what it takes up and how a piece is computed.
pub struct Plan<'a> {
    pub bounds: Rect,
    pub render: Box<dyn Fn(Cells) -> Result<Picture, i32> + 'a>,
}

impl<'a> Plan<'a> {
    fn new(bounds: Rect, render: impl Fn(Cells) -> Result<Picture, i32> + 'a) -> Self {
        Self {
            bounds,
            render: Box::new(render),
        }
    }

    fn nothing() -> Self {
        Self::new(Rect::default(), |cells| Ok(Picture::new(cells)))
    }
}

pub enum Work {
    /// Changes each color without looking at the neighboring ones.
    Color(for<'a> fn(&'a Call) -> Shade<'a>),
    Area(for<'a> fn(&'a Call) -> Result<Plan<'a>, i32>),
}

pub struct Description {
    pub id: u128,
    pub name: &'static str,
    pub category: &'static str,
    pub least_inputs: u32,
    pub most_inputs: u32,
    pub first_inputs: u32,
    pub own: &'static [Property],
    pub work: Work,
}

pub fn find(id: u128) -> Option<&'static Description> {
    ALL.iter().find(|what| what.id == id)
}

/// An effect about to be computed, with the values of everything at that moment.
pub struct Call<'a> {
    pub scene: Scene,
    pub values: &'a [Value],
    pub inputs: &'a [Owned],
    pub what: &'static Description,
}

impl Call<'_> {
    pub fn plan(&self) -> Result<Plan<'_>, i32> {
        match self.what.work {
            Work::Area(plan) => plan(self),
            Work::Color(make) => {
                let shade = make(self);
                Ok(Plan::new(self.area(0)?, move |cells| {
                    let mut picture = self.pixels(0, cells)?;
                    // Outside the input there is nothing to change.
                    let inside = crate::image::outer(&self.area(0)?);
                    let area = picture.area;
                    let places = (area.top..area.bottom)
                        .flat_map(|y| (area.left..area.right).map(move |x| (x, y)));
                    for ((x, y), pixel) in places.zip(&mut picture.data) {
                        if inside.has(x, y) {
                            *pixel = shade(*pixel);
                        }
                    }
                    Ok(picture)
                }))
            }
        }
    }

    fn input(&self, index: usize) -> Result<Image<'_>, i32> {
        let object = self.inputs.get(index).ok_or(BAD_GRAPH)?.0;
        if object == 0 {
            return Err(BAD_GRAPH);
        }
        // SAFETY: only images are stored, and they stay alive while the effect has them.
        unsafe { Image::of(object) }.ok_or(BAD_GRAPH)
    }

    /// What one input takes up, in units.
    pub fn input_bounds(&self, index: usize) -> Result<Rect, i32> {
        self.input(index)?.bounds(&self.scene)
    }

    /// The same, in pixels.
    fn area(&self, index: usize) -> Result<Rect, i32> {
        Ok(in_cells(&self.input_bounds(index)?, &self.scene))
    }

    /// A piece of the input.
    fn pixels(&self, index: usize, cells: Cells) -> Result<Picture, i32> {
        self.input(index)?.render(cells, &self.scene)
    }

    // --- The value of each property ---

    fn bytes(&self, index: usize) -> &[u8] {
        match self.values.get(index) {
            Some(Value::Bytes(bytes)) => bytes,
            _ => &[],
        }
    }

    fn object(&self, index: usize) -> u64 {
        match self.values.get(index) {
            Some(Value::Object(object)) => object.0,
            _ => 0,
        }
    }

    fn number(&self, index: usize) -> u32 {
        self.bytes(index).try_into().map_or(0, u32::from_le_bytes)
    }

    fn is_on(&self, index: usize) -> bool {
        self.number(index) != 0
    }

    fn all(&self, index: usize) -> Vec<f32> {
        floats(self.bytes(index)).collect()
    }

    fn some<const N: usize>(&self, index: usize) -> [f32; N] {
        let mut all = floats(self.bytes(index));
        core::array::from_fn(|_| all.next().unwrap_or(0.0))
    }

    fn float(&self, index: usize) -> f32 {
        self.some::<1>(index)[0]
    }

    /// A measurement, in pixels.
    fn length(&self, index: usize) -> [f32; 2] {
        let value = self.float(index).max(0.0);
        self.scene.scale.map(|scale| value * scale)
    }

    fn pair(&self, index: usize) -> [f32; 2] {
        let [x, y] = self.some::<2>(index);
        [x * self.scene.scale[0], y * self.scene.scale[1]]
    }

    fn rect(&self, index: usize) -> Rect {
        let [left, top, right, bottom] = self.some::<4>(index);
        let rect = Rect {
            left,
            top,
            right,
            bottom,
        };
        in_cells(&rect, &self.scene)
    }
}

/// A color not multiplied by its opacity.
fn straight([red, green, blue, alpha]: Pixel) -> Pixel {
    if alpha <= 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    [red / alpha, green / alpha, blue / alpha, alpha]
}

fn multiplied([red, green, blue, alpha]: Pixel) -> Pixel {
    [red * alpha, green * alpha, blue * alpha, alpha]
}

fn unit(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

/// How light a light is, with the usual weights.
fn gray(&[red, green, blue, _]: &Pixel) -> f32 {
    0.299 * red + 0.587 * green + 0.114 * blue
}

fn rounded(value: f32) -> f32 {
    libm::floorf(value + 0.5)
}

/// The input, seen with another pixel size: that is how the effects that measure in their own units
/// look.
struct Grid<'a> {
    call: &'a Call<'a>,
    unit: [f32; 2],
    /// What it takes up, in those pixels.
    area: Rect,
}

impl<'a> Grid<'a> {
    fn new(call: &'a Call, unit: [f32; 2], round: fn(f32) -> f32) -> Result<Self, i32> {
        // An invalid measurement is like not stating it.
        let unit = unit.map(|unit| if unit > 1e-3 { unit } else { 1.0 });
        let area = call.area(0)?;
        let area = match unit == [1.0; 2] {
            true => area,
            false => Rect {
                left: libm::floorf(area.left / unit[0]),
                top: libm::floorf(area.top / unit[1]),
                right: round(area.right / unit[0]),
                bottom: round(area.bottom / unit[1]),
            },
        };
        Ok(Self { call, unit, area })
    }

    fn pixels(&self, cells: Cells) -> Result<Picture, i32> {
        let [x, y] = self.unit;
        if self.unit == [1.0; 2] {
            return self.call.pixels(0, cells);
        }
        let lean = Lean::flat(&[1.0 / x, 0.0, 0.0, 1.0 / y, 0.0, 0.0]);
        place::leaned(self.call, &lean, cells, 1, Border::Hard)
    }

    /// What was computed, back in the real pixels.
    fn plan<'b>(
        &self,
        bounds: Rect,
        make: impl Fn(Cells) -> Result<Picture, i32> + 'b,
        is_soft: bool,
    ) -> Plan<'b> {
        let [x, y] = self.unit;
        if self.unit == [1.0; 2] {
            return Plan::new(bounds, make);
        }
        let lean = Lean::flat(&[x, 0.0, 0.0, y, 0.0, 0.0]);
        let border = if is_soft { Border::Soft } else { Border::Hard };
        let place = placed(&lean, &bounds, 1, border);
        Plan::new(place, move |cells| {
            lean_with(&make, &bounds, &lean, cells, 1, border)
        })
    }
}
