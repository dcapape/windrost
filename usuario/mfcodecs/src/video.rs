//! The video decoders, all behind the same functions.

use crate::bits;
use crate::picture::{Picture, Plane, Planes, from_rgb};
use crate::reader::Owned;
use crate::shared::{Codec, Image};
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::{
    DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420, DAV1D_PIXEL_LAYOUT_I422,
};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib as dav1d;
use rust_h264::threading::ThreadedDecoder;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};
use std::mem::{MaybeUninit, zeroed};
use std::ptr::NonNull;

enum Kind {
    H264(Box<ThreadedDecoder>),
    Hevc(Box<rust_h265::Decoder>),
    Vp8(Box<vp8_decoder::Decoder>),
    Vp9(Box<rusty_vp9::Vp9Decoder>),
    Av1(Av1),
    Jpeg,
    Raw,
}

pub struct Decoder {
    kind: Kind,
    track: Owned,
    threads: usize,
    is_live: bool,
    /// The times of what has gone in and not yet come out. Images come out in the order in which
    /// they are seen, so each one has the smallest.
    times: BinaryHeap<Reverse<i64>>,
    ready: VecDeque<Picture>,
    given: Picture,
    /// Nothing has been decoded since starting or since going somewhere else.
    is_new: bool,
    /// After starting in the middle of H.265, those that need images from before do not come out.
    skips_leading: bool,
}

fn new_kind(codec: Codec, threads: usize, depth: usize) -> Option<Kind> {
    Some(match codec {
        Codec::H264 => Kind::H264(Box::new(ThreadedDecoder::with_max_depth(threads, depth))),
        Codec::Hevc => {
            let decoder = rust_h265::Decoder::new().with_display_order();
            Kind::Hevc(Box::new(decoder.with_threads(threads)))
        }
        Codec::Vp8 => Kind::Vp8(Box::default()),
        Codec::Vp9 => Kind::Vp9(Box::default()),
        Codec::Av1 => Kind::Av1(Av1::new(threads)?),
        Codec::Jpeg => Kind::Jpeg,
        Codec::Raw => Kind::Raw,
        _ => return None,
    })
}

/// The weights of the colors and whether they use all the values, as `Track` says them.
pub fn h264_colors(config: &[u8]) -> (u32, bool) {
    use rust_h264::nal::{NalUnitType, parse_annex_b};
    let units = parse_annex_b(config);
    let set = units
        .iter()
        .find(|unit| unit.nal_unit_type == NalUnitType::Sps);
    match set.and_then(|unit| rust_h264::sps::parse_sps(&unit.rbsp).ok()) {
        Some(set) => (set.matrix_coefficients as u32, set.video_full_range_flag),
        None => (0, false),
    }
}

/// How many images have to be waited for so that they come out in order, which H.264 says or lets
/// be worked out.
fn reorder_depth(data: &[u8]) -> Option<usize> {
    use rust_h264::nal::{NalUnitType, parse_annex_b};
    let units = parse_annex_b(data);
    let set = units
        .iter()
        .find(|unit| unit.nal_unit_type == NalUnitType::Sps)?;
    let set = rust_h264::sps::parse_sps(&set.rbsp).ok()?;
    // Those of the simplest profile, and those that say so, are already in order.
    if set.profile_idc == 66 || set.pic_order_cnt_type == 2 {
        return Some(0);
    }
    let depth = set
        .max_num_reorder_frames
        .unwrap_or(set.max_num_ref_frames.max(1));
    Some(depth.min(16) as usize)
}

