//! Saving images: what can be chosen for each format, and files with several images.

use crate::bitmap::Image;
use crate::codec::{Kind, write_bmp, write_png, writer};
use crate::stream::{self, Stream};
use crate::{Failure, Result, api, at, gif, jpeg, pages, put};
use alloc::vec::Vec;

type Guid = [u32; 4];

const COMPRESSION: Guid = [0xE09D_739D, 0x44EE_CCD4, 0xBF3F_BA8E, 0x58FC_E48B];
const DEPTH: Guid = [0x6608_7055, 0x4C7C_AD66, 0xA238_189A, 0x3783_0B31];
const QUALITY: Guid = [0x1D5B_E4B5, 0x452D_FA4A, 0xB35D_DD9C, 0xEBE7_0551];
const TRANSFORMATION: Guid = [0x8D0E_B2D1, 0x4EA8_A58E, 0x8010_14AA, 0xF9B6_B774];
const SAVE_FLAG: Guid = [0x2922_66FC, 0x47BF_AC40, 0x5BA8_FC8C, 0xDE55_A689];
const LUMINANCE: Guid = [0xEDB3_3BCE, 0x4A77_0266, 0x2127_04B9, 0x17E7_9960];
const CHROMINANCE: Guid = [0xF2E4_55DC, 0x4316_09B3, 0x6A67_6082, 0x1C48_32DA];
const ITEMS: Guid = [0x6387_5E13, 0x45AB_1F1D, 0x9BA2_9591, 0x50A6_6660];
const AS_CMYK: Guid = [0xA219_BBC9, 0x4005_0A9D, 0x423A_EEA3, 0x6CB0_8B1B];

/// `EncoderParameterValueType`.
const SHORT: u32 = 3;
const LONG: u32 = 4;
const LONG_RANGE: u32 = 6;
const POINTER: u32 = 9;

/// `EncoderParameter`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parameter {
    name: Guid,
    count: u32,
    kind: u32,
    value: *const u8,
}

/// `EncoderParameters`: how many there are, and then all of them.
#[repr(C)]
pub struct Parameters {
    count: u32,
    list: [Parameter; 0],
}

/// `EncoderValue`.
const TURN_90: u32 = 13;
const TURN_180: u32 = 14;
const TURN_270: u32 = 15;
const FLIP_ACROSS: u32 = 16;
const FLIP_DOWN: u32 = 17;
const MULTI_FRAME: u32 = 18;
const LAST_FRAME: u32 = 19;
const FLUSH: u32 = 20;
const IN_TIME: u32 = 21;
const IN_PAGE: u32 = 23;

/// What the program chooses.
#[derive(Default)]
struct Choices {
    compression: Option<u32>,
    depth: Option<u32>,
    quality: Option<u32>,
    turn: Option<u32>,
    flag: Option<u32>,
    tables: [Option<[u16; 64]>; 2],
}

impl Choices {
    /// Those it does not know are ignored.
    unsafe fn read(parameters: *const Parameters) -> Self {
        let mut choices = Self::default();
        let Some(given) = (unsafe { parameters.as_ref() }) else {
            return choices;
        };
        let first = (&raw const given.list).cast::<Parameter>();
        for index in 0..given.count as usize {
            // SAFETY: the program guarantees that there are that many, with their values.
            let (parameter, number, table) = unsafe {
                let parameter = first.add(index).read();
                let has_value = !parameter.value.is_null() && parameter.count > 0;
                let number = match parameter.kind {
                    LONG if has_value => Some(parameter.value.cast::<u32>().read_unaligned()),
                    SHORT if has_value => {
                        Some(parameter.value.cast::<u16>().read_unaligned() as u32)
                    }
                    _ => None,
                };
                let is_table = has_value && parameter.kind == SHORT && parameter.count == 64;
                let table = is_table.then(|| parameter.value.cast::<[u16; 64]>().read_unaligned());
                (parameter, number, table)
            };
            match parameter.name {
                COMPRESSION => choices.compression = number,
                DEPTH => choices.depth = number,
                QUALITY => choices.quality = number,
                TRANSFORMATION => choices.turn = number,
                SAVE_FLAG => choices.flag = number,
                LUMINANCE => choices.tables[0] = table,
                CHROMINANCE => choices.tables[1] = table,
                _ => {}
            }
        }
        choices
    }

    fn compression(&self) -> Result<u32> {
        match self.compression.unwrap_or(pages::LZW) {
            known @ pages::LZW..=pages::NONE => Ok(known),
            _ => Err(Failure::InvalidParameter),
        }
    }
}

