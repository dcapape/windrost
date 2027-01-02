//! Files as Media Foundation sees them: a source, with its streams, and whoever opens them.

use crate::attributes::{self, Store, Value};
use crate::buffers;
use crate::codecs::Media;
use crate::common::*;
use crate::events::{Events, Payload};
use crate::shared::Track;
use crate::{has_attributes, has_events, stream, types, work};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::core::IUnknownImpl;

// --- What there is in a file ---

#[implement(IMFStreamDescriptor)]
struct StreamDescriptor {
    store: Store,
    id: u32,
    handler: IMFMediaTypeHandler,
}

has_attributes! { StreamDescriptor_Impl PresentationDescriptor_Impl }

impl IMFStreamDescriptor_Impl for StreamDescriptor_Impl {
    fn GetStreamIdentifier(&self) -> Result<u32> {
        Ok(self.id)
    }
    fn GetMediaTypeHandler(&self) -> Result<IMFMediaTypeHandler> {
        Ok(self.handler.clone())
    }
}

#[implement(IMFPresentationDescriptor)]
struct PresentationDescriptor {
    store: Store,
    streams: Vec<(IMFStreamDescriptor, AtomicBool)>,
}

impl PresentationDescriptor {
    fn select(&self, index: u32, is_wanted: bool) -> Result<()> {
        let stream = self.streams.get(index as usize);
        let stream = stream.ok_or(Error::from_hresult(E_INVALIDARG))?;
        stream.1.store(is_wanted, Relaxed);
        Ok(())
    }
}

impl IMFPresentationDescriptor_Impl for PresentationDescriptor_Impl {
    fn GetStreamDescriptorCount(&self) -> Result<u32> {
        Ok(self.streams.len() as u32)
    }
    fn GetStreamDescriptorByIndex(
        &self,
        index: u32,
        is_wanted: *mut BOOL,
        target: OutRef<IMFStreamDescriptor>,
    ) -> Result<()> {
        let stream = self.streams.get(index as usize);
        let stream = stream.ok_or(Error::from_hresult(E_INVALIDARG))?;
        // SAFETY: the caller guarantees the pointer.
        unsafe { put(is_wanted, stream.1.load(Relaxed).into()) };
        target.write(Some(stream.0.clone()))
    }
    fn SelectStream(&self, index: u32) -> Result<()> {
        self.select(index, true)
    }
    fn DeselectStream(&self, index: u32) -> Result<()> {
        self.select(index, false)
    }
    fn Clone(&self) -> Result<IMFPresentationDescriptor> {
        let copy = |stream: &(IMFStreamDescriptor, AtomicBool)| {
            (stream.0.clone(), AtomicBool::new(stream.1.load(Relaxed)))
        };
        let streams = self.streams.iter().map(copy).collect();
        Ok(PresentationDescriptor {
            store: self.store.copy(),
            streams,
        }
        .into())
    }
}

/// The streams of a descriptor, and whether each one is wanted.
pub fn streams_of(from: &IMFPresentationDescriptor) -> Result<Vec<(IMFStreamDescriptor, bool)>> {
    // SAFETY: calls to an object.
    unsafe {
        (0..from.GetStreamDescriptorCount()?)
            .map(|index| {
                let (mut is_wanted, mut stream) = (BOOL(0), None);
                from.GetStreamDescriptorByIndex(index, &mut is_wanted, &mut stream)?;
                let stream = stream.ok_or(Error::from_hresult(E_UNEXPECTED))?;
                Ok((stream, is_wanted.as_bool()))
            })
            .collect()
    }
}

/// The type of a stream.
pub fn type_of(stream: &IMFStreamDescriptor) -> Result<IMFMediaType> {
    // SAFETY: calls to an object.
    unsafe {
        let handler = stream.GetMediaTypeHandler()?;
        handler
            .GetCurrentMediaType()
            .or_else(|_| handler.GetMediaTypeByIndex(0))
    }
}

pub fn is_video(kind: &IMFMediaType) -> bool {
    attributes::id(kind, &MF_MT_MAJOR_TYPE) == Some(MFMediaType_Video)
}

pub fn is_audio(kind: &IMFMediaType) -> bool {
    attributes::id(kind, &MF_MT_MAJOR_TYPE) == Some(MFMediaType_Audio)
}