impl Decoder {
    /// `is_live` is for whoever needs each image as soon as it goes in.
    pub fn new(track: &Owned, is_live: bool) -> Option<Self> {
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get());
        let threads = if is_live { 1 } else { threads.min(8) };
        let depth = reorder_depth(&track.config).unwrap_or(16);
        let mut decoder = Self {
            kind: new_kind(track.info.codec, threads, depth)?,
            track: track.clone(),
            threads,
            is_live,
            times: BinaryHeap::new(),
            ready: VecDeque::new(),
            given: Picture::default(),
            is_new: true,
            skips_leading: true,
        };
        decoder.configure();
        Some(decoder)
    }

    fn configure(&mut self) {
        let config = std::mem::take(&mut self.track.config);
        match &mut self.kind {
            Kind::H264(decoder) => {
                for unit in &rust_h264::nal::parse_annex_b(&config) {
                    let _ = decoder.decode_nal(unit);
                }
            }
            Kind::Hevc(decoder) => {
                for unit in &rust_h265::parse_annex_b(&config) {
                    let _ = decoder.decode_nal(unit);
                }
            }
            _ => {}
        }
        self.track.config = config;
    }

    pub fn push(&mut self, data: &[u8], time: i64) -> bool {
        // The configuration may only come with the data.
        if self.is_new
            && let Kind::H264(_) = self.kind
            && let Some(depth) = reorder_depth(data)
        {
            self.kind = Kind::H264(Box::new(ThreadedDecoder::with_max_depth(
                self.threads,
                depth,
            )));
            self.configure();
        }
        self.is_new = false;
        let recycled = std::mem::take(&mut self.given.data);
        match &mut self.kind {
            Kind::H264(decoder) => {
                self.times.push(Reverse(time));
                let mut understood = true;
                for unit in &rust_h264::nal::parse_annex_b(data) {
                    match decoder.decode_nal(unit) {
                        Ok(frames) => {
                            for frame in frames {
                                take_h264(&frame, &mut self.times, &mut self.ready);
                            }
                        }
                        Err(_) => understood = false,
                    }
                }
                if self.is_live {
                    for frame in decoder.flush() {
                        take_h264(&frame, &mut self.times, &mut self.ready);
                    }
                }
                understood
            }
            Kind::Hevc(decoder) => {
                if bits::headers(data).any(bits::hevc_leads) && self.skips_leading {
                    return true;
                }
                // The first one that starts again after the beginning already has those before.
                let starts = bits::headers(data).any(bits::hevc_starts);
                self.skips_leading &= starts || self.times.is_empty();
                self.times.push(Reverse(time));
                let mut understood = true;
                for unit in &rust_h265::parse_annex_b(data) {
                    understood &= decoder.decode_nal(unit).is_ok();
                    while let Some(frame) = decoder.next_output() {
                        take_hevc(&frame, &mut self.times, &mut self.ready);
                    }
                }
                understood
            }
            Kind::Vp8(decoder) => match decoder.decode(data) {
                Ok(Some(picture)) => {
                    let color = |data| Plane::new(data, picture.uv_stride);
                    let planes = Planes {
                        width: picture.width as usize,
                        height: picture.height as usize,
                        depth: 8,
                        bright: Plane::new(picture.y, picture.y_stride),
                        color: Some([color(picture.u), color(picture.v)]),
                        less: [1, 1],
                    };
                    self.ready.push_back(planes.finish(time, recycled));
                    true
                }
                Ok(None) => true,
                Err(_) => false,
            },
            Kind::Vp9(decoder) => {
                if decoder.push(data, Some(time)).is_err() {
                    return false;
                }
                loop {
                    match decoder.next_frame() {
                        Ok(frame) => self.ready.push_back(from_vp9(&frame, time)),
                        Err(rusty_vp9::Error::Again) => return true,
                        Err(_) => return false,
                    }
                }
            }
            Kind::Av1(decoder) => decoder.push(data, time, &mut self.ready),
            Kind::Jpeg => match from_jpeg(data, time, recycled) {
                Some(picture) => {
                    self.ready.push_back(picture);
                    true
                }
                None => false,
            },
            Kind::Raw => match from_raw(&self.track, data, time, recycled) {
                Some(picture) => {
                    self.ready.push_back(picture);
                    true
                }
                None => false,
            },
        }
    }

    pub fn finish(&mut self) {
        match &mut self.kind {
            Kind::H264(decoder) => {
                for frame in decoder.flush() {
                    take_h264(&frame, &mut self.times, &mut self.ready);
                }
            }
            Kind::Hevc(decoder) => {
                while let Some(frame) = decoder.flush() {
                    take_hevc(&frame, &mut self.times, &mut self.ready);
                }
            }
            Kind::Av1(decoder) => decoder.take(&mut self.ready),
            _ => {}
        }
        self.times.clear();
    }

    pub fn forget(&mut self) {
        self.times.clear();
        self.ready.clear();
        (self.is_new, self.skips_leading) = (true, true);
        match &mut self.kind {
            Kind::Av1(decoder) => decoder.forget(),
            Kind::Jpeg | Kind::Raw => {}
            kind => {
                let depth = reorder_depth(&self.track.config).unwrap_or(16);
                if let Some(new) = new_kind(self.track.info.codec, self.threads, depth) {
                    *kind = new;
                }
                self.configure();
            }
        }
    }

    pub fn next(&mut self) -> Option<Image> {
        self.given = self.ready.pop_front()?;
        Some(Image {
            time: self.given.time,
            width: self.given.width as u32,
            height: self.given.height as u32,
            is_deep: self.given.is_deep,
            data: self.given.data.as_ptr(),
            length: self.given.data.len(),
        })
    }
}

