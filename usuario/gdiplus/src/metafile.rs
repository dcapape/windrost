//! Metafiles: drawings saved step by step. Those of GDI, old (WMF) and new (EMF), and those of
//! GDI+, which go inside the comments of a new one (EMF+), alone or with the same drawing for GDI.

use crate::bitmap::Image;
use crate::codec::{Kind, Source};
use crate::gdi::{self, Handle};
use crate::graphics::Graphics;
use crate::matrix::round;
use crate::player::Player;
use crate::recorder::Recorder;
use crate::stream::{self, Stream};
use crate::surface::{ARGB, RGB_32};
use crate::{Failure, Rect, Result, WholeRect, api, at, give, put, sample};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::ops::Range;
use core::ptr::null_mut;

/// `MetafileType`.
const PLACED: i32 = 2;
pub const ONLY_GDI: i32 = 3;
pub const ONLY_PLUS: i32 = 4;
pub const BOTH: i32 = 5;

/// `EMR_HEADER`, `EMR_EOF` and `EMR_GDICOMMENT`.
pub const HEADER: u32 = 1;
pub const END: u32 = 14;
const COMMENT: u32 = 70;
/// What the comments of GDI+ start with.
pub const PLUS: &[u8; 4] = b"EMF+";
/// `EmfPlusRecordTypeHeader` and `GetDC`.
pub const PLUS_HEADER: u32 = 0x4001;
pub const PLUS_CONTEXT: u32 = 0x4004;
/// What is added to the numbers of the steps of the old ones.
pub const OLD: u32 = 0x1_0000;

/// Hundredths of a millimeter in an inch.
pub const INCH: f32 = 2540.0;

/// `MetafileHeader`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Header {
    kind: i32,
    size: u32,
    version: u32,
    /// `EmfPlusFlags`.
    flags: u32,
    dots: [f32; 2],
    bounds: WholeRect,
    /// `ENHMETAHEADER3` or `METAHEADER`.
    own: [u8; 88],
    plus_size: i32,
    logical: [i32; 2],
}

/// `WmfPlaceableFileHeader`: what says how big an old one is.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Place {
    key: u32,
    _handle: u16,
    pub edges: [i16; 4],
    inch: u16,
    _reserved: u32,
    sum: u16,
}

impl Place {
    const KEY: u32 = 0x9AC6_CDD7;
    pub const SIZE: usize = size_of::<Self>();

    fn new(edges: [i16; 4], inch: u16) -> Self {
        let mut place = Self {
            key: Self::KEY,
            _handle: 0,
            edges,
            inch,
            _reserved: 0,
            sum: 0,
        };
        place.sum = place.expected();
        place
    }

    /// Hundredths of a millimeter, across and down, and the dots per inch.
    pub fn size(&self) -> ([i32; 2], f32) {
        let [left, top, right, bottom] = { self.edges }.map(|edge| edge as i32);
        let dots = self.inch as f32;
        let side = |side: i32| round(side.abs() as f32 * INCH / dots);
        ([side(right - left), side(bottom - top)], dots)
    }

    pub fn bytes(&self) -> [u8; Self::SIZE] {
        // SAFETY: they are numbers without gaps.
        unsafe { core::mem::transmute(*self) }
    }

    fn read(data: &[u8]) -> Option<Self> {
        let bytes: [u8; Self::SIZE] = data.get(..Self::SIZE)?.try_into().ok()?;
        // SAFETY: any bytes are worth it.
        let place: Self = unsafe { core::mem::transmute(bytes) };
        (place.key == Self::KEY && place.inch != 0).then_some(place)
    }

    /// Joined with one another, the numbers before this one.
    fn expected(&self) -> u16 {
        let bytes = self.bytes();
        let words = bytes[..Self::SIZE - 2].as_chunks::<2>().0;
        words
            .iter()
            .fold(0, |sum, &word| sum ^ u16::from_le_bytes(word))
    }

    fn is_right(&self) -> bool {
        self.key == Self::KEY && self.inch != 0 && self.sum == self.expected()
    }
}

/// What is drawn, as it is in the file.
#[derive(Clone)]
enum Data {
    New(Rc<Vec<u8>>),
    Old(Place, Rc<Vec<u8>>),
    /// Someone has taken it.
    Nothing,
}

/// If it is being recorded, who has the recorder.
enum Stage {
    Waiting(Box<Recorder>),
    Busy(*mut Graphics),
    Done,
}

