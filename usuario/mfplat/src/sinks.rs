//! The outputs as programs see them (`IMFMediaSink`): the window, the speakers and the one that
//! gives what comes out to a function. A session uses what they have inside; with a program that
//! gives them the samples itself, each one has its own thread.

use crate::attributes::{self, Store, Value};
use crate::buffers;
use crate::chain::Chain;
use crate::clock::{Clock, seen};
use crate::common::*;
use crate::events::{Events, Payload};
use crate::pixels::Format;
use crate::play::{Output, Turn};
use crate::screen::{Picture, Screen};
use crate::sound::{Speakers, Volume};
use crate::source::Item;
use crate::transforms::activate;
use crate::{has_events, types, work};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
use windows::core::IUnknownImpl;

// --- What is changed while it plays ---

#[implement(IMFVideoDisplayControl)]
struct Display(Arc<Picture>);

impl IMFVideoDisplayControl_Impl for Display_Impl {
    fn GetNativeVideoSize(&self, size: *mut SIZE, shape: *mut SIZE) -> Result<()> {
        let [width, height] = self.0.size().unwrap_or([0; 2]);
        let own = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            put(size, own);
            put(shape, own);
        }
        Ok(())
    }
    fn GetIdealVideoSize(&self, least: *mut SIZE, most: *mut SIZE) -> Result<()> {
        unsafe {
            put(least, SIZE { cx: 1, cy: 1 });
            put(
                most,
                SIZE {
                    cx: 16384,
                    cy: 16384,
                },
            );
        }
        Ok(())
    }
    fn SetVideoPosition(&self, from: *const MFVideoNormalizedRect, to: *const RECT) -> Result<()> {
        let (from, to) = unsafe { (from.as_ref(), to.as_ref().copied()) };
        if from.is_none() && to.is_none() {
            return fail(E_POINTER);
        }
        self.0.set_place(from.map(sides), to)
    }
    fn GetVideoPosition(&self, from: *mut MFVideoNormalizedRect, to: *mut RECT) -> Result<()> {
        let ([left, top, right, bottom], area) = self.0.place();
        unsafe {
            put(
                from,
                MFVideoNormalizedRect {
                    left,
                    top,
                    right,
                    bottom,
                },
            );
            put(to, area);
        }
        Ok(())
    }
    fn SetAspectRatioMode(&self, mode: u32) -> Result<()> {
        self.0
            .set_keeps_shape(mode & MFVideoARMode_PreservePicture.0 as u32 != 0);
        Ok(())
    }
    fn GetAspectRatioMode(&self) -> Result<u32> {
        let keeps = MFVideoARMode_PreservePicture.0 | MFVideoARMode_PreservePixel.0;
        Ok(if self.0.keeps_shape() {
            keeps as u32
        } else {
            0
        })
    }
    fn SetVideoWindow(&self, window: HWND) -> Result<()> {
        self.0.set_window(window);
        Ok(())
    }
    fn GetVideoWindow(&self) -> Result<HWND> {
        Ok(self.0.window())
    }
    fn RepaintVideo(&self) -> Result<()> {
        self.0.draw();
        Ok(())
    }
    fn GetCurrentImage(
        &self,
        header: *mut BITMAPINFOHEADER,
        target: *mut *mut u8,
        size: *mut u32,
        time: *mut i64,
    ) -> Result<()> {
        let none = Error::from_hresult(MF_E_INVALIDREQUEST);
        let [width, height] = self.0.size().ok_or(none.clone())?;
        let pixels = self
            .0
            .render([0.0, 0.0, 1.0, 1.0], width, height)
            .ok_or(none)?;
        // From the bottom up, as all of these go.
        let lines = pixels.chunks_exact(width * 4).rev();
        let pixels: Vec<u8> = lines.flatten().copied().collect();
        unsafe {
            put(
                header,
                BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: height as i32,
                    biPlanes: 1,
                    biBitCount: 32,
                    biSizeImage: pixels.len() as u32,
                    ..Default::default()
                },
            );
            put(target, allocate(&pixels)?);
            put(size, pixels.len() as u32);
            put(time, self.0.time());
        }
        Ok(())
    }
    fn SetBorderColor(&self, color: COLORREF) -> Result<()> {
        self.0.set_border(color);
        Ok(())
    }
    fn GetBorderColor(&self) -> Result<COLORREF> {
        Ok(self.0.border())
    }
    fn SetRenderingPrefs(&self, _wanted: u32) -> Result<()> {
        Ok(())
    }
    fn GetRenderingPrefs(&self) -> Result<u32> {
        Ok(0)
    }
    /// The window is the program's: it is the one that can make it bigger.
    fn SetFullscreen(&self, is_wanted: BOOL) -> Result<()> {
        if is_wanted.as_bool() {
            fail(E_NOTIMPL)
        } else {
            Ok(())
        }
    }
    fn GetFullscreen(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

pub fn sides(area: &MFVideoNormalizedRect) -> [f32; 4] {
    [area.left, area.top, area.right, area.bottom]
}

#[implement(IMFSimpleAudioVolume, IMFAudioStreamVolume, IMFAudioPolicy)]
struct Loudness(Arc<Volume>);

fn level(value: f32) -> Result<f32> {
    if (0.0..=1.0).contains(&value) {
        Ok(value)
    } else {
        fail(E_INVALIDARG)
    }
}

impl IMFSimpleAudioVolume_Impl for Loudness_Impl {
    fn SetMasterVolume(&self, value: f32) -> Result<()> {
        let value = level(value)?;
        self.0.change(|levels| levels.master = value);
        Ok(())
    }
    fn GetMasterVolume(&self) -> Result<f32> {
        Ok(self.0.get().master)
    }
    fn SetMute(&self, is_mute: BOOL) -> Result<()> {
        self.0.change(|levels| levels.is_mute = is_mute.as_bool());
        Ok(())
    }
    fn GetMute(&self) -> Result<BOOL> {
        Ok(self.0.get().is_mute.into())
    }
}

impl IMFAudioStreamVolume_Impl for Loudness_Impl {
    fn GetChannelCount(&self) -> Result<u32> {
        Ok(self.0.get().channels.len() as u32)
    }
    fn SetChannelVolume(&self, index: u32, value: f32) -> Result<()> {
        let value = level(value)?;
        self.0
            .change(|levels| match levels.channels.get_mut(index as usize) {
                Some(own) => {
                    *own = value;
                    Ok(())
                }
                None => fail(E_INVALIDARG),
            })
    }
    fn GetChannelVolume(&self, index: u32) -> Result<f32> {
        let level = self.0.get().channels.get(index as usize).copied();
        level.ok_or(Error::from_hresult(E_INVALIDARG))
    }
    fn SetAllVolumes(&self, count: u32, values: *const f32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers, here and in the next one.
        let values = unsafe { slice(values, count as usize) };
        self.0.change(|levels| {
            if values.len() != levels.channels.len() || values.iter().any(|v| level(*v).is_err()) {
                return fail(E_INVALIDARG);
            }
            levels.channels.copy_from_slice(values);
            Ok(())
        })
    }
    fn GetAllVolumes(&self, count: u32, target: *mut f32) -> Result<()> {
        let own = self.0.get().channels;
        if own.len() != count as usize || target.is_null() {
            return fail(E_INVALIDARG);
        }
        unsafe { target.copy_from_nonoverlapping(own.as_ptr(), own.len()) };
        Ok(())
    }
}

/// How it would appear in the mixer, which has no icons nor names.
impl IMFAudioPolicy_Impl for Loudness_Impl {
    fn SetGroupingParam(&self, _group: *const GUID) -> Result<()> {
        Ok(())
    }
    fn GetGroupingParam(&self) -> Result<GUID> {
        Ok(GUID::zeroed())
    }
    fn SetDisplayName(&self, _name: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn GetDisplayName(&self) -> Result<PWSTR> {
        allocate_text("")
    }
    fn SetIconPath(&self, _path: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn GetIconPath(&self) -> Result<PWSTR> {
        allocate_text("")
    }
}

/// What `MFGetService` gives of a window or some speakers.
pub unsafe fn service(
    picture: Option<&Arc<Picture>>,
    volume: Option<&Arc<Volume>>,
    service: &GUID,
    id: *const GUID,
    target: *mut *mut c_void,
) -> Result<()> {
    let object: IUnknown = match (*service, picture, volume) {
        (MR_VIDEO_RENDER_SERVICE, Some(picture), _) => {
            IMFVideoDisplayControl::from(Display(picture.clone())).cast()?
        }
        (
            MR_POLICY_VOLUME_SERVICE | MR_STREAM_VOLUME_SERVICE | MR_AUDIO_POLICY_SERVICE,
            _,
            Some(volume),
        ) => IMFSimpleAudioVolume::from(Loudness(volume.clone())).cast()?,
        _ => return fail(MF_E_UNSUPPORTED_SERVICE),
    };
    // SAFETY: the caller guarantees the pointers.
    unsafe { give_as(target, &object, id) }
}

// --- The one that gives what comes out to the program ---

#[derive(Clone)]
struct Grabbing {
    callback: Free<IMFSampleGrabberSinkCallback>,
    kind: Free<IMFMediaType>,
    ignores_clock: bool,
    offset: i64,
}

struct Grabber {
    own: Grabbing,
    major: GUID,
    clock: Option<Arc<Clock>>,
}

impl Output for Grabber {
    fn wanted(&self) -> Vec<IMFMediaType> {
        vec![self.own.kind.0.clone()]
    }
    fn set_type(&mut self, kind: &IMFMediaType) -> Result<()> {
        self.major = attributes::id(kind, &MF_MT_MAJOR_TYPE).unwrap_or_default();
        Ok(())
    }
    fn put(&mut self, sample: &IMFSample, turn: &Turn) -> Result<()> {
        let (time, length) = (buffers::time_of(sample), buffers::duration_of(sample));
        if self.own.ignores_clock {
            turn.ready();
        } else if !turn.wait_until(time - self.own.offset) {
            return Ok(());
        }
        let data = buffers::data_of(sample)?;
        let callback = &self.own.callback.0;
        // SAFETY: calls to an object of the program, with data that is there while they last.
        unsafe {
            match callback.cast::<IMFSampleGrabberSinkCallback2>() {
                Ok(callback) => {
                    let list: IMFAttributes = sample.cast()?;
                    callback.OnProcessSampleEx(&self.major, 0, time, length, &data, &list)
                }
                Err(_) => callback.OnProcessSample(&self.major, 0, time, length, &data),
            }
        }
    }
    fn finish(&mut self, _turn: &Turn) -> Result<()> {
        Ok(())
    }
    fn forget(&mut self) {}
    fn attach(&mut self, clock: &Arc<Clock>) -> Result<()> {
        let callback = &self.own.callback.0;
        clock.add(&callback.cast()?);
        self.clock = Some(clock.clone());
        // SAFETY: the same.
        unsafe { callback.OnSetPresentationClock(&seen(clock.clone())) }
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        let callback = &self.own.callback.0;
        if let (Some(clock), Ok(listener)) = (&self.clock, callback.cast()) {
            clock.remove(&listener);
            // SAFETY: the same.
            let _ = unsafe { callback.OnShutdown() };
        }
    }
}

// --- One of the program's ---

/// Gives the samples to a stream of an output of the program's, when it asks for them.
pub struct Foreign {
    stream: IMFStreamSink,
    /// The ones that it has asked for and has not been given.
    asked: usize,
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Foreign {}

impl Foreign {
    pub fn new(stream: IMFStreamSink) -> Self {
        Self { stream, asked: 0 }
    }

    /// Looks at what it says without waiting.
    fn listen(&mut self) -> Result<()> {
        // SAFETY: calls to objects.
        unsafe {
            while let Ok(event) = self.stream.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                event.GetStatus()?.ok()?;
                if event.GetType()? == MEStreamSinkRequestSample.0 as u32 {
                    self.asked += 1;
                }
            }
        }
        Ok(())
    }
}

impl Output for Foreign {
    fn wanted(&self) -> Vec<IMFMediaType> {
        // SAFETY: the same.
        unsafe {
            let Ok(handler) = self.stream.GetMediaTypeHandler() else {
                return Vec::new();
            };
            let current = handler.GetCurrentMediaType().ok();
            let count = handler.GetMediaTypeCount().unwrap_or(0).min(64);
            let kinds = (0..count).filter_map(|index| handler.GetMediaTypeByIndex(index).ok());
            current.into_iter().chain(kinds).collect()
        }
    }
    fn set_type(&mut self, kind: &IMFMediaType) -> Result<()> {
        // SAFETY: the same.
        unsafe { self.stream.GetMediaTypeHandler()?.SetCurrentMediaType(kind) }
    }
    fn put(&mut self, sample: &IMFSample, turn: &Turn) -> Result<()> {
        loop {
            self.listen()?;
            if self.asked > 0 {
                break;
            }
            turn.rest();
            if turn.is_over() {
                return Ok(());
            }
        }
        self.asked -= 1;
        // SAFETY: the same.
        unsafe { self.stream.ProcessSample(sample) }
    }
    fn finish(&mut self, turn: &Turn) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            let empty = std::ptr::null();
            self.stream
                .PlaceMarker(MFSTREAMSINK_MARKER_ENDOFSEGMENT, empty, empty)?;
        }
        turn.ready();
        Ok(())
    }
    fn forget(&mut self) {
        self.asked = 0;
        // SAFETY: the same.
        let _ = unsafe { self.stream.Flush() };
    }
    fn attach(&mut self, clock: &Arc<Clock>) -> Result<()> {
        // SAFETY: the same. The one that already has one keeps it.
        unsafe {
            let sink = self.stream.GetMediaSink()?;
            match sink.GetPresentationClock() {
                Ok(_) => Ok(()),
                Err(_) => sink.SetPresentationClock(&seen(clock.clone())),
            }
        }
    }
}

// --- The object ---

#[derive(Clone)]
enum Kind {
    Screen(Arc<Picture>),
    Speakers(Arc<Volume>),
    Grabber(Grabbing),
}

#[implement(
    IMFMediaSink,
    IMFClockStateSink,
    IMFGetService,
    IMFPresentationTimeSource,
    IMFVideoRenderer
)]
pub struct MediaSink {
    kind: Kind,
    clock: Arc<Clock>,
    presentation: Mutex<Option<IMFPresentationClock>>,
    stream: Mutex<Option<IMFStreamSink>>,
    is_over: AtomicBool,
}

