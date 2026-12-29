//! What goes between a source and whoever wants its images or its sound: the decoder, what the
//! program puts and, if it is still needed, a change of format.

use crate::attributes::{self};
use crate::buffers;
use crate::common::*;
use crate::pixels::Format;
use crate::shared::Codec;
use crate::source::{Item, is_audio, is_video};
use crate::transforms;
use crate::types::{self, Image, Sound};
use std::mem::ManuallyDrop;

struct Link {
    transform: IMFTransform,
    /// Whether it makes its own samples, and how big they are if not.
    makes_samples: bool,
    size: usize,
    /// Whether it has already been told that there is no more.
    is_draining: bool,
    /// Whether it is of the program's, which chooses what it gives.
    is_own: bool,
}

pub struct Chain {
    links: Vec<Link>,
    /// What comes out.
    pub kind: IMFMediaType,
    wanted: Option<IMFMediaType>,
    /// Whether what comes out has changed since the last time that it was looked at.
    pub has_changed: bool,
}

// SAFETY: the objects of Media Foundation can be used from any thread.
unsafe impl Send for Chain {}

/// The whole type that is wanted, from what is said and what there is.
pub fn whole_type(wanted: &IMFMediaType, now: &IMFMediaType) -> Result<IMFMediaType> {
    let number = |key| attributes::number(wanted, key).filter(|value| *value != 0);
    let sub = attributes::id(wanted, &MF_MT_SUBTYPE);
    let usual = if is_video(now) {
        let mut image = Image::read(now)?;
        if let Some(sub) = sub {
            image.format =
                Format::from_guid(&sub).ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
        }
        if let Some([width, height]) = attributes::pair(wanted, &MF_MT_FRAME_SIZE)
            && width != 0
            && height != 0
        {
            (image.width, image.height) = (width as usize, height as usize);
        }
        image.stride = None;
        image.to_type()
    } else {
        let mut sound = Sound::read(now)?;
        if let Some(sub) = sub {
            let was_float = sound.is_float;
            sound.is_float = sub == MFAudioFormat_Float;
            if !sound.is_float && sub != MFAudioFormat_PCM {
                return fail(MF_E_INVALIDMEDIATYPE);
            }
            if was_float != sound.is_float {
                sound.bits = if sound.is_float { 32 } else { 16 };
            }
        }
        sound.bits = number(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(sound.bits);
        sound.rate = number(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(sound.rate);
        if let Some(channels) = number(&MF_MT_AUDIO_NUM_CHANNELS)
            && channels != sound.channels
        {
            (sound.channels, sound.mask) = (channels, 0);
        }
        sound.mask = number(&MF_MT_AUDIO_CHANNEL_MASK).unwrap_or(sound.mask);
        sound.to_type()
    };
    types::complete(wanted, &usual)
}

/// Is it already as it comes out of a decoder?
fn is_plain(kind: &IMFMediaType) -> bool {
    if is_video(kind) {
        Image::read(kind).is_ok()
    } else {
        Sound::read(kind).is_ok()
    }
}

impl Link {
    fn new(transform: IMFTransform, is_own: bool) -> Self {
        Self {
            transform,
            makes_samples: false,
            size: 0,
            is_draining: false,
            is_own,
        }
    }

    /// Chooses what comes out: the one wanted if it can, or else the first one that is not
    /// compressed.
    fn choose(&mut self, wanted: Option<&IMFMediaType>) -> Result<IMFMediaType> {
        // SAFETY: calls to objects.
        unsafe {
            let offered: Vec<IMFMediaType> = (0..64)
                .map_while(|index| self.transform.GetOutputAvailableType(0, index).ok())
                .collect();
            let is_exact = |kind: &&IMFMediaType| wanted.is_some_and(|w| types::fits(kind, w));
            let exact = offered.iter().find(is_exact);
            let plain = offered.iter().filter(|kind| is_plain(kind));
            let mut error = Error::from_hresult(MF_E_INVALIDMEDIATYPE);
            for kind in exact.into_iter().chain(plain) {
                match self.transform.SetOutputType(0, kind, 0) {
                    Ok(()) => {
                        self.measure()?;
                        return Ok(kind.clone());
                    }
                    Err(other) => error = other,
                }
            }
            Err(error)
        }
    }

    fn measure(&mut self) -> Result<()> {
        // SAFETY: the same.
        let info = unsafe { self.transform.GetOutputStreamInfo(0)? };
        let own = MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0;
        self.makes_samples = info.dwFlags & own as u32 != 0;
        self.size = info.cbSize as usize;
        Ok(())
    }

    /// What comes out, or nothing if something has to go in first.
    fn output(&mut self) -> Result<Option<IMFSample>> {
        let sample = match self.makes_samples {
            true => None,
            false => {
                let sample = buffers::sample();
                // SAFETY: the same.
                unsafe { sample.AddBuffer(&buffers::memory(self.size, 64)?)? };
                Some(sample)
            }
        };
        let mut data = [MFT_OUTPUT_DATA_BUFFER {
            pSample: ManuallyDrop::new(sample),
            ..Default::default()
        }];
        let mut status = 0;
        // SAFETY: the same, and what is given is taken only once.
        let (result, sample) = unsafe {
            let result = self.transform.ProcessOutput(0, &mut data, &mut status);
            drop(ManuallyDrop::take(&mut data[0].pEvents));
            (result, ManuallyDrop::take(&mut data[0].pSample))
        };
        match result {
            Ok(()) => Ok(sample),
            Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Chain {
    /// From a type to what is wanted, which may not say everything. Without `wanted`, what there
    /// is comes out if nothing is put in between.
    pub fn new(
        from: &IMFMediaType,
        wanted: Option<&IMFMediaType>,
        between: Vec<IMFTransform>,
    ) -> Result<Self> {
        let mut chain = Self {
            links: Vec::new(),
            kind: from.clone(),
            wanted: wanted.cloned(),
            has_changed: false,
        };
        let is_enough = wanted.is_none_or(|wanted| types::fits(from, wanted));
        if is_enough && between.is_empty() {
            return Ok(chain);
        }
        // The program may have put its own decoder.
        // SAFETY: a call to an object.
        let is_decoded = |first: &IMFTransform| unsafe { first.SetInputType(0, from, 0) }.is_ok();
        if !is_plain(from) && !between.first().is_some_and(is_decoded) {
            let mut link = Link::new(transforms::decoder_for(from)?, false);
            chain.kind = link.choose(wanted)?;
            chain.links.push(link);
        }
        for transform in between {
            let mut link = Link::new(transform, true);
            // It may only want something that the decoder can also give.
            // SAFETY: calls to objects.
            unsafe {
                if link.transform.SetInputType(0, &chain.kind, 0).is_err() {
                    chain.convert_for(&link.transform)?;
                }
            }
            chain.kind = link.choose(wanted)?;
            chain.links.push(link);
        }
        let is_enough = wanted.is_none_or(|wanted| types::fits(&chain.kind, wanted));
        if let Some(wanted) = wanted.filter(|_| !is_enough) {
            let target = whole_type(wanted, &chain.kind)?;
            chain.add_converter(target)?;
        }
        Ok(chain)
    }

    fn add_converter(&mut self, target: IMFMediaType) -> Result<()> {
        let transform = match is_video(&target) {
            true => transforms::converter(),
            false => transforms::resampler(),
        };
        let mut link = Link::new(transform, false);
        // SAFETY: calls to our objects.
        unsafe {
            link.transform.SetInputType(0, &self.kind, 0)?;
            link.transform.SetOutputType(0, &target, 0)?;
        }
        link.measure()?;
        self.kind = target;
        self.links.push(link);
        Ok(())
    }

    /// Puts in front what a transform of the program's needs.
    fn convert_for(&mut self, transform: &IMFTransform) -> Result<()> {
        // SAFETY: calls to objects.
        unsafe {
            for index in 0..64 {
                let Ok(kind) = transform.GetInputAvailableType(0, index) else {
                    break;
                };
                let Ok(target) = whole_type(&kind, &self.kind) else {
                    continue;
                };
                if transform.SetInputType(0, &target, 0).is_ok() {
                    return self.add_converter(target);
                }
            }
        }
        fail(MF_E_INVALIDMEDIATYPE)
    }

    /// The transforms, for those who want to see them.
    pub fn transforms(&self) -> Vec<IMFTransform> {
        self.links
            .iter()
            .map(|link| link.transform.clone())
            .collect()
    }

    /// The next thing that comes out, asking for whatever is needed.
    pub fn next(&mut self, input: &mut dyn FnMut() -> Result<Item>) -> Result<Item> {
        self.pull(self.links.len(), input)
    }

    fn pull(&mut self, count: usize, input: &mut dyn FnMut() -> Result<Item>) -> Result<Item> {
        if count == 0 {
            return input();
        }
        let index = count - 1;
        loop {
            match self.links[index].output() {
                Ok(Some(sample)) => return Ok(Item::Sample(sample)),
                Ok(None) if self.links[index].is_draining => return Ok(Item::End),
                Ok(None) => {}
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.renew(index)?;
                    continue;
                }
                Err(error) => return Err(error),
            }
            match self.pull(index, input)? {
                // SAFETY: calls to objects.
                Item::Sample(sample) => unsafe {
                    self.links[index].transform.ProcessInput(0, &sample, 0)?;
                },
                Item::Gap(time) => return Ok(Item::Gap(time)),
                Item::End => unsafe {
                    let link = &mut self.links[index];
                    link.transform
                        .ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
                    link.is_draining = true;
                },
            }
        }
    }

    /// What comes out of one has changed: those behind it have to know.
    fn renew(&mut self, first: usize) -> Result<()> {
        let wanted = self.wanted.clone();
        let mut kind = self.links[first].choose(wanted.as_ref())?;
        for link in &mut self.links[first + 1..] {
            // SAFETY: calls to objects.
            unsafe { link.transform.SetInputType(0, &kind, 0)? };
            kind = match &wanted {
                Some(wanted) if !link.is_own => {
                    let target = whole_type(wanted, &kind)?;
                    // SAFETY: the same.
                    unsafe { link.transform.SetOutputType(0, &target, 0)? };
                    link.measure()?;
                    target
                }
                _ => link.choose(wanted.as_ref())?,
            };
        }
        // If it was as it was wanted, a change of size may need another one.
        if let Some(wanted) = &wanted
            && !types::fits(&kind, wanted)
        {
            self.kind = kind.clone();
            let target = whole_type(wanted, &kind)?;
            self.add_converter(target)?;
        } else {
            self.kind = kind;
        }
        self.has_changed = true;
        Ok(())
    }

    /// Forgets what is half done, because what follows comes from somewhere else.
    pub fn forget(&mut self) {
        for link in &mut self.links {
            link.is_draining = false;
            // SAFETY: calls to objects.
            let _ = unsafe { link.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0) };
        }
    }
}

/// Is there a way to play it?
pub fn is_playable(kind: &IMFMediaType) -> bool {
    if !is_video(kind) && !is_audio(kind) {
        return false;
    }
    is_plain(kind)
        || attributes::id(kind, &MF_MT_SUBTYPE)
            .is_some_and(|sub| types::codec_of(&sub) != Codec::Unknown)
}
