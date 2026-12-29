//! Media types: how each track is compressed or how its samples are laid out.

use crate::attributes::{self, Store, Value, join};
use crate::common::*;
use crate::has_attributes;
use crate::pixels::{Colors, Format};
use crate::shared::{Codec, Track};
use std::cell::UnsafeCell;
use std::sync::OnceLock;
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE};
use windows::core::IUnknownImpl;

#[implement(IMFMediaType, IMFVideoMediaType, IMFAudioMediaType)]
pub struct MediaType {
    store: Store,
    /// What `GetVideoFormat` and `GetAudioFormat` give, which lasts as long as the object.
    video: UnsafeCell<MFVIDEOFORMAT>,
    audio: UnsafeCell<Vec<u8>>,
}

has_attributes! { MediaType_Impl }

impl IMFMediaType_Impl for MediaType_Impl {
    fn GetMajorType(&self) -> Result<GUID> {
        self.store.guid(&MF_MT_MAJOR_TYPE)
    }
    fn IsCompressedFormat(&self) -> Result<BOOL> {
        Ok((self.store.u32(&MF_MT_ALL_SAMPLES_INDEPENDENT).unwrap_or(0) == 0).into())
    }
    fn IsEqual(&self, other: Ref<IMFMediaType>) -> Result<u32> {
        let own: IMFMediaType = self.to_object().to_interface();
        same(&own, other.ok()?)
    }
    fn GetRepresentation(&self, id: &GUID, target: *mut *mut c_void) -> Result<()> {
        const FORMATS: [GUID; 3] = [
            AM_MEDIA_TYPE_REPRESENTATION,
            FORMAT_MFVideoFormat,
            FORMAT_VideoInfo,
        ];
        if !FORMATS.contains(id) && *id != FORMAT_VideoInfo2 {
            return fail(MF_E_UNSUPPORTED_REPRESENTATION);
        }
        let format = match *id {
            AM_MEDIA_TYPE_REPRESENTATION => GUID::zeroed(),
            _ => *id,
        };
        let own: IMFMediaType = self.to_object().to_interface();
        let kind = dshow_type(&own, format)?;
        // SAFETY: the caller guarantees the pointer.
        unsafe { put(target, allocate(&[kind])? as *mut c_void) };
        Ok(())
    }
    fn FreeRepresentation(&self, _id: &GUID, data: *const c_void) -> Result<()> {
        // SAFETY: it comes from the previous one.
        unsafe {
            if let Some(kind) = (data as *const AmMediaType).as_ref() {
                free(kind.data.cast());
                free(data);
            }
        }
        Ok(())
    }
}

impl IMFVideoMediaType_Impl for MediaType_Impl {
    fn GetVideoFormat(&self) -> *mut MFVIDEOFORMAT {
        let own: IMFMediaType = self.to_object().to_interface();
        // SAFETY: those who ask for it do not do it from two threads.
        unsafe { *self.video.get() = video_format(&own) };
        self.video.get()
    }
    fn GetVideoRepresentation(
        &self,
        id: &GUID,
        target: *mut *mut c_void,
        _stride: i32,
    ) -> Result<()> {
        self.GetRepresentation(id, target)
    }
}

impl IMFAudioMediaType_Impl for MediaType_Impl {
    fn GetAudioFormat(&self) -> *mut WAVEFORMATEX {
        let own: IMFMediaType = self.to_object().to_interface();
        // SAFETY: the same.
        unsafe {
            *self.audio.get() = wave_format(&own, false).unwrap_or_default();
            match (*self.audio.get()).is_empty() {
                true => std::ptr::null_mut(),
                false => (*self.audio.get()).as_mut_ptr().cast(),
            }
        }
    }
}

const ALL_SAME: u32 = 15;

/// In what they are the same: the major type, the format, its data and the program's data.
fn same(a: &IMFMediaType, b: &IMFMediaType) -> Result<u32> {
    const NOT_FORMAT: [GUID; 2] = [MF_MT_USER_DATA, MF_MT_MAJOR_TYPE];
    let id = |kind: &IMFMediaType, key| attributes::id(kind, key);
    if id(a, &MF_MT_MAJOR_TYPE).is_none() || id(b, &MF_MT_MAJOR_TYPE).is_none() {
        return fail(E_INVALIDARG);
    }
    let mut flags = 0;
    if id(a, &MF_MT_MAJOR_TYPE) == id(b, &MF_MT_MAJOR_TYPE) {
        flags |= 1;
    }
    if id(a, &MF_MT_SUBTYPE) == id(b, &MF_MT_SUBTYPE) {
        flags |= 2;
    }
    let list = |kind: &IMFMediaType| -> Result<Vec<_>> {
        let mut items = attributes::all(&kind.cast()?)?;
        items.retain(|item| !NOT_FORMAT.contains(&item.0));
        Ok(items)
    };
    let (own, theirs) = (list(a)?, list(b)?);
    let agrees = |a: &[(GUID, Value)], b: &[(GUID, Value)]| {
        a.iter().all(|(key, value)| {
            let same = b.iter().find(|item| item.0 == *key);
            same.is_none_or(|item| item.1 == *value)
        })
    };
    if agrees(&own, &theirs) {
        flags |= 4;
    }
    if attributes::blob(a, &MF_MT_USER_DATA) == attributes::blob(b, &MF_MT_USER_DATA) {
        flags |= 8;
    }
    Ok(flags)
}

pub fn new() -> IMFMediaType {
    from_store(Store::default())
}

fn from_store(store: Store) -> IMFMediaType {
    let own: IMFMediaType = MediaType {
        store,
        video: UnsafeCell::new(MFVIDEOFORMAT::default()),
        audio: UnsafeCell::default(),
    }
    .into();
    // `IsEqual` says two things at once, what is the same and that not all of it is, and in the
    // trait only one of them fits: its table is the same one with that function changed.
    static TABLE: OnceLock<IMFMediaType_Vtbl> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        // SAFETY: a table is only a list of functions.
        let mut table = unsafe { std::ptr::read(own.vtable()) };
        table.IsEqual = is_equal;
        table
    });
    // SAFETY: an interface points to where its table is said.
    unsafe { *(own.as_raw() as *mut *const IMFMediaType_Vtbl) = table };
    own
}

