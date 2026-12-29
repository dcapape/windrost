//! Images: bitmaps in memory, our own or the program's.

use crate::codec::{self, Kind, Source};
use crate::metafile::{Flat, Metafile};
use crate::properties::Property;
use crate::raster::Area;
use crate::saving::Saving;
use crate::surface::{self, ARGB, RGB_32, Surface};
use crate::{Failure, Rect, Result, WholeRect, api, at, discard, gdi, give, put};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

pub struct Image {
    pub width: i32,
    pub height: i32,
    /// From one row to the next. Negative if the first one is the bottom one.
    stride: i32,
    pub format: i32,
    data: *mut u8,
    /// The pixels, if they are not the program's. It is only kept to free them at the end.
    own: Vec<u32>,
    pub palette: Vec<u32>,
    /// Dots per inch, horizontally and vertically.
    pub density: (f32, f32),
    pub properties: Vec<Property>,
    /// The file it came from, in case it has more images.
    pub source: Option<Rc<Source>>,
    /// `ImageFlags`, for those that come from a file.
    pub flags: Option<u32>,
    /// The file with several images to which more are being added.
    pub saving: Option<Saving>,
    lock: Option<Lock>,
    /// If it is one, there are no pixels.
    pub metafile: Option<Box<Metafile>>,
}

/// What the program holds between `LockBits` and `UnlockBits`.
struct Lock {
    rect: WholeRect,
    data: Data,
    is_written: bool,
    /// It is a copy in another format: at the end it has to be brought back.
    is_copy: bool,
    _own: Vec<u32>,
}

/// `BitmapData`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Data {
    width: u32,
    height: u32,
    stride: i32,
    format: i32,
    start: *mut u8,
    reserved: u64,
}

const SCREEN: (f32, f32) = (96.0, 96.0);

impl Image {
    pub fn new(width: i32, height: i32, format: i32) -> Result<Self> {
        if width <= 0 || height <= 0 || !surface::is_known(format) {
            return Err(Failure::InvalidParameter);
        }
        let stride = surface::stride(width, format);
        let mut own = codec::room(stride as usize / 4 * height as usize)?;
        Ok(Self {
            data: own.as_mut_ptr().cast(),
            own,
            ..Self::over(width, height, stride, format, core::ptr::null_mut())
        })
    }

    /// With the pixels of the program.
    pub fn over(width: i32, height: i32, stride: i32, format: i32, data: *mut u8) -> Self {
        Self {
            width,
            height,
            stride,
            format,
            data,
            own: Vec::new(),
            palette: Vec::new(),
            density: SCREEN,
            properties: Vec::new(),
            source: None,
            flags: None,
            saving: None,
            lock: None,
            metafile: None,
        }
    }

    /// With the pixels as they were in memory. If the rows are missing, it fails.
    pub fn from_bytes(
        (width, height): (i32, i32),
        stride: i32,
        format: i32,
        palette: Vec<u32>,
        data: &[u8],
    ) -> Result<Self> {
        let mut image = Self::new(width, height, format)?;
        let needed = (width as usize * surface::bits(format) as usize).div_ceil(8);
        let step = stride.unsigned_abs() as usize;
        let whole = step.checked_mul(height as usize);
        if step < needed || whole.is_none_or(|whole| whole > data.len()) {
            return Err(Failure::InvalidParameter);
        }
        for (y, row) in data.chunks_exact(step).take(height as usize).enumerate() {
            let y = if stride < 0 {
                height - 1 - y as i32
            } else {
                y as i32
            };
            // SAFETY: the row of the image has all those bytes.
            unsafe {
                image
                    .start_of(y)
                    .copy_from_nonoverlapping(row.as_ptr(), needed)
            };
        }
        image.palette = palette;
        Ok(image)
    }

    /// With those colors, from top to bottom.
    pub fn from_colors(width: i32, height: i32, format: i32, colors: &[u32]) -> Result<Self> {
        let mut image = Self::new(width, height, format)?;
        for (row, colors) in colors.chunks_exact(width as usize).enumerate() {
            image.set_row(0, row as i32, colors);
        }
        Ok(image)
    }

