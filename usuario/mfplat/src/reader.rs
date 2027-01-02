//! The source reader: for each stream, one sample after another, already decoded.

use crate::attributes;
use crate::buffers;
use crate::chain::Chain;
use crate::common::*;
use crate::device;
use crate::source::{self, Feed, Item, is_audio, is_video, streams_of, type_of};
use crate::{stream, types, work};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::core::IUnknownImpl;

const FIRST_VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const ANY: u32 = MF_SOURCE_READER_ANY_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const WHOLE: u32 = MF_SOURCE_READER_MEDIASOURCE.0 as u32;

const HAS_ERROR: u32 = MF_SOURCE_READERF_ERROR.0 as u32;
const HAS_ENDED: u32 = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
const HAS_NEW_TYPE: u32 = MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32;
const IS_GAP: u32 = MF_SOURCE_READERF_STREAMTICK.0 as u32;

struct Line {
    id: u32,
    native: IMFMediaType,
    descriptor: IMFStreamDescriptor,
    is_wanted: bool,
    /// Those of the program.
    between: Vec<IMFTransform>,
    wanted: Option<IMFMediaType>,
    chain: Chain,
    /// Where it is, to go on with the one that is furthest behind.
    time: i64,
    has_ended: bool,
}

struct State {
    lines: Vec<Line>,
    has_started: bool,
    /// The streams that are wanted are no longer the ones it started with.
    needs_start: bool,
    /// Where to go before reading any more.
    seek: Option<i64>,
}

#[implement(IMFSourceReaderEx)]
struct SourceReader {
    feed: Feed,
    state: Mutex<State>,
    callback: Option<IMFSourceReaderCallback>,
    /// The queue of those who do not wait.
    queue: u32,
    /// It goes up with each `Flush`: what was asked for before no longer counts.
    turn: AtomicU32,
    device: Option<ID3D11Device>,
    keeps_source: bool,
}

/// What a reading gives.
struct Read {
    index: u32,
    flags: u32,
    time: i64,
    sample: Option<IMFSample>,
}

impl SourceReader {
    fn new(from: IMFMediaSource, list: Option<&IMFAttributes>) -> Result<IMFSourceReader> {
        // SAFETY: calls to objects.
        let presentation = unsafe { from.CreatePresentationDescriptor()? };
        let mut lines = Vec::new();
        for (descriptor, is_wanted) in streams_of(&presentation)? {
            let native = type_of(&descriptor)?;
            lines.push(Line {
                // SAFETY: the same.
                id: unsafe { descriptor.GetStreamIdentifier()? },
                chain: Chain::new(&native, None, Vec::new())?,
                native,
                descriptor,
                is_wanted,
                between: Vec::new(),
                wanted: None,
                time: 0,
                has_ended: false,
            });
        }
        let number = |key| {
            let list = list?;
            // SAFETY: the same.
            unsafe { list.GetUINT32(key) }.ok()
        };
        let callback = list.and_then(|list| {
            attributes::object::<IMFSourceReaderCallback>(list, &MF_SOURCE_READER_ASYNC_CALLBACK)
        });
        let has_no_card = number(&MF_SOURCE_READER_DISABLE_DXVA).unwrap_or(0) != 0;
        let device = list.filter(|_| !has_no_card);
        let device = device.and_then(|l| device::device_in(l, &MF_SOURCE_READER_D3D_MANAGER));
        let queue = if callback.is_some() {
            work::allocate_queue(1)
        } else {
            0
        };
        let keeps = number(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN);
        let own: IMFSourceReaderEx = Self {
            feed: Feed::new(from, presentation),
            state: Mutex::new(State {
                lines,
                has_started: false,
                needs_start: true,
                seek: None,
            }),
            callback,
            queue,
            turn: AtomicU32::new(0),
            device,
            keeps_source: keeps.unwrap_or(0) != 0,
        }
        .into();
        own.cast()
    }

