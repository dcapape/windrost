//! Lo que hacen los efectos de serie. Cada uno dice lo que ocupa y calcula el trozo que se le
//! pida, pidiendo a su vez lo que le haga falta a lo que le entra.
//!
//! Aquí dentro todo va en píxeles, y las imágenes no hacen caso de sus puntos por pulgada.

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

/// Con qué empieza una propiedad.
pub enum Start {
    One(u32),
    Whole(&'static [u32]),
    Parts(&'static [f32]),
    /// Un objeto que aún no hay.
    Nothing,
}

pub struct Property {
    pub name: &'static str,
    pub kind: u32,
    pub start: Start,
    /// Entre qué números se elige.
    pub choices: core::ops::RangeInclusive<u32>,
}

impl Property {
    /// Si vale lo que da el programa.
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

/// Lo que hace un efecto con un color.
type Shade<'a> = Box<dyn Fn(Pixel) -> Pixel + 'a>;

/// Lo que va a hacer un efecto: lo que ocupa y cómo se calcula un trozo.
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
    /// Cambia cada color sin mirar los de al lado.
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

/// Un efecto a punto de calcularse, con lo que vale todo en ese momento.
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
                    // Fuera de lo que entra no hay nada que cambiar.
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
        // SAFETY: solo se guardan imágenes, y siguen vivas mientras las tenga el efecto.
        unsafe { Image::of(object) }.ok_or(BAD_GRAPH)
    }

    /// Lo que ocupa lo que entra por un sitio, en unidades.
    pub fn input_bounds(&self, index: usize) -> Result<Rect, i32> {
        self.input(index)?.bounds(&self.scene)
    }

    /// Lo mismo, en píxeles.
    fn area(&self, index: usize) -> Result<Rect, i32> {
        Ok(in_cells(&self.input_bounds(index)?, &self.scene))
    }

    /// Un trozo de lo que entra.
    fn pixels(&self, index: usize, cells: Cells) -> Result<Picture, i32> {
        self.input(index)?.render(cells, &self.scene)
    }

    // --- Lo que vale cada propiedad ---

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

    /// Una medida, en píxeles.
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

/// Un color sin multiplicar por su opacidad.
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

/// Lo clara que es una luz, con los pesos de siempre.
fn gray(&[red, green, blue, _]: &Pixel) -> f32 {
    0.299 * red + 0.587 * green + 0.114 * blue
}

fn rounded(value: f32) -> f32 {
    libm::floorf(value + 0.5)
}

/// Lo que entra, visto con otro tamaño de píxel: así miran los efectos que miden en unidades
/// propias.
struct Grid<'a> {
    call: &'a Call<'a>,
    unit: [f32; 2],
    /// Lo que ocupa, en esos píxeles.
    area: Rect,
}

impl<'a> Grid<'a> {
    fn new(call: &'a Call, unit: [f32; 2], round: fn(f32) -> f32) -> Result<Self, i32> {
        // Una medida que no vale es como no decirla.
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

    /// Lo calculado, otra vez con los píxeles de verdad.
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