fn next_time(times: &mut BinaryHeap<Reverse<i64>>) -> i64 {
    times.pop().map_or(0, |time| time.0)
}

/// Samples of two bytes, which H.264 gives as bytes.
fn wide(data: &[u8]) -> Vec<u16> {
    let pairs = data.chunks_exact(2);
    pairs
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

fn take_h264(
    frame: &rust_h264::decoder::Frame,
    times: &mut BinaryHeap<Reverse<i64>>,
    ready: &mut VecDeque<Picture>,
) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let less = match frame.chroma_format {
        rust_h264::decoder::ChromaFormat::Yuv422 => [1, 0],
        _ => [1, 1],
    };
    let time = next_time(times);
    let half = width.div_ceil(2);
    let picture = if frame.bit_depth > 8 {
        let [y, u, v] = [&frame.y, &frame.u, &frame.v].map(|plane| wide(plane));
        Planes {
            width,
            height,
            depth: frame.bit_depth as u32,
            bright: Plane::new(&y, width),
            color: Some([Plane::new(&u, half), Plane::new(&v, half)]),
            less,
        }
        .finish(time, Vec::new())
    } else {
        Planes {
            width,
            height,
            depth: 8,
            bright: Plane::new(&frame.y[..], width),
            color: Some([
                Plane::new(&frame.u[..], half),
                Plane::new(&frame.v[..], half),
            ]),
            less,
        }
        .finish(time, Vec::new())
    };
    ready.push_back(picture);
}

fn take_hevc(
    frame: &rust_h265::Frame,
    times: &mut BinaryHeap<Reverse<i64>>,
    ready: &mut VecDeque<Picture>,
) {
    use rust_h265::PixelData::{U8, U16};
    let (width, height) = (frame.width as usize, frame.height as usize);
    let less = match frame.chroma_format_idc {
        2 => [1, 0],
        3 => [0, 0],
        _ => [1, 1],
    };
    let has_color = frame.chroma_format_idc != 0;
    let across = width.div_ceil(1 << less[0]);
    let depth = frame.bit_depth as u32;
    let time = next_time(times);
    let picture = match (&frame.y, &frame.u, &frame.v) {
        (U8(y), U8(u), U8(v)) => Planes {
            width,
            height,
            depth,
            bright: Plane::new(&y[..], width),
            color: has_color.then(|| [Plane::new(&u[..], across), Plane::new(&v[..], across)]),
            less,
        }
        .finish(time, Vec::new()),
        (U16(y), U16(u), U16(v)) => Planes {
            width,
            height,
            depth,
            bright: Plane::new(&y[..], width),
            color: has_color.then(|| [Plane::new(&u[..], across), Plane::new(&v[..], across)]),
            less,
        }
        .finish(time, Vec::new()),
        // Never seen: the color with another depth.
        _ => return,
    };
    ready.push_back(picture);
}

