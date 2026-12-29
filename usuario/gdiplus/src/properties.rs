//! What a file tells about its image: how the camera was set, how long each frame lasts…

use crate::bitmap::Image;
use crate::tiff::{Directory, File};
use crate::{Failure, Result, api, at, put};
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Property {
    pub id: u32,
    pub kind: u16,
    pub value: Vec<u8>,
}

/// `PropertyItem` types, the same as in TIFF.
pub const BYTE: u16 = 1;
pub const ASCII: u16 = 2;
pub const SHORT: u16 = 3;
pub const LONG: u16 = 4;
/// Two numbers of 32 bits: one divided by the other.
pub const RATIO: u16 = 5;

/// `PropertyItem`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Item {
    id: u32,
    length: u32,
    kind: u16,
    value: *const u8,
}

impl Property {
    /// What it takes up with its header.
    fn size(&self) -> u32 {
        (size_of::<Item>() + self.value.len()) as u32
    }

    /// Writes it with the header in one place and the value in another.
    unsafe fn write(&self, item: *mut Item, value: *mut u8) -> Result {
        unsafe {
            put(
                item,
                Item {
                    id: self.id,
                    length: self.value.len() as u32,
                    kind: self.kind,
                    value,
                },
            )?;
            value.copy_from_nonoverlapping(self.value.as_ptr(), self.value.len());
        }
        Ok(())
    }
}

/// Those of a TIFF file, or of what a JPEG carries inside in the same form.
pub fn read(file: &File, directory: &Directory) -> Vec<Property> {
    /// Where the rest of what a camera records is.
    const EXIF: u16 = 0x8769;
    /// Where the place it was taken from is.
    const PLACE: u16 = 0x8825;
    let mut properties = file.properties(directory);
    for tag in [EXIF, PLACE] {
        let more = directory
            .number(tag)
            .and_then(|at| file.directory(at as usize));
        if let Some((more, _)) = more {
            properties.extend(file.properties(&more));
        }
    }
    properties
}

unsafe fn find<'a>(image: *mut Image, id: u32) -> Result<&'a Property> {
    let properties = &unsafe { at(image) }?.properties;
    let found = properties.iter().find(|property| property.id == id);
    found.ok_or(Failure::PropertyNotFound)
}

api! {
    fn GdipGetPropertyCount(image: *mut Image, target: *mut u32) {
        put(target, at(image)?.properties.len() as u32)?;
    }

    fn GdipGetPropertyIdList(image: *mut Image, count: u32, target: *mut u32) {
        let properties = &at(image)?.properties;
        if count as usize != properties.len() {
            return Err(Failure::InvalidParameter);
        }
        for (index, property) in properties.iter().enumerate() {
            put(target.add(index), property.id)?;
        }
    }

    fn GdipGetPropertyItemSize(image: *mut Image, id: u32, target: *mut u32) {
        put(target, find(image, id)?.size())?;
    }

    fn GdipGetPropertyItem(image: *mut Image, id: u32, size: u32, target: *mut Item) {
        let property = find(image, id)?;
        if size != property.size() {
            return Err(Failure::InvalidParameter);
        }
        property.write(target, target.add(1).cast())?;
    }

    fn GdipGetPropertySize(image: *mut Image, size: *mut u32, count: *mut u32) {
        let properties = &at(image)?.properties;
        put(size, properties.iter().map(Property::size).sum())?;
        put(count, properties.len() as u32)?;
    }

    /// First all the headers, and then the values.
    fn GdipGetAllPropertyItems(image: *mut Image, size: u32, count: u32, target: *mut Item) {
        let properties = &at(image)?.properties;
        let whole: u32 = properties.iter().map(Property::size).sum();
        if size != whole || count as usize != properties.len() {
            return Err(Failure::InvalidParameter);
        }
        let mut value = target.add(properties.len()).cast::<u8>();
        for (index, property) in properties.iter().enumerate() {
            property.write(target.add(index), value)?;
            value = value.add(property.value.len());
        }
    }

    fn GdipSetPropertyItem(image: *mut Image, item: *const Item) {
        let item = *item.as_ref().ok_or(Failure::InvalidParameter)?;
        let property = Property {
            id: item.id,
            kind: item.kind,
            value: crate::list(item.value, item.length as i32)?.to_vec(),
        };
        let properties = &mut at(image)?.properties;
        match properties.iter_mut().find(|other| other.id == item.id) {
            Some(old) => *old = property,
            None => properties.push(property),
        }
    }

    fn GdipRemovePropertyItem(image: *mut Image, id: u32) {
        find(image, id)?;
        at(image)?.properties.retain(|property| property.id != id);
    }
}