/// What has been given to an output and has not been played yet.
enum Entry {
    Sample(Free<IMFSample>),
    Marker(Payload),
}

#[derive(Default)]
struct Queue {
    entries: VecDeque<Entry>,
    turn: u64,
    has_thread: bool,
    is_over: bool,
}

struct Line {
    queue: Mutex<Queue>,
    arrived: Condvar,
    clock: Arc<Clock>,
    events: Events,
    kind: Kind,
}

// SAFETY: the same.
unsafe impl Send for Line {}
// SAFETY: the same.
unsafe impl Sync for Line {}

#[implement(IMFStreamSink)]
struct StreamSink {
    line: Arc<Line>,
    /// What gives the events, which is the same as the line's.
    events: EventsOf,
    sink: Mutex<Option<IMFMediaSink>>,
    handler: IMFMediaTypeHandler,
}

struct EventsOf(Arc<Line>);

impl std::ops::Deref for EventsOf {
    type Target = Events;
    fn deref(&self) -> &Events {
        &self.0.events
    }
}

has_events! { StreamSink_Impl }

impl Kind {
    fn output(&self) -> Box<dyn Output> {
        match self {
            Self::Screen(picture) => Box::new(Screen::new(picture.clone(), None)),
            Self::Speakers(volume) => Box::new(Speakers::new(volume.clone())),
            Self::Grabber(own) => Box::new(Grabber {
                own: own.clone(),
                major: GUID::zeroed(),
                clock: None,
            }),
        }
    }