fn from_vp9(frame: &rusty_vp9::DecodedFrame, time: i64) -> Picture {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let less = [frame.subsampling_x as usize, frame.subsampling_y as usize];
    if frame.bit_depth > 8 {
        let planes: Vec<_> = frame.planes.iter().map(|plane| wide(plane)).collect();
        let plane = |index: usize| Plane::new(&planes[index][..], frame.strides[index] / 2);
        let color = Some([plane(1), plane(2)]);
        let (bright, depth) = (plane(0), frame.bit_depth);
        Planes {
            width,
            height,
            depth,
            bright,
            color,
            less,
        }
        .finish(time, Vec::new())
    } else {
        let plane = |index: usize| Plane::new(&frame.planes[index][..], frame.strides[index]);
        let color = Some([plane(1), plane(2)]);
        let (bright, depth) = (plane(0), 8);
        Planes {
            width,
            height,
            depth,
            bright,
            color,
            less,
        }
        .finish(time, Vec::new())
    }
}

/// The sizes that a JPEG with sane limits has.
const LARGEST_SIDE: usize = 16384;

fn from_jpeg(data: &[u8], time: i64, recycled: Vec<u8>) -> Option<Picture> {
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;
    use zune_core::options::DecoderOptions;
    let options = DecoderOptions::default()
        .set_max_width(LARGEST_SIDE)
        .set_max_height(LARGEST_SIDE)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    let pixels = (pixels.len() == width * height * 3).then_some(pixels)?;
    Some(from_rgb(width, height, time, recycled, |x, y| {
        let at = (y * width + x) * 3;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }))
}

fn from_raw(track: &Owned, data: &[u8], time: i64, recycled: Vec<u8>) -> Option<Picture> {
    let info = &track.info;
    let (width, height) = (info.width as usize, info.height as usize);
    if width == 0 || height == 0 || width.max(height) > LARGEST_SIDE {
        return None;
    }
    let half = width.div_ceil(2);
    let area = width * height;
    let color_area = half * height.div_ceil(2);
    let picture = match &info.tag.to_le_bytes() {
        [0, 0, 0, 0] => {
            let size = info.bits as usize / 8;
            if !matches!(info.bits, 24 | 32) {
                return None;
            }
            let stride = (width * size).next_multiple_of(4);
            data.get(..stride * height)?;
            let is_top_first = info.block != 0;
            return Some(from_rgb(width, height, time, recycled, |x, y| {
                let line = if is_top_first { y } else { height - 1 - y };
                let at = line * stride + x * size;
                [data[at + 2], data[at + 1], data[at]]
            }));
        }
        name @ (b"YUY2" | b"UYVY") => {
            let data = data.get(..half * 4 * height)?;
            let first = if name == b"YUY2" { 0 } else { 1 };
            let part = |start: usize, step: usize| -> Vec<u8> {
                data.iter().copied().skip(start).step_by(step).collect()
            };
            let (y, u, v) = (part(first, 2), part(1 - first, 4), part(3 - first, 4));
            Planes {
                width,
                height,
                depth: 8,
                bright: Plane::new(&y[..], half * 2),
                color: Some([Plane::new(&u[..], half), Plane::new(&v[..], half)]),
                less: [1, 0],
            }
            .finish(time, recycled)
        }
        b"NV12" => {
            let (y, color) = (data.get(..area)?, data.get(area..area + color_area * 2)?);
            let part = |start: usize| -> Vec<u8> {
                color.iter().copied().skip(start).step_by(2).collect()
            };
            let (u, v) = (part(0), part(1));
            Planes {
                width,
                height,
                depth: 8,
                bright: Plane::new(y, width),
                color: Some([Plane::new(&u[..], half), Plane::new(&v[..], half)]),
                less: [1, 1],
            }
            .finish(time, recycled)
        }
        name => {
            let first = data.get(area..area + color_area)?;
            let second = data.get(area + color_area..area + color_area * 2)?;
            let (u, v) = if name == b"YV12" {
                (second, first)
            } else {
                (first, second)
            };
            Planes {
                width,
                height,
                depth: 8,
                bright: Plane::new(data.get(..area)?, width),
                color: Some([Plane::new(u, half), Plane::new(v, half)]),
                less: [1, 1],
            }
            .finish(time, recycled)
        }
    };
    Some(picture)
}