fn descriptor(id: u32, kinds: Vec<IMFMediaType>) -> StreamDescriptor {
    StreamDescriptor {
        store: Store::default(),
        id,
        handler: types::handler(kinds),
    }
}

/// The same, for the sources that do not come from a file.
pub fn stream_descriptor(id: u32, kinds: Vec<IMFMediaType>) -> IMFStreamDescriptor {
    descriptor(id, kinds).into()
}

/// With all its streams selected.
pub fn presentation(streams: Vec<IMFStreamDescriptor>) -> IMFPresentationDescriptor {
    let streams = streams.into_iter().map(|one| (one, AtomicBool::new(true)));
    PresentationDescriptor {
        store: Store::default(),
        streams: streams.collect(),
    }
    .into()
}

// --- The source ---

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Stopped,
    Paused,
    Playing,
    Over,
}

/// What each stream has pending.
struct Line {
    is_wanted: bool,
    /// Whether its object has already been given.
    is_known: bool,
    has_ended: bool,
    /// The requests that came while it was paused.
    requests: VecDeque<Option<IUnknown>>,
}

struct Core {
    media: Mutex<Option<Media>>,
    phase: Mutex<(Phase, Vec<Line>)>,
}

#[implement(IMFMediaSourceEx, IMFGetService, IMFRateSupport, IMFRateControl)]
pub struct Source {
    core: Arc<Core>,
    events: Events,
    presentation: IMFPresentationDescriptor,
    streams: Mutex<Vec<IMFMediaStream>>,
    attributes: IMFAttributes,
    rate: Mutex<f32>,
}

#[implement(IMFMediaStream)]
struct Stream {
    index: usize,
    core: Arc<Core>,
    events: Events,
    /// Until it closes.
    source: Mutex<Option<IMFMediaSource>>,
    descriptor: IMFStreamDescriptor,
}

has_events! { Source_Impl Stream_Impl }

/// Whether there is something that it can be played with.
fn describe(id: usize, track: &Track, config: &[u8]) -> IMFStreamDescriptor {
    let own = descriptor(id as u32, vec![types::from_track(track, config)]);
    let end = track
        .language
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(4);
    let language = &track.language[..end];
    if !language.is_empty() && language != b"und" {
        let text = language.iter().map(|unit| *unit as u16).collect();
        own.store.set(MF_SD_LANGUAGE, Value::Text(text));
    }
    own.into()
}

/// Opens what there is in a stream of bytes.
pub fn open(from: &IMFByteStream) -> Result<IMFMediaSource> {
    let (length, reader) = stream::reading(from)?;
    let media = Media::open(length, reader)?;
    if media.tracks.is_empty() {
        return fail(MF_E_UNSUPPORTED_BYTESTREAM_TYPE);
    }
    let store = Store::default();
    let duration = media
        .tracks
        .iter()
        .map(|track| track.0.duration)
        .max()
        .unwrap_or(0);
    if duration > 0 {
        store.set(MF_PD_DURATION, Value::U64(duration as u64));
    }
    store.set(MF_PD_TOTAL_FILE_SIZE, Value::U64(length));
    if let Ok(list) = from.cast::<IMFAttributes>()
        && let Ok(items) = attributes::all(&list)
        && let Some(mime) = items
            .into_iter()
            .find(|item| item.0 == MF_BYTESTREAM_CONTENT_TYPE)
    {
        store.set(MF_PD_MIME_TYPE, mime.1);
    }
    // Only the first of each kind starts selected.
    let mut seen = [false; 2];
    let mut streams = Vec::new();
    for (id, (track, config)) in media.tracks.iter().enumerate() {
        let seen = &mut seen[track.is_video as usize];
        let is_wanted = !std::mem::replace(seen, true);
        streams.push((describe(id, track, config), AtomicBool::new(is_wanted)));
    }
    let line = || Line {
        is_wanted: false,
        is_known: false,
        has_ended: false,
        requests: VecDeque::new(),
    };
    let lines = streams.iter().map(|_| line()).collect();
    let phase = Mutex::new((Phase::Stopped, lines));
    let core = Arc::new(Core {
        media: Mutex::new(Some(media)),
        phase,
    });
    let descriptors: Vec<_> = streams.iter().map(|stream| stream.0.clone()).collect();
    let source: IMFMediaSourceEx = Source {
        core: core.clone(),
        events: Events::default(),
        presentation: PresentationDescriptor { store, streams }.into(),
        streams: Mutex::default(),
        attributes: attributes::new(),
        rate: Mutex::new(1.0),
    }
    .into();
    let own: IMFMediaSource = source.cast()?;
    let make = |(index, descriptor): (usize, IMFStreamDescriptor)| -> IMFMediaStream {
        Stream {
            index,
            core: core.clone(),
            events: Events::default(),
            source: Mutex::new(Some(own.clone())),
            descriptor,
        }
        .into()
    };
    let streams = descriptors.into_iter().enumerate().map(make).collect();
    *lock(&source.cast_object_ref::<Source>()?.streams) = streams;
    Ok(own)
}