    fn types(&self) -> Vec<IMFMediaType> {
        let make = |major: GUID, sub: GUID| {
            types::from_list(&[
                (MF_MT_MAJOR_TYPE, Value::Guid(major)),
                (MF_MT_SUBTYPE, Value::Guid(sub)),
            ])
        };
        match self {
            Self::Screen(_) => Format::ALL
                .map(|format| make(MFMediaType_Video, format.guid()))
                .into(),
            Self::Speakers(_) => [MFAudioFormat_Float, MFAudioFormat_PCM]
                .map(|sub| make(MFMediaType_Audio, sub))
                .into(),
            Self::Grabber(own) => vec![own.kind.0.clone()],
        }
    }
}

/// What an output has inside, for a session: the window, the volume and where it is played.
pub struct Inside {
    pub picture: Option<Arc<Picture>>,
    pub volume: Option<Arc<Volume>>,
    pub output: Box<dyn Output>,
}

/// From an output or one of its streams, ours or of the program's.
pub fn inside(object: &IUnknown) -> Result<Inside> {
    let stream: IMFStreamSink = match object.cast::<IMFMediaSink>() {
        // SAFETY: calls to objects.
        Ok(sink) => unsafe { sink.GetStreamSinkByIndex(0)? },
        Err(_) => object.cast()?,
    };
    if let Ok(own) = stream.cast_object_ref::<StreamSink>() {
        let kind = &own.line.kind;
        return Ok(Inside {
            picture: if let Kind::Screen(picture) = kind {
                Some(picture.clone())
            } else {
                None
            },
            volume: if let Kind::Speakers(volume) = kind {
                Some(volume.clone())
            } else {
                None
            },
            output: kind.output(),
        });
    }
    Ok(Inside {
        picture: None,
        volume: None,
        output: Box::new(Foreign::new(stream)),
    })
}