pub struct Metafile {
    data: Data,
    header: Header,
    stage: Stage,
    /// Dots per inch from which what GDI cannot draw becomes an image. It is only kept.
    limit: u32,
    /// Who is going through it, while the program is told of each step.
    pub player: *mut Player,
}

pub fn word(data: &[u8], at: usize) -> i32 {
    let bytes = data.get(at..at + 4).and_then(|bytes| bytes.try_into().ok());
    i32::from_le_bytes(bytes.unwrap_or_default())
}

fn short(data: &[u8], at: usize) -> u32 {
    word(
        &[data.get(at..at + 2).unwrap_or(&[0, 0]), &[0, 0]].concat(),
        0,
    ) as u32
}

fn is_new(data: &[u8]) -> bool {
    const SIGNATURE: i32 = 0x464D_4520;
    let is_whole = data.len() >= 88 && word(data, 48) as u32 as usize <= data.len();
    is_whole && word(data, 0) == HEADER as i32 && word(data, 40) == SIGNATURE
}

/// The start of a GDI one: whether it is in memory or in a file, and the size of its header.
fn is_old(data: &[u8]) -> bool {
    const HEADER: u32 = 9;
    data.len() >= 18 && matches!(short(data, 0), 1 | 2) && short(data, 2) == HEADER
}

/// The steps of a new one: their number and their data.
fn records(data: &[u8]) -> impl Iterator<Item = (u32, Range<usize>)> + '_ {
    let mut next = 0;
    core::iter::from_fn(move || {
        let start = next;
        let size = word(data, start + 4) as u32 as usize;
        let end = start.checked_add(size)?;
        if size < 8 || end > data.len() {
            return None;
        }
        next = end;
        Some((word(data, start) as u32, start + 8..end))
    })
}

/// Those of an old one.
fn old_records(data: &[u8]) -> impl Iterator<Item = (u32, Range<usize>)> + '_ {
    const HEADER: usize = 18;
    let mut next = HEADER;
    core::iter::from_fn(move || {
        let start = next;
        let size = (word(data, start) as u32 as usize).checked_mul(2)?;
        let end = start.checked_add(size)?;
        let kind = short(data, start + 4);
        if size < 6 || end > data.len() || kind == 0 {
            return None;
        }
        next = end;
        Some((OLD | kind, start + 6..end))
    })
}

/// The part of GDI+ of a comment, if it is its own.
fn plus_part(data: &[u8], range: &Range<usize>) -> Option<Range<usize>> {
    let start = range.start + 4;
    let size = word(data, range.start) as u32 as usize;
    let end = start.checked_add(size)?.min(range.end);
    (data.get(start..start + 4)? == PLUS).then_some(start + 4..end)
}

/// The steps of GDI+ of a comment: number, flags and data.
fn plus_records(data: &[u8], part: Range<usize>) -> impl Iterator<Item = Step> + '_ {
    const HEAD: usize = 12;
    let mut next = part.start;
    core::iter::from_fn(move || {
        let start = next;
        if start + HEAD > part.end {
            return None;
        }
        let size = word(data, start + 4) as u32 as usize;
        let length = word(data, start + 8) as u32 as usize;
        let end = start.checked_add(size)?;
        if size < HEAD || end > part.end || length > size - HEAD {
            return None;
        }
        next = end;
        Some(Step {
            kind: short(data, start),
            flags: short(data, start + 2) as u16,
            data: start + HEAD..start + HEAD + length,
        })
    })
}

/// One of the steps, as programs see them.
pub struct Step {
    pub kind: u32,
    pub flags: u16,
    pub data: Range<usize>,
}

/// The size in pixels, from the frame in hundredths of a millimeter, which includes its last pixel.
fn placed(edges: [f32; 4], dots: [f32; 2]) -> WholeRect {
    let [across, down] = dots.map(|dots| dots / INCH);
    let [left, top, right, bottom] = edges;
    WholeRect {
        x: round(left * across),
        y: round(top * down),
        width: round((right - left) * across + 1.0),
        height: round((bottom - top) * down + 1.0),
    }
}

impl Header {
    /// Before recording anything.
    fn empty(kind: i32, dots: [f32; 2], logical: [i32; 2]) -> Self {
        let has_plus = kind != ONLY_GDI;
        Self {
            kind,
            version: crate::records::MAGIC,
            flags: has_plus as u32,
            dots,
            plus_size: if has_plus { 28 } else { 0 },
            logical: if has_plus { logical } else { [0, 0] },
            ..Self::nothing()
        }
    }

