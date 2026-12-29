//! `IMFMediaEngine`: a player that works as the `<video>` of a page. It paints in a window, or
//! gives each image to whoever asks for it in a texture.

use crate::attributes;
use crate::common::*;
use crate::movie::{Movie, Stage, duration, kinds};
use crate::play::Notice;
use crate::screen::fit;
use crate::sinks::sides;
use crate::source::{self, is_video, streams_of, type_of};
use crate::{stream, work};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Imaging::{IWICBitmap, WICBitmapLockWrite, WICRect};
use windows::core::BSTR;

// --- The small objects ---

#[implement(IMFMediaError)]
#[derive(Default)]
struct Failure(Mutex<(u16, HRESULT)>);

impl IMFMediaError_Impl for Failure_Impl {
    fn GetErrorCode(&self) -> u16 {
        lock(&self.0).0
    }
    fn GetExtendedErrorCode(&self) -> Result<()> {
        lock(&self.0).1.ok()
    }
    fn SetErrorCode(&self, error: MF_MEDIA_ENGINE_ERR) -> Result<()> {
        if !(0..=5).contains(&error.0) {
            return fail(E_INVALIDARG);
        }
        lock(&self.0).0 = error.0 as u16;
        Ok(())
    }
    fn SetExtendedErrorCode(&self, error: HRESULT) -> Result<()> {
        lock(&self.0).1 = error;
        Ok(())
    }
}

#[implement(IMFMediaTimeRange)]
#[derive(Default)]
struct Range(Mutex<Vec<[f64; 2]>>);

fn range(end: f64) -> IMFMediaTimeRange {
    let list = if end > 0.0 {
        vec![[0.0, end]]
    } else {
        Vec::new()
    };
    Range(Mutex::new(list)).into()
}

impl Range {
    fn at(&self, index: u32) -> Result<[f64; 2]> {
        let own = lock(&self.0).get(index as usize).copied();
        own.ok_or(Error::from_hresult(E_INVALIDARG))
    }
}

impl IMFMediaTimeRange_Impl for Range_Impl {
    fn GetLength(&self) -> u32 {
        lock(&self.0).len() as u32
    }
    fn GetStart(&self, index: u32) -> Result<f64> {
        Ok(self.at(index)?[0])
    }
    fn GetEnd(&self, index: u32) -> Result<f64> {
        Ok(self.at(index)?[1])
    }
    fn ContainsTime(&self, time: f64) -> BOOL {
        lock(&self.0)
            .iter()
            .any(|[start, end]| (*start..=*end).contains(&time))
            .into()
    }
    fn AddRange(&self, start: f64, end: f64) -> Result<()> {
        if start.is_nan() || end.is_nan() || start > end {
            return fail(E_INVALIDARG);
        }
        let mut list = lock(&self.0);
        list.push([start, end]);
        list.sort_by(|a, b| a[0].total_cmp(&b[0]));
        // Those that touch are one.
        let mut joined: Vec<[f64; 2]> = Vec::new();
        for [start, end] in list.drain(..) {
            match joined.last_mut().filter(|last| start <= last[1]) {
                Some(last) => last[1] = last[1].max(end),
                None => joined.push([start, end]),
            }
        }
        *list = joined;
        Ok(())
    }
    fn Clear(&self) -> Result<()> {
        lock(&self.0).clear();
        Ok(())
    }
}

// --- Which types it can play ---

/// What is known from its name, such as `video/mp4; codecs="avc1.42E01E, mp4a.40.2"`.
fn can_play(kind: &str) -> MF_MEDIA_ENGINE_CANPLAY {
    let kind = kind.to_ascii_lowercase();
    let mut parts = kind.split(';').map(str::trim);
    let codecs: &[&str] = match parts.next().unwrap_or("") {
        "video/mp4" | "audio/mp4" | "video/x-m4v" | "audio/x-m4a" | "video/quicktime" => &[
            "avc1", "avc3", "hvc1", "hev1", "av01", "vp08", "vp09", "mp4a", "mp3", "opus", "flac",
        ],
        "video/webm" | "audio/webm" | "video/x-matroska" | "audio/x-matroska" => &[
            "vp8", "vp08", "vp9", "vp09", "av01", "opus", "vorbis", "avc1",
        ],
        "audio/ogg" | "application/ogg" => &["vorbis", "opus", "flac"],
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => &["1"],
        "audio/mpeg" | "audio/mp3" => &["mp3"],
        "audio/flac" | "audio/x-flac" => &["flac"],
        "audio/aac" | "audio/aacp" => &["mp4a"],
        "video/avi" | "video/x-msvideo" => &[],
        _ => return MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED,
    };
    let Some(wanted) = parts.find_map(|part| part.strip_prefix("codecs=")) else {
        return MF_MEDIA_ENGINE_CANPLAY_MAYBE;
    };
    let names = wanted.trim_matches(['"', '\'']).split(',').map(str::trim);
    // Of the ones that go in MP4, 40 is AAC, and 69 and 6B are MP3.
    let is_known = |name: &str| {
        let (family, rest) = name.split_once('.').unwrap_or((name, ""));
        let is_sound = ["", "40", "67", "69", "6b"].iter().any(|own| {
            rest.strip_prefix(own)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        });
        codecs.contains(&family) && (family != "mp4a" || is_sound)
    };
    match names.into_iter().all(is_known) {
        true => MF_MEDIA_ENGINE_CANPLAY_PROBABLY,
        false => MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED,
    }
}

// --- The player ---

type News = MF_MEDIA_ENGINE_EVENT;