    /// Does what was left for when something was read.
    fn prepare(&self, state: &mut State) -> Result<()> {
        if !state.needs_start && state.seek.is_none() {
            return Ok(());
        }
        for (index, line) in state.lines.iter().enumerate() {
            // SAFETY: calls to an object.
            unsafe {
                match line.is_wanted {
                    true => self.feed.presentation.SelectStream(index as u32)?,
                    false => self.feed.presentation.DeselectStream(index as u32)?,
                }
            }
        }
        let usual = (!state.has_started).then_some(0);
        let place = state.seek.take().or(usual);
        self.feed.start(place)?;
        state.has_started = true;
        state.needs_start = false;
        if let Some(place) = place {
            for line in &mut state.lines {
                line.chain.forget();
                line.has_ended = false;
                line.time = place;
            }
        }
        Ok(())
    }

    fn read(&self, wanted: u32, only_what_is_left: bool) -> Result<Read> {
        let mut state = lock(&self.state);
        self.prepare(&mut state)?;
        let index = match wanted {
            ANY => {
                let lines = state.lines.iter().enumerate();
                let next = lines.filter(|(_, line)| line.is_wanted && !line.has_ended);
                match next.min_by_key(|(_, line)| line.time) {
                    Some((index, _)) => index,
                    None => {
                        let flags = HAS_ENDED;
                        return Ok(Read {
                            index: 0,
                            flags,
                            time: 0,
                            sample: None,
                        });
                    }
                }
            }
            wanted => state.find(wanted)?,
        };
        let line = &mut state.lines[index];
        if !line.is_wanted {
            return fail(MF_E_INVALIDREQUEST);
        }
        let mut read = Read {
            index: index as u32,
            flags: 0,
            time: 0,
            sample: None,
        };
        if line.has_ended {
            read.flags = HAS_ENDED;
            return Ok(read);
        }
        let item = line.chain.next(&mut || match only_what_is_left {
            true => Ok(Item::End),
            false => self.feed.read(line.id),
        })?;
        if std::mem::take(&mut line.chain.has_changed) {
            read.flags |= HAS_NEW_TYPE;
        }
        match item {
            Item::Sample(sample) => {
                read.time = buffers::time_of(&sample);
                line.time = read.time;
                let is_image = is_video(&line.native) && line.wanted.is_some();
                read.sample = Some(match self.device.as_ref().filter(|_| is_image) {
                    Some(device) => device::to_texture(device, sample, &line.chain.kind),
                    None => sample,
                });
            }
            Item::Gap(time) => {
                read.flags |= IS_GAP;
                read.time = time;
            }
            Item::End if only_what_is_left => line.chain.forget(),
            Item::End => {
                line.has_ended = true;
                read.flags |= HAS_ENDED;
            }
        }
        Ok(read)
    }
}

impl State {
    fn find(&self, wanted: u32) -> Result<usize> {
        let first = |is: fn(&IMFMediaType) -> bool| {
            let is_own = |line: &Line| is(&line.native);
            let chosen = self
                .lines
                .iter()
                .position(|line| is_own(line) && line.is_wanted);
            chosen.or(self.lines.iter().position(is_own))
        };
        let index = match wanted {
            FIRST_VIDEO => first(is_video),
            FIRST_AUDIO => first(is_audio),
            index => Some(index as usize).filter(|index| *index < self.lines.len()),
        };
        index.ok_or(Error::from_hresult(MF_E_INVALIDSTREAMNUMBER))
    }

    fn line(&mut self, wanted: u32) -> Result<&mut Line> {
        let index = self.find(wanted)?;
        Ok(&mut self.lines[index])
    }
}

impl Line {
    /// A camera can give several things: the one that is most like what is asked for. Returns whether it
    /// is no longer the same.
    fn choose_native(&mut self, wanted: &IMFMediaType) -> Result<bool> {
        // SAFETY: calls to objects.
        unsafe {
            let handler = self.descriptor.GetMediaTypeHandler()?;
            let count = handler.GetMediaTypeCount()?;
            if count < 2 {
                return Ok(false);
            }
            let same = |own: &IMFMediaType, key: &GUID| {
                let wanted = attributes::pair(wanted, key);
                wanted.is_none() || wanted == attributes::pair(own, key)
            };
            // The same format counts more than the same speed, and the size more than both.
            let likeness = |own: &IMFMediaType| {
                let is_same_format =
                    attributes::id(own, &MF_MT_SUBTYPE) == attributes::id(wanted, &MF_MT_SUBTYPE);
                u32::from(same(own, &MF_MT_FRAME_SIZE)) * 4
                    + u32::from(is_same_format) * 2
                    + u32::from(same(own, &MF_MT_FRAME_RATE))
            };
            // If they are equally good, the one that there is.
            let (mut best, mut most) = (self.native.clone(), likeness(&self.native));
            for index in 0..count {
                let own = handler.GetMediaTypeByIndex(index)?;
                if likeness(&own) > most {
                    (most, best) = (likeness(&own), own);
                }
            }
            if best == self.native {
                return Ok(false);
            }
            handler.SetCurrentMediaType(&best)?;
            self.native = best;
            Ok(true)
        }
    }