    pub fn area(&self) -> Area {
        Area {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }

    pub fn bounds(&self) -> Rect {
        if let Some(metafile) = &self.metafile {
            return metafile.bounds();
        }
        Rect::new(0.0, 0.0, self.width as f32, self.height as f32)
    }

    pub fn surface(&self) -> Surface {
        Surface {
            data: self.data,
            stride: self.stride as isize,
            format: self.format,
            palette: &raw const self.palette[..],
            left: 0,
            top: 0,
        }
    }

    fn start_of(&self, y: i32) -> *mut u8 {
        debug_assert!((0..self.height).contains(&y));
        // SAFETY: the row belongs to the image.
        unsafe { self.data.offset(y as isize * self.stride as isize) }
    }

    /// The colors of a row.
    pub fn row(&self, y: i32) -> impl Iterator<Item = u32> + '_ {
        let row = self.start_of(y);
        // SAFETY: the pixels belong to that row.
        (0..self.width as usize)
            .map(move |x| unsafe { surface::read(self.format, &self.palette, row, x) })
    }

    pub fn get(&self, x: i32, y: i32) -> u32 {
        // SAFETY: the caller has checked that it is inside.
        unsafe { surface::read(self.format, &self.palette, self.start_of(y), x as usize) }
    }

    pub fn set(&mut self, x: i32, y: i32, color: u32) {
        let row = self.start_of(y);
        // SAFETY: the caller has checked that it is inside.
        unsafe { surface::write(self.format, &self.palette, row, x as usize, color) };
    }

    /// Sets a color of the palette, by its number.
    pub fn set_index(&mut self, x: i32, y: i32, index: u8) {
        let row = self.start_of(y);
        // SAFETY: the caller has checked that it is inside.
        unsafe { surface::write_index(self.format, row, x as usize, index) };
    }

