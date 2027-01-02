//! `mfplay.dll`: a whole player in one object (`IMFPMediaPlayer`).

use crate::common::*;
use crate::engine::item_in;
use crate::movie::{Movie, Stage, duration, kinds};
use crate::play::Notice;
use crate::sinks::sides;
use crate::source::{self, streams_of};
use crate::{stream, work};
use std::sync::OnceLock;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

// --- What is played ---

#[implement(IMFPMediaItem)]
struct Item {
    player: Mutex<Option<IMFPMediaPlayer>>,
    address: Option<String>,
    object: Option<IUnknown>,
    user: Mutex<usize>,
    source: IMFMediaSource,
    presentation: IMFPresentationDescriptor,
    /// Where it starts and where it ends.
    limits: Mutex<[Option<i64>; 2]>,
    /// The outputs that the program has put.
    sinks: Mutex<Vec<(u32, IUnknown)>>,
}

impl Drop for Item {
    fn drop(&mut self) {
        // The one that the program made is the program's.
        let is_own = self
            .object
            .as_ref()
            .is_none_or(|o| o.cast::<IMFMediaSource>().is_err());
        if is_own {
            // SAFETY: a call to an object.
            let _ = unsafe { self.source.Shutdown() };
        }
    }
}

fn is_time(kind: *const GUID) -> Result<()> {
    // SAFETY: the caller guarantees the pointer.
    match unsafe { kind.as_ref() } {
        Some(kind) if *kind != MFP_POSITIONTYPE_100NS => fail(MF_E_UNSUPPORTED_TIME_FORMAT),
        _ => Ok(()),
    }
}

/// These say the times without a sign.
fn time_variant(time: i64) -> PROPVARIANT {
    Variant::new(Variant::UI8, time.max(0) as u64).into_windows()
}

impl Item {
    fn stream(&self, index: u32) -> Result<(IMFStreamDescriptor, bool)> {
        let stream = streams_of(&self.presentation)?
            .into_iter()
            .nth(index as usize);
        stream.ok_or(Error::from_hresult(MF_E_INVALIDSTREAMNUMBER))
    }
}