fn sink(kind: Kind) -> Result<IMFMediaSink> {
    let clock = Clock::new();
    let own: IMFMediaSink = MediaSink {
        kind: kind.clone(),
        clock: clock.clone(),
        presentation: Mutex::default(),
        stream: Mutex::default(),
        is_over: false.into(),
    }
    .into();
    let handler = types::handler(kind.types());
    let queue = Mutex::default();
    let events = Events::default();
    let line = Arc::new(Line {
        queue,
        arrived: Condvar::new(),
        clock,
        events,
        kind,
    });
    let events = EventsOf(line.clone());
    let stream = StreamSink {
        line,
        events,
        sink: Mutex::new(Some(own.clone())),
        handler,
    };
    *lock(&own.cast_object_ref::<MediaSink>()?.stream) = Some(stream.into());
    Ok(own)
}

impl MediaSink {
    fn stream(&self) -> Result<IMFStreamSink> {
        lock(&self.stream)
            .clone()
            .ok_or(Error::from_hresult(MF_E_SHUTDOWN))
    }

    fn line(&self) -> Option<Arc<Line>> {
        let stream = self.stream().ok()?;
        stream
            .cast_object_ref::<StreamSink>()
            .ok()
            .map(|own| own.line.clone())
    }

    fn tell(&self, kind: MF_EVENT_TYPE) {
        if let Some(line) = self.line() {
            line.events.send(kind, Payload::Nothing);
        }
    }
}