    /// The numbers of the colors of a row, for those that have a palette.
    pub fn indexes(&self, y: i32) -> impl Iterator<Item = u8> + '_ {
        let row = self.start_of(y);
        // SAFETY: the pixels belong to that row.
        (0..self.width as usize).map(move |x| unsafe { surface::read_index(self.format, row, x) })
    }

    /// The same, as many in each byte as fit.
    pub fn pack_indexes(&self, y: i32, target: &mut Vec<u8>) {
        let bits = surface::bits(self.format);
        let mut indexes = self.indexes(y);
        while let Some(first) = indexes.next() {
            let more =
                (1..8 / bits).fold(first, |byte, _| byte << bits | indexes.next().unwrap_or(0));
            target.push(more);
        }
    }

    pub fn whole(&self) -> WholeRect {
        rect_of(None, self)
    }

    pub fn is_from(&self, kind: Kind) -> bool {
        self.source.as_ref().is_some_and(|source| source.is(kind))
    }

    pub fn set_row(&mut self, x: i32, y: i32, colors: &[u32]) {
        for (index, &color) in colors.iter().enumerate() {
            self.set(x + index as i32, y, color);
        }
    }

    fn contains(&self, rect: &WholeRect) -> bool {
        let fits = |start: i32, size: i32, whole: i32| {
            start >= 0 && size > 0 && start.checked_add(size).is_some_and(|end| end <= whole)
        };
        fits(rect.x, rect.width, self.width) && fits(rect.y, rect.height, self.height)
    }

    /// A piece, in another format.
    pub fn copy(&self, rect: WholeRect, format: i32) -> Result<Self> {
        if !self.contains(&rect) {
            // It is what GDI+ answers.
            return Err(Failure::OutOfMemory);
        }
        let mut copy = Self::new(rect.width, rect.height, format)?;
        copy.density = self.density;
        copy.properties = self.properties.clone();
        copy.palette = self.palette.clone();
        for y in 0..rect.height {
            let colors = self.row(rect.y + y);
            let colors = colors.skip(rect.x as usize).take(rect.width as usize);
            for (x, color) in colors.enumerate() {
                copy.set(x as i32, y, color);
            }
        }
        // If whole, it can be asked for another of the images in the file.
        if rect.width == self.width && rect.height == self.height {
            copy.source = self.source.clone();
        }
        Ok(copy)
    }

    /// Sets the pixels of another one, and leaves the rest as it was.
    pub fn take_pixels(&mut self, other: Self) {
        let Self {
            width,
            height,
            stride,
            format,
            data,
            own,
            palette,
            ..
        } = other;
        (self.width, self.height, self.stride) = (width, height, stride);
        (self.format, self.data, self.own) = (format, data, own);
        self.palette = palette;
    }

    /// `RotateFlipType`: quarter turns, plus 4 if left and right are then swapped.
    pub fn turn(&mut self, kind: i32) -> Result {
        if !(0..8).contains(&kind) {
            return Err(Failure::InvalidParameter);
        }
        let (quarters, is_flipped) = (kind & 3, kind & 4 != 0);
        let (width, height) = (self.width, self.height);
        let (new_width, new_height) = match quarters & 1 {
            0 => (width, height),
            _ => (height, width),
        };
        let mut turned = Self::new(new_width, new_height, self.format)?;
        turned.palette = self.palette.clone();
        for y in 0..new_height {
            for x in 0..new_width {
                let from = if is_flipped { new_width - 1 - x } else { x };
                let (old_x, old_y) = match quarters {
                    0 => (from, y),
                    1 => (y, height - 1 - from),
                    2 => (width - 1 - from, height - 1 - y),
                    _ => (width - 1 - y, from),
                };
                turned.set(x, y, self.get(old_x, old_y));
            }
        }
        if quarters & 1 != 0 {
            self.density = (self.density.1, self.density.0);
        }
        self.take_pixels(turned);
        Ok(())
    }

    fn lock(&mut self, rect: WholeRect, flags: u32, format: i32, data: &mut Data) -> Result {
        const READ: u32 = 1;
        const WRITE: u32 = 2;
        const USER: u32 = 4;
        if self.lock.is_some() {
            return Err(Failure::WrongState);
        }
        if !self.contains(&rect) || !surface::is_known(format) {
            return Err(Failure::InvalidParameter);
        }
        let first_bit = rect.x * surface::bits(format);
        let mut own = Vec::new();
        let is_direct = format == self.format && flags & USER == 0 && first_bit % 8 == 0;
        if is_direct {
            data.stride = self.stride;
            // SAFETY: the rectangle belongs to the image.
            data.start = unsafe { self.start_of(rect.y).add(first_bit as usize / 8) };
        } else if flags & USER == 0 {
            data.stride = surface::stride(rect.width, format);
            own = codec::room(data.stride as usize / 4 * rect.height as usize)?;
            data.start = own.as_mut_ptr().cast();
        }
        (data.width, data.height) = (rect.width as u32, rect.height as u32);
        data.format = format;
        let lock = Lock {
            rect,
            data: *data,
            is_written: flags & WRITE != 0,
            is_copy: !is_direct,
            _own: own,
        };
        if lock.is_copy && flags & READ != 0 {
            let mut copy = lock.image(&self.palette);
            for y in 0..rect.height {
                for x in 0..rect.width {
                    copy.set(x, y, self.get(rect.x + x, rect.y + y));
                }
            }
        }
        self.lock = Some(lock);
        Ok(())
    }

    fn unlock(&mut self) -> Result {
        let lock = self.lock.take().ok_or(Failure::WrongState)?;
        if lock.is_copy && lock.is_written {
            let copy = lock.image(&self.palette);
            for y in 0..copy.height {
                for x in 0..copy.width {
                    self.set(lock.rect.x + x, lock.rect.y + y, copy.get(x, y));
                }
            }
        }
        Ok(())
    }
}

impl Lock {
    /// What the program holds, as another image.
    fn image(&self, palette: &[u32]) -> Image {
        let Data {
            stride,
            format,
            start,
            ..
        } = self.data;
        Image {
            palette: palette.to_vec(),
            ..Image::over(self.rect.width, self.rect.height, stride, format, start)
        }
    }
}

/// `BITMAPINFOHEADER`, with what is needed of it.
#[repr(C)]
pub struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    density: [i32; 2],
    used: u32,
    important: u32,
}

impl Header {
    /// What goes before the pixels when they are together: the header and the colors.
    pub fn before_pixels(&self) -> usize {
        let count = match (self.bits, self.used) {
            (..=8, 0) => 1 << self.bits,
            (_, used) => used,
        };
        self.size as usize + count as usize * 4
    }
}