    const fn nothing() -> Self {
        Self {
            kind: 0,
            size: 0,
            version: 0,
            flags: 0,
            dots: [0.0; 2],
            bounds: WholeRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            own: [0; 88],
            plus_size: 0,
            logical: [0; 2],
        }
    }

    fn of_new(data: &[u8]) -> Self {
        let dots = |pixels: usize, millimeters: usize| {
            word(data, pixels) as f32 / (word(data, millimeters).max(1) as f32 / 25.4)
        };
        let mut header = Self {
            kind: ONLY_GDI,
            size: word(data, 48) as u32,
            version: word(data, 44) as u32,
            dots: [dots(72, 80), dots(76, 84)],
            ..Self::nothing()
        };
        header.own.copy_from_slice(&data[..88]);
        header.bounds = placed(
            [24, 28, 32, 36].map(|at| word(data, at) as f32),
            header.dots,
        );
        let first = records(data)
            .filter(|(kind, _)| *kind == COMMENT)
            .find_map(|(_, range)| plus_part(data, &range));
        let first = first.and_then(|part| plus_records(data, part).next());
        if let Some(Step {
            kind,
            flags,
            data: own,
        }) = first
            && kind == PLUS_HEADER
            && own.len() >= 16
        {
            header.kind = if flags & 1 != 0 { BOTH } else { ONLY_PLUS };
            let own = &data[own];
            header.version = word(own, 0) as u32;
            header.flags = word(own, 4) as u32;
            header.plus_size = own.len() as i32 + 12;
            header.logical = [word(own, 8), word(own, 12)];
        }
        header
    }

    fn of_old(place: &Place, data: &[u8]) -> Self {
        let [left, top, right, bottom] = { place.edges }.map(|edge| edge as i32);
        let dots = place.inch as f32;
        let mut header = Self {
            kind: PLACED,
            size: word(data, 6) as u32 * 2 + Self::PLACE,
            version: short(data, 4),
            dots: [dots, dots],
            bounds: WholeRect {
                x: left.min(right),
                y: top.min(bottom),
                width: (right - left).abs(),
                height: (bottom - top).abs(),
            },
            ..Self::nothing()
        };
        header.own[..18].copy_from_slice(&data[..18]);
        header
    }

    const PLACE: u32 = Place::SIZE as u32;

    fn rect(&self) -> Rect {
        self.bounds.into()
    }
}

impl Metafile {
    fn new(data: Data) -> Self {
        let header = match &data {
            Data::New(data) => Header::of_new(data),
            Data::Old(place, data) => Header::of_old(place, data),
            Data::Nothing => Header::nothing(),
        };
        Self {
            data,
            header,
            stage: Stage::Done,
            limit: 0,
            player: null_mut(),
        }
    }

    /// If it is a metafile, opens it. An old one that does not say its size becomes a new one.
    pub fn open(data: &[u8]) -> Option<Result<Self>> {
        if is_new(data) {
            return Some(Ok(Self::new(Data::New(Rc::new(data.to_vec())))));
        }
        if let Some(place) = Place::read(data) {
            let rest = &data[Place::SIZE..];
            return Some(match is_old(rest) {
                true => Ok(Self::new(Data::Old(place, Rc::new(rest.to_vec())))),
                false => Err(Failure::Generic),
            });
        }
        is_old(data).then(|| Ok(Self::new(Data::New(Rc::new(gdi::modern(data, None)?)))))
    }

    /// What is recorded in it is not known until the end.
    fn recording(recorder: Recorder) -> Self {
        let header = Header::empty(recorder.kind, recorder.dots, recorder.logical);
        let mut metafile = Self::new(Data::Nothing);
        metafile.header = header;
        metafile.stage = Stage::Waiting(Box::new(recorder));
        metafile.limit = 96;
        metafile
    }

    fn is_recording(&self) -> bool {
        !matches!(self.stage, Stage::Done)
    }

    /// Recorded, and nobody has taken it.
    pub fn check(&self) -> Result {
        match self.data {
            Data::Nothing => Err(Failure::InvalidParameter),
            _ => Ok(()),
        }
    }

    /// The place it takes up, in its pixels.
    pub fn bounds(&self) -> Rect {
        self.header.rect()
    }

