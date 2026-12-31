//! `mfcodecs.dll` of windrost: opening video and sound files and decoding what is in them. The formats
//! are those of other projects in Rust; here they are only joined to `mfplat.dll`, which loads this
//! DLL the first time it is needed. It is separate because it is large and brings Rust's standard
//! library.
//!
//! These functions are not those of Windows: only `mfplat.dll` calls them.

#![allow(clippy::missing_safety_doc)]

mod avi;
mod bits;
mod matroska;
mod mp4;
mod other;
mod picture;
mod reader;
mod shared;
mod sound;
mod video;

use reader::{Media, Owned};
use shared::{Answer, Codec, Image, Packet, Sound, Source, Track};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::Once;

/// Nothing that goes wrong here may end the program, nor write in its console.
fn guard<T>(otherwise: T, work: impl FnOnce() -> T) -> T {
    static QUIET: Once = Once::new();
    QUIET.call_once(|| std::panic::set_hook(Box::new(|_| {})));
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(otherwise)
}

/// Opens a file, or gives a null if it is none of the known ones. In any case the source is kept.
#[unsafe(no_mangle)]
pub extern "system" fn media_open(source: Source) -> *mut Media {
    guard(null_mut(), || {
        Media::open(source).map_or(null_mut(), |media| Box::into_raw(Box::new(media)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn media_close(media: *mut Media) {
    // SAFETY: it comes from `media_open` and nobody uses it any more.
    guard((), || drop(unsafe { Box::from_raw(media) }));
}

/// The track with that number, if there are that many. What it points to lasts as long as the file.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn media_track(
    media: *const Media,
    index: usize,
    target: *mut Track,
) -> Answer {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let Some(track) = (*media).tracks().get(index) else {
            return Answer::Nothing;
        };
        *target = track.describe();
    }
    Answer::Done
}

/// Only what comes from the wanted tracks is kept while others are read.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn media_want(media: *mut Media, index: usize, is_wanted: bool) {
    // SAFETY: the caller guarantees the pointers.
    guard((), || unsafe { (*media).want(index, is_wanted) });
}

/// The next piece of a track.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn media_read(
    media: *mut Media,
    index: usize,
    target: *mut Packet,
) -> Answer {
    guard(Answer::Nothing, || {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            let Some(packet) = (*media).read(index) else {
                return Answer::Nothing;
            };
            *target = packet;
        }
        Answer::Done
    })
}

/// Goes to the last complete image before that time, if there is video.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn media_seek(media: *mut Media, time: i64) -> Answer {
    // SAFETY: the caller guarantees the pointers.
    let found = guard(false, || unsafe { (*media).seek(time) });
    if found { Answer::Done } else { Answer::Broken }
}

pub enum Decoder {
    Video(video::Decoder),
    Sound(sound::Decoder),
}

/// Something to decode a track with, or a null if there is nothing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_open(track: *const Track, is_live: bool) -> *mut Decoder {
    guard(null_mut(), || {
        // SAFETY: the caller guarantees the pointers.
        let track = unsafe { Owned::from(&*track) };
        let decoder = if track.info.is_video {
            video::Decoder::new(&track, is_live).map(Decoder::Video)
        } else {
            sound::Decoder::new(&track).map(Decoder::Sound)
        };
        decoder.map_or(null_mut(), |decoder| Box::into_raw(Box::new(decoder)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_close(decoder: *mut Decoder) {
    // SAFETY: it comes from `decoder_open` and nobody uses it any more.
    guard((), || drop(unsafe { Box::from_raw(decoder) }));
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_push(decoder: *mut Decoder, packet: *const Packet) -> Answer {
    guard(Answer::Broken, || {
        // SAFETY: the caller guarantees the pointers.
        let (decoder, packet) = unsafe { (&mut *decoder, &*packet) };
        // SAFETY: the same.
        let data = unsafe { reader::slice(packet.data, packet.length) };
        let understood = match decoder {
            Decoder::Video(decoder) => decoder.push(data, packet.time),
            Decoder::Sound(decoder) => decoder.push(data, packet.time),
        };
        if understood {
            Answer::Done
        } else {
            Answer::Broken
        }
    })
}

/// There will be no more: what was waiting for others can come out.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_finish(decoder: *mut Decoder) {
    // SAFETY: the caller guarantees the pointers.
    guard((), || {
        if let Decoder::Video(decoder) = unsafe { &mut *decoder } {
            decoder.finish();
        }
    });
}

/// Forgets everything, to go on from somewhere else.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_forget(decoder: *mut Decoder) {
    // SAFETY: the caller guarantees the pointers.
    guard((), || match unsafe { &mut *decoder } {
        Decoder::Video(decoder) => decoder.forget(),
        Decoder::Sound(decoder) => decoder.forget(),
    });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_image(decoder: *mut Decoder, target: *mut Image) -> Answer {
    guard(Answer::Nothing, || {
        // SAFETY: the caller guarantees the pointers.
        let Decoder::Video(decoder) = (unsafe { &mut *decoder }) else {
            return Answer::Nothing;
        };
        let Some(image) = decoder.next() else {
            return Answer::Nothing;
        };
        // SAFETY: the same.
        unsafe { *target = image };
        Answer::Done
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn decoder_sound(decoder: *mut Decoder, target: *mut Sound) -> Answer {
    guard(Answer::Nothing, || {
        // SAFETY: the caller guarantees the pointers.
        let Decoder::Sound(decoder) = (unsafe { &mut *decoder }) else {
            return Answer::Nothing;
        };
        let Some(sound) = decoder.next() else {
            return Answer::Nothing;
        };
        // SAFETY: the same.
        unsafe { *target = sound };
        Answer::Done
    })
}

/// Is there something to decode it with?
#[unsafe(no_mangle)]
pub extern "system" fn decoder_exists(codec: Codec) -> bool {
    codec != Codec::Unknown
}
