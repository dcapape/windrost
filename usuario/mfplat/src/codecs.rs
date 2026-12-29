//! `mfcodecs.dll`, which opens the files and decodes. It is loaded the first time it is needed.

use crate::common::*;
use crate::shared::{Answer, Image, Packet, Sound, Source, Track};
use std::sync::OnceLock;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, w};

macro_rules! library {
    ($($name:ident($($argument:ty),*) $(-> $answer:ty)?;)*) => {
        struct Library {
            $($name: unsafe extern "system" fn($($argument),*) $(-> $answer)?,)*
        }

        fn load() -> Option<Library> {
            // SAFETY: the DLL is ours and its functions are those.
            unsafe {
                let module = LoadLibraryW(w!("mfcodecs.dll")).ok()?;
                Some(Library {
                    $($name: std::mem::transmute::<
                        unsafe extern "system" fn() -> isize,
                        unsafe extern "system" fn($($argument),*) $(-> $answer)?,
                    >(GetProcAddress(
                        module,
                        PCSTR(concat!(stringify!($name), "\0").as_ptr()),
                    )?),)*
                })
            }
        }
    };
}

library! {
    media_open(Source) -> *mut c_void;
    media_close(*mut c_void);
    media_track(*mut c_void, usize, *mut Track) -> Answer;
    media_want(*mut c_void, usize, bool);
    media_read(*mut c_void, usize, *mut Packet) -> Answer;
    media_seek(*mut c_void, i64) -> Answer;
    decoder_open(*const Track, bool) -> *mut c_void;
    decoder_close(*mut c_void);
    decoder_push(*mut c_void, *const Packet) -> Answer;
    decoder_finish(*mut c_void);
    decoder_forget(*mut c_void);
    decoder_image(*mut c_void, *mut Image) -> Answer;
    decoder_sound(*mut c_void, *mut Sound) -> Answer;
}

fn library() -> Result<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    let library = LIBRARY.get_or_init(load).as_ref();
    library.ok_or(Error::from_hresult(MF_E_TOPO_CODEC_NOT_FOUND))
}

/// Where a file is read from.
pub trait Reading: Send {
    /// How much it has read.
    fn read(&mut self, at: u64, target: &mut [u8]) -> Option<usize>;
}

type Reader = Box<dyn Reading>;

unsafe extern "system" fn read(context: u64, at: u64, target: *mut u8, room: usize) -> i64 {
    // SAFETY: the context is the one from `Media::open`, and the caller guarantees the rest.
    let (reader, target) = unsafe {
        (
            &mut *(context as *mut Reader),
            std::slice::from_raw_parts_mut(target, room),
        )
    };
    reader.read(at, target).map_or(-1, |count| count as i64)
}

unsafe extern "system" fn close(context: u64) {
    // SAFETY: the same, and it is not used again.
    drop(unsafe { Box::from_raw(context as *mut Reader) });
}

/// A piece of a track, with its own data.
pub struct Piece {
    pub time: i64,
    pub duration: i64,
    pub is_key: bool,
    pub data: Vec<u8>,
}

/// An open file.
pub struct Media {
    handle: *mut c_void,
    pub tracks: Vec<(Track, Vec<u8>)>,
}

// SAFETY: it is used from one thread at a time, because everything asks for it whole.
unsafe impl Send for Media {}

impl Media {
    pub fn open(length: u64, reader: Reader) -> Result<Self> {
        let library = library()?;
        let context = Box::into_raw(Box::new(reader)) as u64;
        // SAFETY: the functions are the ones above.
        unsafe {
            let handle = (library.media_open)(Source {
                context,
                length,
                read,
                close,
            });
            if handle.is_null() {
                return fail(MF_E_UNSUPPORTED_BYTESTREAM_TYPE);
            }
            let mut tracks = Vec::new();
            let mut track = Track::EMPTY;
            while (library.media_track)(handle, tracks.len(), &mut track) == Answer::Done {
                let config = slice(track.config, track.config_length).to_vec();
                tracks.push((track, config));
            }
            Ok(Self { handle, tracks })
        }
    }

    pub fn want(&mut self, track: usize, is_wanted: bool) {
        if let Ok(library) = library() {
            // SAFETY: it is open.
            unsafe { (library.media_want)(self.handle, track, is_wanted) };
        }
    }

    pub fn read(&mut self, track: usize) -> Option<Piece> {
        let mut packet = Packet {
            time: 0,
            duration: 0,
            is_key: false,
            data: std::ptr::null(),
            length: 0,
        };
        // SAFETY: the same, and the data is copied before reading more.
        unsafe {
            let answer = (library().ok()?.media_read)(self.handle, track, &mut packet);
            (answer == Answer::Done).then(|| Piece {
                time: packet.time,
                duration: packet.duration,
                is_key: packet.is_key,
                data: slice(packet.data, packet.length).to_vec(),
            })
        }
    }

    pub fn seek(&mut self, time: i64) -> bool {
        // SAFETY: the same.
        library()
            .is_ok_and(|library| unsafe { (library.media_seek)(self.handle, time) == Answer::Done })
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        if let Ok(library) = library() {
            // SAFETY: it is not used again.
            unsafe { (library.media_close)(self.handle) };
        }
    }
}

pub struct Decoder(*mut c_void);

// SAFETY: the same as `Media`.
unsafe impl Send for Decoder {}

impl Decoder {
    /// `is_live` if each image is needed as soon as it goes in, although it goes slower.
    pub fn open(track: &Track, config: &[u8], is_live: bool) -> Result<Self> {
        let mut track = *track;
        (track.config, track.config_length) = (config.as_ptr(), config.len());
        // SAFETY: the configuration is copied.
        let handle = unsafe { (library()?.decoder_open)(&track, is_live) };
        if handle.is_null() {
            fail(MF_E_INVALIDMEDIATYPE)
        } else {
            Ok(Self(handle))
        }
    }

    /// Whether it has understood it.
    pub fn push(&mut self, data: &[u8], time: i64) -> bool {
        let packet = Packet {
            time,
            duration: 0,
            is_key: false,
            data: data.as_ptr(),
            length: data.len(),
        };
        // SAFETY: it is open, and the data is only read during the call.
        library()
            .is_ok_and(|library| unsafe { (library.decoder_push)(self.0, &packet) == Answer::Done })
    }

    pub fn finish(&mut self) {
        if let Ok(library) = library() {
            // SAFETY: the same.
            unsafe { (library.decoder_finish)(self.0) };
        }
    }

    pub fn forget(&mut self) {
        if let Ok(library) = library() {
            // SAFETY: the same.
            unsafe { (library.decoder_forget)(self.0) };
        }
    }

    /// The next image. Its data lasts until something else is asked for.
    pub fn image(&mut self) -> Option<Image> {
        let mut image = Image {
            time: 0,
            width: 0,
            height: 0,
            is_deep: false,
            data: std::ptr::null(),
            length: 0,
        };
        // SAFETY: the same.
        let answer = unsafe { (library().ok()?.decoder_image)(self.0, &mut image) };
        (answer == Answer::Done).then_some(image)
    }

    pub fn sound(&mut self) -> Option<Sound> {
        let mut sound = Sound {
            time: 0,
            sample_rate: 0,
            channels: 0,
            data: std::ptr::null(),
            frames: 0,
        };
        // SAFETY: the same.
        let answer = unsafe { (library().ok()?.decoder_sound)(self.0, &mut sound) };
        (answer == Answer::Done).then_some(sound)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        if let Ok(library) = library() {
            // SAFETY: it is not used again.
            unsafe { (library.decoder_close)(self.0) };
        }
    }
}