impl Source {
    /// The streams, with ours inside.
    fn each(&self, mut work: impl FnMut(usize, &IMFMediaStream, &Stream)) {
        let streams = lock(&self.streams).clone();
        for (index, stream) in streams.iter().enumerate() {
            if let Ok(own) = stream.cast_object_ref::<Stream>() {
                work(index, stream, own);
            }
        }
    }

    fn phase(&self) -> Result<Phase> {
        match lock(&self.core.phase).0 {
            Phase::Over => fail(MF_E_SHUTDOWN),
            phase => Ok(phase),
        }
    }
}

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.phase()?;
        Ok((MFMEDIASOURCE_CAN_PAUSE.0 | MFMEDIASOURCE_CAN_SEEK.0) as u32)
    }
    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.phase()?;
        // SAFETY: a call to our object.
        unsafe { self.presentation.Clone() }
    }
    fn Start(
        &self,
        wanted: Ref<IMFPresentationDescriptor>,
        format: *const GUID,
        position: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        let position = unsafe {
            if format
                .as_ref()
                .is_some_and(|format| *format != GUID::zeroed())
            {
                return fail(MF_E_UNSUPPORTED_TIME_FORMAT);
            }
            Variant::read(position).as_time()
        };
        let before = self.phase()?;
        let wanted = streams_of(wanted.ok()?)?;
        // From where it was, except if it was stopped.
        let position = position.or((before == Phase::Stopped).then_some(0));
        let mut fresh = Vec::new();
        {
            let mut media = lock(&self.core.media);
            let media = media.as_mut().ok_or(Error::from_hresult(MF_E_SHUTDOWN))?;
            let mut phase = lock(&self.core.phase);
            phase.0 = Phase::Playing;
            for (stream, is_wanted) in &wanted {
                // SAFETY: a call to an object.
                let id = unsafe { stream.GetStreamIdentifier()? } as usize;
                let line = phase
                    .1
                    .get_mut(id)
                    .ok_or(Error::from_hresult(E_INVALIDARG))?;
                line.is_wanted = *is_wanted;
                media.want(id, *is_wanted);
                fresh.push((
                    id,
                    *is_wanted,
                    std::mem::replace(&mut line.is_known, *is_wanted),
                ));
            }
            if let Some(time) = position {
                media.seek(time);
                for line in &mut phase.1 {
                    line.has_ended = false;
                    line.requests.clear();
                }
            }
        }
        let is_seek = position.is_some() && before != Phase::Stopped;
        let time = || position.map_or(Payload::Nothing, Payload::time);
        self.each(|index, object, own| {
            let Some((_, true, was_known)) = fresh.iter().find(|item| item.0 == index) else {
                return;
            };
            let kind = if *was_known {
                MEUpdatedStream
            } else {
                MENewStream
            };
            self.events.send(kind, Payload::object(object));
            let kind = if is_seek && *was_known {
                MEStreamSeeked
            } else {
                MEStreamStarted
            };
            own.events.send(kind, time());
        });
        self.events.send(
            if is_seek {
                MESourceSeeked
            } else {
                MESourceStarted
            },
            time(),
        );
        // Those that were waiting.
        self.each(|_, _, own| own.serve());
        Ok(())
    }
    fn Stop(&self) -> Result<()> {
        self.phase()?;
        let mut phase = lock(&self.core.phase);
        phase.0 = Phase::Stopped;
        for line in &mut phase.1 {
            line.requests.clear();
            line.has_ended = false;
        }
        let wanted: Vec<bool> = phase.1.iter().map(|line| line.is_wanted).collect();
        drop(phase);
        self.each(|index, _, own| {
            if wanted[index] {
                own.events.send(MEStreamStopped, Payload::Nothing);
            }
        });
        self.events.send(MESourceStopped, Payload::Nothing);
        Ok(())
    }
    fn Pause(&self) -> Result<()> {
        if self.phase()? == Phase::Stopped {
            return fail(MF_E_INVALID_STATE_TRANSITION);
        }
        let mut phase = lock(&self.core.phase);
        phase.0 = Phase::Paused;
        let wanted: Vec<bool> = phase.1.iter().map(|line| line.is_wanted).collect();
        drop(phase);
        self.each(|index, _, own| {
            if wanted[index] {
                own.events.send(MEStreamPaused, Payload::Nothing);
            }
        });
        self.events.send(MESourcePaused, Payload::Nothing);
        Ok(())
    }
    fn Shutdown(&self) -> Result<()> {
        self.phase()?;
        lock(&self.core.phase).0 = Phase::Over;
        self.each(|_, _, own| {
            own.events.close();
            let source = lock(&own.source).take();
            drop(source);
        });
        self.events.close();
        let streams = std::mem::take(&mut *lock(&self.streams));
        drop(streams);
        let media = lock(&self.core.media).take();
        drop(media);
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.phase()?;
        Ok(self.attributes.clone())
    }
    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        let streams = lock(&self.streams).clone();
        let stream = streams.get(id as usize);
        let stream = stream.ok_or(Error::from_hresult(MF_E_INVALIDSTREAMNUMBER))?;
        // SAFETY: a call to our object.
        unsafe { stream.GetStreamDescriptor()?.cast() }
    }
    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(
        &self,
        service: *const GUID,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            if service.as_ref() != Some(&MF_RATE_CONTROL_SERVICE) {
                return fail(MF_E_UNSUPPORTED_SERVICE);
            }
            let own: IMFRateSupport = self.to_object().to_interface();
            give_as(target, &own, id)
        }
    }
}