unsafe extern "system" fn is_equal(
    this: *mut c_void,
    other: *mut c_void,
    target: *mut u32,
) -> HRESULT {
    // SAFETY: the caller guarantees the objects and the pointer.
    unsafe {
        let own = IMFMediaType::from_raw_borrowed(&this);
        let (Some(own), Some(other)) = (own, IMFMediaType::from_raw_borrowed(&other)) else {
            return E_INVALIDARG;
        };
        match same(own, other) {
            Ok(flags) => {
                put(target, flags);
                if flags == ALL_SAME {
                    HRESULT(0)
                } else {
                    S_FALSE
                }
            }
            Err(error) => error.code(),
        }
    }
}

pub fn from_list(list: &[(GUID, Value)]) -> IMFMediaType {
    let store = Store::default();
    list.iter()
        .for_each(|(key, value)| store.set(*key, value.clone()));
    from_store(store)
}

pub fn copy(from: &IMFMediaType) -> Result<IMFMediaType> {
    Ok(from_list(&attributes::all(&from.cast()?)?))
}

/// The one asked for, with what it does not say taken from another.
pub fn complete(wanted: &IMFMediaType, usual: &IMFMediaType) -> Result<IMFMediaType> {
    let mut list = attributes::all(&wanted.cast()?)?;
    for item in attributes::all(&usual.cast()?)? {
        if !list.iter().any(|own| own.0 == item.0) {
            list.push(item);
        }
    }
    Ok(from_list(&list))
}

/// Does it have everything that the other one asks for?
pub fn fits(kind: &IMFMediaType, wanted: &IMFMediaType) -> bool {
    const THAT_MATTER: [GUID; 7] = [
        MF_MT_MAJOR_TYPE,
        MF_MT_SUBTYPE,
        MF_MT_FRAME_SIZE,
        MF_MT_AUDIO_SAMPLES_PER_SECOND,
        MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_BITS_PER_SAMPLE,
        MF_MT_DEFAULT_STRIDE,
    ];
    let list = |kind: &IMFMediaType| attributes::all(&kind.cast()?);
    let (Ok(own), Ok(wanted)) = (list(kind), list(wanted)) else {
        return false;
    };
    wanted
        .iter()
        .filter(|item| THAT_MATTER.contains(&item.0))
        .all(|(key, value)| {
            let same = own.iter().find(|item| item.0 == *key);
            same.is_some_and(|item| item.1 == *value)
        })
}

/// The ones that have a name in Media Foundation, with their number in the standards.
const MATRICES: [(MFVideoTransferMatrix, u32); 4] = [
    (MFVideoTransferMatrix_BT709, 1),
    (MFVideoTransferMatrix_BT601, 6),
    (MFVideoTransferMatrix_SMPTE240M, 7),
    (MFVideoTransferMatrix_BT2020_10, 9),
];

pub fn colors_of(kind: &IMFMediaType) -> Colors {
    let matrix = attributes::number(kind, &MF_MT_YUV_MATRIX);
    let matrix = MATRICES.iter().find(|own| Some(own.0.0 as u32) == matrix);
    let range = attributes::number(kind, &MF_MT_VIDEO_NOMINAL_RANGE);
    Colors {
        matrix: matrix.map_or(0, |own| own.1),
        is_full: range == Some(MFNominalRange_0_255.0 as u32),
    }
}

/// What is known of the colors, for a type.
fn say_colors(colors: Colors) -> Vec<(GUID, Value)> {
    // Some have several numbers for the same.
    let own = match colors.matrix {
        5 => 6,
        10 => 9,
        own => own,
    };
    let matrix = MATRICES.iter().find(|known| known.1 == own);
    let matrix = matrix.map(|known| (MF_MT_YUV_MATRIX, Value::U32(known.0.0 as u32)));
    let is_known = colors.is_full || matrix.is_some();
    let range = if colors.is_full {
        MFNominalRange_0_255
    } else {
        MFNominalRange_16_235
    };
    let range = is_known.then_some((MF_MT_VIDEO_NOMINAL_RANGE, Value::U32(range.0 as u32)));
    matrix.into_iter().chain(range).collect()
}

/// A type of images without compression.
#[derive(Clone, Copy, PartialEq)]
pub struct Image {
    pub format: Format,
    pub width: usize,
    pub height: usize,
    pub rate: [u32; 2],
    /// Less than zero if the lines go from the bottom up.
    pub stride: Option<i32>,
    pub rotation: u32,
    pub colors: Colors,
}

impl Image {
    pub fn read(kind: &IMFMediaType) -> Result<Self> {
        let format = attributes::id(kind, &MF_MT_SUBTYPE).and_then(|id| Format::from_guid(&id));
        let size = attributes::pair(kind, &MF_MT_FRAME_SIZE);
        let (Some(format), Some([width, height])) = (format, size) else {
            return fail(MF_E_INVALIDMEDIATYPE);
        };
        Ok(Self {
            format,
            width: width as usize,
            height: height as usize,
            rate: attributes::pair(kind, &MF_MT_FRAME_RATE).unwrap_or([0; 2]),
            stride: attributes::number(kind, &MF_MT_DEFAULT_STRIDE).map(|stride| stride as i32),
            rotation: attributes::number(kind, &MF_MT_VIDEO_ROTATION).unwrap_or(0),
            colors: colors_of(kind),
        })
    }

    pub fn size(&self) -> usize {
        let stride = self
            .stride
            .map_or(0, |stride| stride.unsigned_abs() as usize);
        stride.max(self.format.stride(self.width)) * self.format.lines(self.height)
    }