/// The format of the Windows bitmaps that have those bits per pixel.
pub fn format_of(bits: u16) -> Result<i32> {
    Ok(match bits {
        1 => surface::BIT_1,
        4 => surface::BIT_4,
        8 => surface::BIT_8,
        16 => surface::RGB_555,
        24 => surface::RGB_24,
        32 => RGB_32,
        _ => return Err(Failure::NotImplemented),
    })
}

/// An image with the pixels of a `BITMAPINFO` of the program.
pub unsafe fn from_information(information: *const Header, data: *mut u8) -> Result<Image> {
    let header = unsafe { information.as_ref() }.ok_or(Failure::InvalidParameter)?;
    if header.compression != 0 {
        return Err(Failure::NotImplemented);
    }
    let format = format_of(header.bits)?;
    let (width, height) = (header.width, header.height.checked_abs().unwrap_or(0));
    if width <= 0 || height == 0 || data.is_null() {
        return Err(Failure::InvalidParameter);
    }
    let stride = surface::stride(width, format);
    let mut image = match header.height < 0 {
        true => Image::over(width, height, stride, format, data),
        // The first one is the bottom one.
        false => {
            let top = unsafe { data.add((height as usize - 1) * stride as usize) };
            Image::over(width, height, -stride, format, top)
        }
    };
    if surface::is_indexed(format) {
        let most = 1 << header.bits;
        let count = if header.used == 0 {
            most
        } else {
            header.used.min(most)
        };
        let colors = unsafe { information.cast::<u8>().add(header.size as usize) };
        let color = |at: u32| unsafe { colors.cast::<u32>().add(at as usize).read_unaligned() };
        image.palette = (0..count).map(|at| color(at) | 0xFF00_0000).collect();
    }
    Ok(image)
}

/// The image of an icon file: twice as high as it is, because below there is a mask of what is not
/// seen.
pub fn from_icon(data: &[u8]) -> Result<Image> {
    let broken = Failure::InvalidParameter;
    if data.len() < size_of::<Header>() {
        return Err(broken);
    }
    // SAFETY: it has just been checked that it fits.
    let mut header = unsafe { data.as_ptr().cast::<Header>().read_unaligned() };
    header.height /= 2;
    let (width, height) = (header.width, header.height);
    let is_right = (1..=1 << 12).contains(&width) && (1..=1 << 12).contains(&height);
    let format = format_of(header.bits)?;
    if !is_right || header.size as usize != size_of::<Header>() || header.used > 256 {
        return Err(broken);
    }
    let start = header.before_pixels();
    let stride = surface::stride(width, format) as usize;
    let mask_stride = surface::stride(width, surface::BIT_1) as usize;
    let mask = start + stride * height as usize;
    let rows = data.get(mask..).unwrap_or_default();
    if data.len() < mask {
        return Err(broken);
    }
    let mut whole = room_for(data, start)?;
    // SAFETY: the header and the colors are together, and the pixels fit.
    let image = unsafe {
        whole.as_mut_ptr().cast::<Header>().write_unaligned(header);
        let pixels = data.as_ptr().add(start).cast_mut();
        from_information(whole.as_ptr().cast(), pixels)?
    };
    let mut result = Image::new(width, height, ARGB)?;
    // Those of 32 bits already say how opaque they are, except for the old ones.
    let has_alpha = image.format == RGB_32
        && data[start..mask]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|color| color[3] != 0);
    for y in 0..height {
        let from = (height - 1 - y) as usize;
        for x in 0..width {
            let is_hidden = rows
                .get(from * mask_stride + x as usize / 8)
                .is_some_and(|byte| byte & 0x80 >> (x % 8) != 0);
            let color = match has_alpha {
                true => {
                    let at = start + from * stride + x as usize * 4;
                    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
                }
                false if is_hidden => 0,
                false => image.get(x, y),
            };
            result.set(x, y, color);
        }
    }
    Ok(result)
}

/// The start of some data, in memory of our own.
fn room_for(data: &[u8], size: usize) -> Result<Vec<u32>> {
    let mut own = codec::room(size.div_ceil(4))?;
    let part = data.get(..size).ok_or(Failure::InvalidParameter)?;
    // SAFETY: there is space for all of it.
    unsafe {
        own.as_mut_ptr()
            .cast::<u8>()
            .copy_from_nonoverlapping(part.as_ptr(), size)
    };
    Ok(own)
}

