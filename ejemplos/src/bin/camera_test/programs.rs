//! The camera as programs see it: through Media Foundation.

use crate::check;
use std::time::Instant;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::core::{GUID, Interface, PWSTR, Result};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const MJPG: GUID = MFVideoFormat_MJPG;

pub fn check_all() {
    // SAFETY: nobody else has started it in this thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).expect("Media Foundation starts");
    }
    if let Err(error) = look() {
        check("Media Foundation", format!("{error:?}"), String::new());
    }
    // SAFETY: everything has been let go.
    let _ = unsafe { MFShutdown() };
}

fn attributes() -> Result<IMFAttributes> {
    let mut list = None;
    // SAFETY: it leaves an object.
    unsafe { MFCreateAttributes(&mut list, 2)? };
    list.ok_or(E_INVALIDARG.into())
}

/// Those that there are of a kind.
fn found(kind: &GUID) -> Result<Vec<IMFActivate>> {
    let list = attributes()?;
    let (mut all, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: what it leaves is a list of objects, which is of whoever asked for it.
    unsafe {
        list.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, kind)?;
        MFEnumDeviceSources(&list, &mut all, &mut count)?;
        let own = (0..count as usize)
            .filter_map(|at| all.add(at).read())
            .collect();
        CoTaskMemFree(Some(all.cast()));
        Ok(own)
    }
}

fn text(from: &IMFActivate, key: &GUID) -> Result<String> {
    let (mut text, mut size) = (PWSTR::null(), 0);
    // SAFETY: the text is of whoever asked for it.
    unsafe {
        from.GetAllocatedString(key, &mut text, &mut size)?;
        let own = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        Ok(own)
    }
}

/// A reader that gives images of a format.
fn reader(source: &IMFMediaSource, size: [u32; 2], format: &GUID) -> Result<IMFSourceReader> {
    let list = attributes()?;
    // SAFETY: calls to objects.
    unsafe {
        list.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(source, &list)?;
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, format)?;
        let size = u64::from(size[0]) << 32 | u64::from(size[1]);
        kind.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
        reader.SetCurrentMediaType(VIDEO, None, &kind)?;
        Ok(reader)
    }
}

fn next(reader: &IMFSourceReader) -> Result<(Vec<u8>, i64)> {
    loop {
        let (mut time, mut sample, mut flags) = (0, None, 0);
        // SAFETY: calls to objects; while it is locked, the memory is there.
        unsafe {
            let places = (
                Some(&raw mut flags),
                Some(&raw mut time),
                Some(&raw mut sample),
            );
            reader.ReadSample(VIDEO, 0, None, places.0, places.1, places.2)?;
            let Some(sample) = sample else { continue };
            let sample: IMFSample = sample;
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut size) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut size))?;
            let own = std::slice::from_raw_parts(data, size as usize).to_vec();
            buffer.Unlock()?;
            return Ok((own, time));
        }
    }
}

fn look() -> Result<()> {
    let sounds = found(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID)?;
    check("no microphones", sounds.len(), 0);
    let all = found(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
    check("programs see it", all.len(), 1);
    let Some(camera) = all.first() else {
        return Ok(());
    };
    let name = text(camera, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?;
    check("its name", name.as_str(), "Cámara de pruebas");
    let link = &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK;
    let path = text(camera, link)?;
    check("its path", path, crate::path());

    // SAFETY: calls to objects.
    let source: IMFMediaSource = unsafe { camera.ActivateObject()? };
    let own = reader(&source, [160, 120], &MFVideoFormat_YUY2)?;
    // SAFETY: the same.
    unsafe {
        let second = own.GetNativeMediaType(VIDEO, 1)?;
        check("its second format", second.GetGUID(&MF_MT_SUBTYPE)?, MJPG);
        let none = own
            .GetNativeMediaType(VIDEO, 2)
            .map_err(|error| error.code());
        check("there are two", none.err(), Some(MF_E_NO_MORE_TYPES));
    }
    let start = Instant::now();
    let mut last = 0;
    for _ in 0..30 {
        let (data, time) = next(&own)?;
        if data.len() != 160 * 120 * 2 || !crate::is_well(&data) || time <= last {
            check("an image for programs", (data.len(), time), (0, last));
            break;
        }
        last = time;
    }
    let took = start.elapsed().as_millis();
    println!("30 images in {took} ms");
    check("at its pace", (800..2500).contains(&took), true);
    // As the ones that show them want them: the gray of each point.
    drop(own);
    // SAFETY: the reader has closed the source, so it is another one.
    let source: IMFMediaSource = unsafe { camera.ActivateObject()? };
    let own = reader(&source, [160, 120], &MFVideoFormat_RGB32)?;
    let (data, _) = next(&own)?;
    let is_gray = |one: &[u8; 4]| one[0].abs_diff(one[1]) < 3 && one[1].abs_diff(one[2]) < 3;
    let is_well = data.as_chunks::<4>().0.iter().all(is_gray);
    check("in colors", (data.len(), is_well), (160 * 120 * 4, true));
    drop(own);

    // Only its JPEG is of that size.
    // SAFETY: the same.
    let source: IMFMediaSource = unsafe { camera.ActivateObject()? };
    let own = reader(&source, [64, 48], &MFVideoFormat_RGB32)?;
    let (data, _) = next(&own)?;
    check("a JPEG, in colors", data.len(), 64 * 48 * 4);
    let point = |x: usize| {
        data.get((24 * 64 + x) * 4..)
            .map(|one| [one[2], one[1], one[0]])
    };
    println!("left {:?}, right {:?}", point(16), point(48));
    let near = |x, wanted: [u8; 3]| {
        let own = point(x).unwrap_or_default();
        own.iter()
            .zip(wanted)
            .all(|(own, wanted)| own.abs_diff(wanted) < 24)
    };
    check("its left half", near(16, [255, 0, 0]), true);
    check("its right half", near(48, [0, 0, 255]), true);

    // SAFETY: the same.
    unsafe {
        source.cast::<IMFMediaEventGenerator>()?;
        camera.ShutdownObject()?;
        check("closed", source.GetCharacteristics().is_err(), true);
    }
    Ok(())
}