    pub fn to_type(self) -> IMFMediaType {
        let stride = self.stride.unwrap_or(self.format.stride(self.width) as i32);
        let mut list = vec![
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
            (MF_MT_SUBTYPE, Value::Guid(self.format.guid())),
            (
                MF_MT_FRAME_SIZE,
                join([self.width as u32, self.height as u32]),
            ),
            (MF_MT_PIXEL_ASPECT_RATIO, join([1, 1])),
            (
                MF_MT_INTERLACE_MODE,
                Value::U32(MFVideoInterlace_Progressive.0 as u32),
            ),
            (MF_MT_DEFAULT_STRIDE, Value::U32(stride as u32)),
            (MF_MT_SAMPLE_SIZE, Value::U32(self.size() as u32)),
            (MF_MT_FIXED_SIZE_SAMPLES, Value::U32(1)),
            (MF_MT_ALL_SAMPLES_INDEPENDENT, Value::U32(1)),
        ];
        if self.rate[0] != 0 {
            list.push((MF_MT_FRAME_RATE, join(self.rate)));
        }
        if self.rotation != 0 {
            list.push((MF_MT_VIDEO_ROTATION, Value::U32(self.rotation)));
        }
        if !self.format.is_rgb() {
            list.extend(say_colors(self.colors));
        }
        from_list(&list)
    }

    /// How long each image lasts, if it is known.
    pub fn duration(&self) -> i64 {
        match self.rate {
            [0, _] | [_, 0] => 0,
            [top, bottom] => SECOND * bottom as i64 / top as i64,
        }
    }
}

/// A type of sound without compression.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sound {
    pub is_float: bool,
    pub bits: u32,
    pub channels: u32,
    pub rate: u32,
    /// Which speaker each channel is for, or zero.
    pub mask: u32,
}

/// The usual speakers for each number of channels.
pub fn usual_mask(channels: u32) -> u32 {
    match channels {
        1 => 4,
        2 => 3,
        3 => 7,
        4 => 0x33,
        5 => 0x607,
        6 => 0x60F,
        7 => 0x70F,
        8 => 0x63F,
        _ => 0,
    }
}

impl Sound {
    pub fn read(kind: &IMFMediaType) -> Result<Self> {
        let is_float = match attributes::id(kind, &MF_MT_SUBTYPE) {
            Some(id) if id == MFAudioFormat_PCM => false,
            Some(id) if id == MFAudioFormat_Float => true,
            _ => return fail(MF_E_INVALIDMEDIATYPE),
        };
        let number = |key| attributes::number(kind, key);
        let channels = number(&MF_MT_AUDIO_NUM_CHANNELS);
        let rate = number(&MF_MT_AUDIO_SAMPLES_PER_SECOND);
        let bits = number(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(if is_float { 32 } else { 16 });
        let is_good = match is_float {
            true => matches!(bits, 32 | 64),
            false => matches!(bits, 8 | 16 | 24 | 32),
        };
        match (channels, rate) {
            (Some(channels @ 1..=64), Some(rate @ 1..)) if is_good => Ok(Self {
                is_float,
                bits,
                channels,
                rate,
                mask: number(&MF_MT_AUDIO_CHANNEL_MASK).unwrap_or(0),
            }),
            _ => fail(MF_E_INVALIDMEDIATYPE),
        }
    }

    /// Bytes of a sample of all the channels.
    pub fn block(&self) -> usize {
        (self.channels * self.bits / 8) as usize
    }

    pub fn to_type(self) -> IMFMediaType {
        let format = if self.is_float {
            MFAudioFormat_Float
        } else {
            MFAudioFormat_PCM
        };
        let block = self.block() as u32;
        let mut list = vec![
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Audio)),
            (MF_MT_SUBTYPE, Value::Guid(format)),
            (MF_MT_AUDIO_NUM_CHANNELS, Value::U32(self.channels)),
            (MF_MT_AUDIO_SAMPLES_PER_SECOND, Value::U32(self.rate)),
            (MF_MT_AUDIO_BITS_PER_SAMPLE, Value::U32(self.bits)),
            (MF_MT_AUDIO_BLOCK_ALIGNMENT, Value::U32(block)),
            (
                MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                Value::U32(self.rate * block),
            ),
            (MF_MT_ALL_SAMPLES_INDEPENDENT, Value::U32(1)),
        ];
        let mask = if self.mask != 0 {
            self.mask
        } else {
            usual_mask(self.channels)
        };
        if self.channels > 2 {
            list.push((MF_MT_AUDIO_CHANNEL_MASK, Value::U32(mask)));
        }
        from_list(&list)
    }
}

// --- Between the types and the tracks of `mfcodecs` ---

/// The bytes in front of the configuration of an AAC: `HEAACWAVEINFO` without its `WAVEFORMATEX`.
const AAC_HEADER: usize = 12;

const CODECS: [(Codec, GUID); 20] = [
    (Codec::H264, MFVideoFormat_H264),
    (Codec::H264, MFVideoFormat_H264_ES),
    (Codec::Hevc, MFVideoFormat_HEVC),
    (Codec::Hevc, MFVideoFormat_HEVC_ES),
    (Codec::Hevc, MFVideoFormat_H265),
    (Codec::Vp8, MFVideoFormat_VP80),
    (Codec::Vp9, MFVideoFormat_VP90),
    (Codec::Av1, MFVideoFormat_AV1),
    (Codec::Jpeg, MFVideoFormat_MJPG),
    (Codec::Aac, MFAudioFormat_AAC),
    (Codec::Aac, format_guid(0xFF)),
    (Codec::Mp3, MFAudioFormat_MP3),
    (Codec::Mpeg, MFAudioFormat_MPEG),
    (Codec::Flac, MFAudioFormat_FLAC),
    (Codec::Alac, MFAudioFormat_ALAC),
    (Codec::Vorbis, MFAudioFormat_Vorbis),
    (Codec::Opus, MFAudioFormat_Opus),
    (Codec::ALaw, format_guid(6)),
    (Codec::MuLaw, format_guid(7)),
    (Codec::MsAdpcm, format_guid(2)),
];