struct State {
    address: String,
    bytes: Option<Free<IMFByteStream>>,
    elements: Option<Free<IMFMediaEngineSrcElements>>,
    network: MF_MEDIA_ENGINE_NETWORK,
    ready: MF_MEDIA_ENGINE_READY,
    preload: MF_MEDIA_ENGINE_PRELOAD,
    error: Option<(u16, HRESULT)>,
    /// Which of the loads this is: what comes from the previous ones is no longer listened to.
    load: u64,
    source: Option<Free<IMFMediaSource>>,
    presentation: Option<Free<IMFPresentationDescriptor>>,
    movie: Option<Movie>,
    duration: f64,
    is_paused: bool,
    is_ended: bool,
    seeking: Option<f64>,
    auto_plays: bool,
    loops: bool,
    rate: f64,
    default_rate: f64,
    volume: f64,
    balance: f64,
    is_mute: bool,
    marker: Option<f64>,
    has_timer: bool,
    is_over: bool,
}

struct Core {
    state: Mutex<State>,
    stage: Stage,
    callback: Free<IMFMediaEngineNotify>,
    is_audio_only: bool,
    is_always_mute: bool,
    queue: u32,
    /// The images that have already been told in `OnVideoStreamTick`.
    seen: AtomicU64,
}

#[implement(IMFMediaEngineEx)]
struct Engine(Arc<Core>);

impl Drop for Engine {
    fn drop(&mut self) {
        self.0.shut_down();
        let _ = work::release_queue(self.0.queue);
    }
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Core {}
// SAFETY: the same.
unsafe impl Sync for Core {}

fn seconds(time: i64) -> f64 {
    time as f64 / SECOND as f64
}

impl Core {
    fn later(self: &Arc<Self>, work: impl FnOnce(&Arc<Self>) + Send + 'static) {
        if !lock(&self.state).is_over {
            let own = self.clone();
            let _ = work::run_in(self.queue, move || work(&own));
        }
    }

    /// Tells something in order, always from the same place and never while something is held.
    fn tell(self: &Arc<Self>, news: News) {
        self.tell_with(news, 0, 0);
    }

    fn tell_with(self: &Arc<Self>, news: News, first: usize, second: u32) {
        self.later(move |core| {
            if !lock(&core.state).is_over {
                // SAFETY: a call to an object of the program.
                let _ = unsafe { core.callback.0.EventNotify(news.0 as u32, first, second) };
            }
        });
    }

    fn check(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        let state = lock(&self.state);
        if state.is_over {
            fail(MF_E_SHUTDOWN)
        } else {
            Ok(state)
        }
    }

    /// Leaves it without anything, and says which load the next one is.
    fn empty(self: &Arc<Self>) -> u64 {
        let mut state = lock(&self.state);
        state.load += 1;
        let load = state.load;
        let (movie, source) = (state.movie.take(), state.source.take());
        state.presentation = None;
        let had_something = state.network != MF_MEDIA_ENGINE_NETWORK_EMPTY;
        state.network = MF_MEDIA_ENGINE_NETWORK_EMPTY;
        state.ready = MF_MEDIA_ENGINE_READY_HAVE_NOTHING;
        (state.error, state.seeking, state.is_ended) = (None, None, false);
        state.duration = f64::NAN;
        drop(state);
        if let Some(movie) = movie {
            movie.player.close();
        }
        if let Some(source) = source {
            // SAFETY: a call to an object.
            let _ = unsafe { source.0.Shutdown() };
        }
        self.stage.picture.clear();
        if had_something {
            self.tell(MF_MEDIA_ENGINE_EVENT_ABORT);
            self.tell(MF_MEDIA_ENGINE_EVENT_EMPTIED);
        }
        load
    }

    fn shut_down(self: &Arc<Self>) {
        let was_over = std::mem::replace(&mut lock(&self.state).is_over, true);
        if !was_over {
            self.empty();
        }
    }

    fn load(self: &Arc<Self>) {
        let load = self.empty();
        let mut state = lock(&self.state);
        state.network = MF_MEDIA_ENGINE_NETWORK_LOADING;
        state.is_paused = true;
        state.rate = state.default_rate;
        let (address, bytes) = (state.address.clone(), state.bytes.clone());
        let elements = state.elements.clone();
        drop(state);
        self.tell(MF_MEDIA_ENGINE_EVENT_LOADSTART);
        self.later(move |core| {
            let addresses = match (&elements, address.is_empty() && bytes.is_none()) {
                (Some(elements), true) => playable(&elements.0),
                _ => vec![address],
            };
            let open = |address: &String| -> Result<IMFMediaSource> {
                match &bytes {
                    Some(bytes) => source::open(&bytes.0),
                    None => source::open(&stream::open(address)?),
                }
            };
            let mut result = fail(MF_E_UNSUPPORTED_BYTESTREAM_TYPE);
            for address in &addresses {
                // SAFETY: a call to an object.
                let one = open(address)
                    .and_then(|own| Ok((unsafe { own.CreatePresentationDescriptor()? }, own)));
                result = one.and_then(|(presentation, source)| {
                    core.begin(load, source, presentation, None)
                });
                if result.is_ok() {
                    break;
                }
            }
            if let Err(error) = result {
                core.fail(load, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED, error.code());
            }
        });
    }

    fn fail(self: &Arc<Self>, load: u64, kind: MF_MEDIA_ENGINE_ERR, status: HRESULT) {
        let mut state = lock(&self.state);
        if state.load != load {
            return;
        }
        state.error = Some((kind.0 as u16, status));
        state.network = match kind {
            MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED => MF_MEDIA_ENGINE_NETWORK_NO_SOURCE,
            _ => MF_MEDIA_ENGINE_NETWORK_IDLE,
        };
        drop(state);
        self.tell_with(
            MF_MEDIA_ENGINE_EVENT_ERROR,
            kind.0 as usize,
            status.0 as u32,
        );
    }