/// `ColorPalette`: what kind of colors it has, how many there are and the colors.
#[repr(C)]
pub struct Palette {
    flags: u32,
    pub count: u32,
    colors: [u32; 0],
}

impl Palette {
    /// Those that go after it. The program guarantees that they are there.
    pub unsafe fn colors_mut(&mut self) -> &mut [u32] {
        let start = (&raw mut self.colors).cast::<u32>();
        unsafe { core::slice::from_raw_parts_mut(start, self.count.min(256) as usize) }
    }

    /// Puts others in it, if they fit in those it had. `kind` is the `PaletteType` they are of.
    pub unsafe fn fill(&mut self, kind: u32, colors: &[u32]) -> bool {
        if colors.len() > self.count as usize {
            return false;
        }
        /// The optimal one does not say what it is.
        const OPTIMAL: u32 = 1;
        let flags = if kind == OPTIMAL { 0 } else { kind << 8 };
        (self.flags, self.count) = (flags, colors.len() as u32);
        unsafe { self.colors_mut() }.copy_from_slice(colors);
        true
    }
}

/// The one an image with a palette has if no other is set: black and white, the 16 colors of
/// always, or those plus a cube of six steps in each direction.
fn first_palette(format: i32) -> Vec<u32> {
    const BASIC: [u32; 16] = [
        0x00_0000, 0x80_0000, 0x00_8000, 0x80_8000, 0x00_0080, 0x80_0080, 0x00_8080, 0x80_8080,
        0xC0_C0C0, 0xFF_0000, 0x00_FF00, 0xFF_FF00, 0x00_00FF, 0xFF_00FF, 0x00_FFFF, 0xFF_FFFF,
    ];
    const SIDE: u32 = 6;
    const STEP: u32 = 51;
    const EMPTY: usize = 24;
    let opaque = |color: u32| 0xFF00_0000 | color;
    let count = 1usize << surface::bits(format);
    if count == 2 {
        return [0, 0xFF_FFFF].map(opaque).to_vec();
    }
    let mut colors = BASIC.map(opaque).to_vec();
    if count > BASIC.len() {
        colors.resize(BASIC.len() + EMPTY, 0);
        let cube = (0..SIDE * SIDE * SIDE).map(|index| {
            let [red, green, blue] = [index / (SIDE * SIDE), index / SIDE % SIDE, index % SIDE];
            opaque((red << 16 | green << 8 | blue) * STEP)
        });
        colors.extend(cube);
    }
    colors
}

fn rect_of(rect: Option<&WholeRect>, image: &Image) -> WholeRect {
    rect.copied().unwrap_or(WholeRect {
        x: 0,
        y: 0,
        width: image.width,
        height: image.height,
    })
}

