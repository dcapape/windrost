//! A session with a topology: the window and the speakers, and then only a function.

use crate::reader::{attributes, media_type};
use crate::window::Window;
use crate::{Result, SECOND, make, override_dll, second_of};
use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, HSTRING, IUnknown, Interface, PCWSTR, Ref, implement};

struct Media {
    source: IMFMediaSource,
    presentation: IMFPresentationDescriptor,
}

fn open(path: &Path) -> Result<Media> {
    let resolver = make!("mfplat.dll", MFCreateSourceResolver() -> IMFSourceResolver);
    let address = HSTRING::from(path);
    let (mut kind, mut object) = (MF_OBJECT_INVALID, None);
    // SAFETY: calls to objects with places to leave things.
    unsafe {
        let flags = MF_RESOLUTION_MEDIASOURCE.0 as u32;
        let address = PCWSTR(address.as_ptr());
        resolver.CreateObjectFromURL(address, flags, None, &mut kind, &mut object)?;
        let source: IMFMediaSource = object.ok_or("no hay origen")?.cast()?;
        let presentation = source.CreatePresentationDescriptor()?;
        Ok(Media {
            source,
            presentation,
        })
    }
}

/// Joins each stream to the output that is given for its kind.
fn topology(
    media: &Media,
    output: &dyn Fn(GUID) -> Result<Option<IUnknown>>,
) -> Result<IMFTopology> {
    let node = |kind: MF_TOPOLOGY_TYPE| -> Result<IMFTopologyNode> {
        Ok(make!("mf.dll", MFCreateTopologyNode(kind => MF_TOPOLOGY_TYPE) -> IMFTopologyNode))
    };
    let own = make!("mf.dll", MFCreateTopology() -> IMFTopology);
    // SAFETY: the same.
    unsafe {
        for index in 0..media.presentation.GetStreamDescriptorCount()? {
            let (mut is_chosen, mut stream) = (false.into(), None);
            media
                .presentation
                .GetStreamDescriptorByIndex(index, &mut is_chosen, &mut stream)?;
            let stream = stream.ok_or("no hay pista")?;
            let Some(object) = output(stream.GetMediaTypeHandler()?.GetMajorType()?)? else {
                continue;
            };
            let from = node(MF_TOPOLOGY_SOURCESTREAM_NODE)?;
            from.SetUnknown(&MF_TOPONODE_SOURCE, &media.source)?;
            from.SetUnknown(&MF_TOPONODE_PRESENTATION_DESCRIPTOR, &media.presentation)?;
            from.SetUnknown(&MF_TOPONODE_STREAM_DESCRIPTOR, &stream)?;
            let to = node(MF_TOPOLOGY_OUTPUT_NODE)?;
            to.SetObject(&object)?;
            own.AddNode(&from)?;
            own.AddNode(&to)?;
            from.ConnectOutput(0, &to, 0)?;
        }
    }
    Ok(own)
}

/// Its events until one arrives.
fn until(session: &IMFMediaSession, wanted: MF_EVENT_TYPE) -> Result<IMFMediaEvent> {
    loop {
        // SAFETY: the same.
        unsafe {
            let event = session.GetEvent(MF_EVENT_FLAG_NONE)?;
            event.GetStatus()?.ok()?;
            if event.GetType()? == wanted.0 as u32 {
                return Ok(event);
            }
        }
    }
}

fn service<T: Interface>(session: &IMFMediaSession, service: &GUID) -> Result<T> {
    Ok(make!("mf.dll", MFGetService(
        session.as_raw() => *mut c_void,
        service => *const GUID,
        &T::IID => *const GUID
    ) -> T))
}