    /// Prepares a file, from the start or from where another choice of streams was.
    fn begin(
        self: &Arc<Self>,
        load: u64,
        source: IMFMediaSource,
        presentation: IMFPresentationDescriptor,
        place: Option<i64>,
    ) -> Result<()> {
        let own = Arc::downgrade(self);
        let notify = move |notice| {
            if let Some(core) = own.upgrade() {
                core.hear(load, notice);
            }
        };
        if self.is_audio_only {
            for (index, (stream, _)) in streams_of(&presentation)?.into_iter().enumerate() {
                if is_video(&type_of(&stream)?) {
                    // SAFETY: the same.
                    unsafe { presentation.DeselectStream(index as u32)? };
                }
            }
        }
        // SAFETY: the same.
        let chosen = unsafe { presentation.Clone()? };
        let movie = Movie::new(source.clone(), chosen, &self.stage, &[], None, notify)?;
        let mut state = lock(&self.state);
        if state.load != load || state.is_over {
            drop(state);
            movie.player.close();
            // SAFETY: the same.
            let _ = unsafe { source.Shutdown() };
            return Ok(());
        }
        state.duration = duration(&presentation).map_or(f64::INFINITY, seconds);
        movie.player.set_rate(state.rate as f32);
        // It is ready when its first image is seen.
        movie.player.seek(place.unwrap_or(0));
        state.movie = Some(movie);
        state.source = Some(Free(source));
        state.presentation = Some(Free(presentation));
        state.network = MF_MEDIA_ENGINE_NETWORK_IDLE;
        if place.is_none() {
            state.ready = MF_MEDIA_ENGINE_READY_HAVE_METADATA;
            drop(state);
            self.tell(MF_MEDIA_ENGINE_EVENT_DURATIONCHANGE);
            self.tell(MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA);
        }
        Ok(())
    }

