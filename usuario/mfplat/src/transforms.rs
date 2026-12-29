//! The pieces that change what goes through them (`IMFTransform`): the decoders, the one that
//! changes the format or the size of images, and the one that changes the sound.

use crate::attributes::{self, Store, Value};
use crate::audio::{Mixer, from_floats};
use crate::buffers;
use crate::codecs;
use crate::common::*;
use crate::has_attributes;
use crate::pixels::{self, Format, Surface};
use crate::shared::Codec;
use crate::types::{self, Image, Sound};

/// What each one does inside.
trait Work {
    /// The types that can go in, from most to least wanted.
    fn inputs(&self) -> Vec<IMFMediaType>;
    /// And those that come out with the one that goes in now.
    fn outputs(&self) -> Vec<IMFMediaType>;
    fn set_input(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()>;
    fn set_output(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()>;
    /// `MF_E_NOTACCEPTING` if something has to come out first.
    fn push(&mut self, sample: &IMFSample) -> Result<()>;
    /// `MF_E_TRANSFORM_NEED_MORE_INPUT` if there is nothing. It fills in the sample or makes one.
    fn pull(&mut self, target: Option<&IMFSample>) -> Result<IMFSample>;
    fn finish(&mut self);
    fn forget(&mut self);
    /// Bytes of an output sample.
    fn size(&self) -> usize;
    fn is_ready(&self) -> bool;
}

struct State {
    work: Box<dyn Work>,
    input: Option<IMFMediaType>,
    output: Option<IMFMediaType>,
}

#[implement(IMFTransform, IMFMediaEventGenerator, IMFShutdown, IMFRealTimeClientEx)]
pub struct Transform {
    state: Mutex<State>,
    attributes: IMFAttributes,
    events: crate::events::Events,
}

crate::has_events! { Transform_Impl }

impl IMFShutdown_Impl for Transform_Impl {
    fn Shutdown(&self) -> Result<()> {
        lock(&self.state).work.forget();
        Ok(())
    }
    fn GetShutdownStatus(&self) -> Result<MFSHUTDOWN_STATUS> {
        Ok(MFSHUTDOWN_COMPLETED)
    }
}

/// They work in the thread that calls them.
impl IMFRealTimeClientEx_Impl for Transform_Impl {
    fn RegisterThreadsEx(&self, _task: *mut u32, _class: &PCWSTR, _priority: i32) -> Result<()> {
        Ok(())
    }
    fn UnregisterThreads(&self) -> Result<()> {
        Ok(())
    }
    fn SetWorkQueueEx(&self, _queue: u32, _priority: i32) -> Result<()> {
        Ok(())
    }
}

fn only(id: u32) -> Result<()> {
    if id == 0 {
        Ok(())
    } else {
        fail(MF_E_INVALIDSTREAMNUMBER)
    }
}

const IS_TEST: u32 = 1;

impl IMFTransform_Impl for Transform_Impl {
    fn GetStreamLimits(&self, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe { [a, b, c, d].into_iter().for_each(|target| put(target, 1)) };
        Ok(())
    }
    fn GetStreamCount(&self, inputs: *mut u32, outputs: *mut u32) -> Result<()> {
        unsafe {
            put(inputs, 1);
            put(outputs, 1);
        }
        Ok(())
    }
    /// They are numbered from zero.
    fn GetStreamIDs(&self, _: u32, _: *mut u32, _: u32, _: *mut u32) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetInputStreamInfo(&self, id: u32, target: *mut MFT_INPUT_STREAM_INFO) -> Result<()> {
        only(id)?;
        let flags = MFT_INPUT_STREAM_WHOLE_SAMPLES.0 | MFT_INPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0;
        let info = MFT_INPUT_STREAM_INFO {
            dwFlags: flags as u32,
            ..Default::default()
        };
        unsafe { put(target, info) };
        Ok(())
    }
    fn GetOutputStreamInfo(&self, id: u32) -> Result<MFT_OUTPUT_STREAM_INFO> {
        only(id)?;
        let state = lock(&self.state);
        let flags = MFT_OUTPUT_STREAM_WHOLE_SAMPLES.0
            | MFT_OUTPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0
            | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
        let cbSize = state.work.size() as u32;
        Ok(MFT_OUTPUT_STREAM_INFO {
            dwFlags: flags as u32,
            cbSize,
            cbAlignment: 0,
        })
    }
    fn GetAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.attributes.clone())
    }
    fn GetInputStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        only(id)?;
        fail(E_NOTIMPL)
    }
    fn GetOutputStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        only(id)?;
        fail(E_NOTIMPL)
    }
    fn DeleteInputStream(&self, _id: u32) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn AddInputStreams(&self, _count: u32, _ids: *const u32) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetInputAvailableType(&self, id: u32, index: u32) -> Result<IMFMediaType> {
        only(id)?;
        let kinds = lock(&self.state).work.inputs();
        kinds
            .get(index as usize)
            .cloned()
            .ok_or(Error::from_hresult(MF_E_NO_MORE_TYPES))
    }
    fn GetOutputAvailableType(&self, id: u32, index: u32) -> Result<IMFMediaType> {
        only(id)?;
        let state = lock(&self.state);
        if state.input.is_none() {
            return fail(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        let kinds = state.work.outputs();
        kinds
            .get(index as usize)
            .cloned()
            .ok_or(Error::from_hresult(MF_E_NO_MORE_TYPES))
    }
    fn SetInputType(&self, id: u32, kind: Ref<IMFMediaType>, flags: u32) -> Result<()> {
        only(id)?;
        let mut state = lock(&self.state);
        let is_test = flags & IS_TEST != 0;
        state.work.set_input(kind.as_ref(), is_test)?;
        if !is_test {
            state.input = kind.as_ref().map(types::copy).transpose()?;
            // The output depends on it.
            let still_fits = state.output.as_ref().is_some_and(|output| {
                let kinds = state.work.outputs();
                kinds.iter().any(|kind| types::fits(output, kind))
            });
            if !still_fits {
                state.output = None;
            }
        }
        Ok(())
    }
    fn SetOutputType(&self, id: u32, kind: Ref<IMFMediaType>, flags: u32) -> Result<()> {
        only(id)?;
        let mut state = lock(&self.state);
        if state.input.is_none() && kind.as_ref().is_some() {
            return fail(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        let is_test = flags & IS_TEST != 0;
        state.work.set_output(kind.as_ref(), is_test)?;
        if !is_test {
            state.output = kind.as_ref().map(types::copy).transpose()?;
        }
        Ok(())
    }
    fn GetInputCurrentType(&self, id: u32) -> Result<IMFMediaType> {
        only(id)?;
        let state = lock(&self.state);
        types::copy(
            state
                .input
                .as_ref()
                .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?,
        )
    }
    fn GetOutputCurrentType(&self, id: u32) -> Result<IMFMediaType> {
        only(id)?;
        let state = lock(&self.state);
        types::copy(
            state
                .output
                .as_ref()
                .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?,
        )
    }
    fn GetInputStatus(&self, id: u32) -> Result<u32> {
        only(id)?;
        let state = lock(&self.state);
        Ok(if state.work.is_ready() {
            0
        } else {
            MFT_INPUT_STATUS_ACCEPT_DATA.0 as u32
        })
    }
    fn GetOutputStatus(&self) -> Result<u32> {
        let state = lock(&self.state);
        Ok(if state.work.is_ready() {
            MFT_OUTPUT_STATUS_SAMPLE_READY.0 as u32
        } else {
            0
        })
    }
    fn SetOutputBounds(&self, _lower: i64, _upper: i64) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn ProcessEvent(&self, _id: u32, _event: Ref<IMFMediaEvent>) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn ProcessMessage(&self, message: MFT_MESSAGE_TYPE, _parameter: usize) -> Result<()> {
        let mut state = lock(&self.state);
        match message {
            MFT_MESSAGE_COMMAND_FLUSH => state.work.forget(),
            MFT_MESSAGE_COMMAND_DRAIN => state.work.finish(),
            // The graphics card is not used.
            MFT_MESSAGE_SET_D3D_MANAGER => return fail(E_NOTIMPL),
            _ => {}
        }
        Ok(())
    }
    fn ProcessInput(&self, id: u32, sample: Ref<IMFSample>, _flags: u32) -> Result<()> {
        only(id)?;
        let mut state = lock(&self.state);
        if state.input.is_none() || state.output.is_none() {
            return fail(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        state.work.push(sample.ok()?)
    }
    fn ProcessOutput(
        &self,
        _flags: u32,
        count: u32,
        target: *mut MFT_OUTPUT_DATA_BUFFER,
        status: *mut u32,
    ) -> Result<()> {
        if count != 1 || target.is_null() {
            return fail(E_INVALIDARG);
        }
        // SAFETY: the caller guarantees the pointers.
        let target = unsafe {
            put(status, 0);
            &mut *target
        };
        only(target.dwStreamID)?;
        let mut state = lock(&self.state);
        if state.output.is_none() {
            return fail(MF_E_TRANSFORM_TYPE_NOT_SET);
        }
        let given = target.pSample.as_ref();
        match state.work.pull(given) {
            Ok(sample) => {
                if given.is_none() {
                    *target.pSample = Some(sample);
                }
                Ok(())
            }
            Err(error) => {
                if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    target.dwStatus |= MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32;
                    state.output = None;
                }
                Err(error)
            }
        }
    }
}

fn build(work: Box<dyn Work>, list: &[(GUID, Value)]) -> IMFTransform {
    let attributes = attributes::new();
    for (key, value) in list {
        let _ = attributes::set_in(&attributes, key, value);
    }
    let state = State {
        work,
        input: None,
        output: None,
    };
    Transform {
        state: Mutex::new(state),
        attributes,
        events: Default::default(),
    }
    .into()
}

// --- Decoders ---

/// The formats in which the decoded images are offered.
const IMAGES: [Format; 5] = [
    Format::Nv12,
    Format::Yv12,
    Format::I420,
    Format::Yuy2,
    Format::Rgb32,
];

struct VideoDecoder {
    codecs: &'static [Codec],
    decoder: Option<codecs::Decoder>,
    input: Option<IMFMediaType>,
    /// What comes out, once it is chosen.
    output: Option<Image>,
    size: [usize; 2],
    is_deep: bool,
    waiting: Option<crate::shared::Image>,
    is_live: bool,
}

// SAFETY: what is waiting belongs to the decoder, which goes with it.
unsafe impl Send for VideoDecoder {}

impl VideoDecoder {
    fn new(codecs: &'static [Codec]) -> Box<Self> {
        Box::new(Self {
            codecs,
            decoder: None,
            input: None,
            output: None,
            size: [0; 2],
            is_deep: false,
            waiting: None,
            is_live: false,
        })
    }

    fn image(&self, format: Format) -> Image {
        let input = self.input.as_ref();
        let pair = |key| input.and_then(|kind| attributes::pair(kind, key));
        let rotation = input.and_then(|kind| attributes::number(kind, &MF_MT_VIDEO_ROTATION));
        Image {
            format,
            width: self.size[0],
            height: self.size[1],
            rate: pair(&MF_MT_FRAME_RATE).unwrap_or([0; 2]),
            stride: None,
            rotation: rotation.unwrap_or(0),
            colors: input.map(types::colors_of).unwrap_or_default(),
        }
    }

    fn advance(&mut self) {
        if self.waiting.is_none() {
            self.waiting = self.decoder.as_mut().and_then(codecs::Decoder::image);
        }
    }
}

/// The names of the types that each codec goes by.
fn inputs_of(codecs: &[Codec], major: GUID) -> Vec<IMFMediaType> {
    let known = [
        MFVideoFormat_H264,
        MFVideoFormat_HEVC,
        MFVideoFormat_VP80,
        MFVideoFormat_VP90,
        MFVideoFormat_AV1,
        MFVideoFormat_MJPG,
        MFAudioFormat_AAC,
        MFAudioFormat_ADTS,
        MFAudioFormat_MP3,
        MFAudioFormat_MPEG,
        MFAudioFormat_FLAC,
        MFAudioFormat_ALAC,
        MFAudioFormat_Opus,
        MFAudioFormat_Vorbis,
        format_guid(6),
        format_guid(7),
        format_guid(2),
        format_guid(0x11),
    ];
    let own = known
        .into_iter()
        .filter(|id| codecs.contains(&types::codec_of(id)));
    own.map(|id| {
        types::from_list(&[
            (MF_MT_MAJOR_TYPE, Value::Guid(major)),
            (MF_MT_SUBTYPE, Value::Guid(id)),
        ])
    })
    .collect()
}

impl Work for VideoDecoder {
    fn inputs(&self) -> Vec<IMFMediaType> {
        inputs_of(self.codecs, MFMediaType_Video)
    }

    fn outputs(&self) -> Vec<IMFMediaType> {
        if self.size.contains(&0) {
            return Vec::new();
        }
        let deep = self.is_deep.then_some(Format::P010);
        let formats = deep.into_iter().chain(IMAGES);
        formats.map(|format| self.image(format).to_type()).collect()
    }

    fn set_input(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let Some(kind) = kind else {
            self.decoder = None;
            self.input = None;
            return Ok(());
        };
        let (track, config) = types::to_track(kind)?;
        if !self.codecs.contains(&track.codec) || !track.is_video {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        if is_test {
            return Ok(());
        }
        // The same one again does not lose what was half done.
        let is_same = self.input.as_ref().is_some_and(|input| {
            types::to_track(input).is_ok_and(|(old, was)| {
                was == config && [old.width, old.height] == [track.width, track.height]
            })
        });
        if self.decoder.is_none() || !is_same {
            self.waiting = None;
            self.decoder = Some(codecs::Decoder::open(&track, &config, self.is_live)?);
        }
        self.size = [track.width as usize, track.height as usize];
        self.is_deep = false;
        self.input = Some(types::copy(kind)?);
        Ok(())
    }

    fn set_output(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let Some(kind) = kind else {
            self.output = None;
            return Ok(());
        };
        let mut image = Image::read(kind)?;
        let is_known = IMAGES.contains(&image.format) || image.format == Format::P010;
        if !is_known || [image.width, image.height] != self.size {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        image.stride = image.stride.filter(|stride| *stride != 0);
        if !is_test {
            self.output = Some(image);
        }
        Ok(())
    }

    fn push(&mut self, sample: &IMFSample) -> Result<()> {
        self.advance();
        if self.waiting.is_some() {
            return fail(MF_E_NOTACCEPTING);
        }
        let data = buffers::data_of(sample)?;
        let decoder = self
            .decoder
            .as_mut()
            .ok_or(Error::from_hresult(E_UNEXPECTED))?;
        // A broken piece is skipped, as on Windows: the next complete image fixes it.
        decoder.push(&data, buffers::time_of(sample));
        Ok(())
    }

    fn pull(&mut self, target: Option<&IMFSample>) -> Result<IMFSample> {
        self.advance();
        let Some(image) = self.waiting else {
            return fail(MF_E_TRANSFORM_NEED_MORE_INPUT);
        };
        let output = self
            .output
            .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?;
        let size = [image.width as usize, image.height as usize];
        let is_new_depth = image.is_deep && !self.is_deep;
        if size != self.size || is_new_depth && output.format != Format::P010 {
            // The one that asks for the types again sees how it really is.
            let has_new_size = size != self.size;
            (self.size, self.is_deep) = (size, image.is_deep);
            if has_new_size {
                return fail(MF_E_TRANSFORM_STREAM_CHANGE);
            }
        }
        self.waiting = None;
        let format = if image.is_deep {
            Format::P010
        } else {
            Format::Nv12
        };
        // SAFETY: it lasts until something else is asked of the decoder.
        let data = unsafe { slice(image.data, image.length) };
        let source = Surface::new(format, size[0], size[1], data);
        let source = source.ok_or(Error::from_hresult(E_UNEXPECTED))?;
        // The type that the program asks for may not say them.
        let colors = self
            .input
            .as_ref()
            .map(types::colors_of)
            .unwrap_or_default();
        let sample = deliver(target, &output, |surface| {
            // SAFETY: both images are all there.
            unsafe { pixels::convert(&source, surface, [colors; 2]) };
        })?;
        // SAFETY: calls to an object.
        unsafe {
            sample.SetSampleTime(image.time)?;
            if output.duration() > 0 {
                sample.SetSampleDuration(output.duration())?;
            }
        }
        Ok(sample)
    }

    fn finish(&mut self) {
        // The image that is waiting stays: the decoder only gives up its memory when it is asked for
        // the next one or it gets more data.
        self.advance();
        if let Some(decoder) = &mut self.decoder {
            decoder.finish();
        }
    }

    fn forget(&mut self) {
        self.waiting = None;
        if let Some(decoder) = &mut self.decoder {
            decoder.forget();
        }
    }

    fn size(&self) -> usize {
        let format = if self.is_deep {
            Format::P010
        } else {
            Format::Nv12
        };
        self.output
            .map_or(format.size(self.size[0], self.size[1]), |output| {
                output.size()
            })
    }

    fn is_ready(&self) -> bool {
        self.waiting.is_some()
    }
}

/// Fills in the sample of whoever asks, or a new one.
fn deliver(
    target: Option<&IMFSample>,
    image: &Image,
    work: impl FnOnce(&Surface),
) -> Result<IMFSample> {
    let size = [image.width, image.height];
    let (sample, buffer) = match target {
        Some(sample) => {
            // SAFETY: a call to an object.
            let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
            (sample.clone(), buffer)
        }
        None => {
            let goes_up = image.stride.is_some_and(|stride| stride < 0);
            let buffer = match goes_up {
                true => buffers::memory(image.size(), 64)?,
                false => buffers::flat(size[0], size[1], image.format, false)?,
            };
            let sample = buffers::sample();
            // SAFETY: the same.
            unsafe { sample.AddBuffer(&buffer)? };
            (sample, buffer)
        }
    };
    buffers::with_surface(&buffer, image.format, size, image.stride, work)?;
    // SAFETY: the same.
    unsafe {
        let _ = buffer.SetCurrentLength(image.size() as u32);
        sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
    }
    Ok(sample)
}

struct SoundDecoder {
    codecs: &'static [Codec],
    decoder: Option<codecs::Decoder>,
    input: Option<IMFMediaType>,
    /// What the decoder gives.
    native: Sound,
    output: Option<Sound>,
    mixer: Option<Mixer>,
    ready: Option<(i64, Vec<u8>)>,
}

impl SoundDecoder {
    fn new(codecs: &'static [Codec]) -> Box<Self> {
        let native = Sound {
            is_float: true,
            bits: 32,
            channels: 2,
            rate: 48_000,
            mask: 0,
        };
        Box::new(Self {
            codecs,
            decoder: None,
            input: None,
            native,
            output: None,
            mixer: None,
            ready: None,
        })
    }
}

impl Work for SoundDecoder {
    fn inputs(&self) -> Vec<IMFMediaType> {
        inputs_of(self.codecs, MFMediaType_Audio)
    }

    fn outputs(&self) -> Vec<IMFMediaType> {
        let whole = Sound {
            is_float: false,
            bits: 16,
            ..self.native
        };
        let mut kinds = vec![whole, self.native];
        if self.native.channels > 2 {
            kinds.push(Sound {
                channels: 2,
                mask: 0,
                ..whole
            });
            kinds.push(Sound {
                channels: 2,
                mask: 0,
                ..self.native
            });
        }
        kinds.into_iter().map(Sound::to_type).collect()
    }

    fn set_input(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let Some(kind) = kind else {
            self.decoder = None;
            self.input = None;
            return Ok(());
        };
        let (track, config) = types::to_track(kind)?;
        if !self.codecs.contains(&track.codec) || track.is_video {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        if track.sample_rate == 0 || track.channels == 0 {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        if is_test {
            return Ok(());
        }
        self.decoder = Some(codecs::Decoder::open(&track, &config, false)?);
        self.native.channels = track.channels;
        self.native.rate = track.sample_rate;
        self.input = Some(types::copy(kind)?);
        self.mixer = None;
        Ok(())
    }

    fn set_output(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let Some(kind) = kind else {
            self.output = None;
            return Ok(());
        };
        let sound = Sound::read(kind)?;
        if sound.rate != self.native.rate || sound.channels > 8 {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        if !is_test {
            self.output = Some(sound);
            self.mixer = None;
        }
        Ok(())
    }

    fn push(&mut self, sample: &IMFSample) -> Result<()> {
        if self.ready.is_some() {
            return fail(MF_E_NOTACCEPTING);
        }
        let data = buffers::data_of(sample)?;
        let decoder = self
            .decoder
            .as_mut()
            .ok_or(Error::from_hresult(E_UNEXPECTED))?;
        decoder.push(&data, buffers::time_of(sample));
        let Some(sound) = decoder.sound() else {
            return Ok(());
        };
        let output = self
            .output
            .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?;
        let from = Sound {
            channels: sound.channels,
            rate: sound.sample_rate,
            ..self.native
        };
        // The type may not have said it well: it comes out as was agreed.
        if self.mixer.as_ref().is_none_or(|mixer| mixer.from != from) {
            self.mixer = Some(Mixer::new(from, output, 1.0));
        }
        let Some(mixer) = &mut self.mixer else {
            return Ok(());
        };
        // SAFETY: it lasts until something else is asked of the decoder.
        let samples = unsafe { slice(sound.data, sound.frames * sound.channels as usize) };
        let samples = mixer.mix_floats(samples);
        let mut data = Vec::with_capacity(samples.len() * output.bits as usize / 8);
        from_floats(&samples, &output, &mut data);
        if !data.is_empty() {
            self.ready = Some((sound.time, data));
        }
        Ok(())
    }

    fn pull(&mut self, target: Option<&IMFSample>) -> Result<IMFSample> {
        let output = self
            .output
            .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?;
        let Some((time, data)) = self.ready.take() else {
            return fail(MF_E_TRANSFORM_NEED_MORE_INPUT);
        };
        deliver_sound(target, &output, time, data)
    }

    fn finish(&mut self) {}

    fn forget(&mut self) {
        self.ready = None;
        if let Some(decoder) = &mut self.decoder {
            decoder.forget();
        }
        if let Some(mixer) = &mut self.mixer {
            mixer.forget();
        }
    }

    fn size(&self) -> usize {
        /// The longest pieces, those of FLAC.
        const LONGEST: usize = 8192;
        self.output.unwrap_or(self.native).block() * LONGEST
    }

    fn is_ready(&self) -> bool {
        self.ready.is_some()
    }
}

fn deliver_sound(
    target: Option<&IMFSample>,
    sound: &Sound,
    time: i64,
    data: Vec<u8>,
) -> Result<IMFSample> {
    let sample = match target {
        Some(sample) => {
            // SAFETY: a call to an object.
            let buffer = unsafe { sample.ConvertToContiguousBuffer()? };
            let mut fits = true;
            buffers::write(&buffer, |target| {
                fits = target.len() >= data.len();
                let length = if fits { data.len() } else { 0 };
                target[..length].copy_from_slice(&data[..length]);
                length
            })?;
            if !fits {
                return fail(MF_E_BUFFERTOOSMALL);
            }
            sample.clone()
        }
        None => {
            let sample = buffers::sample();
            // SAFETY: the same.
            unsafe { sample.AddBuffer(&buffers::filled(&data)?)? };
            sample
        }
    };
    let frames = (data.len() / sound.block()) as i64;
    // SAFETY: the same.
    unsafe {
        sample.SetSampleTime(time)?;
        sample.SetSampleDuration(frames * SECOND / sound.rate as i64)?;
        sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
    }
    Ok(sample)
}

// --- Images and sound without compression ---

/// Changes the format and the size of images.
#[derive(Default)]
struct Converter {
    input: Option<Image>,
    output: Option<Image>,
    waiting: Option<IMFSample>,
}

fn image_types(like: Option<Image>) -> Vec<IMFMediaType> {
    let kind = |format: Format| match like {
        Some(image) => Image {
            format,
            stride: None,
            ..image
        }
        .to_type(),
        None => types::from_list(&[
            (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Video)),
            (MF_MT_SUBTYPE, Value::Guid(format.guid())),
        ]),
    };
    Format::ALL.into_iter().map(kind).collect()
}

impl Work for Converter {
    fn inputs(&self) -> Vec<IMFMediaType> {
        image_types(None)
    }
    fn outputs(&self) -> Vec<IMFMediaType> {
        image_types(self.input)
    }
    fn set_input(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let image = kind.map(Image::read).transpose()?;
        if !is_test {
            self.input = image;
        }
        Ok(())
    }
    fn set_output(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let image = kind.map(Image::read).transpose()?;
        if !is_test {
            self.output = image;
        }
        Ok(())
    }
    fn push(&mut self, sample: &IMFSample) -> Result<()> {
        if self.waiting.is_some() {
            return fail(MF_E_NOTACCEPTING);
        }
        self.waiting = Some(sample.clone());
        Ok(())
    }
    fn pull(&mut self, target: Option<&IMFSample>) -> Result<IMFSample> {
        let (Some(input), Some(output)) = (self.input, self.output) else {
            return fail(MF_E_TRANSFORM_TYPE_NOT_SET);
        };
        let Some(source) = self.waiting.take() else {
            return fail(MF_E_TRANSFORM_NEED_MORE_INPUT);
        };
        // SAFETY: calls to objects.
        let buffer = unsafe { source.ConvertToContiguousBuffer()? };
        let size = [input.width, input.height];
        let sample = buffers::with_surface(&buffer, input.format, size, input.stride, |from| {
            deliver(target, &output, |to| {
                // SAFETY: both are all there.
                unsafe { pixels::convert(from, to, [input.colors, output.colors]) }
            })
        })??;
        // SAFETY: the same.
        unsafe {
            if let Ok(time) = source.GetSampleTime() {
                sample.SetSampleTime(time)?;
            }
            if let Ok(duration) = source.GetSampleDuration() {
                sample.SetSampleDuration(duration)?;
            }
        }
        Ok(sample)
    }
    fn finish(&mut self) {}
    fn forget(&mut self) {
        self.waiting = None;
    }
    fn size(&self) -> usize {
        self.output.map_or(0, |output| output.size())
    }
    fn is_ready(&self) -> bool {
        self.waiting.is_some()
    }
}

/// Changes the format, the frequency and the channels of the sound.
#[derive(Default)]
struct Resampler {
    input: Option<Sound>,
    output: Option<Sound>,
    mixer: Option<Mixer>,
    ready: Option<(i64, Vec<u8>)>,
    /// When what comes out next goes.
    next: Option<i64>,
}

impl Resampler {
    fn renew(&mut self) {
        self.mixer = match (self.input, self.output) {
            (Some(input), Some(output)) => Some(Mixer::new(input, output, 1.0)),
            _ => None,
        };
        self.next = None;
    }

    fn keep(&mut self, data: Vec<u8>) {
        let (Some(output), Some(time)) = (self.output, self.next) else {
            return;
        };
        if !data.is_empty() {
            let frames = (data.len() / output.block()) as i64;
            self.next = Some(time + frames * SECOND / output.rate as i64);
            match &mut self.ready {
                Some((_, ready)) => ready.extend(data),
                None => self.ready = Some((time, data)),
            }
        }
    }
}

impl Work for Resampler {
    fn inputs(&self) -> Vec<IMFMediaType> {
        [MFAudioFormat_PCM, MFAudioFormat_Float]
            .into_iter()
            .map(|id| {
                types::from_list(&[
                    (MF_MT_MAJOR_TYPE, Value::Guid(MFMediaType_Audio)),
                    (MF_MT_SUBTYPE, Value::Guid(id)),
                ])
            })
            .collect()
    }
    fn outputs(&self) -> Vec<IMFMediaType> {
        let Some(input) = self.input else {
            return Vec::new();
        };
        let mut kinds = Vec::new();
        for channels in [input.channels, 2, 1] {
            for (is_float, bits) in [(true, 32), (false, 16)] {
                let mask = if channels == input.channels {
                    input.mask
                } else {
                    0
                };
                let sound = Sound {
                    is_float,
                    bits,
                    channels,
                    mask,
                    ..input
                };
                if !kinds.contains(&sound) {
                    kinds.push(sound);
                }
            }
        }
        kinds.into_iter().map(Sound::to_type).collect()
    }
    fn set_input(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let sound = kind.map(Sound::read).transpose()?;
        if !is_test {
            self.input = sound;
            self.renew();
        }
        Ok(())
    }
    fn set_output(&mut self, kind: Option<&IMFMediaType>, is_test: bool) -> Result<()> {
        let sound = kind.map(Sound::read).transpose()?;
        if !is_test {
            self.output = sound;
            self.renew();
        }
        Ok(())
    }
    fn push(&mut self, sample: &IMFSample) -> Result<()> {
        if self.ready.is_some() {
            return fail(MF_E_NOTACCEPTING);
        }
        let data = buffers::data_of(sample)?;
        self.next.get_or_insert(buffers::time_of(sample));
        let mixed = self.mixer.as_mut().map(|mixer| mixer.mix(&data));
        self.keep(mixed.unwrap_or_default());
        Ok(())
    }
    fn pull(&mut self, target: Option<&IMFSample>) -> Result<IMFSample> {
        let output = self
            .output
            .ok_or(Error::from_hresult(MF_E_TRANSFORM_TYPE_NOT_SET))?;
        let Some((time, mut data)) = self.ready.take() else {
            return fail(MF_E_TRANSFORM_NEED_MORE_INPUT);
        };
        // The buffer may be of any size: what does not fit stays for the next one.
        if let Some(sample) = target {
            // SAFETY: calls to an object.
            let room = unsafe { sample.ConvertToContiguousBuffer()?.GetMaxLength()? } as usize;
            let room = room / output.block() * output.block();
            if room == 0 {
                self.ready = Some((time, data));
                return fail(MF_E_BUFFERTOOSMALL);
            }
            if room < data.len() {
                let rest = data.split_off(room);
                let frames = (room / output.block()) as i64;
                self.ready = Some((time + frames * SECOND / output.rate as i64, rest));
            }
        }
        deliver_sound(target, &output, time, data)
    }
    fn finish(&mut self) {
        let (Some(mixer), Some(output)) = (&mut self.mixer, self.output) else {
            return;
        };
        let mut data = Vec::new();
        from_floats(&mixer.finish(), &output, &mut data);
        self.keep(data);
        self.next = None;
    }
    fn forget(&mut self) {
        self.ready = None;
        self.renew();
    }
    fn size(&self) -> usize {
        // It says how much there would be for a second.
        self.output
            .map_or(0, |output| output.block() * output.rate as usize)
    }
    fn is_ready(&self) -> bool {
        self.ready.is_some()
    }
}

// --- Which ones there are ---

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Video,
    Sound,
    Converter,
    Resampler,
}

/// Each class: its GUID, what it is, its name and what it decodes.
type Class = (GUID, Kind, &'static str, &'static [Codec]);

const fn class(id: u128) -> GUID {
    GUID::from_u128(id)
}

const CLASSES: [Class; 19] = [
    (
        class(0x62CE7E72_4C71_4D20_B15D_452831A87D9D),
        Kind::Video,
        "H264 Video Decoder",
        &[Codec::H264],
    ),
    (
        class(0x420A51A3_D605_430C_B4FC_45274FA6C562),
        Kind::Video,
        "HEVC Video Decoder",
        &[Codec::Hevc],
    ),
    (
        class(0xE3AAF548_C9A4_4C6E_234D_5ADA374B0000),
        Kind::Video,
        "VP9 Video Decoder",
        &[Codec::Vp9, Codec::Vp8],
    ),
    (
        class(0x5D1A1F2B_9C5E_4B0E_8F1D_6D692D6F7301),
        Kind::Video,
        "AV1 Video Decoder",
        &[Codec::Av1],
    ),
    (
        class(0xCB17E772_E1CC_4633_8450_5617AF577905),
        Kind::Video,
        "MJPEG Video Decoder",
        &[Codec::Jpeg],
    ),
    (
        class(0x32D186A7_218F_4C75_8876_DD77273A8999),
        Kind::Sound,
        "AAC Audio Decoder",
        &[Codec::Aac],
    ),
    (
        class(0xBBEEA841_0A63_4F52_A7AB_A9B3A84ED38A),
        Kind::Sound,
        "MP3 Audio Decoder",
        &[Codec::Mp3],
    ),
    (
        class(0x70707B39_B2CA_4015_ABEA_F8447D22D88B),
        Kind::Sound,
        "MPEG Audio Decoder",
        &[Codec::Mpeg],
    ),
    (
        class(0x6B0B3E6B_A2C5_4514_8055_AFE8A95242D9),
        Kind::Sound,
        "FLAC Audio Decoder",
        &[Codec::Flac],
    ),
    (
        class(0xC0CD7D12_31FC_4BBC_B363_7322EE3E1879),
        Kind::Sound,
        "ALAC Audio Decoder",
        &[Codec::Alac],
    ),
    (
        class(0x63E17C10_2D43_4C42_8FE3_8D8B63E46A6A),
        Kind::Sound,
        "Opus Audio Decoder",
        &[Codec::Opus],
    ),
    (
        class(0x5D1A1F2B_9C5E_4B0E_8F1D_6D692D6F7302),
        Kind::Sound,
        "Vorbis Audio Decoder",
        &[Codec::Vorbis],
    ),
    (
        class(0x92B66080_5E2D_449E_90C4_C41F268E5514),
        Kind::Sound,
        "A-law/u-law Audio Decoder",
        &[Codec::ALaw, Codec::MuLaw],
    ),
    (
        class(0xCA34FE0A_5722_43AD_AF23_05F7650257DD),
        Kind::Sound,
        "ADPCM Audio Decoder",
        &[Codec::MsAdpcm, Codec::ImaAdpcm],
    ),
    (
        class(0x88753B26_5B24_49BD_B2E7_0C445C78C982),
        Kind::Converter,
        "Video Processor",
        &[],
    ),
    (
        class(0x98230571_0087_4204_B020_3282538E57D3),
        Kind::Converter,
        "Color Converter",
        &[],
    ),
    (
        class(0xD3EC8B8B_7728_4FD8_9FE0_7B67D19F73A3),
        Kind::Converter,
        "Resizer",
        &[],
    ),
    (
        class(0xF447B69E_1884_4A7E_8055_346F74D6EDB3),
        Kind::Resampler,
        "Resampler",
        &[],
    ),
    (
        class(0x5D1A1F2B_9C5E_4B0E_8F1D_6D692D6F7303),
        Kind::Resampler,
        "Audio Converter",
        &[],
    ),
];

fn make(kind: Kind, codecs: &'static [Codec]) -> IMFTransform {
    match kind {
        Kind::Video => build(VideoDecoder::new(codecs), &[]),
        Kind::Sound => build(SoundDecoder::new(codecs), &[]),
        Kind::Converter => build(Box::new(Converter::default()), &[]),
        Kind::Resampler => build(Box::new(Resampler::default()), &[]),
    }
}

pub fn create(id: &GUID) -> Option<IMFTransform> {
    let class = CLASSES.iter().find(|class| class.0 == *id)?;
    Some(make(class.1, class.3))
}

pub fn converter() -> IMFTransform {
    build(Box::new(Converter::default()), &[])
}

pub fn resampler() -> IMFTransform {
    build(Box::new(Resampler::default()), &[])
}

/// Those that the program has added for itself.
struct Local {
    factory: Option<Free<windows::Win32::System::Com::IClassFactory>>,
    class: Option<GUID>,
    category: GUID,
    name: String,
    inputs: Vec<MFT_REGISTER_TYPE_INFO>,
    outputs: Vec<MFT_REGISTER_TYPE_INFO>,
}

static LOCAL: Mutex<Vec<Local>> = Mutex::new(Vec::new());

/// Something with which to decode a type: first, what the program has added.
pub fn decoder_for(kind: &IMFMediaType) -> Result<IMFTransform> {
    let major = attributes::id(kind, &MF_MT_MAJOR_TYPE).unwrap_or_default();
    let sub = attributes::id(kind, &MF_MT_SUBTYPE).unwrap_or_default();
    let category = match major {
        MFMediaType_Video => MFT_CATEGORY_VIDEO_DECODER,
        _ => MFT_CATEGORY_AUDIO_DECODER,
    };
    let wanted = MFT_REGISTER_TYPE_INFO {
        guidMajorType: major,
        guidSubtype: sub,
    };
    let own = activates(category, Some(wanted), None);
    for activate in own {
        // SAFETY: calls to objects.
        let transform = unsafe { activate.ActivateObject::<IMFTransform>() };
        if let Ok(transform) = transform
            && unsafe { transform.SetInputType(0, kind, 0) }.is_ok()
        {
            return Ok(transform);
        }
    }
    fail(MF_E_TOPO_CODEC_NOT_FOUND)
}

/// What makes an object when it is needed.
#[implement(IMFActivate)]
pub struct Activate {
    store: Store,
    make: Box<dyn Fn(&Store) -> Result<IUnknown>>,
    made: Mutex<Option<IUnknown>>,
}

has_attributes! { Activate_Impl }

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, id: *const GUID, target: *mut *mut c_void) -> Result<()> {
        let mut made = lock(&self.made);
        let object = match &*made {
            Some(object) => object.clone(),
            None => made.insert((self.make)(&self.store)?).clone(),
        };
        drop(made);
        // SAFETY: the caller guarantees the pointers.
        unsafe { give_as(target, &object, id) }
    }
    fn ShutdownObject(&self) -> Result<()> {
        let made = lock(&self.made).take();
        if let Some(made) = made {
            // SAFETY: calls to objects.
            unsafe {
                if let Ok(sink) = made.cast::<IMFMediaSink>() {
                    let _ = sink.Shutdown();
                } else if let Ok(object) = made.cast::<IMFShutdown>() {
                    let _ = object.Shutdown();
                }
            }
        }
        Ok(())
    }
    fn DetachObject(&self) -> Result<()> {
        lock(&self.made).take();
        Ok(())
    }
}

pub fn activate(
    list: Vec<(GUID, Value)>,
    make: impl Fn(&Store) -> Result<IUnknown> + 'static,
) -> IMFActivate {
    let store = Store::default();
    list.into_iter()
        .for_each(|(key, value)| store.set(key, value));
    Activate {
        store,
        make: Box::new(make),
        made: Mutex::default(),
    }
    .into()
}

fn categories(kind: Kind) -> &'static [GUID] {
    match kind {
        Kind::Video => &[MFT_CATEGORY_VIDEO_DECODER],
        Kind::Sound => &[MFT_CATEGORY_AUDIO_DECODER],
        Kind::Converter => &[MFT_CATEGORY_VIDEO_PROCESSOR, MFT_CATEGORY_VIDEO_EFFECT],
        Kind::Resampler => &[MFT_CATEGORY_AUDIO_EFFECT],
    }
}

/// The types that a class takes and gives.
fn registered(kind: Kind, codecs: &[Codec]) -> [Vec<MFT_REGISTER_TYPE_INFO>; 2] {
    let list = |major: GUID, subs: Vec<GUID>| -> Vec<MFT_REGISTER_TYPE_INFO> {
        let info = |guidSubtype| MFT_REGISTER_TYPE_INFO {
            guidMajorType: major,
            guidSubtype,
        };
        subs.into_iter().map(info).collect()
    };
    let inputs = |major| -> Vec<GUID> {
        let kinds = inputs_of(codecs, major);
        kinds
            .iter()
            .filter_map(|kind| attributes::id(kind, &MF_MT_SUBTYPE))
            .collect()
    };
    let images = || Format::ALL.map(Format::guid).to_vec();
    let sounds = vec![MFAudioFormat_PCM, MFAudioFormat_Float];
    let (video, audio) = (MFMediaType_Video, MFMediaType_Audio);
    match kind {
        Kind::Video => {
            let outputs = IMAGES
                .iter()
                .chain(&[Format::P010])
                .map(|format| format.guid());
            [list(video, inputs(video)), list(video, outputs.collect())]
        }
        Kind::Sound => [list(audio, inputs(audio)), list(audio, sounds)],
        Kind::Converter => [list(video, images()), list(video, images())],
        Kind::Resampler => [list(audio, sounds.clone()), list(audio, sounds)],
    }
}

fn is_wanted(wanted: Option<MFT_REGISTER_TYPE_INFO>, own: &[MFT_REGISTER_TYPE_INFO]) -> bool {
    wanted.is_none_or(|wanted| {
        own.is_empty()
            || own.iter().any(|own| {
                own.guidMajorType == wanted.guidMajorType && own.guidSubtype == wanted.guidSubtype
            })
    })
}

fn activates(
    category: GUID,
    input: Option<MFT_REGISTER_TYPE_INFO>,
    output: Option<MFT_REGISTER_TYPE_INFO>,
) -> Vec<IMFActivate> {
    let mut found = Vec::new();
    let describe = |class: GUID, name: &str, types: [&[MFT_REGISTER_TYPE_INFO]; 2]| {
        let blob = |types: &[MFT_REGISTER_TYPE_INFO]| {
            // SAFETY: they are GUIDs, one after another.
            unsafe { slice(types.as_ptr().cast::<u8>(), size_of_val(types)).to_vec() }
        };
        vec![
            (MFT_TRANSFORM_CLSID_Attribute, Value::Guid(class)),
            (MF_TRANSFORM_CATEGORY_Attribute, Value::Guid(category)),
            (
                MF_TRANSFORM_FLAGS_Attribute,
                Value::U32(MFT_ENUM_FLAG_SYNCMFT.0 as u32),
            ),
            (
                MFT_FRIENDLY_NAME_Attribute,
                Value::Text(name.encode_utf16().collect()),
            ),
            (MFT_INPUT_TYPES_Attributes, Value::Blob(blob(types[0]))),
            (MFT_OUTPUT_TYPES_Attributes, Value::Blob(blob(types[1]))),
        ]
    };
    for local in lock(&LOCAL)
        .iter()
        .filter(|local| local.category == category)
    {
        if !is_wanted(input, &local.inputs) || !is_wanted(output, &local.outputs) {
            continue;
        }
        let id = local.class.unwrap_or_default();
        let list = describe(id, &local.name, [&local.inputs, &local.outputs]);
        let factory = local.factory.clone();
        found.push(activate(list, move |_| match &factory {
            // SAFETY: a call to an object of the program.
            Some(factory) => unsafe { factory.0.CreateInstance(None) },
            None => create_class(&id),
        }));
    }
    for &(id, kind, name, codecs) in &CLASSES {
        let [inputs, outputs] = registered(kind, codecs);
        let is_own = categories(kind).contains(&category);
        if is_own && is_wanted(input, &inputs) && is_wanted(output, &outputs) {
            let list = describe(id, name, [&inputs, &outputs]);
            found.push(activate(list, move |_| make(kind, codecs).cast()));
        }
    }
    found
}

fn create_class(id: &GUID) -> Result<IUnknown> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    if let Some(own) = create(id) {
        return own.cast();
    }
    // SAFETY: a call to COM.
    unsafe { CoCreateInstance(id, None, CLSCTX_INPROC_SERVER) }
}

// --- The functions of the DLL ---

const ASYNC: u32 = 2;
const HARDWARE: u32 = 4;
const SYNC: u32 = 1;

fn give_list<T: Copy>(list: Vec<T>, target: *mut *mut T, count: *mut u32) -> Result<()> {
    if target.is_null() || count.is_null() {
        return fail(E_POINTER);
    }
    // SAFETY: they are not null.
    unsafe {
        *count = list.len() as u32;
        *target = if list.is_empty() {
            std::ptr::null_mut()
        } else {
            allocate(&list)?
        };
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTEnumEx(
    category: GUID,
    flags: u32,
    input: *const MFT_REGISTER_TYPE_INFO,
    output: *const MFT_REGISTER_TYPE_INFO,
    target: *mut *mut *mut c_void,
    count: *mut u32,
) -> HRESULT {
    guard(|| {
        let (input, output) = unsafe { (input.as_ref().copied(), output.as_ref().copied()) };
        // There are none that use the card nor that work on their own.
        let only_others = flags & SYNC == 0 && flags & (ASYNC | HARDWARE) != 0;
        let found = match only_others {
            true => Vec::new(),
            false => activates(category, input, output),
        };
        let found = found.into_iter().map(IMFActivate::into_raw).collect();
        give_list(found, target, count)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTEnum2(
    category: GUID,
    flags: u32,
    input: *const MFT_REGISTER_TYPE_INFO,
    output: *const MFT_REGISTER_TYPE_INFO,
    _attributes: *mut c_void,
    target: *mut *mut *mut c_void,
    count: *mut u32,
) -> HRESULT {
    unsafe { MFTEnumEx(category, flags, input, output, target, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTEnum(
    category: GUID,
    _flags: u32,
    input: *const MFT_REGISTER_TYPE_INFO,
    output: *const MFT_REGISTER_TYPE_INFO,
    _attributes: *mut c_void,
    target: *mut *mut GUID,
    count: *mut u32,
) -> HRESULT {
    guard(|| {
        let (input, output) = unsafe { (input.as_ref().copied(), output.as_ref().copied()) };
        let found = activates(category, input, output);
        let ids = found
            .iter()
            .filter_map(|found| attributes::id(found, &MFT_TRANSFORM_CLSID_Attribute))
            .collect();
        give_list(ids, target, count)
    })
}

unsafe fn info(data: *const MFT_REGISTER_TYPE_INFO, count: u32) -> Vec<MFT_REGISTER_TYPE_INFO> {
    unsafe { slice(data, count as usize).to_vec() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTRegisterLocal(
    factory: Ref<windows::Win32::System::Com::IClassFactory>,
    category: *const GUID,
    name: PCWSTR,
    _flags: u32,
    inputs: u32,
    input: *const MFT_REGISTER_TYPE_INFO,
    outputs: u32,
    output: *const MFT_REGISTER_TYPE_INFO,
) -> HRESULT {
    guard(|| unsafe {
        lock(&LOCAL).push(Local {
            factory: Some(Free(factory.ok()?.clone())),
            class: None,
            category: *category,
            name: text(name),
            inputs: info(input, inputs),
            outputs: info(output, outputs),
        });
        Ok(())
    })
}

unsafe fn text(name: PCWSTR) -> String {
    if name.is_null() {
        String::new()
    } else {
        unsafe { name.to_string().unwrap_or_default() }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTRegisterLocalByCLSID(
    class: *const GUID,
    category: *const GUID,
    name: PCWSTR,
    _flags: u32,
    inputs: u32,
    input: *const MFT_REGISTER_TYPE_INFO,
    outputs: u32,
    output: *const MFT_REGISTER_TYPE_INFO,
) -> HRESULT {
    guard(|| unsafe {
        lock(&LOCAL).push(Local {
            factory: None,
            class: Some(*class),
            category: *category,
            name: text(name),
            inputs: info(input, inputs),
            outputs: info(output, outputs),
        });
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTUnregisterLocal(
    factory: Ref<windows::Win32::System::Com::IClassFactory>,
) -> HRESULT {
    let mut local = lock(&LOCAL);
    match factory.as_ref() {
        Some(factory) => {
            local.retain(|own| own.factory.as_ref().is_none_or(|own| own.0 != *factory));
        }
        None => local.clear(),
    }
    HRESULT(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTUnregisterLocalByCLSID(class: GUID) -> HRESULT {
    lock(&LOCAL).retain(|own| own.class != Some(class));
    HRESULT(0)
}

/// The name and the types of one of ours.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFTGetInfo(
    class: GUID,
    name: *mut PWSTR,
    input: *mut *mut MFT_REGISTER_TYPE_INFO,
    inputs: *mut u32,
    output: *mut *mut MFT_REGISTER_TYPE_INFO,
    outputs: *mut u32,
    attributes: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        let own = CLASSES.iter().find(|own| own.0 == class);
        let own = own.ok_or(Error::from_hresult(MF_E_NOT_FOUND))?;
        let [own_inputs, own_outputs] = registered(own.1, own.3);
        if !name.is_null() {
            *name = allocate_text(own.2)?;
        }
        if !input.is_null() {
            give_list(own_inputs, input, inputs)?;
        }
        if !output.is_null() {
            give_list(own_outputs, output, outputs)?;
        }
        if !attributes.is_null() {
            give(attributes, attributes::new())?;
        }
        Ok(())
    })
}
