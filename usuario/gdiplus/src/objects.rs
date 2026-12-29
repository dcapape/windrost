//! How images and what is done to them are written in the EMF+ metafiles. The rest of the objects
//! are written by their own modules.

use crate::attributes::Attributes;
use crate::bitmap::Image;
use crate::codec::write_png;

use crate::records::{MAGIC, Reader, fill_up, number};
use crate::surface::is_indexed;
use crate::{Failure, Result, codec};
use alloc::vec::Vec;

/// `ImageDataType`.
const BITMAP: u32 = 1;
const METAFILE: u32 = 2;

/// `BitmapDataType`: with its pixels, or as a file.
const PIXELS: u32 = 0;
const COMPRESSED: u32 = 1;

pub fn write_image(image: &Image, target: &mut Vec<u8>) {
    number(target, MAGIC);
    if let Some((kind, data)) = image.metafile.as_ref().and_then(|own| own.file()) {
        number(target, METAFILE);
        number(target, kind as u32);
        number(target, data.len() as u32);
        target.extend(data);
    } else {
        number(target, BITMAP);
        // The size is only said for those that are not compressed.
        [0, 0, 0, 0, COMPRESSED]
            .into_iter()
            .for_each(|value| number(target, value));
        target.extend(write_png(image));
    }
    fill_up(target);
}

pub fn read_image(reader: &mut Reader) -> Result<Image> {
    reader.version()?;
    match reader.number()? {
        BITMAP => {}
        METAFILE => {
            reader.number()?;
            let size = reader.count()?;
            return codec::open(reader.bytes(size)?.to_vec());
        }
        _ => return Err(Failure::InvalidParameter),
    }
    let (width, height, stride) = (reader.whole()?, reader.whole()?, reader.whole()?);
    let format = reader.whole()?;
    if reader.number()? != PIXELS {
        return codec::open(reader.rest().to_vec());
    }
    let mut palette = Vec::new();
    if is_indexed(format) {
        reader.number()?;
        let count = reader.count()?;
        for _ in 0..count.min(256) {
            palette.push(reader.number()?);
        }
    }
    Image::from_bytes((width, height), stride, format, palette, reader.rest())
}

/// Only what there is beyond the edge: the changes of color are already in the image.
pub fn write_attributes(attributes: &Attributes, target: &mut Vec<u8>) {
    [MAGIC, 0, attributes.wrap as u32, attributes.color, 0, 0]
        .into_iter()
        .for_each(|value| number(target, value));
}

pub fn read_attributes(reader: &mut Reader) -> Result<Attributes> {
    reader.version()?;
    reader.number()?;
    let mut attributes = Attributes::wrapping(reader.whole()?)?;
    attributes.color = reader.number()?;
    Ok(attributes)
}