fn write_jpeg(image: &Image, choices: &Choices) -> Result<Vec<u8>> {
    /// The one that is used if none is said.
    const USUAL: u32 = 75;
    let mut turned = None;
    if let Some(turn) = choices.turn {
        // It is for those that already were JPEG.
        if !image.is_from(Kind::Jpeg) {
            return Err(Failure::InvalidParameter);
        }
        /// `RotateFlipType`.
        const ACROSS: i32 = 4;
        let kind = match turn {
            TURN_90 => 1,
            TURN_180 => 2,
            TURN_270 => 3,
            FLIP_ACROSS => ACROSS,
            FLIP_DOWN => ACROSS + 2,
            _ => return Err(Failure::InvalidParameter),
        };
        let mut copy = image.copy(image.whole(), image.format)?;
        copy.turn(kind)?;
        turned = Some(copy);
    }
    let image = turned.as_ref().unwrap_or(image);
    if image.width > u16::MAX as i32 || image.height > u16::MAX as i32 {
        return Err(Failure::InvalidParameter);
    }
    let choices = jpeg::Choices {
        quality: choices.quality.unwrap_or(USUAL).min(100),
        tables: choices.tables,
    };
    let added = pages::write_added(&image.properties);
    Ok(jpeg::write(image, &choices, added.as_deref()))
}

/// Where a file goes.
enum Target {
    /// Its path, with the zero at the end.
    File(Vec<u16>),
    Stream(stream::Held),
}

impl Target {
    unsafe fn write(&self, data: &[u8]) -> Result {
        unsafe {
            match self {
                Self::File(path) => stream::write_file(path.as_ptr(), data),
                Self::Stream(stream) => stream::write_stream(stream.0, data),
            }
        }
    }
}

enum Pages {
    Tiff(pages::Writer),
    Gif(gif::Writer),
}

/// A file with several images that is not finished.
pub struct Saving {
    target: Target,
    pages: Pages,
    /// Everything that was added is already written.
    is_done: bool,
}

impl Saving {
    fn add(&mut self, image: &Image, choices: &Choices) -> Result {
        self.is_done = false;
        match &mut self.pages {
            Pages::Tiff(writer) => writer.add(image, choices.compression()?, choices.depth),
            Pages::Gif(writer) => writer.add(image),
        }
    }

    fn finish(&mut self) -> Result {
        self.is_done = true;
        // SAFETY: the stream is held, and the path is ours.
        unsafe {
            match &self.pages {
                Pages::Tiff(writer) => self.target.write(writer.file()),
                Pages::Gif(writer) => self.target.write(&writer.file()),
            }
        }
    }
}

/// A program may not say that it has finished.
impl Drop for Saving {
    fn drop(&mut self) {
        if !self.is_done {
            let _ = self.finish();
        }
    }
}

/// Saves the image where it is told, and leaves it ready for more to be added if it is asked for.
unsafe fn save(
    image: *mut Image,
    target: Target,
    class: *const [u8; 16],
    parameters: *const Parameters,
) -> Result {
    let image = unsafe { at(image) }?;
    let mut drawn;
    let image = match image.metafile {
        Some(_) => {
            drawn = image.drawn()?;
            &mut drawn
        }
        None => image,
    };
    let kind = writer(unsafe { class.as_ref() }.ok_or(Failure::InvalidParameter)?)?;
    let choices = unsafe { Choices::read(parameters) };
    // If another one was half done, it stays as it is.
    if let Some(mut old) = image.saving.take() {
        old.finish()?;
    }
    let pages = match kind {
        Kind::Tiff => Pages::Tiff(pages::Writer::new()),
        Kind::Gif => Pages::Gif(gif::Writer::new(&image.properties)),
        _ => {
            let data = match kind {
                Kind::Png => write_png(image),
                Kind::Jpeg => write_jpeg(image, &choices)?,
                _ => write_bmp(image),
            };
            return unsafe { target.write(&data) };
        }
    };
    let mut saving = Saving {
        target,
        pages,
        is_done: false,
    };
    saving.add(image, &choices)?;
    if choices.flag != Some(MULTI_FRAME) {
        return saving.finish();
    }
    // This way it is known now if it cannot be written there.
    if let Target::File(_) = saving.target {
        saving.finish()?;
    }
    image.saving = Some(saving);
    Ok(())
}

/// Adds an image to the file that is being saved, or finishes it.
unsafe fn add(image: *mut Image, new: Option<*mut Image>, parameters: *const Parameters) -> Result {
    if parameters.is_null() {
        return Err(Failure::InvalidParameter);
    }
    let choices = unsafe { Choices::read(parameters) };
    let image = unsafe { at(image) }?;
    let mut saving = image.saving.take().ok_or(Failure::Win32)?;
    if choices.flag == Some(FLUSH) {
        return saving.finish();
    }
    let needed = match saving.pages {
        Pages::Tiff(_) => IN_PAGE,
        Pages::Gif(_) => IN_TIME,
    };
    let is_last = choices.flag == Some(LAST_FRAME);
    let answer = if choices.flag != Some(needed) && !is_last {
        Err(Failure::Generic)
    } else {
        match new {
            Some(new) => unsafe { at(new) }.and_then(|new| saving.add(new, &choices)),
            None => saving.add(image, &choices),
        }
    };
    if is_last && answer.is_ok() {
        return saving.finish();
    }
    image.saving = Some(saving);
    answer
}