    /// The same, in hundredths of a millimeter.
    pub fn dimension(&self) -> (f32, f32) {
        let WholeRect { width, height, .. } = self.header.bounds;
        let [across, down] = self.header.dots.map(|dots| INCH / dots.max(1.0));
        match &self.data {
            Data::New(data) => {
                let side = |from: usize, to: usize| (word(data, to) - word(data, from)) as f32;
                (side(24, 32) + across, side(28, 36) + down)
            }
            _ => (width as f32 * across, height as f32 * down),
        }
    }

    /// The dots per inch of those who drew in it.
    pub fn density(&self) -> f32 {
        match self.header.logical[0] {
            0 => 96.0,
            dots => dots as f32,
        }
    }

    pub fn has_plus(&self) -> bool {
        self.header.kind >= ONLY_PLUS
    }

    /// `MetafileDataType` and what its file has.
    pub fn file(&self) -> Option<(i32, Vec<u8>)> {
        match &self.data {
            Data::New(data) => Some((self.header.kind, data.to_vec())),
            Data::Old(place, data) => Some((PLACED, [&place.bytes()[..], data].concat())),
            Data::Nothing => None,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match &self.data {
            Data::New(data) | Data::Old(_, data) => data,
            Data::Nothing => &[],
        }
    }

    /// The box that an old one says it takes up.
    pub fn place(&self) -> Option<Place> {
        match self.data {
            Data::Old(place, _) => Some(place),
            _ => None,
        }
    }

    /// The steps that are drawn. Of one with GDI+, those of GDI only count between a `GetDC` and
    /// what comes next of GDI+.
    pub fn steps(&self) -> Vec<Step> {
        let plain = |(kind, data)| Step {
            kind,
            flags: 0,
            data,
        };
        let data = match &self.data {
            Data::Nothing => return Vec::new(),
            Data::Old(_, data) => return old_records(data).map(plain).collect(),
            Data::New(data) => data,
        };
        if !self.has_plus() {
            return records(data).map(plain).collect();
        }
        let (mut steps, mut is_lent) = (Vec::new(), false);
        for (kind, range) in records(data) {
            let part = match kind {
                COMMENT => plus_part(data, &range),
                _ => None,
            };
            if let Some(part) = part {
                steps.extend(plus_records(data, part));
                is_lent = steps.last().is_some_and(|step| step.kind == PLUS_CONTEXT);
            } else if is_lent || matches!(kind, HEADER | END) {
                steps.push(plain((kind, range)));
            }
        }
        steps
    }

    /// Gives it to GDI, and nothing is left here.
    fn detach(&mut self) -> Result<u64> {
        let handle = match &self.data {
            Data::New(data) => gdi::enhanced(data)?.give(),
            Data::Old(place, data) => gdi::enhanced(&gdi::modern(data, Some(place))?)?.give(),
            Data::Nothing => return Err(Failure::InvalidParameter),
        };
        self.data = Data::Nothing;
        Ok(handle)
    }

    /// What is recorded in it has finished.
    pub fn finish(&mut self, data: Vec<u8>) {
        let Header { dots, version, .. } = self.header;
        self.stage = Stage::Done;
        if !is_new(&data) {
            return;
        }
        // It keeps the measurements of the context it was recorded for.
        self.header = Header {
            dots,
            version,
            bounds: placed([24, 28, 32, 36].map(|at| word(&data, at) as f32), dots),
            ..Header::of_new(&data)
        };
        self.data = Data::New(Rc::new(data));
    }

    /// The recorder, for the only drawing there can be on it.
    pub fn start(&mut self) -> Result<Box<Recorder>> {
        match core::mem::replace(&mut self.stage, Stage::Busy(null_mut())) {
            Stage::Waiting(recorder) => Ok(recorder),
            other => {
                self.stage = other;
                Err(Failure::OutOfMemory)
            }
        }
    }

    pub fn set_graphics(&mut self, graphics: *mut Graphics) {
        self.stage = Stage::Busy(graphics);
    }
}

impl Drop for Metafile {
    fn drop(&mut self) {
        if let Stage::Busy(graphics) = self.stage {
            // SAFETY: the drawing warns when it is deleted.
            if let Some(graphics) = unsafe { graphics.as_mut() } {
                graphics.forget_image();
            }
        }
    }
}

impl Image {
    /// Without pixels: whoever asks for them gets nothing.
    pub fn of_metafile(metafile: Metafile) -> Self {
        /// `ImageFlagsScalable`, `HasAlpha`, `ReadOnly` and one that Windows also sets.
        const FLAGS: u32 = 0x5_0003;
        let kind = match metafile.header.kind {
            PLACED => Kind::Wmf,
            _ => Kind::Emf,
        };
        let mut image = Self::over(0, 0, 0, RGB_32, null_mut());
        let [across, down] = metafile.header.dots;
        image.density = (across, down);
        image.source = Some(Rc::new(Source::alone(kind)));
        image.flags = Some(FLAGS);
        image.metafile = Some(Box::new(metafile));
        image
    }

