//! The images and the sound of each file, with `IMFSourceReader`.

use crate::{COLORS, FILES, Result, SECOND, SIZE, make, near};
use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

pub fn open(path: &Path) -> Result<IMFSourceReader> {
    let list = attributes()?;
    let address = HSTRING::from(path);
    // SAFETY: the attributes are there while the call lasts.
    unsafe { list.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)? };
    Ok(make!("mfreadwrite.dll", MFCreateSourceReaderFromURL(
        PCWSTR(address.as_ptr()) => PCWSTR,
        list.as_raw() => *mut c_void
    ) -> IMFSourceReader))
}

/// These have where to leave it before the number of them that there will be.
pub fn attributes() -> Result<IMFAttributes> {
    type Own = unsafe extern "system" fn(*mut *mut c_void, u32) -> windows::core::HRESULT;
    let mut target = std::ptr::null_mut();
    // SAFETY: that is how the function is.
    unsafe {
        let own: Own = std::mem::transmute(crate::function("mfplat.dll", "MFCreateAttributes")?);
        own(&mut target, 4).ok()?;
        Ok(IMFAttributes::from_raw(target))
    }
}

pub fn media_type(items: &[(GUID, GUID)], numbers: &[(GUID, u32)]) -> Result<IMFMediaType> {
    let kind = make!("mfplat.dll", MFCreateMediaType() -> IMFMediaType);
    // SAFETY: calls to an object.
    unsafe {
        for (key, value) in items {
            kind.SetGUID(key, value)?;
        }
        for (key, value) in numbers {
            kind.SetUINT32(key, *value)?;
        }
    }
    Ok(kind)
}

fn bytes(sample: &IMFSample) -> Result<Vec<u8>> {
    // SAFETY: while it is locked, the memory is there.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut data, mut length) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut data, None, Some(&mut length))?;
        let own = std::slice::from_raw_parts(data, length as usize).to_vec();
        buffer.Unlock()?;
        Ok(own)
    }
}

/// The next sample of a stream, and its time.
fn next(reader: &IMFSourceReader, stream: u32) -> Result<Option<(IMFSample, i64)>> {
    loop {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: calls to an object with places to leave things.
        unsafe {
            reader.ReadSample(
                stream,
                0,
                None,
                Some(&mut flags),
                Some(&mut time),
                Some(&mut sample),
            )?
        };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(None);
        }
        if let Some(sample) = sample {
            return Ok(Some((sample, time)));
        }
    }
}

/// How much of a sound is a tone, from zero to one, and how loud it is.
fn tone(samples: &[f32], pitch: f64, rate: f64) -> (f64, f64) {
    let (mut sin, mut cos, mut whole) = (0.0, 0.0, 0.0);
    for (at, sample) in samples.iter().enumerate() {
        let turn = std::f64::consts::TAU * pitch * at as f64 / rate;
        let sample = *sample as f64;
        sin += sample * turn.sin();
        cos += sample * turn.cos();
        whole += sample * sample;
    }
    let count = samples.len() as f64;
    let own = 2.0 * (sin * sin + cos * cos) / count;
    (own / whole.max(1e-9), (2.0 * whole / count).sqrt())
}

fn images(reader: &IMFSourceReader) -> Result {
    let [width, height] = SIZE.map(|side| side as usize);
    let (mut count, mut last) = (0, -1);
    let check = |pixels: &[u8], second: usize| -> Result {
        if pixels.len() != width * height * 4 {
            return Err(format!("la imagen mide {} bytes", pixels.len()).into());
        }
        for (side, x) in [width / 4, width * 3 / 4].into_iter().enumerate() {
            let at = (height / 2 * width + x) * 4;
            let own = [pixels[at + 2], pixels[at + 1], pixels[at]];
            if !near(own, COLORS[second][side]) {
                return Err(format!("color {own:?} en el segundo {second}").into());
            }
        }
        Ok(())
    };
    while let Some((sample, time)) = next(reader, VIDEO)? {
        if time <= last {
            return Err(format!("tiempos desordenados: {time}").into());
        }
        last = time;
        // In the ones with thousandths, they fall a little before.
        check(&bytes(&sample)?, ((time + SECOND / 100) / SECOND) as usize)?;
        count += 1;
    }
    println!("  {count} imágenes con sus colores");
    // To the middle of the last second: it starts from the previous key image.
    // SAFETY: the same.
    unsafe {
        let place =
            windows::Win32::System::Com::StructuredStorage::PROPVARIANT::from(SECOND * 5 / 2);
        reader.SetCurrentPosition(&GUID::zeroed(), &place)?;
    }
    let (sample, time) = next(reader, VIDEO)?.ok_or("nada después de buscar")?;
    check(&bytes(&sample)?, 2)?;
    if !(SECOND * 199 / 100..=SECOND * 5 / 2).contains(&time) {
        return Err(format!("al buscar queda en {time}").into());
    }
    println!("  busca bien");
    Ok(())
}

pub fn run(folder: &Path) -> Result {
    for (name, _) in FILES {
        println!(" {name}");
        let reader = open(&folder.join(name))?;
        let video = media_type(
            &[
                (MF_MT_MAJOR_TYPE, MFMediaType_Video),
                (MF_MT_SUBTYPE, MFVideoFormat_RGB32),
            ],
            &[],
        )?;
        // SAFETY: calls to an object.
        unsafe { reader.SetCurrentMediaType(VIDEO, None, &video)? };
        images(&reader)?;
        let audio = media_type(
            &[
                (MF_MT_MAJOR_TYPE, MFMediaType_Audio),
                (MF_MT_SUBTYPE, MFAudioFormat_Float),
            ],
            &[
                (MF_MT_AUDIO_SAMPLES_PER_SECOND, 44100),
                (MF_MT_AUDIO_NUM_CHANNELS, 2),
            ],
        )?;
        // SAFETY: the same.
        if unsafe { reader.SetCurrentMediaType(AUDIO, None, &audio) }.is_err() {
            continue;
        }
        // SAFETY: the same.
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &0i64.into())? };
        let mut sound: Vec<f32> = Vec::new();
        while let Some((sample, _)) = next(&reader, AUDIO)? {
            let bytes = bytes(&sample)?;
            let samples = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|own| f32::from_le_bytes(*own));
            sound.extend(samples);
        }
        let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
        let length = left.len() as f64 / 44100.0;
        // Without the ends, where it starts and stops.
        let middle = &left[left.len() / 10..left.len() * 9 / 10];
        let (own, loudness) = tone(middle, 440.0, 44100.0);
        if own < 0.999 || !(0.4..0.6).contains(&loudness) || (length - 3.0).abs() > 0.05 {
            return Err(format!("sonido: {length:.3} s, {own:.4} del tono, {loudness:.3}").into());
        }
        println!("  el tono dura lo que debe");
    }
    Ok(())
}