/// How fast the files can go. The one who slows down or speeds up is whoever plays them.
pub const SLOWEST: f32 = 0.0625;
pub const FASTEST: f32 = 16.0;

pub fn nearest_rate(rate: f32, nearest: *mut f32) -> Result<()> {
    let near = rate.clamp(SLOWEST, FASTEST);
    // SAFETY: the caller guarantees the pointer.
    unsafe { put(nearest, near) };
    if rate == near {
        Ok(())
    } else {
        fail(MF_E_UNSUPPORTED_RATE)
    }
}

impl IMFRateSupport_Impl for Source_Impl {
    fn GetSlowestRate(&self, direction: MFRATE_DIRECTION, _thin: BOOL) -> Result<f32> {
        if direction == MFRATE_REVERSE {
            fail(MF_E_REVERSE_UNSUPPORTED)
        } else {
            Ok(SLOWEST)
        }
    }
    fn GetFastestRate(&self, direction: MFRATE_DIRECTION, _thin: BOOL) -> Result<f32> {
        if direction == MFRATE_REVERSE {
            fail(MF_E_REVERSE_UNSUPPORTED)
        } else {
            Ok(FASTEST)
        }
    }
    fn IsRateSupported(&self, _thin: BOOL, rate: f32, nearest: *mut f32) -> Result<()> {
        nearest_rate(rate, nearest)
    }
}

impl IMFRateControl_Impl for Source_Impl {
    fn SetRate(&self, _thin: BOOL, rate: f32) -> Result<()> {
        nearest_rate(rate, std::ptr::null_mut())?;
        *lock(&self.rate) = rate;
        self.events.send(
            MESourceRateChanged,
            Payload::Plain(Variant::new(Variant::R4, rate.to_bits() as u64)),
        );
        Ok(())
    }
    fn GetRate(&self, thin: *mut BOOL, rate: *mut f32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(thin, false.into());
            put(rate, *lock(&self.rate));
        }
        Ok(())
    }
}

