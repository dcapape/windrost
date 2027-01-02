//! Playing videos with Media Foundation, which has the codecs of the system: `IMFPMediaPlayer` draws
//! them in a window of ours, with their sound.

use crate::native::{Window, lookup};
use ordenes::registry::wide;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;
use windows::Win32::Foundation::{COLORREF, HWND, SIZE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{BOOL, HRESULT, Interface, implement};

pub enum Event {
    /// Its size is already known.
    Ready,
    Ended,
    Failed,
    Other,
}

impl Event {
    /// From the message that the window receives.
    pub fn read(data: isize) -> Self {
        match MFP_EVENT_TYPE(data as i32) {
            MFP_EVENT_TYPE_MEDIAITEM_SET => Self::Ready,
            MFP_EVENT_TYPE_PLAYBACK_ENDED => Self::Ended,
            MFP_EVENT_TYPE_ERROR => Self::Failed,
            _ => Self::Other,
        }
    }
}

/// It may be told from any thread, and it only passes it on.
#[implement(IMFPMediaPlayerCallback)]
struct Listener {
    window: Window,
    message: u32,
    number: usize,
}

impl IMFPMediaPlayerCallback_Impl for Listener_Impl {
    fn OnMediaPlayerEvent(&self, event: *const MFP_EVENT_HEADER) {
        // SAFETY: it is there while the call lasts.
        let Some(event) = (unsafe { event.as_ref() }) else {
            return;
        };
        let kind = match event.hrEvent.is_err() {
            true => MFP_EVENT_TYPE_ERROR,
            false => event.eEventType,
        };
        self.window.post(self.message, self.number, kind.0 as isize);
    }
}

pub struct Video {
    player: IMFPMediaPlayer,
}

/// `MFPCreateMediaPlayer`, which is only looked for when there is a video.
type Create = unsafe extern "system" fn(
    *const u16,
    BOOL,
    i32,
    *mut c_void,
    HWND,
    *mut *mut c_void,
) -> HRESULT;

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, how: u32) -> i32;
}

// SAFETY of this block: calls to an object that exists, with places where to leave things.
impl Video {
    /// Starts playing it in `screen`. What happens is told to `window` with that message and number.
    pub fn open(
        path: &Path,
        screen: Window,
        window: Window,
        message: u32,
        number: usize,
    ) -> Option<Self> {
        const APARTMENT: u32 = 2;
        let create = lookup("mfplay.dll", c"MFPCreateMediaPlayer");
        if create == 0 {
            return None;
        }
        let listener: IMFPMediaPlayerCallback = Listener {
            window,
            message,
            number,
        }
        .into();
        let path = wide(path.to_str()?);
        let mut player = null_mut();
        unsafe {
            CoInitializeEx(null_mut(), APARTMENT);
            let create: Create = std::mem::transmute(create);
            let screen = HWND(screen.0 as *mut c_void);
            let status = create(
                path.as_ptr(),
                true.into(),
                0,
                listener.as_raw(),
                screen,
                &mut player,
            );
            if status.is_err() || player.is_null() {
                return None;
            }
            Some(Self {
                player: IMFPMediaPlayer::from_raw(player),
            })
        }
    }

    /// As it is seen. `None` if it only has sound.
    pub fn size(&self) -> Option<(u32, u32)> {
        let (mut size, mut shape) = (SIZE::default(), SIZE::default());
        unsafe {
            self.player
                .GetNativeVideoSize(Some(&mut size), Some(&mut shape))
                .ok()?
        };
        // Its pixels may not be square.
        let real = if shape.cx > 0 && shape.cy > 0 {
            shape
        } else {
            size
        };
        (real.cx > 0 && real.cy > 0).then_some((real.cx as u32, real.cy as u32))
    }

    pub fn is_playing(&self) -> bool {
        unsafe { self.player.GetState() }.is_ok_and(|state| state == MFP_MEDIAPLAYER_STATE_PLAYING)
    }

    /// Stops it, or goes on. At its end, it starts again.
    pub fn toggle(&self) {
        let _ = unsafe {
            match self.is_playing() {
                true => self.player.Pause(),
                false => self.player.Play(),
            }
        };
    }

    /// Where it is and how long it lasts, in milliseconds.
    pub fn times(&self) -> (i64, i64) {
        // `VT_UI8`: its value is after the eight bytes that say what it is.
        let time = |value: windows::core::Result<PROPVARIANT>| {
            value.map_or(0, |value| unsafe {
                (&raw const value).cast::<i64>().add(1).read()
            })
        };
        let (at, whole) = unsafe {
            let kind = &MFP_POSITIONTYPE_100NS;
            (self.player.GetPosition(kind), self.player.GetDuration(kind))
        };
        let whole = time(whole) / 10_000;
        ((time(at) / 10_000).clamp(0, whole.max(0)), whole)
    }

    /// From zero to one.
    pub fn go_to(&self, part: f64) {
        let time = (self.times().1 as f64 * part.clamp(0.0, 1.0)) as i64 * 10_000;
        let _ = unsafe {
            self.player
                .SetPosition(&MFP_POSITIONTYPE_100NS, &PROPVARIANT::from(time))
        };
    }

    pub fn toggle_sound(&self) {
        let _ = unsafe {
            self.player
                .GetMute()
                .and_then(|is_mute| self.player.SetMute(!is_mute.as_bool()))
        };
    }

    pub fn change_volume(&self, by: f32) {
        let _ = unsafe {
            let volume = self.player.GetVolume();
            volume.and_then(|volume| self.player.SetVolume((volume + by).clamp(0.0, 1.0)))
        };
    }

    /// Which part of the image fills the window.
    pub fn show_part(&self, [left, top, right, bottom]: [f32; 4]) {
        let part = MFVideoNormalizedRect {
            left,
            top,
            right,
            bottom,
        };
        let _ = unsafe { self.player.SetVideoSourceRect(&part) };
    }

    /// As `AARRGGBB`, of what is around the image.
    pub fn set_back(&self, color: u32) {
        let swapped = (color & 0xFF_FFFF).swap_bytes() >> 8;
        let _ = unsafe { self.player.SetBorderColor(COLORREF(swapped)) };
    }

    pub fn draw(&self) {
        let _ = unsafe { self.player.UpdateVideo() };
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = unsafe { self.player.Shutdown() };
    }
}