    /// How it looks with its own size.
    pub fn drawn(&self) -> Result<Self> {
        let bounds = self.bounds();
        let (width, height) = (bounds.width as i32, bounds.height as i32);
        let mut image = Self::new(width, height, ARGB)?;
        image.density = self.density;
        let mut graphics = Graphics::on(&mut image);
        let target = Rect {
            x: 0.0,
            y: 0.0,
            ..bounds
        };
        sample::draw(&mut graphics, self, sample::in_rect(target), bounds, None)?;
        drop(graphics);
        Ok(image)
    }
}

/// Where a piece of an image is once drawn: the metafiles may not start at zero.
pub fn moved(image: &Image, part: Rect) -> Rect {
    match &image.metafile {
        Some(metafile) => {
            let Rect { x, y, .. } = metafile.bounds();
            Rect {
                x: part.x - x,
                y: part.y - y,
                ..part
            }
        }
        None => part,
    }
}

/// With pixels: a metafile is drawn.
pub fn flat(image: Image) -> Result<Image> {
    match image.metafile {
        Some(_) => image.drawn(),
        None => Ok(image),
    }
}

/// The same with someone else's.
pub enum Flat<'a> {
    Same(&'a mut Image),
    Drawn(Box<Image>),
}

impl<'a> Flat<'a> {
    pub fn new(image: &'a mut Image) -> Result<Self> {
        match image.metafile {
            Some(_) => Ok(Self::Drawn(Box::new(image.drawn()?))),
            None => Ok(Self::Same(image)),
        }
    }
}

impl core::ops::Deref for Flat<'_> {
    type Target = Image;

    fn deref(&self) -> &Image {
        match self {
            Self::Same(image) => image,
            Self::Drawn(image) => image,
        }
    }
}

fn metafile_of(image: &mut Image) -> Result<&mut Metafile> {
    image
        .metafile
        .as_deref_mut()
        .ok_or(Failure::InvalidParameter)
}

fn open(data: Vec<u8>) -> Result<Image> {
    let metafile = Metafile::open(&data).ok_or(Failure::Generic)??;
    Ok(Image::of_metafile(metafile))
}

/// Only what is said of it.
fn header_of(data: &[u8]) -> Result<Header> {
    Ok(Metafile::open(data).ok_or(Failure::Generic)??.header)
}

/// The placed one is only worth it if its sum is right.
unsafe fn place_of(place: *const Place) -> Option<Place> {
    let place = (!place.is_null()).then(|| unsafe { place.read_unaligned() });
    place.filter(Place::is_right)
}

unsafe fn give_old(data: Vec<u8>, place: Option<Place>, target: *mut *mut Image) -> Result {
    if !is_old(&data) {
        return Err(Failure::InvalidParameter);
    }
    let data = match place {
        Some(place) => Data::Old(place, Rc::new(data)),
        None => Data::New(Rc::new(gdi::modern(&data, None)?)),
    };
    unsafe { give(target, Image::of_metafile(Metafile::new(data))) }
}

unsafe fn give_recording(recorder: Recorder, target: *mut *mut Image) -> Result {
    unsafe { give(target, Image::of_metafile(Metafile::recording(recorder))) }
}