impl Stream {
    /// Answers what has been asked for, one after another.
    fn serve(&self) {
        loop {
            let request = {
                let mut phase = lock(&self.core.phase);
                if phase.0 != Phase::Playing {
                    return;
                }
                let line = &mut phase.1[self.index];
                match line.requests.pop_front() {
                    Some(request) if !line.has_ended => request,
                    _ => return,
                }
            };
            let piece = lock(&self.core.media)
                .as_mut()
                .and_then(|media| media.read(self.index));
            let Some(piece) = piece else {
                self.end();
                return;
            };
            let sample = buffers::filled(&piece.data)
                .and_then(|buffer| buffers::sample_with(&buffer, piece.time, piece.duration));
            match sample {
                Ok(sample) => {
                    // SAFETY: calls to our object.
                    unsafe {
                        let _ =
                            sample.SetUINT32(&MFSampleExtension_CleanPoint, piece.is_key as u32);
                        if let Some(request) = request {
                            let _ = sample.SetUnknown(&MFSampleExtension_Token, &request);
                        }
                    }
                    self.events.send(MEMediaSample, Payload::object(&sample));
                }
                Err(error) => self.events.send_error(MEError, error.code()),
            }
        }
    }

    fn end(&self) {
        let is_last = {
            let mut phase = lock(&self.core.phase);
            let line = &mut phase.1[self.index];
            line.has_ended = true;
            line.requests.clear();
            phase.1.iter().all(|line| line.has_ended || !line.is_wanted)
        };
        self.events.send(MEEndOfStream, Payload::Nothing);
        let source = lock(&self.source).clone();
        if is_last
            && let Some(source) = source
            && let Ok(own) = source.cast_object_ref::<Source>()
        {
            own.events.send(MEEndOfPresentation, Payload::Nothing);
        }
    }
}

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        lock(&self.source)
            .clone()
            .ok_or(Error::from_hresult(MF_E_SHUTDOWN))
    }
    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        Ok(self.descriptor.clone())
    }
    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        {
            let mut phase = lock(&self.core.phase);
            match phase.0 {
                Phase::Over => return fail(MF_E_SHUTDOWN),
                Phase::Stopped => return fail(MF_E_INVALIDREQUEST),
                _ => {}
            }
            let line = &mut phase.1[self.index];
            if !line.is_wanted {
                return fail(MF_E_INVALIDREQUEST);
            }
            if line.has_ended {
                return fail(MF_E_END_OF_STREAM);
            }
            line.requests.push_back(token.cloned());
        }
        self.serve();
        Ok(())
    }
}

// --- To read from any source, one piece at a time ---

/// What comes out when reading.
pub enum Item {
    Sample(IMFSample),
    /// Nothing at that moment.
    Gap(i64),
    End,
}

/// A source that has been started, ours or the program's.
pub struct Feed {
    pub source: IMFMediaSource,
    pub presentation: IMFPresentationDescriptor,
    lines: Mutex<Vec<(u32, IMFMediaStream)>>,
}

impl Feed {
    pub fn new(source: IMFMediaSource, presentation: IMFPresentationDescriptor) -> Self {
        Self {
            source,
            presentation,
            lines: Mutex::default(),
        }
    }

    /// Starts from a position, or goes on from where it was.
    pub fn start(&self, time: Option<i64>) -> Result<()> {
        let position = time.map_or(Variant::empty(), Variant::time).into_windows();
        // SAFETY: calls to objects.
        unsafe {
            self.source
                .Start(&self.presentation, &GUID::zeroed(), &position)?;
            loop {
                let event = self.source.GetEvent(Default::default())?;
                event.GetStatus()?.ok()?;
                match MF_EVENT_TYPE(event.GetType()? as i32) {
                    MENewStream | MEUpdatedStream => {
                        let stream = crate::events::object_of(&event);
                        let stream = stream.ok_or(Error::from_hresult(E_UNEXPECTED))?;
                        let stream: IMFMediaStream = stream.cast()?;
                        let id = stream.GetStreamDescriptor()?.GetStreamIdentifier()?;
                        let mut lines = lock(&self.lines);
                        lines.retain(|line| line.0 != id);
                        lines.push((id, stream));
                    }
                    MESourceStarted | MESourceSeeked => break,
                    _ => {}
                }
            }
            if time.is_some() {
                self.discard();
            }
        }
        Ok(())
    }