impl IMFMediaSink_Impl for MediaSink_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        Ok(MEDIASINK_FIXED_STREAMS)
    }
    fn AddStreamSink(&self, _id: u32, _kind: Ref<IMFMediaType>) -> Result<IMFStreamSink> {
        fail(MF_E_STREAMSINKS_FIXED)
    }
    fn RemoveStreamSink(&self, _id: u32) -> Result<()> {
        fail(MF_E_STREAMSINKS_FIXED)
    }
    fn GetStreamSinkCount(&self) -> Result<u32> {
        self.stream().map(|_| 1)
    }
    fn GetStreamSinkByIndex(&self, index: u32) -> Result<IMFStreamSink> {
        if index == 0 {
            self.stream()
        } else {
            fail(MF_E_INVALIDINDEX)
        }
    }
    fn GetStreamSinkById(&self, id: u32) -> Result<IMFStreamSink> {
        if id == 0 {
            self.stream()
        } else {
            fail(MF_E_INVALIDSTREAMNUMBER)
        }
    }
    fn SetPresentationClock(&self, clock: Ref<IMFPresentationClock>) -> Result<()> {
        self.stream()?;
        let own: IMFClockStateSink = self.to_object().to_interface();
        let old = std::mem::replace(&mut *lock(&self.presentation), clock.cloned());
        // SAFETY: calls to objects.
        unsafe {
            if let Some(old) = old {
                let _ = old.RemoveClockStateSink(&own);
            }
            if let Some(clock) = clock.as_ref() {
                clock.AddClockStateSink(&own)?;
            }
        }
        Ok(())
    }
    fn GetPresentationClock(&self) -> Result<IMFPresentationClock> {
        lock(&self.presentation)
            .clone()
            .ok_or(Error::from_hresult(MF_E_NO_CLOCK))
    }
    fn Shutdown(&self) -> Result<()> {
        if self.is_over.swap(true, Relaxed) {
            return fail(MF_E_SHUTDOWN);
        }
        let clock = lock(&self.presentation).take();
        if let Some(clock) = clock {
            let own: IMFClockStateSink = self.to_object().to_interface();
            // SAFETY: the same.
            let _ = unsafe { clock.RemoveClockStateSink(&own) };
        }
        let stream = lock(&self.stream).take();
        if let Some(own) = stream
            .as_ref()
            .and_then(|s| s.cast_object_ref::<StreamSink>().ok())
        {
            own.line.flush(true);
            own.line.events.close();
            let sink = lock(&own.sink).take();
            drop(sink);
        }
        if let Kind::Screen(picture) = &self.kind {
            picture.clear();
        }
        Ok(())
    }
}