/// A metafile with the steps of GDI becomes one of GDI+, which has them inside.
unsafe fn convert(
    graphics: *mut Graphics,
    image: *mut Image,
    is_whole: *mut i32,
    kind: i32,
    text: *const u16,
    goal: Goal,
    target: *mut *mut Image,
) -> Result {
    unsafe {
        at(graphics)?;
        let image = at(image)?;
        let own = metafile_of(image)?;
        own.check()?;
        if !(ONLY_GDI..=BOTH).contains(&kind) {
            return Err(Failure::InvalidParameter);
        }
        // Windows does not say here whether something has been left out.
        if !is_whole.is_null() {
            put(is_whole, 0)?;
        }
        if own.has_plus() || kind == ONLY_GDI {
            let copy = own.copy()?;
            goal.write(copy.bytes())?;
            return give(target, Image::of_metafile(copy));
        }
        /// `UnitPixel`.
        const PIXEL: i32 = 2;
        let frame = Some((own.bounds(), PIXEL));
        let logical = own.header.dots.map(round);
        let start = |screen| Recorder::with(screen, kind, frame, text, goal, logical);
        let recorder = gdi::with_screen(start)?;
        // GDI places what it plays by the real measurements of the screen, which are not always
        // those a program is told.
        let said = recorder.dots();
        let empty = gdi::with_screen(|screen| gdi::close(gdi::record(screen, None, &[])?))?;
        let real = Header::of_new(&empty).dots;
        let [across, down] = [real[0] / said[0], real[1] / said[1]];
        let mut new = Image::of_metafile(Metafile::recording(recorder));
        let mut graphics = Graphics::on_metafile(&mut new)?;
        let context = graphics.lend()?;
        let Rect {
            x,
            y,
            width,
            height,
        } = own.bounds();
        let bounds = Rect::new(x * across, y * down, width * across, height * down);
        gdi::play(context, own.bytes(), own.place().as_ref(), bounds.rounded())?;
        graphics.recover()?;
        drop(graphics);
        give(target, new)
    }
}

/// Where what is recorded goes, besides staying in memory.
pub enum Goal {
    Memory,
    File(Vec<u16>),
    Stream(stream::Held),
}

impl Goal {
    unsafe fn file(path: *const u16) -> Result<Self> {
        if path.is_null() {
            return Err(Failure::InvalidParameter);
        }
        let length = (0..)
            .take_while(|&at| unsafe { *path.add(at) } != 0)
            .count();
        let path = unsafe { core::slice::from_raw_parts(path, length + 1) };
        Ok(Self::File(path.to_vec()))
    }

    unsafe fn stream(stream: *mut Stream) -> Result<Self> {
        Ok(Self::Stream(unsafe { stream::Held::new(stream) }?))
    }

    pub fn write(&self, data: &[u8]) -> Result {
        // SAFETY: the path ends in a zero, and the stream is held.
        unsafe {
            match self {
                Self::Memory => Ok(()),
                Self::File(path) => stream::write_file(path.as_ptr(), data),
                Self::Stream(stream) => stream::write_stream(stream.0, data),
            }
        }
    }
}

impl Metafile {
    /// Another one with the same.
    pub fn copy(&self) -> Result<Self> {
        self.check()?;
        let mut copy = Self::new(self.data.clone());
        copy.header = self.header;
        Ok(copy)
    }
}

/// The frame a program asks for, if it asks for one.
unsafe fn frame<R: Copy + Into<Rect>>(rect: *const R, unit: i32) -> Option<(Rect, i32)> {
    unsafe { rect.as_ref() }.map(|&rect| (rect.into(), unit))
}

macro_rules! recording {
    ($($rect:ty: $record:ident $file:ident $stream:ident;)*) => { api! { $(
        fn $record(
            context: u64, kind: i32, rect: *const $rect, unit: i32, text: *const u16,
            target: *mut *mut Image,
        ) {
            let recorder = Recorder::new(context, kind, frame(rect, unit), text, Goal::Memory)?;
            give_recording(recorder, target)?;
        }

        fn $file(
            path: *const u16, context: u64, kind: i32, rect: *const $rect, unit: i32,
            text: *const u16, target: *mut *mut Image,
        ) {
            let goal = Goal::file(path)?;
            give_recording(Recorder::new(context, kind, frame(rect, unit), text, goal)?, target)?;
        }

        fn $stream(
            stream: *mut Stream, context: u64, kind: i32, rect: *const $rect, unit: i32,
            text: *const u16, target: *mut *mut Image,
        ) {
            let goal = Goal::stream(stream)?;
            give_recording(Recorder::new(context, kind, frame(rect, unit), text, goal)?, target)?;
        }
    )* } };
}

recording! {
    Rect: GdipRecordMetafile GdipRecordMetafileFileName GdipRecordMetafileStream;
    WholeRect: GdipRecordMetafileI GdipRecordMetafileFileNameI GdipRecordMetafileStreamI;
}