api! {
    fn GdipCreateBitmapFromScan0(
        width: i32, height: i32, stride: i32, format: i32, data: *mut u8, target: *mut *mut Image,
    ) {
        let mut image = match data.is_null() {
            true => Image::new(width, height, format)?,
            false => {
                let is_right = stride % 4 == 0 && surface::is_known(format);
                if width <= 0 || height <= 0 || !is_right {
                    return Err(Failure::InvalidParameter);
                }
                Image::over(width, height, stride, format, data)
            }
        };
        if surface::is_indexed(format) {
            image.palette = first_palette(format);
        }
        give(target, image)?;
    }

    fn GdipCreateBitmapFromGraphics(
        width: i32, height: i32, graphics: *mut crate::graphics::Graphics, target: *mut *mut Image,
    ) {
        let density = at(graphics)?.density;
        let mut image = Image::new(width, height, surface::PREMULTIPLIED)?;
        image.density = (density, density);
        give(target, image)?;
    }

    fn GdipCreateBitmapFromGdiDib(
        information: *const Header, data: *mut u8, target: *mut *mut Image,
    ) {
        give(target, from_information(information, data)?)?;
    }

    fn GdipCreateBitmapFromHBITMAP(bitmap: u64, _palette: u64, target: *mut *mut Image) {
        let (width, height, colors) = gdi::pixels(bitmap)?;
        give(target, Image::from_colors(width, height, RGB_32, &colors)?)?;
    }

    /// Transparent parts let the background color show through.
    fn GdipCreateHBITMAPFromBitmap(image: *mut Image, target: *mut u64, background: u32) {
        let image = &*Flat::new(at(image)?)?;
        put(target, 0)?;
        let (bitmap, bits) = gdi::bitmap(image.width, image.height)?;
        let below = background | 0xFF00_0000;
        let mut next = bits.cast::<u32>();
        for y in 0..image.height {
            for color in image.row(y) {
                next.write(surface::over(below, color));
                next = next.add(1);
            }
        }
        put(target, bitmap)?;
    }

    fn GdipCloneImage(image: *mut Image, target: *mut *mut Image) {
        let image = at(image)?;
        if let Some(metafile) = &image.metafile {
            return give(target, Image::of_metafile(metafile.copy()?));
        }
        give(target, image.copy(rect_of(None, image), image.format)?)?;
    }

    fn GdipCloneBitmapArea(
        x: f32, y: f32, width: f32, height: f32, format: i32, image: *mut Image,
        target: *mut *mut Image,
    ) {
        let [x, y, width, height] = [x, y, width, height].map(crate::matrix::round);
        give(target, at(image)?.copy(WholeRect { x, y, width, height }, format)?)?;
    }

    fn GdipCloneBitmapAreaI(
        x: i32, y: i32, width: i32, height: i32, format: i32, image: *mut Image,
        target: *mut *mut Image,
    ) {
        give(target, at(image)?.copy(WholeRect { x, y, width, height }, format)?)?;
    }

    fn GdipDisposeImage(image: *mut Image) {
        discard(image)?;
    }

    fn GdipGetImageType(image: *mut Image, target: *mut i32) {
        /// `ImageTypeBitmap` and `ImageTypeMetafile`.
        const BITMAP: i32 = 1;
        const METAFILE: i32 = 2;
        let is_metafile = at(image)?.metafile.is_some();
        put(target, if is_metafile { METAFILE } else { BITMAP })?;
    }

    fn GdipGetImageWidth(image: *mut Image, target: *mut u32) {
        put(target, at(image)?.bounds().width as u32)?;
    }

    fn GdipGetImageHeight(image: *mut Image, target: *mut u32) {
        put(target, at(image)?.bounds().height as u32)?;
    }

    fn GdipGetImageDimension(image: *mut Image, width: *mut f32, height: *mut f32) {
        let image = at(image)?;
        let bounds = image.bounds();
        let own = (bounds.width, bounds.height);
        let size = image.metafile.as_ref().map_or(own, |metafile| metafile.dimension());
        put(width, size.0)?;
        put(height, size.1)?;
    }

    fn GdipGetImageBounds(image: *mut Image, target: *mut Rect, unit: *mut i32) {
        put(target, at(image)?.bounds())?;
        put(unit, 2)?;
    }

    fn GdipGetImageHorizontalResolution(image: *mut Image, target: *mut f32) {
        put(target, at(image)?.density.0)?;
    }

    fn GdipGetImageVerticalResolution(image: *mut Image, target: *mut f32) {
        put(target, at(image)?.density.1)?;
    }

    fn GdipBitmapSetResolution(image: *mut Image, across: f32, down: f32) {
        if across <= 0.0 || down <= 0.0 {
            return Err(Failure::InvalidParameter);
        }
        at(image)?.density = (across, down);
    }

    fn GdipGetImagePixelFormat(image: *mut Image, target: *mut i32) {
        put(target, at(image)?.format)?;
    }

    fn GdipImageRotateFlip(image: *mut Image, kind: i32) {
        let image = at(image)?;
        if image.metafile.is_some() {
            return Err(Failure::NotImplemented);
        }
        image.turn(kind)?;
    }

    fn GdipBitmapGetPixel(image: *mut Image, x: i32, y: i32, target: *mut u32) {
        let image = at(image)?;
        if !image.contains(&WholeRect { x, y, width: 1, height: 1 }) {
            return Err(Failure::InvalidParameter);
        }
        put(target, image.get(x, y))?;
    }

    fn GdipBitmapSetPixel(image: *mut Image, x: i32, y: i32, color: u32) {
        let image = at(image)?;
        if !image.contains(&WholeRect { x, y, width: 1, height: 1 }) {
            return Err(Failure::InvalidParameter);
        }
        image.set(x, y, color);
    }

    fn GdipBitmapLockBits(
        image: *mut Image, rect: *const WholeRect, flags: u32, format: i32, data: *mut Data,
    ) {
        let image = at(image)?;
        let rect = rect_of(rect.as_ref(), image);
        image.lock(rect, flags, format, at(data)?)?;
    }

    fn GdipBitmapUnlockBits(image: *mut Image, _data: *mut Data) {
        at(image)?.unlock()?;
    }

    fn GdipGetImagePaletteSize(image: *mut Image, target: *mut i32) {
        let image = at(image)?;
        if image.metafile.is_some() {
            put(target, 0)?;
            return Err(Failure::Generic);
        }
        let count = image.palette.len().max(1);
        put(target, (size_of::<Palette>() + count * 4) as i32)?;
    }

    fn GdipGetImagePalette(image: *mut Image, palette: *mut Palette, size: i32) {
        let colors = &at(image)?.palette;
        if (size as usize) < size_of::<Palette>() + colors.len() * 4 {
            return Err(Failure::InvalidParameter);
        }
        let palette = at(palette)?;
        /// `PaletteFlagsHasAlpha`, `PaletteFlagsGrayScale` and `PaletteFlagsHalftone`.
        const HAS_ALPHA: u32 = 1;
        const GRAY: u32 = 2;
        const HALFTONE: u32 = 4;
        let is_clear = colors.iter().any(|color| color >> 24 != 255);
        let gray = |color: &u32| {
            let [_, r, g, b] = color.to_be_bytes();
            r == g && g == b
        };
        let is_gray = colors.len() == 256 && colors.iter().all(gray);
        let flags = if colors.len() == 256 && *colors == first_palette(surface::BIT_8) {
            HALFTONE
        } else {
            (if is_clear { HAS_ALPHA } else { 0 }) | (if is_gray { GRAY } else { 0 })
        };
        (palette.flags, palette.count) = (flags, colors.len() as u32);
        (&raw mut palette.colors).cast::<u32>().copy_from(colors.as_ptr(), colors.len());
    }

    fn GdipSetImagePalette(image: *mut Image, palette: *const Palette) {
        let count = palette.as_ref().ok_or(Failure::InvalidParameter)?.count.min(256);
        let colors = (&raw const (*palette).colors).cast::<u32>();
        at(image)?.palette = (0..count as usize).map(|index| *colors.add(index)).collect();
    }

    fn GdipGetImageFlags(image: *mut Image, target: *mut u32) {
        /// `ImageFlagsHasRealPixelSize` and `ImageFlagsHasAlpha`.
        const REAL_SIZE: u32 = 0x2000;
        const ALPHA: u32 = 2;
        let image = at(image)?;
        let has_alpha = surface::has_alpha(image.format);
        let own = REAL_SIZE | if has_alpha { ALPHA } else { 0 };
        put(target, image.flags.unwrap_or(own))?;
    }

    fn GdipImageForceValidation(image: *mut Image) {
        at(image)?;
    }

    fn GdipGetImageThumbnail(
        image: *mut Image, width: u32, height: u32, target: *mut *mut Image, _stop: u64, _data: u64,
    ) {
        /// What it measures if the program does not say.
        const SIDE: u32 = 120;
        if at(image)?.metafile.is_some() {
            return Err(Failure::InvalidParameter);
        }
        let side = |size: u32| if size == 0 { SIDE } else { size } as i32;
        let (width, height) = (side(width), side(height));
        let mut small = Image::new(width, height, ARGB)?;
        let mut graphics = core::ptr::null_mut();
        let answers = [
            crate::graphics::GdipGetImageGraphicsContext(&mut small, &mut graphics),
            crate::graphics::GdipSetInterpolationMode(graphics, 7),
            crate::sample::GdipDrawImageRectI(graphics, image, 0, 0, width, height),
            crate::graphics::GdipDeleteGraphics(graphics),
        ];
        if answers != [0; 4] {
            return Err(Failure::Generic);
        }
        give(target, small)?;
    }
}

impl Image {
    /// Switches to another of the images in its file.
    pub fn select(&mut self, index: u32) -> Result {
        let source = self.source.clone().ok_or(Failure::Win32)?;
        let mut other = source.decode(index)?;
        self.density = other.density;
        self.properties = core::mem::take(&mut other.properties);
        self.take_pixels(other);
        Ok(())
    }
}
