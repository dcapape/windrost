//! Lo que se puede dibujar como imagen (`ID2D1Image`): una imagen, una lista o lo que sale de
//! un efecto. De cualquiera se puede saber lo que ocupa y pedir un trozo.

use crate::bitmap::{self, Bitmap, Surface, in_units};
use crate::error::{CYCLIC, TOO_LARGE};
use crate::lean::Lean;
use crate::list::{self, List};
use crate::owned::Owned;
use crate::picture::{Cells, Picture};
use crate::target::{Kind, State};
use crate::types::{Format, Pixels, Rect, Size};
use crate::{effect, list::Data as ListData};

/// Cómo se está dibujando.
#[derive(Clone, Copy)]
pub struct Scene {
    /// Los píxeles que hay en cada unidad.
    pub scale: [f32; 2],
    /// Cuántos efectos hay entre lo que se dibuja y esto.
    depth: u32,
}

impl Scene {
    pub const fn new(scale: [f32; 2]) -> Self {
        Self { scale, depth: 0 }
    }

    /// Para lo que entra en un efecto. Si sale de sí mismo, no se acabaría nunca.
    pub fn deeper(&self) -> Result<Self, i32> {
        const MOST: u32 = 200;
        match self.depth < MOST {
            true => Ok(Self {
                depth: self.depth + 1,
                ..*self
            }),
            false => Err(CYCLIC),
        }
    }
}

pub enum Image<'a> {
    Bitmap(&'a bitmap::Data),
    List(&'a ListData),
    Effect(&'a effect::Data),
}

/// Los píxeles que toca un rectángulo, aunque sea un poco.
pub fn outer(rect: &Rect) -> Cells {
    // Un pelo de más por los redondeos no cuenta.
    const LITTLE: f32 = 1e-3;
    let rect = rect.limited();
    if rect.is_empty() {
        return Cells::NOTHING;
    }
    Cells {
        left: libm::floorf(rect.left + LITTLE) as i32,
        top: libm::floorf(rect.top + LITTLE) as i32,
        right: libm::ceilf(rect.right - LITTLE) as i32,
        bottom: libm::ceilf(rect.bottom - LITTLE) as i32,
    }
}

pub fn in_cells(rect: &Rect, scene: &Scene) -> Rect {
    let [x, y] = scene.scale;
    Rect {
        left: rect.left * x,
        top: rect.top * y,
        right: rect.right * x,
        bottom: rect.bottom * y,
    }
}

impl<'a> Image<'a> {
    /// Un objeto del programa, si es uno de los de aquí.
    pub unsafe fn of(object: u64) -> Option<Self> {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            if bitmap::is_one(object) {
                return Some(Self::Bitmap(&Bitmap::at(object).data));
            }
            if list::is_one(object) {
                return Some(Self::List(&List::at(object).data));
            }
            effect::of_output(object).map(Self::Effect)
        }
    }

    /// Lo que ocupa, en unidades. Puede no acabarse nunca.
    pub fn bounds(&self, scene: &Scene) -> Result<Rect, i32> {
        match self {
            Self::Bitmap(bitmap) => {
                let dpi = match scene.depth {
                    0 => bitmap.dpi,
                    _ => scene.scale.map(|scale| scale * 96.0),
                };
                let Size { width, height } = in_units(bitmap.size, dpi);
                Ok(Rect {
                    left: 0.0,
                    top: 0.0,
                    right: width,
                    bottom: height,
                })
            }
            Self::List(list) => list.bounds(scene),
            Self::Effect(effect) => effect.bounds(scene),
        }
    }

    /// Los píxeles de un trozo. Lo de fuera queda vacío.
    pub fn render(&self, cells: Cells, scene: &Scene) -> Result<Picture, i32> {
        /// Más no cabría en la memoria.
        const MOST: usize = 1 << 25;
        if cells.width().saturating_mul(cells.height()) > MOST {
            return Err(TOO_LARGE);
        }
        match self {
            Self::Bitmap(bitmap) => {
                bitmap.refresh();
                let pixels = bitmap.pixels.lock();
                let size = Cells::new(0, 0, bitmap.size.width as i32, bitmap.size.height as i32);
                let place = [0, 1].map(|at| scene.scale[at] * 96.0 / bitmap.dpi[at]);
                // Los efectos no hacen caso de los puntos por pulgada.
                if place == [1.0; 2] || scene.depth > 0 {
                    return Ok(Picture::from_pixmap(&pixels, cells));
                }
                // Con otros puntos por pulgada, se estira.
                let source = Picture::from_pixmap(&pixels, size);
                let edges = Rect {
                    left: 0.0,
                    top: 0.0,
                    right: size.right as f32,
                    bottom: size.bottom as f32,
                };
                let lean = Lean::flat(&[place[0], 0.0, 0.0, place[1], 0.0, 0.0]);
                let made = lean.sampled(&source, &edges, cells, 1, false);
                Ok(made.unwrap_or_else(|| Picture::new(cells)))
            }
            Self::List(list) => {
                // Falla si aún no se puede usar.
                list.bounds(scene)?;
                let size = Pixels {
                    width: cells.width() as u32,
                    height: cells.height() as u32,
                };
                let pixels: Surface = bitmap::empty(size)?;
                let mut state = State::empty();
                state.kind = Kind::Memory;
                state.pixels = pixels.clone();
                state.size = size;
                state.dpi = scene.scale.map(|scale| scale * 96.0);
                state.format = Format {
                    kind: Format::BGRA,
                    alpha: Format::PREMULTIPLIED,
                };
                let [x, y] = scene.scale;
                let corner = (cells.left as f32 / x, cells.top as f32 / y);
                state.drawing.matrix = [1.0, 0.0, 0.0, 1.0, -corner.0, -corner.1];
                state.repeat(&list.steps());
                if let Some(status) = state.failure() {
                    return Err(status);
                }
                let zero = Cells::new(0, 0, cells.width() as i32, cells.height() as i32);
                let mut made = Picture::from_pixmap(&pixels.lock(), zero);
                made.area = cells;
                Ok(made)
            }
            Self::Effect(effect) => effect.render(cells, scene),
        }
    }
}

/// Una referencia a una imagen que se queda alguien.
pub unsafe fn kept(object: u64) -> Option<Owned> {
    // SAFETY: lo garantiza quien llama.
    unsafe { Image::of(object).map(|_| Owned::new(object)) }
}