/// How many samples are asked for in advance.
const AHEAD: usize = 3;

impl IMFClockStateSink_Impl for MediaSink_Impl {
    fn OnClockStart(&self, _now: i64, place: i64) -> Result<()> {
        self.clock
            .start(Some(place).filter(|place| *place != i64::MAX));
        self.tell(MEStreamSinkStarted);
        (0..AHEAD).for_each(|_| self.tell(MEStreamSinkRequestSample));
        Ok(())
    }
    fn OnClockStop(&self, _now: i64) -> Result<()> {
        self.clock.stop();
        if let Some(line) = self.line() {
            line.flush(false);
        }
        self.tell(MEStreamSinkStopped);
        Ok(())
    }
    fn OnClockPause(&self, _now: i64) -> Result<()> {
        self.clock.pause();
        self.tell(MEStreamSinkPaused);
        Ok(())
    }
    fn OnClockRestart(&self, _now: i64) -> Result<()> {
        self.clock.start(None);
        self.tell(MEStreamSinkStarted);
        Ok(())
    }
    fn OnClockSetRate(&self, _now: i64, rate: f32) -> Result<()> {
        self.clock.set_rate(rate as f64);
        self.tell(MEStreamSinkRateChanged);
        Ok(())
    }
}

impl IMFGetService_Impl for MediaSink_Impl {
    fn GetService(
        &self,
        id: *const GUID,
        own: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        let (picture, volume) = match &self.kind {
            Kind::Screen(picture) => (Some(picture), None),
            Kind::Speakers(volume) => (None, Some(volume)),
            _ => (None, None),
        };
        // SAFETY: the caller guarantees the pointers.
        unsafe { service(picture, volume, &*id, own, target) }
    }
}