const IMA_ADPCM: GUID = format_guid(0x11);

pub fn codec_of(format: &GUID) -> Codec {
    if *format == IMA_ADPCM {
        return Codec::ImaAdpcm;
    }
    let found = CODECS.iter().find(|codec| codec.1 == *format);
    found.map_or(Codec::Unknown, |codec| codec.0)
}

fn guid_of(track: &Track) -> GUID {
    if track.codec == Codec::ImaAdpcm {
        return IMA_ADPCM;
    }
    let found = CODECS.iter().find(|codec| codec.0 == track.codec);
    found.map_or(format_guid(track.tag), |codec| codec.1)
}

/// The type of a track of a file. In those without compression it is already the one that the
/// program will see.
pub fn from_track(track: &Track, config: &[u8]) -> IMFMediaType {
    if track.is_video {
        if track.codec == Codec::Raw {
            let (format, is_flipped) = match (track.tag, track.bits) {
                (0, 24) => (Some(Format::Rgb24), track.block == 0),
                (0, 32) => (Some(Format::Rgb32), track.block == 0),
                (tag, _) => (Format::from_guid(&format_guid(tag)), false),
            };
            if let Some(format) = format {
                let (width, height) = (track.width as usize, track.height as usize);
                let stride = format.stride(width) as i32;
                let stride = Some(if is_flipped { -stride } else { stride });
                let (rate, rotation) = (track.rate, track.rotation);
                let colors = Colors {
                    matrix: track.matrix,
                    is_full: track.is_full,
                };
                return Image {
                    format,
                    width,
                    height,
                    rate,
                    stride,
                    rotation,
                    colors,
                }
                .to_type();
            }
        }
        let mut list = vec![
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
            (MF_MT_SUBTYPE, Value::Guid(guid_of(track))),
            (MF_MT_FRAME_SIZE, join([track.width, track.height])),
            (MF_MT_PIXEL_ASPECT_RATIO, join([1, 1])),
            (
                MF_MT_INTERLACE_MODE,
                Value::U32(MFVideoInterlace_Progressive.0 as u32),
            ),
        ];
        if track.rate[0] != 0 {
            list.push((MF_MT_FRAME_RATE, join(track.rate)));
        }
        if track.rotation != 0 {
            list.push((MF_MT_VIDEO_ROTATION, Value::U32(track.rotation)));
        }
        list.extend(say_colors(Colors {
            matrix: track.matrix,
            is_full: track.is_full,
        }));
        if !config.is_empty() {
            list.push((MF_MT_MPEG_SEQUENCE_HEADER, Value::Blob(config.to_vec())));
        }
        return from_list(&list);
    }
    if let Codec::Pcm | Codec::Float = track.codec {
        return Sound {
            is_float: track.codec == Codec::Float,
            bits: track.bits,
            channels: track.channels,
            rate: track.sample_rate,
            mask: 0,
        }
        .to_type();
    }
    let mut list = vec![
        (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Audio)),
        (MF_MT_SUBTYPE, Value::Guid(guid_of(track))),
        (MF_MT_AUDIO_NUM_CHANNELS, Value::U32(track.channels)),
        (
            MF_MT_AUDIO_SAMPLES_PER_SECOND,
            Value::U32(track.sample_rate),
        ),
        (MF_MT_AUDIO_BLOCK_ALIGNMENT, Value::U32(track.block.max(1))),
    ];
    if track.bits != 0 || track.codec == Codec::Aac {
        let bits = if track.codec == Codec::Aac {
            16
        } else {
            track.bits
        };
        list.push((MF_MT_AUDIO_BITS_PER_SAMPLE, Value::U32(bits)));
    }
    let mut data = config.to_vec();
    if track.codec == Codec::Aac {
        /// `AAC Profile L2`, when nothing more is known.
        const PROFILE: u8 = 0x29;
        let mut header = [0; AAC_HEADER];
        header[2] = PROFILE;
        data.splice(0..0, header);
        list.push((MF_MT_AAC_PAYLOAD_TYPE, Value::U32(0)));
        list.push((
            MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
            Value::U32(PROFILE as u32),
        ));
    }
    if !data.is_empty() {
        list.push((MF_MT_USER_DATA, Value::Blob(data)));
    }
    from_list(&list)
}

/// What a decoder needs to know of a type, and its configuration.
pub fn to_track(kind: &IMFMediaType) -> Result<(Track, Vec<u8>)> {
    let format = attributes::id(kind, &MF_MT_SUBTYPE);
    let format = format.ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
    let mut track = Track {
        codec: codec_of(&format),
        tag: format_number(&format).unwrap_or(0),
        ..Track::EMPTY
    };
    if track.codec == Codec::Unknown {
        return fail(MF_E_INVALIDMEDIATYPE);
    }
    let number = |key| attributes::number(kind, key).unwrap_or(0);
    if attributes::id(kind, &MF_MT_MAJOR_TYPE) == Some(MFMediaType_Video) {
        [track.width, track.height] = attributes::pair(kind, &MF_MT_FRAME_SIZE).unwrap_or([0; 2]);
        track.is_video = true;
        track.rate = attributes::pair(kind, &MF_MT_FRAME_RATE).unwrap_or([0; 2]);
        track.rotation = number(&MF_MT_VIDEO_ROTATION);
        return Ok((track, attributes::blob(kind, &MF_MT_MPEG_SEQUENCE_HEADER)));
    }
    track.sample_rate = number(&MF_MT_AUDIO_SAMPLES_PER_SECOND);
    track.channels = number(&MF_MT_AUDIO_NUM_CHANNELS);
    track.bits = number(&MF_MT_AUDIO_BITS_PER_SAMPLE);
    track.block = number(&MF_MT_AUDIO_BLOCK_ALIGNMENT);
    let mut config = attributes::blob(kind, &MF_MT_USER_DATA);
    if format == MFAudioFormat_AAC {
        config.drain(..config.len().min(AAC_HEADER));
        // With a header in each piece: it is not needed.
        if number(&MF_MT_AAC_PAYLOAD_TYPE) != 0 {
            config.clear();
        }
    }
    Ok((track, config))
}