/// AV1, through the C functions of rav1d, which are the only ones it has.
struct Av1(Option<Dav1dContext>);

impl Av1 {
    fn new(threads: usize) -> Option<Self> {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        // SAFETY: it fills it in.
        let mut settings = unsafe {
            dav1d::dav1d_default_settings(NonNull::new(settings.as_mut_ptr())?);
            settings.assume_init()
        };
        settings.n_threads = threads as i32;
        settings.frame_size_limit = (LARGEST_SIDE * LARGEST_SIDE) as u32;
        let mut context = None;
        // SAFETY: both are valid.
        let status =
            unsafe { dav1d::dav1d_open(NonNull::new(&mut context), NonNull::new(&mut settings)) };
        (status.0 == 0).then_some(Self(context))
    }

    fn push(&mut self, data: &[u8], time: i64, ready: &mut VecDeque<Picture>) -> bool {
        if data.is_empty() {
            return true;
        }
        // SAFETY: what is copied is what was asked for, and the data goes to the decoder or is
        // released.
        unsafe {
            let mut input: Dav1dData = zeroed();
            let target = dav1d::dav1d_data_create(NonNull::new(&mut input), data.len());
            if target.is_null() {
                return false;
            }
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
            input.m.timestamp = time;
            while input.sz > 0 {
                let before = input.sz;
                let status = dav1d::dav1d_send_data(self.0, NonNull::new(&mut input));
                let count = ready.len();
                self.take(ready);
                // If it neither takes nor gives anything, the data is not understood.
                if status.0 != 0 && input.sz == before && ready.len() == count {
                    dav1d::dav1d_data_unref(NonNull::new(&mut input));
                    return false;
                }
            }
        }
        true
    }

    fn take(&mut self, ready: &mut VecDeque<Picture>) {
        loop {
            // SAFETY: an empty image is all zeros, and it is released after using it.
            unsafe {
                let mut picture: Dav1dPicture = zeroed();
                if dav1d::dav1d_get_picture(self.0, NonNull::new(&mut picture)).0 != 0 {
                    return;
                }
                if picture.p.bpc > 8 {
                    ready.extend(from_av1::<u16>(&picture));
                } else {
                    ready.extend(from_av1::<u8>(&picture));
                }
                dav1d::dav1d_picture_unref(NonNull::new(&mut picture));
            }
        }
    }

    fn forget(&mut self) {
        if let Some(context) = self.0 {
            // SAFETY: it is open.
            unsafe { dav1d::dav1d_flush(context) };
        }
    }
}

impl Drop for Av1 {
    fn drop(&mut self) {
        // SAFETY: it is not used again.
        unsafe { dav1d::dav1d_close(NonNull::new(&mut self.0)) };
    }
}

unsafe fn from_av1<T: crate::picture::Sample>(picture: &Dav1dPicture) -> Option<Picture> {
    let (width, height) = (picture.p.w as usize, picture.p.h as usize);
    let less = match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 | DAV1D_PIXEL_LAYOUT_I420 => [1, 1],
        DAV1D_PIXEL_LAYOUT_I422 => [1, 0],
        _ => [0, 0],
    };
    let plane = |index: usize, width: usize, height: usize| {
        let stride = usize::try_from(picture.stride[index.min(1)]).ok()? / size_of::<T>();
        let start = picture.data[index]?.as_ptr() as *const T;
        // SAFETY: that is the size of the plane, without what is left over in the last line.
        let data = unsafe { std::slice::from_raw_parts(start, stride * (height - 1) + width) };
        Some(Plane::new(data, stride))
    };
    let (across, down) = (width.div_ceil(1 << less[0]), height.div_ceil(1 << less[1]));
    let color = match picture.p.layout {
        DAV1D_PIXEL_LAYOUT_I400 => None,
        _ => Some([plane(1, across, down)?, plane(2, across, down)?]),
    };
    let planes = Planes {
        width,
        height,
        depth: picture.p.bpc as u32,
        bright: plane(0, width, height)?,
        color,
        less,
    };
    Some(planes.finish(picture.m.timestamp, Vec::new()))
}