/// The bytes of some numbers.
fn numbers(values: &[u32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// What can be chosen for a format: what, how it is given and between which values.
fn admitted(class: *const [u8; 16]) -> Result<Vec<(Guid, u32, Vec<u8>)>> {
    let class = unsafe { class.as_ref() }.ok_or(Failure::InvalidParameter)?;
    let items = (ITEMS, POINTER, Vec::new());
    let more = (SAVE_FLAG, LONG, numbers(&[MULTI_FRAME]));
    let turns = [TURN_90, TURN_180, TURN_270, FLIP_ACROSS, FLIP_DOWN];
    Ok(match writer(class)? {
        Kind::Jpeg => alloc::vec![
            (TRANSFORMATION, LONG, numbers(&turns)),
            (QUALITY, LONG_RANGE, numbers(&[0, 100])),
            (LUMINANCE, SHORT, Vec::new()),
            (CHROMINANCE, SHORT, Vec::new()),
            items,
        ],
        Kind::Gif => alloc::vec![items, more],
        Kind::Tiff => {
            use pages::{GROUP_3, GROUP_4, LZW, NONE, PACK_BITS};
            alloc::vec![
                (
                    COMPRESSION,
                    LONG,
                    numbers(&[LZW, GROUP_3, PACK_BITS, GROUP_4, NONE])
                ),
                (DEPTH, LONG, numbers(&[1, 4, 8, 24, 32])),
                more,
                (AS_CMYK, LONG, numbers(&[1])),
            ]
        }
        Kind::Png => alloc::vec![items],
        _ => return Err(Failure::NotImplemented),
    })
}

/// Bytes of the header of `Parameters`, and what the whole takes up.
const HEADER: usize = 8;

fn size_of_list(list: &[(Guid, u32, Vec<u8>)]) -> u32 {
    let sizes = list
        .iter()
        .map(|(.., value)| size_of::<Parameter>() + value.len());
    (HEADER + sizes.sum::<usize>()).next_multiple_of(8) as u32
}

api! {
    fn GdipSaveImageToFile(
        image: *mut Image, path: *const u16, class: *const [u8; 16], parameters: *const Parameters,
    ) {
        if path.is_null() {
            return Err(Failure::InvalidParameter);
        }
        let length = (0..).take_while(|&at| *path.add(at) != 0).count();
        let path = core::slice::from_raw_parts(path, length + 1).to_vec();
        save(image, Target::File(path), class, parameters)?;
    }

    fn GdipSaveImageToStream(
        image: *mut Image, stream: *mut Stream, class: *const [u8; 16],
        parameters: *const Parameters,
    ) {
        save(image, Target::Stream(stream::Held::new(stream)?), class, parameters)?;
    }

    fn GdipSaveAdd(image: *mut Image, parameters: *const Parameters) {
        add(image, None, parameters)?;
    }

    fn GdipSaveAddImage(image: *mut Image, new: *mut Image, parameters: *const Parameters) {
        add(image, Some(new), parameters)?;
    }

    fn GdipGetEncoderParameterListSize(
        image: *mut Image, class: *const [u8; 16], target: *mut u32,
    ) {
        at(image)?;
        put(target, 0)?;
        put(target, size_of_list(&admitted(class)?))?;
    }

    fn GdipGetEncoderParameterList(
        image: *mut Image, class: *const [u8; 16], size: u32, target: *mut u8,
    ) {
        at(image)?;
        let list = admitted(class)?;
        if target.is_null() || size != size_of_list(&list) {
            return Err(Failure::InvalidParameter);
        }
        target.cast::<u64>().write_unaligned(list.len() as u64);
        let mut next = target.add(HEADER).cast::<Parameter>();
        // The values go after all of them.
        let mut value = next.add(list.len()).cast::<u8>();
        for (name, kind, bytes) in &list {
            let each = match *kind {
                LONG => 4,
                LONG_RANGE => 8,
                _ => 1,
            };
            let count = (bytes.len() / each) as u32;
            next.write_unaligned(Parameter { name: *name, count, kind: *kind, value });
            value.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            value = value.add(bytes.len());
            next = next.add(1);
        }
    }

    /// Only what there is to know: the number of this version.
    fn GdipTestControl(control: i32, value: *mut i32) {
        const NUMBER: i32 = 2;
        match control {
            0 | 1 => {}
            NUMBER => put(value, 10_011)?,
            _ => return Err(Failure::InvalidParameter),
        }
    }

    /// No format gives them, as in Windows.
    fn GdipFindFirstImageItem(image: *mut Image, _item: *mut u8) {
        at(image)?;
        Err(Failure::InvalidParameter)?;
    }

    fn GdipFindNextImageItem(image: *mut Image, _item: *mut u8) {
        at(image)?;
        Err(Failure::InvalidParameter)?;
    }

    fn GdipGetImageItemData(image: *mut Image, _item: *mut u8) {
        at(image)?;
        Err(Failure::InvalidParameter)?;
    }

    /// Windows has not had it for a long time either.
    fn GdipCreateStreamOnFile(_path: *const u16, _access: u32, _target: *mut *mut Stream) {
        Err(Failure::NotImplemented)?;
    }
}
