//! Sessions (`IMFMediaSession`): they play a topology and tell what happens with events.

use crate::attributes;
use crate::clock::{Clock, seen};
use crate::common::*;
use crate::events::{Events, Payload, event};
use crate::play::{Lane, Notice, Player};
use crate::screen::Picture;
use crate::sound::Volume;
use crate::source::{self, Feed, streams_of, type_of};
use crate::topology::nodes_of;
use crate::{sinks, work};
use std::collections::VecDeque;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

/// What there is of the topology that is being played.
struct Current {
    topology: Free<IMFTopology>,
    player: Player,
    picture: Option<Arc<Picture>>,
    volume: Option<Arc<Volume>>,
    /// Those that made the outputs, which are the ones that end them.
    activates: Vec<Free<IMFActivate>>,
    has_started: bool,
}

#[derive(Default)]
struct State {
    /// The ones that go afterwards.
    next: VecDeque<Free<IMFTopology>>,
    current: Option<Current>,
    is_playing: bool,
    is_over: bool,
}

struct Core {
    events: Events,
    state: Mutex<State>,
    clock: Arc<Clock>,
    /// Where everything is done, in order.
    queue: u32,
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Core {}
// SAFETY: the same.
unsafe impl Sync for Core {}

#[implement(IMFMediaSession, IMFGetService)]
struct Session {
    core: Arc<Core>,
    events: EventsOf,
}

struct EventsOf(Arc<Core>);

impl std::ops::Deref for EventsOf {
    type Target = Events;
    fn deref(&self) -> &Events {
        &self.0.events
    }
}

crate::has_events! { Session_Impl }

/// From a source to its output, with what the program puts in between.
struct Path {
    source: IMFMediaSource,
    presentation: IMFPresentationDescriptor,
    stream: IMFStreamDescriptor,
    between: Vec<IMFTopologyNode>,
    output: IMFTopologyNode,
}

fn paths(topology: &IMFTopology) -> Result<Vec<Path>> {
    let mut paths = Vec::new();
    let missing = || Error::from_hresult(MF_E_TOPO_MISSING_SOURCE);
    // SAFETY: calls to objects.
    unsafe {
        for node in nodes_of(topology)? {
            if node.GetNodeType()? != MF_TOPOLOGY_SOURCESTREAM_NODE {
                continue;
            }
            let source = attributes::object(&node, &MF_TOPONODE_SOURCE).ok_or_else(missing)?;
            let presentation = attributes::object(&node, &MF_TOPONODE_PRESENTATION_DESCRIPTOR);
            let presentation = presentation.ok_or(Error::from_hresult(
                MF_E_TOPO_MISSING_PRESENTATION_DESCRIPTOR,
            ))?;
            let stream = attributes::object(&node, &MF_TOPONODE_STREAM_DESCRIPTOR);
            let stream = stream.ok_or(Error::from_hresult(MF_E_TOPO_MISSING_STREAM_DESCRIPTOR))?;
            let (mut between, mut last) = (Vec::new(), node);
            let output = loop {
                // One stream does not go to several places.
                let count = last.GetOutputCount()?;
                if count > 1 {
                    return fail(MF_E_TOPO_UNSUPPORTED);
                }
                let (mut next, mut input) = (None, 0);
                last.GetOutput(0, &mut next, &mut input)?;
                let next = next.ok_or(Error::from_hresult(MF_E_TOPO_UNSUPPORTED))?;
                match next.GetNodeType()? {
                    MF_TOPOLOGY_OUTPUT_NODE => break next,
                    MF_TOPOLOGY_TRANSFORM_NODE => between.push(next.clone()),
                    MF_TOPOLOGY_TEE_NODE => {}
                    _ => return fail(MF_E_TOPO_UNSUPPORTED),
                }
                last = next;
            };
            paths.push(Path {
                source,
                presentation,
                stream,
                between,
                output,
            });
        }
    }
    // Several files at once are not played.
    let is_one = paths
        .windows(2)
        .all(|pair| pair[0].source == pair[1].source);
    if paths.is_empty() || !is_one {
        fail(MF_E_TOPO_UNSUPPORTED)
    } else {
        Ok(paths)
    }
}

/// Can it be played?
pub fn check(topology: &IMFTopology) -> Result<()> {
    paths(topology).map(|_| ())
}

fn transform_of(node: &IMFTopologyNode) -> Result<IMFTransform> {
    // SAFETY: the same.
    unsafe {
        if let Ok(object) = node.GetObject() {
            return match object.cast::<IMFTransform>() {
                Ok(transform) => Ok(transform),
                Err(_) => object.cast::<IMFActivate>()?.ActivateObject(),
            };
        }
        let id = node.GetGUID(&MF_TOPONODE_TRANSFORM_OBJECTID)?;
        match crate::transforms::create(&id) {
            Some(own) => Ok(own),
            None => CoCreateInstance(&id, None, CLSCTX_INPROC_SERVER),
        }
    }
}

/// The output of a node, and whoever made it.
fn output_of(node: &IMFTopologyNode) -> Result<(sinks::Inside, Option<IMFActivate>)> {
    // SAFETY: the same.
    unsafe {
        let object = node.GetObject()?;
        let Ok(activate) = object.cast::<IMFActivate>() else {
            return Ok((sinks::inside(&object)?, None));
        };
        let sink: IMFMediaSink = activate.ActivateObject()?;
        let id = node.GetUINT32(&MF_TOPONODE_STREAMID).unwrap_or(0);
        let object: IUnknown = match sink.GetStreamSinkById(id) {
            Ok(stream) => stream.cast()?,
            Err(_) => sink.cast()?,
        };
        Ok((sinks::inside(&object)?, Some(activate)))
    }
}

/// Prepares everything to play a topology.
fn build(core: &Arc<Core>, topology: &IMFTopology) -> Result<Current> {
    let paths = paths(topology)?;
    let (mut picture, mut volume) = (None, None);
    let (mut lanes, mut activates) = (Vec::new(), Vec::new());
    let first = &paths[0];
    let source = first.source.clone();
    // SAFETY: the same.
    let presentation = unsafe { first.presentation.Clone()? };
    let mut wanted = Vec::new();
    for path in &paths {
        // SAFETY: the same.
        let id = unsafe { path.stream.GetStreamIdentifier()? };
        let between = path
            .between
            .iter()
            .map(transform_of)
            .collect::<Result<_>>()?;
        let (inside, activate) = output_of(&path.output)?;
        picture = picture.or(inside.picture);
        volume = volume.or(inside.volume);
        activates.extend(activate.map(Free));
        lanes.push(Lane::new(
            id,
            &type_of(&path.stream)?,
            between,
            inside.output,
        )?);
        wanted.push(id);
    }
    // Only what is going to be played is read.
    for (index, (stream, _)) in streams_of(&presentation)?.into_iter().enumerate() {
        // SAFETY: the same.
        unsafe {
            match wanted.contains(&stream.GetStreamIdentifier()?) {
                true => presentation.SelectStream(index as u32)?,
                false => presentation.DeselectStream(index as u32)?,
            }
        }
    }
    let own = Arc::downgrade(core);
    let notify = move |notice| {
        if let Some(core) = own.upgrade() {
            core.hear(notice);
        }
    };
    let feed = Feed::new(source, presentation);
    Ok(Current {
        topology: Free(topology.clone()),
        player: Player::new(feed, lanes, core.clock.clone(), notify),
        picture,
        volume,
        activates,
        has_started: false,
    })
}

impl Current {
    fn close(self) {
        self.player.close();
        for activate in self.activates {
            // SAFETY: the same.
            let _ = unsafe { activate.0.ShutdownObject() };
        }
    }
}

impl Core {
    /// Leaves something to be done when what there was before is finished.
    fn later(self: &Arc<Self>, work: impl FnOnce(&Arc<Self>) + Send + 'static) -> Result<()> {
        if lock(&self.state).is_over {
            return fail(MF_E_SHUTDOWN);
        }
        let own = self.clone();
        work::run_in(self.queue, move || work(&own)).map(|_| ())
    }