// --- The structures of Windows ---

/// `WAVEFORMATEX`, and what goes behind it, from a type.
fn wave_format(kind: &IMFMediaType, always_long: bool) -> Result<Vec<u8>> {
    const EXTENSIBLE: u16 = 0xFFFE;
    let number = |key| attributes::number(kind, key).unwrap_or(0);
    let format = attributes::id(kind, &MF_MT_SUBTYPE);
    let format = format.ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
    let channels = number(&MF_MT_AUDIO_NUM_CHANNELS);
    let mask = attributes::number(kind, &MF_MT_AUDIO_CHANNEL_MASK);
    let valid = attributes::number(kind, &MF_MT_AUDIO_VALID_BITS_PER_SAMPLE);
    let is_plain = format == MFAudioFormat_PCM || format == MFAudioFormat_Float;
    let extra = attributes::blob(kind, &MF_MT_USER_DATA);
    let tag = format_number(&format);
    let is_long = always_long || tag.is_none() || is_plain && (mask.is_some() || valid.is_some());
    let bits = number(&MF_MT_AUDIO_BITS_PER_SAMPLE) as u16;
    let mut out = Vec::new();
    out.extend(
        (if is_long {
            EXTENSIBLE
        } else {
            tag.unwrap_or(0) as u16
        })
        .to_le_bytes(),
    );
    out.extend((channels as u16).to_le_bytes());
    out.extend(number(&MF_MT_AUDIO_SAMPLES_PER_SECOND).to_le_bytes());
    out.extend(number(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND).to_le_bytes());
    out.extend((number(&MF_MT_AUDIO_BLOCK_ALIGNMENT) as u16).to_le_bytes());
    out.extend(bits.to_le_bytes());
    if is_long {
        const MORE: usize = size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
        out.extend(((MORE + extra.len()) as u16).to_le_bytes());
        out.extend((valid.unwrap_or(bits as u32) as u16).to_le_bytes());
        out.extend(mask.unwrap_or(usual_mask(channels)).to_le_bytes());
        // SAFETY: a GUID is sixteen bytes.
        out.extend(unsafe { std::mem::transmute::<GUID, [u8; 16]>(format) });
    } else {
        out.extend((extra.len() as u16).to_le_bytes());
    }
    out.extend(extra);
    Ok(out)
}

/// And from a `WAVEFORMATEX` to a type.
unsafe fn from_wave_format(target: &IMFMediaType, data: *const u8, size: usize) -> Result<()> {
    // SAFETY: the caller guarantees that much.
    let data = unsafe { slice(data, size) };
    let short = |at: usize| {
        data.get(at..at + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as u32)
    };
    let long = |at: usize| Some(short(at)? | short(at + 2)? << 16);
    let bad = || Error::from_hresult(E_INVALIDARG);
    let tag = short(0).ok_or_else(bad)?;
    let mut format = format_guid(tag);
    let mut extra = data.get(18..).unwrap_or(&[]);
    let mut list = Vec::new();
    if tag == 0xFFFE && data.len() >= 40 {
        let bytes: [u8; 16] = data[24..40].try_into().map_err(|_| bad())?;
        // SAFETY: a GUID is sixteen bytes.
        format = unsafe { std::mem::transmute::<[u8; 16], GUID>(bytes) };
        extra = &data[40..];
        list.push((
            MF_MT_AUDIO_VALID_BITS_PER_SAMPLE,
            Value::U32(short(18).unwrap_or(0)),
        ));
        list.push((MF_MT_AUDIO_CHANNEL_MASK, Value::U32(long(20).unwrap_or(0))));
    }
    list.extend([
        (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Audio)),
        (MF_MT_SUBTYPE, Value::Guid(format)),
        (
            MF_MT_AUDIO_NUM_CHANNELS,
            Value::U32(short(2).ok_or_else(bad)?),
        ),
        (
            MF_MT_AUDIO_SAMPLES_PER_SECOND,
            Value::U32(long(4).ok_or_else(bad)?),
        ),
        (
            MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            Value::U32(long(8).ok_or_else(bad)?),
        ),
        (
            MF_MT_AUDIO_BLOCK_ALIGNMENT,
            Value::U32(short(12).ok_or_else(bad)?),
        ),
        (
            MF_MT_AUDIO_BITS_PER_SAMPLE,
            Value::U32(short(14).unwrap_or(0)),
        ),
    ]);
    if format == MFAudioFormat_PCM || format == MFAudioFormat_Float {
        list.push((MF_MT_ALL_SAMPLES_INDEPENDENT, Value::U32(1)));
    }
    if format == MFAudioFormat_AAC && extra.len() >= AAC_HEADER {
        let payload = u16::from_le_bytes([extra[0], extra[1]]);
        list.push((MF_MT_AAC_PAYLOAD_TYPE, Value::U32(payload as u32)));
    }
    if !extra.is_empty() {
        list.push((MF_MT_USER_DATA, Value::Blob(extra.to_vec())));
    }
    let target = target.cast()?;
    list.iter()
        .try_for_each(|(key, value)| attributes::set_in(&target, key, value))
}

/// `AM_MEDIA_TYPE`, the type of DirectShow.
#[repr(C)]
#[derive(Clone, Copy)]
struct AmMediaType {
    major: GUID,
    sub: GUID,
    is_fixed: BOOL,
    is_temporal: BOOL,
    size: u32,
    format: GUID,
    object: *mut c_void,
    length: u32,
    data: *mut u8,
}