fn in_window(folder: &Path) -> Result {
    let window = Window::new()?;
    let media = open(&folder.join("h264.mp4"))?;
    let session = make!("mf.dll", MFCreateMediaSession(
        std::ptr::null_mut() => *mut c_void
    ) -> IMFMediaSession);
    let own = topology(&media, &|kind| {
        if kind == MFMediaType_Video {
            let video = make!("mf.dll", MFCreateVideoRendererActivate(
                window.0 => HWND
            ) -> IMFActivate);
            return Ok(Some(video.cast()?));
        }
        // Where it would be heard outside windrost, it is not.
        if override_dll().is_some() {
            return Ok(None);
        }
        Ok(Some(
            make!("mf.dll", MFCreateAudioRendererActivate() -> IMFActivate).cast()?,
        ))
    })?;
    // SAFETY: the same.
    unsafe {
        session.SetTopology(0, &own)?;
        until(&session, MESessionTopologySet)?;
        session.Start(&GUID::zeroed(), &PROPVARIANT::default())?;
        until(&session, MESessionStarted)?;
        let display: IMFVideoDisplayControl = service(&session, &MR_VIDEO_RENDER_SERVICE)?;
        let (mut size, mut shape) = (SIZE::default(), SIZE::default());
        display.GetNativeVideoSize(&mut size, &mut shape)?;
        println!("  empieza: {}x{}", size.cx, size.cy);
        let clock: IMFPresentationClock = session.GetClock()?.cast()?;
        // The colours have to change when the clock says so.
        for second in 1..3 {
            let time = window.wait("el color siguiente", || {
                (second_of(window.sides()) == Some(second)).then(|| clock.GetTime().ok())?
            })?;
            let late = time - second as i64 * SECOND;
            if !(-SECOND / 20..SECOND / 5).contains(&late) {
                return Err(format!("el color {second} llega {} ms tarde", late / 10_000).into());
            }
            println!("  cambia de color a su hora");
        }
        until(&session, MEEndOfPresentation)?;
        until(&session, MESessionEnded)?;
        println!("  llega al final");
        // Paused, with an image of the middle.
        if let Ok(volume) = service::<IMFSimpleAudioVolume>(&session, &MR_POLICY_VOLUME_SERVICE) {
            volume.SetMute(true)?;
        }
        session.Start(&GUID::zeroed(), &(SECOND * 3 / 2).into())?;
        until(&session, MESessionStarted)?;
        session.Pause()?;
        until(&session, MESessionPaused)?;
        let time = clock.GetTime()?;
        window.wait("la imagen del medio", || {
            (second_of(window.sides()) == Some(1)).then_some(())
        })?;
        std::thread::sleep(std::time::Duration::from_millis(100));
        if clock.GetTime()? != time {
            return Err("el reloj sigue en pausa".into());
        }
        println!("  se para donde se le dice");
        session.Close()?;
        until(&session, MESessionClosed)?;
        media.source.Shutdown()?;
        session.Shutdown()?;
    }
    Ok(())
}

/// How many samples have arrived, their bytes and the time of the last one.
type Heard = Arc<Mutex<(usize, usize, i64)>>;

#[implement(IMFSampleGrabberSinkCallback)]
struct Listener(Heard);

impl IMFSampleGrabberSinkCallback_Impl for Listener_Impl {
    fn OnSetPresentationClock(
        &self,
        _clock: Ref<IMFPresentationClock>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnProcessSample(
        &self,
        _major: *const GUID,
        _flags: u32,
        time: i64,
        _length: i64,
        _data: *const u8,
        size: u32,
    ) -> windows::core::Result<()> {
        let mut heard = self.0.lock().unwrap();
        *heard = (heard.0 + 1, heard.1 + size as usize, time);
        Ok(())
    }
    fn OnShutdown(&self) -> windows::core::Result<()> {
        Ok(())
    }
}

impl IMFClockStateSink_Impl for Listener_Impl {
    fn OnClockStart(&self, _: i64, _: i64) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnClockStop(&self, _: i64) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnClockPause(&self, _: i64) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnClockRestart(&self, _: i64) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnClockSetRate(&self, _: i64, _: f32) -> windows::core::Result<()> {
        Ok(())
    }
}

/// The sound to a function, as fast as it can.
fn to_function(folder: &Path) -> Result {
    let media = open(&folder.join("vp9.webm"))?;
    let session = make!("mf.dll", MFCreateMediaSession(
        attributes()?.as_raw() => *mut c_void
    ) -> IMFMediaSession);
    let heard = Heard::default();
    let own = topology(&media, &|kind| {
        if kind != MFMediaType_Audio {
            return Ok(None);
        }
        let kind = media_type(
            &[
                (MF_MT_MAJOR_TYPE, MFMediaType_Audio),
                (MF_MT_SUBTYPE, MFAudioFormat_PCM),
            ],
            &[
                (MF_MT_AUDIO_SAMPLES_PER_SECOND, 16000),
                (MF_MT_AUDIO_NUM_CHANNELS, 1),
                (MF_MT_AUDIO_BITS_PER_SAMPLE, 16),
            ],
        )?;
        let callback: IMFSampleGrabberSinkCallback = Listener(heard.clone()).into();
        let sink = make!("mf.dll", MFCreateSampleGrabberSinkActivate(
            kind.as_raw() => *mut c_void,
            callback.as_raw() => *mut c_void
        ) -> IMFActivate);
        // SAFETY: the same.
        unsafe { sink.SetUINT32(&MF_SAMPLEGRABBERSINK_IGNORE_CLOCK, 1)? };
        Ok(Some(sink.cast()?))
    })?;
    // SAFETY: the same.
    unsafe {
        session.SetTopology(0, &own)?;
        session.Start(&GUID::zeroed(), &PROPVARIANT::default())?;
        until(&session, MESessionEnded)?;
        session.Close()?;
        until(&session, MESessionClosed)?;
        media.source.Shutdown()?;
        session.Shutdown()?;
    }
    let (count, bytes, last) = *heard.lock().unwrap();
    let length = bytes as f64 / 32000.0;
    if (length - 3.0).abs() > 0.05 || last < SECOND * 2 {
        return Err(format!("a la función: {count} trozos, {length:.3} s, último {last}").into());
    }
    println!("  el sonido llega entero a una función");
    Ok(())
}

pub fn run(folder: &Path) -> Result {
    in_window(folder)?;
    to_function(folder)
}