    fn rebuild(&mut self, wanted: Option<IMFMediaType>) -> Result<()> {
        self.chain = Chain::new(&self.native, wanted.as_ref(), self.between.clone())?;
        self.wanted = wanted;
        Ok(())
    }
}

impl Drop for SourceReader {
    fn drop(&mut self) {
        if self.queue != 0 {
            let _ = work::release_queue(self.queue);
        }
        if !self.keeps_source {
            // SAFETY: a call to an object.
            let _ = unsafe { self.feed.source.Shutdown() };
        }
    }
}

impl IMFSourceReader_Impl for SourceReader_Impl {
    fn GetStreamSelection(&self, index: u32) -> Result<BOOL> {
        Ok(lock(&self.state).line(index)?.is_wanted.into())
    }
    fn SetStreamSelection(&self, index: u32, is_wanted: BOOL) -> Result<()> {
        let mut state = lock(&self.state);
        let lines = match index {
            ALL => 0..state.lines.len(),
            index => {
                let index = state.find(index)?;
                index..index + 1
            }
        };
        let mut has_changed = false;
        for line in &mut state.lines[lines] {
            has_changed |= line.is_wanted != is_wanted.as_bool();
            line.is_wanted = is_wanted.as_bool();
        }
        state.needs_start |= has_changed;
        Ok(())
    }
    fn GetNativeMediaType(&self, index: u32, which: u32) -> Result<IMFMediaType> {
        const CURRENT: u32 = MF_SOURCE_READER_CURRENT_TYPE_INDEX.0 as u32;
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        // SAFETY: calls to objects.
        let kind = unsafe {
            match which {
                0 | CURRENT => line.native.clone(),
                which => line
                    .descriptor
                    .GetMediaTypeHandler()?
                    .GetMediaTypeByIndex(which)?,
            }
        };
        types::copy(&kind)
    }
    fn GetCurrentMediaType(&self, index: u32) -> Result<IMFMediaType> {
        types::copy(&lock(&self.state).line(index)?.chain.kind)
    }
    fn SetCurrentMediaType(
        &self,
        index: u32,
        _reserved: *const u32,
        kind: Ref<IMFMediaType>,
    ) -> Result<()> {
        let kind = types::copy(kind.ok()?)?;
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        let major = |kind| attributes::id(kind, &MF_MT_MAJOR_TYPE);
        if major(&kind) != major(&line.native) {
            return fail(MF_E_INVALIDMEDIATYPE);
        }
        let has_changed = line.choose_native(&kind)?;
        line.rebuild(Some(kind))?;
        state.needs_start |= has_changed;
        Ok(())
    }
    fn SetCurrentPosition(&self, format: *const GUID, position: *const PROPVARIANT) -> Result<()> {
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            if format
                .as_ref()
                .is_some_and(|format| *format != GUID::zeroed())
            {
                return fail(MF_E_UNSUPPORTED_TIME_FORMAT);
            }
            let time = Variant::read(position).as_time();
            lock(&self.state).seek = Some(time.ok_or(Error::from_hresult(E_INVALIDARG))?);
        }
        Ok(())
    }
    fn ReadSample(
        &self,
        index: u32,
        flags: u32,
        own_index: *mut u32,
        own_flags: *mut u32,
        time: *mut i64,
        sample: OutRef<IMFSample>,
    ) -> Result<()> {
        let only_what_is_left = flags & MF_SOURCE_READER_CONTROLF_DRAIN.0 as u32 != 0;
        if let Some(callback) = &self.callback {
            let is_asking = own_index.is_null() && own_flags.is_null() && time.is_null();
            if !is_asking || !sample.is_null() {
                return fail(E_INVALIDARG);
            }
            if index != ANY {
                lock(&self.state).find(index)?;
            }
            let turn = self.turn.load(SeqCst);
            let pack = Free((self.to_object(), callback.clone()));
            work::run_in(self.queue, move || {
                let pack = pack;
                let Free((own, callback)) = pack;
                if own.turn.load(SeqCst) != turn {
                    return;
                }
                let (status, read) = match own.read(index, only_what_is_left) {
                    Ok(read) => (HRESULT(0), read),
                    Err(error) => {
                        let index = if index == ANY { 0 } else { index };
                        let own = Read {
                            index,
                            flags: HAS_ERROR,
                            time: 0,
                            sample: None,
                        };
                        (error.code(), own)
                    }
                };
                if own.turn.load(SeqCst) != turn {
                    return;
                }
                let sample = read.sample.as_ref();
                // SAFETY: a call to the program.
                let _ = unsafe {
                    callback.OnReadSample(status, read.index, read.flags, read.time, sample)
                };
            })?;
            return Ok(());
        }
        if own_flags.is_null() {
            return fail(E_POINTER);
        }
        // SAFETY: the same.
        unsafe {
            let has_place = !sample.is_null();
            match self.read(index, only_what_is_left) {
                Ok(read) => {
                    put(own_index, read.index);
                    put(own_flags, read.flags);
                    put(time, read.time);
                    if has_place {
                        sample.write(read.sample)
                    } else {
                        Ok(())
                    }
                }
                Err(error) => {
                    put(own_flags, HAS_ERROR);
                    if has_place {
                        sample.write(None)?;
                    }
                    Err(error)
                }
            }
        }
    }
    fn Flush(&self, index: u32) -> Result<()> {
        self.turn.fetch_add(1, SeqCst);
        let pack = Free(self.to_object());
        let forget = move || {
            let pack = pack;
            let own = pack.0;
            let mut state = lock(&own.state);
            let lines = match index {
                ALL => 0..state.lines.len(),
                index => state.find(index).map_or(0..0, |index| index..index + 1),
            };
            state.lines[lines]
                .iter_mut()
                .for_each(|line| line.chain.forget());
        };
        match self.callback.clone() {
            None => forget(),
            Some(callback) => {
                let callback = Free(callback);
                work::run_in(self.queue, move || {
                    let callback = callback;
                    forget();
                    // SAFETY: a call to the program.
                    let _ = unsafe { callback.0.OnFlush(index) };
                })?;
            }
        }
        Ok(())
    }
    fn GetServiceForStream(
        &self,
        index: u32,
        service: *const GUID,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            let has_no_service = service
                .as_ref()
                .is_none_or(|service| *service == GUID::zeroed());
            if index == WHOLE {
                if has_no_service {
                    return give_as(target, &self.feed.source, id);
                }
                let own: IMFGetService = self.feed.source.cast()?;
                return (own.vtable().GetService)(own.as_raw(), service, id, target).ok();
            }
            let mut state = lock(&self.state);
            let transforms = state.line(index)?.chain.transforms();
            match transforms.first().filter(|_| has_no_service) {
                Some(transform) => give_as(target, transform, id),
                None => fail(MF_E_UNSUPPORTED_SERVICE),
            }
        }
    }
    fn GetPresentationAttribute(&self, index: u32, key: *const GUID) -> Result<PROPVARIANT> {
        // SAFETY: the same.
        unsafe {
            let mut value = PROPVARIANT::default();
            if index == WHOLE {
                if *key == MF_SOURCE_READER_MEDIASOURCE_CHARACTERISTICS {
                    let own = self.feed.source.GetCharacteristics()?;
                    return Ok(Variant::new(Variant::UI4, own as u64).into_windows());
                }
                self.feed.presentation.GetItem(key, Some(&mut value))?;
            } else {
                let mut state = lock(&self.state);
                state
                    .line(index)?
                    .descriptor
                    .GetItem(key, Some(&mut value))?;
            }
            Ok(value)
        }
    }
}