impl AmMediaType {
    /// One with only its format structure. Without `sub`, it is worked out.
    unsafe fn header(data: *const u8, length: u32, sub: *const GUID) -> Self {
        Self {
            major: MFMediaType_Video,
            // SAFETY: the caller guarantees it.
            sub: unsafe { sub.as_ref().copied().unwrap_or_default() },
            is_fixed: true.into(),
            is_temporal: false.into(),
            size: 0,
            format: FORMAT_VideoInfo,
            object: std::ptr::null_mut(),
            length,
            data: data.cast_mut(),
        }
    }
}

/// Fills in a type from `VIDEOINFOHEADER` or `VIDEOINFOHEADER2`.
unsafe fn init_from_header(target: &IMFMediaType, from: &AmMediaType, is_new: bool) -> Result<()> {
    let least = match is_new {
        true => size_of::<VIDEOINFOHEADER2>(),
        false => size_of::<VIDEOINFOHEADER>(),
    };
    let size = from.length as usize;
    if from.data.is_null() || size < least {
        return fail(E_INVALIDARG);
    }
    // SAFETY: the caller guarantees that it is all there.
    let (header, time, extra) = unsafe {
        let (header, time) = match is_new {
            true => {
                let format = &*(from.data as *const VIDEOINFOHEADER2);
                (&format.bmiHeader, format.AvgTimePerFrame)
            }
            false => {
                let format = &*(from.data as *const VIDEOINFOHEADER);
                (&format.bmiHeader, format.AvgTimePerFrame)
            }
        };
        (header, time, slice(from.data.add(least), size - least))
    };
    let sub = Some(from.sub).filter(|sub| *sub != GUID::zeroed());
    let list = from_image_header(header, time, sub, extra);
    let target = target.cast()?;
    list.iter()
        .try_for_each(|(key, value)| attributes::set_in(&target, key, value))
}

const FORMAT_WAVE: GUID = GUID::from_u128(0x05589f81_c356_11ce_bf01_00aa0055595a);

fn bitmap_header(image: [u32; 2], format: &GUID, extra: usize) -> BITMAPINFOHEADER {
    let known = Format::from_guid(format);
    let bits = match known {
        Some(Format::Rgb24) => 24,
        Some(Format::Rgb565 | Format::Yuy2 | Format::Uyvy) => 16,
        Some(Format::Rgb32 | Format::Argb32 | Format::Abgr32) => 32,
        Some(Format::P010) => 24,
        Some(_) => 12,
        None => 24,
    };
    let is_rgb = matches!(known, Some(Format::Rgb24 | Format::Rgb32 | Format::Argb32));
    let size = known.map_or(0, |known| known.size(image[0] as usize, image[1] as usize));
    BITMAPINFOHEADER {
        biSize: (size_of::<BITMAPINFOHEADER>() + extra) as u32,
        biWidth: image[0] as i32,
        biHeight: image[1] as i32,
        biPlanes: 1,
        biBitCount: bits,
        biCompression: if is_rgb {
            0
        } else {
            format_number(format).unwrap_or(0)
        },
        biSizeImage: size as u32,
        ..Default::default()
    }
}

/// How long each image lasts, from the type.
fn image_time(kind: &IMFMediaType) -> i64 {
    match attributes::pair(kind, &MF_MT_FRAME_RATE) {
        Some([top, bottom]) if top != 0 => SECOND * bottom as i64 / top as i64,
        _ => 0,
    }
}

fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: they are structures of numbers.
    unsafe { slice((value as *const T).cast(), size_of::<T>()) }
}

/// The type with its format structure: `VIDEOINFOHEADER`, `VIDEOINFOHEADER2` or `WAVEFORMATEX`.
fn dshow_type(kind: &IMFMediaType, wanted: GUID) -> Result<AmMediaType> {
    let bad = Error::from_hresult(MF_E_INVALIDMEDIATYPE);
    let major = attributes::id(kind, &MF_MT_MAJOR_TYPE).ok_or(bad.clone())?;
    let sub = attributes::id(kind, &MF_MT_SUBTYPE).ok_or(bad.clone())?;
    let (format, data) = if major == MFMediaType_Audio {
        (FORMAT_WAVE, wave_format(kind, false)?)
    } else {
        let size = attributes::pair(kind, &MF_MT_FRAME_SIZE).ok_or(bad)?;
        let extra = match attributes::blob(kind, &MF_MT_MPEG_SEQUENCE_HEADER) {
            data if data.is_empty() => attributes::blob(kind, &MF_MT_USER_DATA),
            data => data,
        };
        let bmiHeader = bitmap_header(size, &sub, extra.len());
        let area = RECT {
            left: 0,
            top: 0,
            right: size[0] as i32,
            bottom: size[1] as i32,
        };
        let dwBitRate = attributes::number(kind, &MF_MT_AVG_BITRATE).unwrap_or(0);
        let AvgTimePerFrame = image_time(kind);
        let mut data = if wanted == FORMAT_VideoInfo2 {
            let [x, y] = attributes::pair(kind, &MF_MT_PIXEL_ASPECT_RATIO).unwrap_or([1, 1]);
            bytes_of(&VIDEOINFOHEADER2 {
                rcSource: area,
                rcTarget: area,
                dwBitRate,
                AvgTimePerFrame,
                dwPictAspectRatioX: size[0] * x,
                dwPictAspectRatioY: size[1] * y,
                bmiHeader,
                ..Default::default()
            })
            .to_vec()
        } else if wanted == FORMAT_MFVideoFormat {
            bytes_of(&video_format(kind)).to_vec()
        } else {
            bytes_of(&VIDEOINFOHEADER {
                rcSource: area,
                rcTarget: area,
                dwBitRate,
                dwBitErrorRate: 0,
                AvgTimePerFrame,
                bmiHeader,
            })
            .to_vec()
        };
        data.extend(extra);
        let is_known = wanted == FORMAT_VideoInfo2 || wanted == FORMAT_MFVideoFormat;
        (if is_known { wanted } else { FORMAT_VideoInfo }, data)
    };
    let flag = |key| BOOL::from(attributes::number(kind, key).unwrap_or(0) != 0);
    Ok(AmMediaType {
        major,
        sub,
        is_fixed: flag(&MF_MT_FIXED_SIZE_SAMPLES),
        is_temporal: (!flag(&MF_MT_ALL_SAMPLES_INDEPENDENT).as_bool()).into(),
        size: attributes::number(kind, &MF_MT_SAMPLE_SIZE).unwrap_or(0),
        format,
        object: std::ptr::null_mut(),
        length: data.len() as u32,
        data: allocate(&data)?,
    })
}

