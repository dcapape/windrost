//! `mfplay`: the player with everything in one object.

use crate::window::Window;
use crate::{Result, SECOND, make, second_of};
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, implement};

type Heard = Arc<Mutex<Vec<(i32, i32)>>>;

#[implement(IMFPMediaPlayerCallback)]
struct Listener(Heard);

impl IMFPMediaPlayerCallback_Impl for Listener_Impl {
    fn OnMediaPlayerEvent(&self, event: *const MFP_EVENT_HEADER) {
        // SAFETY: it is there while the call lasts.
        let event = unsafe { &*event };
        self.0
            .lock()
            .unwrap()
            .push((event.eEventType.0, event.hrEvent.0));
    }
}

/// Plays any file until it ends, and says how it has gone: `video.exe ver película.mp4 otra.webm`.
pub fn watch(path: &Path) -> Result {
    let window = Window::with_size(800, 450)?;
    let heard = Heard::default();
    let callback: IMFPMediaPlayerCallback = Listener(heard.clone()).into();
    let address = HSTRING::from(path);
    let start = Instant::now();
    let player = make!("mfplay.dll", MFPCreateMediaPlayer(
        PCWSTR(address.as_ptr()) => PCWSTR,
        true.into() => BOOL,
        0 => i32,
        callback.as_raw() => *mut c_void,
        window.0 => HWND
    ) -> IMFPMediaPlayer);
    let (mut last, mut changes, mut shown) = ([[0; 3]; 2], 0, None);
    let status = window.wait_for(Duration::from_secs(600), "el final", || {
        let sides = window.sides();
        if sides != last {
            (last, changes) = (sides, changes + 1);
            shown.get_or_insert_with(|| start.elapsed());
        }
        let heard = heard.lock().unwrap();
        let is_end =
            |event: &&(i32, i32)| event.0 == MFP_EVENT_TYPE_PLAYBACK_ENDED.0 || event.1 < 0;
        heard.iter().find(is_end).map(|event| event.1)
    })?;
    windows::core::HRESULT(status).ok()?;
    println!(
        "{}: primera imagen a los {:.2} s, {changes} cambios vistos, acaba a los {:.2} s",
        path.display(),
        shown.unwrap_or_default().as_secs_f64(),
        start.elapsed().as_secs_f64()
    );
    // SAFETY: a call to an object.
    unsafe { player.Shutdown()? };
    Ok(())
}

pub fn run(folder: &Path) -> Result {
    let window = Window::new()?;
    let heard = Heard::default();
    let callback: IMFPMediaPlayerCallback = Listener(heard.clone()).into();
    let address = HSTRING::from(folder.join("vp9.webm").as_path());
    let player = make!("mfplay.dll", MFPCreateMediaPlayer(
        PCWSTR::null() => PCWSTR,
        false.into() => BOOL,
        0 => i32,
        callback.as_raw() => *mut c_void,
        window.0 => HWND
    ) -> IMFPMediaPlayer);
    let wait = |kind: MFP_EVENT_TYPE, what: &str| {
        let status = window.wait(what, || {
            let mut heard = heard.lock().unwrap();
            let at = heard.iter().position(|event| event.0 == kind.0)?;
            Some(heard.drain(..=at).last()?.1)
        })?;
        windows::core::HRESULT(status).ok()?;
        println!("  {what}");
        Result::Ok(())
    };
    // SAFETY: calls to objects with places to leave things.
    unsafe {
        player.SetMute(true)?;
        let mut item = None;
        player.CreateMediaItemFromURL(PCWSTR(address.as_ptr()), true, 7, Some(&mut item))?;
        let item = item.ok_or("no hay elemento")?;
        let (mut has_video, mut has_audio) = (BOOL(0), BOOL(0));
        item.HasVideo(Some(&mut has_video), None)?;
        item.HasAudio(Some(&mut has_audio), None)?;
        println!(
            "  vídeo {}, sonido {}, dato {}",
            has_video.as_bool(),
            has_audio.as_bool(),
            item.GetUserData()?
        );
        player.SetMediaItem(&item)?;
        wait(MFP_EVENT_TYPE_MEDIAITEM_SET, "puesto")?;
        player.Play()?;
        wait(MFP_EVENT_TYPE_PLAY, "empieza")?;
        window.wait("el segundo color", || {
            (second_of(window.sides()) == Some(1)).then_some(())
        })?;
        player.Pause()?;
        wait(MFP_EVENT_TYPE_PAUSE, "se para")?;
        let place = PROPVARIANT::from(SECOND * 5 / 2);
        player.SetPosition(&MFP_POSITIONTYPE_100NS, &place)?;
        wait(MFP_EVENT_TYPE_POSITION_SET, "salta")?;
        window.wait("el tercer color", || {
            (second_of(window.sides()) == Some(2)).then_some(())
        })?;
        player.SetRate(2.0)?;
        wait(MFP_EVENT_TYPE_RATE_SET, "va al doble")?;
        player.Play()?;
        wait(MFP_EVENT_TYPE_PLAYBACK_ENDED, "acaba")?;
        if player.GetState()? != MFP_MEDIAPLAYER_STATE_STOPPED {
            return Err("no queda parado".into());
        }
        player.Shutdown()?;
    }
    Ok(())
}
