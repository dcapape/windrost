//! The thread that reads the camera, with Media Foundation.

use crate::native::Window;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::core::{PWSTR, Result};

/// What the window gets when something changes here.
pub const CHANGED: u32 = 0x8010;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Between one look for cameras and the next one.
const PAUSE: Duration = Duration::from_millis(1000);

/// An image, from the top down, as `RRGGBB`.
#[derive(Clone)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub points: Vec<u32>,
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Looking,
    None,
    /// Another program has it, or it gives nothing that can be shown.
    Failed(String),
    Showing(String),
    /// The window is not seen.
    Resting,
}

struct State {
    status: Status,
    picture: Option<Picture>,
    names: Vec<String>,
    /// Which one of them, which goes up without an end.
    chosen: usize,
    is_wanted: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    status: Status::Looking,
    picture: None,
    names: Vec::new(),
    chosen: 0,
    is_wanted: true,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|broken| broken.into_inner())
}

pub fn status() -> Status {
    state().status.clone()
}

pub fn count() -> usize {
    state().names.len()
}

pub fn with_picture<T>(work: impl FnOnce(&Picture) -> T) -> Option<T> {
    state().picture.as_ref().map(work)
}

/// The one after this one.
pub fn change() {
    state().chosen += 1;
}

pub fn want(is_wanted: bool) {
    state().is_wanted = is_wanted;
}

pub fn start(window: Window) {
    thread::spawn(move || {
        // SAFETY: nobody else has started them in this thread.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if MFStartup(MF_VERSION, MFSTARTUP_FULL).is_err() {
                return say(window, Status::None);
            }
        }
        loop {
            if !state().is_wanted {
                say(window, Status::Resting);
                thread::sleep(PAUSE / 5);
                continue;
            }
            if let Err((name, _)) = show(window) {
                say(window, Status::Failed(name));
            }
            if state().is_wanted {
                thread::sleep(PAUSE);
            }
        }
    });
}

fn say(window: Window, status: Status) {
    let mut state = state();
    if state.status == status {
        return;
    }
    if !matches!(status, Status::Showing(_)) {
        state.picture = None;
    }
    state.status = status;
    drop(state);
    window.post(CHANGED, 0, 0);
}

fn attributes() -> Result<IMFAttributes> {
    let mut list = None;
    // SAFETY: it leaves an object.
    unsafe { MFCreateAttributes(&mut list, 2)? };
    list.ok_or(E_INVALIDARG.into())
}

fn cameras() -> Result<Vec<IMFActivate>> {
    let list = attributes()?;
    let kind = &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID;
    let (mut all, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: what it leaves is a list of objects, which is of whoever asked for it.
    unsafe {
        list.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, kind)?;
        MFEnumDeviceSources(&list, &mut all, &mut count)?;
        let own = (0..count as usize).filter_map(|at| all.add(at).read());
        let own = own.collect();
        CoTaskMemFree(Some(all.cast()));
        Ok(own)
    }
}

fn name(camera: &IMFActivate) -> Result<String> {
    let (mut text, mut size) = (PWSTR::null(), 0);
    // SAFETY: the text is of whoever asked for it.
    unsafe {
        camera.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut text, &mut size)?;
        let own = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(own)
    }
}

/// Shows the chosen one until another one is, or it goes away.
fn show(window: Window) -> std::result::Result<(), (String, windows::core::Error)> {
    let all = cameras().unwrap_or_default();
    let names: Vec<_> = all
        .iter()
        .map(|one| name(one).unwrap_or_default())
        .collect();
    let chosen = {
        let mut state = state();
        state.names = names.clone();
        state.chosen
    };
    if all.is_empty() {
        say(window, Status::None);
        return Ok(());
    }
    let at = chosen % all.len();
    let (camera, own) = (&all[at], &names[at]);
    let result = read(window, camera, own, chosen);
    // SAFETY: a call to an object.
    let _ = unsafe { camera.ShutdownObject() };
    result.map_err(|error| (own.clone(), error))
}

/// The best one to look at: as large as possible, without going beyond what can be shown in time.
fn best(reader: &IMFSourceReader) -> Result<(u64, u64)> {
    const MOST: u64 = 1280 * 720;
    let (mut best, mut most) = (None, (false, 0, false));
    for index in 0.. {
        // SAFETY: calls to objects.
        let found = unsafe {
            let Ok(kind) = reader.GetNativeMediaType(VIDEO, index) else {
                break;
            };
            let rate = kind.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            (kind.GetUINT64(&MF_MT_FRAME_SIZE)?, rate)
        };
        let area = (found.0 >> 32) * (found.0 & 0xFFFF_FFFF);
        let is_smooth = found.1 >> 32 >= 24 * (found.1 & 0xFFFF_FFFF).max(1);
        // Of those that are too large, the smallest one.
        let worth = match area <= MOST {
            true => (is_smooth, area, true),
            false => (false, u64::MAX - area, false),
        };
        if best.is_none() || (worth.2, worth.0, worth.1) > (most.2, most.0, most.1) {
            (best, most) = (Some(found), worth);
        }
    }
    best.ok_or(MF_E_INVALIDMEDIATYPE.into())
}

fn read(window: Window, camera: &IMFActivate, name: &str, chosen: usize) -> Result<()> {
    // SAFETY: calls to objects; while it is locked, the memory is there.
    unsafe {
        let source: IMFMediaSource = camera.ActivateObject()?;
        let list = attributes()?;
        list.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, &list)?;
        let (size, rate) = best(&reader)?;
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
        if rate != 0 {
            kind.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
        }
        reader.SetCurrentMediaType(VIDEO, None, &kind)?;
        loop {
            {
                let state = state();
                if state.chosen != chosen || !state.is_wanted {
                    return Ok(());
                }
            }
            let (mut flags, mut sample) = (0, None);
            reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(());
            }
            let sample: Option<IMFSample> = sample;
            let Some(sample) = sample else { continue };
            let size = reader.GetCurrentMediaType(VIDEO)?;
            let goes_up = size
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .is_ok_and(|stride| (stride as i32) < 0);
            let size = size.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as usize, size as u32 as usize);
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let data = std::slice::from_raw_parts(data, length as usize);
            let all = data.as_chunks::<4>().0;
            let points = (all.len() >= width * height && width > 0).then(|| {
                let lines = all[..width * height].chunks_exact(width);
                let to_point = |one: &[u8; 4]| u32::from_le_bytes(*one) & 0xFF_FFFF;
                match goes_up {
                    true => lines.rev().flatten().map(to_point).collect(),
                    false => lines.flatten().map(to_point).collect(),
                }
            });
            buffer.Unlock()?;
            let Some(points) = points else { continue };
            state().picture = Some(Picture {
                width,
                height,
                points,
            });
            say(window, Status::Showing(name.into()));
            window.post(CHANGED, 1, 0);
        }
    }
}