/// The mixer and the presenter are always ours.
impl IMFVideoRenderer_Impl for MediaSink_Impl {
    fn InitializeRenderer(
        &self,
        mixer: Ref<IMFTransform>,
        presenter: Ref<IMFVideoPresenter>,
    ) -> Result<()> {
        if mixer.is_some() || presenter.is_some() {
            fail(E_NOTIMPL)
        } else {
            Ok(())
        }
    }
}

impl IMFPresentationTimeSource_Impl for MediaSink_Impl {
    fn GetUnderlyingClock(&self) -> Result<IMFClock> {
        fail(MF_E_NO_CLOCK)
    }
}

impl IMFClock_Impl for MediaSink_Impl {
    fn GetClockCharacteristics(&self) -> Result<u32> {
        // SAFETY: calls to our object, here and in the others.
        unsafe { seen(self.clock.clone()).GetClockCharacteristics() }
    }
    fn GetCorrelatedTime(&self, _: u32, time: *mut i64, now: *mut i64) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(time, self.clock.now());
            put(now, system_time());
        }
        Ok(())
    }
    fn GetContinuityKey(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetState(&self, _: u32) -> Result<MFCLOCK_STATE> {
        unsafe { seen(self.clock.clone()).GetState(0) }
    }
    fn GetProperties(&self, target: *mut MFCLOCK_PROPERTIES) -> Result<()> {
        unsafe { seen(self.clock.clone()).GetProperties(target) }
    }
}

impl Line {
    /// Forgets what has not been played, and ends if it is no longer needed.
    fn flush(&self, is_over: bool) {
        let mut queue = lock(&self.queue);
        queue.turn += 1;
        queue.is_over |= is_over;
        let old = std::mem::take(&mut queue.entries);
        drop(queue);
        self.arrived.notify_all();
        self.clock.wake();
        for entry in old {
            if let Entry::Marker(context) = entry {
                self.events.send(MEStreamSinkMarker, context);
            }
        }
    }

    fn put(self: &Arc<Self>, entry: Entry, kind: Result<IMFMediaType>) -> Result<()> {
        let mut queue = lock(&self.queue);
        if queue.is_over {
            return fail(MF_E_SHUTDOWN);
        }
        queue.entries.push_back(entry);
        if !std::mem::replace(&mut queue.has_thread, true) {
            let pack = Free((self.clone(), kind?));
            work::thread("mf sink", move || {
                let pack = pack;
                let Free((line, kind)) = pack;
                if let Err(error) = line.run(kind) {
                    line.events.send_error(MEError, error.code());
                }
            });
        }
        drop(queue);
        self.arrived.notify_all();
        Ok(())
    }

    fn run(&self, kind: IMFMediaType) -> Result<()> {
        let mut output = self.kind.output();
        let wanted = output.wanted();
        let mut chain = Chain::new(&kind, wanted.first(), Vec::new())?;
        output.set_type(&chain.kind)?;
        let mut last = 0;
        loop {
            let mut queue = lock(&self.queue);
            let entry = loop {
                if queue.is_over {
                    return Ok(());
                }
                if queue.turn != last {
                    last = queue.turn;
                    chain.forget();
                    output.forget();
                }
                if let Some(entry) = queue.entries.pop_front() {
                    break entry;
                }
                queue = self
                    .arrived
                    .wait(queue)
                    .unwrap_or_else(|broken| broken.into_inner());
            };
            drop(queue);
            let is_over = || lock(&self.queue).turn != last;
            let turn = Turn::new(&self.clock, i64::MIN / 2, &is_over, &|| {});
            let sample = match entry {
                Entry::Sample(sample) => sample.0,
                Entry::Marker(context) => {
                    self.events.send(MEStreamSinkMarker, context);
                    continue;
                }
            };
            // What comes out of it, until it needs another one.
            let mut given = Some(sample);
            let mut input = || Ok(given.take().map_or(Item::Gap(0), Item::Sample));
            while let Item::Sample(sample) = chain.next(&mut input)? {
                output.put(&sample, &turn)?;
            }
            if !is_over() {
                self.events
                    .send(MEStreamSinkRequestSample, Payload::Nothing);
            }
        }
    }
}