    fn status(&self, topology: &IMFTopology, status: MF_TOPOSTATUS) {
        let own = event(
            MESessionTopologyStatus,
            HRESULT(0),
            Payload::object(topology),
        );
        // SAFETY: a call to our object.
        let _ = unsafe { own.SetUINT32(&MF_EVENT_TOPOLOGY_STATUS, status.0 as u32) };
        let _ = self.events.put(own);
    }

    /// Changes what is played.
    fn change(self: &Arc<Self>, topology: Free<IMFTopology>) {
        let old = lock(&self.state).current.take();
        if let Some(old) = old {
            old.close();
        }
        let built = build(self, &topology.0);
        let status = built
            .as_ref()
            .map_or_else(|error| error.code(), |_| HRESULT(0));
        let has_failed = status.is_err();
        lock(&self.state).current = built.ok();
        let _ = self.events.put(event(
            MESessionTopologySet,
            status,
            Payload::object(&topology.0),
        ));
        if !has_failed {
            self.status(&topology.0, MF_TOPOSTATUS_READY);
            self.can();
        }
    }

    /// What it can do now.
    fn can(&self) {
        let own = event(MESessionCapabilitiesChanged, HRESULT(0), Payload::Nothing);
        // SAFETY: the same.
        unsafe {
            let _ = own.SetUINT32(&MF_EVENT_SESSIONCAPS, CAPABILITIES);
            let _ = own.SetUINT32(&MF_EVENT_SESSIONCAPS_DELTA, CAPABILITIES);
        }
        let _ = self.events.put(own);
    }