fn video_format(kind: &IMFMediaType) -> MFVIDEOFORMAT {
    let mut out = MFVIDEOFORMAT {
        dwSize: size_of::<MFVIDEOFORMAT>() as u32,
        guidFormat: attributes::id(kind, &MF_MT_SUBTYPE).unwrap_or_default(),
        ..Default::default()
    };
    let [width, height] = attributes::pair(kind, &MF_MT_FRAME_SIZE).unwrap_or([0; 2]);
    let ratio = |key, usual| {
        let [Numerator, Denominator] = attributes::pair(kind, key).unwrap_or(usual);
        MFRatio {
            Numerator,
            Denominator,
        }
    };
    let info = &mut out.videoInfo;
    (info.dwWidth, info.dwHeight) = (width, height);
    info.PixelAspectRatio = ratio(&MF_MT_PIXEL_ASPECT_RATIO, [1, 1]);
    info.FramesPerSecond = ratio(&MF_MT_FRAME_RATE, [0, 1]);
    info.InterlaceMode = MFVideoInterlace_Progressive;
    let area = MFVideoArea {
        Area: SIZE {
            cx: width as i32,
            cy: height as i32,
        },
        ..Default::default()
    };
    info.GeometricAperture = area;
    info.MinimumDisplayAperture = area;
    out
}