impl IMFStreamSink_Impl for StreamSink_Impl {
    fn GetMediaSink(&self) -> Result<IMFMediaSink> {
        lock(&self.sink)
            .clone()
            .ok_or(Error::from_hresult(MF_E_STREAMSINK_REMOVED))
    }
    fn GetIdentifier(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetMediaTypeHandler(&self) -> Result<IMFMediaTypeHandler> {
        Ok(self.handler.clone())
    }
    fn ProcessSample(&self, sample: Ref<IMFSample>) -> Result<()> {
        // SAFETY: a call to our object.
        let kind = unsafe { self.handler.GetCurrentMediaType() };
        self.line
            .put(Entry::Sample(Free(sample.ok()?.clone())), kind)
    }
    fn PlaceMarker(
        &self,
        _marker: MFSTREAMSINK_MARKER_TYPE,
        _value: *const PROPVARIANT,
        context: *const PROPVARIANT,
    ) -> Result<()> {
        // SAFETY: the same, and the caller guarantees the pointer.
        let (kind, context) =
            unsafe { (self.handler.GetCurrentMediaType(), Payload::read(context)) };
        self.line.put(Entry::Marker(context), kind)
    }
    fn Flush(&self) -> Result<()> {
        self.line.flush(false);
        Ok(())
    }
}

// --- Those of before, which make them when they are needed ---

/// Puts what the session looks at to know what goes where.
fn described(major: GUID) -> Vec<(GUID, Value)> {
    vec![
        (MF_ACTIVATE_MFT_LOCKED, Value::U32(0)),
        (MF_MT_MAJOR_TYPE, Value::Guid(major)),
    ]
}

fn screen(window: HWND) -> Result<IMFMediaSink> {
    sink(Kind::Screen(Picture::new(window)))
}

fn speakers() -> Result<IMFMediaSink> {
    sink(Kind::Speakers(Volume::new()))
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAudioRenderer(
    _list: *mut c_void,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, speakers()?) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAudioRendererActivate(target: *mut *mut c_void) -> HRESULT {
    guard(|| unsafe {
        give(
            target,
            activate(described(MFMediaType_Audio), |_| speakers()?.cast()),
        )
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoRenderer(
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give_as(target, &screen(HWND::default())?, id) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoRendererActivate(
    window: HWND,
    target: *mut *mut c_void,
) -> HRESULT {
    let window = window.0 as usize;
    guard(|| unsafe {
        let make = move |_: &Store| screen(HWND(window as *mut c_void))?.cast();
        give(target, activate(described(MFMediaType_Video), make))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSampleGrabberSinkActivate(
    kind: Ref<IMFMediaType>,
    callback: Ref<IMFSampleGrabberSinkCallback>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let (kind, callback) = (types::copy(kind.ok()?)?, callback.ok()?.clone());
        let major = attributes::id(&kind, &MF_MT_MAJOR_TYPE);
        let major = major.ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
        let own = activate(described(major), move |list| {
            let offset = list
                .u64(&MF_SAMPLEGRABBERSINK_SAMPLE_TIME_OFFSET)
                .unwrap_or(0) as i64;
            let ignores_clock = list.u32(&MF_SAMPLEGRABBERSINK_IGNORE_CLOCK).unwrap_or(0) != 0;
            let (kind, callback) = (Free(kind.clone()), Free(callback.clone()));
            sink(Kind::Grabber(Grabbing {
                callback,
                kind,
                ignores_clock,
                offset,
            }))?
            .cast()
        });
        unsafe { give(target, own) }
    })
}