    /// What the player says.
    fn hear(self: &Arc<Self>, load: u64, notice: Notice) {
        let mut state = lock(&self.state);
        if state.load != load || state.is_over {
            return;
        }
        // The speed is said when it is asked for, and may come before the first image.
        if let Notice::RateChanged(_) = notice {
            return;
        }
        let was_seeking = state.seeking.is_some();
        if state.ready.0 < MF_MEDIA_ENGINE_READY_HAVE_ENOUGH_DATA.0
            && matches!(notice, Notice::Started(_) | Notice::Seeked(_))
        {
            state.ready = MF_MEDIA_ENGINE_READY_HAVE_ENOUGH_DATA;
            let has_video = state.movie.as_ref().is_some_and(|movie| movie.has_video);
            let starts = state.is_paused && state.auto_plays;
            if starts {
                state.is_paused = false;
            }
            let is_playing = !state.is_paused;
            if is_playing && !matches!(notice, Notice::Started(_)) {
                state
                    .movie
                    .iter()
                    .for_each(|movie| movie.player.start(None));
            }
            state.seeking = None;
            drop(state);
            self.tell(MF_MEDIA_ENGINE_EVENT_LOADEDDATA);
            if has_video {
                self.tell(MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY);
            }
            self.tell(MF_MEDIA_ENGINE_EVENT_CANPLAY);
            self.tell(MF_MEDIA_ENGINE_EVENT_CANPLAYTHROUGH);
            if starts {
                self.tell(MF_MEDIA_ENGINE_EVENT_PLAY);
            }
            if was_seeking {
                self.tell(MF_MEDIA_ENGINE_EVENT_SEEKED);
            }
            if is_playing && matches!(notice, Notice::Started(_)) {
                self.tell(MF_MEDIA_ENGINE_EVENT_PLAYING);
                self.start_timer();
            }
            return;
        }
        match notice {
            Notice::Started(place) => {
                let seeked = was_seeking && place.is_some();
                if place.is_some() {
                    state.seeking = None;
                }
                drop(state);
                if seeked {
                    self.tell(MF_MEDIA_ENGINE_EVENT_SEEKED);
                    self.tell(MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
                }
                self.tell(MF_MEDIA_ENGINE_EVENT_PLAYING);
                self.start_timer();
            }
            Notice::Seeked(_) => {
                state.seeking = None;
                drop(state);
                if was_seeking {
                    self.tell(MF_MEDIA_ENGINE_EVENT_SEEKED);
                    self.tell(MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
                }
            }
            Notice::Ended => {
                if state.loops {
                    state.seeking = Some(0.0);
                    state
                        .movie
                        .iter()
                        .for_each(|movie| movie.player.start(Some(0)));
                    drop(state);
                    self.tell(MF_MEDIA_ENGINE_EVENT_SEEKING);
                    return;
                }
                (state.is_ended, state.is_paused) = (true, true);
                drop(state);
                self.tell(MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
                self.tell(MF_MEDIA_ENGINE_EVENT_PAUSE);
                self.tell(MF_MEDIA_ENGINE_EVENT_ENDED);
            }
            Notice::Failed(status) => {
                state.is_paused = true;
                drop(state);
                self.fail(load, MF_MEDIA_ENGINE_ERR_DECODE, status);
            }
            Notice::Paused | Notice::Stopped | Notice::RateChanged(_) => {}
        }
    }

    /// Tells the time a few times each second, while it plays.
    fn start_timer(self: &Arc<Self>) {
        if std::mem::replace(&mut lock(&self.state).has_timer, true) {
            return;
        }
        const EACH: Duration = Duration::from_millis(50);
        const TOLD: u32 = 5;
        let own = Arc::downgrade(self);
        work::thread("mf engine", move || {
            for turn in 1.. {
                std::thread::sleep(EACH);
                let Some(core) = own.upgrade() else {
                    return;
                };
                let now = core.now();
                let mut state = lock(&core.state);
                if state.is_paused || state.is_over {
                    state.has_timer = false;
                    return;
                }
                let has_marker = state.marker.take_if(|marker| *marker <= now).is_some();
                drop(state);
                if has_marker {
                    core.tell(MF_MEDIA_ENGINE_EVENT_TIMELINE_MARKER);
                }
                if turn % TOLD == 0 {
                    core.tell(MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
                }
            }
        });
    }

    fn now(&self) -> f64 {
        let state = lock(&self.state);
        if state.movie.is_none() {
            return 0.0;
        }
        let limit = if state.duration.is_finite() {
            state.duration
        } else {
            f64::MAX
        };
        if state.is_ended {
            return limit;
        }
        state
            .seeking
            .unwrap_or_else(|| seconds(self.stage.clock.now()))
            .clamp(0.0, limit)
    }

    fn sound(self: &Arc<Self>, state: &State) {
        self.stage.volume.change(|levels| {
            levels.master = state.volume as f32;
            levels.is_mute = state.is_mute || self.is_always_mute;
            let balance = state.balance as f32;
            levels.channels[0] = (1.0 - balance).min(1.0);
            if let Some(right) = levels.channels.get_mut(1) {
                *right = (1.0 + balance).min(1.0);
            }
        });
    }

    fn seek(self: &Arc<Self>, time: f64) -> Result<()> {
        let mut state = self.check()?;
        if time.is_nan() {
            return fail(E_INVALIDARG);
        }
        let time = time.max(0.0).min(if state.duration.is_nan() {
            0.0
        } else {
            state.duration
        });
        let was_ended = std::mem::replace(&mut state.is_ended, false);
        let Some(movie) = &state.movie else {
            return fail(MF_E_INVALIDREQUEST);
        };
        let place = (time * SECOND as f64) as i64;
        match state.is_paused || was_ended {
            true => movie.player.seek(place),
            false => movie.player.start(Some(place)),
        }
        state.seeking = Some(time);
        drop(state);
        self.tell(MF_MEDIA_ENGINE_EVENT_SEEKING);
        Ok(())
    }

    fn presentation(&self) -> Result<IMFPresentationDescriptor> {
        let own = self.check()?.presentation.clone();
        own.map(|own| own.0)
            .ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))
    }
}

/// The addresses of a list that may be played.
fn playable(elements: &IMFMediaEngineSrcElements) -> Vec<String> {
    // SAFETY: calls to objects.
    unsafe {
        let count = elements.GetLength();
        let one = |index| {
            let kind = elements.GetType(index).unwrap_or_default().to_string();
            let is_good =
                kind.is_empty() || can_play(&kind) != MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED;
            let address = elements.GetURL(index).ok()?.to_string();
            is_good.then_some(address)
        };
        (0..count).filter_map(one).collect()
    }
}

// --- To the texture of the program ---

/// The image inside a place, with a border if it does not have the same shape. Four bytes per
/// pixel, blue first.
fn painted(
    core: &Core,
    from: *const MFVideoNormalizedRect,
    [width, height]: [usize; 2],
    border: *const MFARGB,
) -> Result<Vec<u8>> {
    // SAFETY: the caller guarantees the pointers.
    let (from, border) = unsafe { (from.as_ref().map(sides), border.as_ref().copied()) };
    let from = from.unwrap_or([0.0, 0.0, 1.0, 1.0]);
    let none = Error::from_hresult(MF_E_INVALIDREQUEST);
    let size = core.stage.picture.size().ok_or(none.clone())?;
    let area = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    let inside = fit(size, from, area);
    let wide = (inside.right - inside.left) as usize;
    let high = (inside.bottom - inside.top) as usize;
    let mut own = core.stage.picture.render(from, wide, high).ok_or(none)?;
    own.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
    if [wide, high] == [width, height] {
        return Ok(own);
    }
    let border = border.unwrap_or(MFARGB {
        rgbBlue: 0,
        rgbGreen: 0,
        rgbRed: 0,
        rgbAlpha: 255,
    });
    let border = [
        border.rgbBlue,
        border.rgbGreen,
        border.rgbRed,
        border.rgbAlpha,
    ];
    let mut whole = border.repeat(width * height);
    for (line, from) in own.chunks_exact(wide * 4).enumerate() {
        let start = ((inside.top as usize + line) * width + inside.left as usize) * 4;
        whole[start..start + from.len()].copy_from_slice(from);
    }
    Ok(whole)
}

/// The place that is asked for, inside what there is.
fn place(to: *const RECT, width: u32, height: u32) -> Result<RECT> {
    let whole = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    // SAFETY: the caller guarantees the pointer.
    let to = unsafe { to.as_ref() }.copied().unwrap_or(whole);
    let is_inside = to.left >= 0 && to.top >= 0 && to.right <= whole.right;
    let is_good =
        is_inside && to.bottom <= whole.bottom && to.left < to.right && to.top < to.bottom;
    if is_good { Ok(to) } else { fail(E_INVALIDARG) }
}

fn transfer(
    core: &Core,
    target: &IUnknown,
    from: *const MFVideoNormalizedRect,
    to: *const RECT,
    border: *const MFARGB,
) -> Result<()> {
    if let Ok(bitmap) = target.cast::<IWICBitmap>() {
        return to_bitmap(core, &bitmap, from, to, border);
    }
    let texture: ID3D11Texture2D = target.cast()?;
    // SAFETY: calls to objects, with data that is there while they last.
    unsafe {
        let mut shape = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut shape);
        // The ones that have red before blue, and the ones that have it after.
        let is_red_first = match shape.Format.0 {
            27..=29 => true,
            87 | 88 | 90 | 91 | 92 | 93 => false,
            _ => return fail(E_INVALIDARG),
        };
        let to = place(to, shape.Width, shape.Height)?;
        let size = [(to.right - to.left) as usize, (to.bottom - to.top) as usize];
        let mut pixels = painted(core, from, size, border)?;
        if is_red_first {
            pixels
                .chunks_exact_mut(4)
                .for_each(|pixel| pixel.swap(0, 2));
        }
        let place = D3D11_BOX {
            left: to.left as u32,
            top: to.top as u32,
            front: 0,
            right: to.right as u32,
            bottom: to.bottom as u32,
            back: 1,
        };
        let context = texture.GetDevice()?.GetImmediateContext()?;
        let (line, data) = (size[0] as u32 * 4, pixels.as_ptr().cast());
        context.UpdateSubresource(&texture, 0, Some(&place), data, line, 0);
    }
    Ok(())
}

fn to_bitmap(
    core: &Core,
    bitmap: &IWICBitmap,
    from: *const MFVideoNormalizedRect,
    to: *const RECT,
    border: *const MFARGB,
) -> Result<()> {
    // SAFETY: the same.
    unsafe {
        let (mut width, mut height) = (0, 0);
        bitmap.GetSize(&mut width, &mut height)?;
        let to = place(to, width, height)?;
        let size = [(to.right - to.left) as usize, (to.bottom - to.top) as usize];
        let pixels = painted(core, from, size, border)?;
        let area = WICRect {
            X: to.left,
            Y: to.top,
            Width: to.right - to.left,
            Height: to.bottom - to.top,
        };
        let locked = bitmap.Lock(&area, WICBitmapLockWrite.0 as u32)?;
        let (mut count, mut first) = (0, std::ptr::null_mut());
        locked.GetDataPointer(&mut count, &mut first)?;
        let line = locked.GetStride()? as usize;
        // With four bytes per pixel, which are the ones that are told that they can be used.
        if line < size[0] * 4 || (count as usize) < line * (size[1] - 1) + size[0] * 4 {
            return fail(E_INVALIDARG);
        }
        for (index, from) in pixels.chunks_exact(size[0] * 4).enumerate() {
            first
                .add(index * line)
                .copy_from_nonoverlapping(from.as_ptr(), from.len());
        }
    }
    Ok(())
}

// --- What the program calls ---

impl IMFMediaEngine_Impl for Engine_Impl {
    fn GetError(&self) -> Result<IMFMediaError> {
        // Without an error there is no object, which is not a failure.
        let own = self.0.check()?.error;
        own.map(|own| Failure(Mutex::new(own)).into())
            .ok_or(Error::empty())
    }
    fn SetErrorCode(&self, error: MF_MEDIA_ENGINE_ERR) -> Result<()> {
        let own = (error.0 as u16, HRESULT(0));
        self.0.check()?.error = (error.0 != 0).then_some(own);
        Ok(())
    }
    fn SetSourceElements(&self, elements: Ref<IMFMediaEngineSrcElements>) -> Result<()> {
        let mut state = self.0.check()?;
        state.elements = elements.cloned().map(Free);
        let is_new = state.address.is_empty() && state.bytes.is_none();
        drop(state);
        if is_new && elements.is_some() {
            self.0.load();
        }
        Ok(())
    }
    fn SetSource(&self, address: &BSTR) -> Result<()> {
        let mut state = self.0.check()?;
        state.address = address.to_string();
        state.bytes = None;
        let is_empty = state.address.is_empty();
        drop(state);
        if is_empty {
            self.0.empty();
        } else {
            self.0.load();
        }
        Ok(())
    }
    fn GetCurrentSource(&self) -> Result<BSTR> {
        Ok(BSTR::from(self.0.check()?.address.as_str()))
    }
    fn GetNetworkState(&self) -> u16 {
        lock(&self.0.state).network.0 as u16
    }
    fn GetPreload(&self) -> MF_MEDIA_ENGINE_PRELOAD {
        lock(&self.0.state).preload
    }
    fn SetPreload(&self, preload: MF_MEDIA_ENGINE_PRELOAD) -> Result<()> {
        self.0.check()?.preload = preload;
        Ok(())
    }
    fn GetBuffered(&self) -> Result<IMFMediaTimeRange> {
        self.GetSeekable()
    }
    fn Load(&self) -> Result<()> {
        let state = self.0.check()?;
        let has_one =
            !state.address.is_empty() || state.bytes.is_some() || state.elements.is_some();
        drop(state);
        if has_one {
            self.0.load();
        }
        Ok(())
    }
    fn CanPlayType(&self, kind: &BSTR) -> Result<MF_MEDIA_ENGINE_CANPLAY> {
        Ok(can_play(&kind.to_string()))
    }
    fn GetReadyState(&self) -> u16 {
        lock(&self.0.state).ready.0 as u16
    }
    fn IsSeeking(&self) -> BOOL {
        lock(&self.0.state).seeking.is_some().into()
    }
    fn GetCurrentTime(&self) -> f64 {
        self.0.now()
    }
    fn SetCurrentTime(&self, time: f64) -> Result<()> {
        self.0.seek(time)
    }
    fn GetStartTime(&self) -> f64 {
        0.0
    }
    fn GetDuration(&self) -> f64 {
        lock(&self.0.state).duration
    }
    fn IsPaused(&self) -> BOOL {
        lock(&self.0.state).is_paused.into()
    }
    fn GetDefaultPlaybackRate(&self) -> f64 {
        lock(&self.0.state).default_rate
    }
    fn SetDefaultPlaybackRate(&self, rate: f64) -> Result<()> {
        source::nearest_rate(rate as f32, std::ptr::null_mut())?;
        self.0.check()?.default_rate = rate;
        self.0.tell(MF_MEDIA_ENGINE_EVENT_RATECHANGE);
        Ok(())
    }
    fn GetPlaybackRate(&self) -> f64 {
        lock(&self.0.state).rate
    }
    fn SetPlaybackRate(&self, rate: f64) -> Result<()> {
        source::nearest_rate(rate as f32, std::ptr::null_mut())?;
        let mut state = self.0.check()?;
        state.rate = rate;
        state
            .movie
            .iter()
            .for_each(|movie| movie.player.set_rate(rate as f32));
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_RATECHANGE);
        Ok(())
    }
    fn GetPlayed(&self) -> Result<IMFMediaTimeRange> {
        drop(self.0.check()?);
        Ok(range(self.0.now()))
    }
    fn GetSeekable(&self) -> Result<IMFMediaTimeRange> {
        Ok(range(self.0.check()?.duration))
    }
    fn IsEnded(&self) -> BOOL {
        lock(&self.0.state).is_ended.into()
    }
    fn GetAutoPlay(&self) -> BOOL {
        lock(&self.0.state).auto_plays.into()
    }
    fn SetAutoPlay(&self, plays: BOOL) -> Result<()> {
        self.0.check()?.auto_plays = plays.as_bool();
        Ok(())
    }
    fn GetLoop(&self) -> BOOL {
        lock(&self.0.state).loops.into()
    }
    fn SetLoop(&self, loops: BOOL) -> Result<()> {
        self.0.check()?.loops = loops.as_bool();
        Ok(())
    }
    fn Play(&self) -> Result<()> {
        let mut state = self.0.check()?;
        if !std::mem::replace(&mut state.is_paused, false) {
            return Ok(());
        }
        let was_ended = std::mem::replace(&mut state.is_ended, false);
        if was_ended {
            state.seeking = Some(0.0);
        }
        // If it is not ready yet, it starts when it is.
        if state.ready == MF_MEDIA_ENGINE_READY_HAVE_ENOUGH_DATA {
            let place = was_ended.then_some(0);
            state
                .movie
                .iter()
                .for_each(|movie| movie.player.start(place));
        }
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_PLAY);
        if was_ended {
            self.0.tell(MF_MEDIA_ENGINE_EVENT_SEEKING);
        }
        Ok(())
    }
    fn Pause(&self) -> Result<()> {
        let mut state = self.0.check()?;
        if std::mem::replace(&mut state.is_paused, true) {
            return Ok(());
        }
        state.movie.iter().for_each(|movie| movie.player.pause());
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_TIMEUPDATE);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_PAUSE);
        Ok(())
    }
    fn GetMuted(&self) -> BOOL {
        lock(&self.0.state).is_mute.into()
    }
    fn SetMuted(&self, is_mute: BOOL) -> Result<()> {
        let mut state = self.0.check()?;
        state.is_mute = is_mute.as_bool();
        self.0.sound(&state);
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_VOLUMECHANGE);
        Ok(())
    }
    fn GetVolume(&self) -> f64 {
        lock(&self.0.state).volume
    }
    fn SetVolume(&self, volume: f64) -> Result<()> {
        if !(0.0..=1.0).contains(&volume) {
            return fail(E_INVALIDARG);
        }
        let mut state = self.0.check()?;
        state.volume = volume;
        self.0.sound(&state);
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_VOLUMECHANGE);
        Ok(())
    }
    fn HasVideo(&self) -> BOOL {
        let state = lock(&self.0.state);
        state
            .movie
            .as_ref()
            .is_some_and(|movie| movie.has_video)
            .into()
    }
    fn HasAudio(&self) -> BOOL {
        let state = lock(&self.0.state);
        state
            .movie
            .as_ref()
            .is_some_and(|movie| movie.has_audio)
            .into()
    }
    fn GetNativeVideoSize(&self, width: *mut u32, height: *mut u32) -> Result<()> {
        let [own_width, own_height] = match self.0.stage.picture.size() {
            Some(size) => size.map(|side| side as u32),
            // Before the first image, what the file says.
            None => {
                let streams = streams_of(&self.0.presentation()?)?;
                let kinds = streams.iter().filter_map(|stream| type_of(&stream.0).ok());
                let size = kinds
                    .filter(is_video)
                    .find_map(|kind| attributes::pair(&kind, &MF_MT_FRAME_SIZE));
                size.ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?
            }
        };
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(width, own_width);
            put(height, own_height);
        }
        Ok(())
    }
    fn GetVideoAspectRatio(&self, width: *mut u32, height: *mut u32) -> Result<()> {
        let mut own = [0; 2];
        self.GetNativeVideoSize(&mut own[0], &mut own[1])?;
        let (mut most, mut rest) = (own[0], own[1]);
        while rest != 0 {
            (most, rest) = (rest, most % rest);
        }
        // SAFETY: the same.
        unsafe {
            put(width, own[0] / most.max(1));
            put(height, own[1] / most.max(1));
        }
        Ok(())
    }
    fn Shutdown(&self) -> Result<()> {
        drop(self.0.check()?);
        self.0.shut_down();
        Ok(())
    }
    fn TransferVideoFrame(
        &self,
        target: Ref<IUnknown>,
        from: *const MFVideoNormalizedRect,
        to: *const RECT,
        border: *const MFARGB,
    ) -> Result<()> {
        drop(self.0.check()?);
        transfer(&self.0, target.ok()?, from, to, border)
    }
    fn OnVideoStreamTick(&self) -> Result<i64> {
        drop(self.0.check()?);
        let count = self.0.stage.picture.count();
        if self.0.stage.picture.size().is_none() || self.0.seen.swap(count, Relaxed) == count {
            return fail(S_FALSE);
        }
        Ok(self.0.stage.picture.time())
    }
}