api! {
    fn GdipCreateMetafileFromEmf(handle: u64, is_given: i32, target: *mut *mut Image) {
        give(target, open(gdi::bytes_of(handle, true)?)?)?;
        if is_given != 0 {
            drop(Handle::new(handle, true));
        }
    }

    fn GdipCreateMetafileFromWmf(
        handle: u64, is_given: i32, place: *const Place, target: *mut *mut Image,
    ) {
        give_old(gdi::bytes_of(handle, false)?, place_of(place), target)?;
        if is_given != 0 {
            drop(Handle::new(handle, false));
        }
    }

    fn GdipCreateMetafileFromFile(path: *const u16, target: *mut *mut Image) {
        give(target, open(stream::read_file(path)?)?)?;
    }

    /// With the place given by the program, if the file does not have one.
    fn GdipCreateMetafileFromWmfFile(
        path: *const u16, place: *const Place, target: *mut *mut Image,
    ) {
        let data = stream::read_file(path)?;
        match is_old(&data) {
            true => give_old(data, place_of(place), target)?,
            false => give(target, open(data)?)?,
        }
    }

    fn GdipCreateMetafileFromStream(stream: *mut Stream, target: *mut *mut Image) {
        give(target, open(stream::read_stream(stream)?)?)?;
    }

    fn GdipGetMetafileHeaderFromEmf(handle: u64, target: *mut Header) {
        put(target, header_of(&gdi::bytes_of(handle, true)?)?)?;
    }

    fn GdipGetMetafileHeaderFromWmf(handle: u64, place: *const Place, target: *mut Header) {
        let place = place_of(place).ok_or(Failure::InvalidParameter)?;
        let data = gdi::bytes_of(handle, false)?;
        put(target, Header::of_old(&place, &data))?;
    }

    fn GdipGetMetafileHeaderFromFile(path: *const u16, target: *mut Header) {
        put(target, header_of(&stream::read_file(path)?)?)?;
    }

    fn GdipGetMetafileHeaderFromStream(stream: *mut Stream, target: *mut Header) {
        put(target, header_of(&stream::read_stream(stream)?)?)?;
    }

    fn GdipGetMetafileHeaderFromMetafile(image: *mut Image, target: *mut Header) {
        let metafile = metafile_of(at(image)?)?;
        if !metafile.is_recording() {
            metafile.check()?;
        }
        put(target, metafile.header)?;
    }

    fn GdipGetHemfFromMetafile(image: *mut Image, target: *mut u64) {
        at(target)?;
        put(target, metafile_of(at(image)?)?.detach()?)?;
    }

    fn GdipSetMetafileDownLevelRasterizationLimit(image: *mut Image, limit: u32) {
        const LEAST: u32 = 10;
        if (1..LEAST).contains(&limit) {
            return Err(Failure::InvalidParameter);
        }
        let metafile = metafile_of(at(image)?)?;
        if !metafile.is_recording() {
            return Err(Failure::WrongState);
        }
        metafile.limit = if limit == 0 { 96 } else { limit };
    }

    fn GdipGetMetafileDownLevelRasterizationLimit(image: *mut Image, target: *mut u32) {
        let metafile = metafile_of(at(image)?)?;
        if !metafile.is_recording() {
            return Err(Failure::WrongState);
        }
        put(target, metafile.limit)?;
    }

    fn GdipConvertToEmfPlus(
        graphics: *mut Graphics, image: *mut Image, is_whole: *mut i32, kind: i32,
        text: *const u16, target: *mut *mut Image,
    ) {
        convert(graphics, image, is_whole, kind, text, Goal::Memory, target)?;
    }

    fn GdipConvertToEmfPlusToFile(
        graphics: *mut Graphics, image: *mut Image, is_whole: *mut i32, path: *const u16,
        kind: i32, text: *const u16, target: *mut *mut Image,
    ) {
        convert(graphics, image, is_whole, kind, text, Goal::file(path)?, target)?;
    }

    fn GdipConvertToEmfPlusToStream(
        graphics: *mut Graphics, image: *mut Image, is_whole: *mut i32, stream: *mut Stream,
        kind: i32, text: *const u16, target: *mut *mut Image,
    ) {
        convert(graphics, image, is_whole, kind, text, Goal::stream(stream)?, target)?;
    }

    fn GdipPlayMetafileRecord(
        image: *const Image, kind: u32, flags: u32, size: u32, data: *const u8,
    ) {
        let image = image.as_ref().ok_or(Failure::InvalidParameter)?;
        let metafile = image.metafile.as_ref().ok_or(Failure::InvalidParameter)?;
        let player = at(metafile.player)?;
        let data = match (size, data.is_null()) {
            (0, _) => &[],
            (_, true) => return Err(Failure::InvalidParameter),
            _ => core::slice::from_raw_parts(data, size as usize),
        };
        player.play(kind, flags as u16, data)?;
    }
}