    fn with(&self, kind: MF_EVENT_TYPE, work: impl FnOnce(&mut Current)) {
        match &mut lock(&self.state).current {
            Some(current) => work(current),
            None => self.events.send_error(kind, MF_E_INVALIDREQUEST),
        }
    }

    /// What the player says.
    fn hear(self: &Arc<Self>, notice: Notice) {
        match notice {
            Notice::Started(_) | Notice::Seeked(_) => {
                let own = event(MESessionStarted, HRESULT(0), Payload::Nothing);
                // SAFETY: the same.
                let _ = unsafe { own.SetUINT64(&MF_EVENT_PRESENTATION_TIME_OFFSET, 0) };
                let _ = self.events.put(own);
                let topology = {
                    let mut state = lock(&self.state);
                    state.is_playing = true;
                    let fresh = state
                        .current
                        .as_mut()
                        .filter(|current| !current.has_started);
                    fresh.map(|current| {
                        current.has_started = true;
                        current.topology.clone()
                    })
                };
                if let Some(topology) = topology {
                    self.status(&topology.0, MF_TOPOSTATUS_STARTED_SOURCE);
                    self.status(&topology.0, MF_TOPOSTATUS_SINK_SWITCHED);
                }
            }
            Notice::Paused => self.events.send(MESessionPaused, Payload::Nothing),
            Notice::Stopped => {
                lock(&self.state).is_playing = false;
                self.events.send(MESessionStopped, Payload::Nothing);
            }
            Notice::RateChanged(rate) => {
                let rate = Payload::Plain(Variant::new(Variant::R4, rate.to_bits() as u64));
                self.events.send(MESessionRateChanged, rate);
            }
            Notice::Failed(status) => {
                lock(&self.state).is_playing = false;
                self.events.send_error(MEError, status);
            }
            Notice::Ended => {
                self.events.send(MEEndOfPresentation, Payload::Nothing);
                let (old, next) = {
                    let mut state = lock(&self.state);
                    state.is_playing = false;
                    let old = state.current.as_mut().map(|current| {
                        current.has_started = false;
                        current.topology.clone()
                    });
                    (old, state.next.pop_front())
                };
                if let Some(old) = old {
                    self.status(&old.0, MF_TOPOSTATUS_ENDED);
                }
                match next {
                    None => self.events.send(MESessionEnded, Payload::Nothing),
                    // Not from here: this is the thread that has to be ended.
                    Some(next) => {
                        let _ = self.later(move |core| {
                            core.change(next);
                            core.with(MESessionStarted, |current| current.player.start(Some(0)));
                        });
                    }
                }
            }
        }
    }