impl IMFMediaEngineEx_Impl for Engine_Impl {
    fn SetSourceFromByteStream(&self, bytes: Ref<IMFByteStream>, address: &BSTR) -> Result<()> {
        let bytes = bytes.ok()?.clone();
        let mut state = self.0.check()?;
        state.address = address.to_string();
        state.bytes = Some(Free(bytes));
        drop(state);
        self.0.load();
        Ok(())
    }
    fn GetStatistics(&self, which: MF_MEDIA_ENGINE_STATISTIC) -> Result<PROPVARIANT> {
        drop(self.0.check()?);
        let number = |value: u64| Ok(Variant::new(Variant::UI4, value).into_windows());
        match which {
            MF_MEDIA_ENGINE_STATISTIC_FRAMES_RENDERED => number(self.0.stage.picture.count()),
            MF_MEDIA_ENGINE_STATISTIC_FRAMES_DROPPED
            | MF_MEDIA_ENGINE_STATISTIC_FRAMES_CORRUPTED => number(0),
            _ => fail(E_NOTIMPL),
        }
    }
    fn UpdateVideoStream(
        &self,
        from: *const MFVideoNormalizedRect,
        to: *const RECT,
        border: *const MFARGB,
    ) -> Result<()> {
        drop(self.0.check()?);
        // SAFETY: the caller guarantees the pointers.
        let (from, to, border) = unsafe { (from.as_ref(), to.as_ref(), border.as_ref()) };
        if let Some(border) = border {
            let [red, green, blue] =
                [border.rgbRed, border.rgbGreen, border.rgbBlue].map(|part| part as u32);
            let color = red | green << 8 | blue << 16;
            self.0
                .stage
                .picture
                .set_border(windows::Win32::Foundation::COLORREF(color));
        }
        self.0.stage.picture.set_place(from.map(sides), to.copied())
    }
    fn GetBalance(&self) -> f64 {
        lock(&self.0.state).balance
    }
    fn SetBalance(&self, balance: f64) -> Result<()> {
        if !(-1.0..=1.0).contains(&balance) {
            return fail(E_INVALIDARG);
        }
        let mut state = self.0.check()?;
        state.balance = balance;
        self.0.sound(&state);
        drop(state);
        self.0.tell(MF_MEDIA_ENGINE_EVENT_BALANCECHANGE);
        Ok(())
    }
    fn IsPlaybackRateSupported(&self, rate: f64) -> BOOL {
        source::nearest_rate(rate as f32, std::ptr::null_mut())
            .is_ok()
            .into()
    }
    fn FrameStep(&self, _forward: BOOL) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetResourceCharacteristics(&self) -> Result<u32> {
        let source = self.0.check()?.source.clone();
        let source = source.ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?;
        // The same ones, without those that are only for a source.
        const OWN: u32 = 0b1111;
        // SAFETY: a call to an object, here and in the others.
        Ok(unsafe { source.0.GetCharacteristics()? } & OWN)
    }
    fn GetPresentationAttribute(&self, key: *const GUID) -> Result<PROPVARIANT> {
        item_in(&self.0.presentation()?.cast()?, key)
    }
    fn GetNumberOfStreams(&self) -> Result<u32> {
        unsafe { self.0.presentation()?.GetStreamDescriptorCount() }
    }
    fn GetStreamAttribute(&self, index: u32, key: *const GUID) -> Result<PROPVARIANT> {
        let stream = streams_of(&self.0.presentation()?)?
            .into_iter()
            .nth(index as usize);
        let stream = stream
            .ok_or(Error::from_hresult(MF_E_INVALIDSTREAMNUMBER))?
            .0;
        item_in(&stream.cast()?, key).or_else(|_| item_in(&type_of(&stream)?.cast()?, key))
    }
    fn GetStreamSelection(&self, index: u32) -> Result<BOOL> {
        let stream = streams_of(&self.0.presentation()?)?
            .into_iter()
            .nth(index as usize);
        Ok(stream
            .ok_or(Error::from_hresult(MF_E_INVALIDSTREAMNUMBER))?
            .1
            .into())
    }
    fn SetStreamSelection(&self, index: u32, is_wanted: BOOL) -> Result<()> {
        let presentation = self.0.presentation()?;
        unsafe {
            match is_wanted.as_bool() {
                true => presentation.SelectStream(index),
                false => presentation.DeselectStream(index),
            }
        }
    }
    fn ApplyStreamSelections(&self) -> Result<()> {
        let presentation = self.0.presentation()?;
        if !kinds(&presentation)?.iter().any(|kind| kind.1) {
            return fail(MF_E_INVALIDREQUEST);
        }
        let place = (self.0.now() * SECOND as f64) as i64;
        let mut state = self.0.check()?;
        let (movie, source, load) = (state.movie.take(), state.source.take(), state.load);
        let is_playing = !state.is_paused;
        drop(state);
        if let Some(movie) = movie {
            movie.player.close();
        }
        let source = source.ok_or(Error::from_hresult(MF_E_INVALIDREQUEST))?;
        self.0.begin(load, source.0, presentation, Some(place))?;
        if is_playing {
            let state = self.0.check()?;
            state
                .movie
                .iter()
                .for_each(|movie| movie.player.start(None));
        }
        self.0.tell(MF_MEDIA_ENGINE_EVENT_TRACKSCHANGE);
        Ok(())
    }
    fn IsProtected(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn InsertVideoEffect(&self, _effect: Ref<IUnknown>, is_optional: BOOL) -> Result<()> {
        if is_optional.as_bool() {
            Ok(())
        } else {
            fail(E_NOTIMPL)
        }
    }
    fn InsertAudioEffect(&self, _effect: Ref<IUnknown>, is_optional: BOOL) -> Result<()> {
        if is_optional.as_bool() {
            Ok(())
        } else {
            fail(E_NOTIMPL)
        }
    }
    fn RemoveAllEffects(&self) -> Result<()> {
        Ok(())
    }
    fn SetTimelineMarkerTimer(&self, time: f64) -> Result<()> {
        self.0.check()?.marker = Some(time);
        Ok(())
    }
    fn GetTimelineMarkerTimer(&self) -> Result<f64> {
        Ok(self.0.check()?.marker.unwrap_or(f64::NAN))
    }
    fn CancelTimelineMarkerTimer(&self) -> Result<()> {
        self.0.check()?.marker = None;
        Ok(())
    }
    fn IsStereo3D(&self) -> BOOL {
        false.into()
    }
    fn GetStereo3DFramePackingMode(&self) -> Result<MF_MEDIA_ENGINE_S3D_PACKING_MODE> {
        fail(E_NOTIMPL)
    }
    fn SetStereo3DFramePackingMode(&self, _mode: MF_MEDIA_ENGINE_S3D_PACKING_MODE) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetStereo3DRenderMode(&self) -> Result<MF3DVideoOutputType> {
        fail(E_NOTIMPL)
    }
    fn SetStereo3DRenderMode(&self, _mode: MF3DVideoOutputType) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn EnableWindowlessSwapchainMode(&self, is_wanted: BOOL) -> Result<()> {
        if is_wanted.as_bool() {
            fail(E_NOTIMPL)
        } else {
            Ok(())
        }
    }
    fn GetVideoSwapchainHandle(&self) -> Result<HANDLE> {
        fail(E_NOTIMPL)
    }
    fn EnableHorizontalMirrorMode(&self, is_wanted: BOOL) -> Result<()> {
        if is_wanted.as_bool() {
            fail(E_NOTIMPL)
        } else {
            Ok(())
        }
    }
    fn GetAudioStreamCategory(&self) -> Result<u32> {
        Ok(0)
    }
    /// There is one output for everything, so these change nothing.
    fn SetAudioStreamCategory(&self, _category: u32) -> Result<()> {
        Ok(())
    }
    fn GetAudioEndpointRole(&self) -> Result<u32> {
        Ok(1)
    }
    fn SetAudioEndpointRole(&self, _role: u32) -> Result<()> {
        Ok(())
    }
    fn GetRealTimeMode(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn SetRealTimeMode(&self, _is_wanted: BOOL) -> Result<()> {
        Ok(())
    }
    fn SetCurrentTimeEx(&self, time: f64, _mode: MF_MEDIA_ENGINE_SEEK_MODE) -> Result<()> {
        self.0.seek(time)
    }
    fn EnableTimeUpdateTimer(&self, _is_wanted: BOOL) -> Result<()> {
        Ok(())
    }
}

/// One of the values of some attributes, as they are given to the program.
pub fn item_in(list: &IMFAttributes, key: *const GUID) -> Result<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    // SAFETY: the caller guarantees the pointer.
    unsafe { list.GetItem(key, Some(&mut value))? };
    Ok(value)
}

// --- Who makes them ---

#[implement(IMFMediaEngineClassFactoryEx)]
pub struct EngineFactory;

impl IMFMediaEngineClassFactory_Impl for EngineFactory_Impl {
    fn CreateInstance(&self, flags: u32, list: Ref<IMFAttributes>) -> Result<IMFMediaEngine> {
        let has = |flag: MF_MEDIA_ENGINE_CREATEFLAGS| flags & flag.0 as u32 != 0;
        let list = list.ok()?;
        let callback = attributes::object(list, &MF_MEDIA_ENGINE_CALLBACK);
        let callback = callback.ok_or(Error::from_hresult(MF_E_ATTRIBUTENOTFOUND))?;
        // SAFETY: a call to an object.
        let window = unsafe { list.GetUINT64(&MF_MEDIA_ENGINE_PLAYBACK_HWND) }.unwrap_or(0);
        let core = Arc::new(Core {
            state: Mutex::new(State {
                address: String::new(),
                bytes: None,
                elements: None,
                network: MF_MEDIA_ENGINE_NETWORK_EMPTY,
                ready: MF_MEDIA_ENGINE_READY_HAVE_NOTHING,
                preload: MF_MEDIA_ENGINE_PRELOAD_MISSING,
                error: None,
                load: 0,
                source: None,
                presentation: None,
                movie: None,
                duration: f64::NAN,
                is_paused: true,
                is_ended: false,
                seeking: None,
                auto_plays: false,
                loops: false,
                rate: 1.0,
                default_rate: 1.0,
                volume: 1.0,
                balance: 0.0,
                is_mute: false,
                marker: None,
                has_timer: false,
                is_over: false,
            }),
            stage: Stage::new(HWND(window as usize as *mut c_void)),
            callback: Free(callback),
            is_audio_only: has(MF_MEDIA_ENGINE_AUDIOONLY),
            is_always_mute: has(MF_MEDIA_ENGINE_FORCEMUTE),
            queue: work::allocate_queue(1),
            seen: AtomicU64::new(0),
        });
        core.sound(&lock(&core.state));
        let own: IMFMediaEngineEx = Engine(core).into();
        own.cast()
    }
    fn CreateTimeRange(&self) -> Result<IMFMediaTimeRange> {
        Ok(Range::default().into())
    }
    fn CreateError(&self) -> Result<IMFMediaError> {
        Ok(Failure::default().into())
    }
}

/// What a page gives piece by piece, and what is protected, are not here.
impl IMFMediaEngineClassFactoryEx_Impl for EngineFactory_Impl {
    fn CreateMediaSourceExtension(
        &self,
        _flags: u32,
        _list: Ref<IMFAttributes>,
    ) -> Result<IMFMediaSourceExtension> {
        fail(E_NOTIMPL)
    }
    fn CreateMediaKeys(&self, _system: &BSTR, _path: &BSTR) -> Result<IMFMediaKeys> {
        fail(E_NOTIMPL)
    }
    fn IsTypeSupported(&self, kind: &BSTR, system: &BSTR) -> Result<BOOL> {
        let can = can_play(&kind.to_string()) != MF_MEDIA_ENGINE_CANPLAY_NOT_SUPPORTED;
        Ok((system.is_empty() && can).into())
    }
}