/// `EmfToWmfBitsFlags`.
const WITH_NEW: i32 = 1;
const WITH_PLACE: i32 = 2;

/// An old one that draws the same as a new one. It says how much it takes up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GdipEmfToWmfBits(
    handle: u64,
    size: u32,
    target: *mut u8,
    mode: i32,
    flags: i32,
) -> u32 {
    let Ok(old) = old_of(handle, mode, flags) else {
        return 0;
    };
    if !target.is_null() {
        if (size as usize) < old.len() {
            return 0;
        }
        // SAFETY: it fits.
        unsafe { target.copy_from_nonoverlapping(old.as_ptr(), old.len()) };
    }
    old.len() as u32
}

fn old_of(handle: u64, mode: i32, flags: i32) -> Result<Vec<u8>> {
    /// `META_ESCAPE`.
    const ESCAPE: u32 = OLD | 0x0626;
    const START: usize = 18;
    let new = gdi::bytes_of(handle, true)?;
    let old = gdi::old_fashioned(handle, mode)?;
    if !is_old(&old) {
        return Err(Failure::Generic);
    }
    let mut result = old[..START].to_vec();
    if flags & WITH_NEW != 0 {
        carry(&new, &mut result);
    }
    for (kind, range) in old_records(&old) {
        let start = range.start - 6;
        let is_carried = kind == ESCAPE && old.get(start + 10..start + 14) == Some(CARRIED);
        if !is_carried {
            result.extend(&old[start..range.end]);
        }
    }
    result.extend([3, 0, 0, 0, 0, 0]);
    // The size, and the longest of the steps.
    let longest = old_records(&result).map(|(_, range)| (range.len() + 6) / 2);
    let longest = longest.max().unwrap_or(3) as u32;
    let size = (result.len() / 2) as u32;
    result[6..10].copy_from_slice(&size.to_le_bytes());
    result[12..16].copy_from_slice(&longest.to_le_bytes());
    if flags & WITH_NEW != 0 {
        /// Where the sum of the first piece is.
        const SUM: usize = START + 22;
        // With it, all the numbers add up to zero.
        let words = result.as_chunks::<2>().0.iter();
        let sum = words.fold(0u16, |sum, &word| {
            sum.wrapping_add(u16::from_le_bytes(word))
        });
        result[SUM..SUM + 2].copy_from_slice(&sum.wrapping_neg().to_le_bytes());
    }
    if flags & WITH_PLACE != 0 {
        /// Dots per inch, those of the window of the steps.
        const DOTS: u16 = 96;
        let side = |from: usize, to: usize| {
            let size = (word(&new, to) - word(&new, from)) as f32 * DOTS as f32 / INCH;
            round(size).clamp(1, i16::MAX as i32) as i16
        };
        let place = Place::new([0, 0, side(24, 32), side(28, 36)], DOTS);
        result.splice(..0, place.bytes());
    }
    Ok(result)
}

/// `META_ESCAPE_ENHANCED_METAFILE`: what the steps that carry a new one say.
const CARRIED: &[u8] = b"WMFC";

/// Puts a new one inside an old one, in pieces, for those who prefer it.
fn carry(new: &[u8], target: &mut Vec<u8>) {
    const PIECE: usize = 0x2000;
    const HEAD: usize = 34;
    let mut rest = new.len();
    for piece in new.chunks(PIECE) {
        rest -= piece.len();
        let size = HEAD + piece.len();
        target.extend((((size + 10) / 2) as u32).to_le_bytes());
        target.extend([0x26, 0x06, 0x0F, 0x00]);
        target.extend((size as u16).to_le_bytes());
        target.extend(CARRIED);
        target.extend(1u32.to_le_bytes());
        target.extend(0x1_0000u32.to_le_bytes());
        target.extend([0, 0]);
        for number in [0, new.len().div_ceil(PIECE), piece.len(), rest, new.len()] {
            target.extend((number as u32).to_le_bytes());
        }
        target.extend(piece);
    }
}