    fn close(&self) {
        let mut state = lock(&self.state);
        state.next.clear();
        state.is_playing = false;
        let old = state.current.take();
        drop(state);
        if let Some(old) = old {
            old.close();
        }
    }
}

const CAPABILITIES: u32 =
    MFSESSIONCAP_START | MFSESSIONCAP_SEEK | MFSESSIONCAP_PAUSE | MFSESSIONCAP_RATE_FORWARD;

impl IMFMediaSession_Impl for Session_Impl {
    fn SetTopology(&self, flags: u32, topology: Ref<IMFTopology>) -> Result<()> {
        let has = move |flag: MFSESSION_SETTOPOLOGY_FLAGS| flags & flag.0 as u32 != 0;
        let topology = topology.cloned().map(Free);
        self.core.later(move |core| {
            if has(MFSESSION_SETTOPOLOGY_CLEAR_CURRENT) {
                core.close();
            }
            let Some(topology) = topology else {
                return;
            };
            let is_now = has(MFSESSION_SETTOPOLOGY_IMMEDIATE);
            let mut state = lock(&core.state);
            if state.is_playing && !is_now {
                state.next.push_back(topology.clone());
                drop(state);
                core.events
                    .send(MESessionTopologySet, Payload::object(&topology.0));
                return;
            }
            if is_now {
                state.next.clear();
            }
            let was_playing = state.is_playing;
            drop(state);
            core.change(topology);
            if was_playing {
                core.with(MESessionStarted, |current| current.player.start(Some(0)));
            }
        })
    }
    fn ClearTopologies(&self) -> Result<()> {
        self.core.later(|core| {
            lock(&core.state).next.clear();
            core.events
                .send(MESessionTopologiesCleared, Payload::Nothing);
        })
    }
    fn Start(&self, format: *const GUID, place: *const PROPVARIANT) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        let place = unsafe {
            if format
                .as_ref()
                .is_some_and(|format| *format != GUID::zeroed())
            {
                return fail(MF_E_UNSUPPORTED_TIME_FORMAT);
            }
            Variant::read(place).as_time()
        };
        self.core.later(move |core| {
            core.with(MESessionStarted, |current| current.player.start(place));
        })
    }
    fn Pause(&self) -> Result<()> {
        self.core
            .later(|core| core.with(MESessionPaused, |current| current.player.pause()))
    }
    fn Stop(&self) -> Result<()> {
        self.core
            .later(|core| core.with(MESessionStopped, |current| current.player.stop()))
    }
    fn Close(&self) -> Result<()> {
        self.core.later(|core| {
            core.close();
            core.events.send(MESessionClosed, Payload::Nothing);
        })
    }
    fn Shutdown(&self) -> Result<()> {
        if std::mem::replace(&mut lock(&self.core.state).is_over, true) {
            return fail(MF_E_SHUTDOWN);
        }
        self.core.close();
        self.core.events.close();
        Ok(())
    }
    fn GetClock(&self) -> Result<IMFClock> {
        seen(self.core.clock.clone()).cast()
    }
    fn GetSessionCapabilities(&self) -> Result<u32> {
        Ok(CAPABILITIES)
    }
    fn GetFullTopology(&self, flags: u32, id: u64) -> Result<IMFTopology> {
        const CURRENT: u32 = MFSESSION_GETFULLTOPOLOGY_CURRENT.0 as u32;
        let state = lock(&self.core.state);
        let current = state.current.as_ref().map(|current| &current.topology);
        // SAFETY: the same.
        let is_it = |topology: &&Free<IMFTopology>| unsafe {
            flags & CURRENT != 0 || topology.0.GetTopologyID().ok() == Some(id)
        };
        let found = current.into_iter().chain(&state.next).find(is_it);
        found
            .map(|found| found.0.clone())
            .ok_or(Error::from_hresult(MF_E_NOT_FOUND))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let was_over = std::mem::replace(&mut lock(&self.core.state).is_over, true);
        if !was_over {
            self.core.close();
            self.core.events.close();
        }
        let _ = work::release_queue(self.core.queue);
    }
}

