//! A whole file with its window and its volume, for the players that do everything on their own.

use crate::chain::is_playable;
use crate::clock::Clock;
use crate::common::*;
use crate::play::{Lane, Notice, Output, Player};
use crate::screen::{Picture, Screen};
use crate::sinks;
use crate::sound::{Speakers, Volume};
use crate::source::{Feed, is_video, streams_of, type_of};

pub struct Movie {
    pub player: Player,
    pub has_video: bool,
    pub has_audio: bool,
}

/// What it is played with.
pub struct Stage {
    pub picture: Arc<Picture>,
    pub volume: Arc<Volume>,
    pub clock: Arc<Clock>,
}

impl Stage {
    pub fn new(window: windows::Win32::Foundation::HWND) -> Self {
        Self {
            picture: Picture::new(window),
            volume: Volume::new(),
            clock: Clock::new(),
        }
    }
}

/// How long it lasts, if it is known.
pub fn duration(presentation: &IMFPresentationDescriptor) -> Option<i64> {
    // SAFETY: a call to an object.
    unsafe { presentation.GetUINT64(&MF_PD_DURATION) }
        .ok()
        .map(|time| time as i64)
}

/// Which streams there are of each kind, and if there is one chosen: images and sound.
pub fn kinds(presentation: &IMFPresentationDescriptor) -> Result<[(bool, bool); 2]> {
    let mut kinds = [(false, false); 2];
    for (stream, is_wanted) in streams_of(presentation)? {
        let kind = &mut kinds[!is_video(&type_of(&stream)?) as usize];
        kind.0 = true;
        kind.1 |= is_wanted;
    }
    Ok(kinds)
}

impl Movie {
    /// Prepares the streams that are chosen. Those that cannot be played are left out, if there is
    /// another one.
    pub fn new(
        source: IMFMediaSource,
        presentation: IMFPresentationDescriptor,
        stage: &Stage,
        others: &[(u32, IUnknown)],
        on_image: Option<Box<dyn Fn() + Send>>,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> Result<Self> {
        let mut lanes = Vec::new();
        let (mut has_video, mut has_audio) = (false, false);
        let mut on_image = on_image;
        let mut last = Error::from_hresult(MF_E_UNSUPPORTED_BYTESTREAM_TYPE);
        for (index, (stream, is_wanted)) in streams_of(&presentation)?.into_iter().enumerate() {
            let index = index as u32;
            if !is_wanted {
                continue;
            }
            let kind = type_of(&stream)?;
            let is_image = is_video(&kind);
            let other = others.iter().find(|other| other.0 == index);
            let has_one = if is_image { has_video } else { has_audio };
            let mut make = || -> Result<Lane> {
                let output: Box<dyn Output> = match other {
                    Some((_, object)) => sinks::inside(&activated(object)?)?.output,
                    None if !is_playable(&kind) => return fail(MF_E_TOPO_CODEC_NOT_FOUND),
                    None if is_image => {
                        Box::new(Screen::new(stage.picture.clone(), on_image.take()))
                    }
                    None => Box::new(Speakers::new(stage.volume.clone())),
                };
                // SAFETY: a call to an object.
                Lane::new(
                    unsafe { stream.GetStreamIdentifier()? },
                    &kind,
                    Vec::new(),
                    output,
                )
            };
            let lane = if has_one && other.is_none() {
                fail(MF_E_TOPO_UNSUPPORTED)
            } else {
                make()
            };
            match lane {
                Ok(lane) => {
                    *(if is_image {
                        &mut has_video
                    } else {
                        &mut has_audio
                    }) = true;
                    lanes.push(lane);
                }
                Err(error) => {
                    last = error;
                    // SAFETY: the same.
                    unsafe { presentation.DeselectStream(index)? };
                }
            }
        }
        if lanes.is_empty() {
            return Err(last);
        }
        let feed = Feed::new(source, presentation);
        let player = Player::new(feed, lanes, stage.clock.clone(), notify);
        Ok(Self {
            player,
            has_video,
            has_audio,
        })
    }
}

fn activated(object: &IUnknown) -> Result<IUnknown> {
    match object.cast::<IMFActivate>() {
        // SAFETY: the same.
        Ok(activate) => unsafe { activate.ActivateObject::<IMFMediaSink>()?.cast() },
        Err(_) => Ok(object.clone()),
    }
}