/// From a header of images to a type.
fn from_image_header(
    header: &BITMAPINFOHEADER,
    time: i64,
    sub: Option<GUID>,
    extra: &[u8],
) -> Vec<(GUID, Value)> {
    let sub = sub.unwrap_or(match (header.biCompression, header.biBitCount) {
        (0, 24) => MFVideoFormat_RGB24,
        (0, 16) => MFVideoFormat_RGB555,
        (0, _) => MFVideoFormat_RGB32,
        (name, _) => format_guid(name),
    });
    let size = [
        header.biWidth.unsigned_abs(),
        header.biHeight.unsigned_abs(),
    ];
    let mut list = vec![
        (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
        (MF_MT_SUBTYPE, Value::Guid(sub)),
        (MF_MT_FRAME_SIZE, join(size)),
        (MF_MT_PIXEL_ASPECT_RATIO, join([1, 1])),
        (
            MF_MT_INTERLACE_MODE,
            Value::U32(MFVideoInterlace_Progressive.0 as u32),
        ),
    ];
    if time > 0 {
        list.push((MF_MT_FRAME_RATE, join([SECOND as u32, time as u32])));
    }
    if let Some(format) = Format::from_guid(&sub) {
        let stride = format.stride(size[0] as usize) as i32;
        let goes_up = format.is_rgb() && header.biHeight > 0;
        let stride = if goes_up { -stride } else { stride };
        list.push((MF_MT_DEFAULT_STRIDE, Value::U32(stride as u32)));
        list.push((MF_MT_ALL_SAMPLES_INDEPENDENT, Value::U32(1)));
        list.push((MF_MT_FIXED_SIZE_SAMPLES, Value::U32(1)));
        let bytes = format.size(size[0] as usize, size[1] as usize) as u32;
        list.push((MF_MT_SAMPLE_SIZE, Value::U32(bytes)));
    }
    if !extra.is_empty() {
        list.push((MF_MT_USER_DATA, Value::Blob(extra.to_vec())));
    }
    list
}

// --- The one that keeps the types of a stream ---

#[implement(IMFMediaTypeHandler)]
struct Handler {
    kinds: Vec<IMFMediaType>,
    current: Mutex<Option<IMFMediaType>>,
}

pub fn handler(kinds: Vec<IMFMediaType>) -> IMFMediaTypeHandler {
    let current = Mutex::new(kinds.first().cloned());
    Handler { kinds, current }.into()
}

impl IMFMediaTypeHandler_Impl for Handler_Impl {
    fn IsMediaTypeSupported(
        &self,
        kind: Ref<IMFMediaType>,
        closest: OutRef<IMFMediaType>,
    ) -> Result<()> {
        if !closest.is_null() {
            closest.write(None)?;
        }
        let kind = kind.ok()?;
        let is_known = self.kinds.is_empty() || self.kinds.iter().any(|own| fits(kind, own));
        if is_known {
            Ok(())
        } else {
            fail(MF_E_INVALIDMEDIATYPE)
        }
    }
    fn GetMediaTypeCount(&self) -> Result<u32> {
        Ok(self.kinds.len() as u32)
    }
    fn GetMediaTypeByIndex(&self, index: u32) -> Result<IMFMediaType> {
        let kind = self.kinds.get(index as usize).cloned();
        kind.ok_or(Error::from_hresult(MF_E_NO_MORE_TYPES))
    }
    fn SetCurrentMediaType(&self, kind: Ref<IMFMediaType>) -> Result<()> {
        *lock(&self.current) = kind.cloned();
        Ok(())
    }
    fn GetCurrentMediaType(&self) -> Result<IMFMediaType> {
        lock(&self.current)
            .clone()
            .ok_or(Error::from_hresult(MF_E_NOT_INITIALIZED))
    }
    fn GetMajorType(&self) -> Result<GUID> {
        let current = lock(&self.current).clone();
        let id = current.and_then(|kind| attributes::id(&kind, &MF_MT_MAJOR_TYPE));
        id.ok_or(Error::from_hresult(MF_E_NOT_INITIALIZED))
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMediaType(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, new()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSimpleTypeHandler(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, handler(Vec::new())) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoMediaTypeFromSubtype(
    sub: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let list = [
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
            (MF_MT_SUBTYPE, Value::Guid(unsafe { *sub })),
        ];
        unsafe { give(target, from_list(&list).cast::<IMFVideoMediaType>()?) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitMediaTypeFromWaveFormatEx(
    target: Ref<IMFMediaType>,
    format: *const u8,
    size: u32,
) -> HRESULT {
    guard(|| unsafe { from_wave_format(target.ok()?, format, size as usize) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAudioMediaType(
    format: *const WAVEFORMATEX,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        let kind = new();
        let size = size_of::<WAVEFORMATEX>() + { (*format).cbSize } as usize;
        from_wave_format(&kind, format.cast(), size)?;
        give(target, kind.cast::<IMFAudioMediaType>()?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateWaveFormatExFromMFMediaType(
    kind: Ref<IMFMediaType>,
    target: *mut *mut u8,
    size: *mut u32,
    flags: u32,
) -> HRESULT {
    guard(|| {
        let data = wave_format(kind.ok()?, flags & 1 != 0)?;
        unsafe {
            put(target, allocate(&data)?);
            put(size, data.len() as u32);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitMediaTypeFromVideoInfoHeader(
    target: Ref<IMFMediaType>,
    format: *const VIDEOINFOHEADER,
    size: u32,
    sub: *const GUID,
) -> HRESULT {
    guard(|| unsafe {
        let from = AmMediaType::header(format.cast(), size, sub);
        init_from_header(target.ok()?, &from, false)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitMediaTypeFromVideoInfoHeader2(
    target: Ref<IMFMediaType>,
    format: *const VIDEOINFOHEADER2,
    size: u32,
    sub: *const GUID,
) -> HRESULT {
    guard(|| unsafe {
        let from = AmMediaType::header(format.cast(), size, sub);
        init_from_header(target.ok()?, &from, true)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitMediaTypeFromAMMediaType(
    target: Ref<IMFMediaType>,
    from: *const c_void,
) -> HRESULT {
    guard(|| unsafe {
        let from = &*(from as *const AmMediaType);
        let own = target.ok()?;
        let size = from.length as usize;
        if from.format == FORMAT_WAVE {
            from_wave_format(own, from.data, size)?;
        } else if from.format == FORMAT_VideoInfo && size >= size_of::<VIDEOINFOHEADER>() {
            init_from_header(own, from, false)?;
        } else if from.format == FORMAT_VideoInfo2 && size >= size_of::<VIDEOINFOHEADER2>() {
            init_from_header(own, from, true)?;
        } else {
            own.SetGUID(&MF_MT_MAJOR_TYPE, &from.major)?;
        }
        own.SetGUID(&MF_MT_SUBTYPE, &from.sub)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAMMediaTypeFromMFMediaType(
    kind: Ref<IMFMediaType>,
    format: GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let kind = dshow_type(kind.ok()?, format)?;
        unsafe { put(target, allocate(&[kind])? as *mut c_void) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitAMMediaTypeFromMFMediaType(
    kind: Ref<IMFMediaType>,
    format: GUID,
    target: *mut c_void,
) -> HRESULT {
    guard(|| {
        let kind = dshow_type(kind.ok()?, format)?;
        unsafe { put(target as *mut AmMediaType, kind) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMFVideoFormatFromMFMediaType(
    kind: Ref<IMFMediaType>,
    target: *mut *mut MFVIDEOFORMAT,
    size: *mut u32,
) -> HRESULT {
    guard(|| {
        let format = video_format(kind.ok()?);
        unsafe {
            put(target, allocate(&[format])?);
            put(size, format.dwSize);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCompareFullToPartialMediaType(
    full: Ref<IMFMediaType>,
    part: Ref<IMFMediaType>,
) -> BOOL {
    match (full.as_ref(), part.as_ref()) {
        (Some(full), Some(part)) => fits(full, part).into(),
        _ => false.into(),
    }
}

/// A type inside another, for protected content.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFWrapMediaType(
    kind: Ref<IMFMediaType>,
    major: *const GUID,
    sub: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        let inside = Value::Unknown(Some(kind.ok()?.cast()?));
        let list = [
            (MF_MT_MAJOR_TYPE, Value::Guid(*major)),
            (MF_MT_SUBTYPE, Value::Guid(*sub)),
            (MF_MT_WRAPPED_TYPE, inside),
        ];
        give(target, from_list(&list))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFUnwrapMediaType(
    kind: Ref<IMFMediaType>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let inside = attributes::object::<IMFMediaType>(kind.ok()?, &MF_MT_WRAPPED_TYPE);
        let inside = inside.ok_or(Error::from_hresult(MF_E_ATTRIBUTENOTFOUND))?;
        unsafe { give(target, inside) }
    })
}

/// `fccIYUV` and the rest of formats without compression.
#[unsafe(no_mangle)]
pub extern "system" fn MFIsFormatYUV(format: u32) -> BOOL {
    let format = Format::from_guid(&format_guid(format));
    format.is_some_and(|format| !format.is_rgb()).into()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetPlaneSize(
    format: u32,
    width: u32,
    height: u32,
    target: *mut u32,
) -> HRESULT {
    let format = format_guid(format);
    // SAFETY: the caller guarantees the pointer.
    unsafe { crate::numbers::MFCalculateImageSize(&format, width, height, target) }
}