impl IMFPMediaItem_Impl for Item_Impl {
    fn GetMediaPlayer(&self) -> Result<IMFPMediaPlayer> {
        lock(&self.player)
            .clone()
            .ok_or(Error::from_hresult(MF_E_SHUTDOWN))
    }
    fn GetURL(&self) -> Result<PWSTR> {
        match &self.address {
            Some(address) => allocate_text(address),
            None => fail(MF_E_NOT_FOUND),
        }
    }
    fn GetObject(&self) -> Result<IUnknown> {
        self.object
            .clone()
            .ok_or(Error::from_hresult(MF_E_NOT_FOUND))
    }
    fn GetUserData(&self) -> Result<usize> {
        Ok(*lock(&self.user))
    }
    fn SetUserData(&self, user: usize) -> Result<()> {
        *lock(&self.user) = user;
        Ok(())
    }
    fn GetStartStopPosition(
        &self,
        start_kind: *mut GUID,
        start: *mut PROPVARIANT,
        stop_kind: *mut GUID,
        stop: *mut PROPVARIANT,
    ) -> Result<()> {
        let limits = *lock(&self.limits);
        let value = |time: Option<i64>| match time {
            Some(time) => Variant::new(Variant::UI8, time as u64),
            None => Variant::empty(),
        };
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            put(start_kind, MFP_POSITIONTYPE_100NS);
            put(stop_kind, MFP_POSITIONTYPE_100NS);
            value(limits[0]).write(start);
            value(limits[1]).write(stop);
        }
        Ok(())
    }
    fn SetStartStopPosition(
        &self,
        start_kind: *const GUID,
        start: *const PROPVARIANT,
        stop_kind: *const GUID,
        stop: *const PROPVARIANT,
    ) -> Result<()> {
        is_time(start_kind)?;
        is_time(stop_kind)?;
        // SAFETY: the same.
        let limits = unsafe {
            [
                Variant::read(start).as_time(),
                Variant::read(stop).as_time(),
            ]
        };
        if let [Some(start), Some(stop)] = limits
            && start > stop
        {
            return fail(MF_E_OUT_OF_RANGE);
        }
        *lock(&self.limits) = limits;
        Ok(())
    }
    fn HasVideo(&self, has: *mut BOOL, is_wanted: *mut BOOL) -> Result<()> {
        let [own, _] = kinds(&self.presentation)?;
        // SAFETY: the same.
        unsafe {
            put(has, own.0.into());
            put(is_wanted, own.1.into());
        }
        Ok(())
    }
    fn HasAudio(&self, has: *mut BOOL, is_wanted: *mut BOOL) -> Result<()> {
        let [_, own] = kinds(&self.presentation)?;
        // SAFETY: the same.
        unsafe {
            put(has, own.0.into());
            put(is_wanted, own.1.into());
        }
        Ok(())
    }
    fn IsProtected(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn GetDuration(&self, kind: *const GUID) -> Result<PROPVARIANT> {
        is_time(kind)?;
        let time = duration(&self.presentation).ok_or(Error::from_hresult(MF_E_NOT_FOUND))?;
        Ok(time_variant(time))
    }
    fn GetNumberOfStreams(&self) -> Result<u32> {
        // SAFETY: a call to an object, here and in the others.
        unsafe { self.presentation.GetStreamDescriptorCount() }
    }
    fn GetStreamSelection(&self, index: u32) -> Result<BOOL> {
        Ok(self.stream(index)?.1.into())
    }
    fn SetStreamSelection(&self, index: u32, is_wanted: BOOL) -> Result<()> {
        unsafe {
            match is_wanted.as_bool() {
                true => self.presentation.SelectStream(index),
                false => self.presentation.DeselectStream(index),
            }
        }
    }
    fn GetStreamAttribute(&self, index: u32, key: *const GUID) -> Result<PROPVARIANT> {
        let stream = self.stream(index)?.0;
        item_in(&stream.cast()?, key).or_else(|_| item_in(&source::type_of(&stream)?.cast()?, key))
    }
    fn GetPresentationAttribute(&self, key: *const GUID) -> Result<PROPVARIANT> {
        item_in(&self.presentation.cast()?, key)
    }
    fn GetCharacteristics(&self) -> Result<u32> {
        let own = MFP_MEDIAITEM_CAN_SEEK.0 | MFP_MEDIAITEM_CAN_PAUSE.0;
        Ok(own as u32)
    }
    fn SetStreamSink(&self, index: u32, sink: Ref<IUnknown>) -> Result<()> {
        self.stream(index)?;
        let mut sinks = lock(&self.sinks);
        sinks.retain(|own| own.0 != index);
        sinks.extend(sink.cloned().map(|sink| (index, sink)));
        Ok(())
    }
    fn GetMetadata(&self) -> Result<IPropertyStore> {
        fail(E_NOTIMPL)
    }
}

// --- The player ---

struct State {
    phase: MFP_MEDIAPLAYER_STATE,
    item: Option<Free<IMFPMediaItem>>,
    movie: Option<Movie>,
    rate: f32,
    balance: f32,
    volume: f32,
    /// Whether the next change of place is one that the program has asked for.
    is_seeking: bool,
}

struct Core {
    state: Mutex<State>,
    stage: Stage,
    window: usize,
    callback: Option<Free<IMFPMediaPlayerCallback>>,
    /// The window that takes the news to the thread that made it.
    post: usize,
    queue: u32,
    /// Without counting it, because it is the one that has this.
    player: Mutex<usize>,
}

#[implement(IMFPMediaPlayer)]
struct MediaPlayer {
    core: Arc<Core>,
}

/// What the program is told. Each kind of news has different things after the item.
#[repr(C)]
struct News {
    header: MFP_EVENT_HEADER,
    item: *mut c_void,
    extra: usize,
}

struct Told {
    core: Arc<Core>,
    kind: MFP_EVENT_TYPE,
    status: HRESULT,
    phase: MFP_MEDIAPLAYER_STATE,
    item: Option<Free<IMFPMediaItem>>,
    extra: usize,
}