impl IMFSourceReaderEx_Impl for SourceReader_Impl {
    fn SetNativeMediaType(&self, index: u32, kind: Ref<IMFMediaType>) -> Result<u32> {
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        // SAFETY: calls to objects.
        unsafe {
            line.descriptor
                .GetMediaTypeHandler()?
                .SetCurrentMediaType(kind.ok()?)?
        };
        line.native = type_of(&line.descriptor)?;
        line.rebuild(None)?;
        Ok(0)
    }
    fn AddTransformForStream(&self, index: u32, object: Ref<IUnknown>) -> Result<()> {
        let object = object.ok()?;
        let transform = object.cast::<IMFTransform>().or_else(|_| {
            // SAFETY: calls to objects.
            unsafe { object.cast::<IMFActivate>()?.ActivateObject() }
        })?;
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        line.between.push(transform);
        let wanted = line.wanted.clone();
        line.rebuild(wanted).inspect_err(|_| {
            line.between.pop();
        })
    }
    fn RemoveAllTransformsForStream(&self, index: u32) -> Result<()> {
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        line.between.clear();
        let wanted = line.wanted.clone();
        line.rebuild(wanted)
    }
    fn GetTransformForStream(
        &self,
        index: u32,
        which: u32,
        category: *mut GUID,
        target: OutRef<IMFTransform>,
    ) -> Result<()> {
        let mut state = lock(&self.state);
        let line = state.line(index)?;
        let transforms = line.chain.transforms();
        let transform = transforms.get(which as usize).cloned();
        let transform = transform.ok_or(Error::from_hresult(MF_E_INVALIDINDEX))?;
        let own = match (which, is_video(&line.native)) {
            (0, true) => MFT_CATEGORY_VIDEO_DECODER,
            (0, false) => MFT_CATEGORY_AUDIO_DECODER,
            (_, true) => MFT_CATEGORY_VIDEO_PROCESSOR,
            (_, false) => MFT_CATEGORY_AUDIO_EFFECT,
        };
        // SAFETY: the same.
        unsafe { put(category, own) };
        target.write(Some(transform))
    }
}