impl IMFGetService_Impl for Session_Impl {
    fn GetService(
        &self,
        id: *const GUID,
        own: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            if *id == MF_RATE_CONTROL_SERVICE {
                let rates: IMFRateControl = Rates(self.core.clone()).into();
                return give_as(target, &rates, own);
            }
            let (picture, volume) = {
                let state = lock(&self.core.state);
                let current = state.current.as_ref();
                (
                    current.and_then(|current| current.picture.clone()),
                    current.and_then(|current| current.volume.clone()),
                )
            };
            sinks::service(picture.as_ref(), volume.as_ref(), &*id, own, target)
        }
    }
}

/// How fast it goes.
#[implement(IMFRateControl, IMFRateSupport)]
struct Rates(Arc<Core>);

impl IMFRateControl_Impl for Rates_Impl {
    fn SetRate(&self, _thin: BOOL, rate: f32) -> Result<()> {
        source::nearest_rate(rate, std::ptr::null_mut())?;
        self.0.later(move |core| {
            // Without anything to play yet, it is for when there is.
            let is_heard = match &lock(&core.state).current {
                Some(current) => {
                    current.player.set_rate(rate);
                    true
                }
                None => false,
            };
            if !is_heard {
                core.clock.set_rate(rate as f64);
                core.hear(Notice::RateChanged(rate));
            }
        })
    }
    fn GetRate(&self, thin: *mut BOOL, rate: *mut f32) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            put(thin, false.into());
            put(rate, self.0.clock.rate() as f32);
        }
        Ok(())
    }
}

impl IMFRateSupport_Impl for Rates_Impl {
    fn GetSlowestRate(&self, direction: MFRATE_DIRECTION, _thin: BOOL) -> Result<f32> {
        match direction {
            MFRATE_REVERSE => fail(MF_E_REVERSE_UNSUPPORTED),
            _ => Ok(source::SLOWEST),
        }
    }
    fn GetFastestRate(&self, direction: MFRATE_DIRECTION, _thin: BOOL) -> Result<f32> {
        match direction {
            MFRATE_REVERSE => fail(MF_E_REVERSE_UNSUPPORTED),
            _ => Ok(source::FASTEST),
        }
    }
    fn IsRateSupported(&self, _thin: BOOL, rate: f32, nearest: *mut f32) -> Result<()> {
        source::nearest_rate(rate, nearest)
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMediaSession(
    _settings: *mut c_void,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let core = Arc::new(Core {
            events: Events::default(),
            state: Mutex::default(),
            clock: Clock::new(),
            queue: work::allocate_queue(1),
        });
        let events = EventsOf(core.clone());
        unsafe { give(target, IMFMediaSession::from(Session { core, events })) }
    })
}

/// The one for protected content, which here is the same: none can be played.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreatePMPMediaSession(
    _flags: u32,
    settings: *mut c_void,
    target: *mut *mut c_void,
    activate: *mut *mut c_void,
) -> HRESULT {
    unsafe {
        put(activate, std::ptr::null_mut());
        MFCreateMediaSession(settings, target)
    }
}

/// Asks an object for one of its services.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetService(
    object: Ref<IUnknown>,
    service: *const GUID,
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        put(target, std::ptr::null_mut());
        let own = object.ok()?.cast::<IMFGetService>();
        let own = own.map_err(|_| Error::from_hresult(MF_E_UNSUPPORTED_SERVICE))?;
        (own.vtable().GetService)(own.as_raw(), service, id, target).ok()
    })
}