impl Told {
    fn deliver(self) {
        let Some(callback) = &self.core.callback else {
            return;
        };
        let player = *lock(&self.core.player) as *mut c_void;
        if player.is_null() {
            return;
        }
        // SAFETY: the player says when it goes, and it is not told anything else after that. What
        // is given is only lent.
        unsafe {
            let news = News {
                header: MFP_EVENT_HEADER {
                    eEventType: self.kind,
                    hrEvent: self.status,
                    pMediaPlayer: std::mem::transmute_copy(&player),
                    eState: self.phase,
                    pPropertyStore: std::mem::zeroed(),
                },
                item: self
                    .item
                    .as_ref()
                    .map_or(std::ptr::null_mut(), |item| item.0.as_raw()),
                extra: self.extra,
            };
            callback.0.OnMediaPlayerEvent(&news.header);
            std::mem::forget(news);
        }
    }
}

const NEWS: u32 = WM_APP + 1;

unsafe extern "system" fn receive(window: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // SAFETY: only we send that message, with one of these.
    unsafe {
        if message == NEWS {
            let told = Box::from_raw(b.0 as *mut Told);
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| told.deliver()));
            return LRESULT(0);
        }
        DefWindowProcW(window, message, a, b)
    }
}

fn post_window() -> HWND {
    const NAME: PCWSTR = w!("MFPlay news");
    static CLASS: OnceLock<u16> = OnceLock::new();
    // SAFETY: the class stays as long as the library.
    unsafe {
        CLASS.get_or_init(|| {
            work::stay();
            let class = WNDCLASSW {
                lpfnWndProc: Some(receive),
                lpszClassName: NAME,
                ..Default::default()
            };
            RegisterClassW(&class)
        });
        let parent = Some(HWND_MESSAGE);
        let (style, more) = (WINDOW_STYLE(0), WINDOW_EX_STYLE(0));
        CreateWindowExW(
            more, NAME, None, style, 0, 0, 0, 0, parent, None, None, None,
        )
        .unwrap_or_default()
    }
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Core {}
// SAFETY: the same.
unsafe impl Sync for Core {}

impl Core {
    fn tell(self: &Arc<Self>, kind: MFP_EVENT_TYPE, status: HRESULT, extra: usize) {
        let state = lock(&self.state);
        let (phase, item) = (state.phase, state.item.clone());
        drop(state);
        self.tell_about(kind, status, phase, item, extra);
    }

    fn tell_about(
        self: &Arc<Self>,
        kind: MFP_EVENT_TYPE,
        status: HRESULT,
        phase: MFP_MEDIAPLAYER_STATE,
        item: Option<Free<IMFPMediaItem>>,
        extra: usize,
    ) {
        if self.callback.is_none() {
            return;
        }
        let told = Told {
            core: self.clone(),
            kind,
            status,
            phase,
            item,
            extra,
        };
        if self.post == 0 {
            told.deliver();
            return;
        }
        let told = Box::into_raw(Box::new(told));
        let window = HWND(self.post as *mut c_void);
        // SAFETY: whoever receives it releases it.
        unsafe {
            if PostMessageW(Some(window), NEWS, WPARAM(0), LPARAM(told as isize)).is_err() {
                drop(Box::from_raw(told));
            }
        }
    }

    fn player(&self) -> Option<IMFPMediaPlayer> {
        let player = *lock(&self.player) as *mut c_void;
        // SAFETY: the player erases it before going.
        unsafe { IMFPMediaPlayer::from_raw_borrowed(&player).cloned() }
    }

    fn later(self: &Arc<Self>, work: impl FnOnce(&Arc<Self>) + Send + 'static) -> Result<()> {
        if lock(&self.state).phase == MFP_MEDIAPLAYER_STATE_SHUTDOWN {
            return fail(MF_E_SHUTDOWN);
        }
        let own = self.clone();
        work::run_in(self.queue, move || work(&own)).map(|_| ())
    }

    fn open(
        &self,
        address: Option<String>,
        object: Option<IUnknown>,
        user: usize,
    ) -> Result<IMFPMediaItem> {
        let source = match (&address, &object) {
            (Some(address), _) => source::open(&stream::open(address)?)?,
            (None, Some(object)) => match object.cast::<IMFMediaSource>() {
                Ok(source) => source,
                Err(_) => source::open(&object.cast()?)?,
            },
            _ => return fail(E_INVALIDARG),
        };
        // SAFETY: a call to an object.
        let presentation = unsafe { source.CreatePresentationDescriptor()? };
        Ok(Item {
            player: Mutex::new(self.player()),
            address,
            object,
            user: Mutex::new(user),
            source,
            presentation,
            limits: Mutex::default(),
            sinks: Mutex::default(),
        }
        .into())
    }

    /// Leaves it without anything to play.
    fn clear(&self) {
        let mut state = lock(&self.state);
        let (movie, item) = (state.movie.take(), state.item.take());
        if state.phase != MFP_MEDIAPLAYER_STATE_SHUTDOWN {
            state.phase = MFP_MEDIAPLAYER_STATE_EMPTY;
        }
        drop(state);
        if let Some(movie) = movie {
            movie.player.close();
        }
        self.stage.picture.clear();
        drop(item);
    }

    /// Prepares an item.
    fn set(self: &Arc<Self>, item: Free<IMFPMediaItem>) {
        self.clear();
        let own = Arc::downgrade(self);
        let notify = move |notice| {
            if let Some(core) = own.upgrade() {
                core.hear(notice);
            }
        };
        let make = || -> Result<Movie> {
            let inside = item.0.cast_object_ref::<Item>()?;
            let sinks = lock(&inside.sinks).clone();
            // SAFETY: the same.
            let presentation = unsafe { inside.presentation.Clone()? };
            let source = inside.source.clone();
            Movie::new(source, presentation, &self.stage, &sinks, None, notify)
        };
        let made = make();
        let status = made
            .as_ref()
            .map_or_else(|error| error.code(), |_| HRESULT(0));
        let mut state = lock(&self.state);
        if state.phase == MFP_MEDIAPLAYER_STATE_SHUTDOWN {
            return;
        }
        if let Ok(movie) = made {
            state.movie = Some(movie);
            state.phase = MFP_MEDIAPLAYER_STATE_STOPPED;
            state.item = Some(item.clone());
        }
        let phase = state.phase;
        drop(state);
        self.tell_about(MFP_EVENT_TYPE_MEDIAITEM_SET, status, phase, Some(item), 0);
    }

    fn hear(self: &Arc<Self>, notice: Notice) {
        let change = |phase| {
            let mut state = lock(&self.state);
            if state.phase != MFP_MEDIAPLAYER_STATE_SHUTDOWN {
                state.phase = phase;
            }
            std::mem::take(&mut state.is_seeking)
        };
        let fine = HRESULT(0);
        match notice {
            Notice::Started(place) => {
                let was_seeking = change(MFP_MEDIAPLAYER_STATE_PLAYING);
                let is_place = was_seeking && place.is_some();
                let kind = if is_place {
                    MFP_EVENT_TYPE_POSITION_SET
                } else {
                    MFP_EVENT_TYPE_PLAY
                };
                self.tell(kind, fine, 0);
            }
            Notice::Paused => {
                change(MFP_MEDIAPLAYER_STATE_PAUSED);
                self.tell(MFP_EVENT_TYPE_PAUSE, fine, 0);
            }
            Notice::Seeked(_) => {
                change(MFP_MEDIAPLAYER_STATE_PAUSED);
                self.tell(MFP_EVENT_TYPE_POSITION_SET, fine, 0);
            }
            Notice::Stopped => {
                change(MFP_MEDIAPLAYER_STATE_STOPPED);
                self.tell(MFP_EVENT_TYPE_STOP, fine, 0);
            }
            Notice::RateChanged(rate) => {
                self.tell(MFP_EVENT_TYPE_RATE_SET, fine, rate.to_bits() as usize);
            }
            Notice::Ended => {
                change(MFP_MEDIAPLAYER_STATE_STOPPED);
                self.tell(MFP_EVENT_TYPE_PLAYBACK_ENDED, fine, 0);
            }
            Notice::Failed(status) => {
                change(MFP_MEDIAPLAYER_STATE_STOPPED);
                self.tell(MFP_EVENT_TYPE_ERROR, status, 0);
            }
        }
    }

    fn with(&self, work: impl FnOnce(&mut State, &Movie)) -> Result<()> {
        let mut state = lock(&self.state);
        if state.phase == MFP_MEDIAPLAYER_STATE_SHUTDOWN {
            return fail(MF_E_SHUTDOWN);
        }
        let movie = state
            .movie
            .take()
            .ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?;
        work(&mut state, &movie);
        state.movie = Some(movie);
        Ok(())
    }

    fn play(&self) -> Result<()> {
        self.with(|state, movie| {
            let is_new = state.phase == MFP_MEDIAPLAYER_STATE_STOPPED;
            let limits = state.item.as_ref().and_then(|item| {
                let item = item.0.cast_object_ref::<Item>().ok()?;
                Some(*lock(&item.limits))
            });
            let start = limits.and_then(|limits| limits[0]).unwrap_or(0);
            movie.player.start(is_new.then_some(start));
        })
    }

    fn balance(&self) {
        let (balance, volume) = {
            let state = lock(&self.state);
            (state.balance, state.volume)
        };
        self.stage.volume.change(|levels| {
            levels.master = volume;
            levels.channels[0] = (1.0 - balance).min(1.0);
            if let Some(right) = levels.channels.get_mut(1) {
                *right = (1.0 + balance).min(1.0);
            }
        });
    }
}

/// Makes an item now or in the background, and tells it.
fn create(
    core: &Arc<Core>,
    address: Option<String>,
    object: Option<IUnknown>,
    is_now: bool,
    user: usize,
    target: OutRef<IMFPMediaItem>,
) -> Result<()> {
    if is_now {
        if target.is_null() {
            return fail(E_POINTER);
        }
        return target.write(Some(core.open(address, object, user)?));
    }
    let object = object.map(Free);
    core.later(move |core| {
        let made = core.open(address, object.map(|object| object.0), user);
        let status = made
            .as_ref()
            .map_or_else(|error| error.code(), |_| HRESULT(0));
        let phase = lock(&core.state).phase;
        let item = made.ok().map(Free);
        core.tell_about(MFP_EVENT_TYPE_MEDIAITEM_CREATED, status, phase, item, user);
    })
}

impl IMFPMediaPlayer_Impl for MediaPlayer_Impl {
    fn Play(&self) -> Result<()> {
        self.core.play()
    }
    fn Pause(&self) -> Result<()> {
        self.core.with(|_, movie| movie.player.pause())
    }
    fn Stop(&self) -> Result<()> {
        self.core.with(|_, movie| movie.player.stop())
    }
    fn FrameStep(&self) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn SetPosition(&self, kind: *const GUID, place: *const PROPVARIANT) -> Result<()> {
        is_time(kind)?;
        // SAFETY: the caller guarantees the pointers, here and in the others.
        let place = unsafe { Variant::read(place) }.as_time();
        let place = place.ok_or(Error::from_hresult(E_INVALIDARG))?;
        self.core.with(|state, movie| {
            state.is_seeking = true;
            movie.player.seek(place);
        })
    }
    fn GetPosition(&self, kind: *const GUID) -> Result<PROPVARIANT> {
        is_time(kind)?;
        self.core.with(|_, _| {})?;
        Ok(time_variant(self.core.stage.clock.now()))
    }
    fn GetDuration(&self, kind: *const GUID) -> Result<PROPVARIANT> {
        // SAFETY: a call to our object.
        unsafe { self.GetMediaItem()?.GetDuration(kind) }
    }
    fn SetRate(&self, rate: f32) -> Result<()> {
        source::nearest_rate(rate, std::ptr::null_mut())?;
        self.core.with(|state, movie| {
            state.rate = rate;
            movie.player.set_rate(rate);
        })
    }
    fn GetRate(&self) -> Result<f32> {
        Ok(lock(&self.core.state).rate)
    }
    fn GetSupportedRates(&self, is_forward: BOOL, least: *mut f32, most: *mut f32) -> Result<()> {
        if !is_forward.as_bool() {
            return fail(MF_E_REVERSE_UNSUPPORTED);
        }
        unsafe {
            put(least, source::SLOWEST);
            put(most, source::FASTEST);
        }
        Ok(())
    }
    fn GetState(&self) -> Result<MFP_MEDIAPLAYER_STATE> {
        Ok(lock(&self.core.state).phase)
    }
    fn CreateMediaItemFromURL(
        &self,
        address: &PCWSTR,
        is_now: BOOL,
        user: usize,
        target: OutRef<IMFPMediaItem>,
    ) -> Result<()> {
        let address = unsafe { address.to_string() };
        let address = address.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        create(
            &self.core,
            Some(address),
            None,
            is_now.as_bool(),
            user,
            target,
        )
    }
    fn CreateMediaItemFromObject(
        &self,
        object: Ref<IUnknown>,
        is_now: BOOL,
        user: usize,
        target: OutRef<IMFPMediaItem>,
    ) -> Result<()> {
        let object = object.ok()?.clone();
        create(
            &self.core,
            None,
            Some(object),
            is_now.as_bool(),
            user,
            target,
        )
    }
    fn SetMediaItem(&self, item: Ref<IMFPMediaItem>) -> Result<()> {
        let item = Free(item.ok()?.clone());
        item.0
            .cast_object_ref::<Item>()
            .map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        self.core.later(move |core| core.set(item))
    }
    fn ClearMediaItem(&self) -> Result<()> {
        self.core.later(|core| {
            core.clear();
            core.tell(MFP_EVENT_TYPE_MEDIAITEM_CLEARED, HRESULT(0), 0);
        })
    }
    fn GetMediaItem(&self) -> Result<IMFPMediaItem> {
        let item = lock(&self.core.state).item.clone();
        item.map(|item| item.0)
            .ok_or(Error::from_hresult(MF_E_NOT_FOUND))
    }
    fn GetVolume(&self) -> Result<f32> {
        Ok(lock(&self.core.state).volume)
    }
    fn SetVolume(&self, volume: f32) -> Result<()> {
        if !(0.0..=1.0).contains(&volume) {
            return fail(E_INVALIDARG);
        }
        lock(&self.core.state).volume = volume;
        self.core.balance();
        Ok(())
    }
    fn GetBalance(&self) -> Result<f32> {
        Ok(lock(&self.core.state).balance)
    }
    fn SetBalance(&self, balance: f32) -> Result<()> {
        if !(-1.0..=1.0).contains(&balance) {
            return fail(E_INVALIDARG);
        }
        lock(&self.core.state).balance = balance;
        self.core.balance();
        Ok(())
    }
    fn GetMute(&self) -> Result<BOOL> {
        Ok(self.core.stage.volume.get().is_mute.into())
    }
    fn SetMute(&self, is_mute: BOOL) -> Result<()> {
        self.core
            .stage
            .volume
            .change(|levels| levels.is_mute = is_mute.as_bool());
        Ok(())
    }
    fn GetNativeVideoSize(&self, size: *mut SIZE, shape: *mut SIZE) -> Result<()> {
        // Before the first image, what the file says.
        let item = self.GetMediaItem()?;
        let from_file = || -> Option<[usize; 2]> {
            let item = item.cast_object_ref::<Item>().ok()?;
            let streams = streams_of(&item.presentation).ok()?;
            let kinds = streams
                .iter()
                .filter_map(|stream| source::type_of(&stream.0).ok());
            let kind = kinds.into_iter().find(source::is_video)?;
            let [width, height] = crate::attributes::pair(&kind, &MF_MT_FRAME_SIZE)?;
            Some([width as usize, height as usize])
        };
        let own = self.core.stage.picture.size().or_else(from_file);
        let [width, height] = own.ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?;
        let own = SIZE {
            cx: width as i32,
            cy: height as i32,
        };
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
    fn SetVideoSourceRect(&self, from: *const MFVideoNormalizedRect) -> Result<()> {
        let from = unsafe { from.as_ref() }.ok_or(Error::from_hresult(E_POINTER))?;
        self.core.stage.picture.set_place(Some(sides(from)), None)
    }
    fn GetVideoSourceRect(&self) -> Result<MFVideoNormalizedRect> {
        let ([left, top, right, bottom], _) = self.core.stage.picture.place();
        Ok(MFVideoNormalizedRect {
            left,
            top,
            right,
            bottom,
        })
    }
    fn SetAspectRatioMode(&self, mode: u32) -> Result<()> {
        let keeps = mode & MFVideoARMode_PreservePicture.0 as u32 != 0;
        self.core.stage.picture.set_keeps_shape(keeps);
        Ok(())
    }
    fn GetAspectRatioMode(&self) -> Result<u32> {
        let keeps = self.core.stage.picture.keeps_shape();
        Ok(if keeps {
            MFVideoARMode_PreservePicture.0 as u32
        } else {
            0
        })
    }
    fn GetVideoWindow(&self) -> Result<HWND> {
        Ok(HWND(self.core.window as *mut c_void))
    }
    fn UpdateVideo(&self) -> Result<()> {
        self.core.stage.picture.draw();
        Ok(())
    }
    fn SetBorderColor(&self, color: COLORREF) -> Result<()> {
        self.core.stage.picture.set_border(color);
        Ok(())
    }
    fn GetBorderColor(&self) -> Result<COLORREF> {
        Ok(self.core.stage.picture.border())
    }
    fn InsertEffect(&self, _effect: Ref<IUnknown>, is_optional: BOOL) -> Result<()> {
        if is_optional.as_bool() {
            Ok(())
        } else {
            fail(E_NOTIMPL)
        }
    }
    fn RemoveEffect(&self, _effect: Ref<IUnknown>) -> Result<()> {
        fail(MF_E_NOT_FOUND)
    }
    fn RemoveAllEffects(&self) -> Result<()> {
        Ok(())
    }
    fn Shutdown(&self) -> Result<()> {
        // What is still being opened must not take the player when it is already going.
        *lock(&self.core.player) = 0;
        lock(&self.core.state).phase = MFP_MEDIAPLAYER_STATE_SHUTDOWN;
        self.core.clear();
        Ok(())
    }
}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        *lock(&self.core.player) = 0;
        lock(&self.core.state).phase = MFP_MEDIAPLAYER_STATE_SHUTDOWN;
        self.core.clear();
        let _ = work::release_queue(self.core.queue);
        if self.core.post != 0 {
            // SAFETY: it is ours. From another thread it stays until that one ends.
            let _ = unsafe { DestroyWindow(HWND(self.core.post as *mut c_void)) };
        }
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPCreateMediaPlayer(
    address: PCWSTR,
    plays: BOOL,
    options: i32,
    callback: Ref<IMFPMediaPlayerCallback>,
    window: HWND,
    target: *mut *mut c_void,
) -> HRESULT {
    const ANY_THREAD: i32 = 1;
    guard(|| {
        let callback = callback.cloned().map(Free);
        let is_free = options & ANY_THREAD != 0;
        let post = match callback.is_some() && !is_free {
            true => post_window().0 as usize,
            false => 0,
        };
        let core = Arc::new(Core {
            state: Mutex::new(State {
                phase: MFP_MEDIAPLAYER_STATE_EMPTY,
                item: None,
                movie: None,
                rate: 1.0,
                balance: 0.0,
                volume: 1.0,
                is_seeking: false,
            }),
            stage: Stage::new(window),
            window: window.0 as usize,
            callback,
            post,
            queue: work::allocate_queue(1),
            player: Mutex::new(0),
        });
        let own: IMFPMediaPlayer = MediaPlayer { core: core.clone() }.into();
        *lock(&core.player) = own.as_raw() as usize;
        if !address.is_null() {
            let address = unsafe { address.to_string() };
            let address = address.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
            core.later(move |core| match core.open(Some(address), None, 0) {
                Ok(item) => {
                    let (item, phase) = (Free(item), MFP_MEDIAPLAYER_STATE_EMPTY);
                    let kind = MFP_EVENT_TYPE_MEDIAITEM_CREATED;
                    core.tell_about(kind, HRESULT(0), phase, Some(item.clone()), 0);
                    core.set(item);
                    if plays.as_bool() {
                        let _ = core.play();
                    }
                }
                Err(error) => core.tell(MFP_EVENT_TYPE_MEDIAITEM_CREATED, error.code(), 0),
            })?;
        }
        unsafe {
            if target.is_null() {
                fail(E_POINTER)
            } else {
                give(target, own)
            }
        }
    })
}