    /// Forgets what was sent before the last change of position.
    fn discard(&self) {
        for (_, stream) in lock(&self.lines).iter() {
            // SAFETY: calls to an object.
            unsafe {
                loop {
                    let event = stream.GetEvent(MF_EVENT_FLAG_NO_WAIT);
                    let Ok(event) = event else {
                        break;
                    };
                    let kind = event.GetType().unwrap_or(0) as i32;
                    if [MEStreamStarted, MEStreamSeeked].contains(&MF_EVENT_TYPE(kind)) {
                        break;
                    }
                }
            }
        }
    }

    pub fn read(&self, id: u32) -> Result<Item> {
        let line = lock(&self.lines)
            .iter()
            .find(|line| line.0 == id)
            .map(|line| line.1.clone());
        let line = line.ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?;
        // SAFETY: calls to objects.
        unsafe {
            match line.RequestSample(None) {
                Err(error) if error.code() == MF_E_END_OF_STREAM => return Ok(Item::End),
                other => other?,
            }
            loop {
                let event = line.GetEvent(Default::default())?;
                event.GetStatus()?.ok()?;
                match MF_EVENT_TYPE(event.GetType()? as i32) {
                    MEMediaSample => {
                        let sample = crate::events::object_of(&event);
                        let sample = sample.ok_or(Error::from_hresult(E_UNEXPECTED))?;
                        return Ok(Item::Sample(sample.cast()?));
                    }
                    MEStreamTick => {
                        let time = Variant::read(&event.GetValue()?).as_time();
                        return Ok(Item::Gap(time.unwrap_or(0)));
                    }
                    MEEndOfStream => return Ok(Item::End),
                    _ => {}
                }
            }
        }
    }
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Feed {}
// SAFETY: the same.
unsafe impl Sync for Feed {}

// --- Who opens them ---

/// `MF_RESOLUTION_BYTESTREAM`: they only want the bytes.
const ONLY_BYTES: u32 = 2;

#[implement(IMFSourceResolver)]
struct Resolver;

/// What was asked for in the background, once it is there.
#[implement()]
struct Opened(Mutex<Option<(MF_OBJECT_TYPE, IUnknown)>>);

fn resolve(
    address: Option<String>,
    from: Option<IMFByteStream>,
    flags: u32,
) -> Result<(MF_OBJECT_TYPE, IUnknown)> {
    let bytes = match (from, address) {
        (Some(from), _) => from,
        (None, Some(address)) => stream::open(&address)?,
        _ => return fail(E_INVALIDARG),
    };
    // Those who only want the bytes do not want the source as well.
    if flags & ONLY_BYTES != 0 && flags & 1 == 0 {
        return Ok((MF_OBJECT_BYTESTREAM, bytes.cast()?));
    }
    Ok((MF_OBJECT_MEDIASOURCE, open(&bytes)?.cast()?))
}

fn begin(
    address: Option<String>,
    from: Option<IMFByteStream>,
    flags: u32,
    cookie: OutRef<IUnknown>,
    callback: Ref<IMFAsyncCallback>,
    state: Ref<IUnknown>,
) -> Result<()> {
    let opened: IUnknown = Opened(Mutex::default()).into();
    let result = work::result(Some(opened.clone()), callback.cloned(), state.cloned());
    if !cookie.is_null() {
        cookie.write(Some(opened.clone()))?;
    }
    let pack = Free((opened, result, from));
    work::thread("mf open", move || {
        let pack = pack;
        let Free((opened, result, from)) = pack;
        match resolve(address, from, flags) {
            Ok(found) => {
                if let Ok(own) = opened.cast_object_ref::<Opened>() {
                    *lock(&own.0) = Some(found);
                }
            }
            // SAFETY: a call to our object.
            Err(error) => unsafe {
                let _ = result.SetStatus(error.code());
            },
        }
        let _ = work::invoke(&result);
    });
    Ok(())
}

fn end(
    result: Ref<IMFAsyncResult>,
    kind: *mut MF_OBJECT_TYPE,
    target: OutRef<IUnknown>,
) -> Result<()> {
    let result = result.ok()?;
    // SAFETY: calls to our objects, and the caller guarantees the pointer.
    unsafe {
        result.GetStatus()?;
        let opened = result.GetObject()?;
        let found = lock(&opened.cast_object_ref::<Opened>()?.0).take();
        let (own, object) = found.ok_or(Error::from_hresult(E_UNEXPECTED))?;
        put(kind, own);
        target.write(Some(object))
    }
}

fn text(address: &PCWSTR) -> Option<String> {
    // SAFETY: the caller guarantees the text.
    (!address.is_null())
        .then(|| unsafe { address.to_string().ok() })
        .flatten()
}

impl IMFSourceResolver_Impl for Resolver_Impl {
    fn CreateObjectFromURL(
        &self,
        address: &PCWSTR,
        flags: u32,
        _settings: Ref<IPropertyStore>,
        kind: *mut MF_OBJECT_TYPE,
        target: OutRef<IUnknown>,
    ) -> Result<()> {
        let (own, object) = resolve(text(address), None, flags)?;
        // SAFETY: the caller guarantees the pointer.
        unsafe { put(kind, own) };
        target.write(Some(object))
    }
    fn CreateObjectFromByteStream(
        &self,
        from: Ref<IMFByteStream>,
        address: &PCWSTR,
        flags: u32,
        _settings: Ref<IPropertyStore>,
        kind: *mut MF_OBJECT_TYPE,
        target: OutRef<IUnknown>,
    ) -> Result<()> {
        let (own, object) = resolve(text(address), Some(from.ok()?.clone()), flags)?;
        // SAFETY: the same.
        unsafe { put(kind, own) };
        target.write(Some(object))
    }
    fn BeginCreateObjectFromURL(
        &self,
        address: &PCWSTR,
        flags: u32,
        _settings: Ref<IPropertyStore>,
        cookie: OutRef<IUnknown>,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<()> {
        begin(text(address), None, flags, cookie, callback, state)
    }
    fn EndCreateObjectFromURL(
        &self,
        result: Ref<IMFAsyncResult>,
        kind: *mut MF_OBJECT_TYPE,
        target: OutRef<IUnknown>,
    ) -> Result<()> {
        end(result, kind, target)
    }
    fn BeginCreateObjectFromByteStream(
        &self,
        from: Ref<IMFByteStream>,
        address: &PCWSTR,
        flags: u32,
        _settings: Ref<IPropertyStore>,
        cookie: OutRef<IUnknown>,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<()> {
        begin(
            text(address),
            Some(from.ok()?.clone()),
            flags,
            cookie,
            callback,
            state,
        )
    }
    fn EndCreateObjectFromByteStream(
        &self,
        result: Ref<IMFAsyncResult>,
        kind: *mut MF_OBJECT_TYPE,
        target: OutRef<IUnknown>,
    ) -> Result<()> {
        end(result, kind, target)
    }
    /// It is not cut short: whoever cancels does not look at what comes out.
    fn CancelObjectCreation(&self, _cookie: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
}

pub fn resolver() -> IMFSourceResolver {
    Resolver.into()
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSourceResolver(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe { give(target, resolver()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateStreamDescriptor(
    id: u32,
    count: u32,
    kinds: *const Option<IMFMediaType>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        let kinds: Vec<_> = slice(kinds, count as usize)
            .iter()
            .flatten()
            .cloned()
            .collect();
        if kinds.is_empty() {
            return fail(E_INVALIDARG);
        }
        // The program chooses which one is the current one.
        give(target, IMFStreamDescriptor::from(descriptor(id, kinds)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreatePresentationDescriptor(
    count: u32,
    streams: *const Option<IMFStreamDescriptor>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        let streams = slice(streams, count as usize).iter().flatten().cloned();
        let streams = streams
            .map(|stream| (stream, AtomicBool::new(false)))
            .collect();
        let own = PresentationDescriptor {
            store: Store::default(),
            streams,
        };
        give(target, IMFPresentationDescriptor::from(own))
    })
}

/// Can something in it not be played without permission? Nothing.
#[unsafe(no_mangle)]
pub extern "system" fn MFRequireProtectedEnvironment(_from: *mut c_void) -> HRESULT {
    S_FALSE
}