pub fn from_address(address: PCWSTR, list: Option<&IMFAttributes>) -> Result<IMFSourceReader> {
    // SAFETY: the caller guarantees the text.
    let address = unsafe { address.to_string() }.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
    from_bytes(&stream::open(&address)?, list)
}

pub fn from_bytes(from: &IMFByteStream, list: Option<&IMFAttributes>) -> Result<IMFSourceReader> {
    SourceReader::new(source::open(from)?, list)
}

/// The one that makes them by class instead of by function.
#[implement(IMFReadWriteClassFactory)]
pub struct Factory;

impl IMFReadWriteClassFactory_Impl for Factory_Impl {
    fn CreateInstanceFromURL(
        &self,
        class: *const GUID,
        address: &PCWSTR,
        list: Ref<IMFAttributes>,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            if class.as_ref() != Some(&CLSID_MFSourceReader) {
                return fail(E_NOTIMPL);
            }
            give_as(target, &from_address(*address, list.as_ref())?, id)
        }
    }
    fn CreateInstanceFromObject(
        &self,
        class: *const GUID,
        object: Ref<IUnknown>,
        list: Ref<IMFAttributes>,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            if class.as_ref() != Some(&CLSID_MFSourceReader) {
                return fail(E_NOTIMPL);
            }
            let object = object.ok()?;
            let reader = match object.cast::<IMFByteStream>() {
                Ok(from) => from_bytes(&from, list.as_ref())?,
                Err(_) => SourceReader::new(object.cast()?, list.as_ref())?,
            };
            give_as(target, &reader, id)
        }
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSourceReaderFromURL(
    address: PCWSTR,
    list: Ref<IMFAttributes>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, from_address(address, list.as_ref())?) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSourceReaderFromByteStream(
    from: Ref<IMFByteStream>,
    list: Ref<IMFAttributes>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, from_bytes(from.ok()?, list.as_ref())?) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSourceReaderFromMediaSource(
    from: Ref<IMFMediaSource>,
    list: Ref<IMFAttributes>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe {
        give(
            target,
            SourceReader::new(from.ok()?.clone(), list.as_ref())?,
        )
    })
}
