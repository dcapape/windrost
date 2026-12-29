//! Filling with an image that repeats.

use crate::attributes::Attributes;
use crate::bitmap::Image;
use crate::brush::Brush;
use crate::graphics::Lens;
use crate::matrix::Matrix;
use crate::metafile::moved;
use crate::records::{Reader, floats, matrix, number};
use crate::sample::near;
use crate::surface::multiply;
use crate::{Failure, Point, Rect, Result, WholeRect, api, at, give, put};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// What says, when it is written, that its matrix is there.
const HAS_MATRIX: u32 = 2;

#[derive(Clone)]
pub struct Texture {
    image: Rc<Image>,
    attributes: Attributes,
    pub matrix: Matrix,
}

pub struct TexturePaint {
    back: Matrix,
    /// Multiplied by their opacity.
    colors: Vec<u32>,
    size: (i32, i32),
    attributes: Attributes,
    mode: i32,
}

impl Texture {
    fn new(image: &Image, part: Option<Rect>, attributes: Attributes) -> Result<Self> {
        let part = moved(image, part.unwrap_or(image.bounds())).rounded();
        let drawn;
        let mut image = image;
        if image.metafile.is_some() {
            drawn = image.drawn()?;
            image = &drawn;
        }
        Ok(Self {
            image: Rc::new(attributes.applied(image, part)?),
            attributes: attributes.only_wrap(),
            matrix: Matrix::SAME,
        })
    }

    pub fn write(&self, target: &mut Vec<u8>) {
        number(target, HAS_MATRIX);
        number(target, self.attributes.wrap as u32);
        floats(target, &self.matrix.0);
        crate::objects::write_image(&self.image, target);
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        let flags = reader.number()?;
        let attributes = Attributes::wrapping(reader.whole()?)?;
        let matrix = match flags & HAS_MATRIX {
            0 => Matrix::SAME,
            _ => matrix(reader)?,
        };
        let image = crate::objects::read_image(reader)?;
        Ok(Self {
            image: Rc::new(crate::metafile::flat(image)?),
            attributes,
            matrix,
        })
    }

    pub fn ready(&self, lens: &Lens) -> Option<TexturePaint> {
        let image = &self.image;
        let rows = (0..image.height).flat_map(|y| image.row(y));
        Some(TexturePaint {
            back: lens.back_to_image(&self.matrix)?,
            colors: rows.map(multiply).collect(),
            size: (image.width, image.height),
            attributes: self.attributes.clone(),
            mode: lens.interpolation,
        })
    }
}

impl TexturePaint {
    pub fn color(&self, x: i32, y: i32) -> u32 {
        let point = self.back.apply(Point::new(x as f32, y as f32));
        let get = |x: i32, y: i32| self.colors[(y * self.size.0 + x) as usize];
        near(point, self.size, &self.attributes, self.mode, get)
    }
}

fn texture_of(brush: &mut Brush) -> Result<&mut Texture> {
    match brush {
        Brush::Texture(texture) => Ok(texture),
        _ => Err(Failure::InvalidParameter),
    }
}

unsafe fn give_texture(
    image: *mut Image,
    part: Option<Rect>,
    attributes: Attributes,
    target: *mut *mut Brush,
) -> Result {
    unsafe {
        let texture = Texture::new(at(image)?, part, attributes)?;
        give(target, Brush::Texture(Box::new(texture)))
    }
}

api! {
    fn GdipCreateTexture(image: *mut Image, wrap: i32, target: *mut *mut Brush) {
        give_texture(image, None, Attributes::wrapping(wrap)?, target)?;
    }

    fn GdipCreateTexture2(
        image: *mut Image, wrap: i32, x: f32, y: f32, width: f32, height: f32,
        target: *mut *mut Brush,
    ) {
        let part = Rect::new(x, y, width, height);
        give_texture(image, Some(part), Attributes::wrapping(wrap)?, target)?;
    }

    fn GdipCreateTexture2I(
        image: *mut Image, wrap: i32, x: i32, y: i32, width: i32, height: i32,
        target: *mut *mut Brush,
    ) {
        let part = WholeRect { x, y, width, height }.into();
        give_texture(image, Some(part), Attributes::wrapping(wrap)?, target)?;
    }

    fn GdipCreateTextureIA(
        image: *mut Image, attributes: *const Attributes, x: f32, y: f32, width: f32,
        height: f32, target: *mut *mut Brush,
    ) {
        let attributes = attributes.as_ref().map_or_else(|| Attributes::wrapping(0), |a| Ok(a.clone()));
        give_texture(image, Some(Rect::new(x, y, width, height)), attributes?, target)?;
    }

    fn GdipCreateTextureIAI(
        image: *mut Image, attributes: *const Attributes, x: i32, y: i32, width: i32,
        height: i32, target: *mut *mut Brush,
    ) {
        let attributes = attributes.as_ref().map_or_else(|| Attributes::wrapping(0), |a| Ok(a.clone()));
        let part = WholeRect { x, y, width, height }.into();
        give_texture(image, Some(part), attributes?, target)?;
    }

    fn GdipGetTextureImage(brush: *mut Brush, target: *mut *mut Image) {
        let image = &texture_of(at(brush)?)?.image;
        give(target, image.copy(image.bounds().rounded(), image.format)?)?;
    }

    fn GdipSetTextureWrapMode(brush: *mut Brush, wrap: i32) {
        texture_of(at(brush)?)?.attributes.set_wrap(wrap)?;
    }

    fn GdipGetTextureWrapMode(brush: *mut Brush, target: *mut i32) {
        put(target, texture_of(at(brush)?)?.attributes.wrap)?;
    }
}
